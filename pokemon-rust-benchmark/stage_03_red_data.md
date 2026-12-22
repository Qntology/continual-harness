# Stage 03 — Red knowledge, milestones, state/map parsing

- Status: **completed**
- Timestamp: `2026-12-22T20:43:52+09:00`
- Repo: `C:\Users\HP\Documents\GitHub\continual-harness`

## Summary

Added the Pokemon Red domain data layer, Gen 1 dex name fallbacks, Red
benchmark split fixtures, and Red harness reference notes.

### A. `pokemon-red-rust/crates/pp-app/src/red_data.rs`

- Wired into `main.rs` with `mod red_data;`.
- `RED_MILESTONES: [&str; 49]` in exact `RED_MILESTONES_ORDER` order from
  `pokemon_red_env/red_emulator.py`.
- `RED_PHASE_GROUPS: [(&str, &[&str]); 12]` grouping the 49 milestones in
  order (`00_init` … `11_league`).
- Helpers: `red_milestone_index`, `red_phase_for`, `red_location_key`
  (uppercase alphanumeric canonical key matching `LiveMapData::canonical_key`,
  including `MAP_` prefix / `ALT` suffix handling).
- 4 unit tests: length 49 + no duplicates, phase flattening equals
  `RED_MILESTONES` in order, milestone/phase lookups, location key shape.

### B. `pokemon-red-rust/crates/pp-app/src/dex_db.rs`

- Verified programmatically: 151 Red species names vs 386 Gen 3 knowledge
  species names -> **4** mismatches: `Nidoran M`, `Nidoran F`, `Gyardos`,
  `Farfetch`.
- Added fallback species aliases: `GYARDOS`→`GYARADOS`,
  `FARFETCH`→`FARFETCH'D`, `NIDORAN M`→`NIDORANM`, `NIDORAN F`→`NIDORANF`.
- Added ASCII accent folding in `norm_key` (`é`/`É` → `E`, etc.) so Red
  `POKé BALL`/`POKE BALL`, `POKéDEX`/`POKEDEX`, `POKé DOLL`/`POKE DOLL`,
  `POKé FLUTE`/`POKE FLUTE` resolve identically.
- Verified 133 Red item entries vs 309 knowledge items -> **19** raw name
  mismatches; 4 resolved by accent folding, remaining 15 (badges, `POKEDEX`,
  `SURFBOARD`, `EXP.ALL`, `ELIXER`/`MAX ELIXER`, `COIN`, `UNUSED ITEM`)
  handled by fallback item aliases with appropriate `ItemKind`.
- Existing dex test preserved; added 2 Red alias/item tests (3 dex tests total).

### C. Red benchmark split fixtures

- `PokemonRed-GBC/splits/00_init/00_init.state`: byte-exact copy of tracked
  `PokemonRed-GBC/pokered.gbc.state` (167640 bytes, SHA-256
  `c4ec7e3e439a51af0cd7b6b33458ab92747cdf5d25ad9555b0532ee1e10a1ed8`).
- `PokemonRed-GBC/splits/01_starter/01_starter.state`: byte-exact extraction
  of `20260326_235655_autonomous_autonomous_objective_creation_create_init/checkpoint.state`
  from `PokemonRed-GBC/red_init.zip` (167640 bytes, SHA-256
  `0dfb32d0ef19700c16b3579bac9ee91eb18c5458a1e94d78573a96da9a853a0f`).
- `PokemonRed-GBC/splits/red_splits.json`: `red-splits-manifest/1` with
  `00_init` (4 required milestones, max_iters 3200) and `01_starter`
  (7 required milestones, max_iters 3200).
- `PokemonRed-GBC/splits/README.md`: sources, hashes, required milestones, and
  note that more splits require real mid-game savestates (ROM currently
  missing).

### D. `pokemon-red-rust/knowledge/red/RED_HARNESS_NOTES.md`

Documented Red state JSON shape, ASCII map legend from `server/app.py`,
differences vs Emerald (160x144, no L/R, no porymap connections, no RTC,
Gen 1 mechanics/names, etc.), and the 49 milestones / 12 phases.

## Verification

```text
cargo test -p pp-app red_data --release
  red_data::tests::helpers_lookup_milestones_and_phases ... ok
  red_data::tests::location_key_matches_canonical_shape ... ok
  red_data::tests::phase_groups_flatten_back_to_milestones_in_order ... ok
  red_data::tests::milestones_have_length_49_and_no_duplicates ... ok
  test result: ok. 4 passed; 0 failed (200 filtered out)

cargo test -p pp-app dex_db --release
  dex_db::tests::red_gen1_species_aliases_resolve ... ok
  dex_db::tests::red_gen1_item_names_and_accents_resolve ... ok
  dex_db::tests::loads_rom_pokedex_moves_and_item_pockets ... ok
  test result: ok. 3 passed; 0 failed (201 filtered out)

cargo check -p pp-app --release
  Finished `release` profile [optimized] target(s) in 2.98s
  exit_code 0, 7 pre-existing warnings, 0 errors
```

`Pokemon Red GBC.zip` was not touched; no commit was made.
