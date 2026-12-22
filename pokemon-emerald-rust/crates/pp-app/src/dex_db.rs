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
                db.species.insert(key, (t1, t2));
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
            .copied()
            .unwrap_or(MoveTarget::Single)
    }

    pub fn item_kind(&self, name: &str) -> ItemKind {
        let k = norm_key(name);
        self.items.get(&k).copied().unwrap_or(ItemKind::Other)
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
    }
}
