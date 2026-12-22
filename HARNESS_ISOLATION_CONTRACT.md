# Harness Isolation Contract

Status: active (2026-12-20). This is the **first authority** for how a change to
`continual-harness/pokemon-emerald-rust` may be made. Where another document conflicts with this
contract, this contract wins; fix the other document instead of bending the rule.

Related: `HARNESS_IMPROVEMENT_PLAN.md` (work plan), `MODEL_DEVELOPMENT_WORKFLOW.md` (phases),
`VALIDATION_PROTOCOL.md` (Track D / Track R), `STAGE_DIAGNOSTIC_CHECKLIST.md` (debt ledger).

## 1. Layer invariants

| Layer | Owns | May not |
|---|---|---|
| L0 perception (pp-vision, UI head, vision student) | pixels → visual family / UI prototype scores | change navigation goals or button policy |
| L1 deterministic (pp-nms, pp-runtime, deterministic guards) | battle/menu/dialog/shop/heal deterministic execution | decide macro destinations |
| L2 SDS navigation (sds_nav, world_nav, macro_planner, cognitive option list) | local goal choice, candidate generation, routing | retrain models to compensate for a candidate bug |
| L3 JEV (jev head/student, cognitive query) | semantic Yes/No and recovery advice | set a routine macro target; override SDS outside T5 |

**ConditionalChainStat rule.** The first failing layer in the chain is the layer to fix. Do not
mask an L0 visual error with an L2 turn threshold, and do not retrain L3 JEV because L2 dropped
a candidate. A patch that crosses layers must be rejected and rewritten at the owning layer.

**One change = one component.** One hypothesis, one layer, one topology. If the change needs
more than one layer, split it into separate experiments and record each.

## 2. Domain-neutral situation routing (T0..T5)

The router reads only RAM/state flags, local map topology (warps, connections, puzzle tiles,
service counters, visit counts), L0 margins, and the scoped ledger. It must not read a stage
number, map name, city name, NPC name, quest name, or coordinate literal.

| Topology | Entry condition (observable) | Active SDS rows / handler | Disabled |
|---|---|---|---|
| T0 GuardFirst | in_battle, real RAM dialog text, map-transition settle | deterministic guard only | SDS matrix, JEV |
| T1 VisualGate | visual UI says dialog/modal, RAM dialog text empty | noise-band gate → sidestep / hard-negative capture | A/B spam, SDS matrix |
| T2 CourseFirst | outdoor/overworld, connected map, no special indoor topology | `[Frontier, TraverseEdge, InteractNPC, JevAdvisory]` | Facility, PendingObj (stale / post-clock decoration columns pre-removed) |
| T3 CrossTestimony | indoor multi-floor warp, gym switches/barriers, patrolling NPCs | `[TraverseEdge, InteractMechanism]` + terrain-only indoor policy + SDS A* | Facility, PendingObj columns |
| T4 FacilityService | walkable/N service counter AND real demand (HP/PP deficit or shop budget need) | `[Facility, TraverseEdge]` | rest; demand false → T2/T3 immediately |
| T5 StallRecovery | goal=None after clearable blockers, ≥3-option multichoice, ≥10-hop quest jump | pre-masked JEV options; macro export only after deterministic hard masking | free GOTO_MAP export, stale rooms, full-HP HEAL_AT_CENTER |

Isolation guarantee: the matrix is built from the **routed active rows and pre-filtered
columns only**. A row/column change for one topology cannot move another topology's
double-centering column means (that is the side-effect path this contract closes).

## 3. Zero-hardcoding rule

- Runtime (`pokemon-emerald-rust/crates/pp-app/src/*.rs`, `pilot.rs`, `world_nav.rs`, `sds_nav.rs`,
  `cognitive.rs`) must contain zero stage-id, map-name, city, NPC, quest, or coordinate branches.
- The audit (`raon-pokepilot.exe audit --repo .`, POKE-G1) and a grep of the runtime sources
  must report 0 violations after every change.
- Distillation **datasets, evaluation slices and canary fixtures** may be tagged
  `stage_01..stage_09`; runtime code may not. The link is the situation topology and the
  per-slice adapter id, not a stage literal.

## 4. Gates (must pass before merge)

1. **Unit/release matrix**: `cargo test -p pp-app`, `cargo test -p pp-model`,
   `cargo test --release -p pp-app`, `cargo build --release -p pp-app`.
2. **Targeted replay**: the failing postmortem save state must go FAIL → PASS, or the expected
   decision must change exactly as the hypothesis predicts.
3. **Stage/vulnerability slice non-inferiority (Phase 3.5)**: 9 stage slices (stage_01..09) and
   5 vulnerability slices (`visual_only_no_ram_dlg`, `bright_floor_field`, `multi_floor_warp`,
   `service_counter_mart_heal`, `gym_switch_barrier`); seed 20260501 + i. Any slice below the
   active baseline by more than **−2.00pp** (false-UI rate worse than **+0.50pp**) →
   `GateExit::Regressed`, no Phase 4 refit.
4. **Static stage-canary parity**: for every non-target stage locked fixture,
   `topology_route_flip_count == 0`, `ui_proto_flip_count == 0`, `sds_top1_goal_flip_count == 0`,
   `jev_yes_no_flip_count == 0`, `indoor_abstain_regression_count == 0`. An intended margin
   change must be recorded with the postmortem ID and margin delta and the golden vector updated.
5. **No hardcoding** (section 3) and **split leakage audit** (`tools/distill/audit_split_leakage.py`)
   must be clean.
6. **Ledger**: append the change to `model_improvement_ledger.jsonl` and the improvement log.

## 5. Validation tracks

- **Track D — Stage-Isolated Dev & Canary** (default): does not overwrite
  `frozen_model_set.json` or `stage_clear_counts.json`; official clears are preserved.
  Required: unit/release matrix, targeted replay, static canary parity, zero-hardcoding.
  Results go to `dev_verified_stages`; never to `official_clear_pct`.
- **Track R — Release Seal 50x Validation**: only after Track D accumulates a complete,
  gate-passing patch set. Freeze a new `frozen_model_set.json`, reset official counts, run
  Group A → Group B → Group C with 50x turbo, 3 workers, `--shared-jev on`,
  `--exclude-cleared 0`, `--watchdog-seconds 0`, and the 60-second multi-layer review.
  `official_clear_pct = verified_clear_stages / 9 * 100` only from fresh passed reports
  (`passed=true`, `vision_watchdog_triggers=0`).

## 6. Heuristic debt ledger (max 5 active)

Every temporary threshold guard is a debt item with an owner layer, trigger, blast radius and
expiry/replacement condition (see `STAGE_DIAGNOSTIC_CHECKLIST.md` section 7). Active:
HD-01 dialog sidestep turn threshold; HD-02 unbox B one-attempt; HD-03 shop/service geometry
guard; HD-04 entry-warp 12-step cooldown. A new guard over the cap requires retiring one first.

## 7. Rollback

- Runtime: revert only the failing topology handler (FeedbackHub Off/Frozen diagnosis first).
- Model: discard only the candidate artifact; restore the previous hashed model set.
- Docs/gates: revert the document only (no runtime effect).
- Any regression found in Track R: Phase 8 rollback of the single component, re-freeze, rerun
  the affected group, then the remaining groups.
