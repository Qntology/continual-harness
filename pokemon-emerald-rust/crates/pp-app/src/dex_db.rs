//! Full Gen 3 Pokédex / Moves / Items database loaded from `pokemon-emerald-rust/knowledge/01_pokedex_moves_items.json`.
//! Covers all 386 species, 354 moves, and 309 items with zero hardcoded per-stage lists.

use pp_nms::PType;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    HealHp,
    HealStatus,
    RestorePp,
    Revive,
    PokeBall,
    Hm,
    KeyItem,
    SellLoot,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MoveTarget {
    #[default]
    Single,
    BothFoes,
    FoesAndAlly,
    SelfOrOther,
}

#[derive(Debug, Clone, Default)]
pub struct Gen3DexDb {
    species: HashMap<String, (PType, Option<PType>)>,
    moves: HashMap<String, (PType, f32, bool)>,
    move_targets: HashMap<String, MoveTarget>,
    items: HashMap<String, ItemKind>,
    evolve_levels: HashMap<String, u32>,
    learnsets: HashMap<String, Vec<(u32, String)>>,
}

pub fn parse_ptype(s: &str) -> PType {
    match s.trim().to_ascii_uppercase().as_str() {
        "NORMAL" => PType::Normal,
        "FIGHTING" => PType::Fighting,
        "FLYING" => PType::Flying,
        "POISON" => PType::Poison,
        "GROUND" => PType::Ground,
        "ROCK" => PType::Rock,
        "BUG" => PType::Bug,
        "GHOST" => PType::Ghost,
        "STEEL" => PType::Steel,
        "FIRE" => PType::Fire,
        "WATER" => PType::Water,
        "GRASS" => PType::Grass,
        "ELECTRIC" => PType::Electric,
        "PSYCHIC" => PType::Psychic,
        "ICE" => PType::Ice,
        "DRAGON" => PType::Dragon,
        "DARK" => PType::Dark,
        _ => PType::Normal,
    }
}

