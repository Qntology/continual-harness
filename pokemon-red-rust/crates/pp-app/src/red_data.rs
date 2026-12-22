//! Pokemon Red domain data: milestone order, phase groups, and helpers.
//!
//! Milestone order is an exact copy of `RED_MILESTONES_ORDER` from
//! `pokemon_red_env/red_emulator.py`. Stage 04's Red harness loop consumes
//! these constants.

#![allow(dead_code)]

/// Exact milestone order used by the Python Red emulator/tracker (49 entries).
pub const RED_MILESTONES: [&str; 49] = [
    "GAME_RUNNING",
    "PALLET_TOWN",
    "OAKS_LAB",
    "STARTER_OBTAINED",
    "ROUTE_1",
    "VIRIDIAN_CITY",
    "ROUTE_2",
    "VIRIDIAN_FOREST",
    "PEWTER_CITY",
    "PEWTER_GYM",
    "BOULDER_BADGE",
    "ROUTE_3",
    "MT_MOON",
    "CERULEAN_CITY",
    "CERULEAN_GYM",
    "CASCADE_BADGE",
    "ROUTE_5",
    "VERMILION_CITY",
    "SS_ANNE",
    "VERMILION_GYM",
    "THUNDER_BADGE",
    "ROUTE_9",
    "ROCK_TUNNEL",
    "LAVENDER_TOWN",
    "CELADON_CITY",
    "CELADON_GYM",
    "RAINBOW_BADGE",
    "ROCKET_HIDEOUT",
    "POKEMON_TOWER",
    "FUCHSIA_CITY",
    "FUCHSIA_GYM",
    "SOUL_BADGE",
    "SAFFRON_CITY",
    "SILPH_CO",
    "SAFFRON_GYM",
    "MARSH_BADGE",
    "CINNABAR_ISLAND",
    "CINNABAR_GYM",
    "VOLCANO_BADGE",
    "VIRIDIAN_GYM",
    "EARTH_BADGE",
    "ROUTE_23",
    "VICTORY_ROAD",
    "INDIGO_PLATEAU",
    "ELITE_FOUR_LORELEI",
    "ELITE_FOUR_BRUNO",
    "ELITE_FOUR_AGATHA",
    "ELITE_FOUR_LANCE",
    "CHAMPION",
];

/// Ordered phase grouping of `RED_MILESTONES` (12 phases, 49 milestones total).
pub const RED_PHASE_GROUPS: [(&str, &[&str]); 12] = [
    (
        "00_init",
        &[
            "GAME_RUNNING",
            "PALLET_TOWN",
            "OAKS_LAB",
            "STARTER_OBTAINED",
        ],
    ),
    (
        "01_viridian",
        &["ROUTE_1", "VIRIDIAN_CITY", "ROUTE_2", "VIRIDIAN_FOREST"],
    ),
    (
        "02_pewter",
        &["PEWTER_CITY", "PEWTER_GYM", "BOULDER_BADGE"],
    ),
    (
        "03_cerulean",
        &[
            "ROUTE_3",
            "MT_MOON",
            "CERULEAN_CITY",
            "CERULEAN_GYM",
            "CASCADE_BADGE",
        ],
    ),
    (
        "04_vermilion",
        &[
            "ROUTE_5",
            "VERMILION_CITY",
            "SS_ANNE",
            "VERMILION_GYM",
            "THUNDER_BADGE",
        ],
    ),
    (
        "05_lavender",
        &["ROUTE_9", "ROCK_TUNNEL", "LAVENDER_TOWN"],
    ),
    (
        "06_celadon",
        &[
            "CELADON_CITY",
            "CELADON_GYM",
            "RAINBOW_BADGE",
            "ROCKET_HIDEOUT",
            "POKEMON_TOWER",
        ],
    ),
    (
        "07_fuchsia",
        &["FUCHSIA_CITY", "FUCHSIA_GYM", "SOUL_BADGE"],
    ),
    (
        "08_saffron",
        &["SAFFRON_CITY", "SILPH_CO", "SAFFRON_GYM", "MARSH_BADGE"],
    ),
    (
        "09_cinnabar",
        &["CINNABAR_ISLAND", "CINNABAR_GYM", "VOLCANO_BADGE"],
    ),
    (
        "10_viridian",
        &[
            "VIRIDIAN_GYM",
            "EARTH_BADGE",
            "ROUTE_23",
            "VICTORY_ROAD",
        ],
    ),
    (
        "11_league",
        &[
            "INDIGO_PLATEAU",
            "ELITE_FOUR_LORELEI",
            "ELITE_FOUR_BRUNO",
            "ELITE_FOUR_AGATHA",
            "ELITE_FOUR_LANCE",
            "CHAMPION",
        ],
    ),
];

