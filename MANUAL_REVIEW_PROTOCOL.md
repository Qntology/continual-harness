# Manual 1-Minute Multi-Layer Stage Review

Last updated: 2026-12-20

This protocol defines what the assistant checks during a 50x stage run. It is **not** a
log-tail-only check and it is **not** an automatic watchdog. The reviewer reads multiple
independent evidence layers, compares stages with each other, and records a decision.

## 1. Review cadence

- Check status at launch, then use a 60-second wait/status-snapshot cadence while a group is running.
- Perform the official multi-layer review every 60 seconds (every status check); all review and
  stop decisions use this unified 1-minute cadence.
- Also review immediately on a process error, report creation, or a visible stall signature.
- Review all stages in the group in the same pass so shared failures can be identified.
- Append one record per pass to `pokemon-emerald-rust/reports/parallel/manual_reviews.jsonl`.
- Use the existing-tools execution runbook in
  `HEADLESS_PROGRESSION_ACCELERATION.md` (section `Resume and execution runbook`): recover
  prior context read-only, launch the group, take 60-second snapshots, and append reviews with
  inline commands rather than creating a new helper script.
- The reviewer uses read-only snapshot tools; no timer or automatic watchdog may stop a stage.
  However, when a mandatory bottleneck trigger in section 2.1 fires, the reviewer **must** record
  `decision=stop` and execute the stop/postmortem/fix cycle in that same review. "Manual" does not
  mean "optional": continuing to append `continue` reviews after a trigger is a protocol violation.
- Development-only manual play must be logged separately with
  `tools/manual_play_session.py` under `pokemon-emerald-rust/reports/manual/<session>/`.
  It records input execution, RAM/UI/map before-after state, screenshots, outcomes, and
  improvement hints. Never mix these records into harness `stage_XX_trace.jsonl`.

## 2.1 Meaningful progress and mandatory bottleneck stop (3-strike rule)

### Meaningful progress (strict definition)

Only the following count as meaningful progress for a stage:

- a new badge or the champion flag;
- a **new** map/location/checkpoint visited for the first time in the current run;
- a party change (new member, evolution), level-up, or meaningful heal/recovery;
- a key-item/quest-flag change, or a progression item/money change;
- winning a real battle, or a real RAM-backed/visual dialog/cutscene advancing.

The following are **not** meaningful progress:

- `step_number`, action count, or snapshot timestamp increasing;
- revisiting already-visited houses, towns, or map pairs;
- moving/sidestepping on the same tile, or repeating dialog/menu A/B;
- `progress_delta` values such as `step/state advancing` without one of the items above.

### Mandatory stop triggers

At each 60-second review, compute `no_progress_streak` per stage. If any trigger fires, the
review record **must** use `decision=stop` (or `stop_group` when shared) and the assistant must
immediately execute the stop and postmortem/fix cycle:

1. **3-strike no-progress rule:** `no_progress_streak >= 3` consecutive 1-minute reviews with no
   meaningful progress for that stage. A stage with no badge/quest/party progress for 3 minutes is
   a bottleneck even if `step_number` and map names keep changing.
2. **Repeated map pair:** the same map pair makes `>= 3` round trips, or the same house/town
   cluster is revisited `>= 3` times without new progress.
3. **Local loop:** same tile/small local area for 2 consecutive 1-minute reviews, same action
   source/button dominating while state is fixed, or repeated `goal=None`/`STALL_DIAG` without
   recovery.
4. **Report failure:** `stage_XX.json` ends with `passed=false`.
5. **Infrastructure:** trace/action age > 90 seconds or process death; if one infrastructure check
   does not recover it, stop and classify as infra.
6. **Hash mismatch / shared signature:** stop the group immediately (see section 3).

### Stop-and-improve cycle (mandatory follow-through)

1. Write the review record with `decision=stop`, `bottleneck_trigger`, evidence paths, and
   `progress_pct`.
2. Save the current state (`/save_state`), copy logs/traces/report/snapshot/frozen manifest into
   `pokemon-emerald-rust/reports/postmortems/<timestamp>_<stage>_<signature>/`, then stop the affected
   stage process(es) and emulator server. Do not keep monitoring a stopped stage.
3. Open a postmortem immediately using `HEADLESS_FAILURE_POSTMORTEM.md`: classify the layer,
   reproduce from the preserved state, form one falsifiable hypothesis, make one general fix,
   add a regression test, and run the targeted replay.
