//! Layer 2: Unified Score Dynamics (SDS) Navigation & Arbitration Engine (`premium-discount-sds`).
//!
//! Replaces legacy 18-tier `if/else` navigation waterfalls with:
//!   1. Pure L0 reachable candidate enumeration (`SdsCand`).
//!   2. Single continuous utility matrix `M[Intent][Candidate]`, modulated by per-(map, component_id)
//!      online `Ledger` progress/rejection baselines (`WriteMode::ExactKey`, `MinObs::new(2, 0, 0)`).
//!   3. `double_center_with_none` + `lapjv_max` (with raw `lapjv_max` fallback).
//!   4. `route::route(Situation)` closed-loop topology routing & `CrossTestimony` tie signal.

use crate::world_nav::{
    astar_exact_field, DynamicEdge, DynamicEdgeKind, DynamicWorldGraph, ExploreGoal, LiveMapData,
};
use pp_types::Button;
use premium_discount_sds::matrix::{double_center_with_none, ABSENT};
use premium_discount_sds::route::{route, Routing, Situation, Testimony};
use premium_discount_sds::{lapjv_max, Ledger, MinObs, Scope, WriteMode};
use std::collections::{HashSet, VecDeque};

/// Minimum continuous row weight required for a row to participate in `double_center_with_none`.
/// Prevents near-zero urgency rows from distorting global/column mean statistics.
pub const TAU_ACTIVE: f32 = 0.08;

#[derive(Debug, Clone)]
pub struct SdsChoiceSnapshot {
    pub scope_primary: String,
    pub cand_key: String,
}

#[derive(Debug)]
pub struct SdsNavState {
    pub ledger: Ledger<()>,
    pub last_choice: Option<SdsChoiceSnapshot>,
    pub last_routing: Option<Routing>,
    pub last_tie_gap: f32,
}

impl Default for SdsNavState {
    fn default() -> Self {
        Self::new()
    }
}

impl SdsNavState {
    fn make_ledger() -> Ledger<()> {
        let mut ledger = Ledger::in_memory("pokepilot_nav");
        // Isolate each `(map#component_id, candidate)` scope cleanly (`0` disables Primary/Global backoff)
        ledger.set_write_mode(WriteMode::ExactKey);
        ledger.set_min_obs("nav_cand", MinObs::new(2, 0, 0));
        ledger.set_min_obs("nav_edge", MinObs::new(2, 0, 0));
        ledger
    }

    pub fn new() -> Self {
        Self {
            ledger: Self::make_ledger(),
            last_choice: None,
            last_routing: None,
            last_tie_gap: 1.0,
        }
    }

    pub fn reset_on_epoch(&mut self) {
        self.ledger = Self::make_ledger();
        self.last_choice = None;
        self.last_routing = None;
        self.last_tie_gap = 1.0;
    }

    pub fn record_selected(&mut self, scope_primary: String, cand_key: String) {
        self.last_choice = Some(SdsChoiceSnapshot {
            scope_primary,
            cand_key,
        });
    }

    pub fn observe_outcome(&mut self, progressed: bool, prev_map: &str, cur_map: &str) {
        let Some(snap) = self.last_choice.take() else {
            return;
        };
        let sc = Scope::new("nav_cand", &snap.scope_primary, &snap.cand_key);
        self.ledger.record_seen(&sc, &snap.cand_key);
        if progressed {
            self.ledger.record_baseline(&sc, "progress", 1.0);
        } else {
            self.ledger.record_reject(&sc, &snap.cand_key, "no_progress");
            self.ledger.record_baseline(&sc, "progress", 0.0);
        }
        if !prev_map.is_empty() && !cur_map.is_empty() && prev_map != cur_map {
            let esc = Scope::new("nav_edge", &snap.scope_primary, "");
            self.ledger.record_transition(&esc, prev_map, cur_map);
        }
    }

    pub fn candidate_sds_adjustment(&self, scope_primary: &str, cand_key: &str) -> (f32, f32) {
        let sc = Scope::new("nav_cand", scope_primary, cand_key);
        let reject_rate = self
            .ledger
            .learned_specificity(&sc, cand_key)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let mult = (1.0 - 0.85 * reject_rate).clamp(0.15, 1.0);
        let friction = self
            .ledger
            .baseline(&sc, "progress")
            .filter(|b| b.n >= 2 && b.mean < 0.20)
            .map(|b| 0.35 * (1.0 - b.mean) * ((b.n as f32).min(6.0) / 6.0))
            .unwrap_or(0.0);
        (mult, friction)
    }
}

/// Walkable connected-component ID anchored at `map.player` so split maps (`Route104`, gyms) isolate Ledger scopes.
pub fn compute_component_id(map: &LiveMapData) -> u32 {
    let w = map.width.max(0);
    let h = map.height.max(0);
    if w == 0 || h == 0 {
        return 0;
    }
    let (sx, sy) = map.player;
    if sx < 0 || sy < 0 || sx >= w || sy >= h {
        return 0;
    }
    let mut visited = vec![false; (w * h) as usize];
    let mut q = VecDeque::new();
    let idx = |x: i32, y: i32| (y * w + x) as usize;
    visited[idx(sx, sy)] = true;
    q.push_back((sx, sy));
    let mut min_pt = (sx, sy);
    while let Some((cx, cy)) = q.pop_front() {
        if (cy, cx) < (min_pt.1, min_pt.0) {
            min_pt = (cx, cy);
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (cx + dx, cy + dy);
            if nx >= 0 && ny >= 0 && nx < w && ny < h {
                let ui = idx(nx, ny);
                if !visited[ui] && map.cell(nx, ny).is_some_and(LiveMapData::is_walkable_tile) {
                    visited[ui] = true;
                    q.push_back((nx, ny));
                }
            }
        }
    }
    (min_pt.1.max(0) as u32) * 1024 + (min_pt.0.max(0) as u32)
}

#[derive(Debug, Clone)]
pub struct SdsDecisionCtx<'a> {
    pub avoid_grass: bool,
    pub heal_urgency: f32,
    pub shop_urgency: f32,
    pub row_boost: [f32; 6],
    pub hp_ratio: f32,
    pub recovery_target: Option<&'a str>,
    pub macro_target: Option<&'a str>,
    pub room_exit_blocked: bool,
    pub allow_wall_sweep: bool,
    pub party_lv: u32,
    pub caps: Option<&'a crate::macro_planner::PlayerCapabilities>,
}

#[derive(Debug, Clone)]
enum CandKind {
    HealCounter,
    ShopCounter,
    InteractObj {
        is_stationary_item: bool,
        is_trainer: bool,
        is_wandering: bool,
    },
    HmObstacle,
    InteractWall,
    GrassTile {
        heat: f32,
    },
    Edge {
        edge: DynamicEdge,
        tile: (i32, i32),
        is_entry: bool,
        d_heal: usize,
        d_mart: usize,
        d_unvis: usize,
        d_pend: usize,
        d_ep: usize,
        d_arena_retreat: usize,
        d_recovery: usize,
        d_macro: usize,
        d_grass: usize,
    },
}

#[derive(Debug, Clone)]
struct SdsCand {
    key: String,
    goal: ExploreGoal,
    kind: CandKind,
    path_len: usize,
}

