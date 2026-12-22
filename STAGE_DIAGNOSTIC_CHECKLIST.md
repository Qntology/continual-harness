# Stage Diagnostic Checklist

Last updated: 2026-12-20

Use this checklist during the **1-minute manual review while tests are running**.
The full multi-layer, cross-stage review and record schema are in
`MANUAL_REVIEW_PROTOCOL.md`. The automatic watchdog is disabled. Do not run the review
automation while editing code.

## 1. Run identity and evidence

Before judging a stage, record:

- current release binary path and timestamp
- active JEV / indoor-policy / vision artifact hashes
- stage start checkpoint and target (`stage-run` command)
- 50x turbo server, `--watchdog-seconds 0`, trace enabled
- fresh `stage_XX.log`, `stage_XX_trace.jsonl`, and `stage_XX.json`
- clear-count file and baseline file

Never use a report produced before the current binary/model as a current clear.

## 2. Common 1-minute checklist

| Check | Evidence | Interpretation / action |
|---|---|---|
| Process alive | runner, game, tracer PIDs | Dead process with no report is an infrastructure failure, not a model failure. |
| Log/trace growing | file size and last timestamp | No growth means server/process/IO problem first. |
| Map and position | `NAV_DEBUG`, trace `location`/`position` | Same tile or small local loop with no state change is a stall candidate. |
| Meaningful progress | badges, new map/checkpoint, party/level, quest flag, key item, real battle/dialog | Strict progress only; step count, revisiting known houses/maps, and same-tile sidesteps do NOT count. |
| Battle state | `in_battle`, `VIS_BATTLE`, HP/PP deltas | Active battle is not a stall even if position is fixed. |
| Dialog state | RAM `dialog_text`, white-box flag, visual family | Visual dialog without RAM text/white box is a false-UI candidate. |
| Action repetition | last 40 action `(source, button)` counts | One action dominating at one tile is a loop candidate. |
| Goal validity | `goal=Some(...)` vs `goal=None` | `goal=None` plus no blocker recovery is an SDS/candidate bug candidate. |
| JEV decision | `COG_PLAN` options, selected option, confidence | Low confidence must not force a macro target; inspect candidate generation before retraining. |
| Map source | `map_source`, `MAP_FALLBACK`, cached-map age | Porymap/cached/visual disagreement is a perception-state issue. |
| Runtime objects | static objects vs `runtime_objects` | Coordinate mismatch can create ghost NPCs, false shops, or blocked paths. |
| Terrain | map ASCII, warps, connections, blocked tiles | Check wall/door/warp/ledge geometry before changing policy. |
| Stall diagnostics | `STALL_DIAG` count and fields | Use as evidence; repeated `goal=None`/`STALL_DIAG` without recovery triggers the mandatory stop. |
| No-progress streak | `no_progress_streak` per stage | At 3 consecutive 1-minute reviews without strict meaningful progress: MUST record `decision=stop`, preserve evidence, and start postmortem/fix/refreeze/restart. |
| Report | `stage_XX.json` | Only `passed=true` and `vision_watchdog_triggers=0` after reset counts. |
| Progress % | official / live progress definitions | Show `공식 클리어 진행도: N/9 (P%)` and `현재 실행 진행도: L%` in every 1-minute report; official only counts fresh frozen-set passes. |

## 3. Layer attribution

### Perception / UI

- Compare visual family/proto with RAM dialog, battle flags, and white-box evidence.
- If visual says dialog/modal but RAM and screen state disagree, collect the frame as a hard negative.
- If static and runtime object coordinates differ, fix reconciliation before changing navigation.
- If Porymap fails, distinguish cached-map recovery from visual-map fallback.

### SDS / local navigation

