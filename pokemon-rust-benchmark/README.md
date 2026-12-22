# Pokemon Rust benchmark — Emerald rename + Red port

Goal: rename `custom-rust` → `pokemon-emerald-rust`, copy that logic to
`pokemon-red-rust` with the harness loop adapted to Pokemon Red, and run the
Red benchmark like the Emerald benchmark.  All stage work + records were
handled sequentially by OpenCode (`subagent_opencode`), one stage per agent.

## Stage records

| Stage | Work | Status | Record |
| --- | --- | --- | --- |
| 01 | Rename `custom-rust` → `pokemon-emerald-rust`, update 1001 refs in 128 files | completed | [stage_01_rename.md](stage_01_rename.md) |
| 02 | Copy → `pokemon-red-rust`, own paths, `GameTitle::Red`, `RedSplits` CLI | completed | [stage_02_copy.md](stage_02_copy.md) |
| 03 | Red milestones (49) / phase groups / dex aliases / split fixtures | completed | [stage_03_red_data.md](stage_03_red_data.md) |
| 04 | State-only `RedPilot` loop + manifest-driven `run_red_splits` | completed | [stage_04_red_loop.md](stage_04_red_loop.md) |
| 05 | Release builds, full tests, mock smoke (2/2), live attempt | completed — **live blocked: ROM missing** | [stage_05_build_benchmark.md](stage_05_build_benchmark.md) |

Machine records: `stage_XX_*.json`; raw logs: `stage_05_*.log`.
Stage 05 mock report: [mock_red_benchmark_report.json](mock_red_benchmark_report.json)
(**mock data, not a live result** — the live report was deliberately removed).

## What exists now

- **`pokemon-emerald-rust/`** — the original `custom-rust` (git-mv'd, 444 files,
  all internal/external path references updated).  Release binary builds and
  its full test suite passes (340 tests).
- **`pokemon-red-rust/`** — full copy of the Emerald logic with its own paths
  and Red identity:
  - `crates/pp-app/src/red_data.rs` — `RED_MILESTONES` (49, exact order from
    `pokemon_red_env/red_emulator.py`), `RED_PHASE_GROUPS` (12), helpers.
  - `crates/pp-app/src/red_pilot.rs` — `RedPilot` **state-only** harness loop:
    reads `game.is_in_battle`, `game.battle_info`, `game.dialogue_detected` /
    `dialog_text`, `player.location/position`, `game.badges`, and
    `/mcp/get_map_data` grid; deterministic battle button policy, dialog
    advance, BFS frontier exploration, NPC/item/sign interactions, warp goals.
    No vision/JEV models are used for Red (those Emerald heads were trained on
    240x160 GBA frames and are invalid on 160x144 Red frames).
  - `run_red_splits` — reads `PokemonRed-GBC/splits/red_splits.json`, resets
    milestones, loads each split state, runs `RedPilot`, and writes
    `pokemon-red-rust/reports/red_rom_benchmark_report.json`
    (schema `red-rom-benchmark/1`).
  - `crates/pp-app/src/dex_db.rs` — Gen1 name aliases + accent folding.
  - `knowledge/red/RED_HARNESS_NOTES.md` — Red state/legend/milestone notes.
  - CLI: `raon-pokepilot.exe red-splits --url <URL> --repo <REPO> [--stage <NAME>]`.
- **`PokemonRed-GBC/splits/`** — two split fixtures from the two existing
  savestates + `red_splits.json` manifest:
  - `00_init` ← `pokered.gbc.state`; required
    `GAME_RUNNING, PALLET_TOWN, OAKS_LAB, STARTER_OBTAINED`.
  - `01_starter` ← `red_init.zip` `checkpoint.state`; required
    `ROUTE_1 … PEWTER_GYM, BOULDER_BADGE`.
  - More mid-game start states are needed to add the other phases (the
    12-phase grouping is already in `RED_PHASE_GROUPS`).
- **`tools/apply_red_ips.py`** — applies the supplied `Pokemon Red GBC.zip`
  (it contains only `pokered.ips` + README, not a ROM) to a clean US
  Red/Blue ROM the user owns → `PokemonRed-GBC/pokered.gbc`.
- **`tools/run_red_benchmark.py`** — prerequisite check → start
  `python -m server.app --game red` → run `red-splits` → print report summary.
  `--check` only validates prerequisites.
- **`tools/mock_red_server.py`** — protocol mock (no ROM) used to smoke-test
  the Red runner end-to-end.

## Verification

- `cargo build --release -p pp-app`: **pass** in both workspaces
  (red binary 15,172,608 B sha256 `902de7dd…6591f9`; emerald 15,123,968 B
  sha256 `e797176f…5197e89`).
- `cargo test --release --workspace -j 1`: **red 351 passed / 0 failed**;
  emerald 340 passed / 0 failed.  (With default `%TEMP%`, the pre-existing
  `pp-bridge::trace::tests::roundtrip_and_replay` hit os error 5; re-run with
  a repo-local TEMP/TMP passed everything — logs kept.)
