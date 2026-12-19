//! Synthetic re-creation of the PRD 16.4 Pathfinding Mini Benchmark (6 maps x 2 case types).
//! The original support package / corpus is absent, so grids are seeded synthetic stand-ins and the
//! numbers here are NOT comparable to the original benchmark.

use crate::util::Rng;
use pp_nms::{local_astar, Dir, QuotaMode, TileGrid};
use std::collections::{HashSet, VecDeque};

pub const MAPS: [&str; 6] = [
    "Route 104 North",
    "Petalburg Woods",
    "Slateport City",
    "Rustboro Gym",
    "Littleroot Town",
    "Oldale Town",
];
pub const CASES: [&str; 2] = ["warp_to_warp", "intermediate_to_adjacent"];

fn gen_grid(rng: &mut Rng) -> TileGrid {
    let mut g = TileGrid::new(20, 16);
    for r in 0..16 {
        for c in 0..20 {
            if rng.chance(0.18) {
                g.at_mut(c, r).wall = true;
            }
        }
    }
    // a few one-way ledges
    for _ in 0..4 {
        let (c, r) = (rng.below(20) as u32, rng.below(16) as u32);
        if !g.at(c, r).wall {
            g.at_mut(c, r).ledge = Some(Dir::Down);
        }
    }
    g
}

fn passable(g: &TileGrid, c: u32, r: u32) -> bool {
    !g.at(c, r).wall
}

/// Reference BFS under the same movement rules.
pub fn bfs_len(g: &TileGrid, s: (u32, u32), t: (u32, u32)) -> Option<usize> {
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut q = VecDeque::new();
    q.push_back((s, 0usize));
    seen.insert(s);
    while let Some((p, d)) = q.pop_front() {
        if p == t {
            return Some(d);
        }
        for dir in [Dir::Up, Dir::Down, Dir::Left, Dir::Right] {
            let (dx, dy) = dir.delta();
            let (nc, nr) = (p.0 as i32 + dx, p.1 as i32 + dy);
            if !g.inside(nc, nr) {
                continue;
            }
            let n = (nc as u32, nr as u32);
            if !passable(g, n.0, n.1) || seen.contains(&n) {
                continue;
            }
            if let Some(ld) = g.at(n.0, n.1).ledge {
                if ld != dir {
                    continue;
                }
            }
            seen.insert(n);
            q.push_back((n, d + 1));
        }
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct MiniResult {
    pub cases: usize,
    pub exact: usize,
    pub mean_clamped_progress: f64,
    pub mean_expert_norm_distance: f64,
    pub buttons_pressed: usize,
    pub failure_tags: Vec<String>,
}

pub fn run_pathfinding_mini(seed: u64, per_map_case: usize) -> MiniResult {
    let mut rng = Rng::new(seed);
    let mut res = MiniResult::default();
    let (mut prog_sum, mut norm_sum) = (0.0f64, 0.0f64);
    let none: HashSet<(u32, u32)> = HashSet::new();
    for map in MAPS {
        for case in CASES {
            let mut made = 0;
            let mut guard = 0;
            while made < per_map_case && guard < 500 {
                guard += 1;
                let g = gen_grid(&mut rng);
                let (s, t) = (
                    (rng.below(20) as u32, rng.below(16) as u32),
                    (rng.below(20) as u32, rng.below(16) as u32),
                );
                if !passable(&g, s.0, s.1) || !passable(&g, t.0, t.1) || s == t {
                    continue;
                }
                // intermediate_to_adjacent: the goal is a passable cell next to the waypoint `t`
                let goal = if case == "intermediate_to_adjacent" {
                    let (dx, dy) = [(0i32, 1i32), (1, 0), (0, -1), (-1, 0)][rng.below(4)];
                    let (nc, nr) = (t.0 as i32 + dx, t.1 as i32 + dy);
                    if !g.inside(nc, nr) || !passable(&g, nc as u32, nr as u32) {
                        continue;
                    }
                    (nc as u32, nr as u32)
                } else {
                    t
                };
                if goal == s {
                    continue;
                }
                let expert = match bfs_len(&g, s, goal) {
                    Some(d) if d >= 3 => d,
                    _ => continue,
                };
                made += 1;
                res.cases += 1;
                let plan = local_astar(
                    &g,
                    s,
                    goal,
                    QuotaMode::SafeDetourD,
                    &[],
                    &none,
                    &none,
                    &none,
                );
                match plan {
                    Some(p) => {
                        let steps = p.steps();
                        res.buttons_pressed += steps;
                        let progress = 1.0f64;
                        prog_sum += progress;
                        norm_sum += steps as f64 / expert as f64;
                        if steps == expert && p.cells.last() == Some(&goal) {
                            res.exact += 1;
                        } else {
                            res.failure_tags.push(format!("{map}/{case}:suboptimal"));
                        }
                    }
                    None => {
                        res.failure_tags.push(format!("{map}/{case}:no_path"));
                    }
                }
            }
        }
    }
    let n = res.cases.max(1) as f64;
    res.mean_clamped_progress = prog_sum / n;
    res.mean_expert_norm_distance = norm_sum / n;
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn astar_matches_bfs_on_synthetic_maps() {
        let r = run_pathfinding_mini(20260501, 5);
        assert_eq!(r.cases, 6 * 2 * 5);
        assert_eq!(r.exact, r.cases, "{:?}", r.failure_tags);
        assert!((r.mean_expert_norm_distance - 1.0).abs() < 1e-9);
    }
}
