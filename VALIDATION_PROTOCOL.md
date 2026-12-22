# Current Stage Validation Protocol

Last updated: 2026-12-20 06:27 KST

## 1. Purpose

This document is the working reference for validating the **current** `continual-harness` working tree.
It separates present evidence from the historical Antigravity clear ledger.

Model/policy changes and per-stage diagnostics are tracked separately in:

- `MODEL_DEVELOPMENT_WORKFLOW.md` (mandatory order: data → candidate → refit → freeze → test)
- `TRAINING_DISTILLATION_MATRIX.md` (all model/distillation components and GPU coverage)
- `MANUAL_REVIEW_PROTOCOL.md` (multi-layer, cross-stage 1-minute review)
- `MODEL_IMPROVEMENT_LOG.md`
- `pokemon-emerald-rust/reports/model_improvement_ledger.jsonl`
- `STAGE_DIAGNOSTIC_CHECKLIST.md`

## 1.1 Two-track validation (Track D / Track R)

`HARNESS_ISOLATION_CONTRACT.md` is the first authority. Validation runs in one of two
explicit tracks:

- **Track D — Stage-Isolated Dev & Canary (default for development).** For a single-stage
  bottleneck fix or a single model candidate. Track D does **not** overwrite
  `frozen_model_set.json` or `stage_clear_counts.json`; official clears are preserved.
  Required before a patch is accepted: `cargo test -p pp-app`, `cargo test -p pp-model`,
  `cargo test --release -p pp-app`, the targeted postmortem replay (FAIL → PASS or the
  predicted decision change), and static stage-canary parity with zero unintended flips on
  non-target stages. Track D results are recorded as `dev_verified_stages` and never enter
  `official_clear_pct`.
- **Track R — Release Seal 50x Validation.** Entered only when the Track D patch set is
  complete and every offline slice/canary gate has passed. Freeze a new
  `frozen_model_set.json`, reset official counts to zero, then run Group A → Group B → Group C
  with 50x turbo, 3 workers, `--shared-jev on`, `--exclude-cleared 0`, `--watchdog-seconds 0`
  and the 60-second multi-layer review. Only fresh reports with `passed=true` and
  `vision_watchdog_triggers=0` count.

The all-or-nothing reset wording in sections 2 and 7 below applies to Track R. Track D never
invalidates existing official clear evidence; it also never adds to it.

## 2. Clear reset (important)

### Reset decision

- Antigravity cumulative clears are **not** accepted as current-stage clears.
- `pokemon-emerald-rust/reports/parallel/stage_clear_counts.json` is a **historical ledger only**.
- The current validation baseline is recorded in:
  `pokemon-emerald-rust/reports/parallel/current_validation_baseline.json`
- At reset, every stage `stage_01` through `stage_09` is `unverified`.
- Historical `cleared_stage_XX.state`, old logs, and old clear counts are retained for archaeology,
  but they are not proof of a current clear.

### What counts as a current clear

A stage is marked `verified_clear` only when all of the following hold:

1. The run uses the current release binary and current runtime model set.
2. The run starts from that stage's normal start checkpoint, not a diagnostic/Fly checkpoint.
3. The run is launched through the 50x turbo server path.
4. The run is no-cheat, no-Fly, no-RAM-injection, and has no stage-specific runtime branch.
5. A fresh `pokemon-emerald-rust/reports/parallel/stage_XX.json` is produced **after the reset**.
6. That report has `passed=true` and `vision_watchdog_triggers=0`.
7. The corresponding trace/log is retained for review.

`stage_03.json` from 10:29 on 2026-12-19 predates the current release binary and later source
changes, so it is **not** a current clear.

### Historical ledger handling

At user request, `stage_clear_counts.json` was reset to **all zeros** on 2026-12-19. A backup of the
pre-reset values is retained outside the repository at
`C:\Users\lp\AppData\Local\Temp\opencode\stage_clear_counts_before_zero_reset.json`.
The runner may increment this file from zero after new clears, but current validation decisions
must still use fresh per-stage reports and the baseline file, not the cumulative count alone.