- Mock smoke: `red-splits` against `mock_red_server.py` → exit 0, **2/2
  splits passed** (`00_init`, `01_starter`, 16 steps each, missing=[]).
- **Live Red benchmark: BLOCKED.** `PokemonRed-GBC/pokered.gbc` is missing.
  The supplied zip is an IPS colourisation patch, not a ROM.  Server attempt
  fails with `Failed to initialize emulator: ROM not found at
  PokemonRed-GBC/pokered.gbc`.  See [stage_05_live_attempt.log](stage_05_live_attempt.log).

## Next commands (once a clean US Pokemon Red/Blue ROM is available)

```powershell
# 1) apply the user's IPS patch to the clean ROM -> PokemonRed-GBC/pokered.gbc
.venv\Scripts\python.exe tools\apply_red_ips.py --rom C:\path\to\clean-pokemon-red.gb

# 2) run the live Red benchmark (starts the Red server, runs red-splits)
.venv\Scripts\python.exe tools\run_red_benchmark.py

# or attach to an already-running Red server:
pokemon-red-rust\target\release\raon-pokepilot.exe red-splits --url http://127.0.0.1:8000 --repo . --stage 01_starter
```

Mock-only smoke test (no ROM):

```powershell
.venv\Scripts\python.exe tools\mock_red_server.py --port 8011
pokemon-red-rust\target\release\raon-pokepilot.exe red-splits --url http://127.0.0.1:8011 --repo . --stage 00_init
```

## Lead notes / caveats

- `crates/pp-overlay/assets/dock.js` was missing from HEAD and blocked the
  build (`include_str!` in `hygiene.rs`).  A minimal local-only dock script
  (F12 + 350ms debounce, no network/eval) was added to both copies and
  `.gitignore` got explicit exceptions for the two `dock.js` files (root
  `*.js` rule otherwise ignores them).
- No commit was made; all changes are staged in the working tree.
- The Red loop is a first state-only version: unit + mock tested, **not yet
  live-validated** because of the missing ROM.  The live benchmark report
  `pokemon-red-rust/reports/red_rom_benchmark_report.json` does not exist.
- `Pokemon Red GBC.zip` was left untouched.

## Stage 06–07 update

- **ROM verdict:** the user-supplied `Pokemon Red.gb` is byte-identical to
  `Pokemon - Red Version (USA, Europe).gb` — 1,048,576 bytes, title
  `POKEMON RED`, header checksum `0x91e6` valid, cart type `0x13`, CGB flag
  `0x00` (DMG), SHA-256 `5ca7ba01…59af96b7b`.  `tools/apply_red_ips.py`
  applied `pokered.ips` (3958 records) to produce a CGB ROM (flag `0xC0`,
  checksum `0x4f99`, SHA-256 `cc1a058e…33c0f1e8`), but the server failed to
  boot it: `Failed to initialize PyBoy: Loading state which *is not* CGB-mode,
  but PyBoy *is* in CGB mode!` — `red_emulator.py` auto-loads the DMG
  `pokered.gbc.state`.  Resolution: patched ROM kept as
  `PokemonRed-GBC/pokered_gbc_patched.gbc`, clean DMG ROM copied to
  `PokemonRed-GBC/pokered.gbc`; boot check passed (`/health` 200, `/state` =
  RedsHouse2f `(3,6)`, party 0, not in battle).  Records:
  [stage_06_rom_validation.md](stage_06_rom_validation.md).
- **What was fixed:** (1) Windows `mgba` import stub in `tools/red_stubs/mgba/`
  + `tools/run_red_benchmark.py` `PYTHONPATH` (fixes `/mcp/get_map_data`
  `ModuleNotFoundError`); (2) Gen1 door warps need an extra outward/blocked
  press (`outward_direction`, `warp_retry_directions`, exit-try block with
  `just_entered` guard); (3) `RED_WALKABLE_CHARS` no longer treats `N`/`O` as
  walkable, interaction targets also come from `map.objects` adjacency;
  (4) dialog detection also uses `game_state == "dialog"` (works with
  `--no-ocr`); (5) `visited`/`used_warps` recorded before the exit-try early
  return.  `cargo test -p pp-app red_pilot --release`: 6 passed.  Red binary
  SHA-256 `B8800943…F97FEA15` (15,155,200 bytes).  Records:
  [stage_07_live_benchmark.md](stage_07_live_benchmark.md).
- **Current live status: NOT completed.** Milestones reached:
  `GAME_RUNNING`, `PALLET_TOWN`, `OAKS_LAB`; split `00_init` is partial
  (missing `STARTER_OBTAINED`) and `01_starter` never ran.  The run aborted at
  OaksLab `(5,3)` in the rival dialog (`BLUE: Gramps! I'm fed up with ...`)
  after ~250 A presses with `error: queue wait timeout after 45000ms (len=0)`
  (exit 1).  No live report
  `pokemon-red-rust/reports/red_rom_benchmark_report.json` was produced.

## Stage 08 update

**Live status: 11/11 splits passed**, from the bedroom to the Hall of Fame. This supersedes the "NOT completed" status above. See
[stage_08_live_pass.md](stage_08_live_pass.md).