- `goal=None`: inspect all transient blocker sets, including `blocked_obj_tiles`.
- Repeated `Interact`: check target tile, facing, object presence, and whether the interaction changes state.
- Repeated `TraverseEdge`: check path existence, warp tile, blocked edges/moves, and entry/exit classification.
- Shop/heal loops: verify the facility classification and whether the goal remains valid after HP/items are full.
- Small-area oscillation: inspect active-goal hysteresis and ledger discounts before adding a new rule.

### JEV / macro

- Read the actual option list and selected option.
- If the correct target is absent, fix candidate generation/ranking, not JEV training.
- If the correct target is present but not selected, inspect confidence and training data.
- Routine JEV `GOTO_MAP` is advisory only: it must not create an SDS macro target.
- Recovery exception: `stall`/`blocked` events may export a map target to help SDS escape.
- Empty-party active-world map dropouts must wait for map recovery; only title/no-location or
  save-preview states without a matching cached Porymap may use cutscene A/Start fallback.
- For progression blockers, record synchronized manual evidence with
  `tools/manual_play_session.py`: input execution, RAM, UI prediction, map/warps/objects,
  party/items/money/badges, battle, dialog, and improvement hints.
- Routine orientation is SDS-owned; JEV is event-driven, not a periodic planner.
- JEV SDS row advice is scaled by `JEV_SDS_ADVISORY_SCALE=0.5`.
- JEV handles semantic Yes/No and recovery advice, not pixel movement or UI recovery.

### Battle / party

- Check active species, level, HP/PP, status, moves, and battle type.
- Check 2v2/double-battle detection and target selection separately from move choice.
- Check evolution/level-up protection and move-learning prompts.
- PP/HP changes are progress; a fixed position during battle is not a stall.

### Evaluation

- Verify badges, `is_champion`, map identification, and report creation.
- Reaching a post-league map with `is_champion=false` is an evaluation/state-reader issue,
  not automatically a navigation failure.

## 4. Per-stage checkpoints

| Stage | Target | Checkpoints and known failure signatures |
|---|---|---|
| 01 | First badge | Intro/title, starter acquisition, Route 101, rival/Pokedex, Rustboro approach. Watch empty-party behavior, false dialog in houses/lab, `goal=None`, low-confidence `__EXIT__` suggestions. |
| 02 | 2 badges | Rustboro start, Devon/Peeko, Match Call, Route 104, Briney/Letter, boat, Dewford, Brawly. Watch re-entry into completed Rustboro Gym, stale object tiles, false shop in Dewford Hall, script-moved NPC coordinates, Briney Yes/No. |
| 03 | 3 badges | Mauville Gym entry, switches/puzzle, trainer battles, status/HP, Pokemon Center healing, Wattson. Watch heal target equal to player tile, false dialog in center/mart, 2v2 or status-related battle stalls. |
| 04 | 4 badges | Route 111 transit, Lavaridge approach/gym. Watch macro target vs optional Mirage Tower/Desert Ruins warps, gym entry/exit arbitration. |
| 05 | 5 badges | Petalburg Gym entry, Norman, gym exit. Watch repeated enter/exit, door interaction, indoor policy exit behavior. |
| 06 | 6 badges | Fortree Gym approach/interior. Watch unfinished-arena exit selection, `goal=None`, puzzle/frontier state. |
| 07 | 7 badges | Mossdeep Gym switches/teleporters, Tate & Liza. Watch missing puzzle state, 2v2 detection and ally targeting, Surf vs Earthquake friendly fire. |
| 08 | 8 badges | Sootopolis Gym ice/sliding, Wallace/Juan. Distinguish model stall from process/server/IO stalls. |
| 09 | Champion | Victory Road/League, `Map_18_2B` or unknown post-league map, champion flag. Watch final battle, Hall of Fame transition, and report/evaluation mismatch. |

## 5. When to continue, stop, or change approach

### Continue

- Position, map, party, HP/PP, items, money, badges, or dialog are changing.
- A battle or real dialog is active.
- The agent is exploring new territory, even if the route is inefficient.

### Stop the stage for diagnosis

