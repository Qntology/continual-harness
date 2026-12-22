# Postmortem — Track R Group A (2nd run), stage_02 Rusturf Tunnel loop (2026-12-20 13:43 KST)

## Run identity

- Track R Group A restarted 13:23:07 after the Petalburg Gym lobby-selector fix.
- manifest `5bd9a8c9…` (19 artifacts), binary `246d23cb…`, counts reset to 0.
- stage_03 fresh PASS (badges=3) → official 1/9 (11.1%).
- stage_01 progressed far: intro 7 → Route 101/102/103 → Oldale → Petalburg City →
  Route 104 → Petalburg Woods → Rustboro City → Rustboro Gym (step 8714).
- stage_02 started from the cleared stage_01 state (Stone badge, Combusken Lv22).

## Stop

- Review #13 (13:42:31): stage_02 `no_progress_streak=3` → **decision=stop_group**,
  `bottleneck_trigger=no_progress_3`, `suspected_layer=sds`.
- Streak: reviews #11 (13:39:03, step 5680), #12 (13:40:26, step 6541),
  #13 (13:42:02, step 7477) — all no strict progress.
- stage_01 was progressing at stop time (Rustboro Gym at 8714).
- States saved with locked `/save_state` (8001/8002/8003); evidence copied; stage
  processes stopped; runner cleaned up (ports free).

## Signature

- stage_02 oscillates: RUSTURF TUNNEL ALT → ROUTE 116 → RUSTBORO CITY → ROUTE 104 →
  PETALBURG WOODS → PETALBURG CITY → … with Combusken Lv22 hp67 money 3228 unchanged
  since step 4715.
- In RUSTURF TUNNEL ALT (36x24): player positions concentrate at (11,5),(12,5),(10,5),
  (13,5),(13,4) — **max x = 13**; y=6 only reached at x<=4.
- `STALL_DIAG` (5740, 6441, 6666, 6967, 7203): goal always
  `TraverseEdge { dest_key: "VERDANTURFTOWN", edge_id: "RUSTURFTUNNEL->warp:1:VERDANTURFTOWN@29,16",
  tile: (29,16), push: Down }`, `m_proto=field_detour_obstacle`, stuck=3 at 6441.
- Objects: Aqua grunt (14,5, `TRAINER_TYPE_NONE`, FACE_LEFT), Peeko (14,4),
  BREAKABLE_ROCK (24,5), item ball (30,2), hiker (32,13, TRAINER_TYPE_NORMAL),
  runtime rock (24,4). The grunt sits in the corridor at x=14 right in front of the
  player's furthest tile (13,5).
- BFS over the trace ASCII (treating 'N' as blocked): (29,16) is still reachable
  (469 tiles) via row 6 (x=10..26) — the bypass exists in the grid but was never
  explored (y=6 max x=4).
- COG_PLAN stall repeatedly picks visited maps: GOTO_MAP:PETALBURGWOODS
  (conf 0.251–0.410), GOTO_MAP:RUSTURFTUNNEL (0.554 at 5786); no macro ever points
  to an interaction with the grunt.

## Track D replay (from the locked stop state, PP_NAV_DEBUG=1, 300 iters)

- `replay/stage_02_replay.json`: rc=1, steps=545, badges=1, battles=0, cognitive_calls=0.
- The stop state was at PETALBURG CITY HOUSE2 (7679) after the run had already left
  the tunnel; the replay wandered Petalburg City → Route102 → Oldale (did not reach
  Rusturf Tunnel within 300 iterations).
- So the tunnel-specific SDS decision (warp goal vs Interact grunt) still needs a
  targeted replay from a tunnel state (instrumented).

## Working hypothesis (next layer)

SDS keeps the goal on the Verdanturf warp behind the blocking scripted Aqua grunt
(TRAINER_TYPE_NONE, so it is not classified as a trainer). It never selects
Interact with the grunt, and the detour path via row 6 is not used; after stalls,
COG_PLAN picks already-visited maps (Petalburg Woods) and the loop repeats.

## Next

