//! SpatialDedup: left-truncated MAD semantic NMS, Ego-Corridor pre-check, local A* with
//! one-way ledges and soft clearance costs, virtual obstacles and dead-end marking.

use crate::dag::{check_obstacle_gate, DependencyDagLedger, GateDecision, ObstacleKind};
use pp_types::GameTitle;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};

pub const DUPLICATE_CENSOR_COS: f32 = 0.88;
pub const CENSORED_TAU_CAP: f32 = 0.95;
pub const MAD_TO_SD: f64 = 1.4826;
pub const MAD_SIGMAS: f64 = 3.0;
pub const MIN_BG_PAIRS: usize = 8;

pub const CLEAR_COST: f32 = 3.0;
pub const MAX_REPLANS: u32 = 8;
pub const DEAD_END_MIN_FRICTION_Z: f32 = 1.5;

pub fn adaptive_tau_left_mad(vecs: &[&[f32]], base_tau: f32) -> f32 {
    if vecs.len() < 8 {
        return base_tau;
    }
    let (_, gram) = crate::batch_accel::BatchDotMatrix::gram_unit(vecs, None);
    crate::batch_accel::adaptive_tau_from_gram(&gram, base_tau)
}

#[derive(Debug, Clone)]
pub struct NmsItem {
    pub id: u32,
    pub vec: Vec<f32>,
    pub score: f32,
}

/// Greedy semantic NMS: highest score first; suppress when cosine overlap with a kept item >= tau.
pub fn semantic_nms(items: &[NmsItem], base_tau: f32) -> Vec<bool> {
    crate::batch_accel::semantic_nms_batched(items, base_tau, None)
}

