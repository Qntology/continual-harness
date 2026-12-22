# Pokemon Red benchmark split fixtures

Starting savestates for the Red `red-splits` harness loop. The manifest is
[`red_splits.json`](red_splits.json) (`schema: red-splits-manifest/1`).

| Split | State file | Source | Size (bytes) | SHA-256 |
| --- | --- | --- | ---: | --- |
| `00_init` | `PokemonRed-GBC/splits/00_init/00_init.state` | Byte copy of tracked `PokemonRed-GBC/pokered.gbc.state` | 167640 | `c4ec7e3e439a51af0cd7b6b33458ab92747cdf5d25ad9555b0532ee1e10a1ed8` |
| `01_starter` | `PokemonRed-GBC/splits/01_starter/01_starter.state` | Byte-exact extract of `checkpoint.state` from `PokemonRed-GBC/red_init.zip` | 167640 | `0dfb32d0ef19700c16b3579bac9ee91eb18c5458a1e94d78573a96da9a853a0f` |

## Sources

- `PokemonRed-GBC/pokered.gbc.state` is the tracked fresh state (also
  SHA-256 `c4ec7e3e439a51af0cd7b6b33458ab92747cdf5d25ad9555b0532ee1e10a1ed8`);
  `splits/00_init/00_init.state` is a byte-exact copy of it.
- `PokemonRed-GBC/red_init.zip` contains
  `20260326_235655_autonomous_autonomous_objective_creation_create_init/checkpoint.state`
  (extracted byte-exact to `splits/01_starter/01_starter.state`). Per its
  `milestones_progress.json`, `GAME_RUNNING`, `PALLET_TOWN`, `OAKS_LAB`, and
  `STARTER_OBTAINED` are completed; the next required milestones are
  `ROUTE_1` through `BOULDER_BADGE`.

## Required milestones

- `00_init`: `GAME_RUNNING`, `PALLET_TOWN`, `OAKS_LAB`, `STARTER_OBTAINED` (max 3200 iterations).
- `01_starter`: `ROUTE_1`, `VIRIDIAN_CITY`, `ROUTE_2`, `VIRIDIAN_FOREST`, `PEWTER_CITY`, `PEWTER_GYM`, `BOULDER_BADGE` (max 3200 iterations).

## Adding more splits

More splits require real mid-game savestates captured from an actual run
(`GAME_RUNNING` onward through the remaining phases). A ROM
(`PokemonRed-GBC/pokered.gbc`) is currently missing, so new states cannot be
generated here yet; do not fabricate or synthesize split states.
