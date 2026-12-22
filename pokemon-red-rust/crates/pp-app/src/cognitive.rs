//! Event-driven Tier 3 JEV Cognitive Planner client (zero hardcoded map/quest strings).
//!
//! Combines:
//!   - Tier 3B: Live 0-Generation `KRAFTON/Raon-1-nano` + `RaonJevHead` (`tools/cognitive_planner.py`)
//!   - Tier 3A: Instant `< 0.5ms` RX 6600 Vulkan `GpuJevStudent` fallback

use pp_model::GpuJevStudent;
use pp_types::ResolvedPlane;
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::time::Duration;

/// JEV is an advisory semantic signal, not the navigation controller.
/// SDS and the learned perception/indoor policies keep primary authority.
pub const JEV_SDS_ADVISORY_SCALE: f32 = 0.5;

/// Domain-neutral working memory ring buffer for long-horizon JEV context (ZERO hardcoded game strings).
#[derive(Debug, Clone, Default)]
pub struct EpisodeJournal {
    pub key_items: Vec<String>,
    pub recent_events: VecDeque<String>,
    pub blocked_hints: VecDeque<(String, String)>,
    known_key_items: HashSet<String>,
    known_hms: HashSet<String>,
    last_badges: u32,
}

impl EpisodeJournal {
    pub fn push_event(&mut self, ev: String) {
        if ev.is_empty() || self.recent_events.back().is_some_and(|b| b == &ev) {
            return;
        }
        self.recent_events.push_back(ev);
        while self.recent_events.len() > 6 {
            self.recent_events.pop_front();
        }
    }

    pub fn sync_inventory_and_badges(
        &mut self,
        cur_map: &str,
        key_items: &[String],
        hms: &[String],
        badges: u32,
    ) {
        let mut uniq: Vec<String> = key_items
            .iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect();
        uniq.sort();
        uniq.dedup();
        for k in &uniq {
            if self.known_key_items.insert(k.clone()) {
                self.push_event(format!("item:{k}"));
            }
        }
        uniq.truncate(8);
        self.key_items = uniq;

        for h in hms {
            if !h.is_empty() && self.known_hms.insert(h.clone()) {
                self.push_event(format!("hm:{h}"));
            }
        }
        if badges > self.last_badges {
            self.last_badges = badges;
            self.push_event(format!("bdg:{badges}@{cur_map}"));
        }
    }

    pub fn record_blocked_hint(&mut self, dest_map: &str, raw_dlg: &str) {
        if dest_map.is_empty() {
            return;
        }
        let cleaned: String = raw_dlg
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect();
        self.blocked_hints.retain(|(m, _)| m != dest_map);
        self.blocked_hints
            .push_back((dest_map.to_string(), cleaned));
        while self.blocked_hints.len() > 3 {
            self.blocked_hints.pop_front();
        }
    }

    pub fn clear_blocked_hint(&mut self, entered_map: &str) {
        if !entered_map.is_empty() {
            self.blocked_hints.retain(|(m, _)| m != entered_map);
        }
    }

    pub fn compact_fields(&self) -> (String, String, String) {
        let ki = self.key_items.join(",");
        let hist = self
            .recent_events
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(";");
        let blk = self
            .blocked_hints
            .iter()
            .map(|(m, d)| {
                if d.is_empty() {
                    m.clone()
                } else {
                    format!("{m}:{d}")
                }
            })
            .collect::<Vec<_>>()
            .join(";");
        (ki, hist, blk)
    }
}

#[derive(Debug, Clone)]
pub struct CognitiveSubgoal {
    pub selected_option: String,
    pub goal_type: String,
    pub target_map: Option<String>,
    pub yes_no: Option<bool>,
    #[allow(dead_code)]
    pub choice_idx: Option<usize>,
    pub confidence: f32,
    pub n_options: usize,
    #[allow(dead_code)]
    pub plane: ResolvedPlane,
    /// True only for recovery events where SDS has explicitly asked for help
    /// (stall/blocked). Routine cap-change JEV decisions remain advisory.
    pub allow_macro_target: bool,
    pub expires_at_step: u64,
    pub last_d_macro: usize,
    pub last_progress_step: u64,
    pub hop_budget_steps: u64,
}