## 3. Mandatory 50x turbo and parallel test policy

### 50x setting

`tools/fast_server.py` is the mandatory launcher for stage validation.

- Active action bursts: mGBA `video.frameskip = 49` (the 50x turbo path).
- Idle periods: `frameskip = 7`.
- Burst end / captured end frames: `frameskip = 0` for lossless frames.
- This is **not a constant 50x at every instant**; it is a 50x turbo burst mode with lossless
  end-frame handling.
- `tools/run_parallel_stages.py` starts one such 50x WSL server per worker port.

Do not use a normal non-turbo server for final stage validation.

### Parallel groups

Final regression runs must be parallel, not one-off single-stage runs:

| Group | Stages | Workers | Emulator ports | Shared JEV port |
|---|---|---:|---|---:|
| A | `stage_01,stage_02,stage_03` | 3 | 8001-8003 | 8765 |
| B | `stage_04,stage_05,stage_06` | 3 | 8011-8013 | 8766 |
| C | `stage_07,stage_08,stage_09` | 3 | 8021-8023 | 8767 |

`stage_01` starts from `00_init/00_init.state`, targets the first badge, and uses a per-stage
`max_iters=12000` override because the full Track 2 segment is longer than one gym stage.

Each group uses `--shared-jev on`. A shared JEV server is a single-threaded request loop, so
requests within a group are serialized. Separate JEV servers per group avoid one nine-stage queue.

### Commands

```powershell
# Group A
python -u tools/run_parallel_stages.py --mode stages --stages stage_01,stage_02,stage_03 --workers 3 --base-port 8001 --max-iters 5000 --exclude-cleared 0 --shared-jev on --jev-port 8765

# Group B
python -u tools/run_parallel_stages.py --mode stages --stages stage_04,stage_05,stage_06 --workers 3 --base-port 8011 --max-iters 5000 --exclude-cleared 0 --shared-jev on --jev-port 8766

# Group C
python -u tools/run_parallel_stages.py --mode stages --stages stage_07,stage_08,stage_09 --workers 3 --base-port 8021 --max-iters 5000 --exclude-cleared 0 --shared-jev on --jev-port 8767
```

`--exclude-cleared 0` is mandatory so historical counts cannot skip a stage.

### Process hygiene

- Never launch a second runner against a port already in use.
- Before a new group, verify there is no stale `run_parallel_stages.py`, `raon-pokepilot.exe stage-run`,
  `trace_stage_state.py`, or `fast_server.py` process for that group.
- One stage must have exactly one runner child, one game process, one emulator server, and one tracer.
- A failed parallel stage may be rerun alone for diagnosis, but the final regression gate remains the
  parallel 50x run.
- Do not start final validation while a model candidate is still training. Baseline-only runs may
  be used for explicitly labeled diagnostics, but they are not final validation and must not be
  presented as such. Finish the model set first, then run all three groups with that fixed set.

### One-minute manual review (no automatic watchdog)

The assistant checks running stages and performs the official multi-layer review on a unified
**60-second cadence**, deciding every minute whether to continue, stop, or fix a stage. The
runner's optional `--watchdog-seconds` auto-stopper is **disabled by default** and is not used
for final validation.

Every status update and review must also report progress percentages using the definitions in
`HEADLESS_PROGRESSION_ACCELERATION.md`: `공식 클리어 진행도 = verified_clear_stages / 9 * 100`
(primary, only fresh frozen-set reports) and `현재 실행 진행도` (secondary, mean of per-stage
badge/champion progress). Targeted development replays are labeled non-official and never
increase the official percentage.

Manual review is multi-layer and cross-stage, not log-tail-only. The full protocol and review
record schema are in `MANUAL_REVIEW_PROTOCOL.md`. Each pass checks:

- process/infra, visual perception, RAM state, map/terrain/objects, SDS, JEV, learned policies,
  and evaluation
