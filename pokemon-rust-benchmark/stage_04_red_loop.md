# Stage 04 — Red harness loop + `red-splits` benchmark runner

- Status: **completed**
- Timestamp: `2026-12-22T20:59:13+09:00`
- Repo: `C:\Users\HP\Documents\GitHub\continual-harness`

## Summary

Implemented the state-only Pokemon Red harness loop and wired the
`red-splits` CLI to the Red split manifest. No vision/JEV models are loaded for
Red: the Emerald models are trained on 240x160 GBA frames and are invalid on
160x144 Red frames.

### A. `pokemon-red-rust/crates/pp-app/src/red_pilot.rs` (new)

- `RedPilot<'a>` holds `client: &'a ContinualHarnessClient`, public counters
  `steps`, `battles_seen`, `total_frames`, `last_location`, `last_badges`,
  `last_is_champion`, plus per-map exploration state
  (`visited`, `interacted`, `blacklist`, `used_warps` keyed by
  `red_location_key`), stuck tracking, and battle signature state.
- Public API:
  - `new(client) -> Self`
  - `completed_set(&self) -> Result<HashSet<String>>` (parses `GET /milestones`
    `milestones[]` entries with `completed` bool and `name`/`id`)
  - `step_once(&mut self, stage, milestone_epoch) -> Result<()>`
  - `run_until(&mut self, stage, targets, max_iters) -> Result<bool>`
    (loops `step_once`, checks `completed_set`, confirms completion at the end)
- Step logic (structured state only, defensive `.as_bool().unwrap_or(false)` etc.):
  - Battle: deterministic state-only policy over signature
    `(player current_hp, opponent current_hp, sum(player move_pp))`.
    Default A; unchanged >= 3 -> Down+A; unchanged >= 6 -> Right+A; fainted
    active with a live bench member -> A / Down+A switch attempt. Signature
    resets on change or battle end; `battles_seen` increments on false->true.
  - Dialog: when not in battle and `dialogue_detected.has_dialogue` or
    `dialog_text` non-empty, press A.
  - Overworld: `mcp_get_map_data` -> `RedMap` (grid, player x/y, warps x/y,
    objects x/y/sprite_name). Red walkable glyphs `. ~ D N O I *`; blocked
    `# t G W ! C B U ^ P = T`. Per-location visited/interacted sets. Nearest
    unvisited reachable walkable tile via BFS, else nearest reachable warp
    (prefers unused). Sends one direction with
    `post_action_timed(&[dir], "red_pilot_move", Some("fast"), Some(16), Some(12))`
    then `wait_queue_empty_hint(45_000, expected_frames)`. Interacts with
    adjacent `N`/`O`/`!` not yet in `interacted` by facing then pressing A.
    Resets local cursor on location change; on stuck (same position) blacklists
    the failed goal and falls back to another frontier goal / warp.
- Unit tests (5, no server required): walkability glyph classification,
  BFS/path-direction + unreachable goal + frontier/warp/blacklist selection,
  battle decision/signature over unchanged counters and fainted switch,
  milestone completion parsing, map-data parsing with missing fields.

### B. `run_red_splits` in `pokemon-red-rust/crates/pp-app/src/pilot.rs`

- Removed `PilotModels::load` and the Emerald split array from the Red runner.
- Fail-fast `client.health()` so an unreachable HTTP server returns `Err`
  (main exits 2).
- Loads `repo/PokemonRed-GBC/splits/red_splits.json` (`name`, `state`,
  `required`, `max_iters`). Per split: skips if `stage_filter` does not match;
  missing state file -> failed stage entry with `error: "missing_state"`;
  otherwise `reset_milestones()`, `load_state(state)`, 200 ms sleep,
  `RedPilot::new(&client)`, `run_until(name, &required, max_iters)`, missing
  list via `completed_set`, then records `steps`, `battles_seen`,
  `wall_clock_s`, `in_game_60fps_s` (`total_frames / 60`), `end_location`,
  `badges`, `is_champion`.
- Writes `repo/pokemon-red-rust/reports/red_rom_benchmark_report.json` with
  `schema: "red-rom-benchmark/1"`, `runner: "raon-pokepilot-red"`,
  `gpu_backend: "state-only (no vision/JEV)"`, `stages_passed`,
  `stages_total`, `all_passed`, `stages`.
- Prints `RUST RED SPLITS SUMMARY: {passed}/{total} -> {path}`; returns `Ok(0)`
  when all passed else `Ok(1)`. Never writes
  `emerald_rom_benchmark_report.json`.
- Old Emerald runner functions (`RustPilot`, etc.) remain compiled; only
  `#[allow(dead_code)]` was added to `PilotModels::load` and `RustPilot::new`
  to keep the pre-existing warning count unchanged.

### C. `pokemon-red-rust/crates/pp-app/src/main.rs`

- Added `mod red_pilot;` (existing `Cmd::RedSplits` already calls
  `pilot::run_red_splits`).

## Verification

```text
cargo test -p pp-app red_pilot --release
  red_pilot::tests::red_pilot_battle_decision_tracks_unchanged_signature ... ok
  red_pilot::tests::red_pilot_bfs_and_goal_selection_handles_unreachable_goal ... ok
  red_pilot::tests::red_pilot_parses_map_data_and_ignores_missing_fields ... ok
  red_pilot::tests::red_pilot_walkability_classifies_red_glyphs ... ok
  red_pilot::tests::red_pilot_parses_completed_milestones ... ok
  test result: ok. 5 passed; 0 failed; 204 filtered out
  EXIT=0

cargo test -p pp-app --release (full existing suite)
  test result: ok. 209 passed; 0 failed; 0 ignored; 0 filtered out

cargo check -p pp-app --release
  Finished `release` profile [optimized] target(s) in 3.01s
  EXIT=0, 7 pre-existing warnings, 0 errors
```

## Caveats

- No live Red server/ROM run was performed in this stage (`pokered.gbc` ROM is
  missing in the workspace); Stage 05 covers build, unit/mock tests and the live
  Red benchmark. The `red-splits` runner was verified to compile and its pure
  logic unit-tested; live HTTP paths are wired but not exercised here.
- `run_red_splits` passes the manifest's repo-relative `state` string to
  `/load_state` (same convention as the Emerald runner), so the server must run
  with the repo root as its working directory.
- `Pokemon Red GBC.zip` was not touched; no commit was made.
