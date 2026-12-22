//! Notified -> Armed -> Executed state machine with candidate cycling and strict plan binding.

use pp_nms::{classify_margin, DECISIVE_MARGIN};
use pp_types::{ActionSlotPlan, Polarity, TieKind};
use serde::{Deserialize, Serialize};

pub const HOLD_CYCLE_MS: i64 = 350;
pub const ARMED_TTL_MS: i64 = 20_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HoldReason {
    NoCandidate,
    NonFinite,
    SurfaceMismatch,
    Expired,
    PlanHashMismatch,
    GenerationStale,
    SafetyViolation(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FsmState {
    Notified,
    Armed {
        polarity: Polarity,
        armed_at_ms: i64,
    },
    Executed,
    Held(HoldReason),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TapOutcome {
    Armed(ActionSlotPlan),
    Execute(ActionSlotPlan),
    Held(HoldReason),
}

#[derive(Debug, Clone, Copy)]
pub struct TapCtx {
    pub now_ms: i64,
    pub surface_sig: u64,
    pub generation: u64,
    pub fast_exit_enabled: bool,
}

fn idx(p: Polarity) -> usize {
    match p {
        Polarity::Battle => 0,
        Polarity::Move => 1,
    }
}

#[derive(Debug)]
pub struct DualButtonFsm {
    pub state: FsmState,
    candidates: [Vec<ActionSlotPlan>; 2],
    cycle: [usize; 2],
    armed: Option<ActionSlotPlan>,
}

impl Default for DualButtonFsm {
    fn default() -> Self {
        DualButtonFsm {
            state: FsmState::Notified,
            candidates: [vec![], vec![]],
            cycle: [0, 0],
            armed: None,
        }
    }
}

impl DualButtonFsm {
    pub fn new() -> Self {
        Self::default()
    }

    /// Notified: refresh the Top-N (<= 3) plans of a button. Resets cycling and disarms.
    pub fn set_candidates(&mut self, p: Polarity, mut plans: Vec<ActionSlotPlan>) {
        plans.truncate(3);
        self.candidates[idx(p)] = plans;
        self.cycle[idx(p)] = 0;
        self.disarm();
    }

    pub fn current(&self, p: Polarity) -> Option<&ActionSlotPlan> {
        self.candidates[idx(p)].get(self.cycle[idx(p)])
    }

    fn disarm(&mut self) {
        self.armed = None;
        if matches!(self.state, FsmState::Armed { .. }) {
            self.state = FsmState::Notified;
        }
    }

    /// F12 / emergency: drop everything armed.
    pub fn emergency_stop(&mut self) {
        self.armed = None;
        self.state = FsmState::Notified;
    }

    /// Button held >= 350 ms: cycle Top-2 -> Top-3 -> Top-1, disarming any armed plan.
    pub fn hold(&mut self, p: Polarity, held_ms: i64) -> Option<&ActionSlotPlan> {
        if held_ms < HOLD_CYCLE_MS || self.candidates[idx(p)].is_empty() {
            return self.current(p);
        }
        let n = self.candidates[idx(p)].len();
        self.cycle[idx(p)] = (self.cycle[idx(p)] + 1) % n;
        self.disarm();
        self.current(p)
    }

    fn fast_exit_ok(plan: &ActionSlotPlan) -> bool {
        classify_margin(plan.margin_over_runner_up) == TieKind::Decisive && !plan.commit_guard
    }

    pub fn tap(&mut self, p: Polarity, ctx: TapCtx) -> TapOutcome {
        let Some(plan) = self.current(p).cloned() else {
            self.state = FsmState::Held(HoldReason::NoCandidate);
            return TapOutcome::Held(HoldReason::NoCandidate);
        };
        if plan.validate_finite().is_err() {
            return self.hold_with(HoldReason::NonFinite);
        }
        // second tap on the armed plan -> verify binding then execute
        if let (
            FsmState::Armed {
                polarity,
                armed_at_ms,
            },
            Some(armed),
        ) = (&self.state, &self.armed)
        {
            if *polarity == p && armed.plan_hash == plan.plan_hash {
                let (armed, armed_at) = (armed.clone(), *armed_at_ms);
                if let Some(reason) = Self::verify(&armed, ctx, Some(armed_at)) {
                    self.armed = None;
                    return self.hold_with(reason);
                }
                self.armed = None;
                self.state = FsmState::Executed;
                return TapOutcome::Execute(armed);
            }
        }
        // first tap: fast exit or arm
        if ctx.fast_exit_enabled && Self::fast_exit_ok(&plan) {
            if let Some(reason) = Self::verify(&plan, ctx, None) {
                return self.hold_with(reason);
            }
            self.state = FsmState::Executed;
            return TapOutcome::Execute(plan);
        }
        if let Some(reason) = Self::verify(&plan, ctx, None) {
            return self.hold_with(reason);
        }
        self.armed = Some(plan.clone());
        self.state = FsmState::Armed {
            polarity: p,
            armed_at_ms: ctx.now_ms,
        };
        TapOutcome::Armed(plan)
    }

    fn hold_with(&mut self, r: HoldReason) -> TapOutcome {
        self.state = FsmState::Held(r.clone());
        TapOutcome::Held(r)
    }

    fn verify(plan: &ActionSlotPlan, ctx: TapCtx, armed_at: Option<i64>) -> Option<HoldReason> {
        if plan.action_generation != ctx.generation {
            return Some(HoldReason::GenerationStale);
        }
        if plan.expected_surface_sig != ctx.surface_sig {
            return Some(HoldReason::SurfaceMismatch);
        }
        if ctx.now_ms > plan.expires_at_ms
            || armed_at.map_or(false, |a| ctx.now_ms - a > ARMED_TTL_MS)
        {
            return Some(HoldReason::Expired);
        }
        if plan.compute_hash() != plan.plan_hash {
            return Some(HoldReason::PlanHashMismatch);
        }
        None
    }

    /// Return from Executed / Held to the idle display state (after post-verification).
    pub fn reset(&mut self) {
        self.armed = None;
        self.state = FsmState::Notified;
    }
}

pub fn is_decisive(margin: f32) -> bool {
    margin >= DECISIVE_MARGIN
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use pp_types::{Button, Rect, ResolvedPlane};

    pub fn plan(id: u32, label: &str, margin: f32, commit: bool) -> ActionSlotPlan {
        ActionSlotPlan {
            button: Polarity::Battle,
            target_badge_num: Some(1),
            target_rect: Rect::new(0.1, 0.1, 0.2, 0.1),
            prototype_key_hash: 1,
            candidate_id: id,
            label: label.into(),
            net_score: 0.8,
            margin_over_runner_up: margin,
            require_pre_scroll: false,
            commit_guard: commit,
            resolved_plane: ResolvedPlane::Reflex,
            frame_seq: 5,
            expected_surface_sig: 42,
            plan_hash: 0,
            expires_at_ms: 100_000,
            action_generation: 1,
            macro_buttons: vec![Button::A],
        }
        .seal()
    }

    fn ctx(now: i64, fast: bool) -> TapCtx {
        TapCtx {
            now_ms: now,
            surface_sig: 42,
            generation: 1,
            fast_exit_enabled: fast,
        }
    }

    #[test]
    fn two_taps_arm_then_execute() {
        let mut f = DualButtonFsm::new();
        f.set_candidates(Polarity::Battle, vec![plan(1, "FIGHT", 0.05, false)]);
        assert!(matches!(
            f.tap(Polarity::Battle, ctx(0, false)),
            TapOutcome::Armed(_)
        ));
        assert!(matches!(f.state, FsmState::Armed { .. }));
        assert!(matches!(
            f.tap(Polarity::Battle, ctx(100, false)),
            TapOutcome::Execute(_)
        ));
        assert_eq!(f.state, FsmState::Executed);
    }

    #[test]
    fn fast_exit_only_for_decisive_without_commit_guard() {
        let mut f = DualButtonFsm::new();
        f.set_candidates(Polarity::Battle, vec![plan(1, "FIGHT", 0.5, false)]);
        assert!(matches!(
            f.tap(Polarity::Battle, ctx(0, true)),
            TapOutcome::Execute(_)
        ));
        f.reset();
        f.set_candidates(Polarity::Battle, vec![plan(2, "MASTER BALL", 0.5, true)]);
        assert!(
            matches!(f.tap(Polarity::Battle, ctx(0, true)), TapOutcome::Armed(_)),
            "commit_guard disables fast exit"
        );
        f.reset();
        f.set_candidates(Polarity::Battle, vec![plan(3, "close", 0.05, false)]);
        assert!(matches!(
            f.tap(Polarity::Battle, ctx(0, true)),
            TapOutcome::Armed(_)
        ));
    }

    #[test]
    fn surface_change_expiry_generation_and_hash_hold() {
        let mut f = DualButtonFsm::new();
        f.set_candidates(Polarity::Battle, vec![plan(1, "A", 0.05, false)]);
        f.tap(Polarity::Battle, ctx(0, false));
        let mut c = ctx(10, false);
        c.surface_sig = 7;
        assert_eq!(
            f.tap(Polarity::Battle, c),
            TapOutcome::Held(HoldReason::SurfaceMismatch)
        );
        // fresh arm then expire
        f.reset();
        f.tap(Polarity::Battle, ctx(0, false));
        assert_eq!(
            f.tap(Polarity::Battle, ctx(ARMED_TTL_MS + 1, false)),
            TapOutcome::Held(HoldReason::Expired)
        );
        // generation
        f.reset();
        let mut c2 = ctx(0, false);
        c2.generation = 9;
        assert_eq!(
            f.tap(Polarity::Battle, c2),
            TapOutcome::Held(HoldReason::GenerationStale)
        );
        // tampered plan
        let mut bad = plan(1, "A", 0.05, false);
        bad.label = "TAMPERED".into();
        let mut g = DualButtonFsm::new();
        g.set_candidates(Polarity::Battle, vec![bad]);
        assert_eq!(
            g.tap(Polarity::Battle, ctx(0, false)),
            TapOutcome::Held(HoldReason::PlanHashMismatch)
        );
    }

    #[test]
    fn hold_cycles_top3_and_disarms_and_f12_clears() {
        let mut f = DualButtonFsm::new();
        f.set_candidates(
            Polarity::Move,
            vec![
                plan(1, "a", 0.1, false),
                plan(2, "b", 0.1, false),
                plan(3, "c", 0.1, false),
                plan(4, "d", 0.1, false),
            ],
        );
        assert_eq!(f.current(Polarity::Move).unwrap().candidate_id, 1);
        assert_eq!(f.hold(Polarity::Move, 349).unwrap().candidate_id, 1);
        assert_eq!(f.hold(Polarity::Move, 350).unwrap().candidate_id, 2);
        assert_eq!(f.hold(Polarity::Move, 400).unwrap().candidate_id, 3);
        assert_eq!(
            f.hold(Polarity::Move, 400).unwrap().candidate_id,
            1,
            "only Top-3 exist"
        );
        f.tap(Polarity::Move, ctx(0, false));
        assert!(matches!(f.state, FsmState::Armed { .. }));
        f.emergency_stop();
        assert_eq!(f.state, FsmState::Notified);
        let mut e = DualButtonFsm::new();
        assert_eq!(
            e.tap(Polarity::Battle, ctx(0, false)),
            TapOutcome::Held(HoldReason::NoCandidate)
        );
    }

    #[test]
    fn nan_plan_is_never_armed() {
        let mut p = plan(1, "x", 0.1, false);
        p.net_score = f32::NAN;
        let mut f = DualButtonFsm::new();
        f.set_candidates(Polarity::Battle, vec![p]);
        assert_eq!(
            f.tap(Polarity::Battle, ctx(0, false)),
            TapOutcome::Held(HoldReason::NonFinite)
        );
    }
}
