//! Event-driven Tier 3 JEV Cognitive Planner client (zero hardcoded map/quest strings).
//!
//! Combines:
//!   - Tier 3B: Live 0-Generation `KRAFTON/Raon-1-nano` + `RaonJevHead` (`tools/cognitive_planner.py`)
//!   - Tier 3A: Instant `< 0.5ms` RX 6600 Vulkan `GpuJevStudent` fallback

use pp_model::GpuJevStudent;
use pp_types::ResolvedPlane;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct CognitiveSubgoal {
    pub selected_option: String,
    pub goal_type: String,
    pub target_map: Option<String>,
    pub yes_no: Option<bool>,
    #[allow(dead_code)]
    pub choice_idx: Option<usize>,
    pub confidence: f32,
    #[allow(dead_code)]
    pub plane: ResolvedPlane,
    pub expires_at_step: u64,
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
            .timeout(Duration::from_secs(12))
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
        if sds_tie && same_map_iters >= 60 && since >= 120 {
            return Some("stall");
        }
        if same_map_iters >= 240 && same_map_iters % 240 == 0 && since >= 80 {
            return Some("stall");
        }
        None
    }

    pub fn build_options(
        event_reason: &str,
        cur_map: &str,
        ranked_candidates: &[String],
        room_pend: &str,
        _arena_wo: u32,
        potions: u32,
        money: u32,
    ) -> Vec<String> {
        if event_reason == "yes_no" {
            return vec!["YES".to_string(), "NO".to_string()];
        }
        if event_reason == "arena_whiteout" {
            let mut opts = vec!["GRIND_LEVEL".to_string()];
            if money >= 600 && potions < 3 {
                opts.push("SHOP_PREP".to_string());
            }
            opts.push("HEAL_AT_CENTER".to_string());
            opts.push("ADVANCE_FRONTIER".to_string());
            return opts;
        }
        if event_reason == "stall" {
            let mut opts = Vec::new();
            if room_pend != "none" {
                opts.push("SWEEP_ROOM".to_string());
            }
            opts.push("ADVANCE_FRONTIER".to_string());
            opts.push("HEAL_AT_CENTER".to_string());
            return opts;
        }
        let mut opts = Vec::new();
        if room_pend != "none" {
            opts.push("SWEEP_ROOM".to_string());
        }
        opts.push("ADVANCE_FRONTIER".to_string());
        for m in ranked_candidates
            .iter()
            .filter(|m| m.as_str() != cur_map && !m.is_empty())
            .take(4)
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
                let (gt, mut tmap, yn, cidx) = Self::parse_option(&res.selected_option);
                if let Some(ref tm) = tmap {
                    if !discovered_maps.contains(tm) {
                        tmap = None;
                    }
                }
                self.hits_live += 1;
                self.active = Some(CognitiveSubgoal {
                    selected_option: res.selected_option,
                    goal_type: gt,
                    target_map: tmap,
                    yes_no: yn,
                    choice_idx: cidx,
                    confidence: res.confidence,
                    plane: ResolvedPlane::Cognitive,
                    expires_at_step: step + 100,
                });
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
                            let (gt, mut tmap, yn, cidx) = Self::parse_option(sel);
                            if let Some(ref tm) = tmap {
                                if !discovered_maps.contains(tm) {
                                    tmap = None;
                                }
                            }
                            self.hits_live += 1;
                            self.active = Some(CognitiveSubgoal {
                                selected_option: sel.to_string(),
                                goal_type: gt,
                                target_map: tmap,
                                yes_no: yn,
                                choice_idx: cidx,
                                confidence: conf,
                                plane: ResolvedPlane::Cognitive,
                                expires_at_step: step + 100,
                            });
                            return ResolvedPlane::Cognitive;
                        }
                    }
                }
            }
        }

        if let Some(js) = jev_student {
            let f_str = Self::facts_to_tokens(facts);
            if let Ok(probs) = js.score_options(&f_str, options) {
                if let Some((best_i, &conf)) = probs
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                {
                    let sel = &options[best_i];
                    let (gt, mut tmap, yn, cidx) = Self::parse_option(sel);
                    if let Some(ref tm) = tmap {
                        if !discovered_maps.contains(tm) {
                            tmap = None;
                        }
                    }
                    self.hits_vulkan += 1;
                    self.active = Some(CognitiveSubgoal {
                        selected_option: sel.clone(),
                        goal_type: gt,
                        target_map: tmap,
                        yes_no: yn,
                        choice_idx: cidx,
                        confidence: conf,
                        plane: ResolvedPlane::Cognitive,
                        expires_at_step: step + 100,
                    });
                    return ResolvedPlane::Cognitive;
                }
            }
        }

        self.fallbacks += 1;
        ResolvedPlane::RuleFallback
    }

    /// Convert active L3 JEV cognitive subgoal into continuous SDS row-weight biases and optional target map
    /// (replaces binary `MacroMode` overrides).
    pub fn sds_row_bias(
        &mut self,
        step: u64,
        cur_map: &str,
        heal_urgency: f32,
        protect_sweep: bool,
        arena_maps: &HashSet<String>,
        ready_arena_now: bool,
    ) -> ([f32; 6], Option<String>) {
        let expired = self.active.as_ref().is_some_and(|sg| {
            step > sg.expires_at_step
                || sg.target_map.as_deref().is_some_and(|tm| tm == cur_map)
        });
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
        let conf_scale = ((sg.confidence - 0.50) / 0.40).clamp(0.0, 1.0);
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
        let mut macro_target = None;
        match sg.goal_type.as_str() {
            "HEAL_AT_CENTER" => boost[0] += 0.35 * conf_scale,
            "SHOP_PREP" => boost[1] += 0.35 * eff,
            "GRIND_LEVEL" | "CHALLENGE_ARENA" => boost[2] += 0.30 * eff,
            "SWEEP_ROOM" => boost[3] += 0.30 * conf_scale * healthy_scale,
            "ADVANCE_FRONTIER" => boost[4] += 0.20 * eff,
            "GOTO_MAP" => {
                let arena_damp = if ready_arena_now
                    && sg.target_map.as_ref().is_none_or(|tm| !arena_maps.contains(tm))
                {
                    0.15
                } else {
                    1.0
                };
                let gm = eff * arena_damp;
                boost[5] += 0.25 * gm;
                if gm >= 0.15 {
                    macro_target = sg.target_map.clone();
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
        assert_eq!(cm.should_trigger(50, 10, false, 0, false, false), None);
        assert_eq!(cm.should_trigger(50, 100, false, 0, false, false), None);
        assert_eq!(cm.should_trigger(100, 240, false, 0, false, false), Some("stall"));
        assert_eq!(cm.should_trigger(50, 0, true, 0, false, false), Some("cap_change"));
        assert_eq!(cm.should_trigger(80, 0, false, 2, false, false), Some("arena_whiteout"));
        assert_eq!(cm.should_trigger(160, 0, false, 2, false, false), None);
        assert_eq!(cm.should_trigger(200, 0, false, 3, false, false), Some("arena_whiteout"));
        assert_eq!(cm.should_trigger(50, 0, false, 0, true, false), Some("yes_no"));
        assert_eq!(cm.should_trigger(350, 60, false, 0, false, true), Some("stall"));
    }

    #[test]
    fn unreachable_url_falls_back_gracefully_without_panicking() {
        let mut cm = CognitiveManager::new(Some("http://127.0.0.1:19999".to_string()));
        let mut disc = HashSet::new();
        disc.insert("MAP_A".to_string());
        disc.insert("MAP_B".to_string());
        let ranked = vec!["MAP_B".to_string()];
        let opts = CognitiveManager::build_options("cap_change", "MAP_A", &ranked, "none", 0, 1, 1000);
        assert!(opts.iter().any(|o| o == "GOTO_MAP:MAP_B"));
        let opts_stall = CognitiveManager::build_options("stall", "MAP_A", &ranked, "none", 0, 1, 1000);
        assert!(!opts_stall.iter().any(|o| o.starts_with("GOTO_MAP:")));
        let plane = cm.query(100, "test", &json!({"ev":"cap_change"}), &opts, &disc, None, None);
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
            plane: ResolvedPlane::Cognitive,
            expires_at_step: 200,
        });
        // Healthy & unobstructed -> full Row 5 boost + macro target
        let (b_ok, t_ok) = cm.sds_row_bias(100, "MAP_A", 0.0, false, &arenas, false);
        assert!(b_ok[5] > 0.20);
        assert_eq!(t_ok.as_deref(), Some("MAP_B"));

        // Ready unfinished arena damps non-arena GOTO_MAP bias cleanly
        let (b_arena, t_arena) = cm.sds_row_bias(100, "MAP_A", 0.0, false, &arenas, true);
        assert!(b_arena[5] < 0.05 && t_arena.is_none());

        // High protect_sweep damps non-SWEEP_ROOM GOTO_MAP bias
        let (b_sw, t_sw) = cm.sds_row_bias(100, "MAP_A", 0.0, true, &arenas, false);
        assert!(b_sw[5] < 0.05 && t_sw.is_none());

        // High heal_urgency suppresses exploration macro bias smoothly to zero
        let (b_heal, t_heal) = cm.sds_row_bias(100, "MAP_A", 0.95, false, &arenas, false);
        assert!(b_heal[5] < 0.02 && t_heal.is_none());

        // Low confidence (<= 0.50) produces zero bias without hard mode switch
        cm.active.as_mut().unwrap().confidence = 0.45;
        let (b_low, t_low) = cm.sds_row_bias(100, "MAP_A", 0.0, false, &arenas, false);
        assert_eq!(b_low, [0.0; 6]);
        assert!(t_low.is_none());
    }
}
