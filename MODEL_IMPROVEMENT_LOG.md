# Model Improvement Log

Last updated: 2026-12-20

This is the human-readable index for model and policy changes. The mandatory workflow,
machine-readable ledger, and per-stage diagnostic checklist are:

- `MODEL_DEVELOPMENT_WORKFLOW.md`
- `TRAINING_DISTILLATION_MATRIX.md`
- `MANUAL_REVIEW_PROTOCOL.md`
- `pokemon-emerald-rust/reports/model_improvement_ledger.jsonl`
- `STAGE_DIAGNOSTIC_CHECKLIST.md`

Each entry records the artifact, data/change, validation result, status, and evidence path.
Statuses are `active`, `rejected_rolled_back`, `regenerated_not_used_by_current_navigation`,
`dataset_rebuilt_no_ui_head_retrain`, or `active_pending_50x_validation`.

## 1. Active runtime artifacts

| Component | Active artifact | Data / version | Validation | Status |
|---|---|---|---|---|
| JEV head | `raon_jev_head.safetensors` | 1,132-row active dataset; SHA256 `A8355A11...313E3D` | `val_top1=0.9471`, `yes_no=0.9833` | active, advisory only |
| JEV student | `raon_jev_student.safetensors` | same active JEV generation; SHA256 `5E93B4BD...63B95` | `student_val_top1=0.976` | active, advisory only |
| Indoor policy | `raon_indoor_policy.safetensors` | previous 1,132-sample policy; SHA256 `F9B5D5EF...3A514` | `unseen_val_top1=0.8805`, OOD abstain `1.0` | active, restored |
| Tile vision | `poke_tile_vision.safetensors` | 1,798 frames; SHA256 `6964C05D...FC5DAF` | `val_top1=0.9732`, Dewford Gym `0.9818` | regenerated, not used with SLAM off |
| UI head | `gemma_dense_poke_ui_head.safetensors` | SHA256 `D5D61D00...F5D90E` | scene `0.995049`, crop `0.993907` | active baseline, not retrained here |
| Vision student | `poke_vision_student.safetensors` | SHA256 `1DB63BEF...D36567D` | patch cos `0.746926`, gram cos `0.950884` | active baseline, not retrained here |

## 2. JEV changes

### Active: Yes/No label and option-order correction

- Fixed word-boundary YES/NO labeling and script-control-flow label extraction.
- Trained both `[YES, NO]` and `[NO, YES]` orders instead of a small YES-only sample.
- Active report: `pokemon-emerald-rust/models/raon_jev_head_report.json`
- Result: `yes_no=0.9833`, overall `val_top1=0.9471`, `student_val_top1=0.976`, `passed=true`.

### Rejected: 420 world-graph examples + map-fold holdout

- Dataset: `pokemon-emerald-rust/shards/hoenn_jev_dataset.jsonl` — 1,552 scenarios / 7,427 options.
- Added 420 atlas-derived world-graph routing examples.
- Added map-fold holdout and `world_graph_val_top1` to `train_raon_jev_head.py`.
- Candidate report: `pokemon-emerald-rust/reports/jev1552_candidate_report.json`
- Result: `val_top1=0.8832`, `student_val_top1=0.9244`, `world_graph_val_top1=0.7209`,
  `yes_no=0.9833`, `recovery=0.7857`, `passed=false`.
- Action: rejected and restored the active 1,132-row model. The candidate report is retained;
  the candidate weights were overwritten during rollback.

### Rejected: strict map-disjoint 1,552-row candidate

- Rebuilt splits so every canonical map and every Yes/No option-order variant is fold-atomic.
- Candidate report: `pokemon-emerald-rust/reports/jev1552_map_disjoint_candidate_report.json`
- Result: `train_top1=0.9820`, `val_top1=0.7949`, `student_val_top1=0.7179`,
  `world_graph_val_top1=0.7093`, `hm=0.2727`, `recovery=0.0`, `passed=false`.
- Action: rejected and restored the active 1,132-row JEV head/student. Candidate weights are
  retained outside the repository under `Temp/opencode/jev_map_disjoint_candidate`.