fn enumerate_candidates(
    graph: &DynamicWorldGraph,
    map: &LiveMapData,
    ctx: &SdsDecisionCtx<'_>,
) -> Vec<SdsCand> {
    let mut cands = Vec::new();
    let eff_blk = graph.effective_blocked_tiles();
    let entry = graph.entry_tile.get(&map.map_key).copied();
    let grind_mode = graph.any_arena_needs_grind(ctx.party_lv);

    // 1. Heal counter attendant
    if map.is_ground_service_facility() && !graph.non_heal_hubs.contains(&map.map_key) {
        for o in map.real_objects() {
            let key = format!("heal:{}:{},{}", map.map_key, o.x, o.y);
            if map.is_north_counter_attendant(o) {
                if let Some(p) = astar_exact_field(
                    map,
                    (o.x, o.y + 2),
                    &graph.virtual_obstacles,
                    ctx.avoid_grass,
                    Some(&graph.visit_heat),
                    Some(&graph.blocked_moves),
                ) {
                    cands.push(SdsCand {
                        key: key.clone(),
                        goal: ExploreGoal::Interact {
                            target: (o.x, o.y + 2),
                            face: Button::Up,
                            key,
                        },
                        kind: CandKind::HealCounter,
                        path_len: p.len(),
                    });
                } else if map.cell(o.x, o.y + 2) == Some('N') {
                    let mut wait_picked = false;
                    for (wx, wy) in [(o.x - 1, o.y + 2), (o.x + 1, o.y + 2), (o.x, o.y + 3)] {
                        if (wx, wy) != map.player
                            && map.cell(wx, wy).is_some_and(LiveMapData::is_walkable_tile)
                        {
                            if let Some(p) = astar_exact_field(
                                map,
                                (wx, wy),
                                &graph.virtual_obstacles,
                                ctx.avoid_grass,
                                Some(&graph.visit_heat),
                                Some(&graph.blocked_moves),
                            ) {
                                cands.push(SdsCand {
                                    key: key.clone(),
                                    goal: ExploreGoal::WalkTile { target: (wx, wy) },
                                    kind: CandKind::HealCounter,
                                    path_len: p.len(),
                                });
                                wait_picked = true;
                                break;
                            }
                        }
                    }
                    if !wait_picked {
                        for (wx, wy) in [(o.x - 1, o.y + 2), (o.x + 1, o.y + 2), (o.x, o.y + 3)] {
                            if map.cell(wx, wy).is_some_and(LiveMapData::is_walkable_tile) {
                                cands.push(SdsCand {
                                    key: key.clone(),
                                    goal: ExploreGoal::WalkTile { target: (wx, wy) },
                                    kind: CandKind::HealCounter,
                                    path_len: 1,
                                });
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Shop counter attendant
    if map.has_shop_counter() {
        for o in map.real_objects() {
            if map.is_shop_counter_attendant(o) {
                for (dx, dy, face) in [(2, 0, Button::Left), (0, 2, Button::Up), (-2, 0, Button::Right)] {
                    let (tx, ty) = (o.x + dx, o.y + dy);
                    if map.cell(tx, ty).is_some_and(LiveMapData::is_walkable_tile) {
                        if let Some(p) = astar_exact_field(
                            map,
                            (tx, ty),
                            &graph.virtual_obstacles,
                            ctx.avoid_grass,
                            Some(&graph.visit_heat),
                            Some(&graph.blocked_moves),
                        ) {
                            let key = format!("shop:{}:{},{}", map.map_key, o.x, o.y);
                            cands.push(SdsCand {
                                key: key.clone(),
                                goal: ExploreGoal::Interact {
                                    target: (tx, ty),
                                    face,
                                    key,
                                },
                                kind: CandKind::ShopCounter,
                                path_len: p.len(),
                            });
                            break;
                        }
                    }
                }
            }
        }
    }

    // 3. Uninteracted objects (items, NPCs, trainers) — keep up to 8 closest
    let solid_set: HashSet<(i32, i32)> = map.solid_obstacles().iter().map(|s| (s.x, s.y)).collect();
    let mut obj_cands: Vec<(usize, SdsCand)> = Vec::new();
    for o in map.real_objects() {
        if ctx.caps.is_some_and(|caps| caps.is_hm_obstacle_ready(o)) {
            continue;
        }
        let key = DynamicWorldGraph::obj_key(&map.map_key, o);
        if graph.interacted_keys.contains(&key) {
            continue;
        }
        let is_stationary_item = o.movement_type == "MOVEMENT_TYPE_NONE"
            || o.graphics_id.contains("BALL")
            || o.graphics_id.contains("BAG");
        let is_trainer = o.trainer_type != "TRAINER_TYPE_NONE" && !o.trainer_type.is_empty();
        let is_wandering = o.movement_type.contains("WANDER") || o.movement_type.contains("WALK");
        let mut best_for_o: Option<(usize, SdsCand)> = None;
        for (dx, dy, face) in [(0, 1, Button::Up), (0, -1, Button::Down), (-1, 0, Button::Right), (1, 0, Button::Left)] {
            let (ax, ay) = (o.x + dx, o.y + dy);
            if solid_set.contains(&(ax, ay)) || !map.cell(ax, ay).is_some_and(LiveMapData::is_walkable_tile) {
                continue;
            }
            if let Some(p) = astar_exact_field(
                map,
                (ax, ay),
                &eff_blk,
                ctx.avoid_grass,
                Some(&graph.visit_heat),
                Some(&graph.blocked_moves),
            ) {
                let d = p.len();
                if best_for_o.as_ref().is_none_or(|(bd, _)| d < *bd) {
                    best_for_o = Some((
                        d,
                        SdsCand {
                            key: key.clone(),
                            goal: ExploreGoal::Interact {
                                target: (ax, ay),
                                face,
                                key: key.clone(),
                            },
                            kind: CandKind::InteractObj {
                                is_stationary_item,
                                is_trainer,
                                is_wandering,
                            },
                            path_len: d,
                        },
                    ));
                }
            }
        }
        if let Some(hit) = best_for_o {
            obj_cands.push(hit);
        }
    }
    obj_cands.sort_by_key(|(d, _)| *d);
    cands.extend(obj_cands.into_iter().take(8).map(|(_, c)| c));

    // 3b. HM-ready obstacles (Cuttable Trees, Breakable Rocks, Strength Boulders, Kecleon)
    if let Some(caps) = ctx.caps {
        for o in map.solid_obstacles() {
            if !caps.is_hm_obstacle_ready(o) {
                continue;
            }
            let key = DynamicWorldGraph::obj_key(&map.map_key, o);
            if graph.interacted_keys.contains(&key) {
                continue;
            }
            let mut best_hm: Option<(usize, SdsCand)> = None;
            for (dx, dy, face) in [(0, 1, Button::Up), (0, -1, Button::Down), (-1, 0, Button::Right), (1, 0, Button::Left)] {
                let (ax, ay) = (o.x + dx, o.y + dy);
                if map.cell(ax, ay).is_some_and(LiveMapData::is_walkable_tile) {
                    if let Some(p) = astar_exact_field(
                        map,
                        (ax, ay),
                        &eff_blk,
                        ctx.avoid_grass,
                        Some(&graph.visit_heat),
                        Some(&graph.blocked_moves),
                    ) {
                        let d = p.len();
                        if best_hm.as_ref().is_none_or(|(bd, _)| d < *bd) {
                            best_hm = Some((
                                d,
                                SdsCand {
                                    key: key.clone(),
                                    goal: ExploreGoal::Interact {
                                        target: (ax, ay),
                                        face,
                                        key: key.clone(),
                                    },
                                    kind: CandKind::HmObstacle,
                                    path_len: d,
                                },
                            ));
                        }
                    }
                }
            }
            if let Some((_, c)) = best_hm {
                cands.push(c);
            }
        }
    }

    // 4. North-wall fixtures (small rooms, NOT gated on `active_objects().is_empty()`)
    if map.connections.is_empty()
        && !map.has_service_counter()
        && (map.width * map.height) <= 120
        && !graph.wall_swept_maps.contains(&map.map_key)
        && (ctx.allow_wall_sweep || ctx.room_exit_blocked)
    {
        let mut wall_cands: Vec<(usize, SdsCand)> = Vec::new();
        for y in 1..map.height {
            for x in 0..map.width {
                let is_north_wall = map.cell(x, y - 1) == Some('#')
                    || graph.virtual_obstacles.contains(&(map.map_key.clone(), x, y - 1));
                if map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                    && !graph.virtual_obstacles.contains(&(map.map_key.clone(), x, y))
                    && is_north_wall
                {
                    let key = format!("wall:{}:{x},{y}", map.map_key);
                    if !graph.interacted_keys.contains(&key) {
                        if let Some(p) = astar_exact_field(
                            map,
                            (x, y),
                            &graph.virtual_obstacles,
                            ctx.avoid_grass,
                            Some(&graph.visit_heat),
                            Some(&graph.blocked_moves),
                        ) {
                            let d = p.len();
                            wall_cands.push((
                                d,
                                SdsCand {
                                    key: key.clone(),
                                    goal: ExploreGoal::Interact {
                                        target: (x, y),
                                        face: Button::Up,
                                        key,
                                    },
                                    kind: CandKind::InteractWall,
                                    path_len: d,
                                },
                            ));
                        }
                    }
                }
            }
        }
        wall_cands.sort_by_key(|(d, _)| *d);
        cands.extend(wall_cands.into_iter().take(3).map(|(_, c)| c));
    }

    // 5. Local tall-grass tiles when grinding
    if grind_mode && !map.connections.is_empty() {
        let mut grass_cands: Vec<(i32, usize, SdsCand)> = Vec::new();
        for y in 0..map.height {
            for x in 0..map.width {
                if map.cell(x, y) == Some('~')
                    && (x, y) != map.player
                    && !eff_blk.contains(&(map.map_key.clone(), x, y))
                {
                    let md = (x - map.player.0).abs() + (y - map.player.1).abs();
                    if (2..=40).contains(&md) {
                        if let Some(p) = astar_exact_field(
                            map,
                            (x, y),
                            &eff_blk,
                            false,
                            Some(&graph.visit_heat),
                            Some(&graph.blocked_moves),
                        ) {
                            let heat = graph
                                .visit_heat
                                .get(&(map.map_key.clone(), x, y))
                                .copied()
                                .unwrap_or(0.0);
                            grass_cands.push((
                                (heat * 10.0) as i32,
                                p.len(),
                                SdsCand {
                                    key: format!("grass:{}:{x},{y}", map.map_key),
                                    goal: ExploreGoal::WalkTile { target: (x, y) },
                                    kind: CandKind::GrassTile { heat },
                                    path_len: p.len(),
                                },
                            ));
                        }
                    }
                }
            }
        }
        grass_cands.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        cands.extend(grass_cands.into_iter().take(2).map(|(_, _, c)| c));
    }

    // 6. All reachable non-blocked outgoing portal edges
    let cur_edges = graph.edges.get(&map.map_key).cloned().unwrap_or_default();
    for e in cur_edges {
        if graph.blocked_edges.contains(&e.edge_id) {
            continue;
        }
        let Some(g) = graph.resolve_edge_goal(map, &e) else {
            continue;
        };
        let tile = match &g {
            ExploreGoal::TraverseEdge { tile, .. } => *tile,
            _ => continue,
        };
        let path_opt = astar_exact_field(
            map,
            tile,
            &eff_blk,
            ctx.avoid_grass,
            Some(&graph.visit_heat),
            Some(&graph.blocked_moves),
        )
        .or_else(|| {
            let empty = HashSet::new();
            (eff_blk.is_empty()).then_some(())?;
            astar_exact_field(map, tile, &empty, false, None, None)
        });
        let Some(path) = path_opt else {
            continue;
        };
        let is_entry = entry.is_some_and(|ep| (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs() <= 3);
        let dk = e.dest_key.as_str();
        let d_heal = graph.hops_to_heal_hub(dk);
        let d_mart = graph.hops_to_mart_hub(dk);
        let d_unvis = graph.bfs_hops_to_pred(dk, |k| {
            graph.visit_counts.get(k).copied().unwrap_or(0) == 0
                && !graph.arena_needs_grind(k, ctx.party_lv)
                && !graph.completed_map_keys.contains(k)
                && !graph.cleared_minor_rooms.contains(k)
                && !graph.service_maps.contains(k)
        });
        let d_pend = graph.bfs_hops_to_pred(dk, |k| {
            graph.pending_object_maps.contains(k)
                && !graph.arena_needs_grind(k, ctx.party_lv)
                && !graph.service_maps.contains(k)
                && !graph.cleared_minor_rooms.contains(k)
        });
        let d_ep = graph.bfs_hops_to_pred(dk, |k| {
            !graph.epoch_visited.contains(k)
                && !graph.arena_needs_grind(k, ctx.party_lv)
                && !graph.cleared_minor_rooms.contains(k)
        });
        let d_arena_retreat = graph.bfs_hops_to_pred(dk, |k| {
            graph.arena_retreat_maps.contains(k)
                && !graph.completed_map_keys.contains(k)
                && !graph.arena_needs_grind(k, ctx.party_lv)
        });
        let d_recovery = ctx
            .recovery_target
            .filter(|t| !t.is_empty())
            .map_or(99, |t| graph.bfs_hops_to_pred(dk, |k| k == t));
        let d_macro = ctx
            .macro_target
            .filter(|t| !t.is_empty())
            .map_or(99, |t| graph.bfs_hops_to_pred(dk, |k| k == t));
        let d_grass = if grind_mode {
            graph.bfs_hops_to_pred(dk, |k| graph.grass_maps.contains(k) && !graph.arena_maps.contains(k))
        } else {
            99
        };
        cands.push(SdsCand {
            key: e.edge_id.clone(),
            goal: g,
            kind: CandKind::Edge {
                tile,
                edge: e,
                is_entry,
                d_heal,
                d_mart,
                d_unvis,
                d_pend,
                d_ep,
                d_arena_retreat,
                d_recovery,
                d_macro,
                d_grass,
            },
            path_len: path.len(),
        });
    }

    cands
}

/// Choose next `ExploreGoal` using continuous matrix utilities, `Ledger`, `double_center_with_none`, `lapjv`, and `route`.
pub fn select_goal_sds(
    graph: &DynamicWorldGraph,
    sds: &mut SdsNavState,
    map: &LiveMapData,
    ctx: &SdsDecisionCtx<'_>,
) -> Option<(ExploreGoal, String, Routing, f32)> {
    let cands = enumerate_candidates(graph, map, ctx);
    if cands.is_empty() {
        return None;
    }

    let comp_id = compute_component_id(map);
    let scope_primary = format!("{}#c{}", map.map_key, comp_id);

    let edge_count = cands
        .iter()
        .filter(|c| matches!(c.kind, CandKind::Edge { .. }))
        .count();
    let distinct_warps = cands
        .iter()
        .filter_map(|c| match &c.kind {
            CandKind::Edge { edge, .. } if matches!(edge.kind, DynamicEdgeKind::Warp { .. }) => {
                Some(edge.dest_key.as_str())
            }
            _ => None,
        })
        .collect::<HashSet<_>>()
        .len();
    let is_town_hub = !map.connections.is_empty() && distinct_warps >= 4;
    let in_service = map.has_service_counter();
    let in_arena = map.is_trainer_arena();
    let is_leaf = map.connections.is_empty() || edge_count <= 1;
    let is_passthrough_dungeon =
        map.connections.is_empty() && (map.width * map.height) > 200 && !in_arena && !in_service;
    let grind_mode = graph.any_arena_needs_grind(ctx.party_lv);
    let cur_heal_hops = graph.hops_to_heal_hub(&map.map_key);
    let cur_d_mart = graph.hops_to_mart_hub(&map.map_key);
    let cur_d_recovery = ctx
        .recovery_target
        .filter(|t| !t.is_empty())
        .map_or(99, |t| graph.bfs_hops_to_pred(&map.map_key, |k| k == t));
    let cur_d_arena_retreat = graph.bfs_hops_to_pred(&map.map_key, |k| {
        graph.arena_retreat_maps.contains(k)
            && !graph.completed_map_keys.contains(k)
            && !graph.arena_needs_grind(k, ctx.party_lv)
    });
    let cur_d_grass = if grind_mode {
        graph.bfs_hops_to_pred(&map.map_key, |k| {
            graph.grass_maps.contains(k) && !graph.arena_maps.contains(k)
        })
    } else {
        99
    };
    let cur_d_macro = ctx
        .macro_target
        .filter(|t| !t.is_empty())
        .map_or(99, |t| graph.bfs_hops_to_pred(&map.map_key, |k| k == t));
    let cur_d_unvis = graph.bfs_hops_to_pred(&map.map_key, |k| {
        graph.visit_counts.get(k).copied().unwrap_or(0) == 0
            && !graph.arena_needs_grind(k, ctx.party_lv)
            && !graph.completed_map_keys.contains(k)
            && !graph.cleared_minor_rooms.contains(k)
            && !graph.service_maps.contains(k)
    });
    let cur_d_pend = graph.bfs_hops_to_pred(&map.map_key, |k| {
        graph.pending_object_maps.contains(k)
            && !graph.arena_needs_grind(k, ctx.party_lv)
            && !graph.service_maps.contains(k)
            && !graph.cleared_minor_rooms.contains(k)
    });
    let cur_d_ep = graph.bfs_hops_to_pred(&map.map_key, |k| {
        !graph.epoch_visited.contains(k)
            && !graph.arena_needs_grind(k, ctx.party_lv)
            && !graph.cleared_minor_rooms.contains(k)
    });
    let (
        mut min_d_heal,
        mut min_d_mart,
        mut min_d_recovery,
        mut min_d_arena_retreat,
        mut min_d_grass,
        mut min_d_macro,
        mut min_d_unvis,
        mut min_d_pend,
        mut min_d_ep,
    ) = (99usize, 99usize, 99usize, 99usize, 99usize, 99usize, 99usize, 99usize, 99usize);
    for cand in &cands {
        if let CandKind::Edge {
            d_heal,
            d_mart,
            d_unvis,
            d_pend,
            d_ep,
            d_arena_retreat,
            d_recovery,
            d_macro,
            d_grass,
            ..
        } = &cand.kind
        {
            min_d_heal = min_d_heal.min(*d_heal);
            min_d_mart = min_d_mart.min(*d_mart);
            min_d_recovery = min_d_recovery.min(*d_recovery);
            min_d_arena_retreat = min_d_arena_retreat.min(*d_arena_retreat);
            min_d_grass = min_d_grass.min(*d_grass);
            min_d_macro = min_d_macro.min(*d_macro);
            min_d_unvis = min_d_unvis.min(*d_unvis);
            min_d_pend = min_d_pend.min(*d_pend);
            min_d_ep = min_d_ep.min(*d_ep);
        }
    }
    let valid_hop = |cur_d: usize, d: usize, min_d: usize| -> bool {
        cur_d > 0 && d < 99 && (d < cur_d || (min_d == cur_d && d == cur_d))
    };
    let has_valid_heal_hub = graph.has_valid_heal_hub();
    let entry = graph.entry_tile.get(&map.map_key).copied();
    let obj_count = cands
        .iter()
        .filter(|c| matches!(c.kind, CandKind::InteractObj { .. }))
        .count();

    let num_cols = cands.len();
    let mut raw = vec![vec![ABSENT; num_cols]; 6];

    let hu = ctx.heal_urgency.clamp(0.0, 1.0);
    let su = ctx.shop_urgency.clamp(0.0, 1.0);
    let is_heal_interior =
        map.is_ground_service_facility() && !graph.non_heal_hubs.contains(&map.map_key);
    let inside_topup = if is_heal_interior && ctx.hp_ratio < 0.90 {
        ((0.92 - ctx.hp_ratio) / 0.35).clamp(0.45, 1.0)
    } else {
        0.0
    };
    let eff_hu = hu.max(inside_topup);
    let eff_su = (su * (1.0 - eff_hu)).clamp(0.0, 1.0);
    let service_interior_f = in_service as u8 as f32;
    let arena_f = (grind_mode
        || ctx.recovery_target.is_some()
        || !graph.arena_retreat_maps.is_empty()
        || (in_arena && !graph.completed_map_keys.contains(&map.map_key))) as u8 as f32;
    let has_macro_f = ctx
        .macro_target
        .is_some_and(|t| !t.is_empty() && t != map.map_key.as_str()) as u8 as f32;
    let macro_is_arena_f = ctx
        .macro_target
        .is_some_and(|t| graph.arena_maps.contains(t)) as u8 as f32;
    let arena_macro_damp = 1.0 - 0.55 * arena_f * (1.0 - macro_is_arena_f);
    let svc_exit_boost = service_interior_f * (1.0 - eff_hu) * (1.0 - eff_su);

    let row_weights = [
        (eff_hu + ctx.row_boost[0]).clamp(0.0, 1.0),
        (0.88 * eff_su + ctx.row_boost[1] * (1.0 - eff_hu)).clamp(0.0, 0.96),
        ((0.98 * arena_f + ctx.row_boost[2]) * (1.0 - eff_hu) * (1.0 - 0.65 * eff_su)).clamp(0.0, 1.0),
        ((0.92 + ctx.row_boost[3]) * (1.0 - 0.78 * eff_hu) * (1.0 - service_interior_f)).clamp(0.0, 1.0),
        (0.88 * (1.0 - 0.72 * eff_hu) + 0.10 * svc_exit_boost + ctx.row_boost[4] * (1.0 - 0.72 * eff_hu))
            .clamp(0.0, 1.0),
        ((0.94 * has_macro_f + ctx.row_boost[5]) * (1.0 - eff_hu) * arena_macro_damp * has_macro_f)
            .clamp(0.0, 0.98),
    ];

    for (c_idx, cand) in cands.iter().enumerate() {
        // Row 0: Heal
        if row_weights[0] >= TAU_ACTIVE {
            let v0 = match &cand.kind {
                CandKind::HealCounter => 1.00,
                CandKind::Edge {
                    edge,
                    is_entry,
                    d_heal,
                    ..
                } => {
                    let is_border_f = matches!(edge.kind, DynamicEdgeKind::Border { .. }) as u8 as f32;
                    let vc = graph.visit_counts.get(&edge.dest_key).copied().unwrap_or(0);
                    let open_f = (!graph.cleared_minor_rooms.contains(&edge.dest_key)) as u8 as f32;
                    let is_entry_f = (*is_entry) as u8 as f32;
                    let unvis_strict = 1.0 / (1.0 + 12.0 * vc as f32);
                    let far_hub_f = ((cur_heal_hops.min(4) as f32 - 1.0) / 2.0).clamp(0.0, 1.0);
                    let f_known_heal = (valid_hop(cur_heal_hops, *d_heal, min_d_heal) as u8 as f32)
                        * (0.90 + 0.06 * eff_hu.max(0.25))
                        / (1.0 + 0.35 * (*d_heal + 1) as f32);
                    let f_town_discover = (is_town_hub as u8 as f32)
                        * (1.0 - is_border_f)
                        * unvis_strict
                        * open_f
                        * 0.64
                        * (-(cand.path_len as f32) / 60.0).exp();
                    let f_no_hub_discover = (!has_valid_heal_hub as u8 as f32)
                        * (1.0 - is_border_f)
                        * unvis_strict
                        * open_f
                        * 0.58
                        / (1.0 + 0.015 * cand.path_len as f32);
                    let f_border_discover = is_border_f
                        * unvis_strict
                        * (1.0 - is_entry_f)
                        * ((cand.path_len <= 60) as u8 as f32)
                        * (0.20 + 0.28 * far_hub_f);
                    let s0 = f_known_heal
                        .max(f_town_discover)
                        .max(f_no_hub_discover)
                        .max(f_border_discover);
                    if s0 > 0.10 { s0 } else { ABSENT }
                }
                _ => ABSENT,
            };
            raw[0][c_idx] = v0;
        }

        // Row 1: Shop
        if row_weights[1] >= TAU_ACTIVE {
            raw[1][c_idx] = match &cand.kind {
                CandKind::ShopCounter => 1.00,
                CandKind::Edge { d_mart, .. } if valid_hop(cur_d_mart, *d_mart, min_d_mart) => {
                    0.85 / (1.0 + 0.35 * (*d_mart + 1) as f32)
                }
                _ => ABSENT,
            };
        }

        // Row 2: Arena retreat / Post-whiteout recovery / Grind
        if row_weights[2] >= TAU_ACTIVE {
            let v2 = match &cand.kind {
                CandKind::GrassTile { heat } if grind_mode => {
                    0.95 / (1.0 + 0.025 * cand.path_len as f32 + 0.12 * heat)
                }
                CandKind::InteractObj { .. }
                    if !grind_mode && in_arena && !graph.completed_map_keys.contains(&map.map_key) =>
                {
                    0.98 / (1.0 + 0.005 * cand.path_len as f32)
                }
                CandKind::Edge {
                    edge,
                    d_recovery,
                    d_arena_retreat,
                    d_grass,
                    ..
                } => {
                    let suppressed = graph.arena_needs_grind(&edge.dest_key, ctx.party_lv);
                    if suppressed {
                        ABSENT
                    } else if grind_mode {
                        let vc = graph.visit_counts.get(&edge.dest_key).copied().unwrap_or(0);
                        let is_border_f = matches!(edge.kind, DynamicEdgeKind::Border { .. }) as u8 as f32;
                        let f_grass_hop = (valid_hop(cur_d_grass, *d_grass, min_d_grass) as u8 as f32)
                            * 0.85
                            / (1.0 + 0.25 * (*d_grass + 1) as f32);
                        let f_border_unvis = is_border_f * ((vc == 0) as u8 as f32) * 0.60;
                        let s2 = f_grass_hop.max(f_border_unvis);
                        if s2 > 0.01 { s2 } else { ABSENT }
                    } else {
                        let f_rec = (valid_hop(cur_d_recovery, *d_recovery, min_d_recovery) as u8 as f32)
                            * 0.98
                            / (1.0 + 0.03 * (*d_recovery) as f32);
                        let f_ret = (valid_hop(cur_d_arena_retreat, *d_arena_retreat, min_d_arena_retreat) as u8 as f32)
                            * 0.97
                            / (1.0 + 0.03 * (*d_arena_retreat) as f32);
                        let s2 = f_rec.max(f_ret);
                        if s2 > 0.01 { s2 } else { ABSENT }
                    }
                }
                _ => ABSENT,
            };
            raw[2][c_idx] = v2;
        }

        // Row 3: Interact, HM Obstacles & Room Sweep (suppressed in service interiors by row_weights[3])
        if row_weights[3] >= TAU_ACTIVE {
            raw[3][c_idx] = match &cand.kind {
                CandKind::HmObstacle => 0.97 / (1.0 + 0.02 * cand.path_len as f32),
                CandKind::InteractWall => {
                    let bonus = 0.80
                        + 0.06 * ((obj_count == 0) as u8 as f32)
                        + 0.12 * (ctx.room_exit_blocked as u8 as f32);
                    bonus / (1.0 + 0.022 * cand.path_len as f32)
                }
                CandKind::InteractObj {
                    is_stationary_item,
                    is_trainer,
                    is_wandering,
                } => {
                    let pen = 0.35 * (*is_wandering as u8 as f32)
                        + 0.20 * ((!in_arena && ctx.avoid_grass && *is_trainer) as u8 as f32);
                    let f_near_item = ((*is_stationary_item && cand.path_len <= 5) as u8 as f32)
                        * 0.96
                        / (1.0 + 0.03 * cand.path_len as f32);
                    let sweep_room_f = (is_leaf && !is_passthrough_dungeon) as u8 as f32;
                    let base_obj = 0.08 + 0.80 * sweep_room_f;
                    let f_obj = base_obj / (1.0 + 0.02 * cand.path_len as f32 + pen);
                    f_near_item.max(f_obj)
                }
                _ => ABSENT,
            };
        }

        // Row 4: Advance Frontier, Pass-Through Traversal & Service Exit (pure continuous feature blend)
        if row_weights[4] >= TAU_ACTIVE {
            if let CandKind::Edge {
                edge,
                tile,
                is_entry,
                d_unvis,
                d_pend,
                d_ep,
                ..
            } = &cand.kind
            {
                let vc = graph.visit_counts.get(&edge.dest_key).copied().unwrap_or(0);
                let is_border_f = matches!(edge.kind, DynamicEdgeKind::Border { .. }) as u8 as f32;
                let is_svc_f = graph.service_maps.contains(&edge.dest_key) as u8 as f32;
                let is_cleared_f = graph.cleared_minor_rooms.contains(&edge.dest_key) as u8 as f32;
                let is_comp_f = graph.completed_map_keys.contains(&edge.dest_key) as u8 as f32;
                let is_entry_f = (*is_entry) as u8 as f32;
                let door_vc = match edge.kind {
                    DynamicEdgeKind::Warp { x, y } => {
                        graph.warp_doorway_visits(&map.map_key, &edge.dest_key, x, y)
                    }
                    DynamicEdgeKind::Border { .. } => 0,
                };
                let is_untried_distinct_door = matches!(edge.kind, DynamicEdgeKind::Warp { .. })
                    && !map.connections.is_empty()
                    && vc > 0
                    && door_vc == 0
                    && !*is_entry
                    && edge.dest_key != graph.prev_map
                    && is_svc_f < 0.5
                    && is_cleared_f < 0.5;
                let eff_vc = if is_untried_distinct_door { 0 } else { vc };

                let sup_f = (!graph.arena_needs_grind(&edge.dest_key, ctx.party_lv)) as u8 as f32;
                let svc_int_exit_f = service_interior_f * (1.0 - eff_hu) * (1.0 - eff_su);
                let bottom_warp_f = match edge.kind {
                    DynamicEdgeKind::Warp { y, .. } if y >= map.height - 2 => 1.0,
                    _ => 0.0,
                };

                let novelty_f = 1.0 / (1.0 + 6.0 * eff_vc as f32);
                let revisit_f = 1.0 - novelty_f;
                let svc_suppress = 1.0 - 0.72 * is_svc_f * (1.0 - eff_hu) * (has_valid_heal_hub as u8 as f32);
                let cleared_suppress = 1.0 - 0.62 * is_cleared_f;
                let entry_factor = 1.0 - 0.35 * is_entry_f;

                let f_town_bldg = (is_town_hub as u8 as f32)
                    * (1.0 - is_border_f)
                    * (1.0 - is_cleared_f)
                    * (1.0 - is_svc_f)
                    * 0.90
                    / (1.0 + 0.0012 * cand.path_len as f32);
                let f_border = is_border_f
                    * (1.0 - is_comp_f)
                    * 0.82
                    / (1.0 + 0.002 * cand.path_len as f32);
                let f_untried_door = (is_untried_distinct_door as u8 as f32)
                    * 0.81
                    / (1.0 + 0.004 * cand.path_len as f32);
                let f_generic_warp = (1.0 - is_border_f)
                    * (1.0 - is_svc_f)
                    * (1.0 - is_cleared_f)
                    * 0.76
                    / (1.0 + 0.004 * cand.path_len as f32);
                let u_novel = novelty_f
                    * f_town_bldg
                        .max(f_border)
                        .max(f_untried_door)
                        .max(f_generic_warp)
                        .max(0.28)
                    * svc_suppress
                    * cleared_suppress
                    * entry_factor;

                let vc_decay = 1.0 + 0.04 * vc.min(6).saturating_sub(1) as f32;
                let m_base = 0.26 / (1.0 + 0.40 * (vc.min(5) + door_vc.min(4)) as f32);
                let m_unvis = (valid_hop(cur_d_unvis, *d_unvis, min_d_unvis) as u8 as f32)
                    * 0.75
                    / (1.0 + 0.08 * (*d_unvis + 1) as f32);
                let m_pend = ((is_svc_f < 0.5 && valid_hop(cur_d_pend, *d_pend, min_d_pend)) as u8 as f32)
                    * 0.60
                    / (1.0 + 0.12 * (*d_pend + 1) as f32)
                    / vc_decay;
                let m_ep = ((is_cleared_f < 0.5 && valid_hop(cur_d_ep, *d_ep, min_d_ep)) as u8 as f32)
                    * 0.54
                    / (1.0 + 0.12 * (*d_ep + 1) as f32)
                    / vc_decay;
                let m_frontier = m_unvis.max(m_pend) * (1.0 - 0.10 * is_entry_f);
                let m_revisit = m_base.max(m_ep) * (1.0 - 0.45 * is_entry_f);
                let u_mhop = revisit_f
                    * m_frontier.max(m_revisit)
                    * (1.0 - 0.65 * is_svc_f.max(is_cleared_f));

                let d_ent_f = entry
                    .map_or(0, |ep| (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs()) as f32;
                let far_exit_f = (d_ent_f >= 10.0) as u8 as f32;
                let u_passthrough = (is_passthrough_dungeon as u8 as f32)
                    * (1.0 - eff_hu)
                    * (1.0 - is_svc_f)
                    * (1.0 - is_cleared_f)
                    * far_exit_f
                    * (0.89 + (d_ent_f * 0.001).min(0.05))
                    / (1.0 + 0.25 * door_vc as f32)
                    / (1.0 + 0.004 * cand.path_len as f32);

                let u_svc_exit = svc_int_exit_f
                    * (0.96 * bottom_warp_f + 0.80 * (1.0 - bottom_warp_f) * is_entry_f);
                let v4 = u_svc_exit.max(
                    (1.0 - service_interior_f) * sup_f * u_novel.max(u_mhop).max(u_passthrough),
                );
                if v4 > 0.01 {
                    raw[4][c_idx] = v4;
                }
            }
        }

        // Row 5: L3 JEV / Capability Macro Directive
        if row_weights[5] >= TAU_ACTIVE {
            if let CandKind::Edge { d_macro, .. } = &cand.kind {
                if valid_hop(cur_d_macro, *d_macro, min_d_macro) {
                    raw[5][c_idx] = 0.94 / (1.0 + 0.08 * (*d_macro + 1) as f32);
                }
            }
        }

        // Apply Row Weight + Per-(map, component_id, cand_key) SDS Ledger Premium/Discount
        let (mult, friction) = sds.candidate_sds_adjustment(&scope_primary, &cand.key);
        for r in 0..6 {
            if row_weights[r] < TAU_ACTIVE {
                raw[r][c_idx] = ABSENT;
                continue;
            }
            let v = raw[r][c_idx];
            if v >= 0.0 && v.is_finite() {
                raw[r][c_idx] = (row_weights[r] * v * mult - friction).clamp(0.01, 1.0);
            }
        }
    }

    // Filter out completely inactive rows so `double_center_with_none` stats only include active intents
    let active_row_ids: Vec<usize> = (0..6)
        .filter(|&r| raw[r].iter().any(|&v| v.is_finite() && v >= 0.0))
        .collect();
    if active_row_ids.is_empty() {
        return None;
    }
    let active_mat: Vec<Vec<f32>> = active_row_ids.iter().map(|&r| raw[r].clone()).collect();
    let centered = double_center_with_none(&active_mat, 0.18);
    let solved_cent = lapjv_max(&centered, -0.5);

    let mut chosen_pair: Option<(usize, usize, f32)> = None;
    for (ai, opt_c) in solved_cent.row_to_col.into_iter().enumerate() {
        if let Some(c_idx) = opt_c {
            let cent_sc = centered[ai][c_idx];
            if cent_sc.is_finite() && cent_sc > -0.5 {
                let r_orig = active_row_ids[ai];
                let comb = active_mat[ai][c_idx] + 0.15 * cent_sc;
                if chosen_pair.as_ref().is_none_or(|(_, _, bc)| comb > *bc) {
                    chosen_pair = Some((r_orig, c_idx, comb));
                }
            }
        }
    }

    // Fallback to raw LAPJV if all candidates dipped below `NONE_CLASS` 0.18 after heavy friction
    let (win_r, win_c) = if let Some((r, c, _)) = chosen_pair {
        (r, c)
    } else {
        let solved = lapjv_max(&active_mat, -0.5);
        let mut best_fb: Option<(usize, usize, f32)> = None;
        for (ai, opt_c) in solved.row_to_col.into_iter().enumerate() {
            if let Some(c_idx) = opt_c {
                let sc = active_mat[ai][c_idx];
                if sc >= 0.0 && best_fb.as_ref().is_none_or(|(_, _, bs)| sc > *bs) {
                    best_fb = Some((active_row_ids[ai], c_idx, sc));
                }
            }
        }
        let Some((r, c, _)) = best_fb else {
            return None;
        };
        (r, c)
    };

    let row_vals = &raw[win_r];
    let top1 = row_vals[win_c];
    let top2 = row_vals
        .iter()
        .enumerate()
        .filter(|&(j, &v)| j != win_c && v.is_finite() && v >= 0.0)
        .map(|(_, &v)| v)
        .fold(0.0f32, f32::max);
    let has_rival = row_vals
        .iter()
        .enumerate()
        .any(|(j, &v)| j != win_c && v.is_finite() && v >= 0.0);
    let top_gap = if has_rival { (top1 - top2).max(0.0) } else { 1.0 };

    let sit = Situation {
        prior_course: true,
        search_area_large: (map.width * map.height) > 200,
        time_to_harm_ms: (ctx.hp_ratio < 0.25).then_some(10.0),
        perception_latency_ms: 20.0,
        input_unstable: ctx.room_exit_blocked,
        interrupt: None,
        testimony: (eff_hu < 0.50 && !is_leaf && num_cols >= 2 && top_gap < 0.035)
            .then_some(Testimony::Tie { top_gap }),
    };
    let routing = route(&sit);
    let winner = &cands[win_c];
    sds.record_selected(scope_primary, winner.key.clone());
    sds.last_routing = Some(routing);
    sds.last_tie_gap = top_gap;
    Some((winner.goal.clone(), winner.key.clone(), routing, top_gap))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_nav::{ObjInfo, WarpInfo};

    fn mk_basic_map(name: &str, rows: &[&str], player: (i32, i32), conns: Vec<&str>) -> LiveMapData {
        use crate::world_nav::ConnInfo;
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let height = grid.len() as i32;
        let width = grid[0].len() as i32;
        LiveMapData {
            location: name.to_string(),
            map_key: LiveMapData::canonical_key(name),
            player,
            grid,
            width,
            height,
            warps: vec![],
            objects: vec![],
            connections: conns
                .into_iter()
                .map(|d| ConnInfo {
                    direction: d.to_string(),
                    map: format!("DEST_{}", d.to_uppercase()),
                })
                .collect(),
        }
    }

    #[test]
    fn rustboro_low_hp_prefers_local_unvisited_town_building_then_local_center() {
        let mut g = DynamicWorldGraph::new();
        let town_rows = [
            "##########",
            "#........#",
            "#..D..D..#",
            "#........#",
            "..........",
            "##########",
        ];
        let mut town = mk_basic_map("RUSTBORO_CITY", &town_rows, (2, 3), vec!["left"]);
        town.warps = vec![
            WarpInfo { x: 3, y: 2, dest_map: "RUSTBORO_CITY_HOUSE1".into() },
            WarpInfo { x: 6, y: 2, dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into() },
        ];
        g.observe_map(&town, 10);
        // Simulate distant 3-hop path back to Petalburg Pokemon Center via DEST_LEFT -> MID_B -> PETALBURG_CENTER
        g.edges.insert(
            "DEST_LEFT".into(),
            vec![DynamicEdge {
                edge_id: "DEST_LEFT->border:south:MID_B".into(),
                dest_key: "MID_B".into(),
                kind: DynamicEdgeKind::Border { dir: "down".into() },
            }],
        );
        g.edges.insert(
            "MID_B".into(),
            vec![DynamicEdge {
                edge_id: "MID_B->warp:0:PETALBURG_CENTER@2,2".into(),
                dest_key: "PETALBURG_CENTER".into(),
                kind: DynamicEdgeKind::Warp { x: 2, y: 2 },
            }],
        );
        g.heal_hubs.insert("PETALBURG_CENTER".into());

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.95,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.45,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 14,
            caps: None,
        };
        // Step 1: Must pick a local unvisited town warp instead of hiking 3 hops back via DEST_LEFT
        let (goal1, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).expect("goal");
        match goal1 {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_ne!(dest_key, "DEST_LEFT", "must inspect local town buildings before 3-hop trek");
            }
            other => panic!("expected edge goal, got {other:?}"),
        }

        // Step 2: Once local Rustboro Pokemon Center is known (1 hop away), it immediately takes priority
        g.heal_hubs.insert("RUSTBOROCITYPOKEMONCENTER1F".into());
        let (goal2, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).expect("goal2");
        match goal2 {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "RUSTBOROCITYPOKEMONCENTER1F");
            }
            other => panic!("expected local pokemon center, got {other:?}"),
        }
    }

    #[test]
    fn ledger_discounts_zero_progress_loop_edges_automatically() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "########",
            "#......#",
            "#......#",
            "########",
        ];
        let mut m = mk_basic_map("LOOP_ROOM", &rows, (2, 1), vec![]);
        m.warps = vec![
            WarpInfo { x: 1, y: 1, dest_map: "MAP_A".into() },
            WarpInfo { x: 6, y: 1, dest_map: "MAP_B".into() },
        ];
        g.observe_map(&m, 5);
        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 12,
            caps: None,
        };
        let (g0, k0, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx).unwrap();
        let d0 = match g0 { ExploreGoal::TraverseEdge { dest_key, .. } => dest_key, _ => panic!() };
        // Reject that chosen edge 3 times for zero progress
        for _ in 0..3 {
            sds.record_selected(format!("{}#c{}", m.map_key, compute_component_id(&m)), k0.clone());
            sds.observe_outcome(false, &m.map_key, &d0);
        }
        let (g1, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx).unwrap();
        let d1 = match g1 { ExploreGoal::TraverseEdge { dest_key, .. } => dest_key, _ => panic!() };
        assert_ne!(d1, d0, "Ledger friction must switch away from zero-progress loop edge");
    }

    #[test]
    fn split_component_ledger_isolates_route104_south_and_north() {
        let rows = [
            "######",
            "#....#",
            "######",
            "#....#",
            "######",
        ];
        let south = mk_basic_map("ROUTE_104", &rows, (2, 3), vec!["down"]);
        let north = mk_basic_map("ROUTE_104", &rows, (2, 1), vec!["up"]);
        let sc_south = format!("{}#c{}", south.map_key, compute_component_id(&south));
        let sc_north = format!("{}#c{}", north.map_key, compute_component_id(&north));
        assert_ne!(sc_south, sc_north);

        let mut sds = SdsNavState::new();
        for _ in 0..4 {
            sds.record_selected(sc_south.clone(), "ROUTE104->warp:0:WOODS".into());
            sds.observe_outcome(false, "ROUTE104", "WOODS");
        }
        let (m_s, f_s) = sds.candidate_sds_adjustment(&sc_south, "ROUTE104->warp:0:WOODS");
        let (m_n, f_n) = sds.candidate_sds_adjustment(&sc_north, "ROUTE104->warp:0:WOODS");
        assert!(m_s < 0.25 && f_s > 0.1, "south component must be discounted");
        assert!((m_n - 1.0).abs() < 1e-6 && f_n == 0.0, "north component must stay completely unpenalized");
    }

    #[test]
    fn brendans_house_2f_with_objects_sweeps_north_wall_before_stairs() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "#########",
            "#......S#",
            "#.......#",
            "#.......#",
            "#########",
        ];
        let mut room = mk_basic_map("BRENDANS_HOUSE_2F", &rows, (3, 3), vec![]);
        room.warps = vec![WarpInfo { x: 7, y: 1, dest_map: "BRENDANS_HOUSE_1F".into() }];
        // Stationary doll object ALREADY interacted, or still has interacted doll + clock wall
        room.objects = vec![ObjInfo {
            x: 2, y: 2, graphics_id: "OBJ_EVENT_GFX_DOLL".into(),
            movement_type: "MOVEMENT_TYPE_NONE".into(), range_x: 0, range_y: 0,
            trainer_type: "TRAINER_TYPE_NONE".into(),
        }];
        g.observe_map(&room, 0);
        g.interacted_keys.insert(DynamicWorldGraph::obj_key(&room.map_key, &room.objects[0]));

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true, heal_urgency: 0.0, shop_urgency: 0.0, row_boost: [0.0; 6], hp_ratio: 1.0,
            recovery_target: None, macro_target: None, room_exit_blocked: false,
            allow_wall_sweep: true, party_lv: 0, caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &room, &ctx).unwrap();
        assert!(matches!(goal, ExploreGoal::Interact { face: Button::Up, .. }), "must check north wall clock before exiting stairs, got {goal:?}");
    }

    #[test]
    fn arena_return_only_for_retreat_maps_not_locked_gym() {
        let mut g = DynamicWorldGraph::new();
        let rows = ["######", ".....#", "######"];
        let mut town = mk_basic_map("PETALBURG_CITY", &rows, (2, 1), vec!["left"]);
        town.warps = vec![WarpInfo { x: 4, y: 1, dest_map: "PETALBURG_CITY_GYM".into() }];
        g.observe_map(&town, 5);
        // Suppose PETALBURG_CITY_GYM is already discovered & marked in arena_maps, and previously visited, NOT in arena_retreat_maps
        g.arena_maps.insert("PETALBURGCITYGYM".into());
        g.visit_counts.insert("PETALBURGCITYGYM".into(), 1);
        g.visit_counts.insert("DESTLEFT".into(), 0);
        g.edges.insert("PETALBURGCITYGYM".into(), vec![]);

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true, heal_urgency: 0.0, shop_urgency: 0.0, row_boost: [0.0; 6], hp_ratio: 1.0,
            recovery_target: None, macro_target: None, room_exit_blocked: false,
            allow_wall_sweep: false, party_lv: 12, caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).unwrap();
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "DESTLEFT", "must not rush back into unretreated locked gym");
            }
            other => panic!("unexpected {other:?}"),
        }

        // Once player explicitly retreated/whited out from an arena (`arena_retreat_maps`), it routes right back
        g.arena_retreat_maps.insert("PETALBURGCITYGYM".into());
        let (goal2, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).unwrap();
        match goal2 {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "PETALBURGCITYGYM");
            }
            other => panic!("expected retreat return, got {other:?}"),
        }
    }

    #[test]
    fn town_spawn_at_south_border_stays_in_town_for_buildings_instead_of_uturning() {
        let mut g = DynamicWorldGraph::new();
        // Large town hub (width 20, height 60): player spawns at south border (10, 58) adjacent to Border edge,
        // while 4 distinct building warps lie 20..50 tiles north.
        let mut grid_rows: Vec<String> = vec!["####################".to_string()];
        for _ in 1..59 {
            grid_rows.push("#..................#".to_string());
        }
        grid_rows.push("##########.#########".to_string());
        let row_refs: Vec<&str> = grid_rows.iter().map(|s| s.as_str()).collect();
        let mut town = mk_basic_map("RUSTBORO_CITY", &row_refs, (10, 58), vec!["down"]);
        town.warps = vec![
            WarpInfo { x: 4, y: 10, dest_map: "RUSTBORO_CITY_GYM".into() },
            WarpInfo { x: 14, y: 15, dest_map: "RUSTBORO_CITY_DEVON_CORP_1F".into() },
            WarpInfo { x: 6, y: 25, dest_map: "RUSTBORO_CITY_HOUSE1".into() },
            WarpInfo { x: 12, y: 35, dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into() },
        ];
        g.observe_map(&town, 15);

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 12,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).expect("town goal");
        match goal {
            ExploreGoal::TraverseEdge { dest_key, edge_id, .. } => {
                assert!(!edge_id.contains("->border:"), "must pick a town building over south entry border, got {dest_key} ({edge_id})");
            }
            other => panic!("expected town warp edge, got {other:?}"),
        }
    }

    #[test]
    fn whiteout_recovery_goes_directly_to_gym_and_stays_inside_gym_for_boss() {
        let mut g = DynamicWorldGraph::new();
        let mut town_rows = vec!["####################".to_string()];
        for _ in 1..40 {
            town_rows.push("#..................#".to_string());
        }
        town_rows.push("####################".to_string());
        let town_refs: Vec<&str> = town_rows.iter().map(|s| s.as_str()).collect();
        let mut town = mk_basic_map("RUSTBORO_CITY", &town_refs, (10, 36), vec!["down"]);
        town.warps = vec![
            WarpInfo { x: 10, y: 35, dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into() },
            WarpInfo { x: 12, y: 35, dest_map: "RUSTBORO_CITY_MART".into() },
            WarpInfo { x: 6, y: 6, dest_map: "RUSTBORO_CITY_GYM".into() },
            WarpInfo { x: 14, y: 8, dest_map: "RUSTBORO_CITY_HOUSE1".into() },
        ];
        g.observe_map(&town, 24);
        let mk_leaf = |name: &str| {
            let mut m = mk_basic_map(name, &["#####", "#...#", "#...#", "#####"], (2, 2), vec![]);
            m.warps = vec![WarpInfo { x: 2, y: 3, dest_map: "RUSTBORO_CITY".into() }];
            m
        };
        g.observe_map(&mk_leaf("RUSTBORO_CITY_POKEMON_CENTER_1F"), 24);
        g.observe_map(&mk_leaf("RUSTBORO_CITY_MART"), 24);

        let mut gym_rows = vec!["###########".to_string()];
        for _ in 1..19 {
            gym_rows.push("#.........#".to_string());
        }
        gym_rows.push("###########".to_string());
        let gym_refs: Vec<&str> = gym_rows.iter().map(|s| s.as_str()).collect();
        let mut gym = mk_basic_map("RUSTBORO_CITY_GYM", &gym_refs, (5, 18), vec![]);
        gym.warps = vec![WarpInfo { x: 5, y: 18, dest_map: "RUSTBORO_CITY".into() }];
        gym.objects = vec![
            ObjInfo {
                x: 5,
                y: 2,
                graphics_id: "OBJ_EVENT_GFX_ROXANNE".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: "TRAINER_TYPE_NORMAL".into(),
            },
            ObjInfo {
                x: 3,
                y: 10,
                graphics_id: "OBJ_EVENT_GFX_YOUNGSTER".into(),
                movement_type: "MOVEMENT_TYPE_FACE_RIGHT".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: "TRAINER_TYPE_NORMAL".into(),
            },
        ];
        g.observe_map(&gym, 24);
        g.current_map = "RUSTBOROCITY".into();
        g.arena_retreat_maps.insert("RUSTBOROCITYGYM".into());

        let mut sds = SdsNavState::new();
        let ctx_town = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: Some("RUSTBOROCITYGYM"),
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 16,
            caps: None,
        };
        let (goal_town, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx_town).expect("town recovery goal");
        match goal_town {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "RUSTBOROCITYGYM", "must head straight to GYM instead of nearby PC/Mart");
            }
            other => panic!("expected RUSTBOROCITYGYM edge, got {other:?}"),
        }

        g.current_map = "RUSTBOROCITYGYM".into();
        let ctx_gym = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: Some("RUSTBOROCITYGYM"),
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 16,
            caps: None,
        };
        let (goal_gym, _, _, _) = select_goal_sds(&g, &mut sds, &gym, &ctx_gym).expect("gym boss goal");
        assert!(
            matches!(goal_gym, ExploreGoal::Interact { .. }),
            "must engage trainers/boss inside gym and never backtrack out exit warp, got {goal_gym:?}"
        );
    }

    #[test]
    fn continuous_heal_urgency_hysteresis_and_instant_service_exit() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "#########",
            "#.......#",
            "#..###..#",
            "#.......#",
            "#.......#",
            "###.#####",
        ];
        let mut pc = mk_basic_map("RUSTBORO_CITY_POKEMON_CENTER_1F", &rows, (4, 4), vec![]);
        pc.warps = vec![
            WarpInfo { x: 3, y: 5, dest_map: "RUSTBORO_CITY".into() },
            WarpInfo { x: 1, y: 1, dest_map: "RUSTBORO_CITY_POKEMON_CENTER_2F".into() },
        ];
        pc.objects = vec![
            ObjInfo {
                x: 4, y: 1, graphics_id: "OBJ_EVENT_GFX_NURSE".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(), range_x: 0, range_y: 0,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
            ObjInfo {
                x: 6, y: 3, graphics_id: "OBJ_EVENT_GFX_LASS".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(), range_x: 0, range_y: 0,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
            ObjInfo {
                x: 2, y: 3, graphics_id: "OBJ_EVENT_GFX_BOY_1".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(), range_x: 0, range_y: 0,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
        ];
        g.observe_map(&pc, 20);
        let mut sds = SdsNavState::new();

        // Part A: High continuous heal_urgency (latched hysteresis) inside center prioritizes Nurse Joy counter
        let ctx_heal = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.95,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.45,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 12,
            caps: None,
        };
        let (goal_heal, _, _, _) = select_goal_sds(&g, &mut sds, &pc, &ctx_heal).expect("heal goal");
        assert!(
            matches!(goal_heal, ExploreGoal::Interact { ref key, .. } if key.starts_with("heal:")),
            "must walk to Nurse Joy counter when heal_urgency is high, got {goal_heal:?}"
        );

        // Part B: Once healed (hp_ratio=1.0, heal_urgency=0.0), suppresses NPCs/2F stairs & exits bottom warp immediately
        let ctx_done = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 12,
            caps: None,
        };
        let (goal_exit, _, _, _) = select_goal_sds(&g, &mut sds, &pc, &ctx_done).expect("exit goal");
        match goal_exit {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "RUSTBOROCITY", "must exit bottom door instead of 2F stairs or NPCs");
            }
            other => panic!("expected exit edge to RUSTBOROCITY, got {other:?}"),
        }
    }

    #[test]
    fn sweep_room_hm_obstacle_and_wall_clock_win_purely_via_sds() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "##########",
            "#........#",
            "#..C.....#",
            "#........#",
            "##########",
        ];
        let mut route = mk_basic_map("ROUTE_116", &rows, (1, 2), vec!["left"]);
        route.warps = vec![WarpInfo { x: 8, y: 1, dest_map: "RUSTURF_TUNNEL".into() }];
        route.objects = vec![ObjInfo {
            x: 3, y: 2, graphics_id: "OBJ_EVENT_GFX_CUTTABLE_TREE".into(),
            movement_type: "MOVEMENT_TYPE_LOOK_AROUND".into(), range_x: 0, range_y: 0,
            trainer_type: "TRAINER_TYPE_NONE".into(),
        }];
        g.observe_map(&route, 30);

        let caps = crate::macro_planner::PlayerCapabilities {
            party_size: 1,
            party_lv: 16,
            badges: 1,
            can_cut: true,
            ..Default::default()
        };
        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 16,
            caps: Some(&caps),
        };
        let (goal_hm, _, _, _) = select_goal_sds(&g, &mut sds, &route, &ctx).expect("hm obstacle goal");
        assert!(
            matches!(goal_hm, ExploreGoal::Interact { target: (2, 2), face: Button::Right, .. }),
            "ready Cuttable Tree must win purely via SDS Row 3 HmObstacle over warp, got {goal_hm:?}"
        );
    }

    #[test]
    fn outdoor_non_leaf_npc_damped_below_frontier_while_indoor_leaf_preserved() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "##########",
            "#........#",
            "#........#",
            "#........#",
            "#........#",
            "####.#####",
        ];
        // Outdoor town with 4 warps (is_town_hub=true, is_leaf=false) and a wandering NPC at (4, 2)
        let mut town = mk_basic_map("TEST_TOWN", &rows, (4, 3), vec!["down"]);
        town.warps = vec![
            WarpInfo { x: 2, y: 1, dest_map: "BLDG_1".into() },
            WarpInfo { x: 4, y: 1, dest_map: "BLDG_2".into() },
            WarpInfo { x: 6, y: 1, dest_map: "BLDG_3".into() },
            WarpInfo { x: 8, y: 1, dest_map: "BLDG_4".into() },
        ];
        town.objects = vec![ObjInfo {
            x: 4, y: 2, graphics_id: "OBJ_EVENT_GFX_BOY_1".into(),
            movement_type: "MOVEMENT_TYPE_WANDER_AROUND".into(), range_x: 1, range_y: 1,
            trainer_type: "TRAINER_TYPE_NONE".into(),
        }];
        g.observe_map(&town, 10);
        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true, heal_urgency: 0.0, shop_urgency: 0.0, row_boost: [0.0; 6], hp_ratio: 1.0,
            recovery_target: None, macro_target: None, room_exit_blocked: false,
            allow_wall_sweep: false, party_lv: 10, caps: None,
        };
        let (goal_town, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).unwrap();
        assert!(
            matches!(goal_town, ExploreGoal::TraverseEdge { .. }),
            "outdoor non-leaf NPC must be damped below frontier warp, got {goal_town:?}"
        );

        // Indoor leaf house preserves Row 3 sweep
        let mut house = mk_basic_map("TEST_HOUSE", &rows, (4, 4), vec![]);
        house.warps = vec![WarpInfo { x: 4, y: 5, dest_map: "TEST_TOWN".into() }];
        house.objects = vec![ObjInfo {
            x: 3, y: 2, graphics_id: "OBJ_EVENT_GFX_WOMAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(), range_x: 0, range_y: 0,
            trainer_type: "TRAINER_TYPE_NONE".into(),
        }];
        g.observe_map(&house, 10);
        let (goal_house, _, _, _) = select_goal_sds(&g, &mut sds, &house, &ctx).unwrap();
        assert!(
            matches!(goal_house, ExploreGoal::Interact { .. }),
            "indoor leaf NPC must still be interacted before exit, got {goal_house:?}"
        );
    }

    #[test]
    fn pokemon_center_npc_blocking_nurse_tile_keeps_ground_service_and_hides_2f_stairs() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "#########",
            "#.......#",
            "#..###..#",
            "#...N...#",
            "#.......#",
            "###.#####",
        ];
        // Wandering NPC ('N') stepped directly onto (4, 3) in front of Nurse Joy (4, 1)
        let mut pc = mk_basic_map("RUSTBORO_CITY_POKEMON_CENTER_1F", &rows, (4, 4), vec![]);
        pc.warps = vec![
            WarpInfo { x: 3, y: 5, dest_map: "RUSTBORO_CITY".into() },
            WarpInfo { x: 1, y: 1, dest_map: "RUSTBORO_CITY_POKEMON_CENTER_2F".into() },
        ];
        pc.objects = vec![
            ObjInfo {
                x: 4, y: 1, graphics_id: "OBJ_EVENT_GFX_NURSE".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(), range_x: 0, range_y: 0,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
            ObjInfo {
                x: 4, y: 3, graphics_id: "OBJ_EVENT_GFX_BOY_1".into(),
                movement_type: "MOVEMENT_TYPE_WANDER_AROUND".into(), range_x: 1, range_y: 1,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
        ];
        assert!(pc.is_ground_service_facility(), "Nurse Joy behind counter must still detect with 'N' at (x, y+2)");
        g.observe_map(&pc, 20);
        // 2F stairs must be excluded from dynamic edges
        let es = g.edges.get(&pc.map_key).unwrap();
        assert!(
            es.iter().all(|e| e.dest_key != "RUSTBOROCITYPOKEMONCENTER2F"),
            "2F stairs must be filtered out of 1F Pokemon Center edges: {es:?}"
        );
        // With high heal_urgency while Joy tile is 'N', picks HealCounter wait tile instead of exiting
        let mut sds = SdsNavState::new();
        let ctx_heal = SdsDecisionCtx {
            avoid_grass: true, heal_urgency: 0.95, shop_urgency: 0.0, row_boost: [0.0; 6], hp_ratio: 0.78,
            recovery_target: None, macro_target: None, room_exit_blocked: false,
            allow_wall_sweep: false, party_lv: 16, caps: None,
        };
        let (goal, k, _, _) = select_goal_sds(&g, &mut sds, &pc, &ctx_heal).unwrap();
        assert!(k.starts_with("heal:"), "must sidestep/wait near HealCounter when blocked by 'N', got {k} ({goal:?})");
    }

    #[test]
    fn unvisited_frontier_entry_edge_beats_visited_epoch_backtrack() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "########",
            "........",
            "........",
            "########",
        ];
        let route = mk_basic_map("ROUTE_102", &rows, (2, 1), vec!["left", "right"]);
        g.observe_map(&route, 17);
        // Already visited right (OLDALE_TOWN), unvisited left (PETALBURG_CITY) sits near entry border (1 step bounce)
        g.visit_counts.insert("DESTRIGHT".into(), 2);
        g.epoch_visited.insert("DESTRIGHT".into());
        g.visit_counts.insert("DESTLEFT".into(), 0);
        // Mark an epoch-unvisited minor side path beyond DESTRIGHT (say d=2 via DESTRIGHT -> SIDE)
        g.edges.insert("DESTRIGHT".into(), vec![DynamicEdge {
            edge_id: "DESTRIGHT->warp:0:SIDE_HUT@1,1".into(),
            dest_key: "SIDE_HUT".into(),
            kind: DynamicEdgeKind::Warp { x: 1, y: 1 },
        }]);
        g.visit_counts.insert("SIDE_HUT".into(), 1); // visited before, only epoch_visited is false

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true, heal_urgency: 0.0, shop_urgency: 0.0, row_boost: [0.0; 6], hp_ratio: 1.0,
            recovery_target: None, macro_target: None, room_exit_blocked: false,
            allow_wall_sweep: false, party_lv: 10, caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &route, &ctx).unwrap();
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "DESTLEFT", "unvisited frontier DESTLEFT must beat visited epoch backtrack");
            }
            other => panic!("expected DESTLEFT, got {other:?}"),
        }
    }

    #[test]
    fn ready_arena_beats_unvisited_town_buildings_and_non_arena_macro() {
        let mut g = DynamicWorldGraph::new();
        let mut town_rows = vec!["####################".to_string()];
        for _ in 1..20 {
            town_rows.push("#..................#".to_string());
        }
        town_rows.push("####################".to_string());
        let town_refs: Vec<&str> = town_rows.iter().map(|s| s.as_str()).collect();
        let mut town = mk_basic_map("RUSTBORO_CITY", &town_refs, (10, 12), vec!["down"]);
        town.warps = vec![
            WarpInfo { x: 4, y: 4, dest_map: "RUSTBORO_CITY_GYM".into() },
            WarpInfo { x: 14, y: 4, dest_map: "RUSTBORO_CITY_DEVON_CORP_1F".into() },
            WarpInfo { x: 14, y: 12, dest_map: "RUSTBORO_CITY_HOUSE1".into() },
            WarpInfo { x: 10, y: 15, dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into() },
        ];
        g.observe_map(&town, 26);
        g.arena_maps.insert("RUSTBOROCITYGYM".into());
        g.arena_retreat_maps.insert("RUSTBOROCITYGYM".into());
        g.visit_counts.insert("RUSTBOROCITYDEVONCORP1F".into(), 0);
        g.edges.insert("RUSTBOROCITYGYM".into(), vec![]);
        g.edges.insert("RUSTBOROCITYDEVONCORP1F".into(), vec![]);

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: Some("RUSTBOROCITYGYM"),
            macro_target: Some("RUSTBOROCITYDEVONCORP1F"),
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 16,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).unwrap();
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "RUSTBOROCITYGYM", "ready arena must beat non-arena macro & unvisited town houses");
            }
            other => panic!("expected RUSTBOROCITYGYM, got {other:?}"),
        }
    }
}
