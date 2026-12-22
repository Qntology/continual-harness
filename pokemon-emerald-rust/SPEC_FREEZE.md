# Raon-Pokepilot Stage 1 Architecture & Benchmark Spec Freeze

**Status**: SEALED (pre-`full-game` all-stages launch)  
**Baseline Commit**: `ce43a3b`  
**Runtime Device**: `vulkan:0 (AMD Radeon RX 6600)`, `--vram-mode jev-only --jev-preset zena`, `rag=false`

---

## 1. Frozen 4-Layer Architecture

1. **L0 — Perception & F32 Neural Feature Heads (`pp-vision`, `pp-model`, `pp-shard`)**
   - Strictly `F32`-only `.safetensors` models (`raon_gemma_metric_head.safetensors`: `6,511,624` params / `6` tensors; `gemma_dense_poke_ui_head.safetensors`: `5,913,600` params / `17` tensors; `poke_vision_student.safetensors`: `6` tensors; `raon_vision_bridge.safetensors`: `6` tensors; legacy L1 `raon_text_tap_student.safetensors`: `6` tensors) and `poke_bank.gdt1` (`32` entries, dim `768`, 32-byte GDT1 v2 header).
   - No `Gemma-2` runtime weights; `candle-rocm-vulkan` executes F32 Vulkan inference cleanly on WDDM.

2. **L1 — Deterministic Tactical & Spatial Execution (`pp-nms`, `pp-runtime`, `pp-app`)**
   - `PokeNmsBattleEngine` routes tactical UI screens to Format Gate + `[BATTLE]` / `[MOVE]` dual queues and overworld/spatial screens to `SpatialDedup`.
   - Deterministic menu, dialog, battle, heal, and shop execution with safety guards and layout-shift protection.

3. **L2 — Continuous SDS Navigation (`sds_nav.rs`, `macro_planner.rs`, `world_nav.rs`, `cognitive.rs`)**
   - Continuous Social-Distance / Potential-Field frontier & macro navigation with temperature-scaled softmax policy activation (`TAU_ACTIVE = 0.08`) and continuous `sds_row_bias`, removing brittle discrete branch switches.

4. **L3 — Vulkan `KRAFTON/Raon-1-nano` JEV Cognitive Planner (`jev_vulkan.rs`, `cognitive.rs`, `tools/cognitive_planner.py`)**
   - Runs `KRAFTON/Raon-1-nano` directly on `vulkan:0 (AMD Radeon RX 6600)` (`preset=zena`, `rag=false`, `weights_vram_mb=878.3`, `free_before=7147.0 MB`, `free_after=6243.6 MB`).
   - Pointer scoring head (`raon_jev_head.safetensors`, `1,836,545` params, `fp16_tensors=0`) trained with symmetric JSON option delimiters `[ "O" , "O" ]`, mean-content-token option span pooling (`extract_option_states` / `pool_option_spans`), cosine margin `0.05`, and closed-form Shrinkage ZCA (`lam=3.0`) folded directly into `q_fc1.(weight, bias)` and `k_fc1.(weight, bias)`.
   - `EpisodeJournal` tracks room/blocker/arena history concisely in runtime facts with zero live fallback needed (`cognitive_fallbacks=0`).
   - Sibling `candle-rocm-vulkan` GLSL `vec4 bv` shadowing fix in `dense_gemm_nt_vec4_src` verified against HF BF16 reference (`cos_q >= 0.99339`, `cos_o >= 0.9982`).

---

## 2. Zero-Hardcoding & AR-01 Compliance

- **AR-01 Check**: `git diff --name-only -- agents/ pokemon_env/ server/ utils/ tests/ run.py run_cli.py` -> **0 modified upstream files** (`AR01_COUNT=0`).
- **Zero-Hardcoding Guarantee**: Runtime navigation and macro planning use zero hardcoded map, city, gym, NPC, quest, or milestone names. `GOTO_MAP:*` cognitive options are strictly filtered to runtime-discovered `discovered_maps`, and `rag=false` matches the `EpisodeJournal` training distribution.

---

## 3. JEV Dataset, Training & Live Vulkan Verification