### Runtime role reduction: SDS/NN primary, JEV advisory

- Removed automatic periodic/cold-start `cap_change` JEV orientation calls. JEV is now queried
  only for actual semantic/recovery events.
- Routine `GOTO_MAP` decisions no longer export a JEV-selected map target to SDS; they
  contribute only a confidence-scaled frontier advisory row.
- Recovery-only exception: when SDS itself is `stalled` or `blocked`, JEV may export a map
  target to help it escape. This is the only situation where a JEV macro target is allowed.
- All JEV SDS advisory row weights use `JEV_SDS_ADVISORY_SCALE=0.5`.
- Yes/No remains a JEV semantic decision; map choice, local movement, healing, shop, and gym
  behavior remain under SDS/NN control.
- Regression: `cognitive::tests::jev_goto_map_is_advisory_and_never_exports_a_macro_target`.
- Status: `active_pending_50x_validation`.

## 3. Indoor policy changes

### Rejected: 1,229-sample runtime-matched vision policy

- Added 97 stage-02 Fly trajectories and rebuilt prompts to the runtime 15x9 vision format.
- Backup: `C:\Users\lp\AppData\Local\Temp\opencode\vision_indoor_policy`
- SHA256: `B43982B333E9DDB30000C274CEEB89C264D6BB2F6DE79BE20456E8551F965725`
- Live result: gym-exit navigation regressed.
- Action: rejected.

### Rejected: map-disjoint and map-invariant retraining

- `indoor_map_disjoint_candidate_report.json`: random-row split was replaced by a
  canonical-map holdout (`FORTREECITYGYM`, `LAVARIDGETOWNGYMB1F`, `EVERGRANDECITYHALL1`).
  Result: `id_map_val_top1=0.0599`, `unseen_val_top1=0.4654`, `passed=false`.
- `indoor_map_invariant_candidate_report.json`: map token/bigram weights were set to zero
  to force terrain-only transfer. Result: `train_top1=0.7978`, `id_map_val_top1=0.2007`,
  `unseen_val_top1=0.4442`, `passed=false`.
- A map-dropout experiment (`p=0.5`, `indoor_map_dropout_candidate_report.json`) improved
  `id_map_val_top1` to `0.3239` and kept known-map fit at `0.9951`, but OOD abstain fell
  to `0.8008` and `unseen_val_top1` to `0.4231`; it was also rejected.
- All three candidates were rejected and the previous 1,132-sample policy was restored.
  Runtime map hash weights remain `4.5 / 2.0`.

### Active: previous 1,132-sample policy restored

- Artifact: `pokemon-emerald-rust/models/raon_indoor_policy.safetensors`
- Backup source: `C:\Users\lp\AppData\Local\Temp\opencode\pre_fly_retrain_indoor`
- SHA256: `F9B5D5EF3060AF40CA1519F79E15EE5F1AF0C1ABACDFF84E548F817F9CC3A514`
- Report: `unseen_val_top1=0.8805`, `unseen_val_hi80_acc=0.9239`, OOD abstain `1.0`, `passed=true`.

## 4. Vision and tile artifacts

### Live v4 dataset rebuilt with source-disjoint validation

- `pokemon-emerald-rust/shards/live_emerald_frames_v4.npz`
- 1,934 frames = 596 v3 base + 1,338 added; 329 validation frames.
- v3 contiguous capture runs and whole UI source-image tags are split-atomic.
- Field frames receive wider brightness/contrast augmentation to reduce bright-floor false UI.
- `tools/distill/audit_split_leakage.py` verifies 250 source groups have no train/val overlap.
- Four singleton UI classes still lack a source-disjoint real-image holdout and are reported
  separately instead of being presented as validated unseen-source classes.

### UI candidate training interruption (no model impact)

- The first 30-epoch source-disjoint UI run was terminated by the shell's 900-second limit
  after reaching epoch 10 (`scene_top1=0.9115`, `crop_top1=0.9228`).
