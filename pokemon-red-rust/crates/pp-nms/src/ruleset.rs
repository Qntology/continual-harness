//! Generation rules: type charts (Gen1 / Gen3 / Gen9), physical-special split by type (Gen1-3),
//! Gen3 abilities, double-battle spread rules, item and field-ability rules.

use pp_types::Ruleset;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PType {
    Normal,
    Fighting,
    Flying,
    Poison,
    Ground,
    Rock,
    Bug,
    Ghost,
    Steel,
    Fire,
    Water,
    Grass,
    Electric,
    Psychic,
    Ice,
    Dragon,
    Dark,
    Fairy,
}

use PType::*;

pub fn type_exists(rs: Ruleset, t: PType) -> bool {
    match rs {
        Ruleset::Gen1 => !matches!(t, Dark | Steel | Fairy),
        Ruleset::Gen3 => !matches!(t, Fairy),
        Ruleset::Gen9 => true,
    }
}

/// Modern (Gen6+) chart rows: attacker -> [(defender, multiplier)]; unlisted = 1.0.
fn modern(a: PType, d: PType) -> f32 {
    let row: &[(PType, f32)] = match a {
        Normal => &[(Rock, 0.5), (Ghost, 0.0), (Steel, 0.5)],
        Fire => &[
            (Fire, 0.5),
            (Water, 0.5),
            (Grass, 2.0),
            (Ice, 2.0),
            (Bug, 2.0),
            (Rock, 0.5),
            (Dragon, 0.5),
            (Steel, 2.0),
        ],
        Water => &[
            (Fire, 2.0),
            (Water, 0.5),
            (Grass, 0.5),
            (Ground, 2.0),
            (Rock, 2.0),
            (Dragon, 0.5),
        ],
        Electric => &[
            (Water, 2.0),
            (Electric, 0.5),
            (Grass, 0.5),
            (Ground, 0.0),
            (Flying, 2.0),
            (Dragon, 0.5),
        ],
        Grass => &[
            (Fire, 0.5),
            (Water, 2.0),
            (Grass, 0.5),
            (Poison, 0.5),
            (Ground, 2.0),
            (Flying, 0.5),
            (Bug, 0.5),
            (Rock, 2.0),
            (Dragon, 0.5),
            (Steel, 0.5),
        ],
        Ice => &[
            (Fire, 0.5),
            (Water, 0.5),
            (Grass, 2.0),
            (Ice, 0.5),
            (Ground, 2.0),
            (Flying, 2.0),
            (Dragon, 2.0),
            (Steel, 0.5),
        ],
        Fighting => &[
            (Normal, 2.0),
            (Ice, 2.0),
            (Poison, 0.5),
            (Flying, 0.5),
            (Psychic, 0.5),
            (Bug, 0.5),
            (Rock, 2.0),
            (Ghost, 0.0),
            (Dark, 2.0),
            (Steel, 2.0),
            (Fairy, 0.5),
        ],
        Poison => &[
            (Grass, 2.0),
            (Poison, 0.5),
            (Ground, 0.5),
            (Rock, 0.5),
            (Ghost, 0.5),
            (Steel, 0.0),
            (Fairy, 2.0),
        ],
        Ground => &[
            (Fire, 2.0),
            (Electric, 2.0),
            (Grass, 0.5),
            (Poison, 2.0),
            (Flying, 0.0),
            (Bug, 0.5),
            (Rock, 2.0),
            (Steel, 2.0),
        ],
        Flying => &[
            (Electric, 0.5),
            (Grass, 2.0),
            (Fighting, 2.0),
            (Bug, 2.0),
            (Rock, 0.5),
            (Steel, 0.5),
        ],
        Psychic => &[
            (Fighting, 2.0),
            (Poison, 2.0),
            (Psychic, 0.5),
            (Dark, 0.0),
            (Steel, 0.5),
        ],
        Bug => &[
            (Fire, 0.5),
            (Grass, 2.0),
            (Fighting, 0.5),
            (Poison, 0.5),
            (Flying, 0.5),
            (Psychic, 2.0),
            (Ghost, 0.5),
            (Dark, 2.0),
            (Steel, 0.5),
            (Fairy, 0.5),
        ],
        Rock => &[
            (Fire, 2.0),
            (Ice, 2.0),
            (Fighting, 0.5),
            (Ground, 0.5),
            (Flying, 2.0),
            (Bug, 2.0),
            (Steel, 0.5),
        ],
        Ghost => &[(Normal, 0.0), (Psychic, 2.0), (Ghost, 2.0), (Dark, 0.5)],
        Dragon => &[(Dragon, 2.0), (Steel, 0.5), (Fairy, 0.0)],
        Dark => &[
            (Fighting, 0.5),
            (Psychic, 2.0),
            (Ghost, 2.0),
            (Dark, 0.5),
            (Fairy, 0.5),
        ],
        Steel => &[
            (Fire, 0.5),
            (Water, 0.5),
            (Electric, 0.5),
            (Ice, 2.0),
            (Rock, 2.0),
            (Steel, 0.5),
            (Fairy, 2.0),
        ],
        Fairy => &[
            (Fire, 0.5),
            (Fighting, 2.0),
            (Poison, 0.5),
            (Dragon, 2.0),
            (Dark, 2.0),
            (Steel, 0.5),
        ],
    };
    row.iter()
        .find(|(t, _)| *t == d)
        .map(|(_, m)| *m)
        .unwrap_or(1.0)
}