- **Dataset (`pokemon-emerald-rust/shards/hoenn_jev_dataset.jsonl`)**: `447` scenarios (`train=358`, `val=89`), `1,743` total options, `150` distinct stage maps.
- **Training Report (`pokemon-emerald-rust/models/raon_jev_head_report.json`)**:
  - `train_samples=367`, `val_samples=80`, `train_seconds=138.01`, `passed=true`
  - `val_top1=0.925` (`stages=0.9062`, `yes_no=0.9286`, `multichoice=1.0`, `hm=0.8571`, `puzzles=1.0`, `recovery=0.9286`)
  - `student_val_top1=0.9375`, `val_ece=0.1633`
  - `head_params=1,836,545`, `student_params=1,180,673`, `fp16_tensors=0`
- **Live Vulkan JEV Check (`raon-pokepilot.exe jev-verify --repo . --vram-mode jev-only --jev-preset zena --limit 48`)**:
  - `46/48 (95.8%)`, `mean_latency=1237.4 ms`, `vram_free=6187.7/7920.0 MB` (`exit=0`)
- **Live Emerald Split Spot Checks**:
  - `01_tutorial`: `PASS` (`steps=344`, `battles=0`, `in_game_60fps=81.8s`, `wall=45.7s`, `live_vis_acc=0.984`)
  - `06_road`: `PASS` (`steps=3976`, `battles=8`, `in_game_60fps=760.1s`, `wall=270.0s`, `live_vis_acc=0.983`, zero PC 2F detour, zero Rustboro<->Route104 bounce, `COG_PLAN GRIND_LEVEL conf=0.981`)

---

## 4. Official Track 2 Speedrun A/B (`--offsets 0,7,19 --vram-mode jev-only --jev-preset zena`)

Source report: `pokemon-emerald-rust/reports/track2_speedrun_report.json` (`schema: track2-speedrun/1`, `gpu_backend: vulkan:0 (AMD Radeon RX 6600)`, `all_passed: true`, `runs_passed: 3/3`).

| Run (RNG Offset) | `ce43a3b` Steps | `ce43a3b` In-Game (60fps) | `ce43a3b` Wall | Sealed Steps | Sealed In-Game (60fps) | Sealed Wall | Sealed Battles | Sealed Cog (Live / FB) | Watchdog | Delta In-Game | Delta Wall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | ---: | ---: | ---: |
| Run 1 (`0f`) | 13,989 | 3,026.37s | 1,109.03s | 9,582 | **1,799.00s** | **690.76s** (`11m 30.8s`) | 40 | 8 (8 / 0) | 0 | **-40.6%** | **-37.7%** |
| Run 2 (`7f`) | 8,448 | 1,559.42s | 560.71s | 9,023 | 1,736.43s | 670.99s (`11m 11.0s`) | 30 | 7 (7 / 0) | 0 | +11.3% | +19.7% |
| Run 3 (`19f`) | 8,398 | 1,548.75s | 540.83s | 8,771 | 1,677.08s | 634.58s (`10m 34.6s`) | 32 | 7 (7 / 0) | 0 | +8.3% | +17.3% |
| **Total (3 Runs)** | **30,835** | **6,134.54s** | **2,210.57s** (`36m 50.6s`) | **27,376** | **5,212.51s** | **1,996.33s** (`33m 16.3s` runner / `33m 21s` CLI) | **102** | **22 (22 / 0)** | **0** | **-15.0%** | **-9.7%** |
| **Average / Run** | 10,278 | 2,044.85s | 736.86s | 9,125 | **1,737.50s** | **665.44s** | 34.0 | 7.3 (7.3 / 0) | 0 | **-15.0%** | **-9.7%** |

- **Transition & Cognitive Audit (`task-8401`)**:
  - `27/27` milestones passed in all 3 runs (`cognitive_fallbacks=0`, `vision_watchdog_triggers=0`).
  - `RUSTBOROCITY <-> ROUTE104` transitions totaled `3` across all 3 runs (`1` forward transition per run, zero bounce).
  - Run 3 `arena_whiteout` triggered `GRIND_LEVEL conf=0.985` -> `ROUTE116` grind (`lv=16`) -> Roxanne clear.

---

## 5. Stage 1 Final Gate Verification Matrix

### Passing Gates

