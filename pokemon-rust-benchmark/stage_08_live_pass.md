# Stage 08 — Live Red benchmark, bedroom to Hall of Fame

- Date: 2026-12-23
- Result: **11/11 splits passed**, all 49 milestones.
- Report: `pokemon-red-rust/reports/red_rom_benchmark_report.json`
- Binary SHA-256: `2721928fb24d4e91dc946e8dc74c4b28e8bd0ab8592571b7409dbb15fb0fee8a`

| Split | Result | Decisions | Battles | Game time | Wall |
| --- | --- | ---: | ---: | ---: | ---: |
| `00_init` | PASS | 128 | 0 | 1 min | 2 s |
| `01_starter` | PASS | 2,544 | 81 | 60 min | 68 s |
| `03_cerulean` | PASS | 3,904 | 122 | 89 min | 113 s |
| `04_vermilion` | PASS | 1,248 | 9 | 25 min | 27 s |
| `05_lavender` | PASS | 1,008 | 22 | 23 min | 32 s |
| `06_celadon` | PASS | 1,232 | 12 | 25 min | 30 s |
| `07_fuchsia` | PASS | 3,248 | 58 | 68 min | 86 s |
| `08_saffron` | PASS | 1,488 | 8 | 25 min | 35 s |
| `09_cinnabar` | PASS | 1,456 | 25 | 23 min | 44 s |
| `10_viridian` | PASS | 1,328 | 8 | 18 min | 35 s |
| `11_league` | PASS | 10,576 | 262 | 221 min | 257 s |

`00_init` and `01_starter` start from the supplied states and keep their original
limit of 3,200 decisions. The other nine start where the previous split ended
(`--save-next`). Their limits are new: 12,000, and 25,000 for `11_league`, the
values the Emerald runner uses. There is no `02` split: `01_starter` already
covers Pewter City.

## One uninterrupted game

`PokemonRed-GBC/splits/red_full_game.json` plays from the bedroom to the Hall of
Fame without loading a state. Idling a few frames at the start changes the luck.

| Idle frames | Result | Decisions | Game time | Wall |
| ---: | --- | ---: | ---: | ---: |
| 0 | PASS | 26,208 | 9.0 h | 11.0 min |
| 41 | PASS | 25,344 | 8.9 h | 10.5 min |
| 113 | PASS | 27,808 | 9.5 h | 11.4 min |

## How it works

1. `tools/red_fast_server.py`: uncapped PyBoy, one lock around the emulator, no
   stale map cache, on-screen text and live floor tiles in `/state`.
2. `red_world.rs`: route planner over all maps (warps, connections, ledges,
   spinners, elevators, holes, locked doors, trees, water) and a boulder solver.
3. `red_pilot.rs`: battles, menus, teaching moves, shopping, healing, switches.
4. `knowledge/red/world_graph.json`: maps, moves and types read from the ROM.
5. `knowledge/red/story_guide.json`: the story order as data.

## Limits

- **The story order is a hand-written walkthrough.** It names the places, people,
  items and training levels. The Rust code itself contains no such names. The run
  shows that the harness can execute the story, not that it can discover it.
- No vision or JEV model takes part, unlike Emerald.
- The emulator stands still while the pilot decides, so equal input gives equal
  runs.
- One Charizard does nearly all the fighting. It usually loses to the Elite Four
  or the champion several times before winning.
- The stock `CHAMPION` milestone fires on entering the champion's room.
  `11_league` also requires the Hall of Fame (`guide_to_end`).

## Commands

```powershell
.venv\Scripts\python.exe tools\scout\build_red_world_graph.py
.venv\Scripts\python.exe tools\run_red_benchmark.py
```