- The script exports only after the final epoch, so the run wrote no candidate weights or
  report. The active UI head/student remained the restored baseline.
- This was an execution-timeout interruption, not a validation failure.
- Relaunched the same 30-epoch run with a 3,600-second limit. Evidence:
  `pokemon-emerald-rust/reports/model_improvement_ledger.jsonl`.
- A later CPU candidate process also disappeared after epoch 10 with no exported artifact;
  the active baseline hash remained unchanged. The cause was not established and is recorded
  as `aborted_unknown_no_artifact`.
- DirectML UI-head forward/backward at batch 128 measured about 2.82x faster than CPU on the
  RX 6600. Device-safe VHA initialization, batched calibration, and batched evaluation were
  added after the first GPU attempts exposed VHA and 4GB-VRAM issues.
- A 1-epoch DirectML end-to-end smoke test exported successfully. A 30-epoch candidate
  reached epoch 30 but hit calibration VRAM OOM before export; batched norm/pooled calibration
  fixed the OOM.
- The previous training script's default was 80 epochs. The active baseline report does not
  record its epoch count, so the exact baseline epoch is unconfirmed. The 10-epoch budget was
  our choice, not the historical default.
- Epochs 10/20/30 had the same overall scene metric, so the low source-disjoint score is not
  explained by epoch count alone. The 80-epoch candidate also failed:
  `ui_source_val_top1=0.6934`, `modal_cancel_no=0.0`, `shop_safe_buy_single=0.0`.
- Both 10-epoch and 80-epoch source-disjoint candidates were rejected and the active baseline
  was restored. The failure is class/source coverage and overfitting, not epoch count.
- DirectML fallback removal (power-iteration spectral norm, non-lerp AdamW, device-safe VHA)
  improved the local batch-128 microbenchmark to about 3.55x CPU. The GPU training path is
  retained for future data collection/retraining.

### Tile vision regenerated

- `poke_tile_vision.safetensors` and its report were regenerated at 12:30:48.
- `val_top1=0.9732`, walk-vs-block `0.9759`, door recall `0.9488`, NPC recall `0.9342`,
  Dewford Gym `0.9818`.
- Current stage validation has `PP_USE_SLAM` off, so this model is loaded but not used for navigation.
- The regeneration is recorded as an incidental baseline change, not a validated improvement.

## 5. Non-model runtime fixes

These are rule/state-estimation fixes, not neural model improvements:

| Area | Change | Validation status |
|---|---|---|
| Runtime objects | Reconcile Porymap objects with runtime `object_events`; save-block fallback when canonical object events are empty | pending full regression |
| Cached map | Reuse same-map Porymap snapshot with current RAM player coordinates on transient refresh failure | pending full regression |
| Cognitive candidates | Keep previous map available during loops but deprioritize it | pending full regression |
| Shop guard | Reject shop attendants on wall/counter tiles | unit test passed; 50x validation pending |
| False UI recovery | After one B attempt on the same map/tile/UI, fall through to menu/sidestep | unit test passed; 50x validation pending |
| False visual dialog | Without RAM text/white box, sidestep after repeated visual-dialog turns | unit test passed; 50x validation pending |
| Warp false-UI blocker | A failed warp push with only visual white-box evidence no longer counts as a real UI interrupt; the edge can be marked blocked instead of looping | unit test passed; 50x validation pending |
| Stale object blockers | Include `blocked_obj_tiles` in unbox recovery predicate | unit test passed; 50x validation pending |
| Validation watchdog | Automatic watchdog disabled by default; manual 1-minute review during tests only | active protocol |

## 6. Antigravity reference (historical)

Antigravity used a failure-driven distillation loop:

- Teachers: `EmbeddingGemma-2`, `Raon-1-nano`.
- Students/heads: `poke_vision_student`, `gemma_dense_poke_ui_head`, `raon_vision_bridge`,
  `raon_gemma_metric_head`, `raon_text_tap_student`.
