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
use crate::situation_router::{route_nav_situation, NavSituationSignals, NavTopology};
use pp_types::Button;
use premium_discount_sds::matrix::{double_center_with_none, ABSENT};
use premium_discount_sds::route::{route, Routing, Situation, Testimony};
use premium_discount_sds::{lapjv_max, Ledger, MinObs, Scope, WriteMode};
use std::collections::{HashMap, HashSet, VecDeque};

/// Minimum continuous row weight required for a row to participate in `double_center_with_none`.
/// Prevents near-zero urgency rows from distorting global/column mean statistics.
pub const TAU_ACTIVE: f32 = 0.08;

/// Rows that enter `double_center_with_none` for a routed topology. Excluded
/// rows never reach the centering step; this is the physical boundary that
/// prevents edits to an excluded intent from moving column means.
fn active_partial_row_ids(raw: &[Vec<f32>], topology: NavTopology) -> Vec<usize> {
    let mask = topology.row_mask();
    (0..raw.len().min(mask.len()))
        .filter(|&r| mask[r] && raw[r].iter().any(|&v| v.is_finite() && v >= 0.0))
        .collect()
}

#[derive(Debug, Clone)]
pub struct SdsChoiceSnapshot {
    pub scope_primary: String,
    pub cand_key: String,
    /// The winner came from the macro-directive row (row 5). Following an
    /// explicit multi-hop macro target through revisited maps must not be
    /// punished by the local no-progress ledger (it would poison the whole
    /// route to the target until every candidate saturates at the 0.01 floor).
    pub macro_directed: bool,
}

#[derive(Debug)]
pub struct SdsNavState {
    pub ledger: Ledger<()>,
    pub last_choice: Option<SdsChoiceSnapshot>,
    pub last_routing: Option<Routing>,
    pub last_tie_gap: f32,
    pub last_map_has_fresh_frontier: Option<(String, bool)>,
    /// Last situation topology selected by the domain-neutral router
    /// (T0..T5, see `situation_router.rs`). Diagnostic + partial-matrix mask.
    pub last_topology: Option<NavTopology>,
    /// How often each candidate key was selected (tie rotation).
    pub pick_counts: std::collections::HashMap<String, u32>,
    /// Arena passages by arrival: passage walked through -> passages reachable
    /// from where it lets out. Ledges make this differ per arrival, so a map or
    /// component key is too coarse.
    pub arena_reach: std::collections::HashMap<String, std::collections::BTreeSet<String>>,
}