- Same tile or small local area for about 1 minute with no meaningful state change.
- One action dominates while position and state remain fixed.
- `goal=None` repeats and recovery does not change the state.
- The same false UI/shop/heal interaction repeats.
- The process is alive but log/trace has stopped growing (infrastructure diagnosis first).

### Change the improvement layer

| Observation | Next action |
|---|---|
| Same failure in 2+ stages | Treat as shared-layer bug; fix one general mechanism. |
| Only one map/scene fails | Add real frames/trajectories for that condition; do not add a stage branch. |
| Offline metric high, live fails | Suspect split leakage or domain shift; rebuild split and collect live failures. |
| Train accuracy high, holdout low | Overfitting; simplify/regularize/add data and use group/map-disjoint holdout. |
| JEV target absent from options | Fix candidate generation/ranking before retraining JEV. |
| JEV target present but wrong choice | Inspect confidence and data; add counterfactual examples. |
| New model regresses live | Roll back only that model; keep independent SDS/runtime fixes. |
| Fix needs map/NPC/coordinate constants | Reject the fix and convert it to a general feature or learned example. |
| Fix needs a magic threshold | Mark as temporary heuristic, record it, and plan replacement by SDS signal or learned model. |

## 6. Fix and record protocol

Follow `MODEL_DEVELOPMENT_WORKFLOW.md`. In particular, do not start final stage validation
until the model set is complete, refit, unit-tested, and frozen.

1. Reproduce with the smallest stage checkpoint and trace.
2. Classify the failure layer before editing.
3. Make one general change in one layer.
4. Add a unit test that does not depend on a stage name when possible.
5. For model changes, run `python tools/distill/audit_split_leakage.py` before training.
   - JEV: canonical map and Yes/No variants must be fold-atomic.
   - UI: contiguous v3 capture runs and whole UI source-image tags must be split-atomic.
   - Compare the new head with the old head on the same holdout using
     `tools/distill/eval_live_ui_split.py`.
6. Run `cargo test -p pp-app` and rebuild release.
7. Run the affected stage, then the full 50x parallel groups.
8. Update:
   - `bottleneck_journal.jsonl`
   - `MODEL_IMPROVEMENT_LOG.md`
   - `model_improvement_ledger.jsonl`
   - `current_validation_baseline.json`
   - this checklist if a new failure mode was learned

## 7. Current known heuristic debt

These are temporary control/perception guards, not proof of learned improvement. The cap is
**5 active items** (`HARNESS_ISOLATION_CONTRACT.md` section 6). Every new guard needs an ID,
owner layer, blast radius and replacement/expiry condition; delete the entry when retired.

| ID | Current temporary guard | Owner layer | Blast radius | Replacement / expiry condition |
|---|---|---|---|---|
| HD-01 | `dialog_should_sidestep` turn threshold | L0 → L1 | Real visual-only dialog/cutscenes across stages | Delete after the T1 Gumbel noise-band gate (`gumbel_max_sd`) plus front-facing structure check and UI hard-negative distillation pass |
| HD-02 | `unbox_should_press_b` one-attempt threshold | L1 | Nested modals and non-battle choice prompts | Replace with L0 modal-family calibrated confidence and a 1-hop post-frame hash check |
| HD-03 | Shop/service counter geometry guard (walkable tile check) | L2 (T4) | Rooftop stalls / non-standard counter layouts | Absorb into Porymap interaction-script metadata and the T4 real-demand/counter partial matrix |
| HD-04 | `entry_warp_cooldown` 12-step suppression | L2 (T3) | Rooms that set a flag and must exit immediately after entry | Replace with `(map_id, component_id, progress_epoch)` scoped Ledger release on epoch advance |

Automatic vision watchdogs are disabled; any manually introduced watchdog threshold must be
registered here as a new debt item before merge. These guards must be replaced by continuous
SDS signals, better perception models, or validated abstention before being described as policy
improvement.
