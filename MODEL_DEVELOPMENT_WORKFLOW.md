# Model Development and Validation Workflow

Last updated: 2026-12-20

This is the mandatory order of work. It exists to prevent premature stage tests, contaminated
metrics, and model changes in the middle of validation.

For the full training/distillation component list and GPU coverage, see
`TRAINING_DISTILLATION_MATRIX.md`. A Vulkan smoke test or runtime GPU inference does not mean
the full training/distillation pipeline is GPU-enabled.

## Non-negotiable rules

1. **Final stage validation starts only after the model set is complete and frozen.**
2. A model candidate that is still training is not part of the runtime model set.
3. Baseline-only runs are diagnostics, not final validation. They must be labeled, recorded,
   and must not change clear counts.
4. Never replace a model while a stage group is running.
5. A failed candidate is rolled back by component; do not roll back unrelated fixes.
6. Every candidate, timeout, rollback, and final refit is recorded in the improvement ledger.

## Phase 0: Stop and snapshot

- Stop all stage runners, game processes, tracers, and emulator servers.
- Confirm no `run_parallel_stages.py`, `raon-pokepilot.exe stage-run`, `fast_server.py`, or
  `trace_stage_state.py` process remains.
- Back up the active model artifacts and reports outside the repository.
- Record current SHA256 hashes and the active release binary timestamp.
- Record the current clear counts separately from the new validation run.

## Phase 1: Data and split integrity

- Run `python tools/distill/audit_split_leakage.py`.
- JEV: option-order and scenario variants must be split-atomic.
- UI: contiguous capture runs and whole source-image tags must be split-atomic.
- Indoor policy: report both known-map fit and map-disjoint holdout results.
- A baseline evaluated on data it already saw is a **contaminated reference**, not a clean A/B
  baseline.
- Save the split audit output and dataset summary.

## Phase 2: Train one candidate component at a time

- Change one component per experiment: JEV, UI head, indoor policy, or runtime policy.
- Do not run stage tests while the candidate is training.
- Check the compute backend before assuming CPU is required. Runtime inference already uses
  the RX 6600 through Candle/Vulkan. A Vulkan AdamW smoke test passed on 2026-12-19
  (`pokemon-emerald-rust/crates/pp-model/examples/vulkan_train_smoke.rs`), so GPU training is possible;
  the existing Python training loops still need a Vulkan/DirectML port or backend change.
- Save candidate weights and reports separately from the active artifacts.
- Record the exact command, epoch budget, timeout, dataset, split strategy, and compute backend.
- A timeout before export is `aborted_timeout_no_artifact`; verify the active artifact hash
  before relaunching.
- Do not tune repeatedly against the same holdout without recording the risk of holdout
  overfitting.

## Phase 3: Offline candidate gate

Evaluate the candidate on the same clean holdout and compare it with the active baseline only
when that baseline is not contaminated.

### JEV gate

- Yes/No and scenario variants are split-atomic.
- Report overall, per-category, student, and world-graph metrics.
- Runtime authority is checked separately from model accuracy.
- Current runtime policy: JEV is advisory; `GOTO_MAP` cannot set the SDS macro target.

### UI head gate

- Report source-disjoint `ui_source_val_top1`, `v3_run_val_top1`, per-class accuracy,
  crop accuracy, and `field_val_false_ui_rate`.
- Do not claim improvement from the old baseline's contaminated score.
- If the candidate fails, restore the previous head and student.

### Indoor policy gate

- Report known-map fit, map-disjoint `id_map_val_top1`, OOD abstain, and perturbation metrics.
- A map-disjoint failure is a generalization warning even when known-map fit is high.
- If the candidate fails, restore the previous policy and runtime hash weights.

## Phase 3.5: Stage and vulnerability slice non-inferiority gate

No candidate may proceed to Phase 4 unless it passes the slice gate on the same clean holdout
(see `HARNESS_ISOLATION_CONTRACT.md` section 4). Run:

```
python tools/distill/check_slice_non_inferiority.py --baseline <baseline.json> --candidate <candidate.json>
```

- Slices: 9 stage slices (`stage_01`..`stage_09`) plus 5 vulnerability slices
  (`visual_only_no_ram_dlg`, `bright_floor_field`, `multi_floor_warp`,
  `service_counter_mart_heal`, `gym_switch_barrier`); add low-luma/fog when the data exists.
- Seeds: 20260501 + i per slice. Every metric must carry its slice id.
- Floor: no slice below the active baseline by more than **−2.00pp**. For
  `field_val_false_ui_rate` the rule is NoWorse: at most **+0.50pp** worse.
- A single regressed slice returns `GateExit::Regressed` and blocks Phase 4 (no all-source
  refit) even when the overall average improved.
- A shared model is kept only while all slices are non-inferior. If a shared refit rotates the
  base and a slice regresses (overfitting), split the distillation by stage slice and connect
  the per-slice adapters through the domain-neutral situation router (frozen base + orthogonal
  residual adapter + calibrated ABSTAIN). Record the split in the ledger.
- Record the gate report path and the candidate hash in the improvement ledger.

## Phase 4: Final all-source refit

A holdout model must not be deployed with the holdout maps/source images missing from its
training data.

- After the holdout gate passes, refit on all source data using the same architecture and
  validated hyperparameters.
- Keep the holdout report as the generalization estimate; mark the final artifact as an
  all-source refit.
- Record the refit command, initialization artifact, epochs, learning rate, and final SHA256.
- Do not present the final refit's training accuracy as a holdout metric.

## Phase 5: Runtime integration and unit gates

- Runtime policy changes are reviewed separately from model changes.
- Run:
  - `cargo test -p pp-app`
  - `cargo test -p pp-model`
  - `cargo test --release -p pp-app`
  - `cargo build --release -p pp-app`