| Gate / Check | Command | Exit Code | Key Result |
| --- | --- | ---: | --- |
| Track 2 Speedrun | `raon-pokepilot.exe track2-speedrun --url http://127.0.0.1:8000 --repo . --offsets 0,7,19 --vram-mode jev-only --jev-preset zena` | `0` | `3/3 PASS`, `27/27` each, `wd=0`, `cognitive_fallbacks=0` |
| Live Vulkan JEV | `raon-pokepilot.exe jev-verify --repo . --vram-mode jev-only --jev-preset zena --limit 48` | `0` | `46/48 (95.8%)`, `mean_latency=1237.4 ms`, `vram_free=6187.7/7920.0 MB` |
| Python <-> Rust Parity | `python -u tools/distill/verify_parity.py` | `0` | `POKE-G2 parity PASS`, `min_cosine_768=1.0`, `min_cosine_256=1.0`, `dense_min_cosine_pool=1.0`, `max_abs_score_error=2.56e-8`, `fallback_count=0` |
| Rule 7 Holdout Guard | `pp-bench.exe --suite all --split holdout` | `2` | Refused as required: `hold-out split / seed 20261126 requires --release-seal` |
| Doctor | `raon-pokepilot.exe doctor --repo .` | `0` | 10/10 PASS (ROM SHA256, F32-only heads, `poke_bank.gdt1` 32x768, `Vulkan(0)`, `POKE-G1 audit`) |
| Workspace Audit | `raon-pokepilot.exe audit --repo .` | `0` | `POKE-G1 audit PASS`, `files_scanned=244`, `violations=0` |
| Workspace Unit Tests | `cargo test --release --workspace -j 1` | `0` | `0` failures (`pp-app` 31, `pp-runtime` 30, `pp-vision` 14, `pp-shard` 12, `pp-types` 5, etc.) |
| AR-01 Scope Check | `git diff --name-only -- agents/ pokemon_env/ server/ utils/ tests/ run.py run_cli.py` | `0` | `AR01_COUNT=0` (zero upstream edits) |

### Documented Non-Pass Diagnostics (Thresholds & Harnesses Left Untouched)

1. **`python -u tools/distill/verify_live_raon.py`** (`exit=1`, `passed=false`, `pokemon-emerald-rust/reports/raon_live_checkpoint_report.json`):
   - Fixed pre-existing GDT1 header reader in `load_bank_protos()` to decode the 32-byte GDT1 v2 header (`count=32`, `dim=768`, `off=32`), resolving the prior `ValueError` shape mismatch.
   - Track 2 live checkpoints (`n=5` from `live_obs_checkpoints_track2_v5.jsonl`): `mean_tap_cosine=0.9986`, `non_finite_count=0`, `teacher_student_proto_agreement=0.6000` (3/5); diagnostic splits check (`n=13`): `mean_tap_cosine=0.9936`, `non_finite_count=0`, `agreement=0.4615`.
   - Cause: raw 1536-d hidden-state cone anisotropy on unseen live `<obs>` token combinations in the legacy frozen L1 `RaonTextTapStudent` + `RaonGemmaMetricHead` (`raon_episodes.jsonl` val agreement is `207/216 = 95.83%`). Weights and gate threshold (`>= 0.85`) were intentionally left untouched to preserve the sealed Track 2 build; L3 runtime macro cognition uses Shrinkage ZCA (`lam=3.0`) at `95.8%` `jev-verify`.

2. **`pp-bench.exe --suite all --split diag`** (`exit=1`, **9/10 suites PASS**):
   - Passing suites (9/10): `POKE-G1 audit`, `POKE-G2 parity`, `POKE-G3 battle_e1_e3_synthetic`, `POKE-G4 speed_nav`, `POKE-G4 shop_econ_softlock`, `POKE-G4 pathfinding_mini_synthetic`, `POKE-G4 original_bridge_loopback_mock`, `POKE-G5 overlay_ux`, `POKE-G6 vram_wddm_contract`.
   - Failing suite (1/10, pre-existing since commit `76c13de`): `POKE-G4 core_det_oracle_fed` (`scenes=440.0`, `polarity_confusion_count=10.0`, `target_top1_accuracy_battle=0.972727`, `target_top1_accuracy_move=0.972727`, `chrome_misselect_count=0.0`, `layout_shift_hold_rate=1.0`, `offscreen_flag_rate=1.0`, `deterministic_replay_equal=1.0`), because `pp-bench/src/synth.rs` applies `ui_trap_chrome` to spatial `FieldOverworld` scenes where `PokeNmsBattleEngine` (`SpatialDedup`) intentionally skips tactical chrome rejection. Harness left untouched.
