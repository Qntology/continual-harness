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
