# Harness Improvement Plan — Routing-Based Isolation

Source: `C:\Users\lp\Documents\GitHub\라우팅 기반 하네스 격리 설계.md` (2026-12-20 KST).
Status: **W0–W2 implemented; W3 (Group A→B→C) in progress**. Normative authority belongs to
`HARNESS_ISOLATION_CONTRACT.md`; this file is the work plan and evidence log only.
Second source: `포켓몬 루프 하네스 설계 개선.md` (2026-12-22).

## Objective

1. Every stage improvement must be attributable to one layer (L0/L1/L2/L3) and one situation
   topology; no cross-layer patch.
2. A change for one stage must not change another stage's decisions (side effect = 0). The
   isolation mechanism is a **domain-neutral situation router** (no stage numbers, map names, or
   coordinates in runtime code), not stage-id branches.
3. Synthetic distillation models (JEV head/student, UI head, Indoor policy):
   - keep a shared model only while every stage/vulnerability slice is non-inferior;
   - if a shared refit rotates the base and causes slice regressions (overfitting), split the
     distillation by stage slice and connect the per-slice adapters through the same
     situation router (frozen base + orthogonal residual adapter + calibrated abstain).

## Baseline (evidence, 2026-12-20 10:47 KST)

- Frozen set: binary `669b06…96d1ab`, manifest `ff81778e…101c0a`; 18 artifacts verified.
- Group A (stage_01-03, 50x, shared JEV 8765, watchdog 0): stage_03 fresh PASS
  (badges=3, steps=1755, wd=0) → **official 1/9 (11.1%)**.
- stage_01 mandatory stop (`map_pair_loop`): after intro_state 5 (step 196) it alternated
  1F↔2F 197 times in 1629 steps. Postmortem hypothesis (planning_sds): fast_server's IWRAM
  scan fallback minted phantom runtime objects at 2F (8,2)/(4,2); SDS repeatedly chose
  Interact goals on them and never reached the wall clock (5,1).
- Postmortem: `pokemon-emerald-rust/reports/postmortems/20261220_1047_stage01_brendanhouse_1f2f_warp_pingpong/`.
- Official clear evidence is currently all-or-nothing: any runtime change resets counts. This
  plan replaces that with Track D (dev/canary) / Track R (release seal).

## Isolation model (three orthogonal axes)

| Axis | Where it lives | What is isolated | Never allowed |
|---|---|---|---|
| Data / gates | `tools/distill/`, `pokemon-emerald-rust/fixtures/stage_canaries/`, `pokemon-emerald-rust/crates/pp-bench` | datasets, offline slice gates, static canary fixtures | leaking a holdout slice into training |
| Distillation model | `tools/distill/*`, model artifacts | per-stage slice adapters on a frozen anchor base; calibrated ABSTAIN | global all-source refit that rotates the base when a slice regresses |
| Runtime decision | `sds_nav.rs`, `cognitive.rs`, `world_nav.rs`, `pilot.rs` | domain-neutral situation topology (T0..T5) → active partial matrix + handler | stage/map/coordinate literals in runtime |

### Situation topologies (T0..T5, domain-neutral)

- **T0 GuardFirst** — battle / real RAM dialog / map-transition settle. Deterministic guards only;
  SDS and JEV isolated.
- **T1 VisualGate** — visual UI with no RAM dialog text. Noise-band gate before any A/B input;
  sidestep + hard-negative capture.
- **T2 CourseFirst** — outdoor/overworld and general connected areas. SDS partial rows
  `[Frontier, TraverseEdge, InteractNPC, JevAdvisory]`; stale-room and post-clock decoration
  columns removed before the matrix is built.
- **T3 CrossTestimony** — indoor multi-floor warps, gym switches/barriers, patrolling NPCs.
  Reduced `[TraverseEdge, InteractMechanism]` matrix; terrain-only indoor policy + SDS A*.
- **T4 FacilityService** — walkable-tile service counter AND real demand (HP/PP deficit or
  shop budget need). `[Facility, TraverseEdge]`; demand false → immediately back to T2/T3.
- **T5 StallRecovery** — goal=None / repeated blockers / >2-choice / long-hop quest jump.
  Pre-masked JEV candidates only; macro target export only after deterministic hard masking.

## Waves

### W0 — Constitution and offline defense (no runtime behaviour change)

- [x] `HARNESS_ISOLATION_CONTRACT.md` (layer invariants, topology table, zero-hardcoding rule,
      cross-layer patch ban, heuristic-debt ledger, acceptance gates).
- [x] `VALIDATION_PROTOCOL.md`: add Track D (stage-isolated dev & canary; does not reset official
      counts) and Track R (release seal; freeze → Group A→B→C 50x). Resolve the tracker conflict.
- [x] `MODEL_DEVELOPMENT_WORKFLOW.md`: add Phase 3.5 slice non-inferiority gate and Phase 5.5
      static canary gate.
- [x] `tools/distill/check_slice_non_inferiority.py`: offline gate over slice metrics
      (per-slice floor −2.00pp, false-UI rate no worse than +0.50pp, seeds 20260501+i).
- [x] stage-canary fixtures + pp-bench `POKE-G7 stage-canary` (static parity gate):
      27 fixtures across stage_01..09, `pokemon-emerald-rust/fixtures/stage_canaries/`,
      report `pokemon-emerald-rust/reports/stage_canary_report.json` (all flip counts 0).
      The pure router moved to `pp-types` so the runtime and the bench share one
      implementation (no gate/runtime drift).
- Acceptance: docs consistent; gate script self-test passes; canary baseline records current
  behaviour without touching runtime.

### W1 — Routing runtime + deterministic pre-masking (Track D)

- [x] `situation_router.rs` (new module): `NavTopology` enum + pure `route_nav_situation(...)`
      reading only RAM/state flags, local map topology, confidence margins and scope ledger.
      Unit tests for each topology boundary and for "no stage/map literal" invariants.
- [x] `sds_nav.rs` `select_goal_sds`: compute topology **before** matrix construction; zero out
      inactive rows for the topology (partial matrix); record `last_topology`.
- [x] `active_partial_row_ids` boundary helper + test: T4 excluded rows (arena / interact /
      macro) never reach `double_center_with_none`; changing them leaves the partial matrix
      and LAPJV assignment identical (pp-app 172 tests).
- [x] Removed the last stage/map literal from the SDS selection path (debug filter now an
      inert sentinel; callers pass `PP_SDS_DEBUG_MATCH`). `tools/harness_isolation_gate.py`
      audits the routing sources for stage/map literals.
- [ ] Per-row Unit-RMS normalization + clamp before `double_center_with_none` (bounds the
      row-scale propagation through column means).
      **Attempted 11:20 KST and reverted**: 11/158 pinned SDS tests regressed, so the margin
      baseline is not ready for this scale change (needs golden-vector review first).
- [ ] Candidate-column pre-filter: stale rooms (visit_count≥3, no open frontier / arena retreat)
      and post-clock empty-party decoration columns are excluded before the matrix.
- [x] `cognitive.rs` hard masking of options: HEAL_AT_CENTER only when HP/PP deficit
      (`heal_needed` = pilot `need_heal_flag`),
      SWEEP_ROOM only before clock-set / fresh frontier, stale rooms removed from GOTO_MAP.
- [x] `fast_server.py`: drop unmatched runtime objects whose source is the IWRAM coordinate
      scan (`iwram_scan_*`); keep template/gobject-verified runtime objects.
- [x] Low-luma guard exemption when the RAM map matches a valid Porymap graph
      (`capture_guard_active_world_exempt`, test added; 159/159 pp-app tests).
- [x] Patrol NPC bounding-box collisions only as TTL temp obstacles (not permanent virtual
      obstacles): `pilot.rs` marks `temp_dynamic_obstacles(..., 6)` when
      `is_inside_wandering_npc_box`, permanent `virtual_obstacles` only otherwise.
      (Replay evidence still to be recorded in a postmortem.)
- Acceptance: `cargo test -p pp-app`, `cargo test -p pp-model`, `cargo test --release -p pp-app`,
      `cargo build --release`; targeted replay from the stage_01 postmortem state PASS;
      stage-canary non-target flip count = 0; zero-hardcoding grep = 0.

### W2 — Anchor-preserving distillation and per-slice routing (one component at a time)

- [ ] **Indoor policy** (data-blocked, see label audit below): remove `map=` tokens (4.5/2.0 weights) from the shared backbone and
      ood_protos; terrain-only backbone + structural-motif orthogonal adapter; ABSTAIN restored.
- [ ] **UI head**: relative-bias + gumbel noise-band gate; low-luma/fog and bright-floor hard
      negatives; slice non-inferiority gate.
- [ ] **JEV head/student**: freeze the 1,132-row ZCA basis; orthogonal residual adapters in the
      nullspace of the anchor subspace + anchor KL; no global ZCA refit.
- [ ] Per-stage synthetic distillation: each stage slice has its own adapter / data slice; the
      situation router (not stage id) selects the adapter. A shared model is kept only if all
      14 slices pass the non-inferiority gate.
- [x] `tools/distill/slice_routing.py`: turns a slice-gate verdict into a `slice-router/1`
      decision — `pass` → `shared`; `regressed` → `per_slice_required` with adapter ids keyed
      by domain-neutral topology (T0..T5, never a stage tag). Self-test passes.
- [x] Per-sample slice-metrics producer: `tools/distill/build_slice_metrics.py` emits
      `slice-metrics/1` with deterministic per-slice bootstrap (seed 20260501+i), fails closed
      on any missing required slice, and never invents placeholder metrics.
- [x] Adapter binding: `slice_routing.py --artifact-index` binds per-topology adapter files
      only after SHA-256 + component/topology/adapter-id verification; missing or mismatched
      artifacts stay unassigned and the router remains invalid.
- [x] Orthogonal-nullspace adapter reference: `tools/distill/orthogonal_adapter.py` computes
      `W_base + alpha B A (I - Q Q^T)` and an anchor KL penalty; self-test proves anchor logits
      are unchanged (max diff 2.49e-14) while off-anchor states can move.
- [ ] Actual slice-metrics files for the three models and actual per-slice adapter artifacts.
      `tools/distill/audit_slice_labels.py` shows every component lacks the 5 vulnerability
      tags; indoor policy also lacks `stage_01` and UI lacks `stage_09`. No candidate file
      exists, so the gate fails closed and no shared refit has been promoted.
- Acceptance: Phase 3.5 gate Pass for every slice; canary flip 0; split-leak audit 0.

### W3 — Track R release seal

- [ ] freeze `frozen_model_set.json` (hashes of all artifacts, binary, runtime flags).
- [ ] run Group A → Group B → Group C sequentially: 50x, 3 workers, `--shared-jev on`,
      `--exclude-cleared 0`, `--watchdog-seconds 0`; 60s multi-layer reviews.
- [ ] report official_clear_pct only from fresh passed reports (wd=0).

## Rollback units

- Runtime topology handler → revert only that handler (FeedbackHub Off/Frozen diagnosis).
- Model candidate → discard only the candidate artifact; restore previous hashed model.
- Docs/gate → revert doc only; no runtime effect.

## Heuristic debt (max 5 active)

Tracked in `STAGE_DIAGNOSTIC_CHECKLIST.md` section 7: dialog sidestep turns (HD-01), unbox B
one-attempt (HD-02), shop/service geometry guard (HD-03), entry-warp 12-step cooldown (HD-04).
New guards must be registered with blast radius and expiry condition.

## Status log

- 2026-12-20 11:07 KST — plan + `HARNESS_ISOLATION_CONTRACT.md` created; Track D/R and
  Phase 3.5/5.5 added to the protocol docs; slice gate script self-test passes.
- 2026-12-20 11:15 KST — W1: `situation_router.rs` (7 tests) + T4 FacilityService partial-row
  mask + cognitive HEAL_AT_CENTER hard mask + fast_server IWRAM phantom-object guard.
  `cargo test -p pp-app`: 158/158 pass (150 baseline + 8 new).
- 2026-12-20 11:20 KST — Unit-RMS normalization attempted; 11 pinned SDS tests failed →
  reverted. Keep the margin baseline until golden vectors are reviewed.
- 2026-12-20 11:35 KST — Track D replay from the stage_01 postmortem state (max-iters 300,
  PP_NAV_DEBUG): the phantom-object goals are gone after the fast_server guard (goals now
  `None` 201, TraverseEdge→1F 94, wall clock (5,1) 2). The player stays at (6,2): recent actions
  are `sds_unbox_hidden_ui_slot_5` (DOWN×6) with `m_proto=bag_use_potion`,
  `b_proto=battle_bag_heal` → the **T1 VisualGate hidden-UI unbox false positive** is the next
  bottleneck (L0→L1, not SDS). Replay still FAIL (badges=0, steps=495).
  Details: postmortem `FOLLOWUP_AFTER_ISOLATION_W1.md`.
- 2026-12-20 11:55 KST — snapshot validity: loading the 10:47 (or 09:44) `stage_01.state`
  leaves the game unresponsive to input (DOWN×4, START, A, B); a clean split state responds.
  Hypothesis: `/save_state` ran without `memory_lock` during frame stepping → mid-frame
  snapshot. Fix: `fast_server.py` wraps `EmeraldEmulator.save_state` with `memory_lock`;
  verified a locked snapshot is interactive after reload. The old snapshots are not valid
  behavioral replay evidence (goal-churn observations stand).
- 2026-12-20 11:55 KST — Track D canary (clean split state, W1 code): stage_03 PASS
  badges=3, steps=1739, wall=103.5s, wd=0 (topology samples T3 86, T2 18; T4 not exercised).
- 2026-12-20 12:05 KST — W1 T0 low-luma capture-guard exemption added
  (`capture_guard_active_world_exempt`: exempt only when RAM location matches the cached
  Porymap graph). pp-app 159/159 tests, release build OK. Commit `8dd8591`.
- 2026-12-20 12:10 KST — W0/W1 harness-isolation phase complete for this iteration; remaining
  backlog (T1 noise-band gate, patrol-NPC TTL obstacle, column prefilter, Unit-RMS, canary
  fixtures, W2 distillation) is tracked for the Group N stage-by-stage loop.

- 2026-12-20 12:23 KST — Track R Group A (manifest e716ae97, binary 66cd4616) stopped on the
  mandatory no_progress_3 trigger: stage_01 looped in PETALBURG CITY for 3 reviews (step
  6296→7144, Mudkip Lv10 hp32 money 1778 unchanged; COG_PLAN stall GOTO_MAP:ROUTE104 →
  ev=blocked → WALLYSHOUSE). stage_03 fresh PASS on this manifest (1/9, 11.1%). Postmortem:
  `pokemon-emerald-rust/reports/postmortems/20261220_1223_stage01_petalburg_city_object_loop/`.
  Track D replay from the locked stop state: 279 steps, FAIL, reproduced the local building
  loop (House1/PC/Mart/Gym/Wally) with no ROUTE104 goal in 150 iterations.

- 2026-12-20 13:42 KST — Track R Group A (2nd run, manifest 5bd9a8c9, binary 246d23cb) stopped on
  stage_02 no_progress_3: Rusturf Tunnel ALT loop (goal TraverseEdge VERDANTURFTOWN@29,16
  behind the blocking Aqua grunt at (14,5); max x=13; row-6 bypass never used; COG_PLAN
  picks Petalburg Woods). stage_03 fresh PASS (1/9); stage_01 reached Rustboro Gym.
  Postmortem: pokemon-emerald-rust/reports/postmortems/20261220_1343_stage02_rusturf_tunnel_loop/.

- 2026-12-20 15:25 KST — Track R Group A (3rd run, manifest b6f25919, binary ab2ae01a) stopped on
  stage_02 no_progress_3: after grunt win (money 3400) + HM gate fix, Rusturf Tunnel ALT exit loop
  (goal TraverseEdge ROUTE116@4,10, stuck=3, 182 wild-battle states; at (4,6) wild battle 6063-6126,
  after battle retreats right). stage_03 fresh PASS (1/9); stage_01 reached Rustboro Gym.
  Postmortem: pokemon-emerald-rust/reports/postmortems/20261220_1525_stage02_rusturf_tunnel_after_grunt_loop/.

- 2026-12-20 15:54 KST — **stage_01 PASSED** in Track R Group A (4th run, manifest b6f25919):
  Stone badge, Marshtomp Lv16, money 8836 → official 2/9 (22.2%, with stage_03).
  Same review #11: stage_02 no_progress_3 (Littleroot houses loop) → Group A stopped for postmortem:
  pokemon-emerald-rust/reports/postmortems/20261220_1555_stage02_littleroot_houses_loop/.

- 2026-12-20 16:36 KST — Track R Group A (5th run, manifest b6f25919, PP_NAV_DEBUG=1): stage_01 PASSED
  (review #15, Stone), stage_03 PASSED -> official 2/9 (22.2%). stage_02 FAILED rc=1 at max-iters 5000
  (steps 11502, wall 1653s, battles 72, cog 47) after Rusturf Tunnel 4826->9354 loop and
  Rustboro/Route104/Petalburg cycling. Postmortem:
  pokemon-emerald-rust/reports/postmortems/20261220_1636_stage02_iter_limit_after_tunnel_loops/.

- 2026-12-20 16:54 KST — stage_02-only retry (max-iters 8000, manifest b6f25919) stopped at review #31
  no_progress_3: ROUTE 103 step 4411, SDS candidate collapse (SDS_PICK top1=0.010 n=1, Route103->border down Oldale),
  no new map, stats unchanged. stage_01 and stage_03 remain cleared -> official 2/9 (22.2%). Postmortem:
  pokemon-emerald-rust/reports/postmortems/20261220_1654_stage02_retry_no_progress3_route103_loop/.


## Final status (2026-12-20 17:00 KST, round 40/40)

- Official Track R: **2/9 cleared (22.2%)** on manifest b6f25919 (binary ab2ae01a):
  stage_01 PASSED (Stone badge), stage_03 PASSED; stage_02 not cleared.
- W0: isolation contract + 2-Track protocol + slice non-inferiority gate
  (tools/distill/check_slice_non_inferiority.py, --self-test) — done.
- W1: implemented and test-covered (pp-app 159 tests): situation router (NavTopology
  T0..T5 row masks), SDS partial-matrix isolation, pre-masking, hallucination runtime
  object blocking (fast_server), locked save_state, low-luma capture guard exemption,
  Petalburg Gym lobby-selector removal, HM-gate obstacle skip, numeric graphics_id
  atlas resolution, battle nonmenu fight probe.
- W2: slice gate script exists; per-stage adapter routing / distilled slice validation
  NOT done.
- W3: Group A partially validated (stage_01, stage_03 cleared); stage_02 blocked by
  Route 103 candidate collapse (Route110 right border edge never present; only Oldale
  border candidate, n=0/1, top1 0.010). Group B and Group C NOT started.
- Remaining: fix Route103/Route110 border edge creation (observe_map connection edge,
  offset -60) → rerun stage_02 → then Group B (stage_04-06) → Group C (stage_07-09).

## 19:20 KST — W0 canary + W2 slice-routing decision layer

- **W0 stage-canary (POKE-G7) implemented.** `pp-bench --suite stage-canary` reads
  `pokemon-emerald-rust/fixtures/stage_canaries/{manifest.json,stage_01..09.json}` (27 fixtures,
  9 stages) and checks `route_nav_situation` topology + SDS row mask against locked
  golden values. Result: PASS, `topology_route_flip_count=0`, `row_mask_flip_count=0`,
  `stages_covered=9`, report `pokemon-emerald-rust/reports/stage_canary_report.json`.
  The pure router moved from `pp-app` to `pp-types` (shim kept in pp-app) so runtime
  and gate share one implementation. pp-types 12 tests, pp-app 152 tests pass.
- **W2 slice-routing decision layer.** `tools/distill/slice_routing.py` maps a
  slice-gate verdict to `slice-router/1`: `pass` → `shared`; `regressed` →
  `per_slice_required` with adapter ids keyed only by situation topology (T0..T5).
  Self-test passes. Fail-closed: an unassigned adapter artifact makes the router
  invalid. Still missing: real slice-metrics files (per-stage + 5 vulnerability
  slices) and per-slice adapter artifacts; no shared refit has passed the gate.
- **Stage 02 blocker correction.** The Route103 east border (Route110, offset −60) is
  water-gated before Surf: a BFS over the trace state grid from the Route 103 position
  reaches only the west region (238 tiles, max x=23); the east landmass is unreachable.
  So the missing border edge is expected, not a `find_border_to_offset_filtered` bug.
  The actual blocker is macro planning: after Stone badge the run never reached
  Mr. Briney's house / Dewford (trace shows Petalburg/Oldale/Littleroot/Route 103
  cycling). Next: investigate the Dewford macro goal, not the border edge.

