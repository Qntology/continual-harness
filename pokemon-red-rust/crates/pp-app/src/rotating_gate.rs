//! Rotating-gate puzzle model, ported from pokeemerald `src/rotating_gate.c`.
//!
//! Fortree City Gym (and Route110 Trick House puzzle 6) place rotating gates:
//! walking into a gate arm rotates the gate when the rotated arms fit (map
//! collision) and the player then steps onto the tile. The map's collision
//! bits do not include the gates, so a plain A* routes straight through them
//! and bumps. The runtime previously marked such a bump as a permanent
//! virtual obstacle and gave up.
//!
//! The data tables below are pokeemerald game data (arm layouts, rotation
//! info tables, arm positions, Fortree gate config). Gate orientations live
//! in VAR_TEMP_0..3 (`state.game.temp_vars`, little-endian bytes).

pub const NONE: u8 = 0xFF;
pub const ROTATE_ANTICLOCKWISE: u8 = 1;
pub const ROTATE_CLOCKWISE: u8 = 2;

/// `[north, east, south, west] x [short, long]` per shape.
/// Shapes: L1..L4 = 0..3, T1..T4 = 4..7, unused T = 8..11.
pub const ARM_LAYOUT: [[u8; 8]; 12] = [
    [1, 0, 1, 0, 0, 0, 0, 0], // L1
    [1, 1, 1, 0, 0, 0, 0, 0], // L2
    [1, 0, 1, 1, 0, 0, 0, 0], // L3
    [1, 1, 1, 1, 0, 0, 0, 0], // L4
    [1, 0, 1, 0, 1, 0, 0, 0], // T1
    [1, 1, 1, 0, 1, 0, 0, 0], // T2
    [1, 0, 1, 1, 1, 0, 0, 0], // T3
    [1, 0, 1, 0, 1, 1, 0, 0], // T4
    [1, 1, 1, 1, 1, 0, 0, 0],
    [1, 1, 1, 0, 1, 1, 0, 0],
    [1, 0, 1, 1, 1, 1, 0, 0],
    [1, 1, 1, 1, 1, 1, 0, 0],
];

/// 4x4 tables for direction index 0=N, 1=S, 2=W, 3=E.
/// Value = (rotation_direction << 4) | (arm << 1) | long_arm, or NONE.
pub const ROT_INFO: [[u8; 16]; 4] = [
    [255, 255, 255, 255, 39, 38, 18, 19, 255, 255, 255, 255, 255, 255, 255, 255], // N
    [255, 255, 255, 255, 255, 255, 255, 255, 23, 22, 34, 35, 255, 255, 255, 255], // S
    [255, 17, 255, 255, 255, 16, 255, 255, 255, 36, 255, 255, 255, 37, 255, 255], // W
    [255, 255, 33, 255, 255, 255, 32, 255, 255, 255, 20, 255, 255, 255, 21, 255], // E
];

const ARM_POS_CW: [(i32, i32); 8] = [
    (0, -1), (1, -2), (0, 0), (1, 0), (-1, 0), (-1, 1), (-1, -1), (-2, -1),
];
const ARM_POS_ACW: [(i32, i32); 8] = [
    (-1, -1), (-1, -2), (0, -1), (1, -1), (0, 0), (0, 1), (-1, 0), (-2, 0),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    pub x: i32,
    pub y: i32,
    pub shape: u8,
    pub orientation: u8,
}

/// Fortree City Gym gate config (`sRotatingGate_FortreePuzzleConfig`).
pub fn fortree_gates() -> Vec<Gate> {
    let cfg: [(i32, i32, u8, u8); 8] = [
        (6, 7, 5, 1),
        (9, 15, 5, 2),
        (3, 19, 5, 1),
        (2, 6, 4, 1),
        (9, 12, 4, 0),
        (6, 23, 4, 0),
        (12, 22, 4, 0),
        (6, 3, 3, 2),
    ];
    cfg.iter()
        .map(|&(x, y, shape, orientation)| Gate { x, y, shape, orientation })
        .collect()
}

/// Gate config for a map (pokeemerald rotating gate puzzles).
pub fn gates_for_map(map_key: &str) -> Option<Vec<Gate>> {
    match map_key {
        "FORTREECITYGYM" => Some(fortree_gates()),
        _ => None,
    }
}

/// Orientations from `state.game.temp_vars` (VAR_TEMP_0..3, little-endian).
pub fn orientations_from_temp_vars(temp_vars: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in temp_vars {
        out.push((v & 0xFF) as u8);
        out.push(((v >> 8) & 0xFF) as u8);
    }
    out
}

thread_local! {
    static CURRENT_ORIENTATIONS: std::cell::RefCell<Option<Vec<u8>>> =
        const { std::cell::RefCell::new(None) };
}