- Instrument/replay a Rusturf Tunnel state (PP_NAV_DEBUG): check whether the grunt
  Interact candidate exists (blocked_obj_tiles / is_progress_anchor / LOS) and how
  the TraverseEdge VERDANTURFTOWN candidate wins over it; check why the row-6 bypass
  path is not produced (blocked_moves/virtual obstacles).
- Fix the owning layer (candidate generation / blocking-NPC interaction priority /
  detour path), then re-freeze and restart Group A.


## 14:05 KST — deeper diagnostics (action-level evidence)

- Tunnel actions: `model_face` 3, `model_interact` 3, `model_dialog_a` 2.
  - (13,4) face RIGHT + interact A → Peeko dialog → dialog_a.
  - (13,5) face RIGHT + interact A (t=1797740810.9) → **immediately battle** (step 948,
    t=810.81); no dialog_a in between.
- Battle window 948–1000: action sources = `model_battle_advance` 102, `model_nav_edge` 81,
  `model_battle_run` 7, `model_interact` 1 — **no model_battle_move / model_battle_fight**.
  HP 64→64, money 3180→3180 unchanged.
- After the battle: grunt still in runtime_objects (`local_id` 6 at (14,5)) through step
  7242; Peeko (7) still there; no Devon Goods in inventory (`key_items` []); no Briney.
  → the grunt was NOT defeated (script's removeobject never ran).
- `finish_obj_interact` marks the object as interacted when the post-A frame is not
  field_overworld (`opened`) → grunt in `interacted_keys` → never retried.
- Whole stage_02 action mix: battle_advance 2060, battle_run 159, battle_move 12,
  battle_fight 9 → battle policy almost never selects FIGHT/move in this stage.
- Replays from `Emerald-GBAdvance/splits/stage_02_start.state` (PP_NAV_DEBUG):
  - 600 iters: 920 steps, reached Route104 (856) only.
  - 900 iters: 1641 steps, wandered Petalburg Woods→Route104→Petalburg City→Oldale;
    no Rusturf Tunnel state reached (nondeterministic).
  So no instrumented tunnel-state replay yet.

**Next hypothesis**: the grunt trainer battle screen is not handled — the pilot presses
B (battle_advance) and RUN instead of FIGHT/move, so the battle stalls/ends without a win;
the grunt stays and is marked interacted. Fix the battle-screen decision (or the
post-battle retry) — instrument a battle-screen replay to see the classification.


## 14:25 KST — battle-menu classification path (code reading)

- `in_battle` used by the action dispatch is `self.vis_in_battle` (vision state
  machine `step_vis_in_battle`), not the RAM `battle_info`.
- `is_battle_action_menu` = in_battle && !forced_switch && !is_clear_ow &&
  `vis.bottom_left_luma < 0.62 && vis.bottom_right_luma >= 0.62`.
  `is_battle_moves_menu` = in_battle && ... `vis.bottom_white_frac >= 0.35 &&
  bottom_left_luma >= 0.62 && bottom_right_luma >= 0.62`.
- If in_battle but neither menu flag → `advance_battle_nonmenu()` → B×8
  (`model_battle_advance`), with an unstick B/A every 3rd when nonmenu streak ≥ 6.
- Example from the stage_01 diag3 replay: `[VIS_BATTLE step=983 ev=enter
  vscr=battle_root proto=battle_fight sc=1.00 m=0.72 bl=0.58 br=0.58 wf=0.00 ...]`
  → at battle entry neither menu condition holds (br=0.58 < 0.62, wf=0) → advance.
  Menu classification only happens later when the luma pattern changes.
- Grunt battle window: battle_advance 102, nav_edge 81 (vis_in_battle toggling to
  false → overworld nav path ran during the battle), battle_run 7, battle_move 0,
  battle_fight 0. → the action-menu/moves-menu classification never fired.
- `step_vis_in_battle` also exits to false when `pos_changed` or `loc_changed`
  (battle_anchor_moved), which may explain the mixed nav_edge actions.
- VIS_BATTLE lines are gated by PP_NAV_DEBUG; the live Group A run did not set it.

**Next**: replay with PP_NAV_DEBUG until a grunt battle occurs and capture the
VIS_BATTLE values; then fix the battle menu classifier (prefer proto/screen_family
based signals, or make the luma rule robust) and/or the vis_in_battle exit rule.


## 14:20 KST — 1200-iter PP_NAV_DEBUG replay from stage_02_start.state reached the tunnel

- report: steps 2358, battles_seen 14, cog 6; transitions: RUSTBOROCITY 847 → ROUTE116 920
  → RUSTURFTUNNEL 1036 → ROUTE116 1845 → ROUTE114FOSSILMANIACSHOUSE 2026 → ROUTE116 2195
  → RUSTBOROCITY 2351. 211 tunnel NAV_DEBUG samples.
- Reproduced the grunt: at 1090–1091 goal Interact obj:RUSTURFTUNNEL:14,5 → step 1093
  `scr=dialog` (dialog), 1101 field_overworld, **1102 VIS_BATTLE enter** → battle until
  **1221 VIS_BATTLE exit** (~120 steps).
- After the battle the grunt is still there: 1221 SDS_PICK obj:RUSTURFTUNNEL:14,5
  top1=0.960 top2=0.956 again → 1231 Peeko 14,4 → 1234 item ball 3,1 → … → then
  169 NAV_DEBUG samples goal `Interact { target: (23,4), key: obj:RUSTURFTUNNEL:24,4 }`
  (the breakable rock at (24,4)) with SDS_PICK win_r=2 top1=0.898.
  But max x in the tunnel stayed **13** → the rock is unreachable while the grunt stands
  → the stage wandered (x 4..13) and left the tunnel at 1845.
- VIS_BATTLE values during the grunt battle: 1102 enter `bl=0.58 br=0.58 wf=0.01`,
  1140 in `bl=0.59 br=0.58 wf=0.04` → action-menu needs br>=0.62 (false), moves-menu
  needs wf>=0.35 (false) → advance_battle_nonmenu. No further `in` lines because steps
  jump by action batches (not every 20).
- `replay/replay1200_end.state` saved at replay end (Rustboro City).
- So in both the live run and this replay: grunt battle not won → grunt remains →
  SDS chases the unreachable rock (24,4) behind it.

**Next**: rerun a replay with action tracing (trace_stage_state) to capture the battle
action sources in this replay, confirm whether the menu classification ever fires, and
fix the battle-menu classifier / vis_in_battle exit.


## 14:35 KST — traced 1200-iter replay: grunt battle CAN be won; menu classification is flaky

- rerun with `tools/trace_stage_state.py` alongside PP_NAV_DEBUG (trace jsonl):
  steps 2550, battles_seen 18, cog 8. Tunnel 1042 → 1681 → Route114 Fossil Maniac's
  House 1815 → Route116 1994 → RUSTURF TUNNEL ALT 2231 (re-entered).
- tunnel action sources: battle_advance 465, nav_obj 212, **battle_move 50**, nav_edge 38,
  **battle_fight 33**, dialog_a 15, battle_run 12, face 6, interact 6, overworld_unstick 4,
  battle_submenu_escape 3, warp_push 1.
- **This replay WON the grunt battle**: runtime_objects grunt (6,14,5) removed at step
  1229, Peeko (7,14,4) at 1239, item ball at 1311; max x in tunnel = 23.
- VIS_BATTLE at step 1000: `bl=0.60 br=0.89 wf=0.40` → action-menu condition
  (bl<0.62 && br>=0.62) TRUE → battle_fight/move chosen → battle won. (The live run's
  grunt battle never produced battle_move/fight → flaky menu classification, borderline
  luma.)
- After the win goals: rock obj:24,4 (146), item ball 30,2 (41), exit Route116 (16),
  item 3,1 (15), Peeko 11, grunt 6, Verdanturf warp 5 → the breakable rock at (24,4)
  blocks the way to Verdanturf and needs Rock Smash (HM06; inventory has only HM01) →
  the stage wanders, leaves at 1681, Route114 → Route116 → tunnel again at 2231.
- So after the grunt win the next gate is the Rock Smash rock; the stage needs the
  story route back to Rustboro (Devon Corp) instead of the blocked tunnel.

**Next**: make the battle menu classification robust (the same code path sometimes
produces battle_move/fight and sometimes only advance), and handle HM-locked objects
(breakable rock without Rock Smash) as blocked instead of a target.


## 15:00 KST — fixes attempted + validation replay

- sds_nav.rs: object loop now also skips HM-gated field obstacles when the HM is not
  owned (`LiveMapData::hm_gate_mask(o) != 0 && !caps.is_hm_obstacle_ready(o)`) so a
  breakable rock can never be an Interact goal.
- pilot.rs: `advance_battle_nonmenu` probe: when `battle_nonmenu_streak >= 12` and
  `% 7 == 0`, send [Up, Left, A] as `model_battle_fight_probe` (luma classifier may
  miss the action menu).
- cargo test -p pp-app: 159 passed, 0 failed. release rebuilt.
- Validation replay from stage_02_start.state (1200 iters, PP_NAV_DEBUG + tracer):
  steps 2243, battles_seen 12, tunnel 112 NAV_DEBUG samples; **grunt won** (runtime
  objects: grunt removed 1501, Peeko 1512, item ball 1585); max x in tunnel 13.
  - After the win the rock goal `obj:RUSTURFTUNNEL:24,4` still appeared 75 times →
    the HM-gate skip did NOT apply to this object: it is a runtime object with
    **numeric graphics_id 86** (ObjInfo.graphics_id is parsed via `as_str()` → "" for
    numbers) → hm_gate_mask("") = 0.
  - `model_battle_fight_probe` actions: 0 (the probe condition never hit; the streak
    must have been reset by intermittent menu classifications).
  - No clear improvement vs the previous replay (which also won the grunt).
- **Next**: resolve numeric graphics_id (e.g. match runtime object local_id to the
  static object's named graphics_id, or a numeric→name table) so hm_gate_mask sees
  the rock; and instrument battle_nonmenu_streak to see why the probe never fires.


## 15:05 KST — numeric graphics_id 86 root cause located

- `tools/fast_server.py::_reconciled_ps_format` merges runtime object events into the
  porymap object list. For an unmatched runtime object it builds
  `{"x","y","graphics_id": robj.get("graphics_id") ...}` — the **numeric** runtime
  graphics id (86) — so the Rust ObjInfo gets `graphics_id = ""` (as_str fails) and
  `hm_gate_mask("") == 0`.
- In RusturfTunnel the map.json has two named breakable rocks: (24,5) local_id 2 and
  (24,4) object index 7 → local_id "8" (build_json_map assigns 1-based idx when
  local_id is null). The static (24,4) entry is not in the reconciled object list
  (flag filter / match path), and the unmatched runtime object local_id 8 at (24,4)
  is merged with numeric graphics 86 → the Interact goal `obj:RUSTURFTUNNEL:24,4`.
- Atlas confirms: hm_obstacles RusturfTunnel = (24,5) & (24,4), HM06_ROCK_SMASH,
  graphics OBJ_EVENT_GFX_BREAKABLE_ROCK.
- Next: resolve numeric graphics ids in the fast_server merge (coordinate lookup in the
  static map objects or atlas hm_obstacles), so hm_gate_mask sees BREAKABLE_ROCK and
  the HM-gate skip applies.


## 15:05 KST — numeric graphics_id resolution implemented (fast_server)

- `tools/fast_server.py`: new `_atlas_hm_graphics(location_name, x, y)` reads
  `pokemon-emerald-rust/knowledge/02_world_atlas_518.json` maps[*].hm_obstacles and resolves a
  numeric runtime graphics id at a coordinate to the atlas graphics name.
  `_reconciled_ps_format` unmatched-runtime branch now: if graphics_id is numeric,
  resolve via atlas before building the merged object.
- Probe in WSL: (24,4) -> OBJ_EVENT_GFX_BREAKABLE_ROCK, (24,5) -> same, (13,5) -> None.
- Validation replay from stage_02_start.state (1200 iters, tracer): steps 2235,
  battles 3 — the replay did NOT reach the tunnel this time (nondeterministic:
  wandered Rustboro/Petalburg/Route104/Littleroot) → no tunnel-state validation yet.
- Next: re-run validation replay (or refreeze + Group A restart).
