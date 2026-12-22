use crate::screen::{BattleContext, ScreenKind, SplitKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Per-frame trace record (PRD 15.1). Enough to replay decisions with no network / emulator.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TraceRecord {
    pub run_id: String,
    pub scenario_id: String,
    pub split: Option<SplitKind>,
    pub seed: u64,
    pub frame_seq: u64,
    pub timestamp_ms: i64,
    pub screen_kind: Option<ScreenKind>,
    pub battle_context: Option<BattleContext>,
    pub raw_frame_ref: String,
    pub surface_sig: u64,
    pub nms_mode: String,
    pub survivors: Vec<String>,
    pub battle_top3: Vec<(String, f32)>,
    pub move_top3: Vec<(String, f32)>,
    pub selected_plan: Option<Value>,
    pub resolved_plane: String,
    pub fallback_reason: Option<String>,
    pub action_generation: u64,
    pub micro_steps: Vec<String>,
    pub pre_frame_ref: String,
    pub post_frame_ref: String,
    pub post_pick_exit: Option<String>,
    pub latency_us: u64,
    pub error: Option<String>,
}

/// `gate-report/1` (PRD 15.2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateReport {
    pub schema: String,
    pub run_id: String,
    pub git_commit: String,
    pub artifact_hashes: BTreeMap<String, String>,
    pub split: SplitKind,
    pub seed: u64,
    pub gate: String,
    pub scenario: String,
    pub passed: bool,
    pub metrics: BTreeMap<String, f64>,
    pub thresholds: BTreeMap<String, String>,
    pub notes: Vec<String>,
    pub fallback_count: u32,
    pub artifacts: Vec<String>,
    pub started_at: String,
    pub finished_at: String,
}

impl GateReport {
    pub fn new(gate: &str, scenario: &str, split: SplitKind, seed: u64) -> GateReport {
        GateReport {
            schema: "gate-report/1".into(),
            run_id: String::new(),
            git_commit: String::new(),
            artifact_hashes: BTreeMap::new(),
            split,
            seed,
            gate: gate.into(),
            scenario: scenario.into(),
            passed: false,
            metrics: BTreeMap::new(),
            thresholds: BTreeMap::new(),
            notes: vec![],
            fallback_count: 0,
            artifacts: vec![],
            started_at: String::new(),
            finished_at: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn button_parse_is_strict_and_red_has_no_shoulders() {
        assert_eq!(Button::parse_strict("up").unwrap(), Button::Up);
        assert!(Button::parse_strict("jump").is_err());
        assert!(Button::L.check_for(GameTitle::Red).is_err());
        assert!(Button::L.check_for(GameTitle::Emerald).is_ok());
    }

    #[test]
    fn integer_metatile_geometry() {
        let r = CoordTransform::new(CoordMode::RedIntegerMetatile);
        assert_eq!(
            (r.cols * r.cell_px, r.rows * r.cell_px),
            (r.model_w, r.model_h)
        );
        assert_eq!(r.scale_x(), 1.75);
        let e = CoordTransform::new(CoordMode::EmeraldIntegerMetatile);
        assert_eq!(
            (e.cols * e.cell_px, e.rows * e.cell_px),
            (e.model_w, e.model_h)
        );
        assert_eq!(e.ego, Some((7, 4)));
        // round trip
        let (mx, my) = e.src_to_model(120.0, 80.0);
        let (sx, sy) = e.model_to_src(mx, my);
        assert!((sx - 120.0).abs() < 1e-4 && (sy - 80.0).abs() < 1e-4);
    }

    #[test]
    fn web_padding_is_masked() {
        let w = CoordTransform::new(CoordMode::WebShowdown640x360Padded);
        assert!(w.is_padding_row(360.0) && !w.is_padding_row(359.0));
        assert_eq!(w.cell_of(10.0, 370.0), None);
        assert_eq!(w.cell_of(10.0, 10.0), Some((0, 0)));
        assert_eq!(w.rows * w.cell_px, 384);
    }

    #[test]
    fn plan_nan_is_rejected_and_hash_is_stable() {
        let p = ActionSlotPlan {
            button: Polarity::Battle,
            target_badge_num: Some(1),
            target_rect: Rect::new(0.1, 0.1, 0.2, 0.2),
            prototype_key_hash: 7,
            candidate_id: 3,
            label: "FIGHT".into(),
            net_score: 0.5,
            margin_over_runner_up: 0.2,
            require_pre_scroll: false,
            commit_guard: false,
            resolved_plane: ResolvedPlane::Reflex,
            frame_seq: 10,
            expected_surface_sig: 99,
            plan_hash: 0,
            expires_at_ms: 1000,
            action_generation: 1,
            macro_buttons: vec![Button::A],
        }
        .seal();
        assert_eq!(p.plan_hash, p.compute_hash());
        let mut bad = p.clone();
        bad.net_score = f32::NAN;
        assert!(bad.validate_finite().is_err());
    }

    #[test]
    fn rect_math() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 0.0, 10.0, 10.0);
        assert!((a.iou(&b) - 1.0 / 3.0).abs() < 1e-5);
        let vp = Rect::new(0.0, 0.0, 10.0, 5.0);
        assert!((a.visible_ratio(&vp) - 0.5).abs() < 1e-6);
    }
}
