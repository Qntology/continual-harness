# Stage 05 — Build, tests, mock smoke, live Red benchmark attempt

- Status: **completed** (`live_benchmark_status: "blocked_missing_rom"`)
- Timestamp: `2026-12-22T21:14:28+09:00`
- Repo: `C:\Users\HP\Documents\GitHub\continual-harness`
- Live benchmark: **NOT RUN** — `PokemonRed-GBC/pokered.gbc` is missing. The supplied
  `Pokemon Red GBC.zip` contains only `pokered.ips` + README, not a playable ROM.
  `Pokemon Red GBC.zip` was not touched.

## 1. Release builds (`cargo build --release -p pp-app`)

| Workspace | Command | Exit | Finished | Warnings | Binary | Size (bytes) | SHA-256 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `pokemon-emerald-rust` | `cargo build --release -p pp-app` | 0 | 2m 35s | 7 (pre-existing) | `pokemon-emerald-rust\target\release\raon-pokepilot.exe` | 15123968 | `e797176f42afa7fe93eb721b1db6ff25b6bb81f28307c7d47b71617725197e89` |
| `pokemon-red-rust` | `cargo build --release -p pp-app` | 0 | 52.70s | 7 (pre-existing) | `pokemon-red-rust\target\release\raon-pokepilot.exe` | 15172608 | `902de7dd72527a71aca8841cd0dbcb83e4fdf6d4bad3860c6c0d208dfc6591f9` |

Full build logs: `stage_05_build_emerald.log`, `stage_05_build_red.log`.

## 2. Tests (`cargo test --release --workspace -j 1`)

| Workspace | Exit | Passed | Failed | Ignored | Breakdown |
| --- | --- | --- | --- | --- | --- |
| `pokemon-red-rust` | 0 | **351** | **0** | 0 | pp-app 209, pp-bench 5, pp-bridge 6, pp-model 20, pp-nms 33, pp-overlay 10, pp-runtime 30, pp-shard 12, pp-types 12, pp-vision 14 |
| `pokemon-emerald-rust` | 0 | **340** | **0** | 0 | pp-app 198, pp-bench 5, pp-bridge 6, pp-model 20, pp-nms 33, pp-overlay 10, pp-runtime 30, pp-shard 12, pp-types 12, pp-vision 14 |

Logs: `stage_05_test_red.log`, `stage_05_test_emerald.log`.

Environment note: the first run of both suites with the machine default
`%TEMP%` (`C:\Users\HP\AppData\Local\Temp`) failed only
`pp-bridge::trace::tests::roundtrip_and_replay` with `os error 5` (access
denied creating `%TEMP%\pp_trace_test\t.jsonl`); this is a pre-existing test
present identically in both workspaces and unrelated to Red changes. Re-running
with `TEMP`/`TMP` pointed at a repo-local writable directory made the full
suites pass (351/0 and 340/0). Original failing-environment logs are kept as
`stage_05_test_red_default_temp_fail.log` and
`stage_05_test_emerald_default_temp_fail.log`.

## 3. CLI sanity

```text
> pokemon-red-rust\target\release\raon-pokepilot.exe red-splits --help
Usage: raon-pokepilot.exe red-splits [OPTIONS]

Options:
      --url <URL>      [default: http://127.0.0.1:8000]
      --repo <REPO>    [default: .]
      --stage <STAGE>
  -h, --help           Print help
```

Log: `stage_05_cli_help.log`.

## 4. Live prerequisite attempt (blocked)

Log: `stage_05_live_attempt.log`.

```text
> .venv\Scripts\python.exe tools\run_red_benchmark.py --check
[check] ROM      : MISSING C:\Users\HP\Documents\GitHub\continual-harness\PokemonRed-GBC\pokered.gbc
[check] manifest : OK C:\Users\HP\Documents\GitHub\continual-harness\PokemonRed-GBC\splits\red_splits.json
[check] binary   : OK C:\Users\HP\Documents\GitHub\continual-harness\pokemon-red-rust\target\release\raon-pokepilot.exe
[check] splits   : 00_init, 01_starter
exit_code: 2

> .venv\Scripts\python.exe tools\run_red_benchmark.py
PREREQUISITE FAILURE:
  - ROM missing: PokemonRed-GBC/pokered.gbc
    The supplied 'Pokemon Red GBC.zip' contains ONLY pokered.ips (an IPS patch)
    and README.txt -- no playable ROM.  Apply it to a clean US Pokemon Red/Blue
    ROM that you own:
      python tools/apply_red_ips.py --rom <clean-us-pokemon-red.gb>
exit_code: 2
```

Direct Red server start (`PYTHONUTF8=1`, `PYTHONIOENCODING=utf-8`,
`GAME_TYPE=red`, `PYTHONPATH=<repo>`,
`.venv\Scripts\python.exe -m server.app --game red --port 8010 --no-ocr`,
waited 15 s; process exited on its own):

```text
Game type: red
...
Starting Fixed Simple Pokemon Emerald Server
...
Failed to initialize emulator: ROM not found at PokemonRed-GBC/pokered.gbc
Failed to initialize emulator
```

**Concrete live blocker:** `Failed to initialize emulator: ROM not found at PokemonRed-GBC/pokered.gbc`.

## 5. Mock smoke test (no ROM)

- Mock server: `.venv\Scripts\python.exe tools\mock_red_server.py --port 8011` (started, `/health` OK, stopped after run).
- Command: `pokemon-red-rust\target\release\raon-pokepilot.exe red-splits --url http://127.0.0.1:8011 --repo .` (from repo root, both splits, no `--stage` filter).
- Result: **exit 0, 2/2 passed**, no protocol/format fixes needed.

```text
[RUST RED SPLIT 00_init] PASS steps=16 battles=0 in_game_60fps=7.5s wall=0.0s missing=[]
[RUST RED SPLIT 01_starter] PASS steps=16 battles=0 in_game_60fps=7.5s wall=0.0s missing=[]
RUST RED SPLITS SUMMARY: 2/2 -> .\pokemon-red-rust\reports\red_rom_benchmark_report.json
exit_code: 0
```

Log: `stage_05_mock_smoke.log`. Generated report copied to
`mock_red_benchmark_report.json`; the mock-generated
`pokemon-red-rust/reports/red_rom_benchmark_report.json` was **deleted** so no
mock result can be mistaken for a live benchmark. No live Red benchmark report
exists.

## 6. What the user must provide next

1. A clean US Pokemon Red (or Blue) ROM file (`.gb`, ~1 MiB) that you own.
2. From the repo root run:
   `python tools/apply_red_ips.py --rom <path-to-clean-us-rom.gb>`
   which applies the supplied `pokered.ips` patch and writes
   `PokemonRed-GBC/pokered.gbc`.
3. Then run `.venv\Scripts\python.exe tools\run_red_benchmark.py` for the real
   live benchmark.