## 19:40 KST — stage_02 root cause: zero-battle arena retreat loop

- **Finding (16:36 postmortem trace).** Petalburg Gym was entered at step 1688 and
  left at 1751 with **0 battles** and no badge, yet `pilot.rs:4353-4360` put it in
  `arena_retreat_maps` (pending-object branch). That makes `arena_f=1` (SDS row 2
  weight 0.98 everywhere) and tier-0 in `rank_cognitive_candidates`; JEV chose
  `GOTO_MAP:PETALBURGCITYGYM` 14 times (4823..10015, conf 0.93–0.996).
  At Mr. Briney's house (10442-10460) objects are (9,3) gfx 21 EXPERT_M = Briney and
  (9,6) gfx 211 WINGULL = Peeko. After talking to Peeko the matrix had Interact
  0.870 vs exit-warp row-2 0.872 → `SDS_PICK win_r=2` left the house, Briney never
  interacted. Details: `20261220_1636_.../FOLLOWUP_STAGE02_ARENA_RETREAT.md`.
- **Change.** `world_nav.rs::record_indoor_exit_outcome`: an arena exit with zero
  battles, zero heal and zero progress exhausts the arena for the epoch immediately
  (clears pending/frontier/retreat flags) instead of waiting for a second exit.
  Battle/heal/progress exits unchanged. `cargo test -p pp-app` 152/152.
- **Replay.** Track D replay from `stage_02_start.state` (dev port 8101, shared JEV
  8765, max-iters 14000) → `pokemon-emerald-rust/reports/dev_replays/20261220_1938_stage02_arena_exhaustion/`.
  New helper: `tools/dev_replay_stage.py` (writes only to --out; never touches
  frozen_model_set / stage_clear_counts).

## 20:03 KST — stage_02 replay: arena loop gone, macro directive erased by local ledger

- Track D replay (arena fix) at step 6632 was still looping: COG_PLAN chose
  `GOTO_MAP:PETALBURGCITYHOUSE2` 15× but the SDS never got there.
- At step 5745 (Littleroot Town): `macro=Some("PETALBURGCITYHOUSE2") d_macro=5`,
  `SDS_PICK win_r=4 ... BRENDANSHOUSE1F top1=0.010 top2=0.010 n=3`. Every
  candidate had saturated at the 0.01 floor: `candidate_sds_adjustment` applies
  the local no-progress ledger to all rows, so each macro edge on a multi-hop
  route (revisiting maps → `progressed=false`) got mult 0.15 / friction 0.35
  and the row-5 macro score (~0.63) clamped to 0.01.
- Change (`sds_nav.rs`): `SdsChoiceSnapshot.macro_directed` (winner row 5);
  `observe_outcome` skips the no-progress reject for macro-directed choices;
  row 5 is exempt from the local ledger multiplier/friction at scoring time.
  New test `macro_directed_choice_is_exempt_from_no_progress_ledger`;
  pp-app 153/153.
- Replay #2: `pokemon-emerald-rust/reports/dev_replays/20261220_2003_stage02_macro_ledger/`.

## 20:45 KST — replay #2: arena_retreat survived via heal_committed

- Replay #2 progressed further (tunnel 3390→4070, epoch 29→33, Lv26) but at
  Briney house step 5459-5461 `rw=[0,0,0.98,1,0.88,0]` → arena_f still 1 → exit
  warp 0.872 beat Briney 0.870 again. Cause: Petalburg Gym 1558-1621 had 0
  battles, then the run healed at the Pokemon Center (`heal_committed`); the
  early-return branch skipped arena exhaustion and `pilot.rs` inserted the gym
  into `arena_retreat_maps` via the `heal_committed` branch.
- Change: `record_indoor_exit_outcome` zero-battle arena check now runs before
  the heal/progress branch (heal-only is not a failed attempt); `pilot.rs`
  arena_retreat insert also requires `battled_inside || whiteout`.
  pp-app 153/153.
- Replay #3: `pokemon-emerald-rust/reports/dev_replays/20261220_2045_stage02_heal_arena/`.

## 21:07 KST — replay #3: arena row gone, Briney reached, sail not triggered

- At the post-tunnel Briney visit (7413-7449) `rw=[0,0,0,1,0.88,0]` (arena row
  gone). Peeko 0.940 → Briney 0.904 → after the Peeko dialog Briney still wins
  (0.870) and the run walks around the table (9,6)→(10,6)→(10,5)→(10,4)→(9,4).
- Step 7433: at (9,4) facing Briney (9,3) with the Interact goal. Afterwards both
  objects are marked interacted (objs=0) and the goal switches to exit, but no
  dialog/modal screen appears (`scr=field_overworld`) and Dewford is never entered.
- Next bottleneck: Briney interaction does not trigger the Dewford sail
  (Yes/No prompt handling / interaction confirmation). Replay still running
  (step 9214, back in Rusturf Tunnel). No PASS yet.

## 21:16 KST — dev replay diagnostics: tracer + target-map state watcher

- `tools/dev_replay_stage.py` now also launches `tools/trace_stage_state.py`
  (state/action JSONL in the replay out dir) — replay #3 had no action trace, so
  the Briney interaction could not be inspected (no `scr=dialog` after 7400,
  no `ev=yes_no` COG_PLAN, only 3 steps between Interact goal and exit).
- `tools/watch_and_save_state.py`: polls `/state` and on a location substring
  POSTs `/save_state` (memory_lock-wrapped) to capture a checkpoint at the
  target map. Watcher started on replay #3 port 8101 for "BRINEYS HOUSE"
  (`.../20261220_2045_stage02_heal_arena/briney_house_*.state`).

## 21:45 KST — Briney checkpoint/screenshots: second talk sails to Dewford

- Captured `briney_house_0.state` (step 15260) + screenshots. Replay from that
  checkpoint: Peeko → Briney → multi-page msgbox → "Anchors aweigh! PEEKO,
  we're setting sail" → **DEWFORDTOWN at step 34**. The Yes/No path works.
- First talk (replay #3 step 7433) = SailingIntro: TWO consecutive msgboxes
  (WaitUpPeeko → ItsYouLetsSailToDewford YESNO). After one `model_dialog_a`
  the state is field_overworld again → pilot walked away (gap between msgboxes).
- Change `pilot.rs`: `dialog_grace_iters` (12) set in
  `advance_or_escape_dialog`; when the dialog just disappeared the pilot holds
  still (20 ms sleep, no button) instead of moving, so a follow-up msgbox can
  appear. pp-app 153/153.
- Replay #4 from stage_02_start: `.../20261220_2155_stage02_dialog_grace/`.

## 22:30 KST — replay #4: arena_retreat returned via Rusturf Tunnel (arena_like)

- Replay #4 never exercised the dialog grace: `rw[2]=1.0` again from step ~6132.
  At the Briney house visit 13524-13542: `obj 0.800` vs exit-warp 0.899 (row 2)
  → left again.
- Cause: `RUSTURFTUNNEL` is `arena_like=1` (343 SDS_EXIT samples; trainers →
  `is_arena_map`). After tunnel battles `battled_inside=true` →
  `arena_retreat_maps.insert(RUSTURFTUNNEL)` → `arena_f=1` everywhere.
  COG_PLAN 13523 offers GOTO_MAP:RUSTURFTUNNEL; 15013+ picks
  GOTO_MAP:PETALBURGCITYGYM.
- Next: don't treat a dungeon-with-trainers as an arena-retreat target (or let
  the retreat expire after leaving the area).

## 22:40 KST — clear arena_retreat_maps on milestone epoch advance (replay #5)

- Replay #4's epoch went 32→33 right before the Briney house visit (between
  13472 and 13524). `observe_map` clears epoch_exhausted_rooms etc. but not
  `arena_retreat_maps`, so the stale retreat kept `arena_f=1`.
- Change: clear `arena_retreat_maps` in the epoch-advance block; test asserts
  STALERETREAT is cleared by `observe_map(&town, 11)`. pp-app 153/153.
- Replay #5: `.../20261220_2235_stage02_epoch_retreat/` (watch-match DEWFORD).

## 23:05 KST — replay #5: epoch clear works; grace sees no second msgbox → dialog retry

- Briney house visit 14465-14514: `rw=[0,0,0,1,0.88,0]` (arena row gone via the
  epoch clear). Peeko → Briney 0.904 → around the table → 14494 interact A +
  dialog_a (WaitUpPeeko, 1 page) → dialog gone.
- dialog grace held 12 iterations / ~2.35 s (12 NAV_DEBUG at step 14495, all
  scr=field_overworld): the second msgbox never appeared → sidestep → left.
- Change: one dialog retry per object (`finish_obj_interact`): after the first
  opened dialog (tries==1) do not mark interacted; the second dialog (tries>=2)
  or third failed try marks it. The checkpoint replay proved the second talk
  (flag already set → SailBothDeliveries) sails to Dewford.
  pp-app 153/153. Replay #6: `.../20261220_2308_stage02_dialog_retry/`.

## 23:53 KST — replay #6 still in the Rusturf Tunnel arena-retreat loop

- Replay #6 (dialog retry) at step 21.5k: epoch stayed 32, Lv28, no Dewford.
  `rw[2]=1.0` again and COG_PLAN 21678 `opt=GOTO_MAP:RUSTURFTUNNEL` 0.422.
  So after the epoch-clear the tunnel battle exit re-inserts
  `arena_retreat_maps` (battled_inside=true + pending objects) and the loop
  returns before Briney is reached. The dialog retry has not been exercised yet.
- Next: stop a dungeon-with-trainers from becoming an arena_retreat target
  (e.g. require heal_committed/whiteout, or expire the retreat after a
  re-entry without badge progress).

## 23:58 KST — arena retreat requires a recovery trip (heal or whiteout)

- Replay #6: trace shows RUSTURF TUNNEL entered 6+ times, no Pokemon Center
  visit after the tunnel; `rw[2]=1.0`, COG_PLAN 21678 GOTO_MAP:RUSTURFTUNNEL.
- Change `pilot.rs`: the retreat insert condition now requires
  `heal_committed || arena_whiteouts.contains_key(prev_map)` (dropped the
  `pending_object_maps` branch). A retreat = trip to recover and retry, not
  "objects pending". pp-app 153/153.
- Replay #7: `.../20261220_2358_stage02_retreat_tighten/` (watch-match DEWFORD).

## 00:40 KST — replay #7: retreat re-inserted via heal_committed → cap one retry per epoch

- After the tunnel the arena row was 0, but `arena_retreat_maps` was
  re-inserted at the tunnel exit (11453) because `heal_committed` is a dynamic
  "party needs heal" flag (hp<0.95), not a "healing trip" flag.
- Briney house 12547-12568: `rw[2]=0.98` again → obj 0.831 vs exit 0.881 →
  exit again. Dewford 0.
- Change: arena exit while already in `arena_retreat_maps` without badge
  progress → drop the retreat, put the arena in `epoch_exhausted_rooms`, clear
  pending objects (one retreat retry per epoch). pp-app 153/153.
- Replay #8: `.../20261221_0040_stage02_retreat_cap/`.

## 01:20 KST — Replay #8 PASS (Track D): stage_02 cleared, badges=2

- `stage_02_replay.json`: `passed=true`, `badges=2`, `steps=17607`,
  `wall_clock_s=2557.03`, `vision_watchdog_triggers=0`, `battles_seen=130`,
  `cognitive_calls=83` (all live).
- After the retreat cap the arena row stayed 0; the Briney house revisit (15950)
  re-talked via the dialog retry and sailed → DEWFORDTOWN 15979 → Dewford Gym
  16332 (epoch 35) → second badge.
- Track D dev evidence only; official counts untouched (2/9). Next: Group B
  (stage_04-06) dev validation from `Emerald-GBAdvance/splits/stage_04_start.state`.

## 01:30 KST — Group B dev replays launched (stage_04-06)

- stage_04 port 8101 / JEV 8765, stage_05 port 8102 / JEV 8766, stage_06 port
  8103 / JEV 8767; max-iters 14000; outputs
  `pokemon-emerald-rust/reports/dev_replays/20261221_0130_groupB_stage0{4,5,6}/`.
- `dev_replay_stage.py` watcher duration 600s → 3600s (replay #8's DEWFORD
  watcher had already timed out after 10 min).

## 01:51 KST — Group B progress: stage_04 stuck in Map_1A_3C (Trainer Hill)

- stage_04: ROUTE111 (31,114) → warp (31,112) → MAP_TRAINER_HILL_ENTRANCE →
  location `Map_1A_3C` at step 3320. No porymap grid → `MAP_FALLBACK
  reason=no_porymap_grid loc=1A3C action=visual`; dims 15x9, 1-2 warps to
  `__EXIT__` (6,7)/(8,7); SDS_EMPTY n=0, goal None; then it oscillates
  pushing Left/Right from (7,7) to the __EXIT__ warp tiles (pos never
  changes; step 3847+). Stuck ~500 steps.
- stage_05: step 8777 (Petalburg Gym, epoch 32) — running.
- stage_06: step 12591 (Fortree City, epoch 29) — running.

## 02:26 KST — Group B still running

- stage_04: step 4838, still Map_1A_3C (badges 3 = start). Stuck.
- stage_05: step 24097 (Petalburg City / Route104; badges 4 = start; entered
  Petalburg Gym repeatedly at epoch 32).
- stage_06: step 28175 (Route120; badges 5 = start; entered Fortree Gym at
  18924/20897 and left again without the Feather badge).

## 02:33 KST — Group B: stage_05 FAIL (badges 4, 24393 steps, 4096 s)

- `stage_05_replay.json`: passed=false, badges=4, steps=24393,
  wall_clock_s=4096.22, vision_watchdog_triggers=0, battles_seen=164.
- Petalburg Gym entered 7 times (9142, 9723, 10184, ..., 24212) — each visit
  100–300 steps, left without the Balance badge. COG_PLAN then repeatedly picks
  GOTO_MAP:RUSTBOROCITYGYM (0.86) → gym hopping loop.
- stage_04 still Map_1A_3C (step ~4968); stage_06 still running (~31888).

## 02:52 KST — Group B: stage_06 FAIL (badges 5, 39821 steps, 5216 s)

- `stage_06_replay.json`: passed=false, badges=5, steps=39821,
  wall_clock_s=5216.33, vision_watchdog_triggers=0, battles_seen=260.
- Fortree Gym entered 14 times (431, 1626, 7369, 12517, ..., 22993); 20
  VIS_BATTLE lines in 18924-20900 (so it fights trainers there) but never
  gets the Feather badge; leaves after 40–200 steps each time.
- stage_04 still running (Map_1A_3C, step ~5200) — the only Group B replay
  still alive. Group B so far: stage_04 stuck, stage_05 FAIL, stage_06 FAIL.

## 02:55 KST — stage_05 Petalburg Gym analysis

- Gym ascii is 9x113: lobby y=105..111 (warp 1,105 / 7,105); rooms with
  trainers at (4,94),(4,81),(4,68),(4,55),(4,42),(4,29),(4,16), Norman at
  (4,2). Floor is all `^`; rooms connected by intra-map warps.
- First visit 148-1525: **17 VIS_BATTLE** (trainers fought), min y=17.
  Later visits (8777+): **0 battles**.
- After the epoch 29→32 advance the interacted_keys were cleared → SDS
  re-picks already-defeated trainers: obj:4,81 ×41, obj:4,94 ×40,
  obj:4,55 ×24, obj:4,42 ×19, obj:4,68 ×8, obj:4,16 ×7 = 139 picks, 0 battles.
- Never reached Norman (4,2): min y=17 over all visits.
- At the lobby `SDS_EMPTY objs=8 obj_tried=27 obj_hit=0` — trainers are
  unreachable by A* from the lobby (rooms only connected via warps).

### After the 4,16 trainer battle

- 903-907 reached (4,17) → obj 4,16 → battle 911-1015 (defeated).
- 1017: `SDS_PICK ... warp:25:PETALBURGCITYGYM@2,21` (bottom warps) instead of
  the top door (7,14). The string `7,14` never appears in the log (0 lines) —
  the top-door warp is not among the 5 candidates.
- COG_PLAN 1227/1429/1489 ev=blocked/stall → `opt=SWEEP_ROOM` 0.96 → walked
  out to PETALBURGCITY at 1525.
- Later visits: no battles; SDS re-picks the defeated trainers (see above).

### Reachability check (round 14)

- BFS on the gym ascii from (4,17) after the battle: 59 reachable tiles and
  (7,14) IS reachable (the top door is not geometrically blocked).
- Edge creation in `observe_map`: each observation recomputes the warp list
  (astar from the current player position) and appends new edges
  (`if !exists { entry.push(e) }`). So warp:32 likely exists — edge ids only
  show up in the log when picked, and the SDS_SCORE debug print is filtered by
  `c.key.contains("ROUTE104")` (sds_nav.rs), so there is no gym score trace.
- Arrival: jump at 901 from (1,53) to (7,20) — entered via the right-bottom
  warp pair (7,21)/(6,21), walked to (4,17).
- So the remaining question is scoring: after the trainer battle SDS picked
  warp:25 (2,21) among the room's warps. Next: widen the SDS_SCORE debug
  filter (env-driven) to get gym scores.

## 03:10 KST — env-driven SDS_SCORE debug + stage_05 debug replay

- `sds_nav.rs`: the SDS_SCORE dump filter is now `PP_SDS_DEBUG_MATCH`
  (default still ROUTE104; "*" = all; matches candidate key or map key).
- `run_parallel_stages.start_wsl_servers(..., extra_env="")` and
  `dev_replay_stage.py --sds-debug-match <substr>` pass it to the WSL server.
