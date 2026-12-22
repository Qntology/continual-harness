# Postmortem — Track R Group A, stage_01 Petalburg City object/building loop (2026-12-20 12:23 KST)

Track R (new manifest `e716ae97…`, binary `66cd4616…`) Group A was stopped by the mandatory
3-strike no-progress rule on stage_01. This folder holds the evidence and the Track D replay.

## Run identity

- Group A: stage_01–03, 3 workers 8001–8003, shared JEV 8765, `--exclude-cleared 0`,
  `--watchdog-seconds 0`, 50x; started 12:05 KST.
- stage_03 fresh PASS on this manifest: badges=3, steps=1869, wall=135.22s, wd=0 → official 1/9
  (11.1%).
- stage_01 got past the old intro loop (intro 7 / clock_set at step 397): Route 101/103,
  Route 102 (3112), Petalburg City (4136), Mart 4143, Pokemon Center 4169, House1 4203,
  House2 4244, Gym 4293; Mudkip Lv10; money 3444→1778 (spent); hp 15→32 (heal).
- stage_02 reached Route 104, Petalburg Woods, Petalburg City, Littleroot houses/lab,
  Map_11_01 (new map).

## Stop

- Review #12 (recorded 12:23:24): stage_01 `no_progress_streak=3` → **decision=stop_group**,
  `bottleneck_trigger=no_progress_3`, `suspected_layer=sds`.
- The streak: reviews #10 (12:19:28, step 6296), #11 (12:21:51, step 6822), #12 (12:23:24,
  step 7144) all in PETALBURG CITY with no new map / level / HP / money change.
- stage_02 had streak 2 at the same time; stage_03 already passed.
- State saved with the fixed locked `/save_state` for 8001/8002/8003; evidence copied; stage
  processes stopped; runner cleaned up (ports free).

## Signature

- PETALBURG CITY step 5739→7144: loops through Mart, Gym, House1, House2, Wally's house,
  Pokemon Center and object interactions; Mudkip Lv10 hp32 money 1778 unchanged.
- `COG_PLAN` stall → `GOTO_MAP:ROUTE104` (conf 0.817 at 6749); then `ev=blocked` →
  `GOTO_MAP:PETALBURGCITYWALLYSHOUSE` (conf 0.950 at 6847) → visits a building → back.
- `STALL_DIAG` (step 6949–7302): `goal=Interact { obj:PETALBURGCITY:19,2 / 5,11 / 8,22 /
  3,28 ... }`, `m_proto=shop_safe_buy_single`, `b_proto=shop_safe_buy_single`, hp=100%, pot=1,
  money=1778, heal=0, stuck=0.
- The Route 104 border connection exists: `/mcp/get_map_data` reports
  `left MAP_ROUTE104 offset -50` and the grid has walkable border tiles at (0,12),(0,13)
  reachable by BFS from the player position. The player never reached x<=2 after step 4000.

## Track D replay (from the locked stop state, PP_NAV_DEBUG=1, max-iters 150)

- `replay/stage_01_replay.json`: rc=1, steps=279, badges=0, wall=42.77s, cognitive_calls=0.
- The state is interactive after load (save_state lock fix verified): positions move
  (7,22) → (14,11) → (8,11) → (15,10) …
- Transitions: House1 6 → Petalburg 32 → Pokemon Center 46 → 60 → Mart 70 → 97 → Gym 112 → 145.
- Goals over 141 NAV_DEBUG samples: TraverseEdge WALLYSHOUSE 30, goal=None 26, Gym 9+8,
  PC 7, Interact 7 (wander NPC), House1 6+5, Mart 5+3 …
  **No ROUTE104 goal in the 150 iterations**; `cognitive_calls=0` (trigger thresholds not
  reached in this short replay).

## Working hypothesis (next layer)

After all Petalburg local buildings are visited, SDS row 4 keeps choosing local warp targets
(WALLYSHOUSE / GYM / PC / MART cycle) and never selects the Route 104 border edge. The only
path that produced a ROUTE104 macro target was the stall-driven `COG_PLAN`; that target then
hit `ev=blocked` and flipped back to WALLYSHOUSE. Next: instrument the border edge
presence/score in `select_goal_sds` (candidate count, d_unvis, is_cleared, is_comp, vc) and
find what marks the edge blocked; check whether the border edge is even in `cands`.

## Next

- Add border-edge diagnostics to the Track D replay (PP_NAV_DEBUG), confirm whether the
  ROUTE104 edge exists in the candidate list and its score.