/// Single-type effectiveness for the given ruleset. Non-existent types behave as neutral (1.0).
pub fn effectiveness(rs: Ruleset, atk: PType, def: PType) -> f32 {
    if !type_exists(rs, atk) || !type_exists(rs, def) {
        return 1.0;
    }
    match rs {
        Ruleset::Gen9 => modern(atk, def),
        Ruleset::Gen3 => match (atk, def) {
            // Gen2-5: Steel resists Ghost and Dark
            (Ghost, Steel) | (Dark, Steel) => 0.5,
            _ => modern(atk, def),
        },
        Ruleset::Gen1 => match (atk, def) {
            (Ghost, Psychic) => 0.0, // original bug
            (Bug, Poison) => 2.0,
            (Poison, Bug) => 2.0,
            (Ice, Fire) => 1.0,
            _ => modern(atk, def),
        },
    }
}

/// Dual-type product; any 0x on one type makes the whole product 0x.
pub fn dual_effectiveness(rs: Ruleset, atk: PType, d1: PType, d2: Option<PType>) -> f32 {
    let a = effectiveness(rs, atk, d1);
    let b = d2.map_or(1.0, |t| effectiveness(rs, atk, t));
    if a == 0.0 || b == 0.0 {
        0.0
    } else {
        a * b
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveCategory {
    Physical,
    Special,
}

/// Gen1-3: category is fixed by the move's type; Gen9 keeps the move's own category.
pub fn move_category(rs: Ruleset, t: PType, modern_cat: MoveCategory) -> MoveCategory {
    if rs == Ruleset::Gen9 {
        return modern_cat;
    }
    match t {
        Normal | Fighting | Poison | Ground | Flying | Bug | Rock | Ghost | Steel => {
            MoveCategory::Physical
        }
        _ => MoveCategory::Special,
    }
}

// ----------------------------------------------------------------------------- abilities
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ability {
    None,
    Levitate,
    VoltAbsorb,
    WaterAbsorb,
    FlashFire,
    Sturdy,
    LightningRod,
    ThickFat,
    ShadowTag,
    ArenaTrap,
    MagnetPull,
    Intimidate,
    KeenEye,
    Stench,
    SandVeil,
    Illuminate,
    Swarm,
    Static,
    Immunity,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AttackCtx {
    pub defender_frozen: bool,
    pub is_will_o_wisp: bool,
}

/// `Some(0.0)` when the ability grants full immunity to `move_type`; `None` otherwise.
pub fn ability_immunity(rs: Ruleset, ab: Ability, move_type: PType, ctx: AttackCtx) -> Option<f32> {
    if rs == Ruleset::Gen1 {
        return None; // no abilities in Gen1
    }
    match (ab, move_type) {
        (Ability::Levitate, Ground) => Some(0.0),
        (Ability::VoltAbsorb, Electric) => Some(0.0),
        (Ability::WaterAbsorb, Water) => Some(0.0),
        (Ability::FlashFire, Fire) => {
            // Gen3: not while frozen; Will-O-Wisp does not trigger it
            if ctx.defender_frozen || ctx.is_will_o_wisp {
                None
            } else {
                Some(0.0)
            }
        }
        // Gen3 Lightning Rod only redirects in doubles; modern grants immunity.
        (Ability::LightningRod, Electric) if rs == Ruleset::Gen9 => Some(0.0),
        _ => None,
    }
}

/// Sturdy: Gen3-4 only blocks OHKO moves; the "survive at full HP" effect arrives in Gen5.
pub fn sturdy_blocks_ohko(rs: Ruleset, ab: Ability) -> bool {
    ab == Ability::Sturdy && rs != Ruleset::Gen1
}
pub fn sturdy_survives_at_full_hp(rs: Ruleset, ab: Ability) -> bool {
    ab == Ability::Sturdy && rs == Ruleset::Gen9
}
/// Lightning Rod special-attack boost only exists in modern rules.
pub fn lightning_rod_boosts_spa(rs: Ruleset, ab: Ability) -> bool {
    ab == Ability::LightningRod && rs == Ruleset::Gen9
}
/// Thick Fat halves Fire/Ice damage.
pub fn ability_damage_mult(ab: Ability, move_type: PType) -> f32 {
    if ab == Ability::ThickFat && matches!(move_type, Fire | Ice) {
        0.5
    } else {
        1.0
    }
}

/// Wild-battle escape lock: Shadow Tag / Arena Trap (grounded only) / Magnet Pull (Steel only).
pub fn flee_blocked(foe: Ability, my_types: &[PType], my_ability: Ability) -> bool {
    match foe {
        Ability::ShadowTag => my_ability != Ability::ShadowTag,
        Ability::ArenaTrap => !my_types.contains(&Flying) && my_ability != Ability::Levitate,
        Ability::MagnetPull => my_types.contains(&Steel),
        _ => false,
    }
}

// ----------------------------------------------------------------------------- doubles
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpreadKind {
    Single,
    /// Hits both foes only (Surf-like in Gen3 doubles semantic: foes) ; halved in Gen3 when 2 foes live.
    SpreadFoes,
    /// Hits everything adjacent including the ally (Earthquake, Explosion).
    AllField,
}

pub fn spread_multiplier(rs: Ruleset, kind: SpreadKind, foes_alive: u8) -> f32 {
    match kind {
        SpreadKind::Single | SpreadKind::AllField => 1.0,
        SpreadKind::SpreadFoes => {
            if foes_alive >= 2 {
                if rs == Ruleset::Gen3 {
                    0.5
                } else {
                    0.75
                }
            } else {
                1.0
            }
        }
    }
}

/// Reflect / Light Screen with two foes alive: 2/3 in doubles instead of 1/2.
pub fn screen_multiplier(two_foes_alive: bool) -> f32 {
    if two_foes_alive {
        2.0 / 3.0
    } else {
        0.5
    }
}

// ----------------------------------------------------------------------------- items / field
pub fn sitrus_heal(rs: Ruleset, max_hp: u32) -> u32 {
    match rs {
        Ruleset::Gen3 => 30,
        _ => max_hp / 4,
    }
}

pub fn dive_ball_mult(rs: Ruleset, underwater: bool) -> f32 {
    let _ = rs;
    if underwater {
        3.5
    } else {
        1.0
    }
}

/// Repel only blocks wild Pokemon of lower level than the lead.
pub fn repel_effective(lead_level: u8, wild_max_level: u8) -> bool {
    lead_level > wild_max_level
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeadPolicy {
    Prefer,
    Neutral,
    Forbid,
}

/// Emerald overworld lead-slot policy (encounter-rate and phone-call effects).
pub fn lead_policy(ab: Ability) -> LeadPolicy {
    match ab {
        Ability::Intimidate | Ability::KeenEye | Ability::Stench | Ability::SandVeil => {
            LeadPolicy::Prefer
        }
        Ability::Illuminate | Ability::ArenaTrap | Ability::Swarm | Ability::LightningRod => {
            LeadPolicy::Forbid
        }
        _ => LeadPolicy::Neutral,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gen1_vs_gen3_known_differences() {
        assert_eq!(effectiveness(Ruleset::Gen1, Ghost, Psychic), 0.0);
        assert_eq!(effectiveness(Ruleset::Gen3, Ghost, Psychic), 2.0);
        assert_eq!(effectiveness(Ruleset::Gen1, Bug, Poison), 2.0);
        assert_eq!(effectiveness(Ruleset::Gen3, Bug, Poison), 0.5);
        assert_eq!(effectiveness(Ruleset::Gen1, Poison, Bug), 2.0);
        assert_eq!(effectiveness(Ruleset::Gen3, Poison, Bug), 1.0);
        assert_eq!(effectiveness(Ruleset::Gen1, Ice, Fire), 1.0);
        assert_eq!(effectiveness(Ruleset::Gen3, Ice, Fire), 0.5);
        assert_eq!(effectiveness(Ruleset::Gen3, Ghost, Steel), 0.5);
        assert_eq!(effectiveness(Ruleset::Gen3, Dark, Steel), 0.5);
        assert_eq!(effectiveness(Ruleset::Gen9, Ghost, Steel), 1.0);
        assert!(
            !type_exists(Ruleset::Gen1, Steel)
                && type_exists(Ruleset::Gen3, Dark)
                && !type_exists(Ruleset::Gen3, Fairy)
        );
    }

    #[test]
    fn dual_type_zero_wins() {
        // Water/Ground (Swampert-like) takes 0x from Electric
        assert_eq!(
            dual_effectiveness(Ruleset::Gen3, Electric, Water, Some(Ground)),
            0.0
        );
        assert_eq!(
            dual_effectiveness(Ruleset::Gen3, Grass, Water, Some(Ground)),
            4.0
        );
        // Dark/Ghost has no weakness in Gen3 other than... Fighting 0.5 x Ghost 0? check zero via ghost
        assert_eq!(
            dual_effectiveness(Ruleset::Gen3, Fighting, Dark, Some(Ghost)),
            0.0
        );
    }

    #[test]
    fn physical_special_split_by_type() {
        for t in [
            Normal, Fighting, Poison, Ground, Flying, Bug, Rock, Ghost, Steel,
        ] {
            assert_eq!(
                move_category(Ruleset::Gen3, t, MoveCategory::Special),
                MoveCategory::Physical
            );
        }
        for t in [Fire, Water, Electric, Grass, Ice, Psychic, Dragon, Dark] {
            assert_eq!(
                move_category(Ruleset::Gen1, t, MoveCategory::Physical),
                MoveCategory::Special
            );
        }
        assert_eq!(
            move_category(Ruleset::Gen9, Ghost, MoveCategory::Special),
            MoveCategory::Special
        );
    }

    #[test]
    fn gen3_abilities() {
        let c = AttackCtx::default();
        assert_eq!(
            ability_immunity(Ruleset::Gen3, Ability::Levitate, Ground, c),
            Some(0.0)
        );
        assert_eq!(
            ability_immunity(Ruleset::Gen3, Ability::VoltAbsorb, Electric, c),
            Some(0.0)
        );
        assert_eq!(
            ability_immunity(Ruleset::Gen3, Ability::LightningRod, Electric, c),
            None
        );
        assert_eq!(
            ability_immunity(Ruleset::Gen9, Ability::LightningRod, Electric, c),
            Some(0.0)
        );
        assert_eq!(
            ability_immunity(
                Ruleset::Gen3,
                Ability::FlashFire,
                Fire,
                AttackCtx {
                    defender_frozen: true,
                    is_will_o_wisp: false
                }
            ),
            None
        );
        assert_eq!(
            ability_immunity(
                Ruleset::Gen3,
                Ability::FlashFire,
                Fire,
                AttackCtx {
                    defender_frozen: false,
                    is_will_o_wisp: true
                }
            ),
            None
        );
        assert!(sturdy_blocks_ohko(Ruleset::Gen3, Ability::Sturdy));
        assert!(!sturdy_survives_at_full_hp(Ruleset::Gen3, Ability::Sturdy));
        assert!(sturdy_survives_at_full_hp(Ruleset::Gen9, Ability::Sturdy));
        assert!(!lightning_rod_boosts_spa(
            Ruleset::Gen3,
            Ability::LightningRod
        ));
        assert_eq!(ability_damage_mult(Ability::ThickFat, Ice), 0.5);
    }

    #[test]
    fn flee_lock_rules() {
        assert!(flee_blocked(Ability::ShadowTag, &[Normal], Ability::None));
        assert!(flee_blocked(Ability::ArenaTrap, &[Normal], Ability::None));
        assert!(!flee_blocked(Ability::ArenaTrap, &[Flying], Ability::None));
        assert!(!flee_blocked(
            Ability::ArenaTrap,
            &[Normal],
            Ability::Levitate
        ));
        assert!(flee_blocked(Ability::MagnetPull, &[Steel], Ability::None));
        assert!(!flee_blocked(Ability::MagnetPull, &[Fire], Ability::None));
    }

    #[test]
    fn doubles_and_items() {
        assert_eq!(
            spread_multiplier(Ruleset::Gen3, SpreadKind::SpreadFoes, 2),
            0.5
        );
        assert_eq!(
            spread_multiplier(Ruleset::Gen3, SpreadKind::SpreadFoes, 1),
            1.0
        );
        assert_eq!(
            spread_multiplier(Ruleset::Gen9, SpreadKind::SpreadFoes, 2),
            0.75
        );
        assert_eq!(
            spread_multiplier(Ruleset::Gen3, SpreadKind::AllField, 2),
            1.0
        );
        assert!((screen_multiplier(true) - 0.6667).abs() < 1e-3);
        assert_eq!(sitrus_heal(Ruleset::Gen3, 200), 30);
        assert_eq!(sitrus_heal(Ruleset::Gen9, 200), 50);
        assert_eq!(dive_ball_mult(Ruleset::Gen3, true), 3.5);
        assert_eq!(dive_ball_mult(Ruleset::Gen3, false), 1.0);
        assert!(repel_effective(10, 8) && !repel_effective(8, 8));
        assert_eq!(lead_policy(Ability::Intimidate), LeadPolicy::Prefer);
        assert_eq!(lead_policy(Ability::Illuminate), LeadPolicy::Forbid);
        assert_eq!(lead_policy(Ability::LightningRod), LeadPolicy::Forbid);
    }
}