- pp-app 153/153. Replay: `.../20261221_0310_stage05_sdsdebug/` with
  `--sds-debug-match PETALBURGCITYGYM` to see the gym candidate scores.

### stage_05 SDS debug replay — warp 7,14 is a candidate but ties and never wins

- The debug match has to be set in the **worker** env (pp-app runs SDS), not
  the WSL server env — fixed (`751324a`). Replay `.../20261221_0305_stage05_sdsdebug/`.
- After the 4,16 trainer battle all 5 room warps score the same:
  warp:24 0.8337, **warp:25 0.8451**, warp:26 0.8337, warp:27 0.8451,
  **warp:32 @7,14 0.8451** → `SDS_PICK ... top1=0.845 top2=0.845 n=5`.
  The LAPJV/centered tie-break picks warp:25.
- warp:32 appears in SDS_SCORE 7 times but is **never picked** (0 SDS_PICK).
  The pick sequence after the battle: w25 → obj4,42 → w20 → w10 → obj4,81 →
  w8 → w4 → w2 → w3 → w5 → w0 (city exit) → obj4,94 → w15 → obj4,68 →
  w19 → w18 → w14 → w7 → … → leaves at 1525.
- So the top door is reachable and scored, but an equal-score tie is resolved
  arbitrarily (LAPJV) and never rotates to warp:32.

### Follow-up: the tie is actually broken by path length

- 1114 (after battle): SDS_PICK is again `obj:PETALBURGCITYGYM:4,16` (0.960) —
  the defeated trainer is re-picked (dialog retry/epoch clear).
- 1806: `SDS_PICK ... warp:24@1,21 top1=0.845 top2=0.834 n=5`. Scores there:
  warp:24 0.8451 (path 6), warp:25 0.261 (path 5, already used),
  warp:26 0.8225 (path 8), warp:27 0.8337 (path 7),
  **warp:32 0.8116 (path 9)** → the shorter path wins.
- So the row-2 "unvisited component" value falls with path length; the top
  door (7,14) always loses to nearer unvisited warps. The agent explores the
  nearest unvisited rooms first and leaves the gym before warp:32 ever wins.

### Room-band coverage and the tie rotation (round 16)

- Visited room bands in the first visit: 1 (4,16), 3 (4,42), 4 (4,55),
  5 (4,68), 6 (4,81), 7 (4,94), 8 (lobby). **Band 2 (trainer 4,29) and band 0
  (Norman) were never visited.**
- Band 2 is reached via warp:22 (7,53) or warp:23 (1,66). Both were candidates
  (15 and 8 SDS_SCORE lines) and scored 0.8451 (path 6) — tied with the winner
  — but were **never picked**. `obj:4,29` never appeared as a candidate (0).
- 15 SDS_PICK lines in the first visit had `top1=0.845 top2=0.845` (ties).
  The LAPJV column order always resolves to the same candidate → warp:32 and
  warps 22/23 never win.
- Change: `SdsNavState.pick_counts` (cleared on epoch reset) +
  `record_selected_directed` increments it; in `select_goal_sds`, when the
  winning row has candidates within 0.004 of top1, pick the least-picked tied
  candidate (equal count → lower index, i.e. keep the LAPJV winner).
  pp-app 153/153. Replay: `.../20261221_0320_stage05_tierotate/`.

### stage_05 PASS (Track D) with the tie rotation — badges=5, 1211 steps, 202 s

- `stage_05_replay.json`: passed=true, badges=5, steps=1211,
  wall_clock_s=202.2, vision_watchdog_triggers=0, battles_seen=5,
  cognitive_calls=7 (all live).
- Path: after the gym entry at 146 the tie rotation picks **warp:22 (7,53)
  ×8** → band 2 → **obj:4,29** → **warp:33 (1,27) ×2** → Norman (4,2) →
  badge 5. (warp:32 was not needed.)
- So the least-picked tie rotation fixed the gym deadlock: previous run was
  24393 steps FAIL badges=4, now 1211 steps PASS badges=5.

## 03:57 KST — stage_06 tie-rotate replay running (stuck on Route120)

- step ~23971, still 5 badges, location ROUTE120.
- SDS_PICK repeats `ROUTE120->warp:0:ANCIENTTOMB@7,54` (top1 0.397→0.428,
  win_r=4) while COG_PLAN opt=GOTO_MAP:FORTREECITYGYM (macro target) — the
  macro row is not winning on Route120.
- Earlier in this replay: Fortree Gym entered at ~? and left at 1206, then
  Route120/121, Pokemon Daycare, etc.

## 04:10 KST — stage_06: macro_target was None (sweep_damp 0.15 < 0.16 gate)

- COG_PLAN 25409 `ev=stall opt=GOTO_MAP:FORTREECITYGYM conf=0.942
  macro_allowed=true`, but the following SDS_CANDS at ROUTE120 shows
  `macro=None d_macro=99` → SDS keeps picking the ANCIENTTOMB warp (win_r=4).
  At ROUTE121 the same macro was `Some("FORTREECITYGYM") d_macro=3`.
- In `cognitive.rs::sds_row_bias` GOTO_MAP branch: `gm = eff * arena_damp`,
  `eff = conf_scale * healthy_scale * sweep_damp`; `sweep_damp = 0.15` when
  `protect_sweep` (room_pend != none || room_exit_blocked) → gm = 0.15 is just
  below the `gm > 0.16` gate → `macro_target = None`.
- Fix: gate with `gm_recover = conf_scale * healthy_scale * arena_damp`
  (without the routine sweep damp) inside the `allow_macro_target` recovery
  branch. pp-app 153/153. Replay:
  `.../20261221_0410_stage06_macrorecover/`.

### Replay progress (04:41)

- After the fix ROUTE120 shows `macro=Some("FORTREECITYHOUSE3") d_macro=2`
  (previously macro=None d_macro=99) — the recovery macro target now reaches
  SDS. COG_PLAN at 4317/4519 chose GOTO_MAP:ROUTE119 (conf 0.326/0.317).
- step ~16300, lv48, epoch 29 — at Lilycove City Contest Hall; still running.

## 05:23 KST — stage_06 macrorecover replay FAIL (badges 5, 37198 steps, 4746 s)

- `stage_06_replay.json`: passed=false, badges=5, steps=37198,
  wall_clock_s=4746.21, wd=0, battles_seen=201, cognitive_calls=181.
- **32 Fortree Gym entries** (previous 14) — still no Feather badge.
- Gym ascii 20x25 with special tiles (unicode) and many trainers; picks:
  `obj:FORTREECITYGYM:5,17 top1=0.881 top2=0.873` / `0.932 / 0.923` (near
  ties) → exit warp 0.010. Last visit 36599→36643 (44 steps).
- So the macro recovery gate did not fix the gym loop; next: analyse the
  Fortree Gym puzzle candidates/scores (SDS debug match FORTREECITYGYM).

## 05:35 KST — Fortree Gym analysis (stage_06)

- Atlas: 20x26, 6 trainers (4,14)(10,10)(5,17)(9,8)(4,23)(1,10), Winona
  (15,2), Gym guide (15,21), 15 one-way ledges (↓) at rows 6, 12, 17.
- Visit 11790-11837: goal obj:5,17 (Ashley) approach (5,18) face Up → walked
  from (15,24) to (4,19) (11806) → stuck 3 steps → at 11809 approach switched
  to (4,17) face Right → (3,19) → (2,19) → stuck → 11813 `SDS_CANDS n=2 …
  objs=0` → exit warp 0.194 → left at 11837.
- So the path to trainer 5,17 fails around (4,19)/(4,17); after that no object
  candidate is reachable from (2,19) (only the 2 exit warps).
- Next: check the one-way ledge (↓) handling in A* for this gym.

### Follow-up: virtual obstacles accumulate

- Layout metatile at (4,18) = 519 → secondary index 7 → attribute bytes
  `00000000` (normal floor, not a ledge). So the blocked UP move is not a
  tile-behavior thing.
- `SDS_EMPTY map=FORTREECITYGYM` at first entry (15,24): `eff_blk=4 virtual=3
  blocked_moves=4` → 3 virtual obstacles were already there from earlier
  visits; later `eff_blk=12 virtual=11 blocked_moves=11`.
- `pilot.rs` ~4516: on a blocked move the target tile is marked
  `mark_virtual_obstacle` (persistent until cleared) + `mark_blocked_move`.
  So bumps cascade: a floor tile becomes a virtual obstacle → paths cut →
  objs=0 → exit warp.
- Next: find why the first bump happened (virtual obstacles are cleared only
  at certain points: world_nav 3405/5722/6006).

### First bump sequence (visit 455-634)

- 455-473: Gym guide dialog at (15,22); then trainer 4,23 (Humberto) battle
  484-597 (3 VIS_BATTLE in this visit).
- 597-607: goal obj:4,14 → walked up to (4,19). 608: UP ×2 → still (4,19);
  610: UP → (3,19) LEFT → (2,19) → stuck → 615 TraverseEdge exit → left 634.
- `pilot.rs` ~4480: `stuck >= 3 && last_action_was_move && prev_move_dir ==
  last_dir` → marks the tile ahead (4,18) as a virtual obstacle.
- So the very first bump is the UP move from (4,19) to (4,18) — a normal
  floor metatile (519). Suspicious: false-positive stuck detection (e.g. a
  lagging state read) rather than a real wall.

### stuck counter details (round 22)

- `should_count_stuck(has_dl, last_action_was_move) = !has_dl || last_action_was_move`.
- `step_once`: `if last_xy == obs_xy { stuck += 1 }`; then
  `stuck >= 3 && last_action_was_move && prev_move_dir == last_dir && !has_dl
  && …` → `mark_virtual_obstacle` (tile ahead) + `mark_blocked_move` +
  `active_goal = None` (pilot.rs ~4480-4516).
- No pending-move / wait-for-settle logic was found in pilot.rs (no
  pending_move field) — a state read that lags after sending a move can
  increment `stuck`.
- `virtual_obstacles` / `blocked_moves` persist across map visits (SDS_EMPTY
  virtual=3 at re-entry) and are cleared only on epoch advance / unbox paths.

## 05:50 KST — fresh-visit virtual obstacle reset (stage_06)

- `world_nav.rs::observe_map` map-change block: when `vc_now >= 2` (re-entering
  a map), drop that map's `virtual_obstacles` and `blocked_moves` entries.
- Rationale: bump-derived obstacles persist across visits (cleared only on
  epoch advance / 12-transition when blocked_edges non-empty / unbox); in
  stage_06 the epoch stayed 29 → after the first bump the gym stayed broken
  (virtual=3 at re-entry, 11 later) → objs=0 → exit loop.
- pp-app 153/153. Replay: `.../20261221_0550_stage06_freshvisit/`.

### Replay progress (06:13)

- With the reset there are no more `SDS_EMPTY map=FORTREECITYGYM` lines
  (candidates exist again); 16 gym entries before step 3784 → left → no gym
  entry for ~9000 steps → 6 more entries (13126, 13433, 13775, …), each
  ~45 steps → exit.
- So the reset prevents the objs=0 collapse but the same bump at (4,19)
  recurs → still 5 badges (lv47, epoch 29), replay still running.
- 06:40: step ~26.6k, 48 gym entries (each ~45 steps), still 5 badges.
  Level dipped to 45 around step 18742 (whiteout?) then back to 48.

## 06:58 KST — stage_06 freshvisit replay FAIL (badges 5, 39952 steps, 4984 s)

- `stage_06_replay.json`: passed=false, badges=5, steps=39952,
  wall_clock_s=4984.06, wd=0, battles_seen=228, cognitive_calls=199.
- 48 gym entries total. First visit 3663-3705: same bump — actions UP ×2 at
  3679/3681 while pos stays (4,19) → target switches to (4,17) → (3,19) →
  (2,19) → exit.
- The fresh-visit reset prevents the objs=0 collapse but the bump recurs.
  Tile (4,18) is metatile 519 → secondary index 7 → attributes 0.
- So the bump cause is still unexplained; next step: inspect the state's
  tile/collision/elevation data at (4,18) (needs a state dump while in the
  gym — the 0.3 s /state polling never caught a gym window).

## 07:10 KST — tracer full-state dump option (--full-state-match)

- `trace_stage_state.py`: `--full-state-match <substr>` + `--full-state-max N`
  → while location contains the substring, save the full `/state` JSON to
  `<trace>.jsonl.full/full_NNN_step<N>.json`.
- `dev_replay_stage.py`: pass-through flags.
- Replay: `.../20261221_0710_stage06_fsdebug/` with
  `--full-state-match "FORTREE CITY GYM"` (will be stopped after the first
  gym dump).

## 07:25 KST — ROOT CAUSE of the Fortree Gym bump: elevation mismatch

- Full state dump `.../20261221_0710_stage06_fsdebug/stage_06_trace.jsonl.full/full_000_step315.json`.
- `map.porymap.raw_tiles` is the full 20x26 map with
  `[metatile, ?, collision, elevation]`:
  - (4,19) = [518,0,0,**3**], (4,17) = [518,0,0,**3**], (4,16) = [517,0,0,**3**]
  - **(4,18) = [519,0,0,0]** → elevation 0 while the room floor is 3.
  - gym elevations are only {0, 3}.
- pokeemerald `IsElevationMismatchAt`: mapElevation != playerElevation (unless
  ELEVATION_TRANSITION / MULTI_LEVEL) → COLLISION_ELEVATION_MISMATCH.
  Player elevation = the current tile's elevation (`ObjectEventUpdateElevation`).
- So from (4,19) (elev 3) the player cannot step onto (4,18) (elev 0) — the
  bump. `LiveMapData::is_walkable_tile` (ascii '.' only) ignores elevation →
  A* routes through elevation-mismatched tiles → bump → virtual obstacle.
- Fix direction: parse elevation from the state map tiles / porymap.raw_tiles
  and exclude elevation-mismatched tiles from walkability relative to the
  current tile's elevation.

### Elevation hypothesis contradiction (round 27)

- The trace shows the agent walking across elevations without a bump:
  (14,23) elev 3 → (14,22) elev 0 → (13,22) elev 3 (freshvisit 3665-3667).
  Metatile 513/519 (elevation 0) are NORMAL behavior, passable.
- pokeemerald sets the player template elevation to ELEVATION_TRANSITION
  (field_player_avatar.c 1391) and IsElevationMismatchAt returns FALSE for
  ELEVATION_TRANSITION → if the player's currentElevation stays transition,
  elevation never blocks.
- So elevation mismatch alone does not explain the (4,19)→(4,18) bump.
  Next: verify the live collision map (from memory) at (4,18), or the
  IsMetatileDirectionallyImpassable path.

## 07:30 KST — tracer --full-state-pos; dump at (4,19)

- `trace_stage_state.py --full-state-pos x,y` (+ dev_replay_stage pass-through):
  dump the full /state JSON when the player is at that position.
- Replay: `.../20261221_0730_stage06_posdump/` with `--full-state-pos 4,19`.
- Purpose: the state's 15x15 `map.tiles` window is read from the live RAM map
  buffer (metatile_id | collision<<10 | elevation<<12) — standing at (4,19)
  puts (4,18) inside the window so we can compare the live collision bit with
  porymap raw_tiles.

### Live window at (4,19): (4,18) is collision 0, elevation 0 = ELEVATION_TRANSITION

- posdump full state at step 584 (player at (4,19)): window tiles[6][7] =
  [519,0,0,0]; metatile_info: NORMAL, collision 0, elevation 0, passable.
  Live window == porymap (no runtime collision change).
- pokeemerald `global.fieldmap.h`: ELEVATION_TRANSITION = **0**, ELEVATION_SURF
  = 1, ELEVATION_DEFAULT = 3, ELEVATION_MULTI_LEVEL = 15.
- `IsElevationMismatchAt` returns FALSE when elevation == TRANSITION or
  mapElevation == TRANSITION → (4,18) elevation 0 is a transition tile →
  allowed. Elevation does NOT block after all.
- Other checks: no coord_events (map.json), no script setmetatile/setcollision,
  rotating gate type is 0, no object at (4,18), behavior NORMAL, in bounds.
  None of the pokeemerald collision checks should block.
- So the bump is still unexplained by map data. Next: player state (facing /
  currentElevation not in state), input/queue effects, or read the player
  object's currentElevation from memory.

## 07:45 KST — tracer --save-state-pos: save a state at (4,19) for experiments

- `trace_stage_state.py --save-state-pos x,y` → POST /save_state once when the
  player is at that position (`--save-state-out`, wsl_path conversion).
  dev_replay_stage.py pass-through (`<stage>_pos_4_19.state`).
- Replay: `.../20261221_0745_stage06_savestate/`.
- Next: load that state in a fresh server and experiment (press UP manually,
  inspect memory: player facing/elevation, collision).

### Experiment from the saved state → ROOT CAUSE: Fortree Gym ROTATING GATES

- Loaded `stage_06_pos_4_19.state` in a fresh server: pressing UP ×5 at
  (4,19) does not move (reproduced). LEFT → (3,19) works; UP from (3,19)
  blocked ((3,18) collision 1); RIGHT → (4,19); DOWN → (4,20) → (4,21).
- From (2,19) pressing UP → (2,18) is also blocked although (2,18) is
  collision 0, elevation 3 (same as (2,19)) — hold_frames=8 via /action
  doesn't help either. So it is not elevation or collision bits.
- The alternate BFS path to (4,17) without (4,18) is
  (4,19)→(3,19)→(2,19)→(2,18)→(2,17)→(3,17)→(4,17) — but UP from (2,19)
  is blocked too.
- pokeemerald `rotating_gate.c`: `GetCurrentMapRotatingGatePuzzleType()`
  returns **PUZZLE_FORTREE_CITY_GYM for Fortree City Gym** →
  `CheckForRotatingGatePuzzleCollision` is active. Fortree gates:
  (6,7) T2 90, (9,15) T2 180, **(3,19) T2 90**, (2,6) T1 90, (9,12) T1 0,
  (6,23) T1 0, (12,22) T1 0, (6,3) L4 180.
  A gate covers x gateX-2..gateX+1, y gateY-2..gateY+1 → the gate at (3,19)
  covers x1..4, y17..20 → includes (4,18),(4,19),(2,19),(2,18).
- So the "bump" is a rotating-gate collision, not map data. The runtime does
  not model rotating gates: it marks the gate tile as a virtual obstacle and
  gives up. Next: model/rotate gates (or at least don't treat a bump on a
  gate tile as a permanent wall).

### Rotating gate mechanics (from pokeemerald rotating_gate.c)

- `CheckForRotatingGatePuzzleCollision(direction, x, y)`: for each gate whose
  4x4 area (gateX-2..gateX+1, gateY-2..gateY+1) contains (x,y):
  `rotationInfo = RotatingGate_GetRotationInfo(direction, x-gateX+2, y-gateY+2)`
  (4 tables 4x4: N/S/W/E → GATE_ROT_CW/ACW(arm, longArm) or NONE).
  - if rotationInfo != NONE and the gate HasArm(arm): if CanRotate → rotate
    (animation) → return FALSE (collision stays NONE → the player moves);
    else return TRUE → COLLISION_ROTATING_GATE (blocked).