/// An arena passage picked this often without ever letting the player through
/// is treated as shut.
const MAX_PASSAGE_PICKS: u32 = 4;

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
            last_map_has_fresh_frontier: None,
            last_topology: None,
            pick_counts: std::collections::HashMap::new(),
            arena_reach: std::collections::HashMap::new(),
        }
    }

    pub fn reset_on_epoch(&mut self) {
        self.ledger = Self::make_ledger();
        self.last_choice = None;
        self.last_routing = None;
        self.last_tie_gap = 1.0;
        self.last_map_has_fresh_frontier = None;
        self.last_topology = None;
        self.pick_counts.clear();
        self.arena_reach.clear();
    }

    pub fn record_selected(&mut self, scope_primary: String, cand_key: String) {
        self.record_selected_directed(scope_primary, cand_key, false);
    }

    pub fn record_selected_directed(
        &mut self,
        scope_primary: String,
        cand_key: String,
        macro_directed: bool,
    ) {
        *self.pick_counts.entry(cand_key.clone()).or_insert(0) += 1;
        self.last_choice = Some(SdsChoiceSnapshot {
            scope_primary,
            cand_key,
            macro_directed,
        });
    }

    fn is_untried_passage(&self, edge: &str) -> bool {
        !self.arena_reach.contains_key(edge) && self.pick_count(edge) < MAX_PASSAGE_PICKS
    }

    /// Passage to take now, out of `here` (nearest first), on the shortest known
    /// way to one that was never used. `None` once everything known was tried.
    fn hop_to_untried_passage(
        &self,
        here: &[&str],
        blocked: &std::collections::HashSet<String>,
    ) -> Option<String> {
        if let Some(e) = here.iter().find(|e| self.is_untried_passage(e)) {
            return Some(e.to_string());
        }
        let mut seen: HashSet<&str> = here.iter().copied().collect();
        let mut q: VecDeque<(&str, &str)> = here.iter().map(|e| (*e, *e)).collect();
        while let Some((edge, hop)) = q.pop_front() {
            for next in self.arena_reach.get(edge).into_iter().flatten() {
                if blocked.contains(next) || !seen.insert(next) {
                    continue;
                }
                if self.is_untried_passage(next) {
                    return Some(hop.to_string());
                }
                q.push_back((next, hop));
            }
        }
        None
    }

    pub fn pick_count(&self, cand_key: &str) -> u32 {
        self.pick_counts.get(cand_key).copied().unwrap_or(0)
    }

    pub fn observe_outcome(&mut self, progressed: bool, prev_map: &str, cur_map: &str) {
        let Some(snap) = self.last_choice.take() else {
            return;
        };
        let sc = Scope::new("nav_cand", &snap.scope_primary, &snap.cand_key);
        self.ledger.record_seen(&sc, &snap.cand_key);
        if progressed {
            self.ledger.record_baseline(&sc, "progress", 1.0);
        } else if snap.macro_directed {
            // Following the active macro directive is intentional: do not
            // record a local no-progress rejection for it.
        } else {
            self.ledger
                .record_reject(&sc, &snap.cand_key, "no_progress");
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

    /// Record persistent `A <-> B` map-oscillation rejection so SDS Ledger discounts the bouncing edge.
    pub fn record_oscillation_reject(&mut self, scope_primary: &str, edge_id: &str) {
        let sc = Scope::new("nav_cand", scope_primary, edge_id);
        for _ in 0..2 {
            self.ledger.record_seen(&sc, edge_id);
            self.ledger.record_reject(&sc, edge_id, "oscillation");
            self.ledger.record_baseline(&sc, "progress", 0.0);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    CancelB,
    ConfirmBurst,
    WrapUp,
    /// `Start` then `A`: leaves a text-entry keyboard, where `B` only erases and
    /// `A` only types. Lowest prior, so other menus are tried the usual way first.
    SubmitStart,
    Slot(usize),
}

/// Domain-neutral SDS rejection-learning arbiter for forced interactive/modal menus.
#[derive(Debug)]
pub struct SdsMenuArbiter {
    ledger: Ledger<()>,
    pending: Option<(String, String)>,
    last_pos: Option<(String, i32, i32)>,
    clear_streak: u8,
    exhausted_stalls: u8,
    visited_scopes_this_trap: HashSet<String>,
    false_positive_scopes: HashSet<String>,
    last_dialog_sig: String,
}

impl Default for SdsMenuArbiter {
    fn default() -> Self {
        Self::new()
    }
}

impl SdsMenuArbiter {
    fn make_ledger() -> Ledger<()> {
        let mut ledger = Ledger::in_memory("pokepilot_menu");
        ledger.set_write_mode(WriteMode::ExactKey);
        ledger.set_min_obs("menu_act", MinObs::new(1, 0, 0));
        ledger
    }

    pub fn new() -> Self {
        Self {
            ledger: Self::make_ledger(),
            pending: None,
            last_pos: None,
            clear_streak: 0,
            exhausted_stalls: 0,
            visited_scopes_this_trap: HashSet::new(),
            false_positive_scopes: HashSet::new(),
            last_dialog_sig: String::new(),
        }
    }

    pub fn reset(&mut self) {
        self.ledger = Self::make_ledger();
        self.pending = None;
        self.last_pos = None;
        self.clear_streak = 0;
        self.exhausted_stalls = 0;
        self.visited_scopes_this_trap.clear();
        self.false_positive_scopes.clear();
        self.last_dialog_sig.clear();
    }

    /// Observe an overworld step; resolves pending menu attempt and detects same-map walk false positives.
    pub fn on_overworld_frame(
        &mut self,
        map_key: &str,
        ram_xy: Option<(i32, i32)>,
        clean_overworld: bool,
    ) {
        if let Some((x, y)) = ram_xy {
            if let Some(prev) = self.last_pos.as_ref() {
                if prev.0 != map_key {
                    if let Some((sc_p, act_k)) = self.pending.take() {
                        let sc = Scope::new("menu_act", &sc_p, &act_k);
                        self.ledger.record_seen(&sc, &act_k);
                        self.ledger.record_baseline(&sc, "progress", 1.0);
                    }
                    self.visited_scopes_this_trap.clear();
                    self.false_positive_scopes.clear();
                    self.clear_streak = 0;
                    self.exhausted_stalls = 0;
                } else if prev.1 != x || prev.2 != y {
                    if let Some((sc_p, act_k)) = self.pending.take() {
                        let sc = Scope::new("menu_act", &sc_p, &act_k);
                        self.ledger.record_seen(&sc, &act_k);
                        // Moving on the same map after Down*k+A proves the frame was overworld, not a menu.
                        if act_k.starts_with("slot_") && act_k != "slot_0" {
                            self.ledger.record_reject(&sc, &act_k, "overworld_walk");
                            self.ledger.record_baseline(&sc, "progress", 0.0);
                            self.false_positive_scopes.insert(sc_p);
                        } else {
                            self.ledger.record_baseline(&sc, "progress", 1.0);
                        }
                    }
                    self.visited_scopes_this_trap.clear();
                    self.clear_streak = 0;
                    self.exhausted_stalls = 0;
                }
            }
            self.last_pos = Some((map_key.to_string(), x, y));
        }
        if clean_overworld {
            self.clear_streak = self.clear_streak.saturating_add(1);
            if self.clear_streak >= 4 {
                if let Some((sc_p, act_k)) = self.pending.take() {
                    let sc = Scope::new("menu_act", &sc_p, &act_k);
                    self.ledger.record_seen(&sc, &act_k);
                    self.ledger.record_baseline(&sc, "progress", 1.0);
                }
                self.visited_scopes_this_trap.clear();
                self.exhausted_stalls = 0;
            }
        } else {
            self.clear_streak = 0;
        }
    }

    /// Resets nested menu cycle memory when a new dialogue/script fires inside a forced submenu.
    pub fn on_dialog_event(&mut self, dlg_text: &str) {
        let trimmed = dlg_text.trim();
        if trimmed.is_empty() {
            return;
        }
        if trimmed != self.last_dialog_sig {
            self.last_dialog_sig = trimmed.to_string();
            if self.visited_scopes_this_trap.len() >= 2 {
                self.ledger = Self::make_ledger();
                self.pending = None;
                self.exhausted_stalls = 0;
                self.visited_scopes_this_trap.clear();
            }
        }
    }

    /// Select next `MenuAction` via SDS Ledger + `lapjv_max`, or `None` during false-positive overworld probe window.
    pub fn select_action(&mut self, scope_key: &str, max_slots: usize) -> Option<MenuAction> {
        self.clear_streak = 0;
        if self.false_positive_scopes.contains(scope_key) {
            return None;
        }
        if let Some((prev_scope, prev_act)) = self.pending.take() {
            let sc = Scope::new("menu_act", &prev_scope, &prev_act);
            self.ledger.record_seen(&sc, &prev_act);
            if prev_scope == scope_key || self.visited_scopes_this_trap.contains(scope_key) {
                self.ledger.record_reject(&sc, &prev_act, "menu_cycle");
                self.ledger.record_baseline(&sc, "progress", 0.0);
            } else {
                self.ledger.record_baseline(&sc, "progress", 1.0);
            }
        }

        let n_slots = max_slots.clamp(1, 8);
        let mut actions = Vec::with_capacity(3 + n_slots);
        let mut keys = Vec::with_capacity(3 + n_slots);
        let mut priors = Vec::with_capacity(3 + n_slots);
        actions.push(MenuAction::CancelB);
        keys.push("cancel_b".to_string());
        priors.push(0.95f32);
        actions.push(MenuAction::Slot(0));
        keys.push("slot_0".to_string());
        priors.push(0.72f32);
        actions.push(MenuAction::ConfirmBurst);
        keys.push("confirm_burst".to_string());
        priors.push(0.70f32);
        for k in 1..n_slots {
            actions.push(MenuAction::Slot(k));
            keys.push(format!("slot_{k}"));
            priors.push(0.72 / (1.0 + 0.05 * k as f32));
        }
        actions.push(MenuAction::WrapUp);
        keys.push("wrap_up".to_string());
        priors.push(0.48f32);
        actions.push(MenuAction::SubmitStart);
        keys.push("submit_start".to_string());
        priors.push(0.44f32);

        for attempt in 0..2 {
            let mut row = Vec::with_capacity(keys.len());
            let mut all_exhausted = true;
            for (i, key) in keys.iter().enumerate() {
                let sc = Scope::new("menu_act", scope_key, key);
                let reject_rate = self
                    .ledger
                    .learned_specificity(&sc, key)
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let base = self.ledger.baseline(&sc, "progress");
                let seen_n = base.as_ref().map(|b| b.n).unwrap_or(0);
                let mult = (1.0 - 0.92 * reject_rate).clamp(0.04, 1.0);
                let friction = base
                    .filter(|b| b.n >= 1 && b.mean < 0.25)
                    .map(|b| 0.60 * (1.0 - b.mean))
                    .unwrap_or(0.0);
                let u = (priors[i] * mult - friction).clamp(-0.45, 1.0);
                if !(seen_n >= 1 && u <= 0.15) {
                    all_exhausted = false;
                }
                row.push(u);
            }

            if all_exhausted {
                self.exhausted_stalls = self.exhausted_stalls.saturating_add(1);
                if attempt == 0 && self.exhausted_stalls > 4 {
                    // 4 consecutive probe steps failed to move (map, x, y): refresh trap epoch while preserving false_positive_scopes.
                    self.ledger = Self::make_ledger();
                    self.pending = None;
                    self.visited_scopes_this_trap.clear();
                    self.exhausted_stalls = 0;
                    continue;
                }
                return None;
            }

            let solved = lapjv_max(&[row.clone()], -0.5);
            let c_idx = solved
                .row_to_col
                .first()
                .copied()
                .flatten()
                .filter(|&c| c < actions.len())
                .or_else(|| {
                    row.iter()
                        .enumerate()
                        .max_by(|a, b| a.1.total_cmp(b.1))
                        .map(|(i, _)| i)
                })?;

            self.exhausted_stalls = 0;
            self.visited_scopes_this_trap.insert(scope_key.to_string());
            self.pending = Some((scope_key.to_string(), keys[c_idx].clone()));
            return Some(actions[c_idx]);
        }
        None
    }
}

/// Phase-1 Vision+SDS Battle Intent Arbitration (zero RAM `battle_type_flags` / `is_trainer_battle` / `can_escape`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleIntent {
    Run,
    Fight,
}

#[derive(Debug, Clone, Default)]
pub struct SdsBattleArbiter {
    pub escape_tries: u8,
    pub failed_escapes: u8,
    pub escape_blocked: bool,
    pub active: bool,
}

impl SdsBattleArbiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_battle_start(&mut self) {
        self.escape_tries = 0;
        self.failed_escapes = 0;
        self.escape_blocked = false;
        self.active = true;
    }

    pub fn on_battle_end(&mut self) {
        self.escape_tries = 0;
        self.failed_escapes = 0;
        self.escape_blocked = false;
        self.active = false;
    }

    pub fn on_dialog_text(&mut self, txt: &str) {
        if txt.trim().is_empty() {
            return;
        }
        let low = txt.to_ascii_lowercase();
        if low.contains("no running")
            || low.contains("there's no running")
            || (self.active
                && (low.contains("wants to battle")
                    || low.contains("sent out")
                    || low.contains("for winning")))
        {
            self.escape_blocked = true;
        } else if low.contains("can't escape") || low.contains("couldn't get away") {
            self.failed_escapes = self.failed_escapes.saturating_add(1);
            if self.failed_escapes >= 2 {
                self.escape_blocked = true;
            }
        }
    }

    pub fn on_run_attempted(&mut self) {
        self.escape_tries = self.escape_tries.saturating_add(1);
        if self.escape_tries >= 3 {
            self.escape_blocked = true;
        }
    }

    pub fn must_fight(&self, in_arena: bool, want_xp: bool) -> bool {
        self.escape_blocked || in_arena || want_xp
    }

    pub fn select_intent(&self, in_arena: bool, want_xp: bool, hp_ratio: f32) -> BattleIntent {
        let u_fight = if self.escape_blocked || in_arena {
            1.0
        } else if want_xp && hp_ratio >= 0.45 {
            0.80
        } else {
            0.20
        };
        let u_run = if self.escape_blocked || in_arena {
            0.0
        } else {
            0.72 * (1.0 - 0.15 * self.failed_escapes as f32).max(0.0)
        };
        if u_fight >= u_run {
            BattleIntent::Fight
        } else {
            BattleIntent::Run
        }
    }
}

/// Walkable connected-component ID and reachable mask anchored at `map.player`.
pub fn compute_component_id_and_mask(map: &LiveMapData) -> (u32, Vec<bool>) {
    let w = map.width.max(0);
    let h = map.height.max(0);
    if w == 0 || h == 0 {
        return (0, Vec::new());
    }
    let (sx, sy) = map.player;
    if sx < 0 || sy < 0 || sx >= w || sy >= h {
        return (0, Vec::new());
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
    let id = (min_pt.1.max(0) as u32) * 1024 + (min_pt.0.max(0) as u32);
    (id, visited)
}

/// Walkable connected-component ID anchored at `map.player` so split maps (`Route104`, gyms) isolate Ledger scopes.
pub fn compute_component_id(map: &LiveMapData) -> u32 {
    compute_component_id_and_mask(map).0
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

impl SdsDecisionCtx<'_> {
    /// Empty-party post-clock play should follow story/frontier progression,
    /// not house decorations that keep warp rooms marked as pending objects.
    pub fn ignore_pending_objects(&self) -> bool {
        self.caps.is_some_and(|c| c.party_size == 0 && c.clock_set)
    }
}

#[derive(Debug, Clone)]
enum CandKind {
    HealCounter,
    ShopCounter,
    InteractObj {
        is_stationary_item: bool,
        is_trainer: bool,
        is_wandering: bool,
        is_blocking_obj: bool,
        is_live_npc: bool,
        is_progress_anchor: bool,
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
        is_intra_map: bool,
        comp_uses: u32,
        dest_comp_unvisited: bool,
        is_outside_exit: bool,
    },
    SpecialTile {
        uses: u32,
    },
    Frontier {
        cluster_size: usize,
        heat: f32,
    },
}

#[derive(Debug, Clone)]
struct SdsCand {
    key: String,
    goal: ExploreGoal,
    kind: CandKind,
    path_len: usize,
}

/// True when no wall/solid object blocks the straight line between two tiles.
/// Used to avoid promoting story NPCs that are visible in the template but
/// unreachable behind rocks/other obstacles.
fn has_line_of_sight(map: &LiveMapData, from: (i32, i32), to: (i32, i32)) -> bool {
    if from == to {
        return true;
    }
    let solids: HashSet<(i32, i32)> = map.solid_obstacles().iter().map(|o| (o.x, o.y)).collect();
    let (mut x0, mut y0) = from;
    let (x1, y1) = to;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        if (x0, y0) != from && (x0, y0) != to {
            if !map.cell(x0, y0).is_some_and(LiveMapData::is_walkable_tile)
                || solids.contains(&(x0, y0))
            {
                return false;
            }
        }
        if (x0, y0) == to {
            return true;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

/// A door that keeps refusing is usually held shut by whoever is still in the
/// room. Offer it again only when nobody reachable is left to talk to.
fn drop_refusing_doors(graph: &DynamicWorldGraph, cands: &mut Vec<SdsCand>) {
    if cands
        .iter()
        .any(|c| matches!(c.kind, CandKind::InteractObj { .. }))
    {
        cands.retain(|c| {
            !matches!(&c.kind, CandKind::Edge { edge, .. }
                if graph.door_refusals.get(&edge.edge_id).is_some_and(|&n| n >= 2))
        });
    }
}

fn enumerate_candidates(
    graph: &DynamicWorldGraph,
    map: &LiveMapData,
    ctx: &SdsDecisionCtx<'_>,
) -> Vec<SdsCand> {
    let mut cands = Vec::new();
    let mut dbg_obj_walked = 0usize;
    let mut dbg_obj_interacted = 0usize;
    let mut dbg_obj_tried = 0usize;
    let mut dbg_obj_hit = 0usize;
    let eff_blk = graph.effective_blocked_tiles();
    // Rotating-gate maps: the plain astar cannot see through the gates, so
    // objects behind them look unreachable and the exit warp wins. Use the
    // gate model's state-space BFS for object reachability / path length.
    let gate_dist: Option<HashMap<(i32, i32), usize>> =
        crate::rotating_gate::gates_for_map(&map.map_key).and_then(|gates| {
            let ori = crate::rotating_gate::current_orientations()?;
            if ori.len() < gates.len() {
                return None;
            }
            let walkable = |x: i32, y: i32| -> bool {
                map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                    && !eff_blk.contains(&(map.map_key.clone(), x, y))
                    && !map.real_objects().iter().any(|o| (o.x, o.y) == (x, y))
            };
            let ledge = |x: i32, y: i32| -> Option<usize> {
                match map.cell(x, y) {
                    Some('↓') => Some(1),
                    Some('↑') => Some(0),
                    Some('←') => Some(2),
                    Some('→') => Some(3),
                    _ => None,
                }
            };
            Some(crate::rotating_gate::reachable_distances(
                &gates,
                &ori,
                map.player,
                &walkable,
                &ledge,
                20000,
            ))
        });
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
    if map.has_shop_counter() && !graph.barren_shops.contains(&map.map_key) {
        for o in map.real_objects() {
            if map.is_shop_counter_attendant(o) {
                for (dx, dy, face) in [
                    (2, 0, Button::Left),
                    (0, 2, Button::Up),
                    (-2, 0, Button::Right),
                ] {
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

    // 3. Uninteracted objects (items, NPCs, trainers) — always keep path-blocking objects first, up to 8 closest
    let solid_set: HashSet<(i32, i32)> = map
        .solid_obstacles()
        .iter()
        .map(|s| (s.x, s.y))
        .filter(|&p| {
            p != map.player
                && graph
                    .visit_heat
                    .get(&(map.map_key.clone(), p.0, p.1))
                    .copied()
                    .unwrap_or(0.0)
                    <= 0.0
        })
        .collect();
    let mut obj_cands: Vec<(bool, usize, SdsCand)> = Vec::new();
    for o in map.real_objects() {
        if ctx.caps.is_some_and(|caps| caps.is_hm_obstacle_ready(o)) {
            continue;
        }
        // An HM-gated field obstacle whose HM is not owned cannot be cleared:
        // never keep it as an Interact target (3b enumerates it once ready).
        if ctx
            .caps
            .is_some_and(|caps| LiveMapData::hm_gate_mask(o) != 0 && !caps.is_hm_obstacle_ready(o))
        {
            continue;
        }
        let is_live_npc = o.movement_type == "VISUAL_LIVE_NPC";
        // Skip hidden static templates on previously traversed tiles, but never drop a currently observed live NPC
        // A patrol leaves its template tile, so walking over that tile says
        // nothing about the character (indoors only: routes keep the rule).
        let is_room_patrol =
            map.connections.is_empty() && o.movement_type.contains("WALK_SEQUENCE");
        let walked_on = (o.x, o.y) == map.player
            || (!is_live_npc
                && !is_room_patrol
                && graph
                    .visit_heat
                    .get(&(map.map_key.clone(), o.x, o.y))
                    .copied()
                    .unwrap_or(0.0)
                    > 0.0);
        if walked_on {
            dbg_obj_walked += 1;
            continue;
        }
        let key = DynamicWorldGraph::obj_key(&map.map_key, o);
        if graph.interacted_keys.contains(&key) {
            dbg_obj_interacted += 1;
            continue;
        }
        let is_stationary_item = o.movement_type == "MOVEMENT_TYPE_NONE"
            || o.graphics_id.contains("BALL")
            || o.graphics_id.contains("BAG");
        let is_trainer = o.trainer_type != "TRAINER_TYPE_NONE" && !o.trainer_type.is_empty();
        let is_wandering = o.movement_type.contains("WANDER") || o.movement_type.contains("WALK");
        let is_blocking_obj = graph
            .blocked_obj_tiles
            .contains(&(map.map_key.clone(), o.x, o.y));
        let is_progress_anchor =
            !is_wandering && !is_stationary_item && has_line_of_sight(map, map.player, (o.x, o.y));
        let mut best_for_o: Option<(bool, usize, SdsCand)> = None;
        for (dx, dy, face) in [
            (0, 1, Button::Up),
            (0, -1, Button::Down),
            (-1, 0, Button::Right),
            (1, 0, Button::Left),
        ] {
            let (ax, ay) = (o.x + dx, o.y + dy);
            if solid_set.contains(&(ax, ay))
                || !map.cell(ax, ay).is_some_and(LiveMapData::is_walkable_tile)
            {
                continue;
            }
                dbg_obj_tried += 1;
                let astar_len = astar_exact_field(
                    map,
                    (ax, ay),
                    &eff_blk,
                    ctx.avoid_grass,
                    Some(&graph.visit_heat),
                    Some(&graph.blocked_moves),
                )
                .map(|p| p.len());
                let d_opt = match &gate_dist {
                    Some(gd) => gd.get(&(ax, ay)).copied(),
                    None => astar_len,
                };
                if let Some(d) = d_opt {
                    dbg_obj_hit += 1;
                    if best_for_o.as_ref().is_none_or(|(_, bd, _)| d < *bd) {
                    best_for_o = Some((
                        !is_blocking_obj,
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
                                is_blocking_obj,
                                is_live_npc,
                                is_progress_anchor,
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
    obj_cands.sort_by_key(|(not_blk, d, _)| (*not_blk, *d));
    cands.extend(obj_cands.into_iter().take(8).map(|(_, _, c)| c));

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
            for (dx, dy, face) in [
                (0, 1, Button::Up),
                (0, -1, Button::Down),
                (-1, 0, Button::Right),
                (1, 0, Button::Left),
            ] {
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
                let is_warp_tile = matches!(map.cell(x, y), Some('D' | 'S'))
                    || map.warps.iter().any(|w| (w.x, w.y) == (x, y));
                let is_north_wall = map.cell(x, y - 1) == Some('#')
                    || graph
                        .virtual_obstacles
                        .contains(&(map.map_key.clone(), x, y - 1));
                if !is_warp_tile
                    && map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                    && !graph
                        .virtual_obstacles
                        .contains(&(map.map_key.clone(), x, y))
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

    // 6. Visual special puzzle/trigger tiles ('*') & all reachable non-blocked outgoing portal edges
    let comp_id_now = compute_component_id(map);
    let indoor_nonservice = map.connections.is_empty() && !map.has_service_counter();
    if indoor_nonservice {
        let mut trig: Vec<(usize, u32, (i32, i32))> = Vec::new();
        for ty in 0..map.height {
            for tx in 0..map.width {
                if (tx, ty) == map.player || map.cell(tx, ty) != Some('*') {
                    continue;
                }
                if eff_blk.contains(&(map.map_key.clone(), tx, ty)) {
                    continue;
                }
                let uses = graph
                    .trigger_comp_uses
                    .get(&(map.map_key.clone(), comp_id_now, tx, ty))
                    .copied()
                    .unwrap_or(0);
                if let Some(p) = astar_exact_field(
                    map,
                    (tx, ty),
                    &eff_blk,
                    ctx.avoid_grass,
                    Some(&graph.visit_heat),
                    Some(&graph.blocked_moves),
                ) {
                    trig.push((p.len(), uses, (tx, ty)));
                }
            }
        }
        trig.sort();
        for (plen, uses, (tx, ty)) in trig.into_iter().take(6) {
            cands.push(SdsCand {
                key: format!("trig:{}:{tx},{ty}", map.map_key),
                goal: ExploreGoal::WalkTile { target: (tx, ty) },
                kind: CandKind::SpecialTile { uses },
                path_len: plen,
            });
        }
    }
    let cur_edges = graph.edges.get(&map.map_key).cloned().unwrap_or_default();
    for e in cur_edges {
        if graph.blocked_edges.contains(&e.edge_id) {
            continue;
        }
        if let DynamicEdgeKind::Warp { x, y } = &e.kind {
            // A trainer stands in this hole or doorway, so it cannot be entered now.
            let held = map.objects.iter().any(|o| {
                (o.x, o.y) == (*x, *y)
                    && o.trainer_type.starts_with("TRAINER_TYPE_")
                    && o.trainer_type != "TRAINER_TYPE_NONE"
            });
            if held && solid_set.contains(&(*x, *y)) {
                continue;
            }
        }
        let Some(mut g) = graph.resolve_edge_goal(map, &e) else {
            continue;
        };
        let tile = match &g {
            ExploreGoal::TraverseEdge { tile, .. } => *tile,
            _ => continue,
        };
        let mut path_opt = astar_exact_field(
            map,
            tile,
            &eff_blk,
            ctx.avoid_grass,
            Some(&graph.visit_heat),
            Some(&graph.blocked_moves),
        )
        .or_else(|| {
            let empty = HashSet::new();
            (!eff_blk.iter().any(|(m, _, _)| m == &map.map_key)).then_some(())?;
            astar_exact_field(map, tile, &empty, false, None, None)
        });
        if path_opt.is_none() {
            // Door/stair tiles can be valid warp markers but poor A* goals.
            // Retry from the best walkable neighbor and push toward the warp.
            if let ExploreGoal::TraverseEdge {
                tile: ref mut goal_tile,
                push: ref mut goal_push,
                ..
            } = g
            {
                let warp_tile = *goal_tile;
                let mut best: Option<((i32, i32), Button, Vec<Button>)> = None;
                for (dx, dy, btn) in [
                    (-1, 0, Button::Right),
                    (1, 0, Button::Left),
                    (0, -1, Button::Down),
                    (0, 1, Button::Up),
                ] {
                    let approach = (warp_tile.0 + dx, warp_tile.1 + dy);
                    if !map
                        .cell(approach.0, approach.1)
                        .is_some_and(LiveMapData::is_walkable_tile)
                    {
                        continue;
                    }
                    let Some(path) = astar_exact_field(
                        map,
                        approach,
                        &eff_blk,
                        ctx.avoid_grass,
                        Some(&graph.visit_heat),
                        Some(&graph.blocked_moves),
                    )
                    .or_else(|| {
                        let empty = HashSet::new();
                        (!eff_blk.iter().any(|(m, _, _)| m == &map.map_key)).then_some(())?;
                        astar_exact_field(map, approach, &empty, false, None, None)
                    }) else {
                        continue;
                    };
                    if best
                        .as_ref()
                        .is_none_or(|(_, _, best_path)| path.len() < best_path.len())
                    {
                        best = Some((approach, btn, path));
                    }
                }
                if let Some((approach, btn, path)) = best {
                    *goal_tile = approach;
                    *goal_push = Some(btn);
                    path_opt = Some(path);
                }
            }
        }
        let Some(path) = path_opt else {
            continue;
        };
        let tile = match &g {
            ExploreGoal::TraverseEdge { tile, .. } => *tile,
            _ => continue,
        };
        let is_entry = entry.is_some_and(|ep| (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs() <= 3);
        // Entry-warp cooldown: suppress only the warp tile we actually arrived
        // on. The old proximity test (<=3 tiles) also suppressed a DIFFERENT
        // nearby warp (Lavaridge B1F: entry (8,9), warp17 (8,6) at distance 3)
        // for 12 steps, so the maze route candidate never appeared.
        let entry_warp_hit = match &e.kind {
            DynamicEdgeKind::Warp { x, y } => graph.entry_warp_tile == Some((*x, *y)),
            DynamicEdgeKind::Border { .. } => false,
        };
        if entry_warp_hit && graph.current_step < graph.entry_warp_cooldown_until {
            continue;
        }
        let dk = e.dest_key.as_str();
        let d_heal = graph.hops_to_heal_hub(dk);
        let d_mart = graph.hops_to_mart_hub(dk);
        let d_unvis = graph.bfs_hops_to_pred(dk, |k| {
            (graph.visit_counts.get(k).copied().unwrap_or(0) == 0
                || graph.open_frontier_maps.contains(k))
                && !graph.arena_needs_grind(k, ctx.party_lv)
                && !graph.completed_map_keys.contains(k)
                && !graph.cleared_minor_rooms.contains(k)
                && !graph.epoch_exhausted_rooms.contains(k)
                && !graph.service_maps.contains(k)
        });
        let d_pend = if ctx.ignore_pending_objects() {
            99
        } else {
            graph.bfs_hops_to_pred(dk, |k| {
                graph.pending_object_maps.contains(k)
                    && !graph.arena_needs_grind(k, ctx.party_lv)
                    && !graph.service_maps.contains(k)
                    && !graph.cleared_minor_rooms.contains(k)
                    && !graph.epoch_exhausted_rooms.contains(k)
            })
        };
        let d_ep = graph.bfs_hops_to_pred(dk, |k| {
            !graph.epoch_visited.contains(k)
                && !graph.arena_needs_grind(k, ctx.party_lv)
                && !graph.cleared_minor_rooms.contains(k)
                && !graph.epoch_exhausted_rooms.contains(k)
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
            graph.bfs_hops_to_pred(dk, |k| {
                graph.grass_maps.contains(k) && !graph.arena_maps.contains(k)
            })
        } else {
            99
        };
        cands.push(SdsCand {
            key: e.edge_id.clone(),
            goal: g,
            kind: CandKind::Edge {
                tile,
                is_intra_map: e.dest_key == map.map_key,
                comp_uses: graph
                    .edge_comp_uses
                    .get(&(map.map_key.clone(), comp_id_now, e.edge_id.clone()))
                    .copied()
                    .unwrap_or(0),
                dest_comp_unvisited: graph
                    .portal_dest_comp
                    .get(&(map.map_key.clone(), comp_id_now, e.edge_id.clone()))
                    .is_none_or(|dc| !graph.visited_components.contains(dc)),
                is_outside_exit: e.dest_key != map.map_key
                    && !graph.arena_maps.contains(&e.dest_key)
                    && is_entry,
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

    // 7. Clustered SLAM '?' frontier (walkable tiles adjacent to unobserved '?' cells)
    let fw = map.width.max(0);
    let fh = map.height.max(0);
    if fw > 0 && fh > 0 && (0..fw).contains(&map.player.0) && (0..fh).contains(&map.player.1) {
        let mut dist = vec![u32::MAX; (fw * fh) as usize];
        let mut q = VecDeque::new();
        let warp_tiles = map.warp_tile_set();
        let fidx = |x: i32, y: i32| (y * fw + x) as usize;
        dist[fidx(map.player.0, map.player.1)] = 0;
        q.push_back(map.player);
        let mut frontier_pts: Vec<(usize, (i32, i32))> = Vec::new();
        while let Some((cx, cy)) = q.pop_front() {
            let d = dist[fidx(cx, cy)];
            let mut touches_unknown = false;
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (cx + dx, cy + dy);
                if nx < 0 || ny < 0 || nx >= fw || ny >= fh {
                    continue;
                }
                if map.cell(nx, ny) == Some('?') {
                    touches_unknown = true;
                    continue;
                }
                let ni = fidx(nx, ny);
                if dist[ni] != u32::MAX {
                    continue;
                }
                if !map.cell(nx, ny).is_some_and(LiveMapData::is_walkable_tile) {
                    continue;
                }
                if warp_tiles.contains(&(nx, ny)) {
                    continue;
                }
                if eff_blk.contains(&(map.map_key.clone(), nx, ny))
                    || solid_set.contains(&(nx, ny))
                    || graph
                        .blocked_moves
                        .contains(&(map.map_key.clone(), cx, cy, nx, ny))
                {
                    continue;
                }
                dist[ni] = d + 1;
                q.push_back((nx, ny));
            }
            if touches_unknown
                && (cx, cy) != map.player
                && !graph
                    .blocked_border_tiles
                    .contains(&(map.map_key.clone(), cx, cy))
            {
                let vh = graph
                    .visit_heat
                    .get(&(map.map_key.clone(), cx, cy))
                    .copied()
                    .unwrap_or(0.0);
                if vh < 2.4 {
                    frontier_pts.push((d as usize, (cx, cy)));
                }
            }
        }
        let n_f = frontier_pts.len();
        let mut seen = vec![false; n_f];
        let mut clusters: Vec<(usize, usize, f32, (i32, i32))> = Vec::new();
        for i in 0..n_f {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            let mut cq = VecDeque::new();
            cq.push_back(i);
            let mut members = Vec::new();
            while let Some(cur) = cq.pop_front() {
                members.push(frontier_pts[cur]);
                let (_, (ax, ay)) = frontier_pts[cur];
                for j in 0..n_f {
                    if !seen[j] {
                        let (_, (bx, by)) = frontier_pts[j];
                        if (ax - bx).abs() <= 2 && (ay - by).abs() <= 2 {
                            seen[j] = true;
                            cq.push_back(j);
                        }
                    }
                }
            }
            let heat_of = |pt: (i32, i32)| -> f32 {
                graph
                    .visit_heat
                    .get(&(map.map_key.clone(), pt.0, pt.1))
                    .copied()
                    .unwrap_or(0.0)
            };
            members.sort_by_key(|&(d, pt)| ((heat_of(pt) * 10.0).round() as i32, d, pt.0, pt.1));
            let csize = members.len();
            for (d_bfs, pt) in members.into_iter().take(3) {
                if let Some(p) = astar_exact_field(
                    map,
                    pt,
                    &eff_blk,
                    ctx.avoid_grass,
                    Some(&graph.visit_heat),
                    Some(&graph.blocked_moves),
                ) {
                    clusters.push((p.len().max(d_bfs), csize, heat_of(pt), pt));
                    break;
                }
            }
        }
        clusters.sort_by(|a, b| {
            ((a.2 * 10.0).round() as i32)
                .cmp(&((b.2 * 10.0).round() as i32))
                .then_with(|| a.0.cmp(&b.0))
                .then_with(|| b.1.cmp(&a.1))
        });
        for (plen, csize, heat, (fx, fy)) in clusters.into_iter().take(8) {
            cands.push(SdsCand {
                key: format!("frontier:{}:{fx},{fy}", map.map_key),
                goal: ExploreGoal::WalkTile { target: (fx, fy) },
                kind: CandKind::Frontier {
                    cluster_size: csize,
                    heat,
                },
                path_len: plen,
            });
        }
    }

    // HD-04 for borders: on the first visit to a map, the border just crossed
    // is at path 0 and narrowly outranks every distant character, so the agent
    // left without looking. Hold back that one edge for a bounded time while a
    // reachable character is untouched. Healing and macro trips that
    // lead back through it are never held.
    if graph.current_step < graph.entry_border_hold_until
        && !graph.prev_map.is_empty()
        && graph.visit_counts.get(&map.map_key).copied().unwrap_or(0) <= 1
        && ctx.heal_urgency < 0.50
        && ctx.recovery_target.is_none()
        && cands
            .iter()
            .any(|c| matches!(c.kind, CandKind::InteractObj { .. }))
    {
        cands.retain(|c| {
            !matches!(
                &c.kind,
                CandKind::Edge { edge, d_macro, .. }
                    if matches!(edge.kind, DynamicEdgeKind::Border { .. })
                        && edge.dest_key == graph.prev_map
                        && *d_macro >= 99
            )
        });
    }

    if cands.is_empty() && std::env::var_os("PP_NAV_DEBUG").is_some() {
        eprintln!(
            "[SDS_EMPTY map={} pos={:?} dims={}x{} objs={} obj_walked={} obj_interacted={} obj_tried={} obj_hit={} edges={} eff_blk={} virtual={} blocked_moves={} visited_heat={} warps={}]",
            map.map_key,
            map.player,
            map.width,
            map.height,
            map.real_objects().len(),
            dbg_obj_walked,
            dbg_obj_interacted,
            dbg_obj_tried,
            dbg_obj_hit,
            graph.edges.get(&map.map_key).map_or(0, |v| v.len()),
            eff_blk.len(),
            graph.virtual_obstacles.len(),
            graph.blocked_moves.len(),
            graph.visit_heat.len(),
            map.warps.len()
        );
    }
    cands
}

/// Doors at least this far (Manhattan) from the entry are on the other side of
/// a pass-through map. Twin doors of one building are 1-3 tiles apart.
const FAR_SIDE_DOOR_DIST: i32 = 15;

/// Choose next `ExploreGoal` using continuous matrix utilities, `Ledger`, `double_center_with_none`, `lapjv`, and `route`.
pub fn select_goal_sds(
    graph: &DynamicWorldGraph,
    sds: &mut SdsNavState,
    map: &LiveMapData,
    ctx: &SdsDecisionCtx<'_>,
) -> Option<(ExploreGoal, String, Routing, f32)> {
    let mut cands = enumerate_candidates(graph, map, ctx);
    drop_refusing_doors(graph, &mut cands);
    if std::env::var_os("PP_NAV_DEBUG").is_some() {
        let border: Vec<String> = cands
            .iter()
            .filter_map(|c| match &c.kind {
                CandKind::Edge { edge, .. }
                    if matches!(edge.kind, DynamicEdgeKind::Border { .. }) =>
                {
                    Some(format!("{}|path={}", edge.edge_id, c.path_len))
                }
                _ => None,
            })
            .collect();
        let edge_dests: Vec<String> = graph
            .edges
            .get(&map.map_key)
            .map(|es| es.iter().map(|e| e.dest_key.clone()).collect())
            .unwrap_or_default();
        let d_macro_dbg = ctx
            .macro_target
            .filter(|t| !t.is_empty())
            .map_or(99, |t| graph.bfs_hops_to_pred(&map.map_key, |k| k == t));
        eprintln!(
            "[SDS_CANDS map={} n={} border={:?} blocked_edges={} vobs={} bmv={} sbar={} macro={:?} d_macro={} edges={:?}]",
            map.map_key,
            cands.len(),
            border,
            graph.blocked_edges.len(),
            graph.virtual_obstacles.len(),
            graph.blocked_moves.len(),
            graph.script_barriers.len(),
            ctx.macro_target,
            d_macro_dbg,
            edge_dests
        );
    }
    let map_has_fresh_frontier = !map.has_service_counter()
        && !graph.completed_map_keys.contains(&map.map_key)
        && !graph.cleared_minor_rooms.contains(&map.map_key)
        && !graph.epoch_exhausted_rooms.contains(&map.map_key)
        && cands.iter().any(|c| {
            matches!(c.kind, CandKind::Frontier { cluster_size, heat } if cluster_size >= 2 && heat < 1.2)
        });
    sds.last_map_has_fresh_frontier = Some((map.map_key.clone(), map_has_fresh_frontier));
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
            CandKind::Edge {
                edge, is_intra_map, ..
            } if !*is_intra_map && matches!(edge.kind, DynamicEdgeKind::Warp { .. }) => {
                Some(edge.dest_key.as_str())
            }
            _ => None,
        })
        .collect::<HashSet<_>>()
        .len();
    let is_town_hub = distinct_warps >= 4;
    let in_service = map.has_service_counter();
    let in_arena = graph.is_arena_map(map);
    let indoor_ns = map.connections.is_empty() && !in_service;
    let has_coord_trigs = map.has_puzzle_tiles || map.grid.iter().flatten().any(|&c| c == '*');
    let frontier_count = cands
        .iter()
        .filter(|c| matches!(c.kind, CandKind::Frontier { .. }))
        .count();
    let has_intra_warps = cands.iter().any(|c| {
        matches!(
            &c.kind,
            CandKind::Edge {
                is_intra_map: true,
                ..
            }
        )
    });
    let duel_corridor_chamber = indoor_ns
        && !is_town_hub
        && (map.width * map.height) > 120
        && (map.width * map.height) <= 350
        && distinct_warps <= 2
        && map.warps.len() >= 2
        && map.warps.iter().any(|w| w.y >= map.height - 2)
        && map.warps.iter().any(|w| w.y <= 3);
    let arena_like = in_arena
        || (indoor_ns
            && (map.has_puzzle_tiles
                || has_coord_trigs
                || has_intra_warps
                || duel_corridor_chamber
                || cands.iter().any(|c| {
                    matches!(&c.kind, CandKind::Edge { edge, is_intra_map, .. }
                        if !*is_intra_map && graph.arena_maps.contains(&edge.dest_key))
                })));
    let arena_unfinished = arena_like && !graph.completed_map_keys.contains(&map.map_key);
    let is_leaf = (map.connections.is_empty() && frontier_count == 0)
        || (edge_count <= 1 && frontier_count == 0);
    let has_fresh_indoor_frontier = indoor_ns
        && cands
            .iter()
            .any(|c| matches!(c.kind, CandKind::Frontier { heat, .. } if heat < 1.0));
    let distinct_confirmed_exits = cands
        .iter()
        .filter_map(|c| match &c.kind {
            CandKind::Edge {
                edge, is_intra_map, ..
            } if !*is_intra_map && !DynamicWorldGraph::is_unexplored_dest(&edge.dest_key) => {
                Some(edge.dest_key.as_str())
            }
            _ => None,
        })
        .collect::<HashSet<_>>()
        .len();
    let area_excess = (((map.width * map.height) as f32) / 200.0 - 1.0).clamp(0.0, 2.0);
    let extra_exits = distinct_confirmed_exits.saturating_sub(1) as f32;
    let passthrough_damp = if map.connections.is_empty() && !in_arena && !in_service {
        1.0 / (1.0 + 2.8 * area_excess * extra_exits)
    } else {
        1.0
    };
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
        (graph.visit_counts.get(k).copied().unwrap_or(0) == 0
            || graph.open_frontier_maps.contains(k))
            && !graph.arena_needs_grind(k, ctx.party_lv)
            && !graph.completed_map_keys.contains(k)
            && !graph.cleared_minor_rooms.contains(k)
            && !graph.epoch_exhausted_rooms.contains(k)
            && !graph.service_maps.contains(k)
    });
    let cur_d_pend = if ctx.ignore_pending_objects() {
        99
    } else {
        graph.bfs_hops_to_pred(&map.map_key, |k| {
            graph.pending_object_maps.contains(k)
                && !graph.arena_needs_grind(k, ctx.party_lv)
                && !graph.service_maps.contains(k)
                && !graph.cleared_minor_rooms.contains(k)
                && !graph.epoch_exhausted_rooms.contains(k)
        })
    };
    let cur_d_ep = graph.bfs_hops_to_pred(&map.map_key, |k| {
        !graph.epoch_visited.contains(k)
            && !graph.arena_needs_grind(k, ctx.party_lv)
            && !graph.cleared_minor_rooms.contains(k)
            && !graph.epoch_exhausted_rooms.contains(k)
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
    ) = (
        99usize, 99usize, 99usize, 99usize, 99usize, 99usize, 99usize, 99usize, 99usize,
    );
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
        cur_d > 0 && d < 99 && (d < cur_d || (min_d >= cur_d && d == min_d))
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
    let restocking = graph.current_step < graph.resupply_until;
    let eff_su = (su * (1.0 - eff_hu)).clamp(0.0, 1.0);
    let arena_inside = arena_unfinished && !grind_mode && eff_hu < 0.50;
    let arena_in_f = arena_inside as u8 as f32;
    let has_interior_action = arena_inside
        && cands.iter().any(|c| match &c.kind {
            CandKind::SpecialTile { .. } | CandKind::InteractObj { .. } => true,
            CandKind::Frontier { .. } => !is_town_hub,
            CandKind::Edge {
                edge,
                is_intra_map,
                comp_uses,
                dest_comp_unvisited,
                is_outside_exit,
                ..
            } => {
                // While an arena is unfinished, ANY edge that leaves the arena
                // (not only the entry-proximate one) is an outside exit. The
                // old is_outside_exit was true only near the entry tile, so a
                // far town door (Lavaridge 1F (13,18)) was scored as an
                // interior arena portal (0.771 vs interior warp 0.761) and the
                // agent left the gym with the boss still alive.
                let leaves_arena = arena_unfinished
                    && edge.dest_key != map.map_key
                    && !graph.arena_maps.contains(&edge.dest_key);
                // While the arena is unfinished, ANY interior edge (regardless of
                // its comp_uses / visited-component quota) is interior action.
                // After 4+ uses the quota made has_interior_action false and the
                // town exit (0.554) came back undamped.
                !(*is_outside_exit || leaves_arena)
            }
            _ => false,
        });
    let service_interior_f = in_service as u8 as f32;
    let resume_hop = if grind_mode {
        None
    } else {
        graph.resume_first_hop(&map.map_key, compute_component_id(map))
    };
    let arena_f = (grind_mode
        || resume_hop.is_some()
        || ctx.recovery_target.is_some()
        || !graph.arena_retreat_maps.is_empty()
        || arena_unfinished) as u8 as f32;
    let has_macro_f =
        ctx.macro_target
            .is_some_and(|t| !t.is_empty() && t != map.map_key.as_str()) as u8 as f32;
    let macro_is_arena_f = ctx
        .macro_target
        .is_some_and(|t| graph.arena_maps.contains(t)) as u8 as f32;
    let arena_macro_damp = (1.0 - 0.55 * arena_f * (1.0 - macro_is_arena_f))
        * (1.0 - 0.85 * (has_interior_action as u8 as f32) * (1.0 - macro_is_arena_f));
    let svc_exit_boost = service_interior_f * (1.0 - eff_hu) * (1.0 - eff_su);
    let macro_has_urgent_priority = ctx.macro_target.is_some_and(|t| {
        !t.is_empty()
            && !graph.epoch_exhausted_rooms.contains(t)
            && (graph.arena_maps.contains(t)
                || graph.arena_retreat_maps.contains(t)
                || graph.visit_counts.get(t).copied().unwrap_or(0) == 0
                || !graph.epoch_visited.contains(t)
                || (!ctx.ignore_pending_objects() && graph.pending_object_maps.contains(t))
                || graph.open_frontier_maps.contains(t))
    });
    let macro_has_any_info = macro_has_urgent_priority
        || ctx.macro_target.is_some_and(|t| {
            !t.is_empty()
                && (graph.open_frontier_maps.contains(t) || graph.has_unvisited_neighbor(t))
        });
    let macro_info_damp = if map_has_fresh_frontier && !macro_has_urgent_priority {
        0.35
    } else if !map_has_fresh_frontier && cur_d_unvis < 99 && !macro_has_any_info {
        0.35
    } else {
        1.0
    };

    // While training is the errand, a half-empty bag must not hand the turn to houses that
    // were never opened: one potion left sent the pilot through three of them first.
    let shop_cut = if grind_mode { 0.20 } else { 0.65 };
    let house_cut = if grind_mode { 1.0 - shop_cut * eff_su } else { 1.0 };
    let row_weights = [
        (eff_hu + ctx.row_boost[0]).clamp(0.0, 1.0),
        (0.88 * eff_su + ctx.row_boost[1] * (1.0 - eff_hu)).clamp(0.0, 0.96),
        ((0.98 * arena_f + ctx.row_boost[2]) * (1.0 - eff_hu) * (1.0 - shop_cut * eff_su))
            .clamp(0.0, 1.0),
        ((0.92 + ctx.row_boost[3]) * (1.0 - 0.78 * eff_hu) * (1.0 - service_interior_f))
            .clamp(0.0, 1.0),
        ((0.88 * (1.0 - 0.72 * eff_hu)
            + 0.10 * svc_exit_boost
            + ctx.row_boost[4] * (1.0 - 0.72 * eff_hu))
            * house_cut)
            .clamp(0.0, 1.0),
        ((0.94 * has_macro_f + ctx.row_boost[5])
            * (1.0 - eff_hu)
            * arena_macro_damp
            * macro_info_damp
            * has_macro_f)
            .clamp(0.0, 0.98),
    ];

    // Domain-neutral situation routing (T0..T5). The topology selects the
    // active partial matrix BEFORE double_center_with_none, so a change in one
    // topology cannot move another topology's column means.
    let patrolling_npc = map.real_objects().iter().any(|o| {
        let m = o.movement_type.to_ascii_uppercase();
        m.contains("WANDER") || m.contains("WALK") || m.contains("RUN")
    });
    let signals = NavSituationSignals {
        in_battle: false,
        ram_dialog: false,
        transition_settle: false,
        visual_ui_only: false,
        indoor: indoor_ns || in_service,
        multi_floor_warp: has_intra_warps,
        puzzle_or_switch: map.has_puzzle_tiles || has_coord_trigs,
        patrolling_npc,
        service_counter: in_service,
        service_demand: eff_hu > 0.05 || eff_su > 0.05,
        stall_recovery: ctx.room_exit_blocked && graph.has_clearable_blockers(),
    };
    let nav_topology = route_nav_situation(&signals);
    sds.last_topology = Some(nav_topology);
    let mut row_weights = row_weights;
    let topo_mask = nav_topology.row_mask();
    for r in 0..6 {
        if !topo_mask[r] {
            row_weights[r] = 0.0;
        }
    }

    let has_fresh_town_frontier = is_town_hub
        && cands.iter().any(|c| {
            matches!(c.kind, CandKind::Frontier { cluster_size, heat } if cluster_size >= 2 && heat < 0.8)
        });
    let town_border_damp = if has_fresh_town_frontier { 0.68 } else { 1.0 };

    let edge_returns_to_prev_comp = |edge: &crate::world_nav::DynamicEdge| -> bool {
        graph.prev_comp.as_ref().is_some_and(|pc| {
            pc.0 == edge.dest_key
                && (graph
                    .edge_last_dest_comp
                    .get(&(map.map_key.clone(), edge.edge_id.clone()))
                    .is_some_and(|dc| dc == pc)
                    || graph
                        .portal_dest_comp
                        .get(&(map.map_key.clone(), comp_id, edge.edge_id.clone()))
                        .is_some_and(|dc| dc == pc))
        })
    };
    let mut dest_exit_counts: HashMap<&str, usize> = HashMap::new();
    let mut dest_has_alt_exit: HashSet<&str> = HashSet::new();
    let untried_far_side = |edge: &crate::world_nav::DynamicEdge, is_entry: bool| -> bool {
        map.connections.is_empty()
            && edge.dest_key == graph.prev_map
            && !is_entry
            && !graph.service_maps.contains(&edge.dest_key)
            && match edge.kind {
                DynamicEdgeKind::Warp { x, y } => {
                    graph.warp_doorway_visits(&map.map_key, &edge.dest_key, x, y) == 0
                        && entry.is_some_and(|(ex, ey)| {
                            (x - ex).abs() + (y - ey).abs() >= FAR_SIDE_DOOR_DIST
                        })
                }
                DynamicEdgeKind::Border { .. } => false,
            }
    };
    let has_untried_far_side = cands.iter().any(|c| {
        matches!(&c.kind, CandKind::Edge { edge, is_entry, .. } if untried_far_side(edge, *is_entry))
    });
    for c in &cands {
        if let CandKind::Edge {
            edge,
            is_entry,
            is_intra_map,
            ..
        } = &c.kind
        {
            if !*is_intra_map {
                *dest_exit_counts.entry(edge.dest_key.as_str()).or_insert(0) += 1;
                if !*is_entry && !edge_returns_to_prev_comp(edge) {
                    dest_has_alt_exit.insert(edge.dest_key.as_str());
                }
            }
        }
    }

    let nearest_new_border = cands
        .iter()
        .filter(|c| {
            matches!(&c.kind, CandKind::Edge { edge, .. }
                if matches!(edge.kind, DynamicEdgeKind::Border { .. })
                    && graph.visit_counts.get(&edge.dest_key).copied().unwrap_or(0) == 0
                    && !graph.completed_map_keys.contains(&edge.dest_key))
        })
        .map(|c| c.path_len)
        .min();
    for (c_idx, cand) in cands.iter().enumerate() {
        let same_comp_uturn_damp = if let CandKind::Edge {
            edge,
            is_entry,
            is_intra_map,
            ..
        } = &cand.kind
        {
            let same_dest_exits = if *is_intra_map {
                0
            } else {
                dest_exit_counts
                    .get(edge.dest_key.as_str())
                    .copied()
                    .unwrap_or(0)
            };
            if same_dest_exits >= 2
                && edge.dest_key == graph.prev_map
                && dest_has_alt_exit.contains(edge.dest_key.as_str())
                && (*is_entry || edge_returns_to_prev_comp(edge))
            {
                0.38
            } else {
                1.0
            }
        } else {
            1.0
        };
        // Row 0: Heal
        if row_weights[0] >= TAU_ACTIVE {
            let no_reachable_heal_hub = !has_valid_heal_hub || cur_heal_hops >= 99;
            let indoor_heal_retreat = in_arena
                || (indoor_ns && !is_town_hub && distinct_warps <= 2 && frontier_count == 0);
            let indoor_heal_inspect = !in_arena
                && indoor_ns
                && !is_town_hub
                && frontier_count > 0
                && no_reachable_heal_hub;
            let front_damp = if indoor_heal_retreat { 0.30 } else { 1.0 };
            let inspect_edge_damp = if indoor_heal_inspect { 0.65 } else { 1.0 };
            let v0 = match &cand.kind {
                CandKind::HealCounter => 1.00,
                CandKind::Frontier { cluster_size, heat }
                    if !has_valid_heal_hub || cur_heal_hops >= 3 =>
                {
                    let front_base = if indoor_heal_inspect { 0.62 } else { 0.54 };
                    front_damp * (front_base + 0.04 * ((*cluster_size).min(6) as f32 / 6.0))
                        / ((1.0 + 0.015 * cand.path_len as f32) * (1.0 + 0.85 * *heat))
                }
                CandKind::Edge {
                    edge,
                    is_entry,
                    d_heal,
                    is_intra_map,
                    ..
                } => {
                    let is_border_f =
                        matches!(edge.kind, DynamicEdgeKind::Border { .. }) as u8 as f32;
                    let vc = graph.visit_counts.get(&edge.dest_key).copied().unwrap_or(0);
                    let heal_discoverable_f = (!graph.cleared_minor_rooms.contains(&edge.dest_key)
                        && !graph.epoch_exhausted_rooms.contains(&edge.dest_key)
                        && !graph.arena_maps.contains(&edge.dest_key)
                        && !graph.arena_retreat_maps.contains(&edge.dest_key)
                        && !graph.non_heal_hubs.contains(&edge.dest_key)
                        && (!graph.mart_hubs.contains(&edge.dest_key)
                            || graph.heal_hubs.contains(&edge.dest_key)))
                        as u8 as f32;
                    let is_entry_f = (*is_entry) as u8 as f32;
                    let unvis_strict = 1.0 / (1.0 + 12.0 * vc as f32);
                    let far_hub_f = ((cur_heal_hops.min(4) as f32 - 1.0) / 2.0).clamp(0.0, 1.0);
                    let f_known_heal = (valid_hop(cur_heal_hops, *d_heal, min_d_heal) as u8 as f32)
                        * (0.90 + 0.06 * eff_hu.max(0.25))
                        / (1.0 + 0.35 * (*d_heal + 1) as f32);
                    let f_town_discover = (is_town_hub as u8 as f32)
                        * (1.0 - is_border_f)
                        * unvis_strict
                        * heal_discoverable_f
                        * 0.64
                        * (-(cand.path_len as f32) / 60.0).exp();
                    let f_no_hub_discover = (no_reachable_heal_hub as u8 as f32)
                        * (1.0 - is_border_f)
                        * unvis_strict
                        * heal_discoverable_f
                        * inspect_edge_damp
                        * 0.58
                        / (1.0 + 0.015 * cand.path_len as f32);
                    let dest_edges = graph.edges.get(&edge.dest_key);
                    let dest_has_border = dest_edges.is_some_and(|es| {
                        es.iter()
                            .any(|e| matches!(e.kind, DynamicEdgeKind::Border { .. }))
                    });
                    let dest_edge_cnt = dest_edges.map_or(0, |es| es.len());
                    let dest_is_hub_f = if dest_has_border || dest_edge_cnt >= 3 {
                        1.0
                    } else if dest_edge_cnt >= 2 {
                        0.72
                    } else {
                        0.0
                    };
                    let f_indoor_heal_exit = (indoor_heal_retreat as u8 as f32)
                        * (no_reachable_heal_hub as u8 as f32)
                        * ((!*is_intra_map) as u8 as f32)
                        * (1.0 - is_border_f)
                        * ((!DynamicWorldGraph::is_unexplored_dest(&edge.dest_key)) as u8 as f32)
                        * heal_discoverable_f
                        * dest_is_hub_f
                        * 0.68
                        / (1.0 + 0.012 * cand.path_len as f32);
                    let f_border_discover = is_border_f
                        * unvis_strict
                        * (1.0 - is_entry_f)
                        * ((cand.path_len <= 60) as u8 as f32)
                        * (0.20 + 0.28 * far_hub_f);
                    let s0 = f_known_heal
                        .max(f_town_discover)
                        .max(f_no_hub_discover)
                        .max(f_indoor_heal_exit)
                        .max(f_border_discover);
                    if s0 > 0.10 {
                        s0
                    } else {
                        ABSENT
                    }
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
                    if restocking {
                        // Going back in empty-handed repeats the loss: the way
                        // to the shop counts almost like the counter itself.
                        0.98 / (1.0 + 0.02 * (*d_mart + 1) as f32)
                    } else {
                        0.85 / (1.0 + 0.35 * (*d_mart + 1) as f32)
                    }
                }
                _ => ABSENT,
            };
        }

        // Row 2: Arena retreat / Post-whiteout recovery / Grind
        if row_weights[2] >= TAU_ACTIVE {
            let v2 = match &cand.kind {
                CandKind::SpecialTile { uses } => {
                    (0.95 * arena_in_f + 0.45 * (1.0 - arena_in_f))
                        / (1.0 + 0.02 * cand.path_len as f32 + 0.55 * *uses as f32)
                }
                CandKind::Frontier { cluster_size, heat } if arena_inside => {
                    (0.78 + 0.04 * ((*cluster_size).min(6) as f32 / 6.0))
                        / ((1.0 + 0.01 * cand.path_len as f32) * (1.0 + 0.85 * *heat))
                }
                CandKind::GrassTile { heat } if grind_mode => {
                    // Known grass 59 tiles away lost to a door that had not been opened.
                    0.95 / (1.0 + 0.006 * cand.path_len as f32 + 0.12 * heat)
                }
                CandKind::InteractObj { .. }
                    if !grind_mode
                        && arena_inside
                        && !graph.completed_map_keys.contains(&map.map_key) =>
                {
                    0.98 / (1.0 + 0.005 * cand.path_len as f32)
                }
                CandKind::Edge {
                    edge,
                    d_recovery,
                    d_arena_retreat,
                    d_grass,
                    comp_uses,
                    dest_comp_unvisited,
                    is_outside_exit,
                    ..
                } => {
                    let suppressed = graph.arena_needs_grind(&edge.dest_key, ctx.party_lv);
                    if suppressed {
                        ABSENT
                    } else if grind_mode {
                        let vc = graph.visit_counts.get(&edge.dest_key).copied().unwrap_or(0);
                        let is_border_f =
                            matches!(edge.kind, DynamicEdgeKind::Border { .. }) as u8 as f32;
                        let f_grass_hop =
                            // Training is the errand now: unvisited houses on the way
                            // (0.68-0.77) must not win against the grass next door.
                            (valid_hop(cur_d_grass, *d_grass, min_d_grass) as u8 as f32) * 0.98
                                / (1.0 + 0.04 * *d_grass as f32);
                        let f_border_unvis = is_border_f * ((vc == 0) as u8 as f32) * 0.60;
                        let s2 = f_grass_hop.max(f_border_unvis);
                        if s2 > 0.01 {
                            s2
                        } else {
                            ABSENT
                        }
                    } else {
                        let f_rec = (valid_hop(cur_d_recovery, *d_recovery, min_d_recovery) as u8
                            as f32)
                            * 0.98
                            / (1.0 + 0.03 * (*d_recovery) as f32);
                        let f_ret =
                            (valid_hop(cur_d_arena_retreat, *d_arena_retreat, min_d_arena_retreat)
                                as u8 as f32)
                                * 0.97
                                / (1.0 + 0.03 * (*d_arena_retreat) as f32);
                        let outside_eff = *is_outside_exit
                            || (arena_unfinished
                                && edge.dest_key != map.map_key
                                && !graph.arena_maps.contains(&edge.dest_key));
                        let unvis_f = (*dest_comp_unvisited) as u8 as f32;
                        let f_prog = arena_in_f
                            * ((!outside_eff) as u8 as f32)
                            * (0.94 * unvis_f + 0.46 * (1.0 - unvis_f))
                            / (1.0 + 0.015 * cand.path_len as f32 + 0.65 * *comp_uses as f32);
                        let f_resume =
                            0.98 * (resume_hop.as_deref() == Some(edge.edge_id.as_str())) as u8 as f32;
                        let s2 = f_rec.max(f_ret).max(f_prog).max(f_resume);
                        if s2 > 0.01 {
                            s2
                        } else {
                            ABSENT
                        }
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
                    is_blocking_obj,
                    is_live_npc,
                    is_progress_anchor,
                } => {
                    let live_indoor = ((*is_live_npc && indoor_ns && !is_town_hub && !arena_like)
                        as u8 as f32)
                        * (1.0 - eff_hu).clamp(0.0, 1.0);
                    let pen = 0.35 * (*is_wandering as u8 as f32)
                        + 0.20 * ((!in_arena && ctx.avoid_grass && *is_trainer) as u8 as f32);
                    let f_near_item = ((*is_stationary_item && cand.path_len <= 5) as u8 as f32)
                        * 0.96
                        / (1.0 + 0.03 * cand.path_len as f32);
                    let f_blocker = (*is_blocking_obj as u8 as f32) * 0.98
                        / (1.0 + 0.04 * cand.path_len as f32);
                    let sweep_room_f = (is_leaf as u8 as f32) * passthrough_damp;
                    // Stationary NPCs/trainers are story-progress anchors in
                    // caves/houses, not optional room-sweep clutter. Keep them
                    // competitive even on large multi-exit passthrough maps
                    // (e.g. a tunnel guard or gym leader), while wandering NPCs
                    // and pickups retain the damped sweep utility. Line-of-sight
                    // prevents anchoring on NPCs behind rocks/other obstacles.
                    let progress_obj_f =
                        (indoor_ns && !is_town_hub && *is_progress_anchor) as u8 as f32;
                    let base_obj = (0.08 + 0.80 * sweep_room_f)
                        .max(0.98 * live_indoor)
                        .max(0.94 * progress_obj_f);
                    let d_coef = 0.02 * (1.0 - live_indoor) + 0.008 * live_indoor;
                    let f_obj = base_obj / (1.0 + d_coef * cand.path_len as f32 + pen);
                    f_near_item.max(f_blocker).max(f_obj)
                }
                _ => ABSENT,
            };
        }

        // Row 4: Advance Frontier, Pass-Through Traversal & Service Exit (pure continuous feature blend)
        if row_weights[4] >= TAU_ACTIVE {
            if let CandKind::Frontier { cluster_size, heat } = &cand.kind {
                let base = if *cluster_size >= 2 { 0.85 } else { 0.74 }
                    + 0.05 * ((*cluster_size).min(8) as f32 / 8.0);
                let macro_yield = 1.0
                    - 0.58
                        * has_macro_f
                        * macro_info_damp
                        * (ctx.row_boost[5] / 0.25).clamp(0.0, 1.0);
                let v4 = (1.0 - service_interior_f) * macro_yield * base
                    / ((1.0 + 0.008 * cand.path_len as f32) * (1.0 + 0.85 * *heat));
                if v4 > 0.01 {
                    raw[4][c_idx] = v4;
                }
            }
            if let CandKind::Edge {
                edge,
                tile,
                is_entry,
                d_unvis,
                d_pend,
                d_ep,
                d_recovery,
                d_arena_retreat,
                d_macro,
                is_intra_map,
                comp_uses,
                dest_comp_unvisited,
                is_outside_exit,
                ..
            } = &cand.kind
            {
                let vc = graph.visit_counts.get(&edge.dest_key).copied().unwrap_or(0);
                let is_border_f = matches!(edge.kind, DynamicEdgeKind::Border { .. }) as u8 as f32;
                let is_svc_f = graph.service_maps.contains(&edge.dest_key) as u8 as f32;
                let is_cleared_f = (graph.cleared_minor_rooms.contains(&edge.dest_key)
                    || graph.epoch_exhausted_rooms.contains(&edge.dest_key))
                    as u8 as f32;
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
                // A forest or tunnel can join two halves of one route: both doors
                // lead to the map we came from, but a door far from the way in
                // is the way through, not the way back.
                let is_untried_far_side = untried_far_side(edge, *is_entry);
                let is_untried_distinct_door = is_untried_distinct_door || is_untried_far_side;
                let eff_vc = if is_untried_distinct_door { 0 } else { vc };

                let sup_f = (!graph.arena_needs_grind(&edge.dest_key, ctx.party_lv)) as u8 as f32;
                let svc_int_exit_f = service_interior_f * (1.0 - eff_hu) * (1.0 - eff_su);
                let bottom_warp_f = match edge.kind {
                    DynamicEdgeKind::Warp { y, .. } if y >= map.height - 2 => 1.0,
                    _ => 0.0,
                };

                let novelty_f = 1.0 / (1.0 + 6.0 * eff_vc as f32);
                let revisit_f = 1.0 - novelty_f;
                let svc_suppress =
                    1.0 - 0.72 * is_svc_f * (1.0 - eff_hu) * (has_valid_heal_hub as u8 as f32);
                let cleared_suppress = 1.0 - 0.62 * is_cleared_f;
                let entry_factor = 1.0 - 0.35 * is_entry_f;

                let f_town_bldg = (is_town_hub as u8 as f32)
                    * (1.0 - is_border_f)
                    * (1.0 - is_cleared_f)
                    * (1.0 - is_svc_f)
                    * 0.90
                    / (1.0 + 0.0012 * cand.path_len as f32);
                let f_border = is_border_f * (1.0 - is_comp_f) * town_border_damp * 0.82
                    / (1.0 + 0.002 * cand.path_len as f32);
                let f_untried_door = (is_untried_distinct_door as u8 as f32) * 0.81
                    / (1.0 + 0.004 * cand.path_len as f32);
                let f_generic_warp =
                    (1.0 - is_border_f) * (1.0 - is_svc_f) * (1.0 - is_cleared_f) * 0.76
                        / (1.0 + 0.004 * cand.path_len as f32);
                let macro_yield = 1.0
                    - 0.58
                        * has_macro_f
                        * macro_info_damp
                        * (ctx.row_boost[5] / 0.25).clamp(0.0, 1.0);
                // Without progress for a long time, an unseen building at hand comes before
                // an unseen border at least twice as far. The far one used to win and cost
                // up to 1,100 steps, with the next step of the story behind the near door.
                let near_door = graph.no_progress_ticks >= 360
                    && !map.connections.is_empty()
                    && !is_town_hub
                    && matches!(edge.kind, DynamicEdgeKind::Warp { .. })
                    && vc == 0
                    && !*is_entry
                    && is_svc_f < 0.5
                    && is_cleared_f < 0.5
                    && nearest_new_border.is_some_and(|b| cand.path_len * 2 <= b);
                let f_near_door = (near_door as u8 as f32) * 0.90
                    / (1.0 + 0.0012 * cand.path_len as f32);
                let u_novel = novelty_f
                    * f_town_bldg
                        .max(f_near_door)
                        .max(f_border)
                        .max(f_untried_door)
                        .max(f_generic_warp)
                        .max(0.28)
                    * svc_suppress
                    * cleared_suppress
                    * entry_factor
                    * macro_yield;

                let vc_decay = 1.0 + 0.04 * vc.min(6).saturating_sub(1) as f32;
                let m_base = 0.26 / (1.0 + 0.40 * (vc.min(5) + door_vc.min(4)) as f32);
                let m_unvis = (valid_hop(cur_d_unvis, *d_unvis, min_d_unvis) as u8 as f32) * 0.78
                    / (1.0 + 0.035 * (*d_unvis + 1) as f32);
                let m_pend = ((is_svc_f < 0.5 && valid_hop(cur_d_pend, *d_pend, min_d_pend)) as u8
                    as f32)
                    * 0.55
                    / (1.0 + 0.15 * (*d_pend + 1) as f32)
                    / (1.0 + 0.18 * vc.min(8) as f32);
                let m_ep = ((is_cleared_f < 0.5 && valid_hop(cur_d_ep, *d_ep, min_d_ep)) as u8
                    as f32)
                    * 0.54
                    / (1.0 + 0.12 * (*d_ep + 1) as f32)
                    / vc_decay;
                let prev_door_damp = if edge.dest_key == graph.prev_map && vc >= 2 && *d_unvis > 1 {
                    1.0 / (1.0 + 0.35 * door_vc.min(6) as f32)
                } else {
                    1.0
                };
                let entry_frontier_damp =
                    1.0 - (0.10 + 0.45 * (has_fresh_indoor_frontier as u8 as f32)) * is_entry_f;
                let m_frontier = m_unvis.max(m_pend) * entry_frontier_damp;
                let m_revisit = m_base.max(m_ep) * (1.0 - 0.45 * is_entry_f);
                let u_mhop = revisit_f
                    * m_frontier.max(m_revisit)
                    * prev_door_damp
                    * same_comp_uturn_damp
                    * (1.0 - 0.65 * is_svc_f.max(is_cleared_f));

                let d_ent_f =
                    entry.map_or(0, |ep| (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs()) as f32;
                let far_exit_f = (d_ent_f >= 10.0) as u8 as f32;
                let u_passthrough = (1.0 - passthrough_damp)
                    * (1.0 - eff_hu)
                    * (1.0 - is_svc_f)
                    * (1.0 - is_cleared_f)
                    * far_exit_f
                    * (0.89 + (d_ent_f * 0.001).min(0.05))
                    / (1.0 + 0.25 * door_vc as f32)
                    / (1.0 + 0.004 * cand.path_len as f32);

                let north_goal_f = (valid_hop(cur_d_recovery, *d_recovery, min_d_recovery)
                    || valid_hop(cur_d_arena_retreat, *d_arena_retreat, min_d_arena_retreat)
                    || valid_hop(cur_d_macro, *d_macro, min_d_macro)
                    || valid_hop(cur_d_unvis, *d_unvis, min_d_unvis))
                    as u8 as f32;
                let north_prog_f =
                    (1.0 - bottom_warp_f) * (1.0 - is_entry_f) * novelty_f.max(north_goal_f);
                let u_svc_exit = svc_int_exit_f
                    * (0.98 * north_prog_f)
                        .max(0.92 * bottom_warp_f + 0.80 * (1.0 - bottom_warp_f) * is_entry_f);
                let v4_base = u_svc_exit.max(
                    (1.0 - service_interior_f) * sup_f * u_novel.max(u_mhop).max(u_passthrough),
                );
                let outside_eff = *is_outside_exit
                    || (arena_unfinished
                        && edge.dest_key != map.map_key
                        && !graph.arena_maps.contains(&edge.dest_key));
                let arena_portal_f =
                    (*is_intra_map || (arena_inside && !outside_eff)) as u8 as f32;
                let unvis_comp_f = (*dest_comp_unvisited) as u8 as f32;
                let u_arena_portal = (1.0 - service_interior_f)
                    * (0.86 * unvis_comp_f + 0.36 * (1.0 - unvis_comp_f))
                    / (1.0 + 0.015 * cand.path_len as f32 + 0.55 * *comp_uses as f32);
                // Keep an unfinished arena from leaking out. 0.12 was not enough
                // (town 0.0726 vs interior 0.0624) and even 0.02 left 0.0111 vs
                // floor 0.01. With an interior action still available the exit
                // is suppressed completely (ABSENT) until the arena is finished
                // or healing/recovery disables arena_inside.
                let outside_damp = if has_interior_action && outside_eff { 0.0 } else { 1.0 };
                let v4 = ((1.0 - arena_portal_f) * v4_base + arena_portal_f * u_arena_portal)
                    * outside_damp;
                if v4 > 0.01 {
                    raw[4][c_idx] = v4;
                }
            }
        }

        // Row 5: Capability/recovery macro directive (JEV GOTO_MAP is advisory-only).
        if row_weights[5] >= TAU_ACTIVE {
            if let CandKind::Edge {
                edge,
                is_entry,
                d_macro,
                is_intra_map,
                is_outside_exit,
                ..
            } = &cand.kind
            {
                if !*is_intra_map && valid_hop(cur_d_macro, *d_macro, min_d_macro) {
                    let bridge_damp = if min_d_macro >= cur_d_macro {
                        let entry_d = 1.0 - 0.18 * (*is_entry as u8 as f32);
                        let prev_d = 1.0 - 0.12 * ((edge.dest_key == graph.prev_map) as u8 as f32);
                        entry_d * prev_d
                    } else {
                        1.0
                    };
                    let outside_eff = *is_outside_exit
                        || (arena_unfinished
                            && edge.dest_key != map.map_key
                            && !graph.arena_maps.contains(&edge.dest_key));
                    let outside_damp =
                        if has_interior_action && outside_eff { 0.0 } else { 1.0 };
                    // The advice names a map, not a door. While a way through is
                    // still unused, doors already used only lead back.
                    let walk_back_damp =
                        if has_untried_far_side && !untried_far_side(edge, *is_entry) {
                            0.6
                        } else {
                            1.0
                        };
                    raw[5][c_idx] = (0.94
                        * bridge_damp
                        * outside_damp
                        * same_comp_uturn_damp
                        * walk_back_damp)
                        / (1.0 + 0.08 * (*d_macro + 1) as f32 + 0.004 * cand.path_len as f32);
                }
            }
        }

        // Apply Row Weight + Per-(map, component_id, cand_key) SDS Ledger Premium/Discount
        let (mult, friction) = sds.candidate_sds_adjustment(&scope_primary, &cand.key);
        let is_rematch = matches!(
            &cand.kind,
            CandKind::Edge { edge, .. }
                if (graph.arena_retreat_maps.contains(&edge.dest_key)
                    && graph.arena_whiteouts.contains_key(&edge.dest_key)
                    && !graph.completed_map_keys.contains(&edge.dest_key))
                    || resume_hop.as_deref() == Some(edge.edge_id.as_str())
        );
        for r in 0..6 {
            if row_weights[r] < TAU_ACTIVE {
                raw[r][c_idx] = ABSENT;
                continue;
            }
            let v = raw[r][c_idx];
            if v >= 0.0 && v.is_finite() {
                // The local no-progress ledger discounts locally repeated
                // choices, but it must not erase the global macro directive:
                // a multi-hop route revisits maps without local progress, and
                // once every candidate saturates at the 0.01 floor the agent
                // sweeps houses forever (stage_02 replay 19:57: Littleroot
                // Town, macro=PETALBURGCITYHOUSE2, top1=top2=0.010, picked a
                // house). Row 5 keeps its raw macro score.
                // The same holds for a rematch: every lost match is a trip
                // without progress, so the ledger buried exactly the door the
                // agent had to take. Losing twice asks for training instead,
                // which bounds the exemption.
                // A shop behind that same door is buried with it, so restocking
                // is exempt too, for a limited time after the loss.
                let restock = r == 1 && restocking;
                let (mult_r, friction_r) = if r == 5 || (r == 2 && is_rematch) || restock {
                    (1.0, 0.0)
                } else {
                    (mult, friction)
                };
                raw[r][c_idx] = (row_weights[r] * v * mult_r - friction_r).clamp(0.01, 1.0);
            }
        }
    }

    if std::env::var_os("PP_NAV_DEBUG").is_some() {
        // Debug score dump. The default is an inert sentinel (no stage/map
        // literal in runtime code); a replay selects its own map or key with
        // PP_SDS_DEBUG_MATCH=<substring> (or "*").
        let dbg_match =
            std::env::var("PP_SDS_DEBUG_MATCH").unwrap_or_else(|_| "__no_match__".to_string());
        for (i, c) in cands.iter().enumerate() {
            if dbg_match == "*" || c.key.contains(&dbg_match) || map.map_key.contains(&dbg_match) {
                eprintln!(
                    "[SDS_SCORE map={} key={} path={} raw={:?} rw={:?}]",
                    map.map_key,
                    c.key,
                    c.path_len,
                    (0..6).map(|r| raw[r][i]).collect::<Vec<_>>(),
                    row_weights
                );
            }
        }
    }

    // Filter out completely inactive rows so `double_center_with_none` stats only include active intents
    let active_row_ids = active_partial_row_ids(&raw, nav_topology);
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
                let (best_ai, best_raw) = active_mat
                    .iter()
                    .enumerate()
                    .filter_map(|(ri, row)| {
                        let v = row[c_idx];
                        (v.is_finite() && v >= 0.0).then_some((ri, v))
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1))
                    .unwrap_or((ai, active_mat[ai][c_idx]));
                let r_orig = active_row_ids[best_ai];
                let best_cent = centered[best_ai][c_idx];
                let cent_bonus = if best_cent.is_finite() {
                    best_cent.clamp(-0.30, 0.30)
                } else {
                    0.0
                };
                let comb = best_raw + 0.12 * cent_bonus;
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
    // Tie rotation: several candidates in the winning row can share the top
    // score. LAPJV column order would then pick the same candidate forever
    // (stage_05 Petalburg Gym: room warps tied at 0.845; warp:32 @7,14 to
    // Norman's room never won in a whole replay). Rotate by taking the
    // least-picked tied candidate instead.
    let mut win_c = win_c;
    {
        const TIE_EPS: f32 = 0.004;
        // When usage decay has pushed the whole row to the 0.01 floor, a 0.0056
        // leftover difference (Lavaridge Gym: warp7 0.0156 vs others 0.010)
        // broke the tie and the same 3 warps cycled forever. At floor level all
        // candidates are effectively tied -> let pick-count rotation explore.
        const FLOOR_TIE: f32 = 0.02;
        let top_score = row_vals[win_c];
        let floor_tie = top_score <= FLOOR_TIE;
        let tied: Vec<usize> = row_vals
            .iter()
            .enumerate()
            .filter(|&(j, &v)| {
                j == win_c
                    || (v.is_finite()
                        && v >= 0.0
                        && (top_score - v <= TIE_EPS || (floor_tie && v <= FLOOR_TIE)))
            })
            .map(|(j, _)| j)
            .collect();
        if tied.len() > 1 {
            if let Some(&j) = tied
                .iter()
                .min_by_key(|&&j| (sds.pick_count(&cands[j].key), j))
            {
                if sds.pick_count(&cands[j].key) < sds.pick_count(&cands[win_c].key) {
                    win_c = j;
                }
            }
        }
    }
    // Inside an unfinished arena, do not circle through passages already used
    // while an unused one is known (Lavaridge-type hole maze: 43 laps of the
    // same rooms with the leader's hole never taken).
    if arena_inside {
        let mut inner: Vec<(usize, usize)> = cands
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                matches!(&c.kind, CandKind::Edge { edge, .. }
                    if edge.dest_key == map.map_key || graph.arena_maps.contains(&edge.dest_key))
            })
            .map(|(i, c)| (c.path_len, i))
            .collect();
        inner.sort_unstable();
        if let Some(came) = &graph.arrived_by {
            sds.arena_reach
                .entry(came.clone())
                .or_default()
                .extend(inner.iter().map(|&(_, i)| cands[i].key.clone()));
        }
        // Standing in the chosen doorway already: it is about to move the player.
        let in_doorway = matches!(&cands[win_c].kind, CandKind::Edge { edge, .. }
            if matches!(edge.kind, DynamicEdgeKind::Warp { x, y } if (x, y) == map.player));
        if resume_hop.is_none()
            && !in_doorway
            && inner.iter().any(|&(_, i)| i == win_c)
            && !sds.is_untried_passage(&cands[win_c].key)
        {
            let here: Vec<&str> = inner.iter().map(|&(_, i)| cands[i].key.as_str()).collect();
            if let Some(hop) = sds.hop_to_untried_passage(&here, &graph.blocked_edges) {
                if let Some(&(_, i)) = inner.iter().find(|&&(_, i)| cands[i].key == hop) {
                    win_c = i;
                }
            }
        }
    }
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
    let top_gap = if has_rival {
        (top1 - top2).max(0.0)
    } else {
        1.0
    };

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
    if std::env::var_os("PP_NAV_DEBUG").is_some() {
        eprintln!(
            "[SDS_PICK map={} win_r={} key={} top1={:.3} top2={:.3} n={} macro={:?}]",
            map.map_key,
            win_r,
            cands[win_c].key,
            top1,
            top2,
            cands.len(),
            ctx.macro_target
        );
    }
    let winner = &cands[win_c];
    if std::env::var_os("PP_NAV_DEBUG").is_some()
        && indoor_ns
        && !is_town_hub
        && matches!(winner.goal, ExploreGoal::TraverseEdge { .. })
    {
        eprintln!(
            "[SDS_EXIT map={} pos={:?} in_arena={} arena_like={} unfinished={} frontiers={} objs={} edges={} macro={:?} win_r={} top1={:.3} top2={:.3}]",
            map.map_key,
            map.player,
            in_arena as u8,
            arena_like as u8,
            arena_unfinished as u8,
            frontier_count,
            obj_count,
            edge_count,
            ctx.macro_target,
            win_r,
            top1,
            top2,
        );
        if in_arena && frontier_count == 0 {
            let warps: Vec<(i32, i32, &str)> = map
                .warps
                .iter()
                .map(|w| (w.x, w.y, w.dest_map.as_str()))
                .collect();
            eprintln!("[SDS_EXIT_GRID warps={:?}]", warps);
            for (y, row) in map.grid.iter().enumerate() {
                let s: String = row.iter().collect();
                eprintln!("  {y:2}: {s}");
            }
        }
    }
    sds.record_selected_directed(scope_primary, winner.key.clone(), win_r == 5);
    sds.last_routing = Some(routing);
    sds.last_tie_gap = top_gap;
    Some((winner.goal.clone(), winner.key.clone(), routing, top_gap))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_nav::{ObjInfo, WarpInfo};

    fn mk_basic_map(
        name: &str,
        rows: &[&str],
        player: (i32, i32),
        conns: Vec<&str>,
    ) -> LiveMapData {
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
                    offset: 0,
                })
                .collect(),
            has_puzzle_tiles: false,
        }
    }

    #[test]
    fn facility_partial_matrix_excludes_other_rows_before_centering() {
        let topology = NavTopology::FacilityService;
        let base = vec![
            vec![0.90, 0.10, 0.40],
            vec![0.20, 0.80, 0.30],
            vec![0.70, 0.60, 0.50],
            vec![0.30, 0.40, 0.90],
            vec![0.40, 0.50, 0.60],
            vec![0.50, 0.20, 0.70],
        ];
        let mut edited = base.clone();
        // Rows 2 (arena), 3 (interact/sweep), 5 (macro advisory) are excluded
        // from the T4 facility lane. Changing them must not alter the partial
        // matrix handed to double-centering or its LAPJV output.
        for r in [2usize, 3, 5] {
            edited[r] = vec![0.01, 1.0, 0.37];
        }
        let ids_base = active_partial_row_ids(&base, topology);
        let ids_edited = active_partial_row_ids(&edited, topology);
        assert_eq!(ids_base, vec![0, 1, 4]);
        assert_eq!(ids_base, ids_edited);
        let partial = |ids: &[usize], m: &[Vec<f32>]| -> Vec<Vec<f32>> {
            ids.iter().map(|&r| m[r].clone()).collect()
        };
        let a = partial(&ids_base, &base);
        let b = partial(&ids_edited, &edited);
        assert_eq!(a, b);
        let ca = double_center_with_none(&a, 0.18);
        let cb = double_center_with_none(&b, 0.18);
        assert_eq!(ca, cb);
        let sa = lapjv_max(&ca, -0.5);
        let sb = lapjv_max(&cb, -0.5);
        assert_eq!(sa.row_to_col, sb.row_to_col);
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
            WarpInfo {
                x: 3,
                y: 2,
                dest_map: "RUSTBORO_CITY_HOUSE1".into(),
            },
            WarpInfo {
                x: 6,
                y: 2,
                dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into(),
            },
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
                assert_ne!(
                    dest_key, "DEST_LEFT",
                    "must inspect local town buildings before 3-hop trek"
                );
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
        let rows = ["########", "#......#", "#......#", "########"];
        let mut m = mk_basic_map("LOOP_ROOM", &rows, (2, 1), vec![]);
        m.warps = vec![
            WarpInfo {
                x: 1,
                y: 1,
                dest_map: "MAP_A".into(),
            },
            WarpInfo {
                x: 6,
                y: 1,
                dest_map: "MAP_B".into(),
            },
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
        let d0 = match g0 {
            ExploreGoal::TraverseEdge { dest_key, .. } => dest_key,
            _ => panic!(),
        };
        // Reject that chosen edge 3 times for zero progress
        for _ in 0..3 {
            sds.record_selected(
                format!("{}#c{}", m.map_key, compute_component_id(&m)),
                k0.clone(),
            );
            sds.observe_outcome(false, &m.map_key, &d0);
        }
        let (g1, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx).unwrap();
        let d1 = match g1 {
            ExploreGoal::TraverseEdge { dest_key, .. } => dest_key,
            _ => panic!(),
        };
        assert_ne!(
            d1, d0,
            "Ledger friction must switch away from zero-progress loop edge"
        );
    }

    #[test]
    fn macro_directed_choice_is_exempt_from_no_progress_ledger() {
        let mut sds = SdsNavState::new();
        let scope = "SCOPE#c0".to_string();
        let key = "SCOPE->border:up:NEXT".to_string();
        for _ in 0..4 {
            sds.record_selected_directed(scope.clone(), key.clone(), true);
            sds.observe_outcome(false, "SCOPE", "NEXT");
        }
        let (mult, friction) = sds.candidate_sds_adjustment(&scope, &key);
        assert_eq!(
            (mult, friction),
            (1.0, 0.0),
            "macro-directed travel through revisited maps must not be penalized"
        );
        assert!(sds.last_choice.is_none());

        // The same scope/key chosen locally (not via row 5) is still discounted.
        for _ in 0..4 {
            sds.record_selected(scope.clone(), key.clone());
            sds.observe_outcome(false, "SCOPE", "NEXT");
        }
        let (mult2, friction2) = sds.candidate_sds_adjustment(&scope, &key);
        assert!(
            mult2 < 1.0 || friction2 > 0.0,
            "local no-progress rejection must still discount the candidate"
        );
    }

    #[test]
    fn split_component_ledger_isolates_route104_south_and_north() {
        let rows = ["######", "#....#", "######", "#....#", "######"];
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
        assert!(
            m_s < 0.25 && f_s > 0.1,
            "south component must be discounted"
        );
        assert!(
            (m_n - 1.0).abs() < 1e-6 && f_n == 0.0,
            "north component must stay completely unpenalized"
        );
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
        room.warps = vec![WarpInfo {
            x: 7,
            y: 1,
            dest_map: "BRENDANS_HOUSE_1F".into(),
        }];
        // Stationary doll object ALREADY interacted, or still has interacted doll + clock wall
        room.objects = vec![ObjInfo {
            x: 2,
            y: 2,
            graphics_id: "OBJ_EVENT_GFX_DOLL".into(),
            movement_type: "MOVEMENT_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
            trainer_type: "TRAINER_TYPE_NONE".into(),
        }];
        g.observe_map(&room, 0);
        g.interacted_keys
            .insert(DynamicWorldGraph::obj_key(&room.map_key, &room.objects[0]));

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
            allow_wall_sweep: true,
            party_lv: 0,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &room, &ctx).unwrap();
        assert!(
            matches!(
                goal,
                ExploreGoal::Interact {
                    face: Button::Up,
                    ..
                }
            ),
            "must check north wall clock before exiting stairs, got {goal:?}"
        );
    }

    #[test]
    fn arena_return_only_for_retreat_maps_not_locked_gym() {
        let mut g = DynamicWorldGraph::new();
        let rows = ["######", ".....#", "######"];
        let mut town = mk_basic_map("PETALBURG_CITY", &rows, (2, 1), vec!["left"]);
        town.warps = vec![WarpInfo {
            x: 4,
            y: 1,
            dest_map: "PETALBURG_CITY_GYM".into(),
        }];
        g.observe_map(&town, 5);
        // Suppose PETALBURG_CITY_GYM is already discovered & marked in arena_maps, and previously visited, NOT in arena_retreat_maps
        g.arena_maps.insert("PETALBURGCITYGYM".into());
        g.visit_counts.insert("PETALBURGCITYGYM".into(), 1);
        g.visit_counts.insert("DESTLEFT".into(), 0);
        g.edges.insert("PETALBURGCITYGYM".into(), vec![]);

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
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).unwrap();
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "DESTLEFT",
                    "must not rush back into unretreated locked gym"
                );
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
            WarpInfo {
                x: 4,
                y: 10,
                dest_map: "RUSTBORO_CITY_GYM".into(),
            },
            WarpInfo {
                x: 14,
                y: 15,
                dest_map: "RUSTBORO_CITY_DEVON_CORP_1F".into(),
            },
            WarpInfo {
                x: 6,
                y: 25,
                dest_map: "RUSTBORO_CITY_HOUSE1".into(),
            },
            WarpInfo {
                x: 12,
                y: 35,
                dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into(),
            },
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
            ExploreGoal::TraverseEdge {
                dest_key, edge_id, ..
            } => {
                assert!(
                    !edge_id.contains("->border:"),
                    "must pick a town building over south entry border, got {dest_key} ({edge_id})"
                );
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
            WarpInfo {
                x: 10,
                y: 35,
                dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into(),
            },
            WarpInfo {
                x: 12,
                y: 35,
                dest_map: "RUSTBORO_CITY_MART".into(),
            },
            WarpInfo {
                x: 6,
                y: 6,
                dest_map: "RUSTBORO_CITY_GYM".into(),
            },
            WarpInfo {
                x: 14,
                y: 8,
                dest_map: "RUSTBORO_CITY_HOUSE1".into(),
            },
        ];
        g.observe_map(&town, 24);
        let mk_leaf = |name: &str| {
            let mut m = mk_basic_map(name, &["#####", "#...#", "#...#", "#####"], (2, 2), vec![]);
            m.warps = vec![WarpInfo {
                x: 2,
                y: 3,
                dest_map: "RUSTBORO_CITY".into(),
            }];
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
        gym.warps = vec![WarpInfo {
            x: 5,
            y: 18,
            dest_map: "RUSTBORO_CITY".into(),
        }];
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
        let (goal_town, _, _, _) =
            select_goal_sds(&g, &mut sds, &town, &ctx_town).expect("town recovery goal");
        match goal_town {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "RUSTBOROCITYGYM",
                    "must head straight to GYM instead of nearby PC/Mart"
                );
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
        let (goal_gym, _, _, _) =
            select_goal_sds(&g, &mut sds, &gym, &ctx_gym).expect("gym boss goal");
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
            WarpInfo {
                x: 3,
                y: 5,
                dest_map: "RUSTBORO_CITY".into(),
            },
            WarpInfo {
                x: 1,
                y: 1,
                dest_map: "RUSTBORO_CITY_POKEMON_CENTER_2F".into(),
            },
        ];
        pc.objects = vec![
            ObjInfo {
                x: 4,
                y: 1,
                graphics_id: "OBJ_EVENT_GFX_NURSE".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
            ObjInfo {
                x: 6,
                y: 3,
                graphics_id: "OBJ_EVENT_GFX_LASS".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
            ObjInfo {
                x: 2,
                y: 3,
                graphics_id: "OBJ_EVENT_GFX_BOY_1".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
                range_x: 0,
                range_y: 0,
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
        let (goal_heal, _, _, _) =
            select_goal_sds(&g, &mut sds, &pc, &ctx_heal).expect("heal goal");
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
        let (goal_exit, _, _, _) =
            select_goal_sds(&g, &mut sds, &pc, &ctx_done).expect("exit goal");
        match goal_exit {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "RUSTBOROCITY",
                    "must exit bottom door instead of 2F stairs or NPCs"
                );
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
        route.warps = vec![WarpInfo {
            x: 8,
            y: 1,
            dest_map: "RUSTURF_TUNNEL".into(),
        }];
        route.objects = vec![ObjInfo {
            x: 3,
            y: 2,
            graphics_id: "OBJ_EVENT_GFX_CUTTABLE_TREE".into(),
            movement_type: "MOVEMENT_TYPE_LOOK_AROUND".into(),
            range_x: 0,
            range_y: 0,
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
        let (goal_hm, _, _, _) =
            select_goal_sds(&g, &mut sds, &route, &ctx).expect("hm obstacle goal");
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
            WarpInfo {
                x: 2,
                y: 1,
                dest_map: "BLDG_1".into(),
            },
            WarpInfo {
                x: 4,
                y: 1,
                dest_map: "BLDG_2".into(),
            },
            WarpInfo {
                x: 6,
                y: 1,
                dest_map: "BLDG_3".into(),
            },
            WarpInfo {
                x: 8,
                y: 1,
                dest_map: "BLDG_4".into(),
            },
        ];
        town.objects = vec![ObjInfo {
            x: 4,
            y: 2,
            graphics_id: "OBJ_EVENT_GFX_BOY_1".into(),
            movement_type: "MOVEMENT_TYPE_WANDER_AROUND".into(),
            range_x: 1,
            range_y: 1,
            trainer_type: "TRAINER_TYPE_NONE".into(),
        }];
        g.observe_map(&town, 10);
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
            party_lv: 10,
            caps: None,
        };
        let (goal_town, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).unwrap();
        assert!(
            matches!(goal_town, ExploreGoal::TraverseEdge { .. }),
            "outdoor non-leaf NPC must be damped below frontier warp, got {goal_town:?}"
        );

        // Indoor leaf house preserves Row 3 sweep
        let mut house = mk_basic_map("TEST_HOUSE", &rows, (4, 4), vec![]);
        house.warps = vec![WarpInfo {
            x: 4,
            y: 5,
            dest_map: "TEST_TOWN".into(),
        }];
        house.objects = vec![ObjInfo {
            x: 3,
            y: 2,
            graphics_id: "OBJ_EVENT_GFX_WOMAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            range_x: 0,
            range_y: 0,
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
            WarpInfo {
                x: 3,
                y: 5,
                dest_map: "RUSTBORO_CITY".into(),
            },
            WarpInfo {
                x: 1,
                y: 1,
                dest_map: "RUSTBORO_CITY_POKEMON_CENTER_2F".into(),
            },
        ];
        pc.objects = vec![
            ObjInfo {
                x: 4,
                y: 1,
                graphics_id: "OBJ_EVENT_GFX_NURSE".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
            ObjInfo {
                x: 4,
                y: 3,
                graphics_id: "OBJ_EVENT_GFX_BOY_1".into(),
                movement_type: "MOVEMENT_TYPE_WANDER_AROUND".into(),
                range_x: 1,
                range_y: 1,
                trainer_type: "TRAINER_TYPE_NONE".into(),
            },
        ];
        assert!(
            pc.is_ground_service_facility(),
            "Nurse Joy behind counter must still detect with 'N' at (x, y+2)"
        );
        g.observe_map(&pc, 20);
        // 2F stairs must be excluded from dynamic edges
        let es = g.edges.get(&pc.map_key).unwrap();
        assert!(
            es.iter()
                .all(|e| e.dest_key != "RUSTBOROCITYPOKEMONCENTER2F"),
            "2F stairs must be filtered out of 1F Pokemon Center edges: {es:?}"
        );
        // With high heal_urgency while Joy tile is 'N', picks HealCounter wait tile instead of exiting
        let mut sds = SdsNavState::new();
        let ctx_heal = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.95,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.78,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 16,
            caps: None,
        };
        let (goal, k, _, _) = select_goal_sds(&g, &mut sds, &pc, &ctx_heal).unwrap();
        assert!(
            k.starts_with("heal:"),
            "must sidestep/wait near HealCounter when blocked by 'N', got {k} ({goal:?})"
        );
    }

    #[test]
    fn unvisited_frontier_entry_edge_beats_visited_epoch_backtrack() {
        let mut g = DynamicWorldGraph::new();
        let rows = ["########", "........", "........", "########"];
        let route = mk_basic_map("ROUTE_102", &rows, (2, 1), vec!["left", "right"]);
        g.observe_map(&route, 17);
        // Already visited right (OLDALE_TOWN), unvisited left (PETALBURG_CITY) sits near entry border (1 step bounce)
        g.visit_counts.insert("DESTRIGHT".into(), 2);
        g.epoch_visited.insert("DESTRIGHT".into());
        g.visit_counts.insert("DESTLEFT".into(), 0);
        // Mark an epoch-unvisited minor side path beyond DESTRIGHT (say d=2 via DESTRIGHT -> SIDE)
        g.edges.insert(
            "DESTRIGHT".into(),
            vec![DynamicEdge {
                edge_id: "DESTRIGHT->warp:0:SIDE_HUT@1,1".into(),
                dest_key: "SIDE_HUT".into(),
                kind: DynamicEdgeKind::Warp { x: 1, y: 1 },
            }],
        );
        g.visit_counts.insert("SIDE_HUT".into(), 1); // visited before, only epoch_visited is false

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
            party_lv: 10,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &route, &ctx).unwrap();
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "DESTLEFT",
                    "unvisited frontier DESTLEFT must beat visited epoch backtrack"
                );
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
            WarpInfo {
                x: 4,
                y: 4,
                dest_map: "RUSTBORO_CITY_GYM".into(),
            },
            WarpInfo {
                x: 14,
                y: 4,
                dest_map: "RUSTBORO_CITY_DEVON_CORP_1F".into(),
            },
            WarpInfo {
                x: 14,
                y: 12,
                dest_map: "RUSTBORO_CITY_HOUSE1".into(),
            },
            WarpInfo {
                x: 10,
                y: 15,
                dest_map: "RUSTBORO_CITY_POKEMON_CENTER_1F".into(),
            },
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
                assert_eq!(
                    dest_key, "RUSTBOROCITYGYM",
                    "ready arena must beat non-arena macro & unvisited town houses"
                );
            }
            other => panic!("expected RUSTBOROCITYGYM, got {other:?}"),
        }
    }

    #[test]
    fn continuous_passthrough_attenuation_and_blocking_obj_utility() {
        let mut g = DynamicWorldGraph::new();
        let mut rows = vec!["####################".to_string()];
        for _ in 1..20 {
            rows.push("#..................#".to_string());
        }
        rows.push("####################".to_string());
        let refs: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
        let mut dung = mk_basic_map("CAVE_DEADEND", &refs, (4, 5), vec![]);
        dung.warps = vec![WarpInfo {
            x: 4,
            y: 18,
            dest_map: "OUT_BACK".into(),
        }];
        dung.objects = vec![ObjInfo {
            x: 10,
            y: 5,
            graphics_id: "OBJ_EVENT_GFX_AQUA".into(),
            movement_type: "MOVEMENT_TYPE_FACE_LEFT".into(),
            range_x: 0,
            range_y: 0,
            trainer_type: "TRAINER_TYPE_NONE".into(),
        }];
        g.observe_map(&dung, 29);
        g.visit_counts.insert("OUT_BACK".into(), 1);
        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: false,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 22,
            caps: None,
        };
        // (a) Single-exit large cave keeps passthrough_damp == 1.0 so NPC sweep beats backtracking
        let (goal_deadend, _, _, _) = select_goal_sds(&g, &mut sds, &dung, &ctx).unwrap();
        assert!(
            matches!(goal_deadend, ExploreGoal::Interact { .. }),
            "dead-end cave must sweep NPC, got {goal_deadend:?}"
        );

        // Blocking-object collision signal ensures SDS picks Interact even on a multi-exit cave
        dung.warps.push(WarpInfo {
            x: 18,
            y: 18,
            dest_map: "OUT_FAR".into(),
        });
        g.visit_counts.insert("OUT_FAR".into(), 0);
        g.mark_blocked_obj("CAVE_DEADEND", 10, 5);
        let (goal_blk, _, _, _) = select_goal_sds(&g, &mut sds, &dung, &ctx).unwrap();
        assert!(
            matches!(goal_blk, ExploreGoal::Interact { .. }),
            "blocking object must win via SDS Row 3, got {goal_blk:?}"
        );
    }

    #[test]
    fn menu_arbiter_discounts_rejected_cancel_and_discovers_required_slot() {
        let mut arb = SdsMenuArbiter::new();
        arb.on_overworld_frame("RUSTBOROCITY", Some((11, 17)), true);
        let scope = "RUSTBOROCITY@11,17#start_menu#modal_cancel_no#l2";
        assert_eq!(arb.select_action(scope, 4), Some(MenuAction::CancelB));
        assert_eq!(arb.select_action(scope, 4), Some(MenuAction::Slot(0)));
        assert_eq!(arb.select_action(scope, 4), Some(MenuAction::ConfirmBurst));
        assert_eq!(arb.select_action(scope, 4), Some(MenuAction::Slot(1)));
        assert_eq!(arb.select_action(scope, 4), Some(MenuAction::Slot(2)));
        assert_eq!(arb.select_action(scope, 4), Some(MenuAction::Slot(3)));
        assert_eq!(arb.select_action(scope, 4), Some(MenuAction::WrapUp));

        // Once RAM coordinates advance (menu succeeded and player walked away), pending clears cleanly
        arb.on_overworld_frame("RUSTBOROCITY", Some((11, 18)), true);
        let fresh_scope = "RUSTBOROCITY@11,18#start_menu#modal_cancel_no#l2";
        assert_eq!(arb.select_action(fresh_scope, 4), Some(MenuAction::CancelB));

        // Vision false-positive exhaustion: returns None for 4 probe frames after all candidates fail
        let mut fp = SdsMenuArbiter::new();
        let fp_scope = "PETALBURGCITYMART@1,5#start_menu#modal_cancel_no#l2";
        assert_eq!(fp.select_action(fp_scope, 2), Some(MenuAction::CancelB));
        assert_eq!(fp.select_action(fp_scope, 2), Some(MenuAction::Slot(0)));
        assert_eq!(
            fp.select_action(fp_scope, 2),
            Some(MenuAction::ConfirmBurst)
        );
        assert_eq!(fp.select_action(fp_scope, 2), Some(MenuAction::Slot(1)));
        assert_eq!(fp.select_action(fp_scope, 2), Some(MenuAction::WrapUp));
        assert_eq!(
            fp.select_action(fp_scope, 2),
            Some(MenuAction::SubmitStart)
        );
        assert_eq!(fp.select_action(fp_scope, 2), None);
    }

    #[test]
    fn menu_arbiter_submits_text_entry_only_after_every_other_action_failed() {
        let mut arb = SdsMenuArbiter::new();
        let mut tried = Vec::new();
        while let Some(act) = arb.select_action("KEYBOARD", 6) {
            tried.push(act);
            assert!(tried.len() < 20, "arbiter must exhaust a dead scope");
        }
        assert_eq!(tried.last(), Some(&MenuAction::SubmitStart), "{tried:?}");
        assert_eq!(
            tried.iter().filter(|a| **a == MenuAction::SubmitStart).count(),
            1
        );
    }

    #[test]
    fn menu_arbiter_refreshes_epoch_after_stalled_exhaustion_to_retry_unlocked_cancel() {
        let mut arb = SdsMenuArbiter::new();
        let trap_sc = "RUSTBOROCITY@11,17#start_menu#modal_cancel_no#l2";
        let fp_sc = "RUSTBOROCITY@12,17#start_menu#modal_cancel_no#l2";
        arb.false_positive_scopes.insert(fp_sc.to_string());

        assert_eq!(arb.select_action(trap_sc, 2), Some(MenuAction::CancelB));
        assert_eq!(arb.select_action(trap_sc, 2), Some(MenuAction::Slot(0)));
        assert_eq!(
            arb.select_action(trap_sc, 2),
            Some(MenuAction::ConfirmBurst)
        );
        assert_eq!(arb.select_action(trap_sc, 2), Some(MenuAction::Slot(1)));
        assert_eq!(arb.select_action(trap_sc, 2), Some(MenuAction::WrapUp));
        assert_eq!(
            arb.select_action(trap_sc, 2),
            Some(MenuAction::SubmitStart)
        );

        // First 4 stalled calls yield None (overworld probe window).
        for _ in 0..4 {
            assert_eq!(arb.select_action(trap_sc, 2), None);
        }
        // 5th stalled call proves genuine trap and refreshes epoch so CancelB is retried.
        assert_eq!(arb.select_action(trap_sc, 2), Some(MenuAction::CancelB));
        // Quarantined false-positive scopes survive epoch refresh.
        assert_eq!(arb.select_action(fp_sc, 2), None);
    }

    #[test]
    fn row5_macro_prefers_closer_reachable_warp_to_same_destination() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "########################",
            "#......................#",
            "#......................#",
            "########################",
        ];
        let mut tunnel = mk_basic_map("RUSTURF_TUNNEL", &rows, (4, 1), vec![]);
        tunnel.warps = vec![
            WarpInfo {
                x: 20,
                y: 2,
                dest_map: "ROUTE_116".into(),
            },
            WarpInfo {
                x: 3,
                y: 2,
                dest_map: "ROUTE_116".into(),
            },
        ];
        g.observe_map(&tunnel, 30);
        g.visit_counts.insert("ROUTE116".into(), 2);

        let mut sds = SdsNavState::new();
        let mut row_boost = [0.0f32; 6];
        row_boost[5] = 0.25;
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost,
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: Some("ROUTE116"),
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 23,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &tunnel, &ctx).unwrap();
        match goal {
            ExploreGoal::TraverseEdge { tile, .. } => {
                assert_eq!(
                    tile,
                    (3, 2),
                    "must pick closer warp (3,2) over distant warp (20,2)"
                );
            }
            other => panic!("expected TraverseEdge, got {other:?}"),
        }
    }

    #[test]
    fn split_map_bridges_through_dungeon_and_global_unvis_beats_visited_pend() {
        // (a) Split ROUTE104 South (separated from North by '#') bridges through PETALBURGWOODS toward macro_target ROUTE116
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "##.##", "#...#", "#...#", "#####", "#...#", "#...#", "##.##",
        ];
        let mut r_south = mk_basic_map("ROUTE104", &rows, (2, 5), vec!["up", "down"]);
        r_south.warps = vec![WarpInfo {
            x: 2,
            y: 4,
            dest_map: "PETALBURGWOODS".into(),
        }];
        r_south.connections = vec![
            crate::world_nav::ConnInfo {
                direction: "up".into(),
                map: "RUSTBOROCITY".into(),
                offset: 0,
            },
            crate::world_nav::ConnInfo {
                direction: "down".into(),
                map: "PETALBURGCITY".into(),
                offset: 0,
            },
        ];
        let mut r_north = r_south.clone();
        r_north.player = (2, 1);
        g.observe_map(&r_north, 29);
        g.observe_map(&r_south, 29);
        // Simulate arriving at ROUTE104 South from PETALBURGCITY at south border (2, 6)
        g.prev_map = "PETALBURGCITY".into();
        g.entry_tile.insert("ROUTE104".into(), (2, 6));
        let w = |from: &str, to: &str| DynamicEdge {
            edge_id: format!("{from}->{to}"),
            dest_key: to.into(),
            kind: DynamicEdgeKind::Warp { x: 2, y: 2 },
        };
        g.edges
            .insert("RUSTBOROCITY".into(), vec![w("RUSTBOROCITY", "ROUTE116")]);
        g.edges.insert(
            "PETALBURGWOODS".into(),
            vec![w("PETALBURGWOODS", "ROUTE104")],
        );
        g.edges
            .insert("PETALBURGCITY".into(), vec![w("PETALBURGCITY", "ROUTE104")]);
        g.visit_counts.insert("ROUTE104".into(), 2);
        g.visit_counts.insert("PETALBURGCITY".into(), 3);
        g.visit_counts.insert("PETALBURGWOODS".into(), 2);
        g.visit_counts.insert("RUSTBOROCITY".into(), 2);

        let mut sds = SdsNavState::new();
        let mut rb = [0.0f32; 6];
        rb[5] = 0.25;
        let ctx_split = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: rb,
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: Some("ROUTE116"),
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 22,
            caps: None,
        };
        let (goal_split, _, _, _) = select_goal_sds(&g, &mut sds, &r_south, &ctx_split).unwrap();
        match goal_split {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "PETALBURGWOODS",
                    "split ROUTE104 South must bridge forward via PETALBURGWOODS, not U-turn"
                );
            }
            other => panic!("expected PETALBURGWOODS, got {other:?}"),
        }

        // (b) Global unvisited frontier (8 hops) beats repeatedly visited dead-end pending room (vc=4)
        let mut g2 = DynamicWorldGraph::new();
        let house_rows = ["#######", "#.....#", "#.....#", "#######"];
        let mut h1 = mk_basic_map("MAYSHOUSE1F", &house_rows, (2, 2), vec![]);
        h1.warps = vec![
            WarpInfo {
                x: 2,
                y: 1,
                dest_map: "MAYSHOUSE2F".into(),
            },
            WarpInfo {
                x: 1,
                y: 2,
                dest_map: "LITTLEROOTTOWN".into(),
            },
        ];
        g2.observe_map(&h1, 29);
        g2.pending_object_maps.insert("MAYSHOUSE2F".into());
        g2.visit_counts.insert("MAYSHOUSE2F".into(), 4);
        g2.visit_counts.insert("LITTLEROOTTOWN".into(), 2);
        let chain = [
            "LITTLEROOTTOWN",
            "H1",
            "H2",
            "H3",
            "H4",
            "H5",
            "H6",
            "ROUTE116",
        ];
        for pair in chain.windows(2) {
            g2.edges.insert(pair[0].into(), vec![w(pair[0], pair[1])]);
            g2.visit_counts.insert(pair[0].into(), 2);
        }
        let mut sds2 = SdsNavState::new();
        let ctx_unvis = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 22,
            caps: None,
        };
        let (goal_unvis, _, _, _) = select_goal_sds(&g2, &mut sds2, &h1, &ctx_unvis).unwrap();
        match goal_unvis {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "LITTLEROOTTOWN",
                    "8-hop unvisited frontier must beat vc=4 pending room MAYSHOUSE2F"
                );
            }
            other => panic!("expected LITTLEROOTTOWN, got {other:?}"),
        }
    }

    #[test]
    fn wall_sweep_skips_warp_tiles_and_post_starter_house_returns_none() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "#########",
            "##D......",
            ".........",
            ".........",
            "#DD######",
        ];
        let mut m = mk_basic_map("LITTLEROOT_TOWN_MAYS_HOUSE_1F", &rows, (2, 2), vec![]);
        m.warps = vec![
            WarpInfo {
                x: 2,
                y: 1,
                dest_map: "MAYS_HOUSE_2F".into(),
            },
            WarpInfo {
                x: 1,
                y: 4,
                dest_map: "LITTLEROOT_TOWN".into(),
            },
            WarpInfo {
                x: 2,
                y: 4,
                dest_map: "LITTLEROOT_TOWN".into(),
            },
        ];
        // Leave walls walkable at (3..8, 1) except focus on (2,1) warp below '#' at (2,0)
        // Mark (3..8, 1) as walls in interacted_keys so ONLY (2,1) could ever look uninteracted
        for x in 3..9 {
            g.interacted_keys
                .insert(format!("wall:{}:{x},1", m.map_key));
        }
        g.observe_map(&m, 29);
        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: true,
            allow_wall_sweep: true,
            party_lv: 22,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx).unwrap();
        assert!(
            !matches!(goal, ExploreGoal::Interact { target: (2, 1), .. }),
            "wall sweep must never target warp tile (2,1) directly under north '#': got {goal:?}"
        );

        let caps0 = crate::macro_planner::PlayerCapabilities::default();
        assert_eq!(
            crate::macro_planner::MacroPlanner::room_pending_kind(&g, &m, &caps0),
            "wall"
        );
        let caps1 = crate::macro_planner::PlayerCapabilities {
            party_size: 1,
            party_lv: 22,
            badges: 1,
            ..Default::default()
        };
        assert_eq!(
            crate::macro_planner::MacroPlanner::room_pending_kind(&g, &m, &caps1),
            "none"
        );
        let caps_clock = crate::macro_planner::PlayerCapabilities {
            clock_set: true,
            ..Default::default()
        };
        assert_eq!(
            crate::macro_planner::MacroPlanner::room_pending_kind(&g, &m, &caps_clock),
            "none",
            "post-clock empty party must not restart wall sweep"
        );
    }

    #[test]
    fn large_enclosed_hub_skips_room_sweep_and_row5_macro_yields_row4() {
        let mut g = DynamicWorldGraph::new();
        let row_wall = "####################".to_string();
        let row_open = "#..................#".to_string();
        let mut grid_rows = Vec::with_capacity(20);
        grid_rows.push(row_wall.as_str());
        for _ in 1..19 {
            grid_rows.push(row_open.as_str());
        }
        grid_rows.push(row_wall.as_str());

        let mut hub = mk_basic_map("ENCLOSED_HUB", &grid_rows, (10, 10), vec![]);
        hub.warps = vec![
            WarpInfo {
                x: 2,
                y: 2,
                dest_map: "SIDE_A".into(),
            },
            WarpInfo {
                x: 4,
                y: 2,
                dest_map: "SIDE_B".into(),
            },
            WarpInfo {
                x: 6,
                y: 2,
                dest_map: "SIDE_C".into(),
            },
            WarpInfo {
                x: 8,
                y: 2,
                dest_map: "SIDE_D".into(),
            },
            WarpInfo {
                x: 16,
                y: 16,
                dest_map: "MACRO_GOAL".into(),
            },
        ];
        hub.objects.push(ObjInfo {
            x: 11,
            y: 10,
            graphics_id: "OBJ_EVENT_GFX_MAN_1".into(),
            movement_type: "MOVEMENT_TYPE_LOOK_AROUND".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        });
        g.observe_map(&hub, 1);

        let caps = crate::macro_planner::PlayerCapabilities {
            party_size: 2,
            party_lv: 50,
            badges: 7,
            ..Default::default()
        };
        assert_eq!(
            crate::macro_planner::MacroPlanner::room_pending_kind(&g, &hub, &caps),
            "none",
            "large enclosed multi-warp hub must not trigger small-room object sweep"
        );

        let mut sds = SdsNavState::new();
        let mut boost = [0.0f32; 6];
        boost[5] = 0.24;
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: boost,
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: Some("MACROGOAL"),
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 50,
            caps: Some(&caps),
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &hub, &ctx).unwrap();
        assert!(
            matches!(goal, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "MACROGOAL"),
            "confident Row 5 macro_target should beat closer unvisited side doors in Row 4, got {goal:?}"
        );
    }
}