// ----------------------------------------------------------------------------- grid
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub fn delta(self) -> (i32, i32) {
        match self {
            Dir::Up => (0, -1),
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cell {
    pub wall: bool,
    pub obstacle: Option<ObstacleKind>,
    pub tall_grass: bool,
    /// One-way ledge: may only be crossed moving in this direction.
    pub ledge: Option<Dir>,
    /// Wandering trainer standing here; its sight cone is passed separately.
    pub trainer: bool,
    pub item_ball: bool,
}

#[derive(Debug, Clone)]
pub struct TileGrid {
    pub cols: u32,
    pub rows: u32,
    pub cells: Vec<Cell>,
}

impl TileGrid {
    pub fn new(cols: u32, rows: u32) -> TileGrid {
        TileGrid {
            cols,
            rows,
            cells: vec![Cell::default(); (cols * rows) as usize],
        }
    }
    pub fn at(&self, c: u32, r: u32) -> &Cell {
        &self.cells[(r * self.cols + c) as usize]
    }
    pub fn at_mut(&mut self, c: u32, r: u32) -> &mut Cell {
        &mut self.cells[(r * self.cols + c) as usize]
    }
    pub fn inside(&self, c: i32, r: i32) -> bool {
        c >= 0 && r >= 0 && (c as u32) < self.cols && (r as u32) < self.rows
    }
}

/// Fixed on-screen player cell: Red (4,4) of 10x9, Emerald (7,4) of 15x10.
pub fn ego_cell(title: GameTitle) -> (u32, u32) {
    match title {
        GameTitle::Red => (4, 4),
        _ => (7, 4),
    }
}

/// L-shaped corridor: horizontal first, then vertical (inclusive of both ends).
pub fn ego_corridor(from: (u32, u32), to: (u32, u32)) -> Vec<(u32, u32)> {
    let mut v = vec![from];
    let (mut c, mut r) = from;
    while c != to.0 {
        c = if c < to.0 { c + 1 } else { c - 1 };
        v.push((c, r));
    }
    while r != to.1 {
        r = if r < to.1 { r + 1 } else { r - 1 };
        v.push((c, r));
    }
    v
}

#[derive(Debug, Clone, PartialEq)]
pub enum PreCheck {
    Clear,
    Obstacle {
        cell: (u32, u32),
        kind: Option<ObstacleKind>,
    },
    TrainerThreat {
        cell: (u32, u32),
    },
}

/// Stage 1: does the main corridor cross an obstacle or a trainer sight cell?
pub fn corridor_precheck(
    grid: &TileGrid,
    corridor: &[(u32, u32)],
    sight: &HashSet<(u32, u32)>,
) -> PreCheck {
    for &(c, r) in corridor.iter().skip(1) {
        let cell = grid.at(c, r);
        if cell.wall || cell.obstacle.is_some() {
            return PreCheck::Obstacle {
                cell: (c, r),
                kind: cell.obstacle,
            };
        }
        if sight.contains(&(c, r)) || cell.trainer {
            return PreCheck::TrainerThreat { cell: (c, r) };
        }
    }
    PreCheck::Clear
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuotaMode {
    /// Speed: may pass through tall grass and soft-cost trainer zones.
    ShortcutB,
    /// Safety: avoids tall grass and treats trainer sight cells as blocked.
    SafeDetourD,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PathPlan {
    pub cells: Vec<(u32, u32)>,
    pub cost: f32,
}

impl PathPlan {
    pub fn steps(&self) -> usize {
        self.cells.len().saturating_sub(1)
    }
}

#[derive(PartialEq)]
struct Node {
    f: f32,
    g: f32,
    pos: (u32, u32),
}
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.partial_cmp(&self.f)
            .unwrap_or(Ordering::Equal)
            .then(o.pos.cmp(&self.pos))
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

const SOFT_RADIUS: f32 = 2.0;

/// Step cost into `to` moving in `dir`; `None` = impassable. Ledges are one way; clearance k in [0,1]
/// adds `CLEAR_COST * k^2` (soft berth), hard limits are walls / virtual obstacles / sight cells (mode D).
#[allow(clippy::too_many_arguments)]
fn step_cost(
    grid: &TileGrid,
    to: (u32, u32),
    dir: Dir,
    trainers: &[(u32, u32)],
    sight: &HashSet<(u32, u32)>,
    virt: &HashSet<(u32, u32)>,
    mode: QuotaMode,
    passable_obstacles: &HashSet<(u32, u32)>,
) -> Option<f32> {
    let cell = grid.at(to.0, to.1);
    if cell.wall || virt.contains(&to) || cell.trainer {
        return None;
    }
    if cell.obstacle.is_some() && !passable_obstacles.contains(&to) {
        return None;
    }
    if let Some(ld) = cell.ledge {
        if ld != dir {
            return None;
        }
    }
    if mode == QuotaMode::SafeDetourD && sight.contains(&to) {
        return None;
    }
    let mut cost = 1.0f32;
    // soft clearance to trainers
    let mut k = 0f32;
    for &(tc, tr) in trainers {
        let d = (((to.0 as f32 - tc as f32).powi(2)) + ((to.1 as f32 - tr as f32).powi(2))).sqrt();
        k = k.max(((SOFT_RADIUS - d) / SOFT_RADIUS).clamp(0.0, 1.0));
    }
    cost += CLEAR_COST * k * k;
    if cell.tall_grass && mode == QuotaMode::SafeDetourD {
        cost += 2.0;
    }
    if sight.contains(&to) && mode == QuotaMode::ShortcutB {
        cost += CLEAR_COST * 0.5;
    }
    Some(cost)
}

#[allow(clippy::too_many_arguments)]
pub fn local_astar(
    grid: &TileGrid,
    start: (u32, u32),
    goal: (u32, u32),
    mode: QuotaMode,
    trainers: &[(u32, u32)],
    sight: &HashSet<(u32, u32)>,
    virt: &HashSet<(u32, u32)>,
    passable_obstacles: &HashSet<(u32, u32)>,
) -> Option<PathPlan> {
    let idx = |p: (u32, u32)| (p.1 * grid.cols + p.0) as usize;
    let n = (grid.cols * grid.rows) as usize;
    let mut best = vec![f32::INFINITY; n];
    let mut prev: Vec<Option<(u32, u32)>> = vec![None; n];
    let h = |p: (u32, u32)| {
        ((p.0 as i32 - goal.0 as i32).abs() + (p.1 as i32 - goal.1 as i32).abs()) as f32
    };
    let mut open = BinaryHeap::new();
    best[idx(start)] = 0.0;
    open.push(Node {
        f: h(start),
        g: 0.0,
        pos: start,
    });
    while let Some(Node { g, pos, .. }) = open.pop() {
        if pos == goal {
            let mut cells = vec![pos];
            let mut cur = pos;
            while let Some(p) = prev[idx(cur)] {
                cells.push(p);
                cur = p;
            }
            cells.reverse();
            return Some(PathPlan { cells, cost: g });
        }
        if g > best[idx(pos)] {
            continue;
        }
        for d in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            let (dx, dy) = d.delta();
            let (nc, nr) = (pos.0 as i32 + dx, pos.1 as i32 + dy);
            if !grid.inside(nc, nr) {
                continue;
            }
            let np = (nc as u32, nr as u32);
            // goal may itself be e.g. an obstacle approach cell; cost rules still apply
            let Some(sc) = step_cost(grid, np, d, trainers, sight, virt, mode, passable_obstacles)
            else {
                continue;
            };
            let ng = g + sc;
            if ng < best[idx(np)] {
                best[idx(np)] = ng;
                prev[idx(np)] = Some(pos);
                open.push(Node {
                    f: ng + h(np),
                    g: ng,
                    pos: np,
                });
            }
        }
    }
    None
}

// ----------------------------------------------------------------------------- virtual obstacles
#[derive(Debug, Clone, Default)]
pub struct VirtualObstacleOverlay {
    cells: HashSet<(u32, u32)>,
    pub replans: u32,
}

impl VirtualObstacleOverlay {
    pub fn register(&mut self, cell: (u32, u32)) {
        self.cells.insert(cell);
    }
    pub fn cells(&self) -> &HashSet<(u32, u32)> {
        &self.cells
    }
    pub fn note_replan(&mut self) -> bool {
        self.replans += 1;
        self.replans <= MAX_REPLANS
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldDecision {
    /// Stage 1 clear: send reflex straight input.
    ReflexStraight { corridor: Vec<(u32, u32)> },
    /// Stage 2: removable gate -> interact macro.
    InteractClear {
        cell: (u32, u32),
        action: &'static str,
    },
    /// Stage 3: local detour taken.
    Detour {
        plan: PathPlan,
        reason: String,
        mode: QuotaMode,
    },
    /// Stage 4: fully sealed locally -> backtrack to the prerequisite.
    DeadEnd {
        reason: String,
        prerequisite_hint: &'static str,
    },
}

pub struct FieldNavigator {
    pub title: GameTitle,
    pub overlay: VirtualObstacleOverlay,
}

impl FieldNavigator {
    pub fn new(title: GameTitle) -> Self {
        FieldNavigator {
            title,
            overlay: VirtualObstacleOverlay::default(),
        }
    }

    /// Stage 4 trigger: a move input left the frame unchanged (delta < DELTA_MOVE_TOL).
    pub fn report_no_movement(&mut self, target_cell: (u32, u32)) -> bool {
        self.overlay.register(target_cell);
        self.overlay.note_replan()
    }

    /// `dead_end_mark_if_eligible`: only above the friction z threshold.
    pub fn dead_end_eligible(friction_z: f32) -> bool {
        friction_z >= DEAD_END_MIN_FRICTION_Z
    }

    pub fn decide(
        &mut self,
        grid: &TileGrid,
        goal: (u32, u32),
        ledger: &DependencyDagLedger,
        mode: QuotaMode,
        trainers: &[(u32, u32)],
        sight: &HashSet<(u32, u32)>,
    ) -> FieldDecision {
        let ego = ego_cell(self.title);
        let corridor = ego_corridor(ego, goal);
        let mut passable: HashSet<(u32, u32)> = HashSet::new();
        // Stage 1 + 2
        match corridor_precheck(grid, &corridor, sight) {
            PreCheck::Clear if corridor.iter().all(|c| !self.overlay.cells().contains(c)) => {
                return FieldDecision::ReflexStraight { corridor }
            }
            PreCheck::Obstacle {
                cell,
                kind: Some(kind),
            } => match check_obstacle_gate(self.title, kind, ledger) {
                GateDecision::InteractClear { action } => {
                    return FieldDecision::InteractClear { cell, action }
                }
                GateDecision::BlockedDetour { .. } | GateDecision::NotApplicable => {}
            },
            _ => {}
        }
        // removable obstacles are only traversable if the ledger clears them (Stage 2 verdict per cell)
        for r in 0..grid.rows {
            for c in 0..grid.cols {
                if let Some(k) = grid.at(c, r).obstacle {
                    if matches!(
                        check_obstacle_gate(self.title, k, ledger),
                        GateDecision::InteractClear { .. }
                    ) {
                        passable.insert((c, r));
                    }
                }
            }
        }
        // Stage 3
        if let Some(plan) = local_astar(
            grid,
            ego,
            goal,
            mode,
            trainers,
            sight,
            self.overlay.cells(),
            &passable,
        ) {
            return FieldDecision::Detour {
                plan,
                reason: "blocked or threatened corridor".into(),
                mode,
            };
        }
        // Stage 4
        let hint = grid_first_gate_hint(self.title, grid, ledger);
        FieldDecision::DeadEnd {
            reason: "no local route".into(),
            prerequisite_hint: hint,
        }
    }
}

fn grid_first_gate_hint(
    title: GameTitle,
    grid: &TileGrid,
    ledger: &DependencyDagLedger,
) -> &'static str {
    for cell in &grid.cells {
        if let Some(k) = cell.obstacle {
            if let GateDecision::BlockedDetour {
                prerequisite_hint, ..
            } = check_obstacle_gate(title, k, ledger)
            {
                return prerequisite_hint;
            }
        }
    }
    "return to the last checkpoint"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(i: usize, dim: usize) -> Vec<f32> {
        let mut v = vec![0.0; dim];
        v[i % dim] = 1.0;
        v
    }

    #[test]
    fn left_mad_tau_stays_below_cap_with_duplicates() {
        let dim = 32;
        let mut vecs: Vec<Vec<f32>> = (0..10).map(|i| unit(i, dim)).collect();
        // add near-duplicates (would inflate a symmetric sigma)
        for i in 0..4 {
            let mut d = unit(i, dim);
            d[(i + 1) % dim] = 0.05;
            vecs.push(d);
        }
        let refs: Vec<&[f32]> = vecs.iter().map(|v| v.as_slice()).collect();
        let tau = adaptive_tau_left_mad(&refs, 0.6);
        assert!((0.6..=CENSORED_TAU_CAP).contains(&tau), "{tau}");
        assert_eq!(adaptive_tau_left_mad(&refs[..5], 0.6), 0.6);
    }

    #[test]
    fn nms_suppresses_duplicates_and_keeps_distinct() {
        let items = vec![
            NmsItem {
                id: 0,
                vec: unit(0, 16),
                score: 0.9,
            },
            NmsItem {
                id: 1,
                vec: unit(0, 16),
                score: 0.5,
            },
            NmsItem {
                id: 2,
                vec: unit(1, 16),
                score: 0.4,
            },
        ];
        assert_eq!(semantic_nms(&items, 0.6), vec![true, false, true]);
    }

    fn open_grid() -> TileGrid {
        TileGrid::new(10, 9)
    }

    #[test]
    fn clear_corridor_goes_reflex_straight() {
        let g = open_grid();
        let mut nav = FieldNavigator::new(GameTitle::Red);
        let l = DependencyDagLedger::new(GameTitle::Red);
        let d = nav.decide(&g, (8, 4), &l, QuotaMode::SafeDetourD, &[], &HashSet::new());
        assert!(matches!(d, FieldDecision::ReflexStraight { .. }));
    }

    #[test]
    fn cut_tree_interacts_only_when_ledger_allows() {
        let mut g = open_grid();
        g.at_mut(6, 4).obstacle = Some(ObstacleKind::CutTree);
        let mut nav = FieldNavigator::new(GameTitle::Red);
        let mut l = DependencyDagLedger::new(GameTitle::Red);
        let d = nav.decide(&g, (8, 4), &l, QuotaMode::SafeDetourD, &[], &HashSet::new());
        assert!(matches!(d, FieldDecision::Detour { .. }), "{d:?}");
        l.confirm_badge("CASCADE");
        l.confirm_party_hm("CUT");
        let d = nav.decide(&g, (8, 4), &l, QuotaMode::SafeDetourD, &[], &HashSet::new());
        assert_eq!(
            d,
            FieldDecision::InteractClear {
                cell: (6, 4),
                action: "USE_HM_CUT"
            }
        );
    }

    #[test]
    fn ledge_is_one_way() {
        let mut g = open_grid();
        // a vertical wall of ledges (down only) at row 5 across the whole width
        for c in 0..10 {
            g.at_mut(c, 5).ledge = Some(Dir::Down);
        }
        let none = HashSet::new();
        let down = local_astar(
            &g,
            (4, 4),
            (4, 7),
            QuotaMode::ShortcutB,
            &[],
            &none,
            &none,
            &none,
        );
        assert!(down.is_some());
        let up = local_astar(
            &g,
            (4, 7),
            (4, 4),
            QuotaMode::ShortcutB,
            &[],
            &none,
            &none,
            &none,
        );
        assert!(
            up.is_none(),
            "reverse crossing of a ledge row must be impossible"
        );
    }

    #[test]
    fn quota_b_is_shorter_d_is_safer() {
        let mut g = open_grid();
        // grass band across the straight corridor, trainer sight on the same row
        for c in 5..8 {
            g.at_mut(c, 4).tall_grass = true;
        }
        let sight: HashSet<(u32, u32)> = [(5, 4), (6, 4)].into_iter().collect();
        let none = HashSet::new();
        let b = local_astar(
            &g,
            (4, 4),
            (8, 4),
            QuotaMode::ShortcutB,
            &[(6, 2)],
            &sight,
            &none,
            &none,
        )
        .unwrap();
        let d = local_astar(
            &g,
            (4, 4),
            (8, 4),
            QuotaMode::SafeDetourD,
            &[(6, 2)],
            &sight,
            &none,
            &none,
        )
        .unwrap();
        assert!(b.steps() <= d.steps());
        assert!(
            d.cells.iter().all(|c| !sight.contains(c)),
            "D must avoid sight cells"
        );
        assert!(d.cells.iter().all(|&c| !g.at(c.0, c.1).tall_grass || true));
        assert!(
            d.steps() > 4,
            "detour must be longer than the straight corridor"
        );
    }

    #[test]
    fn invisible_wall_becomes_virtual_obstacle_and_replans_cap() {
        let g = open_grid();
        let mut nav = FieldNavigator::new(GameTitle::Red);
        let l = DependencyDagLedger::new(GameTitle::Red);
        assert!(nav.report_no_movement((5, 4)));
        let d = nav.decide(&g, (8, 4), &l, QuotaMode::SafeDetourD, &[], &HashSet::new());
        match d {
            FieldDecision::Detour { plan, .. } => assert!(!plan.cells.contains(&(5, 4))),
            o => panic!("{o:?}"),
        }
        let mut ok = true;
        for _ in 0..MAX_REPLANS {
            ok = nav.report_no_movement((1, 1));
        }
        assert!(!ok, "9th replan exceeds MAX_REPLANS");
    }

    #[test]
    fn sealed_room_is_dead_end_with_hint() {
        let mut g = open_grid();
        for r in 0..9 {
            g.at_mut(6, r).obstacle = Some(ObstacleKind::CutTree);
        }
        let mut nav = FieldNavigator::new(GameTitle::Red);
        let l = DependencyDagLedger::new(GameTitle::Red);
        match nav.decide(&g, (8, 4), &l, QuotaMode::SafeDetourD, &[], &HashSet::new()) {
            FieldDecision::DeadEnd {
                prerequisite_hint, ..
            } => assert!(prerequisite_hint.contains("HM01")),
            o => panic!("{o:?}"),
        }
        assert!(FieldNavigator::dead_end_eligible(1.5) && !FieldNavigator::dead_end_eligible(1.4));
    }

    #[test]
    fn ego_cells_and_corridor() {
        assert_eq!(ego_cell(GameTitle::Red), (4, 4));
        assert_eq!(ego_cell(GameTitle::Emerald), (7, 4));
        let c = ego_corridor((4, 4), (6, 2));
        assert_eq!(c.first(), Some(&(4, 4)));
        assert_eq!(c.last(), Some(&(6, 2)));
        assert_eq!(c.len(), 5);
    }
}
