# Pokemon Red Harness Notes

Concise reference for the Red harness loop (state JSON, ASCII map legend,
milestones/phases, and differences from Emerald). Sources:
`pokemon_red_env/red_memory_reader.py`, `pokemon_red_env/red_emulator.py`,
`pokemon_red_env/red_map_reader.py`, `server/app.py`.

## State JSON shape (`/state` / `get_comprehensive_state`)

Top-level keys: `visual`, `player`, `game`, `map`, plus `/state` envelope
fields `milestones`, `location_connections`, `step_number`, `status`,
`action_queue_length`.

- `visual`: `{ "screenshot": <PIL/removed in HTTP response>, "screenshot_base64": "...", "resolution": [160, 144] }`.
- `player`:
  - `position`: `{ "x": int, "y": int }` (tile coordinates).
  - `location`: map name string (e.g. `"PalletTown"`, `"RedsHouse2f"`, `"OaksLab"`).
  - `facing`: `"down" | "up" | "left" | "right"`.
  - `name`: player name string.
  - `party`: list of party Pokemon dicts (also exposed as `game.party`):
    - `species_id` (Gen 1 internal species ID, **not** Pokedex number),
      `species_name`, `nickname`, `level`, `current_hp`, `max_hp`,
      `status` (`"OK" | "PAR" | "FRZ" | "BRN" | "PSN" | "SLP(n)"`),
      `types` (1-2 type names), `attack`, `defense`, `speed`, `special`
      (Gen 1 unified Special), `moves` (4 names, `"NONE"` for empty slots),
      `move_pp` (4 ints).
- `game`:
  - `money`: int (BCD decoded), `party`: same list as `player.party`.
  - `game_state`: `"title" | "battle" | "dialog" | "overworld"`.
  - `is_in_battle`: bool (`wIsInBattle` at `0xD057` is non-zero).
  - `battle_info`: `null` when not in battle; otherwise:
    - `in_battle`: `true`, `battle_type`: `"wild" | "trainer"`,
      `is_trainer_battle`: bool, `is_capturable`: bool, `can_escape`: bool,
      `player_pokemon`: party slot dict or `null`,
      `opponent_pokemon`: `{ species_id, species, level, current_hp, max_hp,
      hp_percentage, status, types, moves, move_pp, ... }`.
  - `dialogue_detected`: `{ "has_dialogue": bool, "confidence": float, "reason": "gen1_text_progress + vram_border_check" }`.
  - `dialog_text`: decoded dialog string when `has_dialogue` is true, else `null`
    (disabled when server runs with `--no-ocr`).
  - `badges`: list of earned badge names in bit order (`bit 0 = Boulder`):
    `["Boulder", "Cascade", "Thunder", "Rainbow", "Soul", "Marsh", "Volcano", "Earth"]`.
  - `items`: list of `{ "item_id": int, "name": str, "quantity": int }`
    (Gen 1 bag slots, max 20; names from `pokemon_red_env/data/item_names.json`,
    e.g. `POKé BALL` / `POKéDEX`).
  - `item_count`: int, `pokedex_caught`: int, `pokedex_seen`: int,
    `time`: always `null` (Gen 1 has no RTC).
  - `progress_context`: `{ badges_obtained, badge_names, party_size,
    has_pokedex, is_champion, visited_locations, flags, party_levels,
    party_species }`; `flags` includes `badge_01..badge_08`, `has_pokedex`,
    `is_champion`, and `visited_<city>` entries.