- Gate orientations live in **VAR_TEMP_0** (byte array); the state does not
  expose VAR_* or the gate sprites → the runtime cannot see orientations.
- Fortree gate data (rotating_gate.c): 8 gates with shape/orientation.
  Runtime has no rotating-gate support (grep: no 'rotat'/'gate' in pp-app).
- Next options: (a) port the gate model (config + orientation from RAM),
  (b) generic push-retry heuristic (on bump try approaching the gate from
  other sides instead of marking a permanent virtual obstacle).

## 08:10 KST — gate simulator + BFS (rotating gate puzzle)

- Wrote a Python simulator of rotating_gate.c (arm layouts, rotation tables,
  CanRotate, HasArm) with the Fortree config and the state's collision grid:
  `.../20261221_0730_stage06_posdump/gate_sim.py`.
- Sim reproduces the observation: from (4,19) UP → gate 2 (3,19) `block`
  (CanRotate false: rotated arm hits (3,18) collision 1); LEFT free;
  (3,19) UP static-blocked (3,18 collision 1); at (2,19) UP → sim says
  **rotate gate 2 clockwise** (CanRotate true).
- BFS from (4,19):
  - Model A (rotation only, player stays): 2928 states visited → **no goal
    reachable** (goals: (15,3),(14,2),(16,2),(15,1)).
  - Model B (rotation + player moves to target tile): solution found,
    83 steps to the goal area.
  - scripts: gate_bfs_rot_no_move.py, gate_bfs_rot_move.py.
- BUT the replay observation at (2,19) UP was "no move" → contradicts model B;
  the gate orientations at the saved state may already differ from the config
  initial values (bumps earlier in the replay), so the sim's assumption is
  uncertain. Next: read VAR_TEMP_0 (gate orientations) from RAM to pin down
  the actual state, then re-run the BFS.

## 08:20 KST — gate orientations from VAR_TEMP_0 → model ported to Rust

- `memory_reader.py`: state.game.temp_vars = read_game_var(0x4000..0x4003)
  (VAR_TEMP_0..3). From the saved (4,19) state: **[513,257,768,513]** →
  orientations [1,2,1,1,0,3,1,2] (config initial [1,2,1,1,0,0,0,2]; gates
  5,6 changed during the replay).
- Probe on the loaded state: LEFT → (3,19); LEFT → (2,19) and temp_vars[1]
  257→258 (gate 2 orientation 1→2) → **the rotation happens on the move into
  the tile (rotate + move)**; UP from (2,19) blocked (orientation now 2);
  RIGHT → (3,19) rotated back 2→1.
- So Model B is right. BFS from (4,19) with the actual orientations: 83 steps
  to (14,2) (adjacent to Winona).
- Ported to Rust: `crates/pp-app/src/rotating_gate.rs` — ARM_LAYOUT,
  ROT_INFO, has_arm, can_rotate, gate_check (MoveOutcome), plan_path (BFS
  over (x,y,orientations), ledge-aware), fortree_gates(), orientations_from_
  temp_vars; 2 tests. pp-app **155/155**.
- Next: wire into the pilot — detect gate map (gate config + temp_vars),
  plan_path to the goal, execute the direction sequence.

## 08:55 KST — gate planner wired into pilot (Fortree: reaches trainer 5,17)

- pilot.rs `rotating_gate_next_dir(st, map, goal)`: gates_for_map +
  temp_vars orientations → plan_path to the goal's target tile → first
  direction. Hook right before `match goal` sends it via send_and_wait
  ("model_gate_rotate"). GATE_DBG prints under PP_NAV_DEBUG.
- Replay from the (4,19) state (`.../20261221_0840_stage06_gateplan2/`,
  1011 steps, 210s, badges 5): **gate plan works** — plan=10 at (4,19),
  moves (4,19)→(4,20)→(3,20)→(2,20)→…→(5,18) → battles trainer (5,17)
  (battles_seen 1). This trainer was unreachable before.
- After the battle SDS candidates n=6: `SDS_PICK` exit warp top1=0.882 vs
  obj 15,21 top2=0.869 → **exits the gym** (step 515). Then wanders in
  Fortree (macro=Some(FORTREECITYGYM) d_macro=1), max-iters 800 ended.
- So the SDS candidate scoring does not know gate reachability (the plain
  A* from the gate-side positions fails) → the exit wins by 0.013.
  Next: make the SDS candidate scoring gate-aware.

## 09:00 KST — gate-aware SDS candidate scoring

- rotating_gate.rs: `reachable_distances` (BFS over (x,y,orientations) → min
  steps per tile) + thread-local `current_orientations` (pilot sets it each
  step from state.game.temp_vars).
- sds_nav.rs `enumerate_candidates`: when the map has gates and orientations
  → `gate_dist` computed once; object candidate path_len/reachability now
  comes from gate_dist (instead of astar) → objects behind gates become
  candidates.
- Replay `.../20261221_0910_stage06_gatesds/` (from (4,19)): SDS_CANDS n=9
  (was 6); SDS picks 15,21 / 4,14 / 5,17 → trainers 10,10 / 9,8 → at step
  1039 goal **Interact (15,3) Winona** (previously never reachable).
- BUT: step 10 → after interacting trainer (4,23) from (4,22): scr=dialog
  with empty dialog text for ~990 steps (no battle) → candidates collapse
  (n=2 → exit warp) → leaves the gym again.
- Next: investigate the dialog stall at (4,22) (screen=dialog, text='', no
  battle) — screen classifier false positive or a prompt.

## 09:50 KST — dialog fix → stage_06 PASS (from the (4,19) state)