- current map/position and recent movement
- party/HP/PP/items/money/badges changes
- battle/dialog state
- repeated action sources and `STALL_DIAG`
- `COG_PLAN` selected option and confidence; JEV `GOTO_MAP` must remain advisory
  and must not set the SDS macro target
- the same failure signature across all stages in the group
- trace/log/RAM/map evidence before declaring a bottleneck

Each pass appends `pokemon-emerald-rust/reports/parallel/manual_reviews.jsonl`.

Development-only manual play is logged separately by `tools/manual_play_session.py` under
`pokemon-emerald-rust/reports/manual/<session>/`. It records input execution, before/after RAM, screenshots,
UI predictions, map/warps/objects, party/items/money/badges, battle/dialog state, and improvement
hints. These records never count as final clear evidence and must not be mixed into harness traces.

No automatic timer/watchdog stops a stage. The review itself is mandatory: when the strict
no-progress 3-strike rule or any trigger in `MANUAL_REVIEW_PROTOCOL.md` section 2.1 fires, the
reviewer must record `decision=stop` and immediately execute the stop/postmortem/fix/restart
cycle. A real battle or RAM-backed dialog is protected, but "step count increased" or revisiting
known houses/maps is not meaningful progress and does not justify another `continue` review.

## 4. Current implementation baseline

### Build and tests

- Release binary: `pokemon-emerald-rust/target/release/raon-pokepilot.exe`
- Binary timestamp: 2026-12-20 09:25:24 KST
- `cargo test -p pp-app`: 150/150 passed
- `cargo test -p pp-model`: 20/20 passed
- `cargo test --release -p pp-app`: 150/150 passed
- Frozen model set: `pokemon-emerald-rust/reports/parallel/frozen_model_set.json`

### Active JEV model and reduced authority

The active JEV is the restored 1,132-row model. JEV no longer owns routine navigation:

- automatic periodic/cold-start `cap_change` orientation calls are disabled
- routine `GOTO_MAP` is advisory only and cannot set the SDS macro target
- recovery-only exception: `stall`/`blocked` events may export a JEV map target to help SDS escape
- JEV SDS row advice is scaled by `JEV_SDS_ADVISORY_SCALE=0.5`
- SDS owns map/local-navigation choice; neural perception/indoor policies keep their roles
- JEV remains responsible for semantic Yes/No decisions and event-driven recovery advice

| Model | val_top1 | student_val_top1 | yes_no | Status |
|---|---:|---:|---:|---|
| Active 1,132-row model | 0.9471 | 0.9760 | 0.9833 | active, advisory only |
| Earlier 1,552-row candidate | 0.8832 | 0.9244 | 0.9833 | rejected |
| Strict map-disjoint 1,552-row candidate | 0.7949 | 0.7179 | 0.9630 | rejected |

Active model files:

- `pokemon-emerald-rust/models/raon_jev_head.safetensors`
- `pokemon-emerald-rust/models/raon_jev_student.safetensors`
- `pokemon-emerald-rust/models/raon_jev_head_report.json`

### Runtime navigation changes under validation

- Runtime object reconstruction for script-moved NPCs.
- Cached-map recovery when a transient Porymap refresh fails.
- Loop-aware cognitive candidate ranking: previous map remains available but is deprioritized.
- SDS line-of-sight NPC interaction and local exploration arbitration.
- Shop attendants must stand on walkable/`N` tiles.
- False UI recovery falls through to menu/sidestep after one B attempt.
- Unbox recovery includes stale `blocked_obj_tiles` in its blocker predicate.
- Empty-party dialog advancement requires RAM dialog text; bright-floor white-box false positives
  no longer drive the intro `model_dialog_a` loop.
- Empty-party active-world map dropouts wait for map recovery instead of being treated as a
  title/cutscene and receiving A/Start input.
- The map-dropout wait requires RAM location and cached Porymap keys to match, so title/intro
  save-preview RAM locations do not suppress dialog input.