/// Index of a milestone in `RED_MILESTONES`, or `None` if unknown.
pub fn red_milestone_index(name: &str) -> Option<usize> {
    RED_MILESTONES.iter().position(|m| *m == name)
}

/// Phase name (e.g. `"02_pewter"`) containing the milestone, or `None`.
pub fn red_phase_for(name: &str) -> Option<&'static str> {
    RED_PHASE_GROUPS
        .iter()
        .find(|(_, milestones)| milestones.contains(&name))
        .map(|(phase, _)| *phase)
}

/// Canonical location key: uppercase, strip non-alphanumeric, same shape as
/// `LiveMapData::canonical_key` (including `MAP_` prefix and `ALT` suffix handling).
pub fn red_location_key(raw: &str) -> String {
    let up = raw.trim().to_ascii_uppercase();
    if up.starts_with("__UNEXPLORED_") || up == "__EXIT__" {
        return up;
    }
    let trimmed = up.strip_prefix("MAP_").unwrap_or(&up);
    let mut key: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if let Some(stripped) = key.strip_suffix("ALT") {
        key = stripped.to_string();
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn milestones_have_length_49_and_no_duplicates() {
        assert_eq!(RED_MILESTONES.len(), 49);
        let mut seen = std::collections::HashSet::new();
        for m in RED_MILESTONES {
            assert!(seen.insert(m), "duplicate milestone: {m}");
        }
        assert_eq!(seen.len(), 49);
    }

    #[test]
    fn phase_groups_flatten_back_to_milestones_in_order() {
        assert_eq!(RED_PHASE_GROUPS.len(), 12);
        let flat: Vec<&str> = RED_PHASE_GROUPS
            .iter()
            .flat_map(|(_, ms)| ms.iter().copied())
            .collect();
        assert_eq!(flat, RED_MILESTONES.to_vec());
    }

    #[test]
    fn helpers_lookup_milestones_and_phases() {
        assert_eq!(red_milestone_index("GAME_RUNNING"), Some(0));
        assert_eq!(red_milestone_index("PALLET_TOWN"), Some(1));
        assert_eq!(red_milestone_index("PEWTER_GYM"), Some(9));
        assert_eq!(red_milestone_index("CHAMPION"), Some(48));
        assert_eq!(red_milestone_index("NOT_A_MILESTONE"), None);

        assert_eq!(red_phase_for("GAME_RUNNING"), Some("00_init"));
        assert_eq!(red_phase_for("STARTER_OBTAINED"), Some("00_init"));
        assert_eq!(red_phase_for("VIRIDIAN_FOREST"), Some("01_viridian"));
        assert_eq!(red_phase_for("BOULDER_BADGE"), Some("02_pewter"));
        assert_eq!(red_phase_for("CASCADE_BADGE"), Some("03_cerulean"));
        assert_eq!(red_phase_for("THUNDER_BADGE"), Some("04_vermilion"));
        assert_eq!(red_phase_for("LAVENDER_TOWN"), Some("05_lavender"));
        assert_eq!(red_phase_for("POKEMON_TOWER"), Some("06_celadon"));
        assert_eq!(red_phase_for("SOUL_BADGE"), Some("07_fuchsia"));
        assert_eq!(red_phase_for("MARSH_BADGE"), Some("08_saffron"));
        assert_eq!(red_phase_for("VOLCANO_BADGE"), Some("09_cinnabar"));
        assert_eq!(red_phase_for("VICTORY_ROAD"), Some("10_viridian"));
        assert_eq!(red_phase_for("CHAMPION"), Some("11_league"));
        assert_eq!(red_phase_for("UNKNOWN"), None);
    }

    #[test]
    fn location_key_matches_canonical_shape() {
        assert_eq!(red_location_key("Pallet Town"), "PALLETTOWN");
        assert_eq!(red_location_key("  reds_house_2f "), "REDSHOUSE2F");
        assert_eq!(red_location_key("MAP_PALLET_TOWN"), "PALLETTOWN");
        assert_eq!(red_location_key("Map_Viridian_City_Alt"), "VIRIDIANCITY");
        assert_eq!(red_location_key("Route 1"), "ROUTE1");
        assert_eq!(red_location_key("__EXIT__"), "__EXIT__");
        assert_eq!(
            red_location_key("__UNEXPLORED_TEST__"),
            "__UNEXPLORED_TEST__"
        );
    }
}