/// The pilot refreshes this from `state.game.temp_vars` every step; the SDS
/// candidate enumeration reads it for gate-aware reachability.
pub fn set_current_orientations(v: Option<Vec<u8>>) {
    CURRENT_ORIENTATIONS.with(|c| *c.borrow_mut() = v);
}

pub fn current_orientations() -> Option<Vec<u8>> {
    CURRENT_ORIENTATIONS.with(|c| c.borrow().clone())
}

pub fn has_arm(shape: u8, orientation: u8, arm_info: u8) -> bool {
    let arm = arm_info / 2;
    let is_long = arm_info % 2;
    let ao = ((arm as i32 - orientation as i32 + 4) % 4) as usize;
    ARM_LAYOUT[shape as usize][ao * 2 + is_long as usize] != 0
}

pub fn can_rotate(
    shape: u8,
    orientation: u8,
    rd: u8,
    gx: i32,
    gy: i32,
    blocked: &dyn Fn(i32, i32) -> bool,
) -> bool {
    let ap = if rd == ROTATE_ANTICLOCKWISE { &ARM_POS_ACW } else { &ARM_POS_CW };
    for i in 0..4usize {
        for j in 0..2usize {
            if ARM_LAYOUT[shape as usize][2 * i + j] == 0 {
                continue;
            }
            let ai = 2 * ((orientation as usize + i) % 4) + j;
            let (dx, dy) = ap[ai];
            if blocked(gx + dx, gy + dy) {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveOutcome {
    Free,
    Blocked { gate: usize },
    Rotated { gate: usize, clockwise: bool },
}

/// `CheckForRotatingGatePuzzleCollision` for one step: direction index
/// 0=N, 1=S, 2=W, 3=E onto `(tx, ty)`.
pub fn gate_check(
    gates: &[Gate],
    orientations: &[u8],
    dir: usize,
    tx: i32,
    ty: i32,
    blocked: &dyn Fn(i32, i32) -> bool,
) -> MoveOutcome {
    for (i, g) in gates.iter().enumerate() {
        if tx < g.x - 2 || tx > g.x + 1 || ty < g.y - 2 || ty > g.y + 1 {
            continue;
        }
        let cx = (tx - g.x + 2) as usize;
        let cy = (ty - g.y + 2) as usize;
        let ri = ROT_INFO[dir][cy * 4 + cx];
        if ri == NONE {
            continue;
        }
        let rd = ri >> 4;
        let arm_info = ri & 0xF;
        if has_arm(g.shape, orientations[i], arm_info) {
            if can_rotate(g.shape, orientations[i], rd, g.x, g.y, blocked) {
                return MoveOutcome::Rotated { gate: i, clockwise: rd == ROTATE_CLOCKWISE };
            }
            return MoveOutcome::Blocked { gate: i };
        }
    }
    MoveOutcome::Free
}

/// BFS over (player position, gate orientations). `walkable` must already
/// exclude static collision / objects. `ledge` returns the direction a
/// one-way ledge arrow faces at that tile (0=N,1=S,2=W,3=E). Returns the
/// direction sequence (0=N,1=S,2=W,3=E) to reach `is_goal`.
pub fn plan_path(
    gates: &[Gate],
    orientations: &[u8],
    start: (i32, i32),
    walkable: &dyn Fn(i32, i32) -> bool,
    ledge: &dyn Fn(i32, i32) -> Option<usize>,
    is_goal: &dyn Fn(i32, i32) -> bool,
    max_states: usize,
) -> Option<Vec<usize>> {
    use std::collections::{HashMap, HashSet, VecDeque};
    let deltas: [(i32, i32); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];
    type St = (i32, i32, Vec<u8>);
    let start_st: St = (start.0, start.1, orientations.to_vec());
    let mut seen: HashSet<St> = HashSet::new();
    seen.insert(start_st.clone());
    let mut prev: HashMap<St, (St, usize)> = HashMap::new();
    let mut q: VecDeque<St> = VecDeque::new();
    q.push_back(start_st);
    let mut found: Option<St> = None;
    while let Some(st) = q.pop_front() {
        if seen.len() > max_states {
            break;
        }
        let (x, y, ref ori) = st;
        for dir in 0..4usize {
            let (dx, dy) = deltas[dir];
            let (tx, ty) = (x + dx, y + dy);
            if !walkable(tx, ty) {
                continue;
            }
            let ns: St = if ledge(tx, ty) == Some(dir) {
                let (lx, ly) = (tx + dx, ty + dy);
                if !walkable(lx, ly) {
                    continue;
                }
                (lx, ly, ori.clone())
            } else if ledge(tx, ty).is_some() {
                continue;
            } else {
                match gate_check(gates, ori, dir, tx, ty, &|ax, ay| !walkable(ax, ay)) {
                    MoveOutcome::Blocked { .. } => continue,
                    MoveOutcome::Free => (tx, ty, ori.clone()),
                    MoveOutcome::Rotated { gate, clockwise } => {
                        let mut no = ori.clone();
                        let n = no.len();
                        if n > gate {
                            no[gate] = if clockwise {
                                (no[gate] + 1) % 4
                            } else {
                                (no[gate] + 3) % 4
                            };
                        }
                        (tx, ty, no)
                    }
                }
            };
            if !seen.insert(ns.clone()) {
                continue;
            }
            prev.insert(ns.clone(), (st.clone(), dir));
            if is_goal(ns.0, ns.1) {
                found = Some(ns);
                break;
            }
            q.push_back(ns);
        }
        if found.is_some() {
            break;
        }
    }
    let mut cur = found?;
    let mut out = Vec::new();
    while let Some((p, dir)) = prev.get(&cur) {
        out.push(*dir);
        cur = p.clone();
    }
    out.reverse();
    Some(out)
}

/// Gate-aware reachability from `start` (BFS over (x,y,orientations)): the
/// minimum number of moves to every reachable tile, across all orientations.
pub fn reachable_distances(
    gates: &[Gate],
    orientations: &[u8],
    start: (i32, i32),
    walkable: &dyn Fn(i32, i32) -> bool,
    ledge: &dyn Fn(i32, i32) -> Option<usize>,
    max_states: usize,
) -> std::collections::HashMap<(i32, i32), usize> {
    use std::collections::{HashMap, HashSet, VecDeque};
    let deltas: [(i32, i32); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];
    type St = (i32, i32, Vec<u8>);
    let mut dist: HashMap<(i32, i32), usize> = HashMap::new();
    let start_st: St = (start.0, start.1, orientations.to_vec());
    let mut seen: HashSet<St> = HashSet::new();
    seen.insert(start_st.clone());
    let mut q: VecDeque<(St, usize)> = VecDeque::new();
    q.push_back((start_st, 0));
    while let Some((st, d)) = q.pop_front() {
        if seen.len() > max_states {
            break;
        }
        let (x, y, ref ori) = st;
        dist.entry((x, y)).or_insert(d);
        for dir in 0..4usize {
            let (dx, dy) = deltas[dir];
            let (tx, ty) = (x + dx, y + dy);
            if !walkable(tx, ty) {
                continue;
            }
            let ns: St = if ledge(tx, ty) == Some(dir) {
                let (lx, ly) = (tx + dx, ty + dy);
                if !walkable(lx, ly) {
                    continue;
                }
                (lx, ly, ori.clone())
            } else if ledge(tx, ty).is_some() {
                continue;
            } else {
                match gate_check(gates, ori, dir, tx, ty, &|ax, ay| !walkable(ax, ay)) {
                    MoveOutcome::Blocked { .. } => continue,
                    MoveOutcome::Free => (tx, ty, ori.clone()),
                    MoveOutcome::Rotated { gate, clockwise } => {
                        let mut no = ori.clone();
                        let n = no.len();
                        if n > gate {
                            no[gate] = if clockwise {
                                (no[gate] + 1) % 4
                            } else {
                                (no[gate] + 3) % 4
                            };
                        }
                        (tx, ty, no)
                    }
                }
            };
            if seen.insert(ns.clone()) {
                q.push_back((ns, d + 1));
            }
        }
    }
    dist
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fortree_initial_orientations_from_temp_vars() {
        let ori = orientations_from_temp_vars(&[513, 257, 768, 513]);
        assert_eq!(ori, vec![1, 2, 1, 1, 0, 3, 1, 2]);
    }

    #[test]
    fn fortree_up_from_4_19_is_blocked_but_left_rotates_gate2() {
        let gates = fortree_gates();
        let ori = vec![1u8, 2, 1, 1, 0, 3, 1, 2];
        let blocked = |x: i32, y: i32| (x, y) == (3, 18);
        // UP from (4,19) -> (4,18): gate 2 exists but cannot rotate (hits 3,18).
        assert_eq!(
            gate_check(&gates, &ori, 0, 4, 18, &blocked),
            MoveOutcome::Blocked { gate: 2 }
        );
        // LEFT from (3,19) -> (2,19): gate 2 rotates clockwise.
        assert_eq!(
            gate_check(&gates, &ori, 2, 2, 19, &blocked),
            MoveOutcome::Rotated { gate: 2, clockwise: true }
        );
        // After the rotation gate 2 (orientation 2) blocks UP from (2,19).
        let mut ori2 = ori.clone();
        ori2[2] = 2;
        assert_eq!(
            gate_check(&gates, &ori2, 0, 2, 18, &blocked),
            MoveOutcome::Blocked { gate: 2 }
        );
    }
}
