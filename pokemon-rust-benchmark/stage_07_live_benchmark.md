# Stage 07 — Live Red benchmark attempts + RedPilot fixes

- Status: **completed** (`live_benchmark_status: "blocked_queue_timeout_oakslab_dialog"`)
- Timestamp: `2026-12-22T22:40:19+09:00`
- Repo: `C:\Users\HP\Documents\GitHub\continual-harness`
- Live benchmark: **NOT COMPLETED** — the live `red-splits` run aborted at the
  OaksLab rival dialog with `queue wait timeout after 45000ms (len=0)` (exit
  code 1). No `pokemon-red-rust/reports/red_rom_benchmark_report.json` was
  produced.

## 1. Attempt history and fixes (in order)

### Attempt 1 — `/mcp/get_map_data` failed: `No module named 'mgba'`

- Error: `ModuleNotFoundError: No module named 'mgba'` raised from
  `utils.state_formatter` -> `pokemon_env.enums` -> `pokemon_env.memory_reader`
  which imports `mgba` (the mGBA wheel has no Windows build).
- Fix: added import-time stub package
  `tools/red_stubs/mgba/__init__.py` and `tools/red_stubs/mgba/_pylib.py`
  (`ffi = None`, `lib = None`); `tools/run_red_benchmark.py` now sets the server
  `PYTHONPATH` to `tools/red_stubs;<repo>`.
- Result: `/mcp/get_map_data` returned success (RedsHouse2f grid 8 rows,
  player `(3, 6)`, 1 warp).

### Attempt 2 — stuck at RedsHouse1f (2,7)↔(3,7) LEFT/RIGHT ping-pong

- Symptom: ~1155 actions, location never left `RedsHouse1f`.
- Root cause: Gen 1 door warps need an extra outward press — a walk onto the
  door tile ends with the button released, so `ExtraWarpCheck` is skipped.
- Fix in `pokemon-red-rust/crates/pp-app/src/red_pilot.rs`:
  - added `outward_direction()` and `warp_retry_directions()`;
  - added an exit-try block in `step_once` that presses the outward / blocked
    direction while on a warp tile (and outward on border tiles for map
    connections), skipped for one step after a map change via `just_entered`.
- Verified live: RedsHouse1f `(2,7)` + DOWN -> PalletTown `(5,5)`; later reached
  PalletTown.

### Attempt 3 — stuck at RedsHouse1f (5,3) pressing DOWN ~1638 times into Mom

- Root cause: BFS treated `N` (NPC) and `O` (pokeball) grid tiles as walkable.
- Fix in `red_pilot.rs`:
  - `RED_WALKABLE_CHARS` changed from `".~DNOI*"` to `".~DI*"`;
  - interaction targets now also come from `map.objects` adjacency (so
    pokeballs/NPCs drawn on `#` tiles can be faced + A'd);
  - walkability unit test updated; new test
    `red_pilot_door_warp_outward_direction` added.

### Attempt 4 — stuck in Mom's dialog with `--no-ocr`

- Root cause: with `--no-ocr`, `dialogue_detected.has_dialogue` is forced false.
- Fix: dialog detection also treats `st["game"]["game_state"] == "dialog"` as
  dialogue.
- Result: pilot left the house -> `PALLET_TOWN` milestone completed -> explored
  PalletTown -> entered OaksLab (`OAKS_LAB` milestone completed).

### Additional fix — warp bookkeeping before early return

- `visited` / `used_warps` are now recorded before the exit-try block returns
  early (previously a used door was never marked used -> loop
  PalletTown↔RedsHouse1f).

### Attempt 5 (final run) — queue timeout at OaksLab rival dialog

- State: OaksLab `(5, 3)`, dialog `BLUE: Gramps! I'm fed up with ...`; the pilot
  sends A.
- After ~250 A actions the server stops completing actions and the client
  aborts:
  `error: queue wait timeout after 45000ms (len=0)` (exit code 1).
- Screenshot observed at that point: text box `BLUE: Gramps! I'm fed up with`.
- Logs: `pokemon-rust-benchmark/stage_07_live_benchmark.log` (last run output,
  UTF-16LE), `pokemon-rust-benchmark/red_server.log` (server stdout/stderr of
  the last run; action loop ends at step 276).

## 2. Verification

- `cargo test -p pp-app red_pilot --release` (in `pokemon-red-rust`):
  **6 passed, 0 failed** (5 prior tests + new
  `red_pilot_door_warp_outward_direction`).
- Red release binary after fixes:
  `pokemon-red-rust/target/release/raon-pokepilot.exe`,
  15,155,200 bytes,
  SHA-256 `B8800943EC160D1F24128E88434989D412E16960A7859684F65493BBF97FEA15`.

## 3. Live benchmark status

| Item | Result |
| --- | --- |
| Split `00_init` | **partial / NOT passed** |
| Milestones completed | `GAME_RUNNING`, `PALLET_TOWN`, `OAKS_LAB` |
| Missing from `00_init` required | `STARTER_OBTAINED` |
| Split `01_starter` | never ran |
| Report `pokemon-red-rust/reports/red_rom_benchmark_report.json` | not produced |
| Abort reason | `queue wait timeout after 45000ms (len=0)` at OaksLab dialog (exit 1) |

Required `00_init` set: `[GAME_RUNNING, PALLET_TOWN, OAKS_LAB, STARTER_OBTAINED]`.

## 4. Files changed (uncommitted, staged with git add)

- `pokemon-red-rust/crates/pp-app/src/red_pilot.rs` — fixes above.
- `tools/run_red_benchmark.py` — server `PYTHONPATH` includes `tools/red_stubs`.
- `tools/red_stubs/mgba/__init__.py`, `tools/red_stubs/mgba/_pylib.py` — new
  Windows `mgba` import stub.
- `pokemon-rust-benchmark/STAGE_LOG.md`, `README.md`, stage 06/07 records.
- New logs: `stage_06_boot_server.log`, `stage_06_boot_server.err.log`,
  `stage_06_live_benchmark.log`, `stage_07_live_benchmark.log`,
  `red_server.log` (force-added; `*.log` is gitignored).
- `PokemonRed-GBC/pokered.gbc` and `pokered_gbc_patched.gbc` remain gitignored.
- User ROM/zip files were not touched and not git-added.
