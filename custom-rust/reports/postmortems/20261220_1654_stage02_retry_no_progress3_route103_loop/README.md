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