- Screenshot at step 11 shows a real dialog box ("Don't get distracted staring
  at WINONA…") while RAM dialog text is empty → has_dl false and
  strong_visual_dialog false → the dialog branch guard failed → fell through
  to the gate hook which pressed UP/RIGHT forever (no A → dialog never
  advanced).
- Fixes in pilot.rs:
  1. dialog branch guard now also accepts `vis.screen_family == "dialog"`.
  2. gate hook only runs when `vis.screen_family == "field_overworld"`.
  3. `advance_or_escape_dialog` gets dialog evidence
     `has_dl || screen_family == "dialog"` (with has_dl false it always took
     the sidestep branch → never advanced).
- Result: replay from the (4,19) state
  `.../20261221_0945_stage06_dlgfix2/`: **passed=true, badges 6, steps 1547,
  wall 165.91s, battles 5, cognitive 4, wd 0**.
- From the official stage_06_start.state (Track D): **PASS** — badges 6,
  steps 2056, wall 301.87s, battles 6, cognitive 11, wd 0
  (`.../20261221_0950_stage06_from_start/stage_06_replay.json`).
- Official `stage_clear_counts.json` unchanged (2/9; Track D doesn't count).

## 10:00 KST — stage_04 blocker: unknown map id 0x1A3C = TrainerHill_Entrance

- stage_04 replay (`20261221_0130_groupB_stage04`) got stuck at step 3320 after
  entering Trainer Hill from ROUTE111 (31,114)→warp→`Map_1A_3C`: map_id
  0x1A3C is not in the vanilla MapLocation enum → location "Map_1A_3C" → no
  porymap grid → `MAP_FALLBACK action=visual` (dims 15x9) → SDS_EMPTY n=0 at
  (7,7) → loop.
- Evidence the map is TrainerHill_Entrance: runtime objects
  (11,6),(4,9),(14,9),(5,14),(14,15) match the atlas stationary_npcs
  (Attendant, Nurse, Clerk, girl); atlas dims 19x17.
- Fix: ROM_TO_PORYMAP_MAP alias `"Map_1A_3C" → "TrainerHill_Entrance"`
  (utils/mapping/porymap_state.py).
- Re-running stage_04 from its official start state (Track D).
- Status mid-run: `20261221_1000_stage04_hillmap` reached ROUTE111 and from
  ~step 4245 is stuck at (11,62): goals obj:ROUTE111:28,51 (28,52) then
  TraverseEdge ROUTE112 border (0,28) etc.; position oscillates
  (11,62)↔(10,62); blocked_edges=3-4. Has not reached Trainer Hill yet
  (the earlier run entered 1A3C at step 3320 — different trajectory, likely
  because of the dialog-evidence change). Replay still running (max 12000).

### stage_04 second blocker: Route 111 vicious sandstorm (needs Go-Goggles)

- Tiles (11..14,61) carry coord_events
  `Route111_EventScript_ViciousSandstormTriggerDown` (VAR_TEMP_3=0):
  without ITEM_GO_GOGGLES → msgbox "The sandstorm is vicious!" →
  `Route111_EventScript_PushDownFromRoute` → the player is pushed back.
- Go-Goggles are given by the rival in LavaridgeTown (map_script on
  VAR_LAVARIDGE_TOWN_STATE=1, after beating Flannery).
- The runtime has no coord-event awareness (grep: no coord_event in pp-app)
  → the SDS still thinks the border path (ROUTE111->border:left:ROUTE112,
  path=53) is reachable → loop: (11,61) → dialog → pushed back to (11,62).
- blocked_edges=1 (a LavaridgeTown_Gym_B1F edge); the goal_attempt_steps
  (95) counter is spread across many alternating goals so no border edge
  gets blocked.
- Next: treat the sandstorm trigger tiles as blocked without Go-Goggles, or
  generically: a dialog-pushback loop → mark that tile as a virtual obstacle.

## 10:20 KST — dialog pushback detection (Route111 sandstorm)

- pilot.rs: new field `dialog_pushback: Option<((i32,i32), Button)>`.
  When a visual dialog starts (dialog_streak == 1) record
  (player pos, last_dir). When the dialog ends and the player is exactly
  one tile back (dpos - dir), mark `dpos` as a virtual obstacle and clear
  active_goal → the SDS routes around the Route111 sandstorm trigger tiles
  (11..14,61).
- Rerun: `20261221_1020_stage04_pushback` from stage_04_start.state.
  - The agent reached ROUTE111 (12,62) at step 3041, tried the sandstorm tiles,
    and at step 3059 the SDS candidate set changed (n=15→9, border path
    51→18) → it switched goal to obj:ROUTE111:18,101 and moved away (south).
    → pushback detection worked; the sandstorm loop is gone.
  - Then ROUTE111 → (step 5403) ROUTE118 → (6560) ROUTE110; badges still 3.
    Replay still running (max 12000).
  - Final (killed at 14094 steps, badges 3): wandered ROUTE111↔110↔112↔103↔118;
    macro target ROUTE113GLASSWORKSHOP while SDS_PICK keeps choosing
    ROUTE111->warp:3:MIRAGETOWER1F@19,58 (top1 0.75 vs 0.72).
    Sandstorm virtual obstacles got cleared again: sandstorm tiles revisited
    at 8382+ (24 visits after the fix), blocked_edges back to 0.
  - No Flannery defeat; stage_04 still open.

### pushback replay analysis (timeline)

- Lavaridge gym visits 1213-2492. At 2261-2479 a gym-trainer battle
  (obj LAVARIDGETOWNGYMB1F:13,17 from (13,18); battle lasted ~218 steps).
  After it the agent left the gym and wandered.
- 3949-4041 Trainer Hill (`Map_1A_3C`) — the alias works, no stuck (90 steps).
- Then ROUTE112→ROUTE111→Mauville→Route118→Route110→Route103→Route112→…
- At 8383 back at ROUTE111 (13,62) with goal MIRAGETOWER1F (19,58) → the
  sandstorm virtual obstacles had been cleared by then → the sandstorm loop
  can return. Suspect: pilot clears `virtual_obstacles` when a path is empty
  (pilot.rs 6130/6586) or in the unbox block (5830).

## 11:00 KST — persistent `script_barriers` (dialog-pushback tiles)

- world_nav.rs: new field `script_barriers: HashSet<(String,i32,i32)>` +
  `mark_script_barrier` (inserts into script_barriers and virtual_obstacles)
  + `reapply_script_barriers` (re-inserts them into virtual_obstacles).
- pilot dialog pushback now calls `mark_script_barrier`.
- After every `virtual_obstacles.clear()` (pilot 4 sites: whited-out, unbox,
  2 empty-path; world_nav 4 sites: epoch, transitions>=12, …) →
  `reapply_script_barriers()`.
- pp-app 155/155 tests; rerun `20261221_1100_stage04_barrier` from
  stage_04_start.state.
  - step 2895 ROUTE111 sandstorm area (goal border ROUTE112) → pushback →
    script_barriers marked → step 2956 `border=[] blocked_edges=3` →
    the border candidates stay gone (persistent fix works).
  - then ROUTE111 → 4057 Trainer Hill (1A3C) → TRAINERHILL1F → 5109 ROUTE118
    (TERRACAVEENTRANCE) → 7314 ROUTE103 (ALTERINGCAVE) → 7631 badges 3.
    Replay still running.
  - sandstorm tiles: 26 visits right after the barrier mark (2958-3010),
    none after → the barrier held. At 9694 ROUTE111→ROUTE112 (39,46) via the
    west border (0,66) — a different connection, not through the sandstorm.
  - COG_PLAN (cognitive, ev=stall) keeps choosing
    GOTO_MAP:ROUTE111OLDLADYSRESTSTOP (conf 0.917); SDS macro target follows.
    Badges 3; replay still running.

## 11:50 KST — barrier2: fresh-visit reapply helps, but a trainer battle clears the barrier again

- Found another clear path: the fresh-visit reset `virtual_obstacles.retain(…!=mk)`
  (world_nav ~1721, when vc_now>=2) dropped the script barriers on map
  re-entry → added `reapply_script_barriers()` there (d0e936f).
- Rerun `20261221_1135_stage04_barrier2`: pushback at 2717 (13,61) and 2727
  (11,61) → SDS n 15→9 at 2724, n=7 border=[] at 3411 → barrier holds.
- At 3430 a trainer battle starts (obj ROUTE111:11,71 from (11,70)) →
  after the battle (3560) candidates are n=15 border paths 112/63 again and
  sandstorm tiles are visited again from 3571 ((11,61) 18 times) → the
  barrier is lost after the battle.
- Next: find the battle-exit graph reset that drops virtual obstacles.

## 12:00 KST — battle-exit `virtual_obstacles.retain` was dropping the barriers

- Found in pilot.rs battle-exit block:
  `if !self.pre_battle_map.is_empty() { self.graph.virtual_obstacles
  .retain(|(m,_,_)| m != &self.pre_battle_map); … }` → removed the barriers.
  Added `reapply_script_barriers()` right after the retain.
- Rerun: `20261221_1145_stage04_barrier3` from stage_04_start.state.
  - sandstorm visits 2565-2608 (6 states) → pushback → barrier marked →
    **no more visits after** (battles at 6251/6476/6646 → 0 sandstorm
    visits after 6251) → the battle-exit reapply works.
  - still wandering: 3697 Trainer Hill (1A3C) → 4333 Mauville bike shop →
    6900 ROUTE103 → ALTERINGCAVE; badges 3. Replay still running.
  - later: re-entered ROUTE111 from Mauville at 7826 → the SDS candidate
    list alternates between barrier-active (n=15, border=[down:MAUVILLECITY])
    and barrier-gone (n=17, border=[left ROUTE113 148, ROUTE112 99]) within
    the same steps; paths 148/99 vs 101/52 for the same border.
    sandstorm visits resumed 7984-7994 ((13,61),(12,61),(11,61)).
  - → the barrier state toggles; need to find the second clear (possibly
    another virtual_obstacles mutation path or two different eff_blk
    snapshots per step).
  - The toggle happens around Interact-with-NPC steps at (18,100)/(18,101)
    (7899 n=16 down-border → 7901 n=17 left-borders → 7909 n=15 down-only →
    7913 n=17 again). Suspect a dialog-path clear without reapply.
  - Replay at 9560 (ROUTE112), badges 3.

### barrier3 late (9200+): cognitive rest-stop loop again

- COG_PLAN from 9200 onward repeatedly GOTO_MAP:ROUTE111OLDLADYSRESTSTOP
  (conf ~0.90); SDS_PICK = ROUTE111->warp:2:…RESTSTOP@26,18 top1 0.677
  top2 0.000 → the candidate exists (candidate astar thinks it reachable).
- Python grid BFS with the 4 sandstorm tiles blocked: (0,66) reachable,
  (0,7) not, (26,18) not → candidate presence means the barrier is again
  not in eff_blk (toggle state).
- Replay at 10225 (ROUTE112), badges 3.
- Added `vobs=`/`bmv=` counts to the SDS_CANDS debug line to see whether
  virtual_obstacles really toggles or only the candidate astar result does.
  Rerun: `20261221_1230_stage04_barrier4`.

## 13:10 KST — sbar=4 but vobs=0 after battle exit (reapply not effective?)

- barrier6 (`20261221_1250_stage04_barrier6`): after the sandstorm pushbacks
  vobs=4, sbar=4 → border candidates blocked (n=9 path 18).
- battle 2927-3124 → at the 3124 exit **vobs 4→0 while sbar stays 4** → the
  clear wiped virtual_obstacles and the reapply did NOT restore them, even
  though the battle-exit block calls reapply right after the retain (and the
  whited-out branch too).
- The code path has no early return in the battle-exit block; the source is
  correct. Need to find whether another clear runs after reapply in the same
  step, or the reapply call is skipped.
- barrier6 ran to 16072 steps (ROUTE104 pretty petal flower shop); killed.

## 13:20 KST — barrier toggle ROOT CAUSE fixed (pilot.rs UI-streak retain)

- barrier6 log at step 3124: after the battle exit `SDS_CANDS` shows `vobs=4 sbar=4`
  (battle-exit reapply works), then in the SAME step `vobs=0 sbar=4`.
- Root cause: `pilot.rs` UI-streak recovery block (`if self.ui_streak >= 2`) does
  `virtual_obstacles.retain(|m| m != cur_loc)` and `blocked_moves.retain(...)`
  without `reapply_script_barriers()`. The 4 ROUTE111 sandstorm barriers were
  dropped there. Every other virtual_obstacles clear site already had a reapply.
- Fix: added `self.graph.reapply_script_barriers()` after the retain; added
  regression test `world_nav::axis1_live_ram_tests::
  script_barriers_survive_map_scoped_retain_when_reapplied`.
- `cargo test -p pp-app`: **156/156** pass. `cargo build --release -p pp-app` OK.
- Track D replay `20261221_1325_stage04_barrier7` running from
  `Emerald-GBAdvance/splits/stage_04_start.state` (port 8101 / JEV 8765,
  max-iters 14000). At step 1753: Lavaridge Gym 1F, barriers still held.
- Group N Track D evidence so far (non-official, official counts untouched at 2/9):
  - stage_02 PASS: badges=2, steps=17607, wd=0
    (`20261221_0040_stage02_retreat_cap/stage_02_replay.json`)
  - stage_05 PASS: badges=5, steps=1211, wd=0
    (`20261221_0320_stage05_tierotate/stage_05_replay.json`)
  - stage_06 PASS from official start: badges=6, steps=2056, wd=0
    (`20261221_0950_stage06_from_start/stage_06_replay.json`)
  - stage_01, stage_03: official Track R PASS on manifest b6f25919 (2/9 = 22.2%).
  - stage_07..09: Track D not started yet.

## 13:55 KST — stage_04 ROOT CAUSE 2: stale Lavaridge Gym porymap warp table

- barrier7 (after the UI-streak reapply fix) reached 11425 steps but still 3 badges.
  Flannery (13,9) was never an SDS candidate on 1F; after the last B1F trainer SDS had
  only exit warps and left the gym.
- Warp-graph analysis with the repo porymap data said B1F (10,18) -> 1F (12,12)
  (the Flannery region above the one-way ledges). Observed arrival was 1F (10,18).
- Compared `pokemon_env/porymap/data/maps/LavaridgeTown_Gym_{1F,B1F}/map.json` with
  pokeemerald master: 1F has **22 warps vs 26** and B1F **14 vs 24**; order and
  dest ids differ. `data/layouts/.../map.bin` SHA-256 is identical
  (7E802F74...B27AF9), so only the stale warp list is wrong.
- Audited all 518 map.json files against the pokeemerald master tarball: exactly these
  two maps mismatch. Patched `warp_events` from the master JSON (1F 26, B1F 24).
  Reciprocity check passes (1F exit pair shares one town warp - normal).
- Restarted Track D replay: `20261221_1358_stage04_warps` (port 8101, JEV 8765,
  max-iters 14000, stage_04_start.state).
- Also started first Track D replays for Group C: `20261221_1335_stage07_first`
  (port 8102 / 8766) and `20261221_1335_stage08_first` (port 8103 / 8767).

## 14:05 KST — Group C first Track D replays: two missing puzzle mechanics

- stage_07 (`20261221_1335_stage07_first`): 6 badges (Stone..Feather) at Mossdeep Gym,
  ~9k steps. Enters the gym at 153, leaves 1838, re-enters 2361 and stays. SDS has 291
  trigger picks, cycling GreenFloorSwitch (15,34) <-> PurpleFloorSwitch (23,24).
  Root cause: Mossdeep Gym is the **rotating-tile puzzle** (pokeemerald
  `src/rotating_tile_puzzle.c`): colored arrow objects shift 1 tile along their arrow
  and rotate CCW when the matching color floor switch is stepped on. The runtime has
  no model of the moving arrow objects, so the static porymap grid is stale.
  (Map data matches pokeemerald master; 14 warps / 36 objects / 26x36.)
- stage_08 (`20261221_1335_stage08_first`): 7 badges (incl. Mind) at Sootopolis Gym.
  Enters 1F at step 203 -> B1F -> loops; `vobs=18 bmv=18`, SDS candidates collapse to
  2 -> 1 (warp only, top1=0.010). Root cause: Sootopolis Gym **ice puzzle** with
  `VAR_ICE_STEP_COUNT` cracked-ice stairs (`setstepcallback STEP_CB_SOOTOPOLIS_ICE`);
  the runtime has no ice-slide / cracked-ice model.
- Both need a generic mechanic model (like the Fortree rotating gate port). Not done yet.
- stage_04 after the warp fix: re-entered the gym and is using the restored warps
  (picks warp:20 @4,16 etc. which exist only in the corrected table), fighting trainers.

## 14:20 KST — stage_04 ROOT CAUSE 3: A* crossed intermediate warp tiles

- After the warp data fix (`20261221_1358_stage04_warps`) the agent got to
  B1F (8,10) with goal B1F warp17 at (8,6) (-> 1F (8,6)). The A* path went
  through (8,9) = B1F warp2, so the game teleported it to 1F (9,9).
  From 1F (9,9) the reachable warps are 0,1,2,3,24 (not 20), so SDS picked the
  town exit (top1 0.771 vs 0.761) and left the gym again.
- Root cause: `astar_path_field` only added `+200` cost to intermediate warp
  tiles (`warp_set`) instead of blocking them; `astar_exact_field` reuses it.
  Correct route (directed BFS, fixed data, 35 steps): 1F (8,9) warp3 ->
  B1F (8,9) -> (8,6) warp17 -> 1F (8,6) -> (10,6) warp20 -> B1F (10,6) ->
  (12,12) warp23 -> 1F (12,12) -> Flannery (13,9).
- Fix: block intermediate warp tiles in `astar_path_field` (goal tile allowed).
  New test `astar_path_field_blocks_intermediate_warp_tiles`.
  One pinned test (`row0_heal_inside_arena...`) had a fixture player standing
  on a wall row (3,4) in town whose only neighbour was the door warp; after the
  block the town edges vanished. Moved the fixture player to the walkable
  (3,2) (intent unchanged). `cargo test -p pp-app`: **157/157**.
- Rebuilt release and restarted: `20261221_1425_stage04_warpblock`.
  stage_07/08 first replays stopped (blocked by the puzzle mechanics; also
  freed the binary lock for the rebuild).

## 14:45 KST — stage_04 ROOT CAUSE 4: arena outside-exit only detected near entry tile

- Debug replay `20261221_1435_stage04_sdsdebug` (PP_SDS_DEBUG_MATCH=LAVARIDGETOWNGYM) at
  1F (9,9) step 3164 (after B1F warp2 -> 1F (9,9)), candidates n=4:
  - warp0 -> town @13,18 path=13 raw row2 0.771, row4 0.691
  - warp1 -> town @14,18 path=16 raw row2 0.743
  - warp2 -> B1F @10,18 path=10 raw 0.01 (floored)
  - warp24 -> B1F @13,17 path=14 raw row2 0.761
  - pick warp0 town (top1 0.771 vs 0.761).
- `is_outside_exit = dest != map && !arena_maps.contains(dest) && is_entry`, where
  `is_entry` = candidate tile within 3 tiles of the map entry tile (8,9). The town
  door (13,18) is 14 tiles away, so it was NOT an outside exit: it was scored as an
  interior arena portal via f_prog (0.771).
- Fix: while `arena_unfinished`, any edge leaving the arena
  (`dest != map && !arena_maps.contains(dest)`) counts as outside in
  has_interior_action, row2 f_prog, row4 arena_portal_f/outside_damp and row5
  outside_damp. `cargo test -p pp-app`: **157/157** pass.
- Rebuilt; replay `20261221_1450_stage04_arena_exit` with the same debug match.

## 15:05 KST — stage_04 ROOT CAUSE 5: entry-warp cooldown suppressed a nearby DIFFERENT warp

- After the arena outside-exit fix, the (9,9) decision picks warp24 -> B1F (13,17)
  (0.761 vs town 0.010 floor). Good. But the agent then bounced among interior
  warps and never saw the route warps: SDS_SCORE has ZERO warp17/20/23 lines.
- At B1F (8,9) after warp3, candidates n=7 = warps 1,3,4,6,7,8,20. A directed BFS
  says warp17 (8,6) is reachable; it was missing from candidates.
- Candidate loop: `is_entry = |tile - entry_tile| <= 3` and
  `if is_entry && current_step < entry_warp_cooldown_until { continue; }`.
  entry_tile (8,9) -> warp17 (8,6) distance 3 -> treated as the entry warp ->
  skipped for 12 steps. The route warp never became a candidate (HD-04 proximity
  false positive).
- Fix: `DynamicWorldGraph.entry_warp_tile: Option<(i32,i32)>` records the exact
  arrival warp event (from the same nearest-warp-to-prev_map search in
  observe_map). The cooldown skip now matches only that warp's (x,y)
  (DynamicEdgeKind::Warp); the proximity `is_entry` scoring is unchanged.
  New test `entry_warp_cooldown_skips_only_the_arrival_warp_not_a_nearby_warp`.
  `cargo test -p pp-app`: **158/158**. Rebuilt; replay `20261221_1515_stage04_entrywarp`.

## 15:40 KST — stage_04 ROOT CAUSE 6: non-triggerable warp events (metatile behavior 0)

- After the entry-warp cooldown fix, warp17 became a candidate (0.8815) and was picked
  twice. The player reached B1F (8,6) but the warp never triggered: 3 steps at (8,6),
  then `EDGE_BLOCKED` after the 95-step cap, `SDS_CANDS n=0`, then warp17 with path=0
  -> loop.
- Checked pokeemerald `IsWarpMetatileBehavior` + arrow warps. Master's Lavaridge Gym
  warp_events include **decoy warps on plain behavior-0 tiles**: 1F 4
  ((4,18),(3,6),(4,16),(13,17)); B1F 9 ((5,9),(2,15),(3,14),(3,10),(5,6),(5,2),(8,6),
  (10,6),(14,6)). These never trigger. The repo's old 22/14 warp list was a curated
  functional-only list (but its dest ids were scrambled).
- Fix:
  - `porymap_json_builder`: `WARP_TRIGGER_BEHAVIORS` set; per-warp `triggerable`
    computed from the metatile behavior at the original warp coords; the grid/ASCII
    warp overlay only for triggerable warps.
  - `porymap_state.simplified_warps`: pass through `triggerable`.
  - Rust `LiveMapData::from_json`: drop warps with `triggerable:false`.
  - the ascii override for both gyms was stale (exits at row 19 instead of master
    arrow warps at row 18; B1F (13,17) S missing) -> fixed to master layout.
  - test `from_json_drops_non_triggerable_warp_events`; `cargo test -p pp-app` **159/159**.
  - WSL builder verification: 1F triggerable 22/26, B1F 15/24 (matches direct behavior).
  - With functional-only warps a directed BFS finds Flannery (416 states, 71 steps).
- Rebuilt; replay `20261221_1545_stage04_triggerable`.

## 15:55 KST — triggerable must come from the layout, not the override ASCII

- After the triggerable filter, replay 1545 never went to the gym. LavaridgeTown's
  gym door (5,15) was marked triggerable False.
- Root cause: triggerable was computed from `metatiles`, which come from the ASCII
  override when one exists. The town override marks the gym door as '#' (the real
  layout is ANIMATED_DOOR with collision 1: you walk INTO the door) -> behavior NORMAL.
- Fix: compute triggerable from `layout_parser.get_metatiles_with_behavior(layout_name)`
  (raw layout) instead; skip filtering for override maps with a coordinate offset
  (PetalburgCity_Gym_Lobby).
- Verification (WSL builder): LavaridgeTown 6/6, gym 1F 22/26, B1F 15/24 triggerable.
- Restarted replay `20261221_1600_stage04_triggerable2` (no Rust rebuild needed).

## 16:10 KST — stage_04: arena outside-exit damping was still too weak after usage decay

- replay `1600_stage04_triggerable2`: with triggerable warps the agent got through 5 of
  the 8 route warps (@8,9 -> @4,16 -> @3,10 -> @3,6 -> @5,2) and then, at 1F (11,18)
  step 3300, candidates n=3:
  - town exit 0.0726 (row4)
  - interior warp3 @8,9 0.0624 (row2) / 0.0529 (row4)
  -> town exit picked (0.073 vs 0.073 tie) -> left the gym.
- The 0.12 outside_damp was not enough: usage decay floored the interior candidate.
- Fix: 0.88 -> 0.98 in the outside_damp formulas (row4, row5) -> 0.02 factor while an
  unfinished arena still has interior actions. `cargo test -p pp-app`: **159/159**.
- Rebuilt; replay `20261221_1615_stage04_arena_damp`.

## 16:25 KST — stage_04: has_interior_action quota (comp_uses<4) disabled the outside damping

- replay `1615_stage04_arena_damp`: at 1F (11,18) step 3231 the town exit scored 0.554
  (undamped) and the interior warp3 0.01 -> exit picked.
- `has_interior_action` was false: the interior warp3 (B1F 8,9) has comp_uses >= 4 and
  dest_comp_unvisited false -> not counted as interior action -> outside_damp never
  applied (the 0.98 change had no effect).
- Fix: while arena_inside (arena unfinished) ANY non-outside edge counts as interior
  action (drop the comp_uses/visited quota for that test); outside_damp = 0 when
  has_interior_action && outside_eff (row4 and row5) -> the exit is ABSENT.
- `cargo test -p pp-app`: **159/159**. Rebuilt; replay `20261221_1635_stage04_arena_lock`.

## 16:35 KST — stage_04: floor-level 0.0056 gap broke the tie rotation (3-warp cycle)

- replay `1635_stage04_arena_lock`: the arena lock works (0 town-exit picks), stayed in the
  gym, reached route warps up to @7,2 once. But the pick distribution was dominated by 3
  warps: 1F @2,15 x79, 1F @3,14 x58, B1F @13,17 x52 (others ~16-20); @10,6 and @12,12
  were never picked.
- Cause: at floor 0.010 the top candidate 0.0156 (warp7 @2,15) exceeded TIE_EPS 0.004 vs
  the rest 0.010 -> not tied -> tie rotation never applied -> the same top warps repeated.
- Fix: `FLOOR_TIE = 0.02`: when top_score <= 0.02, all candidates with v <= 0.02 in the
  winning row are treated as tied (least pick_count wins).
- `cargo test -p pp-app`: **159/159**. Rebuilt; replay `20261221_1650_stage04_floor_tie`.

## 17:05 KST — stage_04 Track D PASS (badges=4, steps=7618)

- Replay `20261221_1650_stage04_floor_tie`: the floor-tie rotation broke the 3-warp
  cycle. The agent traversed the 8-hop route and reached Flannery at step 7275
  (1F (13,12) -> Interact obj 13,9); battle at 7290; badge 4.
- `stage_04_replay.json`: passed true, badges 4, steps 7618, battles_seen 9,
  wall_clock_s 1372.0, cognitive_fallbacks 0, vision_watchdog_triggers 0.
- Official `stage_clear_counts.json` unchanged (Track D dev only; still 2/9 official).
- Next: stage_09 Track D (target_champion).

## 17:30 KST — stage_09: triggerable filter removed the Elite Four room warps (script-opened doors)

- stage_09 replay `20261221_1710_stage09_first`: starts at Ever Grande Pokemon League 1F
  -> Hall5 -> Sidney's room at step 15 -> beat Sidney at step 461 -> SDS_CANDS n=1 (obj)
  -> interact -> SDS_EMPTY n=0 warps=0 -> stuck with no candidates.
- Cause: the Elite Four room warp tiles have static metatile behavior NORMAL (closed
  door). A post-battle script opens them: `PokemonLeague_EliteFour_SetAdvanceToNextRoomMetatiles`
  sets (6,1) OpenDoor_Frame and (6,2) OpenDoor_Opening; WalkInCloseDoor closes the entry
  door. Our triggerable filter dropped both warps.
- Fix: `SCRIPTED_DOOR_MAPS` exception in porymap_json_builder (the 5 E4 rooms) -> all
  their warps triggerable. Verification: E4 rooms 2/2 triggerable; Lavaridge unchanged
  22/15; town 6/6; Hall1/2/5 only the top door (5,1) triggerable (as expected).
- Expected flow: restored warps make `duel_corridor_chamber` true -> arena_like -> the
  arena lock holds the agent in the room (Sidney interact = interior action); after the
  battle the interact is exhausted -> outside exits allowed -> (6,2) -> HALL1 -> (5,1)
  -> Phoebe's room.
- Python-only change (no Rust rebuild). Restarted: `20261221_1735_stage09_e4door`.

## 17:45 KST — stage_09 Track D PASS (champion, 3634 steps)

- Replay `20261221_1735_stage09_e4door`: Sidney (step 461) -> HALL1 (474) -> Phoebe
  (483) -> Glacia (1355 -> 1887) -> HALL3 (1896) -> Drake (2739 -> HALL4) -> Champion
  room (2767) -> HALL OF FAME (3633).
- `stage_09_replay.json`: passed true, is_champion true, badges 8, steps 3634,
  battles_seen 7, wall_clock_s 370.36, vision_watchdog_triggers 0.
- With the E4 warps restored the arena lock held the agent in each room until the
  member was beaten, then the opened door warp (6,2) -> HALLn -> top door (5,1) -> next
  room worked.
- Official counts unchanged (Track D dev only; 2/9 official).
- Remaining puzzle blockers: stage_07 (Mossdeep rotating tiles), stage_08 (Sootopolis
  ice slide).

## 18:00 KST — stage_07: rotating-tile puzzle model (`rotating_puzzle.rs`)

- replay `20261221_1750_stage07_after_fixes` (current binary) still cycled Purple switches
  (23,21)<->(23,24): 496 trig picks. The SpecialTile score decays with `uses`, but
  `trigger_comp_uses` is keyed by the component id, which changes when statues move ->
  uses resets -> the same switch wins again.
- New module `rotating_puzzle.rs` (ported from pokeemerald `src/rotating_tile_puzzle.c`):
  - arrow metatiles 0x250..0x277: color=(mt-0x250)//8, dir=(mt-0x250)%8 (row width 8;
    dir 0..3 = right/down/left/up). Switch color c moves every statue on a color-c arrow
    one tile along the arrow.
  - builder emits `rotating_tiles` {tiles, statues, switches, warp_pairs (raw self-map
    teleports)} -> porymap_state compact JSON -> app.py /mcp/get_map_data -> pilot sets
    graph.rotating_puzzle from the mcp raw.
  - Rust BFS over statue configurations (switch presses + self-map teleport warps) ->
    sequence maximising reachable area (initial 109 -> 152 tiles):
    Blue, Green, Green, Purple, Red, Red, Red (7 presses).
  - select_new_goal: while a plan step is pending -> WalkTile to that switch tile
    (detour to a plain neighbour when already standing on it - coord events trigger on
    enter only). observe_map: on player move, if on a switch tile -> apply the shift and
    advance plan_idx (re-solve if a different color was pressed).
  - tests: 3 new -> **162/162**.
- rebuilt; replay `20261221_1815_stage07_rotating_model`.

## 18:20 KST — stage_07: plan target in another warp-free component -> warp hop

- First rotating-model replay `20261221_1815_stage07_rotating_model`: goal became
  WalkTile (8,10) (Blue switch) but the player got stuck at (7,30)<->(7,31).
  The warp-free component from the entrance is 51 tiles (vs 109 with teleports);
  (8,10) is only reachable via warps and the runtime A* does not traverse teleport warps.
- Fix: in select_new_goal flood-fill the warp-free component; if the target is not in
  it, `RotatingPuzzle::warp_hop_toward` (component BFS over self-map warp pairs) returns
  the first warp tile to step on -> WalkTile to that warp tile.
- tests 162/162; rebuilt; replay `20261221_1825_stage07_warp_hop`.

## 18:30 KST — stage_07: teleport landed ON the next warp tile -> goal_tile == player

- replay `20261221_1825_stage07_warp_hop`: the warp-hop navigation worked (goals: warp
  hops -> (8,10) Blue -> (15,34) Green -> ... -> (8,6) Red). After the (8,12) teleport
  to (7,18), the hop tile is the player's own tile -> WalkTile{player} -> no movement.
- Fix: goal_tile == player -> detour to a plain neighbour ('.' or '^') then come back
  (warp / coord events trigger on enter only).
- tests 162/162; rebuilt; replay `20261221_1830_stage07_warphop2`.

## 18:40 KST — stage_07: static statue obstacles (solid_obstacles) blocked the path

- replay `20261221_1830_stage07_warphop2`: the detour worked (teleport landed on (7,18)
  -> detour -> ...). But at (8,9) with goal (8,6) the pilot could not walk: the flood-fill
  path (8,9)->(7,9)->(7,8)->(7,7)->(7,6)->(8,6) exists in the grid, yet
  `astar_path_field` returned empty.
- Cause: astar also blocks `map.solid_obstacles()` - the statue objects from the static
  porymap template (initial positions). After the switch presses the statues moved, so the
  template is stale (blocks old tiles, does not block the new ones).
- Fix: `RotatingPuzzle::apply_to_objects(&mut LiveMapData)` rewrites the
  OBJ_EVENT_GFX_TRICK_HOUSE_STATUE object coordinates to the simulated statues; called in
  pilot right after map.objects is finalized (covers cached maps too).
- tests 162/162; rebuilt; replay `20261221_1840_stage07_statue_obstacles`.

## 18:50 KST — stage_07: hop BFS bounced back through the warp just used

- replay `20261221_1840_stage07_statue_obstacles`: statues now move (A* passes the
  cleared tiles); the agent got through Blue -> Green -> Green -> Purple (goal 23,24),
  then hopped (23,20) -> teleport (9,18) -> hop (9,18)=itself -> detour -> teleport
  back -> loop (23,20)<->(23,24) ~200 picks.
- Cause: after a teleport the player stands ON the destination warp tile.
  warp_hop_toward's BFS starts there and takes the start tile's own warp (the back-warp)
  as the first hop -> hop == start -> detour -> step back on -> teleport back -> loop.
- Fix: skip the warp at the BFS start tile (t != start). Python sim confirms:
  (23,24)->(23,20)->(9,18)->(7,18)->...
- tests 162/162; rebuilt; replay `20261221_1850_stage07_skipstart`.

## 19:00 KST — stage_07: sticky warp hop (hop flip loop)

- replay `20261221_1850_stage07_skipstart`: after the skip-start-warp fix the hop from
  (9,18) became (1,23), but one step later from (8,18) the recomputed hop was (9,18)
  (the warp back to (23,20)) -> teleport back -> loop (23,24)<->(23,20)<->(9,18).
- Cause: the hop is recomputed on every select_new_goal from the current tile, and the
  skip-start-warp rule only holds while the player stands exactly on the warp tile.
- Fix: `RotatingPuzzle.hop: Option<Tile>` sticky hop - keep the chosen hop while it is
  still in the warp-free reachable set; clear it when the target becomes reachable, on a
  switch press, or when the plan is re-solved.
- tests 162/162; rebuilt; replay `20261221_1900_stage07_stickyhop`.

## 19:10 KST — stage_07 sticky hop: next blocker is the flood/A* passability mismatch

- replay `20261221_1900_stage07_stickyhop`: the sticky hop fixed the hop-flip loop
  (goals: 1,33 -> 15,34 -> 23,24 -> 23,20 -> ... -> 1,23). Then at (6,20) with goal
  (1,23) the player oscillated (6,20)<->(7,20): the flood fill treats 'N' (live
  objects) as passable, but A* blocks solid objects - (5,20) is the trainer Blake.
- Next: make the hop flood exclude solid obstacles (or let SDS fight the blocking
  trainer before following the puzzle plan).

## 19:20 KST — stage_07: the blocking N tiles are unfought trainers

- replay `20261221_1900_stage07_stickyhop` at (6,20), goal (1,23): flood with N = 22
  tiles (includes (1,23)); flood without N = 7 tiles (no). The N tiles on the path are
  Blake (5,20), Samantha (4,23) (trainers) and statue (5,21). 4 battles in this run
  (130/247/423/582) - neither Blake nor Samantha.
- So the solver/flood model treats trainers as passable while the runtime A* blocks
  solid objects. Next: let SDS fight the blocking trainers (fall back to SDS when the
  N-aware flood cannot reach the target), or model trainers in the solver.

## 19:40 KST — stage_07: solver/flood passable must exclude solid objects (trainers)

- With trainers as obstacles the puzzle is still solvable (Python sim: 599 states,
  sequence [1,1,1,2,2,4,4,4,1], best area 119) - a different sequence than before.
- Fix: the rotating-puzzle passable closure (both in observe_map and select_new_goal)
  now excludes `map.solid_obstacles()` (trainers + the simulated statues via
  apply_to_objects) instead of just '#'. If no walkable route remains (no hop),
  select_new_goal falls through to SDS (e.g. fight the blocking trainer).
- tests 162/162; rebuilt; replay `20261221_1940_stage07_solidpass`.

## 20:00 KST — stage_07: ROT_PUZZLE debug logging (press / plan / statues)

- replay `20261221_1940_stage07_solidpass` cycled around the Purple switch (23,24):
  goals WalkTile 23,24 x149, 24,24 x100, 23,21 x50, Interact 23,22 x50. The new solver
  plan is [1,1,1,2,2,4,4,4,1] (no Purple) -> the simulation state likely diverged.
- Added PP_NAV_DEBUG logging in `RotatingPuzzle::observe`:
  `[ROT_PUZZLE press color=.. plan_idx=../.. solved=.. statues=[..]]` and
  `[ROT_PUZZLE solve colors=[..] statues=[..]]`.
- tests 162/162; rebuilt; replay `20261221_2000_stage07_rotdbg`.

## 21:00 KST — stage_07: solver goal = leader adjacency (not max reachable area)

- The ROT_PUZZLE log showed: initial plan [1,2,2,3,4,4,4] -> an off-plan Purple press
  (SDS fallback) cleared it -> re-solve gave `colors=[]` / `[3,3,3]` -> purple cycle.
  Max-reachable-area stalls in a local cycle once the state is off the optimal path.
- Python check: from the post-off-plan-press state, goal = reachable component
  adjacent to Tate/Liza is solvable: 599 states, [1,1,1,2,2,4,4,4,1].
- Fix: builder `rotating_tiles.leaders` = [[23,7],[24,7]] (OBJ_EVENT_GFX_TATE/LIZA);
  `RotatingPuzzle.leaders`; `solve()` now BFS-stops at the first state whose reachable
  component is adjacent to a leader (max-area only as fallback when no leaders).
- tests 162/162; rebuilt; replay `20261221_2100_stage07_leadergoal`.

## 21:30 KST — stage_07: solids debug shows 44 objects (expected 36) incl. out-of-bounds

- `[ROT_PUZZLE solids=37 objs=44 sample=[...]]`: trainers are included (5,20),(4,23) but the
  object list has 8 more entries than the 36 porymap templates and includes out-of-bounds
  coords (28,29),(12,36). Those stale/extra solids change reachable areas -> solve still
  [1,2,2,4,4,4] instead of the NPC-aware [1,1,1,2,2,4,4,4,1].
- Likely source: pilot `visit_objects` accumulation (map.objects is merged with objects
  seen on previous iterations, including phantom/stale entries).
- Next: filter out-of-bounds / non-template objects from the solid set used by the
  puzzle solver (or from map.objects generally).
- Commit: solids debug log. tests 162/162.

## 2026-12-22 05:20 KST — stage_07: stale statue bump obstacles + plan walk closure

- Replay `20261222_0300_stage07_partyswitch` (steps 26975, badges 6, FAIL): the
  puzzle was re-solved after a whiteout, then the pilot looped `WalkTile (7,6)`
  from (8,6) for ~23000 steps.
- Root cause 1: a bump into a statue at (7,6) (while color-4 presses had a
  statue there) recorded a virtual obstacle and a directed blocked move. The
  next press moved the statue off (7,6) but the stale bump obstacles stayed, so
  the A* could no longer use the solver's route and the target became
  unreachable (WalkTile path empty -> B -> same goal -> loop).
- Root cause 2: after a same-switch press the pilot stands on the plan's switch
  target and must step off + back on; the detour picked the first raw '.' cell
  neighbour without checking the walkable closure -> it picked the statue tile
  again.
- Root cause 3: the WalkTile A* did not know that other switch tiles are
  actions: walking to (8,10) crossed the (8,6) switch -> off-plan press ->
  plan cleared -> re-solve loop.
- Fix (world_nav.rs): when `RotatingPuzzle::observe` changes the statue
  configuration, invalidate bump-derived obstacles for that map
  (virtual_obstacles except script_barriers, blocked_moves, blocked_obj_tiles,
  temp_dynamic_obstacles) and re-apply script barriers. The walkable closure
  now also excludes virtual_obstacles; the detour neighbour must be in that
  closure (otherwise fall through to SDS).
- Fix (pilot.rs): WalkTile A* blocks every switch tile except the plan target
  and the player's tile while a plan step is pending
  (`RotatingPuzzle::blocked_switches_for_plan`).
- Tests: 165/165 pp-app (3 new: stale bump obstacle invalidation, detour uses
  walkable closure, blocked switch set excludes target/player).
- Also observed: heal urgency stays 0 at 57% HP (dynamic threshold 0.38-0.65);
  after the whiteout the party is 100% HP and the gym trainers stay defeated,
  so the retry fights Tate & Liza at full HP. No heal change made.
- Next: rebuild release, replay stage_07 from `stage_07_start.state`.

## 2026-12-22 06:10 KST — stage_07: rotating-puzzle fix worked; double battle (Tate & Liza) blocked

- Replay `20261222_0525_stage07_stalebump` (max-iters 25000, stopped at step 12162):
  the rotating-puzzle fixes worked — after the whiteout the solver re-solved the
  puzzle (`solve colors=[4,4,4,1]` -> ... -> `colors=[]`) and the pilot reached
  Tate & Liza at full HP (184/149/158) at step 3642. It still lost (step 4161).
- After the 2nd whiteout grind mode turned on (arena_whiteouts>=2, lv 52) but
  Mossdeep City has no grass route (routes 124/125/127 are water) -> the pilot
  looped city<->gym/houses; levels stayed 52/50/49 and it lost a third time.
- Root cause of the double-battle loss: `gBattleTypeFlags` was read at
  0x02022AAE with u16 and old bit masks; the pokeemerald symbol file gives
  `02022fec g 00000004 gBattleTypeFlags`, bits DOUBLE=1<<0, TRAINER=1<<3,
  MULTI=1<<6. `is_double_battle` was therefore always false.
- Fixes: `pokemon_env/memory_reader.py` — correct BATTLE_TYPE_FLAGS address
  (u32), BATTLE_COMMUNICATION 0x02024332, BATTLERS_COUNT 0x0202406C, correct
  bit masks, and drop the stale gBattleTypeFlags secondary `is_in_battle`
  check (the flags are not cleared at battle end). `pilot.rs::best_move_slot` —
  when `is_double_battle`, penalise the all-adjacent moves (EARTHQUAKE,
  MAGNITUDE, EXPLOSION, SELF_DESTRUCT, SURF) x0.15 so Swampert stops killing
  its own ally.
- Tests: pp-app 167/167 (new: double_battle_does_not_pick_ally_hitting_spread_move).
- Next: replay `20261222_0610_stage07_doublefix` with the fix.

## 2026-12-22 06:00 KST — stage_07 Track D PASS (double battle fix)

- Replay `20261222_0610_stage07_doublefix` (port 8102, JEV 8766, max-iters 25000):
  **PASS** badges=7, steps=2529, wall=250.0s, wd=0, battles_seen=8.
  `is_double_battle` was true for 164 trace samples during the Tate & Liza
  fight (was always false before the address fix).
- The ally-hitting spread-move penalty let Swampert/Gardevoir/Blaziken win the
  double battle without losing the ally: badge 7 (Mind Badge).
- stage_07 Track D now PASS; remaining Group N: stage_08 (Sootopolis Gym ice
  puzzle; needs an ice/cracked-ice model).

## W2 status (unchanged, fail-closed)

## 2026-12-22 06:55 KST — Track R Group A running; stage_03 Mauville Gym loop observed

### 08:45 KST — stage_01: border IS picked (85x) but pilot stalls at (2,11)

### 08:55 KST — (1,11) object is the Oldale FootprintsMan story blocker (not a phantom)

### 09:05 KST — stage_01 story: Route103 rival battle happened, but never returns to Birch lab

- Trace: ROUTE 103 trainer battle 4510..4659 (is_trainer_battle True), then
  back on Route 103 at (10,4) with the same money 3300 / level [7].
- After that: location histogram (step>4659) = OLDALE TOWN 1596, ROUTE 101
  165, ROUTE 103 58, OLDALE MART 56, HOUSE2 55, ... **LITTLEROOT TOWN only 5,
  PROFESSOR BIRCHS LAB 0**.  `has_pokedex` stays False the whole run.
- So the missing story step is: return to Littleroot -> Birch's lab -> Pokédex
  (then FLAG_ADVENTURE_STARTED clears the FootprintsMan blocker).

- SDS_PICK at (2,11): `obj:OLDALETOWN:1,11` top1=0.902 (Interact target (2,11)
  face Left) -> dialog, then falls back to HOUSE2 0.844 etc., then comes back.
- pokeemerald: OldaleTown object MANIAC (graphics 39) = FootprintsMan
  (`OldaleTown_EventScript_FootprintsMan`, `OldaleTown_EventScript_BlockedPath`):
  blocks the west Route102 path until FLAG_ADVENTURE_STARTED; after that
  `OldaleTown_EventScript_NotBlockingPath`.  So (1,11) is a legit story gate,
  not a phantom object (the temp pokeemerald map.json has him at 8,9 — the ROM
  state puts him at the blocking tile 1,11).
- Implication: the pilot has not advanced the Littleroot/Birch story enough
  (FLAG_ADVENTURE_STARTED unset) and keeps pushing the blocked west exit
  instead of doing the story (badges 0, lv 7).

- Debug replay picks `OLDALETOWN->border:left:ROUTE102` 85 times (top1 0.767,
  then 0.758, 0.691) and walks toward tile (0,10) with push Left, but the
  position stalls at (2,11) for many consecutive steps (4079..4083, 4206..4210,
  ...).  After the first attempts `blocked_edges=1`, vobs=2..3, bmv=1.
- House warp scores DO get cleared suppression (0.857 -> 0.397 -> 0.01), so
  candidate scoring is not the final blocker; the physical path (2,11)->(0,10)
  is.
- Suspect: an unexpected runtime object at (1,11) (graphics_id 39,
  movement_type 9, range 0) — not in porymap OldaleTown object_events — blocks
  the way, plus 2-3 accumulated virtual obstacles.

### 08:30 KST — stage_01 Oldale loop: ROUTE102 border loses to house warps, then candidate collapse

- stage_01 Track D debug replay `20261222_0815_stage01_dbg` (00_init state,
  --sds-debug-match OLDALE): at step 4026 (pos 1,10) the SDS row-4 scores are
  OLDALETOWNHOUSE1 0.857 / MART 0.847 / HOUSE2 0.842 / ROUTE103 0.761 /
  **ROUTE102 border 0.786** / ROUTE101 0.411 → the pick is HOUSE1, not the
  border.  blocked_edges=1 afterwards (border timeout), vobs=2, bmar=0, sbar=2.
- By step 6105 all SDS_PICK top scores collapse to ~0.05 (ledger saturation,
  n=7, row3 Interact objects only) and the pilot loops Oldale forever
  (badges 0, pot=0, money=3300).
- This is the same candidate-competition / ledger-collapse pattern as the old
  stage_02 issue (fixed then with macro row exemption).  Next: compare the
  row-4 border formula vs the house-warp discover formula (what changed after
  12-20 15:57 when stage_01 passed at 9603 steps).

### 08:10 KST — Group A result after trigger-use fix: stage_02 PASS, stage_03 PASS, stage_01 FAIL

- Group A (07:15 start, `group_A_trackR_20261222_0715.out.log`):
  - stage_03 PASS badges=3 steps=1407 wd=0
  - stage_02 PASS badges=2 steps=6731 wd=0
  - stage_01 **FAIL** badges=0 steps=10349 (max-iters 12000) — official 2/9
- stage_01 diagnosis: spends 2815 trace samples in OLDALE TOWN, oscillates
  (1,10)<->(0,10); `pot=0, money=3300, m_proto=shop_safe_buy_single`;
  enters OLDALETOWNMART (3,7) but leaves 2 steps later (9805 -> 9807), never
  reaches ROUTE102 (COG_PLAN GOTO_MAP:ROUTE102 conf 0.987).  Previous stage_01
  Track R PASS was 9603 steps (12-20 manifest b6f25919).
- Suspect: shop visit / shop_urgency path (Mart entry exits immediately) —
  next: stage_01 Track D debug replay with --sds-debug-match OLDALE.

### 07:15 KST — stage_03 loop root cause + fix (Track D PASS 1698)

- Root cause: the server overlays the player marker `P` on the player's own
  grid cell, so when the pilot stands on a `*` gym-trigger tile the cell is
  `P` and `observe_component`'s `map.cell(player) == Some('*')` check fails.
  `trigger_comp_uses` therefore never incremented: every SDS_SCORE for
  `trig:MAUVILLECITYGYM:*` matched uses=0 exactly (0.931/(1+0.02*path)), so
  the switch tiles never decayed and the pilot alternated the same two
  switches forever.
- Fix (world_nav.rs `observe_component`): accept `Some('P')` as a trigger
  cell too (`matches!(cell, Some('*') | Some('P'))`) + PP_NAV_DEBUG
  `[TRIG_USE ...]` line.
- Verification: `20261222_0720_stage03_trigdbg` Track D **PASS** badges=3,
  steps=1698, wd=0 (trigger scores now decay: 0.497 after uses>0).
- Track R Group A was killed and restarted 07:15 after re-freezing the model
  set (new exe hash); clear counts still 0/9.

- Group A launched 06:35 (`group_A_trackR_20261222_0635.out.log`) after freeze +
  clear-count reset (0/9).
- stage_01 at 6087 steps (Oldale/Route103), stage_02 at 10733 (Route116) —
  still progressing (stage_02 Track D pass was at 17607 steps).
- **stage_03 loops in MAUVILLECITYGYM**: pos (4,12) -> (0,15) -> (4,12) ...
  (~7k steps, badges 2). Debug replay `20261222_0650_stage03_dbg`
  (8101/8766, --sds-debug-match MAUVILLE) shows the picks alternate
  `obj:...:5,2` (Wattson, 0.873) and `trig:...:4,12` (0.862) / `trig:...:0,15`
  (0.817) with the row-2 weight 0.98; the pilot cannot reach the Wattson
  interact tile (5,3) and keeps toggling the electric floor switches.
- The last stage_03 pass (steps=1644) was on the 12-20 manifest, before the
  tie-rotation (ed705a9), arena-exit damping (89d66f8/e93a3e5/452a9c9/
  55accb1), fresh-visit reset (f39f880) and gate/rotating/ice changes. Suspect:
  SDS candidate/ledger scoring change after 12-20 16:00 (needs bisect/replay).
- Next: wait for Group A results, then fix stage_03 and redo Track R.

### stage_08 notes (next; Sootopolis Gym ice puzzle)

**Implemented 06:30 KST (commit 1d35601).**  Builder emits `ice_puzzle`
(64 thin tiles, 6 stair tiles with thresholds 8/28/67, 70-tile plan via
`_build_ice_plan` Hamiltonian path 7+19+38=64); `mcp_get_map_data` exposes it;
new `ice_puzzle.rs` models on_enter (count=1), observe (thin -> cracked,
count++, unlock + addvar 1 at 8/28/67), `next_target`, `apply_to_map`
(unlocked '↓' stairs become '.'); `world_nav.observe_map` drives it and
`select_new_goal` returns `WalkTile(next plan tile)`.  pp-app 171/171.
Replay `20261222_0630_stage08_ice` (8103 / JEV 8767, max-iters 25000).

**stage_08 Track D PASS (06:30 KST).**  `20261222_0700_stage08_ice3`:
badges=8, steps=1307, wall=158.1s, wd=0, battles_seen=1.
- First ice replay (`20261222_0630_stage08_ice`) overshot: a normal
  same-direction hold (16,0) walked two tiles `(8,20)->(8,18)` and the goal
  `(8,19)` was already cracked -> fell to B1F.  Fix: for ice plan steps send
  exactly one tile (no batching).
- Second (`20261222_0645_stage08_ice2`): `(16,1)` still walked two tiles on
  the unlocked stair `(8,16)->(8,14)` -> stepped `(8,14)` twice -> cracked ->
  fell.  Fix: ice step uses `(10,8)` (same as the obj-walk single-tile path).
  Replay ice3 then followed the 70-tile plan, beat Juan (badge 8) and passed.
- Group N Track D now PASS for stage_01..09 (01/03 official Track R earlier;
  02,04,05,06,07,08,09 Track D).

- `SootopolisCity_Gym_1F` has 64 THIN_ICE tiles (metatile behavior 38) and no
  MB_ICE (32); `SootopolisCity_Gym_B1F` has no ice.  The 6 stair tiles
  (x=8, y=4/5, 10/11, 15/16) are SLIDE_SOUTH (71) metatile 527 until unlocked;
  the script sets metatile 0x207 (Stairs) at VAR_ICE_STEP_COUNT 8 / 28 / 67
  (OnFrame adds 1 -> 9/29/68).  OnTransition sets VAR_ICE_STEP_COUNT = 1.
- Stepping on THIN_ICE: VAR_ICE_STEP_COUNT++, tile -> CRACKED_ICE (0x20E) after
  a short delay.  Stepping on CRACKED_ICE: VAR_ICE_STEP_COUNT = 0 and the tile
  breaks -> OnFrame FallThroughIce warps to B1F.  Cracked state persists via the
  row vars / SetSootopolisGymCrackedIceMetatiles.
- Threshold arithmetic: 7 + 19 + 38 = 64 = exactly the number of THIN_ICE tiles
  (each unlock adds 1), i.e. the puzzle is a Hamiltonian path over the ice
  tiles.  The runtime has no ice model yet (THIN_ICE is walked as a normal
  floor).
- The builder also emitted a spurious `rotating_tiles` block for Sootopolis 1F
  (metatile range overlap, 0 switches); `RotatingPuzzle::from_map_json` now
  returns None when switches are empty (commit fd4bdc9).
- stage_08 first replay `20261221_1335_stage08_first` reached the gym 1F/B1F
  (step 15485) and was killed mid-run; start state
  `Emerald-GBAdvance/splits/stage_08_start.state` (7 badges, Lv 55/54/54).

- `check_slice_non_inferiority.py --self-test` and `slice_routing.py --self-test`
  pass. A slice-metrics producer over the real model holdouts has NOT been built
  yet: UI v4 `stage_id` covers only 0..7 and the 5 vulnerability slices have no
  dataset tags, so a 14-slice metrics file cannot be produced honestly today.
- Consequence: no candidate has passed Phase 3.5, so **no shared refit has been
  promoted** and the frozen models stay as-is (no side effect). Per-slice
  adapters are only required when a candidate gate verdict is `regressed`;
  the decision layer is ready but adapter artifacts do not exist yet.

## 2026-12-22 09:35 KST — W0/W1/W2 isolation-gate close-out

- **W0/W1/W2 static gate passes.** New entry point
  `python tools/harness_isolation_gate.py` writes
  `pokemon-emerald-rust/reports/harness_isolation_gate.json`:
  `passed=true`, 12/12 checks. It runs the four slice/adapter self-tests, checks
  the authority documents, verifies the POKE-G7 report is fresh with 9/9 stages
  and 0 route/mask flips, and scans routing sources for stage/map literals.
- **W2 fail-closed infrastructure completed.** Added
  `build_slice_metrics.py` (per-sample → `slice-metrics/1`, per-slice bootstrap
  seed 20260501+i, missing slice = exit 2), `audit_slice_labels.py`,
  `orthogonal_adapter.py` (anchor logit preservation 2.49e-14), and
  `slice_routing.py --artifact-index` SHA-256 adapter binding. The slice gate
  now also rejects empty slice dicts and component mismatches.
- **W1 isolation boundary test added.** `active_partial_row_ids` is the single
  boundary before `double_center_with_none`; a new test edits T4-excluded rows
  and proves the partial matrix + LAPJV assignment are bit-identical.
  `pp-app`: 172/172, `pp-types`: 12/12. The debug-only `ROUTE104` literal was
  removed from `sds_nav.rs`; `POKE-G1 audit` and `POKE-G7 stage-canary` PASS.
- **W2 promotion decision: keep the shared frozen models unchanged (no side
  effect).** `slice_label_coverage.json` is the honest blocker: all three
  components have no per-sample tags for the five vulnerability slices; indoor
  policy lacks `stage_01` (stage tags 02–09 only) and UI lacks `stage_09`.
  Therefore no slice-metrics file exists, `check_slice_non_inferiority.py`
  would return `regressed` (missing slice), and no refit/adapter is activated.
  This is the contract's fail-closed path, not a shared-model pass.
- **Still not promoted:** Unit-RMS and the column pre-filter remain opt-in
  candidates only (the earlier Unit-RMS attempt regressed 11 pinned SDS tests);
  no synthetic model artifact changed. W3 validation continues with the
  existing frozen set; model retraining requires new vulnerability-slice data.

## 2026-12-22 10:05 KST — Group A Stage 01: epoch-reopen candidate ranking

- **Root cause (not a phantom object).** Latest debug replay
  `20261222_0815_stage01_dbg` reaches Route 103 and wins the rival battle
  (`has_pokedex=false`), then loops Oldale/Route103. At step 5312 the cognitive
  options are only `ADVANCE_FRONTIER`, `GOTO_MAP:OLDALETOWNHOUSE1`,
  `GOTO_MAP:ROUTE102`; Birch Lab is not offered. JEV training data has the
  exact post-rival `OLDALETOWN` examples with
  `GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB` as gold. An offline `/plan` probe
  on the frozen JEV model changes the choice from `OLDALETOWNHOUSE1` (0.838)
  to Birch Lab (0.881) as soon as the option is present.
- **Fix (`world_nav.rs`, domain-neutral).** `rank_cognitive_candidates` now
  re-opens previously visited, large non-service indoor rooms once per
  milestone epoch (`epoch > 0`, not yet in `epoch_visited`), at tier 3.
  `reopenable_rooms` is structural (walkable area > 110, no map connections);
  tiny houses are never reopened. First attempts that reopened all visited
  houses caused a reopened-house macro loop, so the guard was added and
  regression-tested. No stage id / map name / coordinate is consulted.
- **Verification in progress.** `pp-app` 173/173, `pp-types` 12/12. Full Track D
  replay from `00_init` is running (`20261222_1025_stage01_epoch_reopen_guard2`);
  earlier partial replays are retained as negative evidence and are not
  counted as passes.

## 2026-12-22 11:50 KST — Group A Stage 01 mid-review checkpoint

- **GOTO_MAP target persistence fixed.** `MACRO_DEBUG` showed the active Birch
  Lab target was cleared on the same frame a milestone epoch advanced.
  `CognitiveManager::on_milestone_epoch` now keeps a GOTO_MAP subgoal, resets
  its hop watchdog, and drops only transient advisories. Regression test added.
- **False script barriers fixed at the border.** `SDS_CANDS` showed the
  Littleroot candidate count collapsing from 7 to 1 after a visual-only dialog
  false positive marked `(10,1)/(11,1)` as permanent barriers. The pushback
  heuristic now skips a front tile on the map boundary; dimensions are read
  from `/map/porymap/dimensions` (the trace's synthesized `map.dimensions` is
  not in raw `/state`). Short replay `20261222_1205_stage01_barrierdbg2`
  confirmed `dims=20x20 boundary=true sbar=0` and 7 candidates preserved.
- **Latest finding — candidate generation is no longer the immediate blocker.**
  Replay `20261222_stage01_rankdbg` shows `reopenable_rooms` contains
  `LITTLEROOTTOWNPROFESSORBIRCHSLAB` and it is not in `service_maps`; however
  epoch 15 already has it in `epoch_visited` because the pilot visited it from
  steps 1393–2025. COG options at step 3072 are only `ADVANCE_FRONTIER` and
  `HEAL_AT_CENTER` because the reopened map is already epoch-visited. During
  the lab visit the pilot interacted with Birch at (6,4) and pressed A twice,
  but the screen stayed `field_overworld`, it sidestepped, and
  `has_pokedex` remained false. **Next hypothesis (L0→L1): the post-rival
  Birch dialogue is not completed because the dialog is not perceived /
  advanced enough, not because the map target is missing.**
- **Not PASS yet.** No Stage 01 Track D PASS; official counts remain
  stage_02=1, stage_03=1 (2/9). Track R was not reset or rerun. W2 models are
  unchanged. Temporary `MACRO_DEBUG` / `SCRIPT_BARRIER_DBG` prints remain
  gated behind `PP_NAV_DEBUG`; the heavy COG_RANK dump was removed before this
  checkpoint commit.

## 2026-12-22 13:00 KST — Group A Stage 01: correction and root cause

- **The 11:50 hypothesis is wrong.** In `20261222_stage01_rankdbg` both lab visits (steps 1393 and
  1994) happened *before* the rival battle (2751–3061). After the battle the lab was never entered,
  so this was not an L0/L1 "Birch dialogue not advanced" failure.
- **Root cause (owner L2, epoch signal).** The upstream milestone `RIVAL_BATTLE_WON` is a guess
  (lead level > 5 while in the Littleroot area). A wild-battle level-up fires it, together with
  `BIRCH_LAB_VISITED`, at step 1372–1393. The real win later advances no epoch, so rooms seen
  before it stay in `epoch_visited` and are never offered again. Upstream is read-only (AR-01).
- **Fix (`pilot.rs`, one lever).** Winning a trainer battle (prize money rose, no whiteout) against
  an adjacent character that is *not* a line-of-sight trainer (`TRAINER_TYPE_NONE`) is a story
  advance: `progress_epoch_bonus += 1`, once per opponent. Arena maps are excluded; they keep
  their own badge/retreat logic. No map, stage or character name is read.
- `pp-app` 175/175 in debug and release. Replays:
  `20261222_1300_stage01_storywin_birch` (targeted) and `..._init` (normal start).

## 2026-12-22 17:30 KST — Group A pre-freeze hardening (v3 → v24, all Track D)

Official counts are untouched (2/9 on the previous frozen set). Folder names carry a planned
time, not the wall clock. Each row is one lever with its own unit test.

| # | Owner | Defect (evidence) | Fix |
|---|---|---|---|
| 1 | L2 epoch | upstream `RIVAL_BATTLE_WON` fires on a wild level-up; the real win advanced nothing | beaten scripted opponent = story advance, once per opponent, arenas excluded. First version read a stale cached position and never fired |
| 2 | L2 SDS | first visit to a dead-end route turned around at once (border path 0: 0.469 vs character 0.465) | entry border held ≤ 400 steps while a reachable character is unmet; never for heal/macro trips |
| 3 | L1 battle | rematch at the same level after losing to a scripted opponent (3 losses at Lv6) | the arena rule applies: second loss → train one level |
| 4 | L1 menu | text-entry keyboard: `B` erases, `A` types (~300 steps) | `Start`,`A` as the last-resort menu action |
| 5 | L2 arena | after training, the gym stayed `epoch_exhausted` | finished training reopens the arena, once per training |
| 6 | L2 arena | a story advance during training cleared the rematch (epoch 17→19) | retreat kept for arenas with a recorded loss |
| 7 | L1 battle | won battle read as a whiteout because HP was full afterwards | known, unchanged location = not lost |
| 8 | L2 SDS | switch use counted under the component *after* the press, scored under the one *before*: 507 presses in stage_03 | count under both ids |
| 9 | L2 SDS | after a voluntary heal trip the agent forgot the forest it was crossing | return to the map if it has an unused exit (per door, not per destination) |
| 10 | L2 SDS | battles reset the attempt counter, so an unreachable character was chased for 3,400 steps | total cap of 600 planner ticks that battles do not reset |
| 11 | OBS | `/state` scanned 32 KB IWRAM ~4× per request | remembered header slot, same acceptance test, full-scan fallback: 54→34 ms, outputs equal |
| 12 | OBS | right after a warp the grid can be missing | 8 retries, as in the neighbouring stale-position branch. First blamed on #11; #20 was the real cause of the empty gyms |
| 13 | OBS data | map id `0x1101` had no name | `Route104_PrettyPetalFlowerShop` in the lookup table |

| 14 | L2 SDS | fainting to wild Pokemon in a cave created a rematch intent for the cave | not recorded where wild battles dominate |
| 15 | L2 SDS | every wild battle erased all learned walls of the map | only marks next to the battle tile are dropped |
| 16 | L2 SDS | Petalburg Woods: advice to walk back (0.69) beat the unused north door (0.33) | unused far-side door counts as untried; advice through used doors × 0.6 while one is open |
| 17 | OBS | object with numeric `movement_type` was treated as a ghost, so one of two rocks vanished | rocks/trees/boulders are recognised by graphics |
| 18 | OBS | **cave walls drawn as floor**: the symbol ignored the collision bit (100 maps, ~9,000 cells, incl. Granite Cave, Meteor Falls, Seafloor Cavern, Victory Road) | `fast_server.py` closes `.` cells with collision; 494 maps compared, 0 wrong changes, no gym changed |
| 19 | L2 SDS | the no-progress ledger buried the gym door because of the losses themselves | rematch and resume edges are exempt, like the macro row |
| 20 | OBS | no grid is sent during battles; ≥ 3 misses locked the map to the one-exit visual stand-in for good | misses bridged by the cached map are not counted; every map entry queries again |
| 21 | L2 SDS | return target after healing was a map key, "reached" in the wrong half of ROUTE104 | target is (map, component); the way back follows recorded passages |

| 22 | L1 battle | rival loss logged as a wild loss when no escape was tried | scripted opponent + battle not on grass = story loss |
| 23 | L2 SDS | #21 left the return target armed after arrival: endless bounce between two maps | disarmed on arrival, stale advice dropped with it |
| 24 | L3→L2 | JEV advice given inside the forest pulled the agent off a newly reached area after two steps | GOTO advice is dropped on first entry of a new outdoor component |
| 25 | L1 talk | Mr. Briney chases Peeko around a table; objects stay at template tiles and carry numeric movement types, so the pilot talked to Peeko and left (boarding 1 of 4) | walking loops recognised; stand beside the loop, press A without stepping in, count answers not presses, up to 8 answers (boarding 8 of 8) |
| 26 | L1 menu | an unrecognised window right after talking was closed with B = "No" | up to 3 confirmations first |

Rejected by measurement: shorter GIL switch interval, and pausing the idle loop during reads
(both: no latency change).

Track D results: stage_01 from the normal start PASS on v4 (8,865 steps) and v20 (11,446 steps:
three losses to Roxanne, two training trips, won at Lv18), abandoned on v5–v15; from the Rustboro
checkpoint 6/6 on v20. stage_02 PASS on v12 (5,201). stage_03 PASS 8/8 on v7–v20, after v6 looped
> 4,400 steps.
The morning Track R pass of stage_03 depended on a lucky switch order (#8).

**POKE-G7 `sds_top1` axis started:** `fixtures/decision_canaries/stage_01.jsonl` holds 37 maps
captured from the live server; `sds_top1_goal_flip_count_is_zero` replays the decision offline.
Stages 02–09 and the `ui_proto` / `jev_yes_no` / `indoor_abstain` axes are still empty, so
`full_decision_parity` stays false.

## 2026-12-22 16:27 KST — Track R frozen, Group A started

- Manifest `475e4d6c…`, binary `feb22a45…` (v24). Model weights are unchanged; the binary,
  `tools/fast_server.py` and `utils/mapping/porymap_state.py` changed. Counts reset to 0/9, previous
  records copied to `backups/trackR_before_20261223_groupA/`.
- Entry evidence (Track D): stage_01 normal start 4/4 (v20 11,446 and 12,123; v21 8,631 and 9,637
  steps), stage_02 2/2 on v24 (4,716 / 5,414), stage_03 1,638 on v24.
- Known risk: stage_01 needs about 8,600–12,100 steps because Roxanne is usually lost once or twice
  before the training trip; the cap is 12,000 planner iterations.

## Group A Track R PASS on v24, then two fixes found by the Group B/C pre-check

Track R (manifest `475e4d6c…`): stage_01 9,355 steps (three losses to Roxanne, won at Lv16),
stage_02 5,624, stage_03 1,662; watchdog 0, cognitive fallbacks 0. Records: `backups/trackR_groupA_pass_v24/`.

Track D pre-check on the same v24 build: 04 PASS 7,978; 06 PASS 2,116; 07 PASS 2,904; 08 PASS 2,629;
05 blocked; 09 lost to the Champion twice (steps 3,831 and 8,352), stopped without a result.

| # | Symptom | Cause | Fix |
|---|---|---|---|
| 27 | stage_05 left Petalburg Gym after 2 steps | The triggerable filter (made for Lavaridge) dropped 36 of 38 warps: these doors are closed in the static layout and opened by script | `scripted_door_tiles`: warp tiles that the map's own script turns into a RoomEntrance, or that carry a sign in a map whose script runs `warpdoor`. 494 maps compared: only this gym changes |
| 28 | stage_09 healed up to 10 turns in a row and never attacked | A false battle end inside a long fight reset the 4-item limit; the Champion takes about 2/3 of full HP per hit | After an item, one move must be sent before the next item (`healed_since_move`) |
| 29 | stage_05: a room door sometimes counted as blocked, both blocked -> left the gym | The door asks "enter?" and the default answer was No | A Yes/No box within 8 steps of pressing A on the chosen door is answered Yes (`door_prompt_until`) |
| 30 | stage_09: party menu opened and closed every turn, heals skipped with 22+ items left | The upstream reader reports party slot 0 as the active battler, so a fainted lead stayed "active" after a switch | `fast_server.py` reads the battler on the field from gBattleMons and reports that party mon (upstream file untouched) |
| 31 | stage_09 lost with 25 potions left | With row 30 in place no false reset happens, so the 4-item cap really binds | Only items that failed count toward the cap; items that work are paced by row 28 |
| 32 | stage_05 left the gym although both doors had been used | The text box looked like a failed push, so the door was marked blocked just before the player was moved | Arriving through an edge removes its blocked mark |
| 33 | stage_05 still left the gym (v28) | Row 32 only cleaned up afterwards: the block came first, a new goal started inside the door dialogue, and the arrival was credited to that goal | A pressed door is not judged while its text box may be up; a door used before is never blocked by a failed push, an unknown one after 3 presses |
| 34 | stage_09 lost with 8 Revives left | No in-battle revive existed | In a trainer or arena battle, the last mon standing revives a fainted one, alternating with moves like row 28 |
| 35 | stage_05 left the gym in 2 of 3 runs (v29) | Several rules mark exits as blocked; the "text box keeps interrupting this exit" rule hits every door that shows a text box | `mark_edge_blocked` ignores a door between two rooms of one map that was walked through this epoch |
| 36 | stage_04 walked the same 16 holes of Lavaridge Gym 43 times (v30, stopped at step 10,013) | Usage decay ties all known holes at the floor score, and nothing plans a way to the holes never used | Inside an unfinished arena, if the chosen passage was already used, take the first hop toward the nearest known passage never used (`hop_to_untried_passage`) |

Evidence so far: row 28 alone (v25): stage_09 1 win (4,365 steps) and 1 loss. Rows 29-30 (v26/v27): stage_05 1 pass (1,899) and 1 run that left the gym,
stage_07 PASS 2,439, stage_09 1 win (5,345) and 1 loss. Rows 31-32 (v28): stage_05 1 pass (1,741) and 1 run that
left the gym, stage_09 1 win (4,779) and 1 loss. Rows 33-34 (v29): stage_05 1 pass (1,819), 2 runs that
left the gym; stage_09 PASS 5,849 (first try) and PASS 12,528 (lost once, beat the Elite Four again).
Row 35 (v30, exe `eb48cf7a…`): stage_05 PASS 1,705 / 2,288 / 2,468; 01 PASS 12,123 (two losses,
won at Lv17); 02 PASS 7,312; 03 PASS 1,730; 06 PASS 2,134; 07 PASS 3,175; 08 PASS 1,836; 09 PASS 7,729; 04 no result.
Row 36 (v31, exe `b84c1de6…`): all nine PASS: 01 8,648; 02 5,597; 03 2,066; 04 2,695 and 2,703;
05 1,408; 06 2,186; 07 2,537; 08 1,582; 09 11,544 (lost to the Champion once, won the second try).

Track R re-frozen on v31, manifest `82ebcc70…`, counts reset to 0/9; Group A started, B and C follow only if the
group before passes completely. Note: `steps` counts buttons, the 12,000 cap counts
planner iterations; they must not be compared directly.
The Champion is won on the first try in about half of the runs (4 of 8, v25-v29); the retry carries the stage.

Not changed on purpose: opponent data stays disabled as upstream has it; enabling it would widen what the
model is told.

Open: stage_04 cycles through used holes in Lavaridge Gym (7,618 and 7,978 steps, passes both times).

## 2026-12-22 19:03 KST — Track R 9/9 on v31 (Groups A, B, C)

Manifest `82ebcc70…`, no drift between freeze and finish. Watchdog 0 and cognitive fallbacks 0 in every stage.
Wall clock 18:29:10 to 19:03:02 at 50x, three stages in parallel. Records: `backups/trackR_v31/`.

| Stage | Steps | Seconds | Note |
|---|---|---|---|
| 01 | 8,542 | 1,136 | two losses to Roxanne, won after reaching Lv16 |
| 02 | 5,836 | 912 | |
| 03 | 1,411 | 151 | |
| 04 | 2,546 | 275 | |
| 05 | 1,780 | 254 | |
| 06 | 1,740 | 231 | |
| 07 | 2,966 | 255 | won with one mon left |
| 08 | 1,182 | 73 | |
| 09 | 9,527 | 599 | lost to the Champion once, won the second try |

What this does and does not show: one official clear per stage, each stage from its own start state (not one
continuous playthrough). Weak points: stage_01 always needs retries because a single starter meets a rock gym
before it evolves; stage_09 is won on the first try in about half of the runs and once lost with 30+ items left.
Decision canaries exist for stages 01-03 only.

## 2026-12-24 — Resupply after a lost battle (Track D, dev evidence only)

Trigger: `dev_replays/20261223_move_check/stage_09` lost 17 times before the clear, the last 15 with 0 potions
and at least 16,000 money. Official counts and the frozen manifest are untouched; a re-freeze is still needed.

| # | Owner | Cause (evidence) | Fix |
|---|---|---|---|
| 37 | L2 service | A clerk who faces down behind a counter (Pokemon League lobby) was classed as a nurse, so no shop was known | the shop sprite class decides between clerk and nurse |
| 38 | L1 shop | The buy sequence always took row 1 of the stock, one piece (Ultra Ball at the League, Poke Ball at Rustboro) | buy one per row, watch the bag, remember the row that adds a healing item; after a lost match buy in bulk, `min(20, money / 1500)` |
| 39 | L2 SDS | The no-progress ledger buried the lobby door after each loss, and the shop with it | 600 steps after a loss the way to a shop is exempt and scored almost like the counter |
| 40 | L2 SDS | Low HP and no potions: the shut door behind an unbeaten opponent was pushed 400+ times, because stall resets erased the blocked mark | a door that refused twice is not offered while someone in the room is left to talk to |

`pp-app` 202/202 in release. Exe `8aba8d72...` for all runs below.

- Stage 09 from a state with no healing items: 3/3 PASS (11,201 / 18,648 / 26,808 steps; 2 / 4 / 6 losses). 10 of 12
  losses were followed by a purchase; in the other two 9 and 5 potions were left. No old-build run was finished from
  this state, so no win-rate gain is claimed.
- All stages, pass 1: 9/9 PASS. Steps 11,291 / 5,218 / 1,552 / 2,623 / 1,470 / 2,096 / 2,705 / 1,461 / 7,297.
- All stages, pass 2: 8/9 PASS when this was written. Steps 9,366 / 5,858 / 1,493 / 2,683 / 1,609 / 1,830 / - / 1,388 / 6,308.

Stage 07, pass 2: after one loss to the gym leaders (step 2,350) the pilot shuttled between two warp pads in Mossdeep
Gym and was stopped at step 5,770. Fixed by row 41 below. The two-pass criterion was not met by this build.
Also open: moves are chosen without knowing the opponent's type, and money halves with every loss, so repeated losses
shrink the order (20 potions down to 8).

### Row 41 - Mossdeep Gym after a loss

| # | Owner | Cause (evidence) | Fix |
|---|---|---|---|
| 41 | L2 puzzle model | The game puts the gym's statues back when the map is entered again; the simulated puzzle kept the old positions and `solved=true`, so it planned through statues that were there again | entering from outside (map changed and a door to another map within 2 tiles) starts the puzzle model over |

An earlier defect, not caused by rows 37-40. `pp-app` 203/203 in release, exe `e236623b...`.
Re-entry was provoked by loading the stage start state right after the puzzle was solved:

- previous build: still shuttling at step 4,408, stopped.
- new build: 2/2 PASS (4,479 and 5,594 steps). Both runs also really lost to the leaders once, solved the puzzle again and won.

All stages twice on this build, one after the other: **9/9 and 9/9 PASS**. Watchdog 0, cognitive fallbacks 0.

| Stage | Pass 1 steps | Pass 2 steps | Losses (1 / 2) |
|---|---|---|---|
| 01 | 7,917 | 9,085 | 2 / 3 |
| 02 | 5,463 | 4,678 | 0 / 0 |
| 03 | 1,378 | 1,646 | 0 / 0 |
| 04 | 2,713 | 2,785 | 0 / 0 |
| 05 | 1,711 | 1,485 | 0 / 0 |
| 06 | 1,879 | 1,747 | 0 / 0 |
| 07 | 2,083 | 2,362 | 0 / 0 |
| 08 | 1,292 | 1,281 | 0 / 0 |
| 09 | 5,764 | 12,010 | 0 / 1 |

Sum of stage wall clocks: 59.3 and 67.9 minutes. Each stage starts from its own state, so this is not one continuous
playthrough, and it is Track D evidence: the official Track R record still belongs to v31 until a re-freeze.

Third full pass on the same exe (`e236623b`), run after PR 4 was merged (`main` has the same source): **9/9 PASS**, watchdog 0,
cognitive fallbacks 0. Records are in `20261224_full_v2_pass3`.

| Stage | Pass 3 steps | Losses |
|---|---|---|
| 01 | 8,754 | 3 |
| 02 | 5,588 | 0 |
| 03 | 2,092 | 0 |
| 04 | 2,745 | 0 |
| 05 | 1,849 | 0 |
| 06 | 1,949 | 0 |
| 07 | 2,166 | 0 |
| 08 | 1,114 | 0 |
| 09 | 5,424 | 0 |

Sum of stage wall clocks: 61.6 minutes; 24 minutes elapsed with three stages running at a time. Stages 07 and 09 had no
loss, so this pass again did not exercise gym re-entry or the League resupply; the provoked runs above remain their evidence.

## 2026-12-26 — Emerald and Red: battle choices, stuck states, and where the time went (Track D, dev evidence only)

Trigger: the official v32 attempt (exe `e236623b`) ended 8/9. Stage 09 lost five League matches and ran out of its 5,000
decisions; the analysis is in `스테이지 안정화 분석 - 에메랄드 Stage 09.md`. The official record still belongs to v31.

### Emerald

| # | Owner | Cause (evidence) | Fix |
|---|---|---|---|
| 42 | L1 battle | The picture alone ended a battle, and the field menu was opened in the middle of a turn (4 times in the v32 run) | the game's battle flag keeps the battle going; the field bag stays shut while a scene holds the controls |
| 43 | L1 battle | The level of the first living member stood for the party, so a change of order looked like a level-up and A was pressed blindly | sum of the party's levels; A only for a move on offer or an evolution that is due |
| 44 | L1 battle | The bag opens on the pocket used last; on the ball pocket "use" threw a ball at the opponent | look at the pocket and turn it to the items, at most five turns |
| 45 | L1 battle | Revives waited for the last member standing; both lost championship matches ended with eight of them in the bag | while the opponent can hardly hurt the active member: revive, then tend the bench. Damage is remembered per member |
| 46 | L1 battle | A move without effect was repeated | the opponent's HP bar is read from the frame, and the share each move type took decides the next move (`foe_plate.rs`). Species and types of the opponent are still not used |
| 47 | L1 battle | A stray A left a small menu open on the party list: 11 of 31 substitutes sent that way were the wrong member, once in an endless loop | B and Left before choosing; all 55 sends after that were right |
| 48 | L2 map | 239 of 518 maps had no name and so no map file (Victory Road among them), and 24 ids carried the name of another map, nine of them houses along the routes | names from Porymap's own tables in `tools/fast_server.py`; every id now leads to its own map |
| 49 | L2 map | Height was ignored, so a bridge and the yard below it looked connected | elevation is part of the A* state (`elevation.rs`) |
| 50 | L2 state | A one-letter player name was read as "title screen", and stage 01 never got out | accepted in our server |
| 51 | L2 SDS | A won match reset the no-progress count, which switched off the rule that prefers a near unseen door (1,325 presses in one stage 02 run) | that rule has a count of its own |

### Red

| Cause | Fix (guide data or `red_pilot.rs`) |
|---|---|
| STRENGTH was taught over SLASH, the best move | the second member learns it, in a free slot |
| RAGE takes the controls away until the battle ends; BIDE gives the damage back | never used or learned; a harmless move while BIDE stores |
| Gyms were entered with moves and HP used up, money unspent | rest at the nurse nearest to the goal, medicine in seven shops, junk is sold |
| After the lead fainted, the weak member attacked in vain | its turn goes into a REVIVE |
| Loops that repeat for ever because the game's clock stands still: elevator list, leaving a shop, move prompts, grass on both sides of a border, a switch on another floor | fixed one by one; after 2,500 steps without progress the pilot forgets what it learned and looks again |

### Where the time went (measured, not guessed)

| Bottleneck | Before | After |
|---|---:|---:|
| Every POST left in two pieces, and the second waited for an acknowledgement on the way into WSL | 51.3 ms | 1.0 ms |
| `/action` read the whole state twice for its own log | 31 ms | 0.8 ms |
| `/state` read the same tiles and the ROM again for every request | 88 ms | 19 ms |
| Red `/state` built a map dump that the pilot never reads | 25 ms | 5.8 ms |

Waiting after text boxes and doors counted quiet looks (about 29% of the time); the server now tells when the game gives the
controls back. The faster connection exposed presses that came before a menu was ready, so at least 60 game frames now lie
between two button batches. Answers of the old and the new server were compared: 137 Emerald looks and 150 Red looks, no
difference (speed changes only; the names and heights of rows 48 and 49 are meant to differ). The old Red pilot on the new server repeated the record of 2026-12-23 step for step (28,160).

### Two full passes on the last builds

Emerald exe `066b1da8`, official caps (stage 01 12,000 decisions, the others 5,000), each stage from its own start state,
three at a time (the end of pass 1 and the start of pass 2 overlapped). **9/9 and 9/9 PASS**, watchdog 0. "Previous build" is the mean of the three passes of 2026-12-24.

| Stage | Pass 1 steps | Decisions | Time | Pass 2 steps | Decisions | Time | Losses (1 / 2) | Previous build |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 01 | 9,920 | 2,892 | 443 s | 10,150 | 3,029 | 487 s | 1 / 1 | 1123 s |
| 02 | 4,614 | 1,904 | 268 s | 4,773 | 1,935 | 286 s | 0 / 0 | 909 s |
| 03 | 1,803 | 208 | 57 s | 1,573 | 198 | 31 s | 0 / 0 | 177 s |
| 04 | 2,022 | 521 | 77 s | 1,910 | 511 | 99 s | 0 / 0 | 277 s |
| 05 | 1,838 | 489 | 74 s | 1,634 | 475 | 66 s | 0 / 0 | 262 s |
| 06 | 1,806 | 384 | 83 s | 1,833 | 384 | 60 s | 0 / 0 | 237 s |
| 07 | 2,713 | 414 | 97 s | 2,084 | 368 | 85 s | 0 / 0 | 188 s |
| 08 | 847 | 141 | 35 s | 848 | 136 | 18 s | 0 / 0 | 81 s |
| 09 | 5,161 | 467 | 140 s | 5,382 | 488 | 186 s | 0 / 0 | 522 s |
| Sum | 30,724 | 7,420 | 21.2 min | 30,187 | 7,524 | 22.0 min | 1 / 1 | 62.9 min |

Red exe `32bbff7c`. The game's clock stands still while the pilot thinks, so the same offset repeats the same game; the passes
use two. **11/11 and 11/11 PASS**.

| Split | Pass 1 steps (offset 0) | Time | Pass 2 steps (offset 41) | Time | Losses (1 / 2) | Official record steps |
|---|---:|---:|---:|---:|---:|---:|
| 00_init | 160 | 3 s | 160 | 2 s | 0 / 0 | 128 |
| 01_starter | 2,288 | 52 s | 2,352 | 32 s | 0 / 0 | 2,544 |
| 03_cerulean | 3,536 | 62 s | 3,632 | 47 s | 0 / 0 | 3,904 |
| 04_vermilion | 1,072 | 13 s | 1,280 | 14 s | 0 / 0 | 1,248 |
| 05_lavender | 1,248 | 30 s | 1,184 | 17 s | 0 / 0 | 1,008 |
| 06_celadon | 1,360 | 27 s | 1,360 | 18 s | 0 / 0 | 1,232 |
| 07_fuchsia | 2,992 | 62 s | 3,040 | 39 s | 0 / 0 | 3,248 |
| 08_saffron | 1,472 | 27 s | 1,488 | 21 s | 0 / 0 | 1,488 |
| 09_cinnabar | 1,344 | 32 s | 1,312 | 25 s | 0 / 0 | 1,456 |
| 10_viridian | 1,120 | 14 s | 1,216 | 14 s | 0 / 1 | 1,328 |
| 11_league | 4,896 | 112 s | 8,032 | 112 s | 0 / 3 | 10,576 |
| Sum | 21,488 | 7.2 min | 25,056 | 5.7 min | 0 / 4 | 28,160 |

Uninterrupted Red games, bedroom to Hall of Fame, both PASS:

| Offset frames | Steps | Time | Losses |
|---:|---:|---:|---:|
| 0 | 22,256 | 391 s | 1 |
| 41 | 21,888 | 388 s | 0 |

Tests: Emerald 385, Red 368, 0 failed. Result files: `reports/dev_replays/20261226_final_v2_pass1`
and `_pass2` (Emerald), `20261226_final_red_*` (Red). Logs, traces and the runs in between stay on the machine that made them.

### What this does not show

- No re-freeze and no Track R run was done with these builds.
- League luck remains: 2 matches lost in the 13 stage 09 runs since the battle fixes; every run still passed on a later try.
- Stage 01 usually loses its first gym match and wins the second. It takes about a third of all stage time.
- The Red start states from split 08 on were saved after SLASH had been lost, so the split passes fight the League with the
  old moves (three losses in pass 2). The uninterrupted games do not.

## 2026-12-26 16:14 KST — Track R 9/9 on v33 (Groups A, B, C)

The official record moves from v31 to v33. Manifest `11d408d2…`, exe `066b1da8…`, source commit `687d40b`. Counts were reset to
0/9 at the freeze; nothing drifted between freeze and finish. Watchdog 0 and cognitive fallbacks 0 in every stage. Wall clock
16:05:22 to 16:14:34 (9 min 12 s; v31 took 33 min 52 s). Caps: 12,000 decisions in stage 01, 5,000 elsewhere.

| Stage | Steps | Decisions | Time | v31 steps | v31 time | Note |
|---|---:|---:|---:|---:|---:|---|
| 01 | 9,952 | 3,114 | 358 s | 8,542 | 1,136 s | one loss in the first gym, won the second match |
| 02 | 5,281 | 2,033 | 220 s | 5,836 | 912 s |  |
| 03 | 1,721 | 201 | 34 s | 1,411 | 151 s |  |
| 04 | 1,953 | 536 | 61 s | 2,546 | 275 s |  |
| 05 | 1,790 | 478 | 60 s | 1,780 | 254 s |  |
| 06 | 2,216 | 396 | 54 s | 1,740 | 231 s |  |
| 07 | 2,180 | 374 | 55 s | 2,966 | 255 s |  |
| 08 | 2,772 | 256 | 57 s | 1,182 | 73 s | one long match: the lead fainted early and the bag was used a lot; not lost |
| 09 | 5,319 | 475 | 100 s | 9,527 | 599 s | League won on the first try |
| Sum | 33,184 | 7,863 | 16.6 min | 35,530 | 64.8 min | |

- Against v31, the model weights and the upstream Python files in the manifest are unchanged. The exe, `tools/fast_server.py`,
  `tools/run_parallel_stages.py` and `tools/manual_review_snapshot.py` differ.
- `run_parallel_stages.py` is hashed as it ran: the committed file plus uncommitted video-recording code, with recording off.
  That code was committed unchanged afterwards, so the file now matches the manifest (with Windows line endings).
- The one-minute review was done by a read-only script over the traces (map, party, badges, money); it raised no stall.
  `manual_reviews.jsonl` was not extended.
- `stages_summary.json` holds only the last group, as before; `stage_01.json` to `stage_09.json` hold every stage.
- One official clear per stage, each from its own start state, not one continuous game. It does not measure a win rate.
- Logs, traces and end states: `backups/trackR_v33_20261226/` on the machine that ran it. The v32 attempt (8/9) stays a failed attempt.