- Fix at the owning layer (candidate generation / scoring / blocked-edge cause), not a
  stage-specific branch.
- Re-run the replay; then re-freeze and restart Track R Group A.


## 12:50 KST — border-edge diagnostics (Track D replay diag3, 800 iters)

Instrumentation added (PP_NAV_DEBUG): `[SDS_CANDS ... border=[...]]`, `[SDS_SCORE ...]`,
`[SDS_PICK ...]`, `[EDGE_BLOCKED ...]`.

- Border candidates exist: `PETALBURGCITY->border:left:ROUTE104` path 10-33, raw row4 ~0.70;
  `blocked_edges` stays 0 (only WALLYSHOUSE warp got blocked once).
- Early Petalburg visits: local warp targets win (top1 0.858 House1, 0.850 PC, 0.854 Mart,
  0.778 Gym, 0.779 Wally); ROUTE104 picked 0 times (22 picks).
- After buildings are cleared: step 1276 `SDS_PICK win_r=4 key=...border:left:ROUTE104
  top1=0.698 top2=0.306` (picked 3 times). The player walks toward (0,12).
- At (8,10)/(8,11)/(8,12)/(8,13) a **story coord trigger** fires: VAR_PETALBURG_CITY_STATE == 0
  → `PetalburgCity_EventScript_ShowGymToPlayer` (gym boy) → `scr=dialog` → player is walked to
  the gym entrance (pos (15,10)) → COG_PLAN picks another macro (OLDALETOWNHOUSE1) → leaves.
- The trigger repeats because VAR_PETALBURG_CITY_STATE is still 0. It advances only inside
  Petalburg Gym (talk to Norman → Wally scene → setvar VAR_PETALBURG_CITY_STATE, 2).
- Inside PETALBURGCITYGYM the NAV_DEBUG goals are `None` 13 / exit 9 (22 samples): SDS never
  selects an Interact goal for Norman → goal=None → unbox → exit.

**Revised cause**: the ROUTE104 border edge is fine (it wins once buildings are cleared). The
real gate is the Petalburg story state: the ShowGymToPlayer coord trigger intercepts the path
to Route 104 until VAR_PETALBURG_CITY_STATE advances, and that requires talking to Norman
inside the gym, where SDS currently has goal=None.

**Next**: instrument why `select_goal_sds` returns None inside Petalburg Gym (candidate
enumeration: objects/counters/frontier?), then fix the owning layer (interaction candidate
generation / line-of-sight / arena handling).


## 13:15 KST — ROOT CAUSE FOUND & FIXED: PetalburgCity_Gym_Lobby conditional selector

`[SDS_EMPTY]` in the gym: `dims=9x8 objs=8 obj_walked=0 obj_interacted=0 obj_tried=0
obj_hit=0 edges=2 eff_blk=2 warps=2` — `obj_tried=0`: no object adjacency was ever
walkable because the grid was a 9x8 window while the 8 objects had absolute y=107..16.

Cause: `utils/mapping/ascii_map_loader.py` `CONDITIONAL_SELECTORS["PetalburgCity_Gym"]`
→ `_select_petalburg_gym(badge_count<4)` → `"PetalburgCity_Gym_Lobby"` override
(9x8 ascii, offset_y=105, 1 Norman object at (4,3)). `build_json_map_for_llm` then
returned that lobby grid; runtime objects (8, absolute) were reconciled in, so the
grid/objects coordinate systems disagreed → candidate enumeration = 0 → goal=None.

Fix: removed the conditional selector entry (real 9x113 gym map is used for all
badge counts). Probe after fix: dims 9x113, 11 objects, 38 warps, ascii 113 lines.

Validation (Track D replay from the 12:23 stop state, PP_NAV_DEBUG=1):
- 300 iters: gym SDS_CANDS n=3/2/4 (was 0); SDS picks
  `Interact { target: (4,108), face: Up, key: "obj:PETALBURGCITYGYM:4,107" }` (Norman),
  dialog at step 362, exits.
- 600 iters (`stage_01_replay_gymfix600.log/json`): steps 1318, badges 0, battles 3,
  cog 2. Transitions ... 961 PETALBURGCITY → 986 HOUSE2 → 1008 → 1039 WALLYSHOUSE →
  1066 → **1109 ROUTE104** (first time in Track R; route 104 was never reached before
  the fix) → 1141 Mr Briney's house → VIS_BATTLE at 1142 → max-iters reached.
- So the ShowGymToPlayer trigger no longer blocks the west exit: the gym interaction
  advances the story state.

Next: refreeze (new manifest) and restart Track R Group A.
