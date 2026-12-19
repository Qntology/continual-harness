# Manual 3-Minute Multi-Layer Stage Review

Last updated: 2026-12-19

This protocol defines what the assistant checks during a 50x stage run. It is **not** a
log-tail-only check and it is **not** an automatic watchdog. The reviewer reads multiple
independent evidence layers, compares stages with each other, and records a decision.

## 1. Review cadence

- Review at launch, then about every 3 minutes while a group is running.
- Also review immediately on a process error, report creation, or a visible stall signature.
- Review all stages in the group in the same pass so shared failures can be identified.
- Append one record per pass to `custom-rust/reports/parallel/manual_reviews.jsonl`.
- The reviewer may use read-only snapshot tools, but no tool may stop a stage automatically.
- Development-only manual play must be logged separately with
  `tools/manual_play_session.py` under `custom-rust/reports/manual/<session>/`.
  It records input execution, RAM/UI/map before-after state, screenshots, outcomes, and
  improvement hints. Never mix these records into harness `stage_XX_trace.jsonl`.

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
      "suspected_layer": "perception|sds|jev|policy|infra|evaluation|none",
      "decision": "continue|stop|infra_check"
    }
  },
  "cross_stage": {
    "shared_signature": "...",
    "affected_stages": [],
    "suspected_layer": "...",
    "evidence": ["..."]
  },
  "notes": "..."
}
```

## 5. Decision rules

### Continue

- Any meaningful state change is occurring.
- A real battle or real dialog is active.
- The agent is exploring new territory, even if inefficient.

### Stop one stage

- Same tile or small local area for about 3 minutes with no meaningful state change.
- One action dominates while position and state remain fixed.
- Repeated `goal=None` with no recovery.
- Repeated false UI/shop/heal interaction.
- Evidence is recorded in the review JSONL before stopping.

### Stop the whole group

- The same failure signature appears in 2+ stages.
- Model/binary hashes differ from the frozen manifest.
- A shared-layer fix or model change is required. Any such change invalidates the run.

### Infrastructure check first

- Process died, log/trace stopped growing, server/JEV unhealthy, or report IO failed.

## 6. What the assistant must not do

- Do not infer a stall from a log tail alone.
- Do not call a visual dialog real without RAM/white-box evidence.
- Do not treat a fixed position during battle as a stall.
- Do not change code or models in the middle of a validation group.
- Do not add a stage-specific branch to escape a failure.
- Do not use an automatic watchdog.