- Real dialog evidence is RAM text, battle, or a strong visual signature
  (`dialog_wait_spinner` score >= 0.80 plus bottom-box geometry). White-box-only bright floors
  no longer enter dialog recovery or the B-escape loop.
- Empty-party wall sweep and `SWEEP_ROOM` recovery are disabled after `CLOCK_SET`; pre-clock
  clock discovery remains allowed.
- Routine JEV `GOTO_MAP` remains advisory; only SDS `stall`/`blocked` recovery may export a map target.
- No stage-specific runtime branches are allowed.

### Incidental artifact regeneration note

A `--help` invocation reached scripts that execute their main routine instead of argparse help.
This rebuilt `live_emerald_frames_v4.npz` and retrained `poke_tile_vision.safetensors`
(`val_top1=0.9732`, `dewford_gym_val_top1=0.9818`). Current stage validation runs with
`PP_USE_SLAM` off, so the regenerated tile-vision model is loaded but not used for navigation.
The regeneration is recorded in `current_validation_baseline.json`.

## 5. Evidence and logging

Each stage should retain:

- `stage_XX.log`: `TRACE`, `NAV_DEBUG`, `COG_PLAN`, `VIS_BATTLE`, `STALL_DIAG`.
- `stage_XX.json`: pass/fail report.
- `stage_XX_trace.jsonl`: read-only detailed state/action trace.
- `stage_XX_trace.log`: tracer process output.

`tools/trace_stage_state.py` records:

- map, position, money, badges, battle state, dialog
- party species/level/HP/status/moves/PP
- full inventory and key items
- progress flags and visited locations
- map source, warps, static objects, runtime objects, local ASCII terrain
- action source tags such as `model_nav_obj`, `model_nav_edge`, `model_dialog_a`,
  `model_indoor_policy`, `model_battle_move`, `model_shop_buy_potion`, `model_evo_a`

`tools/summarize_stage_trace.py` summarizes map transitions, battle episodes, economy changes,
party progression, and action-source counts.

### Logging limits

The trace is read-only and does not affect gameplay, but it is not a complete causal proof:

- Exact move-choice scores are not logged; PP/HP deltas and button directions provide evidence.
- Shop transactions are inferred from money/inventory deltas unless the action source names the item.
- `progress_context` has badges, visited locations, and selected flags, not every script flag.
- A* internal tile-rejection reasons are not yet emitted.

## 6. Mid-review at reset

### Current stage 02 diagnostic (stopped for repair)

The diagnostic run was stopped after the loop was confirmed. It is not a clear.

- Reached Dewford Town / Dewford Town Hall with the restored JEV model.
- Bottleneck signature:
  - `DEWFORDTOWNHALL` oscillates around `(4,3) -> (1,3) -> (0,3)`.
  - Alternates between `shop:DEWFORDTOWNHALL:2,4` interaction and the exit warp.
  - `m_proto=shop_safe_buy_single`, money 4300, potions 1.
  - `STALL_DIAG` reached 420 same-map iterations.

### Confirmed root cause

A runtime object scan can place a false object on a wall/counter tile. The old
`is_shop_counter_attendant` checked only facing direction and surrounding wall geometry, so a
wall-tile false object could mint a fake `ShopCounter` candidate. `has_shop_counter` then made the
whole building a shop/service facility. Shop urgency (`shop_safe_buy_single`, money 4300, one
potion) repeatedly selected that false counter, while service-exit logic selected the real exit,
producing the two-goal oscillation.

This is not a missing HM, missing quest item, or terrain-pathfinding failure.

### General fix (no stage-specific branch)

`is_shop_counter_attendant` now requires the attendant's own tile to be walkable or `N` before
considering counter geometry. Real clerks still satisfy the existing counter checks; false objects
on `#` wall tiles cannot create a shop.

Regression test:

- `world_nav::axis1_live_ram_tests::shop_counter_rejects_false_runtime_object_on_wall_tile`
- Verifies a real walkable-tile clerk is accepted and a wall-tile false object is rejected.

### Additional repair: false UI B-loop