- Confirm JEV `GOTO_MAP` remains advisory and cannot set a macro target.
- Record the release binary timestamp and test results.

## Phase 5.5: Static stage-canary gate

Before any freeze, run the static stage-canary parity gate (`pp-bench` POKE-G7) against the
locked fixtures (`pokemon-emerald-rust/fixtures/stage_canaries/`):

```
cd pokemon-emerald-rust
cargo run -p pp-bench -- --suite stage-canary --output reports/parity/stage_canary_report.json
```

The implemented suite covers 27 fixtures across stage_01..09 and reports
`topology_route_flip_count` and `row_mask_flip_count`; both must be zero, as must
`required_stages_missing` and `bad_canary_files`. The remaining four parity counters
(`ui_proto_flip_count`, `sds_top1_goal_flip_count`, `jev_yes_no_flip_count`,
`indoor_abstain_regression_count`) are recorded in the report notes as still pending
until recorded replay fixtures exist. An intended margin change is allowed only with a
postmortem ID, the margin delta, and a golden vector update in the same change.

Phase 3.5 gate verdict to routing: `tools/distill/slice_routing.py --gate-report
<slice-gate.json> --component <jev|ui_head|indoor_policy|runtime>` emits a
`slice-router/1` document. `pass` keeps one `shared` model; `regressed` yields
`per_slice_required` with adapter ids keyed by situation topology (never by stage id).

## Phase 6: Freeze the model set

Create a frozen manifest before any final stage run with:

```
python tools/freeze_model_set.py
```

The output is `pokemon-emerald-rust/reports/parallel/frozen_model_set.json`. It must contain:

- SHA256 of every runtime model artifact
- JEV, UI head, indoor policy, and vision student report paths
- dataset and split-audit paths
- release binary path, timestamp, and SHA256
- runtime policy flags: 50x turbo, SLAM off, JEV advisory scale, watchdog disabled
- the exact group commands

Any model, dataset, runtime-policy, or binary change invalidates the frozen set. Return to the
affected phase and rerun the affected validation groups.

## Phase 7: Final 50x parallel validation

Run groups sequentially with the frozen set:

1. `stage_01,stage_02,stage_03` on ports 8001-8003, JEV 8765
2. `stage_04,stage_05,stage_06` on ports 8011-8013, JEV 8766
3. `stage_07,stage_08,stage_09` on ports 8021-8023, JEV 8767

Required flags:

- `--mode stages`
- `--workers 3`
- `--exclude-cleared 0`
- `--shared-jev on`
- `--watchdog-seconds 0`
- 50x turbo server path
- traces enabled

During each run, the assistant performs the multi-layer review defined in
`MANUAL_REVIEW_PROTOCOL.md` every 60 seconds. This is not a log-tail-only check.

- process/infra, visual perception, RAM state, map/terrain/objects, SDS, JEV, learned policies,
  and evaluation are checked independently
- all stages in the group are compared in the same pass for shared failure signatures
- each pass appends a record to `pokemon-emerald-rust/reports/parallel/manual_reviews.jsonl`
- trace/log/RAM/map evidence is required before stopping a stage
- the mandatory 3-strike no-progress rule in `MANUAL_REVIEW_PROTOCOL.md` section 2.1 applies:
  three consecutive 1-minute reviews without strict meaningful progress require `decision=stop`,
  postmortem/fix, refreeze, and restart rather than more `continue` reviews

No automatic timer watchdog is used; the assistant's mandatory review stop rule is used instead.

## Manual progression evidence

Use `tools/manual_play_session.py` for development-only direct play through blockers.

- Keep manual logs under `pokemon-emerald-rust/reports/manual/<session>/`, separate from harness traces.
- Record input execution, before/after RAM, screenshots, UI predictions, map/warps/objects,
  party/items/money/badges, battle/dialog state, and improvement hints.
- Feed confirmed visual failures into the hard-negative dataset and progression findings into
  SDS/JEV/policy hypotheses.
- Manual/Fly evidence guides development but never counts as final clear evidence.
- Final validation restarts all servers and uses clean checkpoints plus a frozen model set.

## Phase 8: Acceptance, ledger, and rollback

A current clear requires a fresh post-reset `stage_XX.json` with `passed=true`,
`vision_watchdog_triggers=0`, and the frozen model set.

After each group:

- preserve logs, traces, reports, and the frozen manifest
- update `MODEL_IMPROVEMENT_LOG.md`
- append `pokemon-emerald-rust/reports/model_improvement_ledger.jsonl`
- update `current_validation_baseline.json` only from fresh reports
- record clears and regressions separately

If a component regresses:

1. stop the affected group
2. roll back only that component
3. rebuild and rerun unit gates
4. create a new frozen manifest
5. rerun the affected group, then the remaining groups

## Current position

- 2026-12-20 10:47 KST Group A (50x, shared JEV): stage_03 fresh PASS (badges=3, steps=1755,
  wd=0) → official 1/9 (11.1%). stage_01 stopped on the mandatory map-pair trigger
  (Brendan House 1F↔2F loop; postmortem
  `pokemon-emerald-rust/reports/postmortems/20261220_1047_stage01_brendanhouse_1f2f_warp_pingpong/`).
  stage_02 was still progressing when the group was stopped.
- Harness improvement: `HARNESS_IMPROVEMENT_PLAN.md` and `HARNESS_ISOLATION_CONTRACT.md`
  (W0 docs, W1 routing/isolation, W2 slice-gated distillation, W3 Track R).
- Previous JEV 1,552-row and indoor map-disjoint/map-dropout candidates: rejected, rolled back.
- Next action: implement W1 routing/pre-masking, run Track D canary + targeted replay, then
  continue W2 and W3 in order.
