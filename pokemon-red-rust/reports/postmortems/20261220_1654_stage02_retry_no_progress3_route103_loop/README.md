# Postmortem — Track R stage_02 retry (max-iters 8000) no_progress_3 at Route 103 (2026-12-20 16:54 KST)

## Run identity

- stage_02-only retry after the 5th Group A run hit max-iters 5000 (rc=1).
- manifest `b6f25919…`, binary `ab2ae01a…`, `PP_NAV_DEBUG=1`, `--max-iters 8000`,
  port 8001, started 16:39:06, runner PID 3824.
- counts kept: stage_01=1, stage_03=1 → official 2/9 (22.2%).
- Retry progress: Rustboro → Petalburg City (Gym/PC/Mart/House1) → Oldale → Littleroot
  (Mays/Brendan/Birch Lab) → Route 104 → Petalburg Woods → Map_11_01 → Petalburg Gym
  → Route 103 (step 4411).

## Stop

- Review #31 (16:54:10): stage_02 `no_progress_streak=3` → `decision=stop_group`,
  `bottleneck_trigger=no_progress_3`, `suspected_layer=sds`.
- Streak: reviews #29 (16:50:11, step 3506), #30 (16:51:42, step 3958),
  #31 (16:53:23, step 4411) — all no strict progress (no new map, Combusken Lv22 hp67
  money 3228 unchanged).
- State saved via locked /save_state; evidence copied; stage_02 process stopped; runner
  cleaned up (ports free).

## Signature

- After reaching Petalburg City Gym / Route 103 the SDS candidate set collapsed:
  `SDS_PICK map=ROUTE103 win_r=4 key=ROUTE103->border:down:OLDALETOWN top1=0.010 top2=0.000 n=1 macro=None`
  — only 1 candidate, score 0.010.
- NAV_DEBUG at 3958: `map=PETALBURGCITYGYM ... topo=T5_stall_recovery goal=TraverseEdge
  PETALBURGCITYGYM->warp:0:PETALBURGCITY@4,112`.
- After the stop the stage loops Route 103 ↔ Oldale (no new map).

## Next

- Analyze NAV_DEBUG logs around step 3958-4411 (candidate count collapse to n=1 in
  Route 103; macro None; topo T5_stall_recovery) — why the candidate set is empty in
  Route 103 and why no new targets remain.


## 16:55 KST — candidate collapse diagnosis (NAV_DEBUG logs)

- Route103 SDS_CANDS sequence: n=1 (border down OLDALETOWN path 13), n=2, n=1 (path 22),
  n=0, n=0, ..., n=1 (border down path 4). Border list only ever contains
  `ROUTE103->border:down:OLDALETOWN`; SDS_PICK top1 declines 0.492 -> 0.575 -> 0.533 ->
  0.503 -> 0.010 (n=1).
- Atlas Route103 connections: down -> MAP_OLDALE_TOWN (offset 0), **right ->
  MAP_ROUTE110 (offset -60)**; warp (45,6) Altering Cave.
- `ROUTE110` never appears anywhere in the stage_02 log (0 matches) -> the right border
  edge to Route 110 was never in the candidate set (likely `find_border_to_offset_filtered`
  returned None: right-border tiles unreachable/not walkable, offset -60 clamps anchor to
  (79,0)); only the Oldale border remains -> Route103 <-> Oldale loop, n=0/1 candidates.
- EDGE_BLOCKED in the run: only PETALBURGCITYGYM warps (2) — Route110 border was not
  blocked, it was absent.

**Next**: check `observe_map` connection-edge creation for Route103 right border
(offset -60) and why no border candidate exists (walkability/reachability at x=79).