pub struct CognitiveManager {
    url: Option<String>,
    agent: ureq::Agent,
    pub calls: u64,
    pub hits_live: u64,
    pub hits_vulkan: u64,
    pub fallbacks: u64,
    last_call_step: u64,
    last_arena_wo: u32,
    pub active: Option<CognitiveSubgoal>,
}

impl CognitiveManager {
    pub fn new(url: Option<String>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .build();
        Self {
            url: url.filter(|s| !s.trim().is_empty()),
            agent,
            calls: 0,
            hits_live: 0,
            hits_vulkan: 0,
            fallbacks: 0,
            last_call_step: 0,
            last_arena_wo: 0,
            active: None,
        }
    }

    pub fn should_trigger(
        &mut self,
        step: u64,
        same_map_iters: u32,
        cap_changed_with_revisit: bool,
        arena_wo: u32,
        is_modal_with_dlg: bool,
        sds_tie: bool,
        edge_blocked_now: bool,
        steps_since_progress: u32,
    ) -> Option<&'static str> {
        let since = step.saturating_sub(self.last_call_step);
        if arena_wo < self.last_arena_wo {
            self.last_arena_wo = arena_wo;
        }
        if is_modal_with_dlg && since >= 10 {
            return Some("yes_no");
        }
        if cap_changed_with_revisit && since >= 20 {
            return Some("cap_change");
        }
        if arena_wo >= 2 && arena_wo > self.last_arena_wo && since >= 60 {
            self.last_arena_wo = arena_wo;
            return Some("arena_whiteout");
        }
        if edge_blocked_now && since >= 60 {
            return Some("blocked");
        }
        if sds_tie && same_map_iters >= 60 && since >= 120 {
            return Some("stall");
        }
        if same_map_iters >= 240 && same_map_iters % 240 == 0 && since >= 80 {
            return Some("stall");
        }
        if steps_since_progress >= 360 && since >= 200 {
            return Some("stall");
        }
        None
    }

    pub fn build_options(
        event_reason: &str,
        cur_map: &str,
        ranked_candidates: &[String],
        allow_sweep: bool,
        _arena_wo: u32,
        potions: u32,
        money: u32,
        heal_needed: bool,
    ) -> Vec<String> {
        if event_reason == "yes_no" {
            return vec!["YES".to_string(), "NO".to_string()];
        }
        if event_reason == "arena_whiteout" {
            let mut opts = vec!["GRIND_LEVEL".to_string()];
            if money >= 600 && potions < 3 {
                opts.push("SHOP_PREP".to_string());
            }
            if heal_needed {
                opts.push("HEAL_AT_CENTER".to_string());
            }
            opts.push("ADVANCE_FRONTIER".to_string());
            return opts;
        }
        if event_reason == "blocked" {
            let mut opts = Vec::new();
            if allow_sweep {
                opts.push("SWEEP_ROOM".to_string());
            }
            opts.push("ADVANCE_FRONTIER".to_string());
            for m in ranked_candidates
                .iter()
                .filter(|m| m.as_str() != cur_map && !m.is_empty())
                .take(8)
            {
                opts.push(format!("GOTO_MAP:{m}"));
            }
            if heal_needed {
                opts.push("HEAL_AT_CENTER".to_string());
            }
            return opts;
        }
        if event_reason == "stall" {
            let mut opts = Vec::new();
            if allow_sweep {
                opts.push("SWEEP_ROOM".to_string());
            }
            opts.push("ADVANCE_FRONTIER".to_string());
            // Hard mask: a full-HP/full-PP party must not offer HEAL_AT_CENTER
            // (stage_01 postmortem 20261220_0944: stall recovery exported
            // HEAL_AT_CENTER with no demand and looped back to the center).
            if heal_needed {
                opts.push("HEAL_AT_CENTER".to_string());
            }
            for m in ranked_candidates
                .iter()
                .filter(|m| m.as_str() != cur_map && !m.is_empty())
                .take(8)
            {
                opts.push(format!("GOTO_MAP:{m}"));
            }
            return opts;
        }
        let mut opts = Vec::new();
        if allow_sweep {
            opts.push("SWEEP_ROOM".to_string());
        }
        opts.push("ADVANCE_FRONTIER".to_string());
        for m in ranked_candidates
            .iter()
            .filter(|m| m.as_str() != cur_map && !m.is_empty())
            .take(8)
        {
            opts.push(format!("GOTO_MAP:{m}"));
        }
        opts
    }

    pub fn parse_option(opt: &str) -> (String, Option<String>, Option<bool>, Option<usize>) {
        if opt == "YES" {
            return ("YES_OR_NO".into(), None, Some(true), None);
        }
        if opt == "NO" {
            return ("YES_OR_NO".into(), None, Some(false), None);
        }
        if let Some(rest) = opt.strip_prefix("CHOICE_") {
            let idx = rest.split(':').next().and_then(|s| s.parse::<usize>().ok());
            return ("YES_OR_NO".into(), None, Some(true), idx);
        }
        if let Some((kind, target)) = opt.split_once(':') {
            return (kind.to_string(), Some(target.to_string()), None, None);
        }
        (opt.to_string(), None, None, None)
    }

    pub fn facts_to_tokens(facts: &Value) -> String {
        let Some(obj) = facts.as_object() else {
            return facts.to_string();
        };
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort();
        let mut parts = Vec::with_capacity(keys.len());
        for k in keys {
            let v = match &obj[k] {
                Value::String(s) => s.trim().to_string(),
                other => other.to_string(),
            };
            if k == "dlg" {
                parts.push(format!("dlg {v}"));
            } else {
                parts.push(format!("{k}={v}"));
            }
        }
        parts.join(" ")
    }

    fn set_active_subgoal(
        &mut self,
        step: u64,
        selected_option: String,
        confidence: f32,
        n_options: usize,
        discovered_maps: &HashSet<String>,
    ) {
        let (gt, mut tmap, yn, cidx) = Self::parse_option(&selected_option);
        if let Some(ref tm) = tmap {
            if !discovered_maps.contains(tm) {
                tmap = None;
            }
        }
        let ttl = if gt == "GOTO_MAP" { 600 } else { 100 };
        self.active = Some(CognitiveSubgoal {
            selected_option,
            goal_type: gt,
            target_map: tmap,
            yes_no: yn,
            choice_idx: cidx,
            confidence,
            n_options: n_options.max(2),
            plane: ResolvedPlane::Cognitive,
            allow_macro_target: false,
            expires_at_step: step + ttl,
            last_d_macro: 99,
            last_progress_step: step,
            hop_budget_steps: 220,
        });
    }

    /// Called when a milestone/capability epoch advances. A map target selected
    /// by JEV remains valid across the epoch boundary (and is often the exact
    /// objective the new epoch unlocks); clearing it on the frame the target
    /// becomes reachable made the pilot bounce at a border and lose the target.
    /// Keep GOTO_MAP, restart its hop-progress watchdog, and drop only transient
    /// advisory subgoals. YES/NO modal subgoals were already kept.
    pub fn on_milestone_epoch(&mut self, step: u64) {
        let keep = self
            .active
            .as_ref()
            .is_some_and(|sg| sg.goal_type == "YES_OR_NO" || sg.goal_type == "GOTO_MAP");
        if !keep {
            self.active = None;
            return;
        }
        if let Some(sg) = self.active.as_mut() {
            if sg.goal_type == "GOTO_MAP" {
                sg.last_d_macro = 99;
                sg.last_progress_step = step;
                sg.hop_budget_steps = 220;
            }
        }
    }

    pub fn query(
        &mut self,
        step: u64,
        task: &str,
        facts: &Value,
        options: &[String],
        discovered_maps: &HashSet<String>,
        native_jev: Option<&crate::jev_vulkan::RaonVulkanJevEngine>,
        jev_student: Option<&GpuJevStudent>,
    ) -> ResolvedPlane {
        if options.len() < 2 {
            return ResolvedPlane::RuleFallback;
        }
        self.calls += 1;
        self.last_call_step = step;

        if let Some(je) = native_jev {
            if let Ok(res) = je.score_pointer(task, facts, options, discovered_maps) {
                self.hits_live += 1;
                self.set_active_subgoal(
                    step,
                    res.selected_option,
                    res.confidence,
                    options.len(),
                    discovered_maps,
                );
                return ResolvedPlane::Cognitive;
            }
        }

        if let Some(ref base) = self.url {
            let endpoint = format!("{}/plan", base.trim_end_matches('/'));
            let disc_vec: Vec<&String> = discovered_maps.iter().collect();
            let body = json!({
                "task": task,
                "facts": facts,
                "options": options,
                "discovered_maps": disc_vec,
            });
            if let Ok(resp) = self
                .agent
                .post(&endpoint)
                .set("Content-Type", "application/json")
                .send_string(&body.to_string())
            {
                if let Ok(txt) = resp.into_string() {
                    if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                        if let Some(sel) = v["selected_option"].as_str() {
                            let conf = v["confidence"].as_f64().unwrap_or(0.5) as f32;
                            self.hits_live += 1;
                            self.set_active_subgoal(
                                step,
                                sel.to_string(),
                                conf,
                                options.len(),
                                discovered_maps,
                            );
                            return ResolvedPlane::Cognitive;
                        }
                    }
                }
            }
        }

        if let Some(js) = jev_student {
            let f_str = Self::facts_to_tokens(facts);
            if let Ok(probs) = js.score_options(&f_str, options) {
                if let Some((best_i, &conf)) =
                    probs.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))
                {
                    let sel = options[best_i].clone();
                    self.hits_vulkan += 1;
                    self.set_active_subgoal(step, sel, conf, options.len(), discovered_maps);
                    return ResolvedPlane::Cognitive;
                }
            }
        }

        self.fallbacks += 1;
        ResolvedPlane::RuleFallback
    }

    /// Convert active L3 JEV cognitive subgoal into continuous SDS row-weight biases and optional target map
    /// (with hop-progress watchdog for multi-hop `GOTO_MAP:*` subgoals).
    #[allow(clippy::too_many_arguments)]
    pub fn sds_row_bias(
        &mut self,
        step: u64,
        cur_map: &str,
        heal_urgency: f32,
        protect_sweep: bool,
        arena_maps: &HashSet<String>,
        ready_arena_now: bool,
        cur_d_macro: usize,
    ) -> ([f32; 6], Option<String>) {
        let mut expired = false;
        if let Some(ref mut sg) = self.active {
            expired = step > sg.expires_at_step
                || sg.target_map.as_deref().is_some_and(|tm| tm == cur_map);
            if !expired && sg.goal_type == "GOTO_MAP" {
                if cur_d_macro >= 99 {
                    expired = true;
                } else {
                    if cur_d_macro < sg.last_d_macro {
                        sg.last_d_macro = cur_d_macro;
                        sg.last_progress_step = step;
                        sg.hop_budget_steps = ((cur_d_macro as u64).max(1) * 180).min(600);
                    }
                    if step.saturating_sub(sg.last_progress_step) > sg.hop_budget_steps {
                        expired = true;
                    }
                }
            }
        }
        if expired {
            self.active = None;
        }
        let mut boost = [0.0f32; 6];
        let Some(ref sg) = self.active else {
            return (boost, None);
        };
        if sg.goal_type == "YES_OR_NO" {
            return (boost, None);
        }
        let uniform = 1.0 / (sg.n_options.max(2) as f32);
        let tau = (2.2 * uniform).clamp(0.28, 0.50);
        let conf_scale = ((sg.confidence - tau) / (0.85 - tau).max(0.20)).clamp(0.0, 1.0);
        if conf_scale <= 0.0 {
            return (boost, None);
        }
        let healthy_scale = (1.0 - heal_urgency.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let sweep_damp = if protect_sweep && sg.goal_type != "SWEEP_ROOM" {
            0.15
        } else {
            1.0
        };
        let eff = conf_scale * healthy_scale * sweep_damp;
        // Routine JEV decisions may only nudge SDS intent rows. A concrete map
        // target is allowed only when SDS itself is stalled/blocked and asked
        // for recovery help.
        let adv = JEV_SDS_ADVISORY_SCALE;
        let mut macro_target = None;
        match sg.goal_type.as_str() {
            "HEAL_AT_CENTER" => boost[0] += 0.35 * conf_scale * adv,
            "SHOP_PREP" => boost[1] += 0.35 * eff * adv,
            "GRIND_LEVEL" | "CHALLENGE_ARENA" => boost[2] += 0.30 * eff * adv,
            "SWEEP_ROOM" => boost[3] += 0.30 * conf_scale * healthy_scale * adv,
            "ADVANCE_FRONTIER" => boost[4] += 0.20 * eff * adv,
            "GOTO_MAP" => {
                let arena_damp = if ready_arena_now
                    && sg
                        .target_map
                        .as_ref()
                        .is_none_or(|tm| !arena_maps.contains(tm))
                {
                    0.15
                } else {
                    1.0
                };
                let gm = eff * arena_damp;
                if sg.allow_macro_target {
                    // Recovery-only: SDS is stalled/blocked, so a JEV map
                    // target may help it escape. Routine cap-change decisions
                    // stay advisory and never reach this branch.
                    boost[5] += 0.25 * gm * adv;
                    // The sweep-damp (0.15) is meant for routine advice. On a
                    // stall/blocked recovery ask it must not hide the target:
                    // stage_06 Route120 (room_pend frontier → sweep_damp 0.15,
                    // conf 0.942, hp 96%) gave gm=0.15 < 0.16 → macro_target
                    // None → d_macro=99 → SDS kept picking the Ancient Tomb
                    // warp while COG_PLAN said GOTO_MAP:FORTREECITYGYM.
                    let gm_recover = conf_scale * healthy_scale * arena_damp;
                    if gm_recover > 0.16 {
                        macro_target = sg.target_map.clone();
                    }
                } else {
                    // Keep only the semantic "advance toward the frontier"
                    // advice. The concrete map is deliberately left to SDS.
                    boost[4] += 0.20 * gm * adv;
                }
            }
            _ => {}
        }
        (boost, macro_target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_gates_normal_frames_and_fires_on_events() {
        let mut cm = CognitiveManager::new(None);
        assert_eq!(
            cm.should_trigger(50, 10, false, 0, false, false, false, 0),
            None
        );
        assert_eq!(
            cm.should_trigger(50, 100, false, 0, false, false, false, 0),
            None
        );
        assert_eq!(
            cm.should_trigger(100, 240, false, 0, false, false, false, 0),
            Some("stall")
        );
        assert_eq!(
            cm.should_trigger(50, 0, true, 0, false, false, false, 0),
            Some("cap_change")
        );
        assert_eq!(
            cm.should_trigger(80, 0, false, 2, false, false, false, 0),
            Some("arena_whiteout")
        );
        assert_eq!(
            cm.should_trigger(160, 0, false, 2, false, false, false, 0),
            None
        );
        assert_eq!(
            cm.should_trigger(200, 0, false, 3, false, false, false, 0),
            Some("arena_whiteout")
        );
        assert_eq!(
            cm.should_trigger(50, 0, false, 0, true, false, false, 0),
            Some("yes_no")
        );
        assert_eq!(
            cm.should_trigger(120, 15, false, 0, false, false, true, 0),
            Some("blocked")
        );
        assert_eq!(
            cm.should_trigger(350, 60, false, 0, false, true, false, 0),
            Some("stall")
        );
        assert_eq!(
            cm.should_trigger(200, 20, false, 0, false, false, false, 360),
            Some("stall")
        );
        assert_eq!(
            cm.should_trigger(199, 20, false, 0, false, false, false, 360),
            None
        );
    }

    #[test]
    fn unreachable_url_falls_back_gracefully_without_panicking() {
        let mut cm = CognitiveManager::new(Some("http://127.0.0.1:19999".to_string()));
        let mut disc = HashSet::new();
        disc.insert("MAP_A".to_string());
        disc.insert("MAP_B".to_string());
        let ranked = vec!["MAP_B".to_string()];
        let opts =
            CognitiveManager::build_options("cap_change", "MAP_A", &ranked, false, 0, 1, 1000, true);
        assert!(opts.iter().any(|o| o == "GOTO_MAP:MAP_B"));
        let opts_stall =
            CognitiveManager::build_options("stall", "MAP_A", &ranked, false, 0, 1, 1000, true);
        assert!(opts_stall.iter().any(|o| o == "ADVANCE_FRONTIER"));
        assert!(opts_stall.iter().any(|o| o == "HEAL_AT_CENTER"));
        assert!(opts_stall.iter().any(|o| o == "GOTO_MAP:MAP_B"));
        let plane = cm.query(
            100,
            "test",
            &json!({"ev":"cap_change"}),
            &opts,
            &disc,
            None,
            None,
        );
        assert_eq!(plane, ResolvedPlane::RuleFallback);
        assert_eq!(cm.fallbacks, 1);
    }

    #[test]
    fn cognitive_jev_confidence_produces_continuous_sds_row_bias() {
        let mut cm = CognitiveManager::new(None);
        let mut arenas = HashSet::new();
        arenas.insert("ARENA_1".to_string());
        cm.active = Some(CognitiveSubgoal {
            selected_option: "GOTO_MAP:MAP_B".to_string(),
            goal_type: "GOTO_MAP".to_string(),
            target_map: Some("MAP_B".to_string()),
            yes_no: None,
            choice_idx: None,
            confidence: 0.90,
            n_options: 2,
            plane: ResolvedPlane::Cognitive,
            allow_macro_target: false,
            expires_at_step: 200,
            last_d_macro: 1,
            last_progress_step: 100,
            hop_budget_steps: 180,
        });
        // Healthy & unobstructed -> advisory frontier bias, never a JEV map target.
        let (b_ok, t_ok) = cm.sds_row_bias(100, "MAP_A", 0.0, false, &arenas, false, 1);
        assert!(b_ok[4] > 0.05);
        assert_eq!(b_ok[5], 0.0);
        assert!(t_ok.is_none());

        // Ready unfinished arena damps non-arena GOTO_MAP advice cleanly.
        let (b_arena, t_arena) = cm.sds_row_bias(100, "MAP_A", 0.0, false, &arenas, true, 1);
        assert!(b_arena[4] < 0.02 && t_arena.is_none());

        // High protect_sweep damps non-SWEEP_ROOM GOTO_MAP advice.
        let (b_sw, t_sw) = cm.sds_row_bias(100, "MAP_A", 0.0, true, &arenas, false, 1);
        assert!(b_sw[4] < 0.02 && t_sw.is_none());

        // High heal_urgency suppresses exploration advice smoothly to zero.
        let (b_heal, t_heal) = cm.sds_row_bias(100, "MAP_A", 0.95, false, &arenas, false, 1);
        assert!(b_heal[4] < 0.02 && t_heal.is_none());

        // Low confidence (<= uniform) produces zero bias without a hard switch.
        cm.active.as_mut().unwrap().confidence = 0.45;
        let (b_low, t_low) = cm.sds_row_bias(100, "MAP_A", 0.0, false, &arenas, false, 1);
        assert_eq!(b_low, [0.0; 6]);
        assert!(t_low.is_none());
    }

    #[test]
    fn episode_journal_caps_rings_dedups_and_clears_blocked_hint() {
        let mut j = EpisodeJournal::default();
        for i in 0..8 {
            j.push_event(format!("ev{i}"));
        }
        j.push_event("ev7".to_string()); // dedup tail
        assert_eq!(j.recent_events.len(), 6);
        assert_eq!(j.recent_events.front().map(String::as_str), Some("ev2"));

        j.record_blocked_hint("ROUTE104", "  Hello   there\n  trainers  ");
        j.record_blocked_hint("ROUTE102", "Sketching footprints");
        j.record_blocked_hint("FORTREE", "Unseeable");
        j.record_blocked_hint("MOSSDEEP", "Locked");
        assert_eq!(j.blocked_hints.len(), 3);
        assert_eq!(j.blocked_hints[0].0, "ROUTE102");
        j.clear_blocked_hint("FORTREE");
        assert_eq!(j.blocked_hints.len(), 2);

        j.sync_inventory_and_badges("RUSTBORO", &["DEVONGOODS".into()], &["HM01".into()], 1);
        let (ki, hist, blk) = j.compact_fields();
        assert_eq!(ki, "DEVONGOODS");
        assert!(
            hist.contains("item:DEVONGOODS")
                && hist.contains("hm:HM01")
                && hist.contains("bdg:1@RUSTBORO")
        );
        assert!(blk.contains("ROUTE102:Sketching footprints"));
    }

    #[test]
    fn blocked_event_triggers_and_emits_goto_map_options() {
        let mut cm = CognitiveManager::new(None);
        assert_eq!(
            cm.should_trigger(120, 20, false, 0, false, false, true, 0),
            Some("blocked")
        );
        let ranked = vec!["PETALBURGCITYGYM".into(), "ROUTE102".into()];
        let opts =
            CognitiveManager::build_options("blocked", "PETALBURGCITY", &ranked, false, 0, 1, 1000, true);
        assert!(opts.iter().any(|o| o == "ADVANCE_FRONTIER"));
        assert!(opts.iter().any(|o| o == "GOTO_MAP:PETALBURGCITYGYM"));
        assert!(opts.iter().any(|o| o == "HEAL_AT_CENTER"));
        assert!(!opts.iter().any(|o| o == "SWEEP_ROOM"));
        let opts_sweep =
            CognitiveManager::build_options("stall", "PETALBURGCITY", &ranked, true, 0, 1, 1000, true);
        assert!(opts_sweep.iter().any(|o| o == "SWEEP_ROOM"));
    }

    #[test]
    fn full_hp_stall_options_hard_mask_heal_at_center() {
        let ranked = vec!["MAP_B".to_string()];
        let opts = CognitiveManager::build_options("stall", "MAP_A", &ranked, false, 0, 3, 1000, false);
        assert!(!opts.iter().any(|o| o == "HEAL_AT_CENTER"));
        assert!(opts.iter().any(|o| o == "ADVANCE_FRONTIER"));
        let opts_need =
            CognitiveManager::build_options("stall", "MAP_A", &ranked, false, 0, 3, 1000, true);
        assert!(opts_need.iter().any(|o| o == "HEAL_AT_CENTER"));
    }

    #[test]
    fn goto_map_hop_watchdog_extends_on_progress_and_expires_on_stall_or_unreachable() {
        let mut cm = CognitiveManager::new(None);
        let arenas = HashSet::new();
        let mut disc = HashSet::new();
        disc.insert("MAP_A".into());
        disc.insert("MAP_B".into());
        disc.insert("MAP_C".into());
        cm.set_active_subgoal(100, "GOTO_MAP:MAP_C".into(), 0.90, 4, &disc);

        // Initial hop d=2 -> budget = 360 steps. The map target remains advisory
        // only; the concrete destination is never exported to SDS.
        let (b1, t1) = cm.sds_row_bias(110, "MAP_A", 0.0, false, &arenas, false, 2);
        assert!(b1[4] > 0.0 && t1.is_none() && cm.active.is_some());
        // Progress to d=1 at step 350 -> resets budget (+180 -> until step 530!)
        let (b2, t2) = cm.sds_row_bias(350, "MAP_B", 0.0, false, &arenas, false, 1);
        assert!(b2[4] > 0.0 && t2.is_none() && cm.active.is_some());
        let (b3, t3) = cm.sds_row_bias(500, "MAP_B", 0.0, false, &arenas, false, 1);
        assert!(b3[4] > 0.0 && t3.is_none() && cm.active.is_some());

        // Stall past hop budget (531 > 350 + 180) -> expires cleanly
        let (b_exp, t_exp) = cm.sds_row_bias(535, "MAP_B", 0.0, false, &arenas, false, 1);
        assert_eq!(b_exp, [0.0; 6]);
        assert!(t_exp.is_none());
        assert!(cm.active.is_none());

        // Unreachable target (d=99) expires immediately
        cm.set_active_subgoal(600, "GOTO_MAP:MAP_C".into(), 0.90, 4, &disc);
        let (b_unreach, t_unreach) = cm.sds_row_bias(610, "MAP_A", 0.0, false, &arenas, false, 99);
        assert_eq!(b_unreach, [0.0; 6]);
        assert!(t_unreach.is_none());
        assert!(cm.active.is_none());
    }

    #[test]
    fn multi_option_confidence_scales_smoothly_above_uniform() {
        let mut cm = CognitiveManager::new(None);
        let arenas = HashSet::new();
        let mut disc = HashSet::new();
        disc.insert("MAP_A".into());
        disc.insert("MAP_B".into());
        // With 9 options (uniform=0.111, tau=0.28), conf=0.40 carries a small
        // advisory frontier signal but never a concrete map target.
        cm.set_active_subgoal(100, "GOTO_MAP:MAP_B".into(), 0.40, 9, &disc);
        let (b_sig, t_sig) = cm.sds_row_bias(110, "MAP_A", 0.0, false, &arenas, false, 1);
        assert!(
            b_sig[4] > 0.0,
            "expected advisory Row 4 bias, got {:?}",
            b_sig
        );
        assert_eq!(b_sig[5], 0.0);
        assert!(t_sig.is_none());

        // Near-uniform confidence (0.15 < tau=0.28) produces zero bias
        cm.set_active_subgoal(200, "GOTO_MAP:MAP_B".into(), 0.15, 9, &disc);
        let (b_low, t_low) = cm.sds_row_bias(210, "MAP_A", 0.0, false, &arenas, false, 1);
        assert_eq!(b_low, [0.0; 6]);
        assert!(t_low.is_none());
    }

    #[test]
    fn jev_goto_map_is_advisory_and_never_exports_a_macro_target() {
        let mut cm = CognitiveManager::new(None);
        let arenas = HashSet::new();
        let mut disc = HashSet::new();
        disc.insert("MAP_B".into());
        cm.set_active_subgoal(10, "GOTO_MAP:MAP_B".into(), 0.95, 4, &disc);
        let (boost, target) = cm.sds_row_bias(20, "MAP_A", 0.0, false, &arenas, false, 1);
        assert!(boost[4] > 0.0, "frontier advice should remain available");
        assert_eq!(boost[5], 0.0);
        assert!(target.is_none(), "JEV must not choose the SDS map target");

        // Recovery events may explicitly allow a map target to break a stall.
        cm.active.as_mut().unwrap().allow_macro_target = true;
        let (boost_rec, target_rec) = cm.sds_row_bias(30, "MAP_A", 0.0, false, &arenas, false, 1);
        assert!(boost_rec[5] > 0.0);
        assert_eq!(target_rec.as_deref(), Some("MAP_B"));
    }

    #[test]
    fn milestone_epoch_keeps_goto_map_target_and_restarts_hop_watchdog() {
        let mut cm = CognitiveManager::new(None);
        let arenas = HashSet::new();
        let mut disc = HashSet::new();
        disc.insert("MAP_C".into());
        cm.set_active_subgoal(100, "GOTO_MAP:MAP_C".into(), 0.95, 3, &disc);
        cm.active.as_mut().unwrap().allow_macro_target = true;
        let (_, target) = cm.sds_row_bias(110, "MAP_A", 0.0, false, &arenas, false, 3);
        assert_eq!(target.as_deref(), Some("MAP_C"));

        cm.on_milestone_epoch(200);
        let sg = cm.active.as_ref().expect("GOTO_MAP target must survive epoch advance");
        assert_eq!(sg.target_map.as_deref(), Some("MAP_C"));
        assert_eq!(sg.last_d_macro, 99);
        assert_eq!(sg.last_progress_step, 200);
        assert_eq!(sg.hop_budget_steps, 220);
        // The target is still exported after the epoch boundary.
        let (boost, target) = cm.sds_row_bias(210, "MAP_A", 0.0, false, &arenas, false, 1);
        assert!(boost[5] > 0.0);
        assert_eq!(target.as_deref(), Some("MAP_C"));

        // Transient advisory subgoals are dropped; modal YES/NO is kept.
        cm.set_active_subgoal(220, "SWEEP_ROOM".into(), 0.95, 3, &disc);
        cm.on_milestone_epoch(230);
        assert!(cm.active.is_none());
        cm.set_active_subgoal(240, "YES".into(), 0.95, 2, &disc);
        cm.on_milestone_epoch(250);
        assert!(cm.active.is_some());
    }
}
