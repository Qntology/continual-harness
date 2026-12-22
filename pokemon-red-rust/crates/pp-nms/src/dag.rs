//! Per-title dependency DAG ledger (Red / Emerald kept completely separate) and the 0 ms Stage-2 gate.

use pp_types::GameTitle;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Req {
    Badge(&'static str),
    Item(&'static str),
    /// At least one of these items.
    AnyItem(&'static [&'static str]),
    /// An HM move learned by a party member.
    HmInParty(&'static str),
    Flag(&'static str),
    Money(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ObstacleKind {
    // shared
    CutTree,
    StrengthBoulder,
    SurfWater,
    FlashDark,
    FlyShortcut,
    // Red
    OldManBlock,
    GhostTower,
    SnorlaxBlock,
    ThirstyGuard,
    CardKeyDoor,
    SecretKeyDoor,
    SafariGate,
    ShipTicketGate,
    CycleRoadGate,
    LiftKeyElevator,
    // Emerald
    PokedexBlock,
    AquaMuseumBlock,
    RockSmash,
    MachSlope,
    AcroRail,
    DesertSandstorm,
    HideoutChain,
    WaterfallClimb,
    DiveTrench,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GateDef {
    pub title: GameTitle,
    pub kind: ObstacleKind,
    pub name: &'static str,
    pub requires: Vec<Req>,
    pub action: &'static str,
    pub prerequisite_hint: &'static str,
    pub caution: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum GateDecision {
    InteractClear {
        action: &'static str,
    },
    BlockedDetour {
        missing: Vec<String>,
        prerequisite_hint: &'static str,
    },
    /// Not a gate defined for this title (e.g. a Red-only gate asked on Emerald).
    NotApplicable,
}

fn g(
    title: GameTitle,
    kind: ObstacleKind,
    name: &'static str,
    requires: Vec<Req>,
    action: &'static str,
    hint: &'static str,
    caution: &'static str,
) -> GateDef {
    GateDef {
        title,
        kind,
        name,
        requires,
        action,
        prerequisite_hint: hint,
        caution,
    }
}

pub fn red_gates() -> Vec<GateDef> {
    use ObstacleKind::*;
    use Req::*;
    let t = GameTitle::Red;
    vec![
        g(
            t,
            OldManBlock,
            "Viridian old man",
            vec![Flag("pokedex_received")],
            "WALK_THROUGH",
            "Viridian Mart parcel -> Oak's lab -> Pokedex",
            "pre-dex northbound loop is blocked",
        ),
        g(
            t,
            ShipTicketGate,
            "Cerulean S.S. Ticket",
            vec![Item("SS_TICKET")],
            "SHOW_TICKET",
            "Bill's house -> S.S. Ticket",
            "deposit after boarding",
        ),
        g(
            t,
            CutTree,
            "Cut tree",
            vec![Badge("CASCADE"), HmInParty("CUT")],
            "USE_HM_CUT",
            "S.S. Anne captain -> HM01",
            "HM cannot be deleted in Gen1: use an HM helper",
        ),
        g(
            t,
            FlashDark,
            "Rock Tunnel darkness",
            vec![Badge("BOULDER"), HmInParty("FLASH")],
            "USE_HM_FLASH",
            "10 Pokedex entries -> Oak's aide -> HM05",
            "no-light entry raises friction",
        ),
        g(
            t,
            CycleRoadGate,
            "Cycling Road gate",
            vec![Item("BICYCLE")],
            "RIDE_BIKE",
            "Vermilion fan club -> Bike Voucher -> Cerulean bike shop",
            "",
        ),
        g(
            t,
            LiftKeyElevator,
            "Rocket hideout elevator",
            vec![Item("LIFT_KEY")],
            "USE_LIFT",
            "Rocket hideout grunt drop",
            "",
        ),
        g(
            t,
            GhostTower,
            "Pokemon Tower ghost",
            vec![AnyItem(&["SILPH_SCOPE", "POKE_DOLL"])],
            "IDENTIFY_GHOST",
            "Rocket hideout boss -> Silph Scope (or Poke Doll from Celadon)",
            "ghost Marowak cannot be caught: CommitGuard",
        ),
        g(
            t,
            SnorlaxBlock,
            "Sleeping Snorlax",
            vec![Item("POKE_FLUTE")],
            "PLAY_FLUTE",
            "Pokemon Tower top -> Mr. Fuji -> Poke Flute",
            "flute triggers a forced wild battle: check party HP",
        ),
        // Saffron guards need a drink from the Celadon rooftop vending machine; Tea is FRLG-only.
        g(
            t,
            ThirstyGuard,
            "Saffron guards",
            vec![AnyItem(&["FRESH_WATER", "SODA_POP", "LEMONADE"])],
            "GIVE_DRINK",
            "Celadon Dept Store rooftop vending machine",
            "never search for Tea (FireRed/LeafGreen only); one drink opens all four gates",
        ),
        g(
            t,
            CardKeyDoor,
            "Silph Co. card doors",
            vec![Item("CARD_KEY")],
            "USE_CARD_KEY",
            "Silph Co. 5F floor pickup",
            "",
        ),
        g(
            t,
            SafariGate,
            "Fuchsia Safari Zone",
            vec![Money(500), Flag("safari_route_planned_270_steps")],
            "PAY_ENTRANCE",
            "carry >= 500 yen; 500 steps; HM03 Surf + Gold Teeth in Area 3",
            "no free-entry rescue in Red/Blue",
        ),
        g(
            t,
            SurfWater,
            "Water routes",
            vec![Badge("SOUL"), HmInParty("SURF")],
            "USE_HM_SURF",
            "Safari Zone Area 3 secret house -> HM03",
            "keep HM on a helper",
        ),
        g(
            t,
            StrengthBoulder,
            "Boulders",
            vec![Badge("RAINBOW"), HmInParty("STRENGTH")],
            "USE_HM_STRENGTH",
            "Gold Teeth -> Warden -> HM04",
            "",
        ),
        g(
            t,
            SecretKeyDoor,
            "Cinnabar Gym door",
            vec![Item("SECRET_KEY")],
            "USE_SECRET_KEY",
            "Pokemon Mansion basement (statue switches)",
            "track switch states in the puzzle ledger",
        ),
    ]
}

pub fn emerald_gates() -> Vec<GateDef> {
    use ObstacleKind::*;
    use Req::*;
    let t = GameTitle::Emerald;
    vec![
        g(
            t,
            PokedexBlock,
            "Route 102/104 blockers",
            vec![Flag("pokedex_received"), Flag("wally_tutorial_done")],
            "WALK_THROUGH",
            "Route 103 rival -> Birch lab -> Petalburg gym talk",
            "early backtracking section (milestones 4-10)",
        ),
        g(
            t,
            CutTree,
            "Cut tree",
            vec![Badge("STONE"), HmInParty("CUT")],
            "USE_HM_CUT",
            "Rustboro Cutter's house -> HM01",
            "",
        ),
        g(
            t,
            FlashDark,
            "Granite Cave darkness",
            vec![Badge("KNUCKLE"), HmInParty("FLASH")],
            "USE_HM_FLASH",
            "Granite Cave -> HM05",
            "cannot be deleted before Lilycove Move Deleter",
        ),
        g(
            t,
            AquaMuseumBlock,
            "Slateport museum Aqua grunts",
            vec![Flag("devon_goods_returned"), Flag("shipyard_talked_first")],
            "ENTER_MUSEUM",
            "Slateport tunnel goods -> Devon -> shipyard FIRST -> museum",
            "museum event does not open if shipyard talk is skipped",
        ),
        g(
            t,
            RockSmash,
            "Breakable rock",
            vec![Badge("DYNAMO"), HmInParty("ROCK_SMASH")],
            "USE_HM_ROCK_SMASH",
            "Mauville house -> HM06",
            "Granite tunnel rock removal chains HM04 pickup",
        ),
        g(
            t,
            MachSlope,
            "Cracked floor / mud slope",
            vec![Item("MACH_BIKE")],
            "MACH_SPRINT",
            "Mauville Rydel's Cycles",
            "never stop or slow on a mach slope",
        ),
        g(
            t,
            AcroRail,
            "Rock slope / white rail",
            vec![Item("ACRO_BIKE")],
            "ACRO_HOP",
            "Mauville Rydel's Cycles (swap bikes freely)",
            "bunny hop = hold B 2s; sideways hop = stationary B + vertical tap",
        ),
        g(
            t,
            StrengthBoulder,
            "Boulders",
            vec![Badge("HEAT"), HmInParty("STRENGTH")],
            "USE_HM_STRENGTH",
            "Granite tunnel NPC -> HM04",
            "reset puzzle by re-entering the room when stuck",
        ),
        g(
            t,
            DesertSandstorm,
            "Route 111 sandstorm",
            vec![Item("GO_GOGGLES")],
            "WEAR_GOGGLES",
            "Defeat Lavaridge gym leader -> Go-Goggles",
            "",
        ),
        g(
            t,
            SurfWater,
            "Sea routes",
            vec![Badge("BALANCE"), HmInParty("SURF")],
            "USE_HM_SURF",
            "Defeat Petalburg gym leader -> HM03",
            "spread move power is halved in Gen3 doubles",
        ),
        g(
            t,
            FlyShortcut,
            "Long travel",
            vec![Badge("FEATHER"), HmInParty("FLY")],
            "USE_HM_FLY",
            "Route 119 weather institute event -> HM02",
            "",
        ),
        g(
            t,
            HideoutChain,
            "Team Aqua/Magma hideouts",
            vec![
                Flag("mt_chimney_visited"),
                Flag("magma_hideout_cleared"),
                Flag("slateport_submarine_event"),
            ],
            "PROCEED_CHAIN",
            "Mt. Chimney -> Magma hideout -> Slateport port -> Aqua hideout",
            "skipping a step reroutes to the previous event coordinates",
        ),
        g(
            t,
            DiveTrench,
            "Deep sea trench",
            vec![Badge("MIND"), HmInParty("DIVE")],
            "USE_HM_DIVE",
            "Mossdeep -> HM08",
            "",
        ),
        g(
            t,
            WaterfallClimb,
            "Waterfall to League",
            vec![Badge("RAIN"), HmInParty("WATERFALL")],
            "USE_HM_WATERFALL",
            "Sky Pillar Rayquaza event -> Sootopolis -> HM07",
            "",
        ),
    ]
}

pub fn gates_for(title: GameTitle) -> Vec<GateDef> {
    match title {
        GameTitle::Red => red_gates(),
        GameTitle::Emerald => emerald_gates(),
        GameTitle::Showdown => vec![],
    }
}

/// Observed (confirmed) progress for one title. Never shared between titles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DependencyDagLedger {
    pub title: GameTitle,
    pub badges: HashSet<String>,
    pub items: HashSet<String>,
    pub party_hms: HashSet<String>,
    pub flags: HashSet<String>,
    pub money: u32,
}

impl DependencyDagLedger {
    pub fn new(title: GameTitle) -> Self {
        DependencyDagLedger {
            title,
            badges: HashSet::new(),
            items: HashSet::new(),
            party_hms: HashSet::new(),
            flags: HashSet::new(),
            money: 0,
        }
    }
    pub fn confirm_badge(&mut self, b: &str) {
        self.badges.insert(b.to_string());
    }
    pub fn confirm_item(&mut self, i: &str) {
        self.items.insert(i.to_string());
    }
    pub fn confirm_party_hm(&mut self, h: &str) {
        self.party_hms.insert(h.to_string());
    }
    pub fn confirm_flag(&mut self, f: &str) {
        self.flags.insert(f.to_string());
    }
    fn satisfied(&self, r: &Req) -> bool {
        match r {
            Req::Badge(b) => self.badges.contains(*b),
            Req::Item(i) => self.items.contains(*i),
            Req::AnyItem(l) => l.iter().any(|i| self.items.contains(*i)),
            Req::HmInParty(h) => self.party_hms.contains(*h),
            Req::Flag(f) => self.flags.contains(*f),
            Req::Money(m) => self.money >= *m,
        }
    }
}

fn describe(r: &Req) -> String {
    match r {
        Req::Badge(b) => format!("badge:{b}"),
        Req::Item(i) => format!("item:{i}"),
        Req::AnyItem(l) => format!("any_item:{}", l.join("|")),
        Req::HmInParty(h) => format!("hm_in_party:{h}"),
        Req::Flag(f) => format!("flag:{f}"),
        Req::Money(m) => format!("money>={m}"),
    }
}

/// Stage-2 structural verdict (no model call).
pub fn check_obstacle_gate(
    title: GameTitle,
    kind: ObstacleKind,
    ledger: &DependencyDagLedger,
) -> GateDecision {
    let Some(def) = gates_for(title).into_iter().find(|d| d.kind == kind) else {
        return GateDecision::NotApplicable;
    };
    let missing: Vec<String> = def
        .requires
        .iter()
        .filter(|r| !ledger.satisfied(r))
        .map(describe)
        .collect();
    if missing.is_empty() {
        GateDecision::InteractClear { action: def.action }
    } else {
        GateDecision::BlockedDetour {
            missing,
            prerequisite_hint: def.prerequisite_hint,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_title_has_14_gates() {
        assert_eq!(red_gates().len(), 14);
        assert_eq!(emerald_gates().len(), 14);
        assert!(red_gates().iter().all(|g| g.title == GameTitle::Red));
        assert!(emerald_gates()
            .iter()
            .all(|g| g.title == GameTitle::Emerald));
    }

    #[test]
    fn red_saffron_guard_needs_vending_drink_not_tea() {
        let mut l = DependencyDagLedger::new(GameTitle::Red);
        l.confirm_item("TEA");
        assert!(matches!(
            check_obstacle_gate(GameTitle::Red, ObstacleKind::ThirstyGuard, &l),
            GateDecision::BlockedDetour { .. }
        ));
        l.confirm_item("SODA_POP");
        assert_eq!(
            check_obstacle_gate(GameTitle::Red, ObstacleKind::ThirstyGuard, &l),
            GateDecision::InteractClear {
                action: "GIVE_DRINK"
            }
        );
    }

    #[test]
    fn cut_tree_needs_badge_and_party_hm_confirmed() {
        let mut l = DependencyDagLedger::new(GameTitle::Red);
        assert!(matches!(
            check_obstacle_gate(GameTitle::Red, ObstacleKind::CutTree, &l),
            GateDecision::BlockedDetour { .. }
        ));
        l.confirm_badge("CASCADE");
        assert!(matches!(
            check_obstacle_gate(GameTitle::Red, ObstacleKind::CutTree, &l),
            GateDecision::BlockedDetour { .. }
        ));
        l.confirm_party_hm("CUT");
        assert!(matches!(
            check_obstacle_gate(GameTitle::Red, ObstacleKind::CutTree, &l),
            GateDecision::InteractClear { .. }
        ));
    }

    #[test]
    fn titles_are_isolated() {
        let l = DependencyDagLedger::new(GameTitle::Emerald);
        // Red-only gate asked on Emerald
        assert_eq!(
            check_obstacle_gate(GameTitle::Emerald, ObstacleKind::ThirstyGuard, &l),
            GateDecision::NotApplicable
        );
        // Emerald-only gate asked on Red
        assert_eq!(
            check_obstacle_gate(
                GameTitle::Red,
                ObstacleKind::AcroRail,
                &DependencyDagLedger::new(GameTitle::Red)
            ),
            GateDecision::NotApplicable
        );
    }

    #[test]
    fn safari_needs_money_and_museum_needs_shipyard_first() {
        let mut r = DependencyDagLedger::new(GameTitle::Red);
        r.money = 499;
        r.confirm_flag("safari_route_planned_270_steps");
        assert!(matches!(
            check_obstacle_gate(GameTitle::Red, ObstacleKind::SafariGate, &r),
            GateDecision::BlockedDetour { .. }
        ));
        r.money = 500;
        assert!(matches!(
            check_obstacle_gate(GameTitle::Red, ObstacleKind::SafariGate, &r),
            GateDecision::InteractClear { .. }
        ));

        let mut e = DependencyDagLedger::new(GameTitle::Emerald);
        e.confirm_flag("devon_goods_returned");
        match check_obstacle_gate(GameTitle::Emerald, ObstacleKind::AquaMuseumBlock, &e) {
            GateDecision::BlockedDetour { missing, .. } => {
                assert_eq!(missing, vec!["flag:shipyard_talked_first".to_string()])
            }
            o => panic!("{o:?}"),
        }
    }
}