- Data: synthetic UI scenes + real live frames + DAgger/Fly trajectories.
- v3 had 596 real frames; v4 added UI frames and later early/mid-game bag screens.
- Battle-vs-dialog confusion was addressed with bottom Row-3 contrast data; the
  `BATTLE_ARENA_TOP` feature was removed after grass false positives.
- Double-battle handling required both vision HUD detection and battle target logic.
- Visual SLAM and a new indoor policy were tried, then rolled back after live regressions.
- Some fixes used RAM/luma/Porymap guards rather than pure vision. Those were useful for
  stabilization but are not counted as neural recognition improvements.

## 7. How to append a new improvement

1. Add one JSON object to `pokemon-emerald-rust/reports/model_improvement_ledger.jsonl`.
2. Include `component`, `change`, `status`, `artifacts`, `data`, `validation`, and `evidence`.
3. Record SHA256 for model artifacts when possible.
4. Preserve rejected reports; do not overwrite the only copy of a candidate report.
5. Distinguish model changes from SDS/rule/state-estimation changes.
6. Mark live-validation status separately from offline metrics.
7. Update `current_validation_baseline.json` only after fresh post-reset stage reports.

## 8. Overfitting audit and split repair

- JEV Yes/No option-order variants were split across train/val in 47 of 124 groups.
  The repaired candidate split made variants and canonical maps fold-atomic.
- UI v4 had 68 source tags with augmentations on both sides of the old split.
  The repaired dataset has 250 source groups with zero train/val overlap.
- The active indoor policy has `train_top1=1.0` versus `unseen_val_top1=0.8805`; this is a
  real generalization gap, not proof of robust map transfer.
- The old UI baseline evaluated on the repaired split is a contaminated reference because
  its training run saw those source images. It is not used as a clean A/B baseline.
- `tools/distill/audit_split_leakage.py` is the required pre-training integrity gate.

## 9. Current validation state

- Clear counts were reset to zero; `stage_03` has one recorded post-reset clear, all others are 0.
- A premature baseline-only Group A diagnostic was started while the UI candidate was still
  training. It was stopped and is not a final validation result.
- `stage_03` was stopped after a Mauville Pokemon Center 2F warp/UI loop; `stage_01/02` were
  then stopped to keep the validation model set consistent. Clear counts were not changed.
- Final 50x validation waits until the UI candidate and final all-source refit are complete.
- Current runtime JEV is the restored 1,132-row model with reduced advisory authority.
- The strict map-disjoint 1,552-row JEV candidate is rejected.
- Current indoor policy is the restored 1,132-sample model. Map-disjoint, map-invariant,
  and map-dropout retraining candidates were all rejected.
- UI head source-disjoint 10/80-epoch candidates were rejected and the active baseline
  restored. DirectML training is retained for future data collection/retraining.
- Frozen model set: `pokemon-emerald-rust/reports/parallel/frozen_model_set.json`.
- Empty-party intro dialog advancement now requires RAM dialog text; bright-floor white-box
  false positives can no longer hold the agent in a `model_dialog_a` loop.
- Empty-party active-world map dropouts now wait for map recovery instead of being treated as
  title/cutscene input; this addresses the Route 101 transient-map loop.
- The wait now requires RAM location and cached Porymap keys to match, so title/new-game dialog
  can still advance even when RAM exposes save-data location.
- Dialog entry now uses strong visual evidence (`dialog_wait_spinner` score >= 0.80 plus
  bottom-box geometry) in addition to RAM text/battle; white-box-only bright floors no longer
  drive dialog/B-escape loops.
- Added `tools/manual_play_session.py` and `MANUAL_PROGRESSION_ANALYSIS.md` for development-only
  direct play. Manual logs are separated from harness traces and include input execution,
  RAM/UI/map before-after evidence, screenshots, outcomes, and improvement hints.
- Empty-party wall sweep and `SWEEP_ROOM` recovery are now disabled after `CLOCK_SET`; pre-clock
  clock discovery remains allowed.
- Group A final 50x validation is restarting after the visual-evidence and progression-semantics
  fixes and refreeze; prior runs are recorded as aborted, not clears.
