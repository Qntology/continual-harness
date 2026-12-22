//! Full Gen 3 Pokédex / Moves / Items database loaded from `pokemon-red-rust/knowledge/01_pokedex_moves_items.json`.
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

/// Fold common Latin-1 accented characters to ASCII so Gen 1 names such as
/// `POKé BALL` / `POKéDEX` / `POKé FLUTE` match the Gen 3 knowledge base
/// (`POKe BALL`, `POKEDEX`, `POKE FLUTE`).
fn fold_ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'A',
            'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'E',
            'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'I',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'U',
            'ç' | 'Ç' => 'C',
            'ñ' | 'Ñ' => 'N',
            'ý' | 'ÿ' | 'Ý' | 'Ÿ' => 'Y',
            _ => c,
        })
        .collect()
}

fn norm_key(raw: &str) -> String {
    fold_ascii(raw.trim())
        .to_ascii_uppercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Gen 1 species-name aliases that differ from the Gen 3 knowledge names.
/// Verified against `pokemon_red_env/data/species_names.json`: only these four
/// names fail to resolve after normalization.
fn species_alias(k: &str) -> Option<&'static str> {
    match k {
        "GYARDOS" => Some("GYARADOS"),
        "FARFETCH" => Some("FARFETCH'D"),
        "NIDORAN M" => Some("NIDORANM"),
        "NIDORAN F" => Some("NIDORANF"),
        _ => None,
    }
}

/// Gen 1 item names absent from the Gen 3 knowledge item list (verified
/// against `pokemon_red_env/data/item_names.json` after ASCII folding).
fn item_alias(k: &str) -> Option<ItemKind> {
    match k {
        "POKEDEX"
        | "SURFBOARD"
        | "BOULDERBADGE"
        | "CASCADEBADGE"
        | "THUNDERBADGE"
        | "RAINBOWBADGE"
        | "SOULBADGE"
        | "MARSHBADGE"
        | "VOLCANOBADGE"
        | "EARTHBADGE"
        | "EXP.ALL" => Some(ItemKind::KeyItem),
        "ELIXER" | "MAX ELIXER" => Some(ItemKind::RestorePp),
        "COIN" | "UNUSED ITEM" => Some(ItemKind::Other),
        _ => None,
    }
}

impl Gen3DexDb {
    pub fn load(repo: &Path) -> Self {
        let p = repo
            .join("pokemon-red-rust")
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
        if let Some(v) = self.species.get(&k) {
            return Some(*v);
        }
        let alias = species_alias(&k)?;
        self.species.get(alias).copied()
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
        if let Some(kind) = self.items.get(&k) {
            return *kind;
        }
        item_alias(&k).unwrap_or(ItemKind::Other)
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

    #[test]
    fn red_gen1_species_aliases_resolve() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let db = Gen3DexDb::load(&repo);
        assert_eq!(
            db.species_types("Gyardos"),
            Some((PType::Water, Some(PType::Flying)))
        );
        assert_eq!(db.species_types("GYARDOS"), db.species_types("GYARADOS"));
        assert_eq!(
            db.species_types("Farfetch"),
            Some((PType::Normal, Some(PType::Flying)))
        );
        assert_eq!(db.species_types("FARFETCH"), db.species_types("FARFETCH'D"));
        assert_eq!(db.species_types("Nidoran M"), Some((PType::Poison, None)));
        assert_eq!(db.species_types("NIDORAN M"), db.species_types("NIDORANM"));
        assert_eq!(db.species_types("Nidoran F"), Some((PType::Poison, None)));
        assert_eq!(db.species_types("NIDORAN F"), db.species_types("NIDORANF"));
    }

    #[test]
    fn red_gen1_item_names_and_accents_resolve() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..");
        let db = Gen3DexDb::load(&repo);
        assert_eq!(db.item_kind("POKé BALL"), ItemKind::PokeBall);
        assert_eq!(db.item_kind("POKE BALL"), ItemKind::PokeBall);
        assert_eq!(db.item_kind("POKéDEX"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("POKEDEX"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("POKé FLUTE"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("POKE FLUTE"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("POKé DOLL"), ItemKind::Other);
        assert_eq!(db.item_kind("POKE DOLL"), ItemKind::Other);
        assert_eq!(db.item_kind("ELIXER"), ItemKind::RestorePp);
        assert_eq!(db.item_kind("MAX ELIXER"), ItemKind::RestorePp);
        assert_eq!(db.item_kind("EXP.ALL"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("BOULDERBADGE"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("SURFBOARD"), ItemKind::KeyItem);
        assert_eq!(db.item_kind("POTION"), ItemKind::HealHp);
        assert_eq!(db.item_kind("HM01"), ItemKind::Hm);
    }
}