The next diagnostic run exposed an earlier, independent loop in `RUSTBOROCITYFLAT12F`:

- Vision reported `modal_confirm`, but there was no dialog text or white dialog box.
- The unbox recovery path pressed `B` on every iteration at the same tile.
- `model_unbox_b` repeated without changing the screen, so the run never reached Dewford.

General fix: `unbox_should_press_b` now allows at most one B attempt for the same map/tile/UI
signature. On the next unbox, control falls through to the existing menu recovery and sidestep
logic instead of B-spamming forever.

Regression test:

- `pilot::battle_tests::unbox_false_ui_falls_through_to_sidestep_after_repeated_b`

### Additional repair: stale object tiles blocked all SDS candidates

The next `stage_02` diagnostic entered Rustboro Gym, exhausted local interactions, and then
reached `goal=None`. The unbox recovery condition checked virtual obstacles, blocked moves,
blocked edges, and blocked borders, but **not `blocked_obj_tiles`**. Stale runtime object tiles
could therefore leave SDS with zero candidates while the recovery branch did not fire.

General fix: `DynamicWorldGraph::has_clearable_blockers()` now includes `blocked_obj_tiles`, and
the pilot unbox path uses that single predicate. This keeps the recovery condition aligned with
all transient blocker sets.

Regression test:

- `world_nav::axis1_live_ram_tests::clearable_blockers_include_stale_object_tiles`

### Additional repair: false visual-dialog A/B loops

The next parallel run exposed the same class of false-UI loop in three places:

- `stage_01`: Professor Birch's Lab, `model_dialog_b_escape` repeated.
- `stage_02`: Petalburg City Mart, `model_dialog_b_escape` repeated.
- `stage_03`: Mauville Pokemon Center, `model_dialog_a` repeated at a heal target.

There was no RAM dialog text. Some bright mart/center floors also satisfied the white-box
heuristic, so visual dialog classification alone drove A/B input forever. The dialog recovery path
now receives a sidestep candidate whenever RAM text is absent. White-box false positives get a
longer grace period than other visual dialogs, then step off the tile. Real dialogs with RAM text
keep the normal A/B path.

Regression test:

- `pilot::battle_tests::false_visual_dialog_sidesteps_instead_of_button_spam`

### Escape route and destination

- Immediate escape: reject the false shop candidate, let SDS select the real south exit warp, and
  leave Dewford Town Hall for Dewford Town. The exit is chosen by the normal warp/edge logic, not
  a hardcoded coordinate.
- Next destination: resume the macro route to Dewford Gym and defeat Brawly.
- Stage 02 clear condition: `target_badges=2` with a fresh post-reset `stage_02.json` showing
  `passed=true` and `vision_watchdog_triggers=0`.

### Current verified clears

After the 2026-12-20 10:40-10:47 KST Group A run on manifest `ff81778e…101c0a`:
`stage_03` is `verified_clear` (badges=3, steps=1755, vision_watchdog_triggers=0) → official
**1/9 (11.1%)**. `stage_01` was stopped under the mandatory map-pair trigger (Brendan House
1F↔2F loop) and its postmortem is
`pokemon-emerald-rust/reports/postmortems/20261220_1047_stage01_brendanhouse_1f2f_warp_pingpong/`.
`stage_02`, `stage_04`..`stage_09` remain `unverified`.

## 7. Next work order

1. [done] Stop the looping `stage_02` diagnostic and preserve its trace.
2. [done] Confirm the Dewford Hall false-shop root cause from trace and map objects.
3. [done] Add the general walkable-attendant guard and regression test.
4. [done] Rebuild release and pass the 136-test debug suite.
5. Rerun `stage_02` through the 50x runner and verify the shop/exit loop is gone.
6. Run the three parallel groups: `01~03`, `04~06`, and `07~09`.
7. Update `current_validation_baseline.json` only from fresh post-reset reports.
8. Append confirmed bottlenecks and fixes to `bottleneck_journal.jsonl`.
