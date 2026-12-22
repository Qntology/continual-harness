//! Domain-neutral situation routing for SDS partial-matrix isolation.
//!
//! The router is the first stage of the SDS decision: it reads only observable
//! state flags and local map topology and selects one of six isolation
//! topologies (T0..T5, see `HARNESS_ISOLATION_CONTRACT.md`). It never reads a
//! stage number, map name, city name, NPC name, quest name, or coordinate
//! literal. The topology decides which SDS rows may participate in
//! `double_center_with_none` (partial matrix) so a change for one topology
//! cannot move another topology's column means.

/// Six isolation topologies. T0/T1 bypass SDS entirely (deterministic guards);
/// T2..T5 select a partial SDS matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavTopology {
    /// T0: battle, real RAM dialog, map-transition settle. Deterministic only.
    GuardFirst,
    /// T1: visual UI without RAM dialog text. Noise-band gate, no A/B spam.
    VisualGate,
    /// T2: outdoor / overworld / general connected area.
    CourseFirst,
    /// T3: indoor multi-floor warps, gym switches, patrolling NPCs.
    CrossTestimony,
    /// T4: walkable service counter AND real demand (HP/PP or shop budget).
    FacilityService,
    /// T5: stall recovery after clearable blockers / multichoice / long hop.
    StallRecovery,
}

impl NavTopology {
    pub const ALL: [NavTopology; 6] = [
        NavTopology::GuardFirst,
        NavTopology::VisualGate,
        NavTopology::CourseFirst,
        NavTopology::CrossTestimony,
        NavTopology::FacilityService,
        NavTopology::StallRecovery,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            NavTopology::GuardFirst => "T0_guard_first",
            NavTopology::VisualGate => "T1_visual_gate",
            NavTopology::CourseFirst => "T2_course_first",
            NavTopology::CrossTestimony => "T3_cross_testimony",
            NavTopology::FacilityService => "T4_facility_service",
            NavTopology::StallRecovery => "T5_stall_recovery",
        }
    }

    /// SDS matrix row mask. Row order matches `select_goal_sds`:
    /// 0 Heal, 1 Shop, 2 Arena/Grind, 3 Interact/Sweep, 4 Frontier/Traverse,
    /// 5 Macro advisory.
    ///
    /// T4 is the isolation lane: a service demand owns the facility/heal/shop
    /// rows and the exit traversal row. Interact/sweep, arena/grind and macro
    /// rows are excluded from the partial matrix while demand is active, so
    /// a facility edit cannot move the outdoor/gym column means.
    pub const fn row_mask(self) -> [bool; 6] {
        match self {
            NavTopology::GuardFirst | NavTopology::VisualGate => [false; 6],
            NavTopology::CourseFirst => [true; 6],
            NavTopology::CrossTestimony => [true; 6],
            NavTopology::FacilityService => [true, true, false, false, true, false],
            NavTopology::StallRecovery => [true; 6],
        }
    }
}

/// Observable inputs of the situation router. Every field must be derivable
/// from RAM/state flags, local map topology, confidence margins or the ledger.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NavSituationSignals {
    pub in_battle: bool,
    pub ram_dialog: bool,
    pub transition_settle: bool,
    pub visual_ui_only: bool,
    pub indoor: bool,
    pub multi_floor_warp: bool,
    pub puzzle_or_switch: bool,
    pub patrolling_npc: bool,
    pub service_counter: bool,
    pub service_demand: bool,
    pub stall_recovery: bool,
}

/// Priority order (contract section 2):
/// T0 → T1 → T5 → T4 → T3 → T2.
pub fn route_nav_situation(s: &NavSituationSignals) -> NavTopology {
    if s.in_battle || s.ram_dialog || s.transition_settle {
        return NavTopology::GuardFirst;
    }
    if s.visual_ui_only {
        return NavTopology::VisualGate;
    }
    if s.stall_recovery {
        return NavTopology::StallRecovery;
    }
    if s.service_counter && s.service_demand {
        return NavTopology::FacilityService;
    }
    if s.indoor && (s.multi_floor_warp || s.puzzle_or_switch || s.patrolling_npc) {
        return NavTopology::CrossTestimony;
    }
    NavTopology::CourseFirst
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_first_wins_over_every_other_signal() {
        let s = NavSituationSignals {
            in_battle: true,
            ram_dialog: true,
            visual_ui_only: true,
            service_counter: true,
            service_demand: true,
            stall_recovery: true,
            ..Default::default()
        };
        assert_eq!(route_nav_situation(&s), NavTopology::GuardFirst);
        let mut s2 = s;
        s2.in_battle = false;
        s2.ram_dialog = false;
        s2.transition_settle = true;
        assert_eq!(route_nav_situation(&s2), NavTopology::GuardFirst);
    }

    #[test]
    fn visual_gate_is_next_and_precedes_recovery() {
        let s = NavSituationSignals {
            visual_ui_only: true,
            stall_recovery: true,
            ..Default::default()
        };
        assert_eq!(route_nav_situation(&s), NavTopology::VisualGate);
    }

    #[test]
    fn facility_requires_both_counter_and_demand() {
        let counter_no_demand = NavSituationSignals {
            indoor: true,
            service_counter: true,
            service_demand: false,
            ..Default::default()
        };
        assert_ne!(
            route_nav_situation(&counter_no_demand),
            NavTopology::FacilityService
        );
        let demand = NavSituationSignals {
            service_demand: true,
            service_counter: true,
            ..Default::default()
        };
        assert_eq!(route_nav_situation(&demand), NavTopology::FacilityService);
    }

    #[test]
    fn indoor_multifloor_or_puzzle_routes_to_cross_testimony() {
        for flag in ["multi_floor_warp", "puzzle_or_switch", "patrolling_npc"] {
            let mut s = NavSituationSignals {
                indoor: true,
                ..Default::default()
            };
            match flag {
                "multi_floor_warp" => s.multi_floor_warp = true,
                "puzzle_or_switch" => s.puzzle_or_switch = true,
                _ => s.patrolling_npc = true,
            }
            assert_eq!(route_nav_situation(&s), NavTopology::CrossTestimony);
        }
        let outdoor = NavSituationSignals {
            indoor: false,
            multi_floor_warp: true,
            ..Default::default()
        };
        assert_eq!(route_nav_situation(&outdoor), NavTopology::CourseFirst);
    }

    #[test]
    fn stall_recovery_precedes_facility_and_indoor() {
        let s = NavSituationSignals {
            stall_recovery: true,
            service_counter: true,
            service_demand: true,
            indoor: true,
            multi_floor_warp: true,
            ..Default::default()
        };
        assert_eq!(route_nav_situation(&s), NavTopology::StallRecovery);
    }

    #[test]
    fn facility_service_mask_isolates_heal_shop_and_exit_rows() {
        assert_eq!(
            NavTopology::FacilityService.row_mask(),
            [true, true, false, false, true, false]
        );
        // Guard/visual lanes never consult the SDS matrix.
        assert_eq!(NavTopology::GuardFirst.row_mask(), [false; 6]);
        assert_eq!(NavTopology::VisualGate.row_mask(), [false; 6]);
    }

    #[test]
    fn topology_names_are_unique_and_domain_neutral() {
        let mut seen = std::collections::HashSet::new();
        for t in NavTopology::ALL {
            assert!(seen.insert(t.as_str()));
            let name = t.as_str().to_ascii_lowercase();
            assert!(!name.contains("stage"));
            assert!(!name.contains("map"));
            assert!(!name.contains("route"));
        }
    }
}