- Mauville Gym exposed a visual-only dialog false positive: a barrier produced
  `dialog_wait_spinner=0.987` with bottom-white geometry and no RAM text, causing an A-only
  loop. `advance_or_escape_dialog` now receives raw RAM `has_dl` for escape decisions, so
  visual-only dialogs can sidestep after the grace period; goal-less white-box states can
  also use sidestep/corridor escape.
- Added `tools/dev_fast_play.py` and `tools/dev_state_diff.py` for development-only headless
  acceleration. The authentic Stage 00 chain now reaches Route 102 with the Pokédex and
  Running Shoes; no RAM writes or Fly were used. Final validation remains isolated.
- Clock capability is now read from RAM (`VAR_LITTLEROOT_INTRO_STATE` 0x4092 >= 6)
  through `progress_context` instead of relying only on the missing `CLOCK_SET`
  milestone. Capability changes also clear the active goal, preventing stale
  pre-clock wall-sweep goals from surviving after the clock is set.
- Indoor A-only loops at Birch Lab and Route 104 Mr. Briney's house kept the
  stuck counter at 1 because `is_real_ui` was true and A is not a move. The
  stuck gate now uses raw RAM dialog text (`!has_dl || last_action_was_move`),
  so visual-only UI can no longer suppress no-progress accounting.
- Empty-party post-clock house decorations no longer keep warp rooms attractive:
  SDS ignores pending-object distance and macro urgency when `party_size == 0`
  and `clock_set` is true. This targets the 1F/2F warp ping-pong directly.
- Visual UI flicker could still reset the stuck counter through `ui_streak`
  transitions, so a separate `stationary_turns` counter now tracks same-tile,
  no-RAM-text frames and drives dialog/goal-less escape independently of UI
  flicker.
- Visual Yes/No handling now escalates to Yes after six stationary turns on
  the same prompt. This breaks progression-required loops such as the lab's
  repeated `DontBeThatWay` prompt while keeping safe No for one-shot optional
  prompts.
- Hidden-UI and overworld unstick branches now use the UI-independent
  `stationary_turns` counter for cadence and direction rotation, so visual
  flicker cannot reset escape progress.
- Transition/intra-map-jump/battle-exit settle guards now defer only for a
  battle or RAM-backed dialog. Weak visual-only bottom-box evidence falls
  through to the normal soft dialog escape instead of causing an actionless
  loop.
- Non-border warp edges now try alternate walkable neighbor approaches with
  turn-aware one-tile movement before marking the edge blocked, covering
  directional stair/door warps.
- Entry/arrival edges are suppressed for 12 steps after a map transition to
  prevent 1F/2F warp ping-pong, then become available again if the room has no
  other exit.
- Current frozen manifest SHA-256:
  `54F98F52E90FF8FA57E0639023196B569BEDF0DDC2AFD909C4FA3502172D38DF`.
- Previous frozen manifest SHA-256:
  `39F808C256AB35AB42C0DC507962ACB365C491CF2E7C5E45A3ED858986B16BDE`.
- Manual multi-layer cross-stage reviews are recorded in
  `pokemon-emerald-rust/reports/parallel/manual_reviews.jsonl`.
- Current 2026-12-20 frozen set: binary SHA256
  `70cb8cbd45db2fe8fd265b33aae4c2da73eb16df11cb87f153104aa6509c85d4`,
  manifest SHA256
  `8aa939b249c896920a0dd33e87266b109cbe929790b4e2e43f3691e81c8f06b4`.
- Stage 03 has a fresh valid clear on that set (`badges=3`, `steps=2159`,
  `vision_watchdog_triggers=0`). Stage 01/02 were relaunched in Group A at
  06:03:13 KST after their prior runner stopped; the interrupted evidence is
  preserved in `pokemon-emerald-rust/reports/postmortems/20261220_0533_group_A_interrupted/`.
- Status waits and official multi-layer reviews now use one unified 60-second
  (1-minute) cadence. Validation proceeds sequentially by group A -> B -> C, with
  the protocol-required three 50x workers inside each group.