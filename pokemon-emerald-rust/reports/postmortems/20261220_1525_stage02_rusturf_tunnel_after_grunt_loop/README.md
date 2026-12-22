# Postmortem — Track R Group A (3rd run), stage_02 Rusturf Tunnel exit loop after grunt win (2026-12-20 15:25 KST)

## Run identity

- Track R Group A restarted 15:08:42 after the HM-gate / battle-probe / numeric-graphics fixes.
- manifest `b6f25919…`, binary `ab2ae01a…`, fast_server `f824b407…`, counts reset.
- stage_03 fresh PASS (badges=3) → official 1/9 (11.1%).
- stage_01 progressed: Oldale → Route102 → Petalburg City/Gym → Route104 → Petalburg Woods
  → Rustboro City (Mart/PC/Cutters/Flat1/Flat2) → Rustboro Gym (7392).
- stage_02: grunt battle WON at ~2036 (money 3180→3400; grunt/Peeko removed), item ball
  30,2 → ROUTE 114 FOSSIL MANIACS HOUSE (2346) → Route116 → Rustboro → Devon Corp
  3F/2F/1F (3763–3869) → Route104 → Petalburg Woods → Route116 → RUSTURF TUNNEL ALT
  (4738) and stayed there until stop.

## Stop

- Review #9 (15:25:42): stage_02 `no_progress_streak=3` → **decision=stop_group**,
  `bottleneck_trigger=no_progress_3`, `suspected_layer=sds`.
- Streak: reviews #7 (15:21:05, step 4743), #8 (15:22:41, step 5698),
  #9 (15:24:51, step 6871) — all no strict progress.
- stage_01 was progressing at stop time (Rustboro Gym at 7418).
- States saved with locked `/save_state` (8001/8002/8003); evidence copied; stage
  processes stopped; runner cleaned up (ports free).

## Signature

- stage_02 stays in RUSTURF TUNNEL ALT from step 4738 to 6871 (2133 steps), x oscillates
  4..22 along row 5 (104 states at (21,5), 83 (22,5), 82 (20,5), 81 (16,5), ...).
- 182 battle states inside the tunnel (wild encounters).
- `STALL_DIAG` 6694/6889/7087: goal
  `TraverseEdge { dest_key: "ROUTE116", edge_id: "RUSTURFTUNNEL->warp:0:ROUTE116@4,10",
  tile: (4,10), push: Down }`, stuck=3, iters=600–720.
- 7246: goal flips to `Interact { target: (25,5), key: "obj:RUSTURFTUNNEL:25,4" }` (Wanda).
- After re-entry (4738 at (4,10)) the player only reached (4,10) once (the arrival);
  it went to (4,6) at 6062 → **wild battle 6063–6126** → after the battle it retreats to
  (4,5)/(5,5)/(7,5)... right again. It never gets to (4,7)..(4,10).
- Objects after the win: WANDAS_BF (23,5), rock 2 (24,5), rock 8 (24,4), item ball 4
  (30,2), hiker 9 (32,13), WANDA (25,4). The rock goals are gone (HM gate fix works).
- COG_PLAN stall picks: SWEEP_ROOM 0.945–0.951, later GOTO_MAP:PETALBURGWOODS 0.700.

## Working hypothesis (next layer)

The exit path from row 5 to (4,10) is only via (4,6) → (4,7)...; entering (4,6) triggers a
wild encounter almost immediately, and after the battle the goal is re-planned away from
the exit (battle exit resets active goal / `pre_battle_map` handling), so the stage never
completes the 4–5 tile descent to the exit warp. The goal also flips to Interact Wanda
(25,4). Need to check post-battle goal handling and/or wild-encounter avoidance along the
exit path.

## Next

- Replay from the stop state with PP_NAV_DEBUG + tracer: inspect goals around (4,6)
  before/after the wild battle; check whether the battle-exit path resets the goal and
  whether `blocked_moves`/virtual obstacles after a wild battle block the descent.
- Fix the owning layer; re-freeze; restart Group A.


## 15:35 KST — replay from the locked stop state (PP_NAV_DEBUG + tracer, 400 iters)

- report: steps 771, battles_seen 5, cog 1.
- The replay **escaped the tunnel**: transitions (0 RUSTURFTUNNEL) → 138 ROUTE116 →
  377 RUSTBOROCITY → 411 GYM → 495 → 502 HOUSE1 → 560 DEVONCORP1F → 631 2F → 695 3F
  → 751/752 2F/3F → 766/767 3F.
- So from the stop state the exit was reached quickly (138 steps). The tunnel loop is
  intermittent: it appears tied to wild-battle interruptions around (4,6) plus goal
  re-planning (goal flips between exit TraverseEdge ROUTE116@4,10 and Interact Wanda
  25,4). Replay did not reproduce the loop.
- Goals in replay: TraverseEdge RUSTBOROCITY border (20), VERDANTURFTOWN warp (18),
  VERDANTURFTOWN border via ROUTE116 (18), Interact Devon Corp 3F (18), heal Devon
  Corp 1F (17), None 17, Rustboro Gym (15) …
- No code change this round.