- `map` (from Red's own memory map reader, `red_map_reader.py`):
  - `tiles`, `tile_names`, `metatile_behaviors`, `metatile_info` (each cell has
    `id`, `behavior`, `collision`, `elevation`, `passable`,
    `encounter_possible`, `surfable`), `traversability`, `object_events`.
  - `visual_map`: ASCII map string from `format_map_for_llm(radius=7)`,
    `map_source`: `"red_map_reader"`, `red_whole_map`: whole-map data dict.

## Red ASCII map legend (`server/app.py`)

```text
I=player  .=walkable  #=wall  ~=grass  W=water  D=door
t=cuttable tree  G=Card Key gate  !=sign  ?=hidden item  O=pokeball
N=NPC(blocked)  ↓/←/→=jump ledge
C=counter  *=spinner stop  B=bookshelf  U=trash
^=display/blueprint  P=computer  ==bench  T=TV/machine
```

(Emerald's legend differs: `P=player .=walkable #=blocked ~=grass D=door
S=stairs/warp I=item N=NPC(blocked)`.)

## Differences vs Emerald

- **Screen**: 160x144 Game Boy resolution (Emerald: 240x160 GBA).
- **Buttons**: no `L`/`R` shoulder buttons; server rejects them for Red. Valid
  buttons: `A`, `B`, `START`, `SELECT`, `UP`, `DOWN`, `LEFT`, `RIGHT`, `WAIT`.
- **No porymap**: server skips porymap/porymap visual-map branches when
  `game_type == "red"` and uses `red_map_reader` (`visual_map`,
  `map_source: "red_map_reader"`, `red_whole_map`) instead. There are no
  porymap `connections` for Red and `location_connections` stays empty; map
  data has no `map.porymap` block.
- **No RTC**: `game.time` is always `null`.
- **Gen 1 mechanics**: unified `special` stat (no Sp. Atk/Sp. Def split), no
  abilities/natures/held items, 15 types (no Dark/Steel/Fairy), species IDs in
  RAM are internal Gen 1 IDs rather than Pokedex numbers, and species/item
  names use Gen 1 spellings (`GYARDOS`, `FARFETCH`, `NIDORAN M/F`, `POKé BALL`,
  `ELIXER`, ...). `Gen3DexDb` has fallback aliases for these.
- **Dialog detection**: two-signal check (`wTextProgress` register + VRAM
  tilemap border tiles), decoded from the 20x18 VRAM tilemap; Emerald uses
  OCR/dialog state differently.
- **Milestones**: 49 Red milestones in 12 phases (see below) vs Emerald's
  `CANONICAL_GYM1_MILESTONES`.
- **ROM/state**: server expects `PokemonRed-GBC/pokered.gbc` (git-ignored; bring
  your own clean US/EU ROM).

## Milestones and phases

`RED_MILESTONES` order (49) and `RED_PHASE_GROUPS` (12) live in
`pokemon-red-rust/crates/pp-app/src/red_data.rs`:

| Phase | Milestones |
| --- | --- |
| `00_init` | `GAME_RUNNING`, `PALLET_TOWN`, `OAKS_LAB`, `STARTER_OBTAINED` |
| `01_viridian` | `ROUTE_1`, `VIRIDIAN_CITY`, `ROUTE_2`, `VIRIDIAN_FOREST` |
| `02_pewter` | `PEWTER_CITY`, `PEWTER_GYM`, `BOULDER_BADGE` |
| `03_cerulean` | `ROUTE_3`, `MT_MOON`, `CERULEAN_CITY`, `CERULEAN_GYM`, `CASCADE_BADGE` |
| `04_vermilion` | `ROUTE_5`, `VERMILION_CITY`, `SS_ANNE`, `VERMILION_GYM`, `THUNDER_BADGE` |
| `05_lavender` | `ROUTE_9`, `ROCK_TUNNEL`, `LAVENDER_TOWN` |
| `06_celadon` | `CELADON_CITY`, `CELADON_GYM`, `RAINBOW_BADGE`, `ROCKET_HIDEOUT`, `POKEMON_TOWER` |
| `07_fuchsia` | `FUCHSIA_CITY`, `FUCHSIA_GYM`, `SOUL_BADGE` |
| `08_saffron` | `SAFFRON_CITY`, `SILPH_CO`, `SAFFRON_GYM`, `MARSH_BADGE` |
| `09_cinnabar` | `CINNABAR_ISLAND`, `CINNABAR_GYM`, `VOLCANO_BADGE` |
| `10_viridian` | `VIRIDIAN_GYM`, `EARTH_BADGE`, `ROUTE_23`, `VICTORY_ROAD` |
| `11_league` | `INDIGO_PLATEAU`, `ELITE_FOUR_LORELEI`, `ELITE_FOUR_BRUNO`, `ELITE_FOUR_AGATHA`, `ELITE_FOUR_LANCE`, `CHAMPION` |

Helpers: `red_milestone_index(name) -> Option<usize>`,
`red_phase_for(name) -> Option<&'static str>`,
`red_location_key(raw) -> String` (uppercase alphanumeric canonical key,
same shape as `LiveMapData::canonical_key`).

## Benchmark splits

`PokemonRed-GBC/splits/red_splits.json` defines eleven splits up to the Hall of
Fame (see `pokemon-rust-benchmark/stage_08_live_pass.md`). The first two:
`00_init` (requires `GAME_RUNNING`, `PALLET_TOWN`, `OAKS_LAB`,
`STARTER_OBTAINED`) and `01_starter` (requires `ROUTE_1` through
`BOULDER_BADGE`), each with `max_iters: 3200`. See
`PokemonRed-GBC/splits/README.md` for sources and SHA-256 hashes.