fn norm_key(raw: &str) -> String {
    raw.trim()
        .to_ascii_uppercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

impl Gen3DexDb {
    pub fn load(repo: &Path) -> Self {
        let p = repo
            .join("pokemon-emerald-rust")
            .join("knowledge")
            .join("01_pokedex_moves_items.json");
        let Ok(txt) = std::fs::read_to_string(&p) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<Value>(&txt) else {
            return Self::default();
        };
        let mut db = Self::default();
        if let Some(arr) = v["species"].as_array() {
            for sp in arr {
                let Some(nm) = sp["name"].as_str() else {
                    continue;
                };
                let types = sp["types"].as_array();
                let t1 = types
                    .and_then(|a| a.first())
                    .and_then(|x| x.as_str())
                    .map(parse_ptype)
                    .unwrap_or(PType::Normal);
                let t2 = types
                    .and_then(|a| a.get(1))
                    .and_then(|x| x.as_str())
                    .map(parse_ptype);
                let key = norm_key(nm);
                db.species.insert(key.clone(), (t1, t2));
                // Every method that waits for a level ("LEVEL", "LEVEL_ATK_LT_DEF", ...).
                let evolve = sp["evolutions"].as_array().and_then(|a| {
                    a.iter()
                        .filter(|e| e["method"].as_str().is_some_and(|m| m.starts_with("LEVEL")))
                        .filter_map(|e| e["param"].as_u64())
                        .min()
                });
                if let Some(lv) = evolve {
                    db.evolve_levels.insert(key.clone(), lv as u32);
                }
                let learned: Vec<(u32, String)> = sp["level_up_moves"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|m| {
                                Some((m[0].as_u64()? as u32, norm_key(m[1].as_str()?)))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                db.learnsets.insert(key, learned);
                if let Some(id) = sp["id"].as_u64() {
                    db.species.insert(format!("SPECIES {id}"), (t1, t2));
                }
            }
        }
        if let Some(arr) = v["moves"].as_array() {
            for mv in arr {
                let Some(nm) = mv["name"].as_str() else {
                    continue;
                };
                let key = norm_key(nm);
                let t = mv["type"]
                    .as_str()
                    .map(parse_ptype)
                    .unwrap_or(PType::Normal);
                let mut pw = mv["power"].as_f64().unwrap_or(0.0) as f32;
                if key == "FURY CUTTER" {
                    pw = 15.0;
                }
                // The table lists the power of one hit of a move that strikes more often.
                match mv["effect_id"].as_u64() {
                    Some(44 | 77) => pw *= 2.0,
                    Some(29) => pw *= 3.0, // two to five times
                    _ => {}
                }
                let is_drain = matches!(
                    key.as_str(),
                    "ABSORB" | "MEGA DRAIN" | "GIGA DRAIN" | "LEECH LIFE"
                );
                let target = match mv["target"].as_str().unwrap_or("") {
                    "BOTH_FOES" => MoveTarget::BothFoes,
                    "FOES_AND_ALLY" => MoveTarget::FoesAndAlly,
                    "USER" | "OPPONENTS_FIELD" => MoveTarget::SelfOrOther,
                    _ => MoveTarget::Single,
                };
                db.move_targets.insert(key.clone(), target);
                db.moves.insert(key, (t, pw, is_drain));
            }
        }
        if let Some(arr) = v["items"].as_array() {
            for it in arr {
                let Some(nm) = it["name"].as_str() else {
                    continue;
                };
                let key = norm_key(nm);
                let pocket = it["pocket"].as_str().unwrap_or("");
                let kind = if pocket == "Balls" {
                    ItemKind::PokeBall
                } else if matches!(pocket, "KeyItems" | "Key Items") {
                    ItemKind::KeyItem
                } else if matches!(pocket, "TM_HM" | "TMs & HMs") && key.starts_with("HM") {
                    ItemKind::Hm
                } else if matches!(
                    key.as_str(),
                    "POTION"
                        | "SUPER POTION"
                        | "HYPER POTION"
                        | "MAX POTION"
                        | "FULL RESTORE"
                        | "FRESH WATER"
                        | "SODA POP"
                        | "LEMONADE"
                        | "MOOMOO MILK"
                        | "ENERGYPOWDER"
                        | "ENERGY ROOT"
                ) {
                    ItemKind::HealHp
                } else if matches!(
                    key.as_str(),
                    "ANTIDOTE"
                        | "PARLYZ HEAL"
                        | "AWAKENING"
                        | "BURN HEAL"
                        | "ICE HEAL"
                        | "FULL HEAL"
                ) {
                    ItemKind::HealStatus
                } else if matches!(
                    key.as_str(),
                    "ETHER" | "MAX ETHER" | "ELIXIR" | "MAX ELIXIR"
                ) {
                    ItemKind::RestorePp
                } else if matches!(key.as_str(), "REVIVE" | "MAX REVIVE" | "REVIVAL HERB") {
                    ItemKind::Revive
                } else if matches!(
                    key.as_str(),
                    "NUGGET" | "PEARL" | "BIG PEARL" | "STARDUST" | "STAR PIECE"
                ) {
                    ItemKind::SellLoot
                } else {
                    ItemKind::Other
                };
                db.items.insert(key, kind);
            }
        }
        db
    }

    pub fn species_types(&self, name: &str) -> Option<(PType, Option<PType>)> {
        let k = norm_key(name);
        self.species.get(&k).copied()
    }

    pub fn move_info(&self, name: &str) -> (PType, f32, bool) {
        let k = norm_key(name);
        self.moves
            .get(&k)
            .copied()
            .unwrap_or((PType::Normal, 30.0, false))
    }

    pub fn move_target(&self, name: &str) -> MoveTarget {
        let k = norm_key(name);
        self.move_targets
            .get(&k)
            // "SELF_DESTRUCT" in the game state is "SELFDESTRUCT" in the table.
            .or_else(|| self.move_targets.get(&k.replace(' ', "")))
            .copied()
            .unwrap_or(MoveTarget::Single)
    }

    /// Level at which the species evolves by gaining levels, if it does.
    pub fn evolve_level(&self, species: &str) -> Option<u32> {
        self.evolve_levels.get(&norm_key(species)).copied()
    }

    /// Moves the species is offered on reaching exactly `level`.
    pub fn moves_learned_at(&self, species: &str, level: u32) -> Vec<&str> {
        self.learnsets
            .get(&norm_key(species))
            .map(|l| {
                l.iter()
                    .filter(|(lv, _)| *lv == level)
                    .map(|(_, mv)| mv.as_str())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The same move under two spellings ("DOUBLE_KICK", "Double Kick").
    pub fn same_move(a: &str, b: &str) -> bool {
        norm_key(a) == norm_key(b)
    }

    /// Power of a move in the hands of `species`, with the same-type bonus.
    pub fn move_value(&self, species: &str, name: &str) -> f32 {
        if name.trim().is_empty() || Self::same_move(name, "NONE") {
            return 0.0;
        }
        let (t, power, _) = self.move_info(name);
        let stab = self
            .species_types(species)
            .is_some_and(|(a, b)| a == t || b == Some(t));
        if stab { power * 1.5 } else { power }
    }

    /// HP a potion gives back; 9999 stands for "all of it".
    pub fn heal_amount(&self, item: &str) -> Option<u32> {
        Some(match norm_key(item).as_str() {
            "POTION" => 20,
            // The game state writes some names in two words that the item table joins.
            "SUPER POTION" | "FRESH WATER" | "ENERGYPOWDER" | "ENERGY POWDER" => 50,
            "SODA POP" => 60,
            "LEMONADE" => 80,
            "MOOMOO MILK" => 100,
            "HYPER POTION" | "ENERGY ROOT" => 200,
            "MAX POTION" | "FULL RESTORE" => 9999,
            _ => return None,
        })
    }

    /// Does this item cure the status the game reports ("PARALYSIS", "POISON", ...)?
    pub fn cures(&self, item: &str, status: &str) -> bool {
        match norm_key(item).as_str() {
            "FULL HEAL" => true,
            "PARLYZ HEAL" | "PARALYZE HEAL" => status == "PARALYSIS",
            "AWAKENING" => status == "SLEEP",
            "ANTIDOTE" => status == "POISON",
            "BURN HEAL" => status == "BURN",
            "ICE HEAL" => status == "FREEZE",
            _ => false,
        }
    }

    pub fn item_kind(&self, name: &str) -> ItemKind {
        let k = norm_key(name);
        self.items
            .get(&k)
            // "Energy Powder" in the game state is one word in the table.
            .or_else(|| self.items.get(&k.replace(' ', "")))
            .copied()
            .unwrap_or(ItemKind::Other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_rom_pokedex_moves_and_item_pockets() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let db = Gen3DexDb::load(&repo);
        assert_eq!(db.species_types("TREECKO"), Some((PType::Grass, None)));
        assert_eq!(db.item_kind("HM01"), ItemKind::Hm);
        assert_eq!(db.item_kind("MACH BIKE"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("POTION"), ItemKind::HealHp);
        assert_eq!(db.item_kind("POKE BALL"), ItemKind::PokeBall);
        assert_eq!(db.move_target("EARTHQUAKE"), MoveTarget::FoesAndAlly);
        assert_eq!(db.move_target("SURF"), MoveTarget::BothFoes);
        assert_eq!(db.move_target("SELF_DESTRUCT"), MoveTarget::FoesAndAlly);
        assert_eq!(db.heal_amount("Hyper Potion"), Some(200));
        assert_eq!(db.heal_amount("Full Heal"), None);
    }

    #[test]
    fn knows_when_a_species_evolves_and_what_it_learns() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let db = Gen3DexDb::load(&repo);
        assert_eq!(db.evolve_level("Torchic"), Some(16));
        assert_eq!(db.evolve_level("Combusken"), Some(36));
        assert_eq!(db.evolve_level("Blaziken"), None);
        assert_eq!(db.evolve_level("no such species"), None);
        assert_eq!(db.moves_learned_at("Torchic", 16), vec!["PECK"]);
        assert_eq!(db.moves_learned_at("Combusken", 16), vec!["DOUBLE KICK"]);
        assert!(db.moves_learned_at("Combusken", 18).is_empty());
        assert!(Gen3DexDb::same_move("DOUBLE_KICK", "Double Kick"));
        // Two weak kicks of the own type beat one peck.
        assert!(db.move_value("Combusken", "DOUBLE_KICK") > db.move_value("Combusken", "PECK"));
        assert_eq!(db.move_value("Combusken", "NONE"), 0.0);
        assert_eq!(db.move_value("Combusken", "GROWL"), 0.0);
    }
}