4. If runtime code changed, invalidate the frozen run: reset all clear counts to zero, run the
   full test matrix, rebuild release, refreeze, and restart groups A -> B -> C. Losing an old
   clear to fix a bottleneck is expected; do not delay stopping just to preserve an old clear.
5. If only a stage-local non-runtime issue is proven, stop only that stage and rerun it; if the
   signature is shared or a runtime fix is needed, stop the whole group.

There is no automatic timer watchdog; the assistant's mandatory manual stop rule replaces it.
After a trigger, **no further `continue` review is allowed** until the postmortem/fix/restart
cycle has completed.

## 2. Evidence layers

### A. Process and infrastructure

- Runner, game, tracer, emulator server, and shared JEV PIDs are alive.
- Each stage has exactly one game process, one server, and one tracer.
- Log and trace sizes/timestamps are growing.
- No repeated server restart, connection error, or report/IO failure.
- If the process is dead or evidence stops growing, classify as infrastructure first, not as a
  model failure.

### B. Visual perception and UI

- `screen_family`, `vscr`, `m_proto`, `b_proto`, `VIS_BATTLE`, and `vision_confusion`.
- Compare visual dialog/modal/battle predictions with RAM `dialog`, `in_battle`, and white-box
  evidence.
- A visual dialog with no RAM text/white box is a false-UI candidate, not a real dialog.
- Empty-party active-world map dropouts must wait for map recovery, not be treated as a
  title/cutscene or receive A/Start input. The wait requires RAM location and cached Porymap
  keys to match; title/intro save-preview RAM locations are not active-world evidence.
- Strong visual dialog evidence is `dialog_wait_spinner` with score >= 0.80 and bottom-box
  geometry. White-box-only bright floors must not enter dialog recovery.
- A fixed position during a real battle or real dialog is not a stall.
- When possible, retain the frame for later RAM-labeled hard-negative distillation.

### C. RAM/game state

- Map, position, badges, party species/level/HP/PP/status, inventory, money, dialog, battle info,
  and progress flags.
- Meaningful progress includes map change, new area, badge, party change, level, HP/PP use,
  item/money change, real dialog, or battle transition.
- HP/PP changes during battle count as progress even if position is fixed.

### D. Map, terrain, and object model

- `map_source`: Porymap, cached map, or fallback.
- ASCII terrain, warps, connections, blocked edges/moves, ledges, doors, and warp tiles.
- Static Porymap objects versus `runtime_objects`.
- Check for ghost objects on walls, counters, stairs, or warp tiles before changing policy.
- A failed warp push with only visual white-box evidence is not a real UI interrupt;
  require RAM dialog text before treating it as one.
- Check whether cached-map recovery or object reconciliation changed the state.

### E. SDS and local navigation

- Current `goal`, `goal=None`, active-goal history, and `STALL_DIAG`.
- Candidate generation and ranking, path existence, warp/edge selection, and blocker sets.
- `blocked_obj_tiles`, stale object tiles, false shop/heal targets, and local-loop ledger state.
- Repeated `Interact` or `TraverseEdge` must be checked against the actual target tile and
  object/terrain evidence.

### F. JEV and macro semantics

- `COG_PLAN`: event, option list, selected option, and confidence.
- Routine JEV `GOTO_MAP` must not create a macro target; `stall`/`blocked` recovery events
  may explicitly allow one to help SDS escape.
- Confirm JEV influence is limited to the 0.5-scaled advisory rows and semantic Yes/No.
- If the correct option is absent, suspect candidate generation/ranking before retraining JEV.
- If the correct option is present but not selected, inspect confidence and training data.

### G. Learned policies and action execution

- Action `(source, button)` counts over the recent window.
- `model_indoor_policy`, `model_nav_obj`, `model_nav_edge`, `model_dialog_a`,
  `model_battle_move`, `model_shop_*`, and recovery sources.
- Check whether the selected action changed the RAM/map state.
- One action dominating at one tile is a loop candidate only when no battle/dialog/progress is
  active.

### H. Evaluation and report

- Fresh `stage_XX.json`, `passed`, badges, `is_champion`, and `vision_watchdog_triggers`.
- Report model/binary hashes match the frozen manifest.
- Reaching a post-league map with `is_champion=false` is an evaluation/state-reader issue,
  not automatically a navigation failure.

## 3. Cross-stage checks

Every review compares all stages in the group:

| Observation | Interpretation |
|---|---|
| Same failure signature in 2+ stages | Shared perception/SDS/JEV/runtime bug; stop the group for a shared-layer diagnosis. |
| Same false dialog/bright-floor signature in 2+ stages | UI/perception domain shift; collect real hard negatives. |
| Same `goal=None` or blocker pattern in 2+ stages | Shared SDS candidate/blocker bug. |
| Same action source loops in 2+ stages | Shared policy/execution issue, not a stage-specific route. |
| Only one stage fails | Scene/map-specific data or state issue; do not add a stage branch. |
| Logs/traces stop together | Infrastructure/server/IO issue first. |
| One stage progresses while another stalls | Compare map/object/goal/action layers; do not assume the whole model set regressed. |
| Different model/binary hashes | Invalid run; stop and re-freeze the model set. |

## 4. Review record schema

Append one JSON object per pass:

```json
{
  "ts": "2026-12-19T14:30:00+09:00",
  "group": "A",
  "model_manifest_sha256": "...",
  "stages": {
    "stage_01": {
      "process": "alive",
      "map": "...",
      "position": [0, 0],
      "badges": 0,
      "party": 0,
      "hp_pp": "...",
      "items_money": "...",
      "dialog_battle": "...",
      "goal": "...",
      "jev": {"event": "...", "option": "...", "confidence": 0.0, "macro_target": null},
      "recent_actions": [{"source": "...", "button": "...", "count": 0}],
      "progress_delta": "...",
      "meaningful_progress": false,
      "no_progress_streak": 0,
      "bottleneck_trigger": "none|no_progress_3|map_pair_loop|local_loop|report_fail|infra|shared_signature",
      "suspected_layer": "perception|sds|jev|policy|infra|evaluation|none",
      "decision": "continue|stop|stop_group|infra_check"
    }
  },
  "cross_stage": {
    "shared_signature": "...",
    "affected_stages": [],
    "suspected_layer": "...",
    "evidence": ["..."]
  },
  "progress_pct": {
    "official_clear_pct": 0.0,
    "live_run_pct": 0.0,
    "stages": {
      "stage_01": 0.0,
      "stage_02": 0.0,
      "stage_03": 0.0
    }
  },
  "notes": "..."
}
```

`official_clear_pct` is `verified_clear_stages / 9 * 100` and is the only percentage that may
be presented as a clear claim. `live_run_pct` is the mean of the nine per-stage current-run
percentages defined in `HEADLESS_PROGRESSION_ACCELERATION.md`; it must be labeled non-official.
Every review report must print both percentages and the per-stage table, for example:
`공식 클리어 진행도: 0/9 (0.0%) | 현재 실행 진행도: 11.1%`.

## 5. Decision rules

### Continue (only while no mandatory trigger is active)

- Strict meaningful progress from section 2.1 is occurring, and `no_progress_streak < 3`.
- A real battle or real RAM-backed dialog is active.
- The agent is exploring a genuinely **new** area, even if inefficient.
- `step_number` increasing, revisiting known houses/maps, or snapshot timestamps changing are
  **not** sufficient reasons to continue.

### Stop one stage (mandatory when triggered)

- `no_progress_streak >= 3`, or any mandatory trigger in section 2.1 fires.
- Same tile/small local area or repeated local loop without meaningful progress.
- Repeated `goal=None` / `STALL_DIAG` without recovery, or repeated false UI/shop/heal loop.
- Record evidence and `decision=stop` in `manual_reviews.jsonl`, then immediately preserve
  state/log/trace and start the postmortem/fix cycle. Do not append another `continue`.

### Stop the whole group (mandatory when triggered)

- The same failure signature appears in 2+ stages.
- Model/binary/runtime hashes differ from the frozen manifest.
- A shared-layer fix or model change is required. Any runtime change invalidates the run; reset
  counts, refreeze, and restart A -> B -> C.

### Infrastructure check first

- Process died, log/trace stopped growing, server/JEV unhealthy, or report IO failed. If one
  infrastructure check does not recover it, stop and classify as infra.

## 6. What the assistant must not do

- Do not infer a stall from a log tail alone.
- Do not call a visual dialog real without RAM/white-box evidence.
- Do not treat a fixed position during battle as a stall.
- Do not change code or models in the middle of a validation group.
- Do not add a stage-specific branch to escape a failure.
- Do not use an automatic timer watchdog; use the mandatory assistant stop rule in section 2.1.
- Do not keep appending `continue` reviews after a bottleneck trigger. "Stop only after review"
  means the review must execute the stop; it does not mean "review forever".