#[cfg(test)]
mod axis1_arena_tests {
    use super::*;
    use crate::world_nav::{ObjInfo, WarpInfo};

    fn arena(rows: &[&str], player: (i32, i32), warps: Vec<WarpInfo>) -> LiveMapData {
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let trainer = |x: i32, y: i32| ObjInfo {
            x,
            y,
            graphics_id: "OBJ_EVENT_GFX_MAN".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NORMAL".into(),
            range_x: 0,
            range_y: 0,
        };
        LiveMapData {
            location: "ARENA".into(),
            map_key: "ARENA".into(),
            player,
            width: grid[0].len() as i32,
            height: grid.len() as i32,
            grid,
            warps,
            objects: vec![trainer(2, 1), trainer(6, 1)],
            connections: vec![],
            has_puzzle_tiles: false,
        }
    }

    fn ctx() -> SdsDecisionCtx<'static> {
        SdsDecisionCtx {
            avoid_grass: false,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 30,
            caps: None,
        }
    }

    #[test]
    fn sds_arena_prefers_floor_trigger_over_outside_exit() {
        let rows = [
            "#########",
            "#.......#",
            "#.......#",
            "#......*#",
            "#.......#",
            "####D####",
        ];
        let m = arena(
            &rows,
            (4, 4),
            vec![WarpInfo {
                x: 4,
                y: 5,
                dest_map: "OUTSIDE".into(),
            }],
        );
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 5);
        g.interacted_keys.insert("obj:ARENA:2,1".into());
        g.interacted_keys.insert("obj:ARENA:6,1".into());
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("goal");
        match goal {
            ExploreGoal::WalkTile { target } => assert_eq!(target, (7, 3)),
            other => panic!("expected special tile walk, got {other:?}"),
        }
    }

    #[test]
    fn sds_arena_prefers_unvisited_component_portal_over_revisited_portal() {
        let rows = [
            "#########",
            "#.......#",
            "#.......#",
            "#.......#",
            "#########",
        ];
        let m = arena(
            &rows,
            (4, 3),
            vec![
                WarpInfo {
                    x: 2,
                    y: 2,
                    dest_map: "ARENA".into(),
                },
                WarpInfo {
                    x: 6,
                    y: 2,
                    dest_map: "ARENA".into(),
                },
            ],
        );
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 5);
        g.interacted_keys.insert("obj:ARENA:2,1".into());
        g.interacted_keys.insert("obj:ARENA:6,1".into());
        let comp = compute_component_id(&m);
        let edges = g.edges.get("ARENA").cloned().unwrap_or_default();
        let revisit = edges
            .iter()
            .find(|e| matches!(e.kind, DynamicEdgeKind::Warp { x: 6, .. }))
            .expect("east portal")
            .edge_id
            .clone();
        g.portal_dest_comp.insert(
            ("ARENA".into(), comp, revisit.clone()),
            ("ARENA".into(), 9999),
        );
        g.visited_components.insert(("ARENA".into(), 9999));
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("goal");
        match goal {
            ExploreGoal::TraverseEdge { edge_id, .. } => {
                assert_ne!(
                    edge_id, revisit,
                    "must prefer the portal leading to an unvisited component"
                )
            }
            other => panic!("expected portal traversal, got {other:?}"),
        }
    }

    #[test]
    fn sds_floor_trigger_never_drops_to_none_after_many_uses() {
        let rows = ["#######", "#.....#", "#....*#", "#######"];
        let mut m = arena(&rows, (1, 1), vec![]);
        m.objects.clear();
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 5);
        let comp = compute_component_id(&m);
        g.trigger_comp_uses.insert(("ARENA".into(), comp, 5, 2), 5);
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) =
            select_goal_sds(&g, &mut sds, &m, &ctx()).expect("must never return None");
        match goal {
            ExploreGoal::WalkTile { target } => assert_eq!(target, (5, 2)),
            other => panic!("expected SpecialTile WalkTile even after 5 uses, got {other:?}"),
        }
    }

    #[test]
    fn sds_service_facility_prefers_unvisited_north_door_over_south_exit() {
        let rows = [
            "#####D###",
            "#.......#",
            "####.....",
            "#.......#",
            "#.......#",
            "#.......#",
            "#####D###",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let nurse = ObjInfo {
            x: 2,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_WOMAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        };
        let svc = LiveMapData {
            location: "SVC".into(),
            map_key: "SVC".into(),
            player: (5, 4),
            width: grid[0].len() as i32,
            height: grid.len() as i32,
            grid,
            warps: vec![
                WarpInfo {
                    x: 5,
                    y: 6,
                    dest_map: "CITY".into(),
                },
                WarpInfo {
                    x: 5,
                    y: 0,
                    dest_map: "HALL".into(),
                },
            ],
            objects: vec![nurse],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        assert!(svc.is_ground_service_facility());
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&svc, 5);
        g.entry_tile.insert("SVC".into(), (5, 5));
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &svc, &ctx()).expect("goal");
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "HALL",
                    "healthy service hall must prioritize unvisited north progression door"
                );
            }
            other => panic!("expected north progression door, got {other:?}"),
        }
    }

    #[test]
    fn sds_arena_ignores_external_macro_and_ghost_object_at_player() {
        let rows = [
            "#########",
            "#.......#",
            "#.......#",
            "#.......#",
            "####D####",
        ];
        let mut m = arena(
            &rows,
            (4, 3),
            vec![
                WarpInfo {
                    x: 4,
                    y: 4,
                    dest_map: "OUTSIDE".into(),
                },
                // Beside the trainer at (2, 1): a passage somebody stands in is not offered.
                WarpInfo {
                    x: 3,
                    y: 1,
                    dest_map: "ARENA".into(),
                },
            ],
        );
        // Ghost template object on the exact player entry tile
        m.objects.push(ObjInfo {
            x: 4,
            y: 3,
            graphics_id: "OBJ_EVENT_GFX_BOY_1".into(),
            movement_type: "MOVEMENT_TYPE_NONE".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        });
        let mut g = DynamicWorldGraph::new();
        g.edges.insert(
            "OUTSIDE".into(),
            vec![DynamicEdge {
                edge_id: "OUTSIDE->EXT".into(),
                dest_key: "EXTERIOR".into(),
                kind: DynamicEdgeKind::Border {
                    dir: "right".into(),
                },
            }],
        );
        g.observe_map(&m, 5);
        g.entry_tile.insert("ARENA".into(), (4, 3));
        g.interacted_keys.insert("obj:ARENA:2,1".into());
        g.interacted_keys.insert("obj:ARENA:6,1".into());
        let mut c = ctx();
        c.macro_target = Some("EXTERIOR");
        c.row_boost[5] = 0.25;
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &c).expect("goal");
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(dest_key, "ARENA", "must stay inside unfinished arena rather than exit to external macro");
            }
            other => panic!("expected intra-arena portal instead of outside exit or ghost object, got {other:?}"),
        }
    }

    #[test]
    fn sds_interfloor_arena_portal_switches_away_from_revisited_portal() {
        let rows = [
            "#########",
            "#.......#",
            "#.......#",
            "#.......#",
            "#########",
        ];
        let m = arena(
            &rows,
            (4, 2),
            vec![
                WarpInfo {
                    x: 2,
                    y: 2,
                    dest_map: "SUBFLOOR".into(),
                },
                WarpInfo {
                    x: 6,
                    y: 2,
                    dest_map: "SUBFLOOR".into(),
                },
            ],
        );
        let mut g = DynamicWorldGraph::new();
        g.arena_maps.insert("SUBFLOOR".into());
        g.observe_map(&m, 5);
        g.interacted_keys.insert("obj:ARENA:2,1".into());
        g.interacted_keys.insert("obj:ARENA:6,1".into());
        let comp = compute_component_id(&m);
        let edges = g.edges.get("ARENA").cloned().unwrap_or_default();
        let rev_edge = edges
            .iter()
            .find(|e| matches!(e.kind, DynamicEdgeKind::Warp { x: 2, .. }))
            .unwrap()
            .edge_id
            .clone();
        g.portal_dest_comp.insert(
            ("ARENA".into(), comp, rev_edge.clone()),
            ("SUBFLOOR".into(), 100),
        );
        g.visited_components.insert(("SUBFLOOR".into(), 100));
        g.edge_comp_uses
            .insert(("ARENA".into(), comp, rev_edge.clone()), 1);
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("goal");
        match goal {
            ExploreGoal::TraverseEdge { edge_id, .. } => {
                assert_ne!(
                    edge_id, rev_edge,
                    "must explore alternative inter-floor portal"
                );
            }
            other => panic!("expected alternative inter-floor portal, got {other:?}"),
        }
    }

    #[test]
    fn maze_goes_back_for_the_passage_never_used() {
        let mut sds = SdsNavState::new();
        let mut leads = |from: &str, to: &[&str]| {
            sds.arena_reach
                .insert(from.into(), to.iter().map(|s| s.to_string()).collect());
        };
        // a <-> b is the lap the agent repeats; "leader" lies behind c, then d.
        leads("a", &["b", "c"]);
        leads("b", &["a"]);
        leads("c", &["d", "a"]);
        leads("d", &["leader", "b"]);
        let none = HashSet::new();
        assert_eq!(sds.hop_to_untried_passage(&["a"], &none).as_deref(), Some("a"));
        assert_eq!(sds.hop_to_untried_passage(&["b", "c"], &none).as_deref(), Some("c"));
        assert_eq!(
            sds.hop_to_untried_passage(&["b", "leader"], &none).as_deref(),
            Some("leader")
        );
        // A shut or blocked passage is no reason to walk the maze.
        let blocked: HashSet<String> = ["leader".to_string()].into();
        assert_eq!(sds.hop_to_untried_passage(&["b", "c"], &blocked), None);
        sds.pick_counts.insert("leader".into(), MAX_PASSAGE_PICKS);
        assert_eq!(sds.hop_to_untried_passage(&["b", "c"], &none), None);
    }

    #[test]
    fn sds_puzzle_tiles_keeps_player_inside_zero_trainer_room() {
        let rows = [
            "#########",
            "#.......#",
            "#.......#",
            "#.......#",
            "#.......#",
            "#.......#",
            "####D####",
        ];
        let mut m = arena(
            &rows,
            (4, 5),
            vec![
                WarpInfo {
                    x: 4,
                    y: 6,
                    dest_map: "OUTSIDE".into(),
                },
                WarpInfo {
                    x: 7,
                    y: 4,
                    dest_map: "SUBROOM".into(),
                },
            ],
        );
        m.objects.clear();
        m.objects.push(ObjInfo {
            x: 4,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_MAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        });
        m.has_puzzle_tiles = true;
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 5);
        g.entry_tile.insert("ARENA".into(), (4, 5));
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("goal");
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_ne!(
                    dest_key, "OUTSIDE",
                    "puzzle tiles must keep player inside rather than exiting south"
                )
            }
            ExploreGoal::Interact { .. } => {}
            other => panic!("expected interior action, got {other:?}"),
        }
    }

    #[test]
    fn sds_bipartite_displacement_never_picks_strictly_dominated_column() {
        // Mirror healthy service hall with macro_target=Some("HALL") where HALL wins both Row 4 and Row 5
        // while CITY only competes in Row 4: Row 5 LAPJV displacement onto CITY must NEVER pick CITY.
        let rows = [
            "#####D###",
            "#.......#",
            "####.....",
            "#.......#",
            "#.......#",
            "#.......#",
            "#####D###",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let nurse = ObjInfo {
            x: 2,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_WOMAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        };
        let svc = LiveMapData {
            location: "SVC".into(),
            map_key: "SVC".into(),
            player: (5, 4),
            width: grid[0].len() as i32,
            height: grid.len() as i32,
            grid,
            warps: vec![
                WarpInfo {
                    x: 5,
                    y: 6,
                    dest_map: "CITY".into(),
                },
                WarpInfo {
                    x: 5,
                    y: 0,
                    dest_map: "HALL".into(),
                },
            ],
            objects: vec![nurse],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&svc, 5);
        g.entry_tile.insert("SVC".into(), (5, 5));
        let mut sds = SdsNavState::new();
        let mut c = ctx();
        c.macro_target = Some("HALL");
        c.row_boost[5] = 0.25;
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &svc, &c).expect("goal");
        match goal {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "HALL",
                    "must pick HALL rather than LAPJV-displaced CITY"
                );
            }
            other => panic!("expected HALL, got {other:?}"),
        }
    }

    #[test]
    fn sds_service_facility_prefers_visited_north_door_when_forward_goal_exists() {
        let rows = [
            "#####D###",
            "#.......#",
            "####.....",
            "#.......#",
            "#.......#",
            "#.......#",
            "#####D###",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let nurse = ObjInfo {
            x: 2,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_WOMAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        };
        let svc = LiveMapData {
            location: "SVC".into(),
            map_key: "SVC".into(),
            player: (5, 5),
            width: grid[0].len() as i32,
            height: grid.len() as i32,
            grid,
            warps: vec![
                WarpInfo {
                    x: 5,
                    y: 6,
                    dest_map: "CITY".into(),
                },
                WarpInfo {
                    x: 5,
                    y: 0,
                    dest_map: "HALL".into(),
                },
            ],
            objects: vec![nurse],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&svc, 5);
        g.entry_tile.insert("SVC".into(), (5, 5));
        g.visit_counts.insert("HALL".into(), 1);
        g.visit_counts.insert("CITY".into(), 1);
        g.epoch_visited.insert("HALL".into());
        g.epoch_visited.insert("CITY".into());

        // Forward macro target must override south exit even when HALL already visited
        let mut sds = SdsNavState::new();
        let mut c = ctx();
        c.macro_target = Some("HALL");
        c.row_boost[5] = 0.25;
        match select_goal_sds(&g, &mut sds, &svc, &c)
            .expect("goal with macro")
            .0
        {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "HALL",
                    "visited north progression door toward macro_target must beat bottom exit"
                );
            }
            other => panic!("expected HALL, got {other:?}"),
        }

        // Normal Pokecenter with NO forward goal exits south cleanly
        let mut sds2 = SdsNavState::new();
        match select_goal_sds(&g, &mut sds2, &svc, &ctx())
            .expect("goal without macro")
            .0
        {
            ExploreGoal::TraverseEdge { dest_key, .. } => {
                assert_eq!(
                    dest_key, "CITY",
                    "normal healthy center with no forward goal must still exit south"
                );
            }
            other => panic!("expected CITY exit, got {other:?}"),
        }
    }

    #[test]
    fn menu_arbiter_rejects_same_map_walk_false_positive() {
        let mut arb = SdsMenuArbiter::new();
        let fp_scope = "RUSTBOROCITY@23,12#bag_menu#bag_use_ball#l3#w1";
        arb.on_overworld_frame("RUSTBOROCITY", Some((23, 12)), false);
        assert_eq!(arb.select_action(fp_scope, 4), Some(MenuAction::CancelB));
        // CancelB -> Slot(0) -> ConfirmBurst -> Slot(1)
        assert_eq!(arb.select_action(fp_scope, 4), Some(MenuAction::Slot(0)));
        assert_eq!(
            arb.select_action(fp_scope, 4),
            Some(MenuAction::ConfirmBurst)
        );
        assert_eq!(arb.select_action(fp_scope, 4), Some(MenuAction::Slot(1)));
        // Player moves on same map after Down+A -> must quarantine fp_scope immediately
        arb.on_overworld_frame("RUSTBOROCITY", Some((23, 13)), false);
        assert_eq!(arb.select_action(fp_scope, 4), None);
        // Transitioning to a new map clears false_positive_scopes
        arb.on_overworld_frame("ROUTE116", Some((0, 11)), true);
        assert!(arb.select_action(fp_scope, 4).is_some());
    }

    #[test]
    fn menu_arbiter_breaks_nested_menu_cycle_and_resets_after_dialog() {
        let mut arb = SdsMenuArbiter::new();
        let start_sc = "RUSTBOROCITY@12,17#start_menu#modal_cancel_no#l3#w1";
        let nav_sc = "RUSTBOROCITY@12,17#start_menu#modal_cancel_no#l3#w2";
        // Open PokéNav via Slot(3) from forced start menu (after CancelB, Slot(0..2) tried)
        arb.pending = Some((start_sc.to_string(), "slot_3".to_string()));
        arb.visited_scopes_this_trap.insert(start_sc.to_string());
        // Entering nav_sc picks CancelB first, which returns to visited start_sc -> menu_cycle rejects CancelB on nav_sc
        assert_eq!(arb.select_action(nav_sc, 4), Some(MenuAction::CancelB));
        let back = arb.select_action(start_sc, 4);
        assert!(back.is_some());
        // Re-entering nav_sc must explore a slot instead of looping CancelB forever
        let act2 = arb.select_action(nav_sc, 4);
        assert_ne!(
            act2,
            Some(MenuAction::CancelB),
            "must explore submenu slots after CancelB cycled back to visited start_sc"
        );
        // After a new script dialog triggers inside nested submenu, arbiter resets so CancelB is freshly tried first
        arb.on_dialog_event("MR. STONE: Glad you got POKéNAV!");
        assert_eq!(arb.select_action(nav_sc, 4), Some(MenuAction::CancelB));
    }

    #[test]
    fn battle_arbiter_escapes_wild_and_switches_to_fight_when_blocked() {
        let mut arb = SdsBattleArbiter::new();
        arb.on_battle_start();
        assert_eq!(arb.select_intent(false, false, 1.0), BattleIntent::Run);
        arb.on_dialog_text("Can't escape!");
        assert_eq!(arb.select_intent(false, false, 1.0), BattleIntent::Run);
        arb.on_dialog_text("Couldn't get away!");
        assert!(arb.escape_blocked);
        assert_eq!(arb.select_intent(false, false, 1.0), BattleIntent::Fight);

        arb.on_battle_start();
        arb.on_dialog_text("No! There's no running from a TRAINER battle!");
        assert_eq!(arb.select_intent(false, false, 0.2), BattleIntent::Fight);

        arb.on_battle_start();
        assert_eq!(arb.select_intent(false, true, 0.9), BattleIntent::Fight);
        arb.on_battle_end();
        assert!(!arb.active);
    }

    #[test]
    fn sds_selects_frontier_on_partially_observed_slam_map() {
        let rows = [
            "#########",
            "#.......?",
            "#.......?",
            "#..D....?",
            "#.......?",
            "#########",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let mut m = LiveMapData {
            location: "ROUTE104_SLAM".into(),
            map_key: "ROUTE104SLAM".into(),
            player: (2, 2),
            height: grid.len() as i32,
            width: grid[0].len() as i32,
            grid,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        m.warps = vec![WarpInfo {
            x: 3,
            y: 3,
            dest_map: "__UNEXPLORED_WARP_ROUTE104SLAM_3_3".into(),
        }];
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 5);
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("frontier goal");
        match goal {
            ExploreGoal::WalkTile { target } => assert_eq!(target.0, 7),
            other => panic!("expected clustered Frontier WalkTile at x=7 before unexplored house, got {other:?}"),
        }
    }

    #[test]
    fn sds_frontier_decays_and_exhausts_on_revisited_void_edge() {
        let rows = [
            "##########",
            "#........#",
            "#........#",
            "#.D......#",
            "#####?##?#",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let mut m = LiveMapData {
            location: "CUTTERS_HOUSE".into(),
            map_key: "CUTTERSHOUSE".into(),
            player: (4, 3),
            height: grid.len() as i32,
            width: grid[0].len() as i32,
            grid,
            warps: vec![WarpInfo {
                x: 2,
                y: 3,
                dest_map: "RUSTBOROCITY".into(),
            }],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 5);
        g.record_visit("CUTTERSHOUSE", 5, 3);
        let mut sds = SdsNavState::new();
        let (goal1, _, _, _) =
            select_goal_sds(&g, &mut sds, &m, &ctx()).expect("fresh frontier goal");
        match goal1 {
            ExploreGoal::WalkTile { target } => {
                assert_eq!(
                    target,
                    (8, 3),
                    "unvisited frontier cluster (8,3) must beat visited (5,3)"
                );
            }
            other => panic!("expected fresh frontier (8,3), got {other:?}"),
        }

        // Once all void-adjacent tiles reach exhaustion heat >= 2.4, Frontier count becomes 0 and room exits cleanly
        for x in [5, 8] {
            g.visit_heat.insert(("CUTTERSHOUSE".into(), x, 3), 2.4);
        }
        m.player = (8, 3);
        let cands = enumerate_candidates(&g, &m, &ctx());
        assert_eq!(
            cands
                .iter()
                .filter(|c| matches!(c.kind, CandKind::Frontier { .. }))
                .count(),
            0,
            "exhausted void-adjacent tiles must stop generating Frontier candidates"
        );
        let mut sds2 = SdsNavState::new();
        let (goal2, _, _, _) = select_goal_sds(&g, &mut sds2, &m, &ctx()).expect("exit goal");
        match goal2 {
            ExploreGoal::TraverseEdge { dest_key, .. } => assert_eq!(dest_key, "RUSTBOROCITY"),
            other => {
                panic!("expected exit to RUSTBOROCITY after frontier exhaustion, got {other:?}")
            }
        }
    }

    #[test]
    fn walking_over_the_template_tile_does_not_erase_a_patrolling_character() {
        let house = |movement: serde_json::Value| {
            LiveMapData::from_json(&serde_json::json!({
                "success": true, "location": "HOUSE", "player": {"x": 1, "y": 1},
                "grid": ["#####", "#P..#", "#...#", "#...#", "#####"],
                "warps": [], "connections": [],
                "objects": [{"x": 3, "y": 3, "graphics_id": 21, "movement_type": movement}]
            }))
            .unwrap()
        };
        let offered = |m: &LiveMapData| {
            let mut g = DynamicWorldGraph::new();
            g.observe_map(m, 1);
            g.visit_heat.insert(("HOUSE".into(), 3, 3), 1.0);
            enumerate_candidates(&g, m, &ctx())
                .iter()
                .any(|c| c.key == "obj:HOUSE:3,3")
        };
        assert!(offered(&house(50.into())));
        assert!(!offered(&house("MOVEMENT_TYPE_FACE_DOWN".into())));
    }

    #[test]
    fn rematch_door_beats_an_older_advice_to_travel_away() {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/decision_canaries/stage_01.jsonl"),
        )
        .unwrap();
        let mut m = text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| LiveMapData::from_json(&v["map"]))
            .find(|m| m.map_key == "RUSTBOROCITY")
            .expect("captured city");
        m.player = (12, 59);
        let gym = "RUSTBOROCITYGYM";
        let mut g = DynamicWorldGraph::new();
        g.current_map = "ROUTE104".into();
        g.observe_map(&m, 1);
        g.observe_component(&m);
        for k in ["ROUTE104", "FARTOWN", gym, "RUSTBOROCITY"] {
            g.visit_counts.insert(k.into(), 4);
            g.epoch_visited.insert(k.into());
        }
        g.edges.insert(
            "ROUTE104".into(),
            vec![crate::world_nav::DynamicEdge {
                edge_id: "ROUTE104->border:right:FARTOWN".into(),
                dest_key: "FARTOWN".into(),
                kind: DynamicEdgeKind::Border { dir: "right".into() },
            }],
        );
        g.arena_maps.insert(gym.into());
        g.arena_whiteouts.insert(gym.into(), (1, 15));
        g.arena_retreat_maps.insert(gym.into());
        let mut c = ctx();
        c.party_lv = 16;
        c.macro_target = Some("FARTOWN");
        let mut sds = std::mem::take(&mut g.sds);
        let (_, key, _, _) = select_goal_sds(&g, &mut sds, &m, &c).expect("a goal");
        assert!(key.contains(gym), "rematch expected, got {key}");
    }

    /// Lobby with a nurse and a clerk who both face down behind a counter.
    fn lobby_with_nurse_and_clerk() -> LiveMapData {
        let obj = |x: i32, gfx: &str| crate::world_nav::ObjInfo {
            x,
            y: 2,
            graphics_id: gfx.into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        };
        let mut m = lobby_base();
        m.objects = vec![
            obj(3, "OBJ_EVENT_GFX_NURSE"),
            obj(16, "OBJ_EVENT_GFX_MART_EMPLOYEE"),
        ];
        m
    }

    fn lobby_base() -> LiveMapData {
        let grid: Vec<Vec<char>> = [
            "#########DD########",
            "#########SS########",
            "^##N##........#^N^^",
            "######........#####",
            "...................",
            "...................",
            "...................",
            "#D...............##",
            "...............##..",
            "...............##..",
            "...##..............",
            "#####....DD.......#",
            "#########DD########",
        ]
        .iter()
        .map(|r| r.chars().collect())
        .collect();
        let warp = |x, y, d: &str| crate::world_nav::WarpInfo {
            x,
            y,
            dest_map: d.into(),
        };
        LiveMapData {
            location: "TEST LOBBY".into(),
            map_key: "TESTLOBBY".into(),
            player: (9, 10),
            grid,
            width: 19,
            height: 13,
            warps: vec![warp(9, 12, "TESTTOWN"), warp(9, 0, "TESTHALL")],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        }
    }

    #[test]
    fn clerk_behind_a_front_counter_is_a_shop_and_the_nurse_still_heals() {
        let m = lobby_with_nurse_and_clerk();
        assert!(m.is_north_counter_attendant(&m.objects[0]));
        assert!(!m.is_shop_counter_attendant(&m.objects[0]));
        assert!(m.is_shop_counter_attendant(&m.objects[1]));
        assert!(!m.is_north_counter_attendant(&m.objects[1]));
        assert!(m.has_shop_counter() && m.is_ground_service_facility());

        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        g.observe_component(&m);
        assert_eq!(g.hops_to_mart_hub("TESTLOBBY"), 0);
        let mut c = ctx();
        c.shop_urgency = 0.95;
        let mut sds = std::mem::take(&mut g.sds);
        let (_, key, _, _) = select_goal_sds(&g, &mut sds, &m, &c).expect("a goal");
        assert_eq!(key, "shop:TESTLOBBY:16,2");

        // A counter that sells nothing useful is not offered again.
        g.barren_shops.insert("TESTLOBBY".into());
        let (_, key, _, _) = select_goal_sds(&g, &mut sds, &m, &c).expect("a goal");
        assert!(!key.starts_with("shop:"), "got {key}");
    }

    #[test]
    fn shop_behind_a_door_of_many_losses_is_reached_after_a_loss() {
        let m = lobby_with_nurse_and_clerk();
        let mut town = lobby_base();
        town.map_key = "TESTTOWN".into();
        town.location = "TEST TOWN".into();
        town.warps = vec![
            crate::world_nav::WarpInfo { x: 9, y: 0, dest_map: "TESTLOBBY".into() },
            crate::world_nav::WarpInfo { x: 9, y: 12, dest_map: "TESTCAVE".into() },
        ];
        town.player = (9, 6);
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        g.observe_component(&m);
        g.observe_map(&town, 1);
        g.observe_component(&town);
        let mut c = ctx();
        c.shop_urgency = 0.95;
        let mut sds = std::mem::take(&mut g.sds);
        let mut pick = |g: &DynamicWorldGraph| select_goal_sds(g, &mut sds, &town, &c).unwrap().1;
        let key = g.edges["TESTTOWN"]
            .iter()
            .find(|e| e.dest_key == "TESTLOBBY")
            .unwrap()
            .edge_id
            .clone();
        let scope = format!("TESTTOWN#c{}", compute_component_id(&town));
        for _ in 0..6 {
            sds.record_oscillation_reject(&scope, &key);
        }
        let mut pick = |g: &DynamicWorldGraph| select_goal_sds(g, &mut sds, &town, &c).unwrap().1;
        assert!(!pick(&g).contains("TESTLOBBY"), "the ledger buries the door");
        g.resupply_until = g.current_step + 600;
        assert!(pick(&g).contains("TESTLOBBY"), "restocking must still get through");
    }

    #[test]
    fn a_door_that_refused_twice_waits_for_the_character_in_the_room() {
        let mut m = lobby_base();
        m.objects = vec![crate::world_nav::ObjInfo {
            x: 9,
            y: 6,
            graphics_id: "OBJ_EVENT_GFX_MAN_3".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        }];
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        g.observe_component(&m);
        let door = g.edges["TESTLOBBY"]
            .iter()
            .find(|e| e.dest_key == "TESTHALL")
            .unwrap()
            .edge_id
            .clone();
        let offered = |g: &DynamicWorldGraph| {
            let mut c = enumerate_candidates(g, &m, &ctx());
            drop_refusing_doors(g, &mut c);
            c.iter().any(|c| c.key == door)
        };
        g.mark_edge_blocked(door.clone());
        g.blocked_edges.clear(); // stall reset
        assert!(offered(&g), "one refusal may be a fluke");
        g.mark_edge_blocked(door.clone());
        g.blocked_edges.clear();
        assert!(!offered(&g), "talk to the character first");
        let talked = enumerate_candidates(&g, &m, &ctx())
            .into_iter()
            .find(|c| matches!(c.kind, CandKind::InteractObj { .. }))
            .unwrap()
            .key;
        g.interacted_keys.insert(talked);
        assert!(offered(&g), "nobody left to talk to: try the door again");
    }

    #[test]
    fn rematch_door_is_not_buried_by_the_losses_that_caused_it() {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/decision_canaries/stage_01.jsonl"),
        )
        .unwrap();
        let mut m = text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| LiveMapData::from_json(&v["map"]))
            .find(|m| m.map_key == "RUSTBOROCITY")
            .expect("captured city");
        m.player = (16, 39);
        let gym = "RUSTBOROCITYGYM";
        let door = "RUSTBOROCITY->warp:0:RUSTBOROCITYGYM@27,19";
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        g.observe_component(&m);
        g.arena_maps.insert(gym.into());
        g.visit_counts.insert(gym.into(), 4);
        g.arena_whiteouts.insert(gym.into(), (1, 14));
        g.arena_retreat_maps.insert(gym.into());
        let mut sds = std::mem::take(&mut g.sds);
        // Each trip to the gym ended without progress, as after every loss.
        for _ in 0..6 {
            let (_, key, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("a goal");
            assert_eq!(key, door, "the lost arena must stay the goal");
            sds.observe_outcome(false, "RUSTBOROCITY", gym);
        }
        // Once training is demanded the door is closed again.
        g.arena_whiteouts.insert(gym.into(), (2, 30));
        let (_, key, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("a goal");
        assert_ne!(key, door);
    }

    /// Petalburg Woods as captured in replays v8a/v8b: three door pairs, all to
    /// the same route, entered from the south, everything inside already seen.
    fn walked_forest() -> (DynamicWorldGraph, LiveMapData) {
        let text = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/decision_canaries/stage_01.jsonl"),
        )
        .unwrap();
        let mut m = text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| LiveMapData::from_json(&v["map"]))
            .find(|m| m.map_key == "PETALBURGWOODS")
            .expect("captured forest");
        m.objects.clear();
        for row in &mut m.grid {
            for c in row.iter_mut().filter(|c| matches!(**c, 'P' | 'N')) {
                *c = '.';
            }
        }
        m.player = (16, 30);
        let mut g = DynamicWorldGraph::new();
        g.current_map = "ROUTE104".into();
        g.observe_map(&m, 1);
        g.prev_map = "ROUTE104".into();
        g.visit_counts.insert("ROUTE104".into(), 4);
        g.visit_counts.insert("TOWN".into(), 3);
        g.epoch_visited.insert("ROUTE104".into());
        g.edges.insert(
            "ROUTE104".into(),
            vec![crate::world_nav::DynamicEdge {
                edge_id: "ROUTE104->border:right:TOWN".into(),
                dest_key: "TOWN".into(),
                kind: DynamicEdgeKind::Border {
                    dir: "right".into(),
                },
            }],
        );
        g.entry_tile.insert(m.map_key.clone(), (16, 38));
        g.used_warp_entries.insert(
            (m.map_key.clone(), "ROUTE104".into()),
            vec![(16, 39), (36, 39)],
        );
        for y in 0..m.height {
            for x in 0..m.width {
                g.visit_heat.insert((m.map_key.clone(), x, y), 8.0);
            }
        }
        (g, m)
    }

    #[test]
    fn forest_far_door_beats_advice_to_walk_back() {
        let (mut g, m) = walked_forest();
        let mut sds = std::mem::take(&mut g.sds);
        let mut c = ctx();
        // JEV advice in replay v8b: go back to the town behind us.
        c.macro_target = Some("TOWN");
        let (_, key, _, _) = select_goal_sds(&g, &mut sds, &m, &c).expect("a goal");
        assert!(
            key.ends_with("@14,4") || key.ends_with("@15,4"),
            "north door expected, got {key}"
        );
    }

    #[test]
    fn first_visit_does_not_uturn_over_entry_border_before_meeting_characters() {
        let rows = ["#####", "#...#", "#...#", "#...#", "#...#", "#...#", "#...#"];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let mut m = LiveMapData {
            location: "FIELD".into(),
            map_key: "FIELD".into(),
            player: (2, 6),
            height: grid.len() as i32,
            width: grid[0].len() as i32,
            grid,
            warps: vec![],
            objects: vec![crate::world_nav::ObjInfo {
                x: 2,
                y: 1,
                graphics_id: "GFX_VAR_0".into(),
                movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
                trainer_type: "TRAINER_TYPE_NONE".into(),
                range_x: 0,
                range_y: 0,
            }],
            connections: vec![crate::world_nav::ConnInfo {
                direction: "down".into(),
                map: "TOWN".into(),
                offset: 0,
            }],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.current_map = "TOWN".into();
        g.current_step = 10;
        g.observe_map(&m, 1);
        let has_return = |g: &DynamicWorldGraph, m: &LiveMapData, c: &SdsDecisionCtx| {
            enumerate_candidates(g, m, c)
                .iter()
                .any(|c| c.key.contains("border:down:TOWN"))
        };
        assert!(!has_return(&g, &m, &ctx()));
        // Still held after the arrival cooldown (a wild battle drops the goal).
        g.current_step = 60;
        assert!(!has_return(&g, &m, &ctx()));
        // A heal trip, a macro trip or an elapsed hold keeps the way back.
        let mut heal = ctx();
        heal.heal_urgency = 0.95;
        assert!(has_return(&g, &m, &heal));
        let mut mac = ctx();
        mac.macro_target = Some("TOWN");
        assert!(has_return(&g, &m, &mac));
        g.current_step = 10 + crate::world_nav::FIRST_VISIT_BORDER_HOLD_STEPS;
        assert!(has_return(&g, &m, &ctx()));
        // Nobody to meet: the only exit must stay available.
        g.current_step = 10;
        m.objects.clear();
        assert!(has_return(&g, &m, &ctx()));
    }

    #[test]
    fn entry_warp_cooldown_skips_only_the_arrival_warp_not_a_nearby_warp() {
        // Mirrors Lavaridge Gym B1F: the arrival warp (3,3) is 1 tile from the
        // entry tile and a DIFFERENT warp (3,1) sits within 3 tiles. The old
        // proximity rule suppressed both for 12 steps, so the maze route
        // candidate (warp17 (8,6) at distance 3) never appeared.
        let rows = [
            "#######", "#.....#", "#.....#", "#.....#", "#.....#", "#.....#", "#######",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let m = LiveMapData {
            location: "TEST MAP".into(),
            map_key: "TESTMAP".into(),
            player: (3, 4),
            height: grid.len() as i32,
            width: grid[0].len() as i32,
            grid,
            warps: vec![
                WarpInfo {
                    x: 3,
                    y: 3,
                    dest_map: "PREV".into(),
                },
                WarpInfo {
                    x: 3,
                    y: 1,
                    dest_map: "NEXT".into(),
                },
            ],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 10);
        g.current_step = 10;
        g.entry_tile.insert("TESTMAP".into(), (3, 4));
        g.entry_warp_tile = Some((3, 3));
        g.entry_warp_cooldown_until = 22;

        let cands = enumerate_candidates(&g, &m, &ctx());
        assert!(
            cands.iter().any(|c| c.key.contains("warp:1:NEXT")),
            "a different nearby warp must stay a candidate during the entry cooldown: {:?}",
            cands.iter().map(|c| c.key.as_str()).collect::<Vec<_>>()
        );
        assert!(
            !cands.iter().any(|c| c.key.contains("warp:0:PREV")),
            "the arrival warp itself is suppressed during the cooldown"
        );
    }

    #[test]
    fn sds_frontier_skips_warp_doormats_and_phantom_tiles_behind_warps() {
        let rows = [
            "##########",
            "#........#",
            "#.....?###",
            "#........#",
            "#........#",
            "#........#",
            "#........#",
            "#....DD..#",
            "#####?####",
            "#####?####",
        ];
        let mut grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        // Simulate a transient phantom '.' at (6, 8) immediately south of exit doormat (6, 7), touching '?' at (5, 8) & (6, 9)
        grid[8][6] = '.';
        let mut m = LiveMapData {
            location: "DEWFORD_GYM_SLAM".into(),
            map_key: "DEWFORDGYMSLAM".into(),
            player: (5, 6),
            height: grid.len() as i32,
            width: grid[0].len() as i32,
            grid,
            warps: vec![WarpInfo {
                x: 5,
                y: 7,
                dest_map: "DEWFORDTOWN".into(),
            }],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 5);
        let cands = enumerate_candidates(&g, &m, &ctx());
        for c in &cands {
            if let CandKind::Frontier { .. } = c.kind {
                if let ExploreGoal::WalkTile { target } = c.goal {
                    assert_ne!(
                        target,
                        (5, 7),
                        "Frontier must never target entry/exit doormat (5,7)"
                    );
                    assert_ne!(
                        target,
                        (6, 7),
                        "Frontier must never target partner doormat (6,7)"
                    );
                    assert_ne!(
                        target,
                        (6, 8),
                        "Frontier must never traverse through doormat to phantom (6,8)"
                    );
                }
            }
        }
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &m, &ctx()).expect("inward frontier");
        match goal {
            ExploreGoal::WalkTile { target } => assert_eq!(target, (5, 2)),
            other => panic!("expected inward frontier WalkTile (5,2), got {other:?}"),
        }
        // Check from standing directly on (5, 7) doormat: still expands inward to (5, 2) and avoids (6, 7)/(6, 8)
        m.player = (5, 7);
        let (goal_on_mat, _, _, _) =
            select_goal_sds(&g, &mut sds, &m, &ctx()).expect("inward frontier from mat");
        match goal_on_mat {
            ExploreGoal::WalkTile { target } => assert_eq!(target, (5, 2)),
            other => panic!("expected inward frontier WalkTile (5,2) from doormat, got {other:?}"),
        }
    }

    #[test]
    fn single_exit_double_doormat_and_experience_arena_sweep_interior_npc_over_exit() {
        let mut rows = vec!["##################".to_string()];
        for _ in 1..26 {
            rows.push("#................#".to_string());
        }
        rows.push("#####DD###########".to_string());
        rows.push("##################".to_string());
        let refs: Vec<&str> = rows.iter().map(|s| s.as_str()).collect();
        let mut gym = LiveMapData {
            location: "TEST_DARK_GYM".into(),
            map_key: "TESTDARKGYM".into(),
            player: (5, 26),
            grid: refs.iter().map(|r| r.chars().collect()).collect(),
            width: 18,
            height: 28,
            warps: vec![
                WarpInfo {
                    x: 5,
                    y: 26,
                    dest_map: "DEWFORDTOWN".into(),
                },
                WarpInfo {
                    x: 6,
                    y: 26,
                    dest_map: "DEWFORDTOWN".into(),
                },
                WarpInfo {
                    x: 15,
                    y: 13,
                    dest_map: "__UNEXPLORED_WARP_TESTDARKGYM_15_13".into(),
                },
            ],
            objects: vec![ObjInfo {
                x: 16,
                y: 8,
                graphics_id: "VISUAL_OBJ".into(),
                movement_type: "VISUAL_OBJ".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: String::new(),
            }],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let town_grid: Vec<Vec<char>> = vec![
            "......".chars().collect(),
            ".DDD..".chars().collect(),
            "......".chars().collect(),
        ];
        let town = LiveMapData {
            location: "DEWFORDTOWN".into(),
            map_key: "DEWFORDTOWN".into(),
            player: (2, 2),
            grid: town_grid,
            width: 6,
            height: 3,
            warps: vec![
                WarpInfo {
                    x: 1,
                    y: 1,
                    dest_map: "DEWFORDTOWNHOUSE1".into(),
                },
                WarpInfo {
                    x: 2,
                    y: 1,
                    dest_map: "TESTDARKGYM".into(),
                },
                WarpInfo {
                    x: 3,
                    y: 1,
                    dest_map: "DEWFORDTOWNPOKEMONCENTER1F".into(),
                },
            ],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&town, 30);
        g.visit_counts.insert("DEWFORDTOWN".into(), 5);
        g.visit_counts.insert("DEWFORDTOWNHOUSE1".into(), 0);
        g.observe_map(&gym, 30);
        gym.player = (16, 10);
        g.observe_map(&gym, 30);

        let mut sds = SdsNavState::new();
        let healthy_ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.65,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 23,
            caps: None,
        };
        let (g_pre, _, _, _) =
            select_goal_sds(&g, &mut sds, &gym, &healthy_ctx).expect("goal before arena flag");
        assert!(
            matches!(g_pre, ExploreGoal::Interact { .. }),
            "double exit doormat + unvisited town warp must not crush interior NPC sweep, got {g_pre:?}"
        );

        // Once promoted to arena_maps by live trainer-battle experience, long walk from (5,26) still sweeps NPC
        gym.player = (5, 26);
        g.arena_maps.insert("TESTDARKGYM".into());
        let (g_arena, _, _, _) =
            select_goal_sds(&g, &mut sds, &gym, &healthy_ctx).expect("goal as arena");
        assert!(
            matches!(g_arena, ExploreGoal::Interact { .. }),
            "experience-promoted arena must sweep visual NPC instead of exiting, got {g_arena:?}"
        );

        // When low HP triggers heal urgency, exits cleanly toward town/heal hub
        g.heal_hubs.insert("DEWFORDTOWNPOKEMONCENTER1F".into());
        g.confirmed_heal_hubs
            .insert("DEWFORDTOWNPOKEMONCENTER1F".into());
        let heal_ctx = SdsDecisionCtx {
            heal_urgency: 0.85,
            hp_ratio: 0.25,
            ..healthy_ctx
        };
        let (g_heal, _, _, _) = select_goal_sds(&g, &mut sds, &gym, &heal_ctx).expect("heal exit");
        assert!(
            matches!(g_heal, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "DEWFORDTOWN"),
            "low HP arena must exit to heal, got {g_heal:?}"
        );
    }

    #[test]
    fn fresh_indoor_frontier_beats_visited_entry_backtrack_even_at_long_corridor() {
        let mut rows = vec!["##################".to_string()];
        rows.push("#...............?#".to_string());
        rows.push("#...............##".to_string());
        for _ in 3..26 {
            rows.push("#................#".to_string());
        }
        rows.push("#####D############".to_string());
        rows.push("##################".to_string());
        let room = LiveMapData {
            location: "DARKHALL".into(),
            map_key: "DARKHALL".into(),
            player: (12, 23),
            grid: rows.iter().map(|s| s.chars().collect()).collect(),
            width: 18,
            height: 28,
            warps: vec![WarpInfo {
                x: 5,
                y: 26,
                dest_map: "DEWFORDTOWN".into(),
            }],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let town = LiveMapData {
            location: "DEWFORDTOWN".into(),
            map_key: "DEWFORDTOWN".into(),
            player: (1, 2),
            grid: vec![
                "...".chars().collect(),
                ".D.".chars().collect(),
                "...".chars().collect(),
            ],
            width: 3,
            height: 3,
            warps: vec![WarpInfo {
                x: 1,
                y: 1,
                dest_map: "DEWFORDTOWNHOUSE1".into(),
            }],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&town, 30);
        g.entry_tile.insert("DARKHALL".into(), (5, 26));
        g.visit_counts.insert("DEWFORDTOWN".into(), 4);
        g.visit_counts.insert("DEWFORDTOWNHOUSE1".into(), 0);
        g.observe_map(&room, 30);

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.65,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 23,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &room, &ctx).expect("frontier goal");
        assert!(
            matches!(goal, ExploreGoal::WalkTile { target } if target == (15, 1)),
            "fresh corridor frontier must beat visited entry backtrack to town, got {goal:?}"
        );

        g.visit_heat.insert(("DARKHALL".into(), 15, 1), 2.4);
        let (goal_exit, _, _, _) = select_goal_sds(&g, &mut sds, &room, &ctx).expect("exit goal");
        assert!(
            matches!(goal_exit, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "DEWFORDTOWN"),
            "once frontier heat is exhausted, room must exit cleanly, got {goal_exit:?}"
        );
    }

    #[test]
    fn live_visual_npc_on_walked_floor_is_not_skipped_by_walked_on_filter() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "#########",
            "#.......#",
            "#.......#",
            "#.......#",
            "#....N..#",
            "#.......#",
            "#####.###",
        ];
        let house = LiveMapData {
            location: "TEST_COTTAGE".into(),
            map_key: "TEST_COTTAGE".into(),
            player: (5, 6),
            grid: rows.iter().map(|s| s.chars().collect()).collect(),
            width: 9,
            height: 7,
            warps: vec![WarpInfo {
                x: 5,
                y: 6,
                dest_map: "TEST_ROUTE".into(),
            }],
            objects: vec![ObjInfo {
                x: 5,
                y: 4,
                graphics_id: "VISUAL_LIVE_NPC".into(),
                movement_type: "VISUAL_LIVE_NPC".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: String::new(),
            }],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        for y in 1..=5 {
            for x in 1..=7 {
                g.visit_heat.insert(("TEST_COTTAGE".into(), x, y), 2.0);
            }
        }
        g.observe_map(&house, 10);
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
            party_lv: 22,
            caps: None,
        };
        let (goal, _, _, _) =
            select_goal_sds(&g, &mut sds, &house, &ctx).expect("live npc interact");
        assert!(
            matches!(goal, ExploreGoal::Interact { target: (5, 5), face: Button::Up, ref key } if key == "obj:TEST_COTTAGE:5,4"),
            "VISUAL_LIVE_NPC on previously walked floor must trigger Interact before room exit, got {goal:?}"
        );
    }

    #[test]
    fn indoor_live_visual_npc_beats_nearby_empty_frontier_before_npc_leaves() {
        let mut g = DynamicWorldGraph::new();
        let mut rows = vec![
            "#############".to_string(),
            "#?..........#".to_string(),
            "#?..........#".to_string(),
            "#?..........#".to_string(),
            "#?....N.....#".to_string(),
            "#?..........#".to_string(),
            "#?..........#".to_string(),
            "#####.#######".to_string(),
        ];
        let house = LiveMapData {
            location: "TEST_COTTAGE_FRONTIER".into(),
            map_key: "TEST_COTTAGE_FRONTIER".into(),
            player: (3, 6),
            grid: rows.drain(..).map(|s| s.chars().collect()).collect(),
            width: 13,
            height: 8,
            warps: vec![WarpInfo {
                x: 5,
                y: 7,
                dest_map: "TEST_ROUTE".into(),
            }],
            objects: vec![ObjInfo {
                x: 6,
                y: 4,
                graphics_id: "VISUAL_LIVE_NPC".into(),
                movement_type: "VISUAL_LIVE_NPC".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: String::new(),
            }],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.observe_map(&house, 10);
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
            party_lv: 22,
            caps: None,
        };
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &house, &ctx).expect("live npc goal");
        assert!(
            matches!(goal, ExploreGoal::Interact { ref key, .. } if key == "obj:TEST_COTTAGE_FRONTIER:6,4"),
            "spotted indoor VISUAL_LIVE_NPC at path_len=5 must beat nearby 6-tile empty frontier at path_len=2, got {goal:?}"
        );
    }

    #[test]
    fn row0_heal_discover_skips_retreated_arena_and_picks_unvisited_town_door() {
        let mut g = DynamicWorldGraph::new();
        // Mainland heal hub disconnected from this town island (`cur_heal_hops == 99`)
        g.heal_hubs.insert("MAINLANDCENTER".into());
        g.arena_maps.insert("ISLANDGYM".into());
        g.arena_retreat_maps.insert("ISLANDGYM".into());
        // Arena visit_counts == 0 as happens on heal-retreat
        g.visit_counts.insert("ISLANDHOUSE1".into(), 1);
        g.visit_counts.insert("ISLANDHALL".into(), 1);

        let rows = [
            "###############".to_string(),
            "#..D....D....D#".to_string(),
            "#.............#".to_string(),
            "#..D..........#".to_string(),
            "#.............#".to_string(),
            "###############".to_string(),
        ];
        let town = LiveMapData {
            location: "ISLAND TOWN".into(),
            map_key: "ISLANDTOWN".into(),
            player: (3, 4),
            grid: rows.into_iter().map(|s| s.chars().collect()).collect(),
            width: 15,
            height: 6,
            warps: vec![
                WarpInfo {
                    x: 3,
                    y: 3,
                    dest_map: "ISLANDGYM".into(),
                },
                WarpInfo {
                    x: 3,
                    y: 1,
                    dest_map: "ISLANDHOUSE1".into(),
                },
                WarpInfo {
                    x: 8,
                    y: 1,
                    dest_map: "ISLANDHALL".into(),
                },
                WarpInfo {
                    x: 13,
                    y: 1,
                    dest_map: "__UNEXPLORED_WARP_ISLANDTOWN_13_1".into(),
                },
            ],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.observe_map(&town, 10);
        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.95,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.79,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 23,
            caps: None,
        };
        let (goal, _, _, _) =
            select_goal_sds(&g, &mut sds, &town, &ctx).expect("town heal discover goal");
        assert!(
            matches!(goal, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "__UNEXPLORED_WARP_ISLANDTOWN_13_1"),
            "Row 0 Heal must skip retreated arena (even at vc=0, path_len=1) and pick unexplored town door, got {goal:?}"
        );
    }

    #[test]
    fn row0_heal_inside_arena_without_reachable_hub_exits_to_town_over_npc_and_frontier() {
        let mut g = DynamicWorldGraph::new();
        g.arena_maps.insert("ISLANDGYM".into());
        g.visit_counts.insert("ISLANDTOWN".into(), 2);

        let town_rows = [
            "###############".to_string(),
            "#..D....D....D#".to_string(),
            "#.............#".to_string(),
            "#..D..........#".to_string(),
            "###############".to_string(),
        ];
        let town = LiveMapData {
            location: "ISLAND TOWN".into(),
            map_key: "ISLANDTOWN".into(),
            player: (3, 2),
            grid: town_rows.into_iter().map(|s| s.chars().collect()).collect(),
            width: 15,
            height: 5,
            warps: vec![
                WarpInfo {
                    x: 3,
                    y: 1,
                    dest_map: "ISLANDHOUSE1".into(),
                },
                WarpInfo {
                    x: 8,
                    y: 1,
                    dest_map: "ISLANDHALL".into(),
                },
                WarpInfo {
                    x: 3,
                    y: 3,
                    dest_map: "ISLANDGYM".into(),
                },
            ],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.observe_map(&town, 10);

        let gym_rows = [
            "#########".to_string(),
            "#???????#".to_string(),
            "#....N..#".to_string(),
            "#.......#".to_string(),
            "#...D...#".to_string(),
            "#########".to_string(),
        ];
        let gym = LiveMapData {
            location: "ISLAND GYM".into(),
            map_key: "ISLANDGYM".into(),
            player: (4, 3),
            grid: gym_rows.into_iter().map(|s| s.chars().collect()).collect(),
            width: 9,
            height: 6,
            warps: vec![WarpInfo {
                x: 4,
                y: 4,
                dest_map: "ISLANDTOWN".into(),
            }],
            objects: vec![ObjInfo {
                x: 5,
                y: 2,
                graphics_id: "VISUAL_LIVE_NPC".into(),
                movement_type: "VISUAL_LIVE_NPC".into(),
                range_x: 0,
                range_y: 0,
                trainer_type: String::new(),
            }],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.observe_map(&gym, 10);

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.95,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.79,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 23,
            caps: None,
        };
        let (goal, _, _, _) =
            select_goal_sds(&g, &mut sds, &gym, &ctx).expect("arena heal exit goal");
        assert!(
            matches!(goal, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "ISLANDTOWN"),
            "Row 0 Heal inside arena without reachable hub must exit to town over NPC and dark frontier, got {goal:?}"
        );
    }

    #[test]
    fn row0_heal_inspects_unmapped_non_arena_building_before_exiting_or_taking_stairs() {
        let mut g = DynamicWorldGraph::new();
        g.visit_counts.insert("ISLANDTOWN".into(), 2);

        let town_rows = [
            "###############".to_string(),
            "#..D....D....D#".to_string(),
            "#.............#".to_string(),
            "#..D..........#".to_string(),
            "###############".to_string(),
        ];
        let town = LiveMapData {
            location: "ISLAND TOWN".into(),
            map_key: "ISLANDTOWN".into(),
            player: (3, 2),
            grid: town_rows.into_iter().map(|s| s.chars().collect()).collect(),
            width: 15,
            height: 5,
            warps: vec![
                WarpInfo {
                    x: 3,
                    y: 1,
                    dest_map: "ISLANDHOUSE1".into(),
                },
                WarpInfo {
                    x: 8,
                    y: 1,
                    dest_map: "ISLANDCENTER".into(),
                },
                WarpInfo {
                    x: 13,
                    y: 1,
                    dest_map: "ISLANDHALL".into(),
                },
            ],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.observe_map(&town, 10);

        let unmapped_pc_rows = [
            "###############".to_string(),
            "#?????????????#".to_string(),
            "#?????????????#".to_string(),
            "#?????????????#".to_string(),
            "#D............#".to_string(),
            "#.............#".to_string(),
            "#.............#".to_string(),
            "#......D......#".to_string(),
            "###############".to_string(),
        ];
        let pc_entry = LiveMapData {
            location: "ISLAND CENTER".into(),
            map_key: "ISLANDCENTER".into(),
            player: (7, 7),
            grid: unmapped_pc_rows
                .into_iter()
                .map(|s| s.chars().collect())
                .collect(),
            width: 15,
            height: 9,
            warps: vec![
                WarpInfo {
                    x: 1,
                    y: 4,
                    dest_map: "__UNEXPLORED_WARP_ISLANDCENTER_1_4".into(),
                },
                WarpInfo {
                    x: 7,
                    y: 7,
                    dest_map: "ISLANDTOWN".into(),
                },
            ],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.observe_map(&pc_entry, 10);

        let mut sds = SdsNavState::new();
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.95,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 0.36,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 22,
            caps: None,
        };
        let (goal1, _, _, _) =
            select_goal_sds(&g, &mut sds, &pc_entry, &ctx).expect("inspect goal");
        assert!(
            matches!(goal1, ExploreGoal::WalkTile { .. }),
            "unmapped non-arena building under heal=1 must inspect north frontiers first before exiting or taking stairs, got {goal1:?}"
        );

        let cleared_non_heal_rows = [
            "###############".to_string(),
            "#.............#".to_string(),
            "#.............#".to_string(),
            "#.............#".to_string(),
            "#D............#".to_string(),
            "#.............#".to_string(),
            "#.............#".to_string(),
            "#......D......#".to_string(),
            "###############".to_string(),
        ];
        let pc_mapped = LiveMapData {
            location: "ISLAND CENTER".into(),
            map_key: "ISLANDCENTER".into(),
            player: (7, 4),
            grid: cleared_non_heal_rows
                .into_iter()
                .map(|s| s.chars().collect())
                .collect(),
            width: 15,
            height: 9,
            warps: vec![
                WarpInfo {
                    x: 1,
                    y: 4,
                    dest_map: "__UNEXPLORED_WARP_ISLANDCENTER_1_4".into(),
                },
                WarpInfo {
                    x: 7,
                    y: 7,
                    dest_map: "ISLANDTOWN".into(),
                },
            ],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.observe_map(&pc_mapped, 10);
        let (goal2, _, _, _) =
            select_goal_sds(&g, &mut sds, &pc_mapped, &ctx).expect("exit non-heal goal");
        assert!(
            matches!(goal2, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "ISLANDTOWN"),
            "once frontiers == 0 with no HealCounter, Row 0 Heal must exit back to town, got {goal2:?}"
        );
    }

    fn mk_basic_map(
        name: &str,
        rows: &[&str],
        player: (i32, i32),
        conns: Vec<&str>,
    ) -> LiveMapData {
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
                    offset: 0,
                })
                .collect(),
            has_puzzle_tiles: false,
        }
    }

    #[test]
    fn town_hub_finishes_fresh_local_frontiers_before_border_exit() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "#######################",
            "#........######....???#",
            "#..D..D..#....#....???#",
            "#........#....#.......#",
            "#..D..D...............#",
            "#.....................#",
            "##########............#",
            "##########...##########",
        ];
        let mut town = mk_basic_map("HUBTOWN", &rows, (11, 5), vec!["down"]);
        town.connections = vec![crate::world_nav::ConnInfo {
            direction: "down".into(),
            map: "SOUTHROUTE".into(),
            offset: 0,
        }];
        town.warps = vec![
            WarpInfo {
                x: 3,
                y: 2,
                dest_map: "BLDGA".into(),
            },
            WarpInfo {
                x: 6,
                y: 2,
                dest_map: "BLDGB".into(),
            },
            WarpInfo {
                x: 3,
                y: 4,
                dest_map: "BLDGC".into(),
            },
            WarpInfo {
                x: 6,
                y: 4,
                dest_map: "BLDGD".into(),
            },
        ];
        for (b, xy) in [
            ("BLDGA", (3, 2)),
            ("BLDGB", (6, 2)),
            ("BLDGC", (3, 4)),
            ("BLDGD", (6, 4)),
        ] {
            g.visit_counts.insert(b.into(), 1);
            g.epoch_visited.insert(b.into());
            g.cleared_minor_rooms.insert(b.into());
            g.used_warp_entries
                .entry(("HUBTOWN".into(), b.into()))
                .or_default()
                .push(xy);
        }
        g.observe_map(&town, 10);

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
            party_lv: 20,
            caps: None,
        };
        let (goal1, _, _, _) = select_goal_sds(&g, &mut sds, &town, &ctx).expect("frontier first");
        assert!(
            matches!(goal1, ExploreGoal::WalkTile { .. }),
            "town hub with fresh distant frontier must finish mapping town before exiting nearby south border, got {goal1:?}"
        );

        // Once frontier cells are heated (>= 0.8), town hub cleanly exits the unvisited border.
        for x in 17..=21 {
            for y in 1..=5 {
                g.visit_heat.insert(("HUBTOWN".into(), x, y), 1.0);
            }
        }
        let mut sds2 = SdsNavState::new();
        let (goal2, _, _, _) =
            select_goal_sds(&g, &mut sds2, &town, &ctx).expect("border after town mapped");
        assert!(
            matches!(goal2, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "SOUTHROUTE"),
            "once fresh town frontiers are heated, town hub must cross border SOUTHROUTE, got {goal2:?}"
        );
    }

    #[test]
    fn open_frontier_maps_pulls_navigation_and_cognitive_tier1() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "#########",
            ".........",
            "#.......#",
            "#.......#",
            "#########",
        ];
        let mut outer = mk_basic_map("OUTERROUTE", &rows, (4, 2), vec!["left", "right"]);
        outer.connections = vec![
            crate::world_nav::ConnInfo {
                direction: "left".into(),
                map: "HUBTOWN".into(),
                offset: 0,
            },
            crate::world_nav::ConnInfo {
                direction: "right".into(),
                map: "DEADROUTE".into(),
                offset: 0,
            },
        ];
        g.visit_counts.insert("HUBTOWN".into(), 1);
        g.visit_counts.insert("DEADROUTE".into(), 2);
        g.epoch_visited.insert("HUBTOWN".into());
        g.epoch_visited.insert("DEADROUTE".into());
        g.open_frontier_maps.insert("HUBTOWN".into());
        g.edges.insert(
            "HUBTOWN".into(),
            vec![DynamicEdge {
                edge_id: "HUBTOWN->border:right:OUTERROUTE".into(),
                dest_key: "OUTERROUTE".into(),
                kind: DynamicEdgeKind::Border {
                    dir: "right".into(),
                },
            }],
        );
        g.edges.insert(
            "DEADROUTE".into(),
            vec![DynamicEdge {
                edge_id: "DEADROUTE->border:left:OUTERROUTE".into(),
                dest_key: "OUTERROUTE".into(),
                kind: DynamicEdgeKind::Border { dir: "left".into() },
            }],
        );
        g.observe_map(&outer, 10);

        let ranked = g.rank_cognitive_candidates("OUTERROUTE", false, 20, 4);
        assert_eq!(
            ranked.first().map(String::as_str),
            Some("HUBTOWN"),
            "open_frontier_maps must promote HUBTOWN to Tier 1 ahead of visited DEADROUTE: {ranked:?}"
        );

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
            party_lv: 20,
            caps: None,
        };
        let (goal, _, _, _) =
            select_goal_sds(&g, &mut sds, &outer, &ctx).expect("pull back to open frontier map");
        assert!(
            matches!(goal, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "HUBTOWN"),
            "d_unvis via open_frontier_maps must route back to partially explored HUBTOWN, got {goal:?}"
        );
    }

    #[test]
    fn split_map_anti_uturn_avoids_entry_and_same_component_loop_exits() {
        let mut g = DynamicWorldGraph::new();
        let split_small = [
            "##########",
            "#........#",
            "##########",
            "#####....#",
            "#####..D.#",
            "##########",
        ];
        let mut r_south_1 = mk_basic_map("ROUTESPLIT", &split_small, (7, 4), vec!["up"]);
        r_south_1.connections = vec![crate::world_nav::ConnInfo {
            direction: "up".into(),
            map: "NORTHCITY".into(),
            offset: 0,
        }];
        r_south_1.warps = vec![WarpInfo {
            x: 7,
            y: 4,
            dest_map: "WOODS".into(),
        }];
        g.observe_map(&r_south_1, 10);
        let (cid_s1, _) = g.observe_component(&r_south_1);

        let woods_rows = [
            "###########",
            "#....D....#",
            "#.........#",
            "#.........#",
            "#.........#",
            "#.........#",
            "#.D...D...#",
            "###########",
        ];
        let mut woods = mk_basic_map("WOODS", &woods_rows, (5, 3), vec![]);
        woods.warps = vec![
            WarpInfo {
                x: 5,
                y: 1,
                dest_map: "ROUTESPLIT".into(),
            },
            WarpInfo {
                x: 2,
                y: 6,
                dest_map: "ROUTESPLIT".into(),
            },
            WarpInfo {
                x: 6,
                y: 6,
                dest_map: "ROUTESPLIT".into(),
            },
        ];
        g.observe_map(&woods, 10);
        let (cid_w, _) = g.observe_component(&woods);

        // Simulate having taken SE exit (6,6) earlier -> landed at (7,4) on ROUTESPLIT South.
        let se_edge = g
            .edges
            .get("WOODS")
            .unwrap()
            .iter()
            .find(|e| matches!(e.kind, DynamicEdgeKind::Warp { x: 6, y: 6 }))
            .unwrap()
            .edge_id
            .clone();
        g.note_portal_attempt("WOODS", cid_w, &se_edge);

        // ROUTESPLIT South later expands leftward (2..8, 4), shifting its connected-component min_pt!
        let split_grown = [
            "##########",
            "#........#",
            "##########",
            "#........#",
            "#......D.#",
            "##########",
        ];
        let mut r_south_2 = mk_basic_map("ROUTESPLIT", &split_grown, (7, 4), vec!["up"]);
        r_south_2.connections = r_south_1.connections.clone();
        r_south_2.warps = r_south_1.warps.clone();
        g.observe_map(&r_south_2, 10);
        let (cid_s2, _) = g.observe_component(&r_south_2);
        assert_ne!(
            cid_s1, cid_s2,
            "SLAM expansion must shift min_pt component id"
        );

        // Re-enter WOODS at SW entry (2, 6) from grown ROUTESPLIT South (SE loop-back (6,6) is much closer than North (5,1)).
        let mut woods_reentry = woods.clone();
        woods_reentry.player = (2, 6);
        g.observe_map(&woods_reentry, 10);
        g.observe_component(&woods_reentry);
        g.edges.insert(
            "ROUTESPLIT".into(),
            vec![DynamicEdge {
                edge_id: "ROUTESPLIT->border:up:NORTHCITY".into(),
                dest_key: "NORTHCITY".into(),
                kind: DynamicEdgeKind::Border { dir: "up".into() },
            }],
        );
        g.visit_counts.insert("ROUTESPLIT".into(), 2);
        g.visit_counts.insert("WOODS".into(), 2);
        g.open_frontier_maps.insert("NORTHCITY".into());

        // (a) Row 5 macro_target = NORTHCITY must avoid SW entry & SE same-component exit -> choose North (5,1)
        let mut rb = [0.0f32; 6];
        rb[5] = 0.25;
        let ctx_macro = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: rb,
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: Some("NORTHCITY"),
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 20,
            caps: None,
        };
        let mut sds_m = SdsNavState::new();
        let (g_macro, _, _, _) =
            select_goal_sds(&g, &mut sds_m, &woods_reentry, &ctx_macro).expect("macro goal");
        match g_macro {
            ExploreGoal::TraverseEdge { tile, .. } => {
                assert_eq!(
                    tile,
                    (5, 1),
                    "Row 5 must pick North exit (5,1), not SW entry or SE loop-back"
                );
            }
            other => panic!("expected North exit (5,1), got {other:?}"),
        }

        // (b) Row 4 d_unvis via open_frontier_maps (no macro_target) must also pick North (5,1)
        let ctx_unvis = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: [0.0; 6],
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: None,
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 20,
            caps: None,
        };
        let mut sds_u = SdsNavState::new();
        let (g_unvis, _, _, _) =
            select_goal_sds(&g, &mut sds_u, &woods_reentry, &ctx_unvis).expect("unvis goal");
        match g_unvis {
            ExploreGoal::TraverseEdge { tile, .. } => {
                assert_eq!(
                    tile,
                    (5, 1),
                    "Row 4 d_unvis must pick North exit (5,1), not SW entry or SE loop-back"
                );
            }
            other => panic!("expected North exit (5,1), got {other:?}"),
        }
    }

    #[test]
    fn stale_macro_target_yields_to_local_and_open_frontier_maps_while_urgent_macro_retains_priority(
    ) {
        let mut g = DynamicWorldGraph::new();
        // Topology: OPENFRONTIER <-(left)- CURMAP -(right)-> STALEMACRO
        let cur_with_frontier_rows = [
            "###########",
            "........???",
            "#.......???",
            "#..........",
            "###########",
        ];
        let mut cur_frontier = mk_basic_map(
            "CURMAP",
            &cur_with_frontier_rows,
            (4, 2),
            vec!["left", "right"],
        );
        cur_frontier.connections = vec![
            crate::world_nav::ConnInfo {
                direction: "left".into(),
                map: "OPENFRONTIER".into(),
                offset: 0,
            },
            crate::world_nav::ConnInfo {
                direction: "right".into(),
                map: "STALEMACRO".into(),
                offset: 0,
            },
        ];
        g.observe_map(&cur_frontier, 10);
        g.visit_counts.insert("OPENFRONTIER".into(), 1);
        g.visit_counts.insert("STALEMACRO".into(), 2);
        g.epoch_visited.insert("OPENFRONTIER".into());
        g.epoch_visited.insert("STALEMACRO".into());
        g.open_frontier_maps.insert("OPENFRONTIER".into());
        g.edges.insert(
            "OPENFRONTIER".into(),
            vec![DynamicEdge {
                edge_id: "OPENFRONTIER->border:right:CURMAP".into(),
                dest_key: "CURMAP".into(),
                kind: DynamicEdgeKind::Border {
                    dir: "right".into(),
                },
            }],
        );
        g.edges.insert(
            "STALEMACRO".into(),
            vec![DynamicEdge {
                edge_id: "STALEMACRO->border:left:CURMAP".into(),
                dest_key: "CURMAP".into(),
                kind: DynamicEdgeKind::Border { dir: "left".into() },
            }],
        );

        let mut rb = [0.0f32; 6];
        rb[5] = 0.25;
        let stale_ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: rb,
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: Some("STALEMACRO"),
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 22,
            caps: None,
        };

        // (a) With fresh local frontiers (cluster_size >= 2, heat=0), stale visited macro_target yields to local frontier
        let mut sds_a = SdsNavState::new();
        let (goal_a, _, _, _) =
            select_goal_sds(&g, &mut sds_a, &cur_frontier, &stale_ctx).expect("local frontier");
        assert!(
            matches!(goal_a, ExploreGoal::WalkTile { .. }),
            "stale non-urgent macro_target must not interrupt fresh local frontiers, got {goal_a:?}"
        );

        // (b) Without local frontiers, zero-info stale macro_target yields to d_unvis toward open_frontier_maps
        let cur_mapped_rows = [
            "###########",
            "...........",
            "#.........#",
            "...........",
            "###########",
        ];
        let mut cur_mapped =
            mk_basic_map("CURMAP", &cur_mapped_rows, (5, 2), vec!["left", "right"]);
        cur_mapped.connections = cur_frontier.connections.clone();
        g.observe_map(&cur_mapped, 10);

        let mut sds_b = SdsNavState::new();
        let (goal_b, _, _, _) =
            select_goal_sds(&g, &mut sds_b, &cur_mapped, &stale_ctx).expect("open frontier hop");
        assert!(
            matches!(goal_b, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "OPENFRONTIER"),
            "stale zero-info macro_target must yield to open_frontier_maps (OPENFRONTIER), got {goal_b:?}"
        );

        // (c) Urgent macro_target (e.g. milestone-reopened !epoch_visited or arena) retains Row 5 priority
        g.epoch_visited.remove("STALEMACRO");
        let mut sds_c = SdsNavState::new();
        let (goal_c, _, _, _) =
            select_goal_sds(&g, &mut sds_c, &cur_mapped, &stale_ctx).expect("urgent macro");
        assert!(
            matches!(goal_c, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "STALEMACRO"),
            "urgent milestone-reopened (!epoch_visited) macro_target must retain Row 5 priority, got {goal_c:?}"
        );

        g.epoch_visited.insert("STALEMACRO".into());
        g.arena_maps.insert("STALEMACRO".into());
        let mut sds_d = SdsNavState::new();
        let (goal_d, _, _, _) =
            select_goal_sds(&g, &mut sds_d, &cur_mapped, &stale_ctx).expect("arena macro");
        assert!(
            matches!(goal_d, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "STALEMACRO"),
            "arena macro_target must retain Row 5 priority, got {goal_d:?}"
        );
    }

    #[test]
    fn open_frontier_macro_target_beats_new_route_frontiers_to_finish_hub() {
        let mut g = DynamicWorldGraph::new();
        let route_rows = [
            "##.######",
            "........?",
            "#.......?",
            "#........",
            "#########",
        ];
        let mut route = mk_basic_map("ROUTENEW", &route_rows, (2, 1), vec!["up", "right"]);
        route.connections = vec![
            crate::world_nav::ConnInfo {
                direction: "up".into(),
                map: "HUBTOWN".into(),
                offset: 0,
            },
            crate::world_nav::ConnInfo {
                direction: "right".into(),
                map: "FARROUTE".into(),
                offset: 0,
            },
        ];
        g.observe_map(&route, 29);
        g.visit_counts.insert("HUBTOWN".into(), 1);
        g.epoch_visited.insert("HUBTOWN".into());
        g.open_frontier_maps.insert("HUBTOWN".into());
        g.visit_counts.insert("FARROUTE".into(), 0);

        let mut rb = [0.0f32; 6];
        rb[5] = 0.25;
        let ctx = SdsDecisionCtx {
            avoid_grass: true,
            heal_urgency: 0.0,
            shop_urgency: 0.0,
            row_boost: rb,
            hp_ratio: 1.0,
            recovery_target: None,
            macro_target: Some("HUBTOWN"),
            room_exit_blocked: false,
            allow_wall_sweep: false,
            party_lv: 22,
            caps: None,
        };
        let mut sds = SdsNavState::new();
        let (goal, _, _, _) = select_goal_sds(&g, &mut sds, &route, &ctx).expect("route goal");
        assert!(
            matches!(goal, ExploreGoal::TraverseEdge { ref dest_key, .. } if dest_key == "HUBTOWN"),
            "open_frontier_maps macro_target HUBTOWN must retain full urgency and beat new route frontiers, got {goal:?}"
        );
    }
}
