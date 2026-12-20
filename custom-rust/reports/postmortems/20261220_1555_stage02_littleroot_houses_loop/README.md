# Postmortem — Track R Group A (4th run), stage_01 PASSED, stage_02 Littleroot houses loop (2026-12-20 15:55 KST)

## Run identity

- Track R Group A (4th run with manifest `b6f25919…`, binary `ab2ae01a…`), started 15:35:16.
- **stage_01 PASSED** at ~15:54: Stone badge, Marshtomp Lv16 hp42, money 8836 (evolved
  from Mudkip). Official 2/9 = 22.2% (stage_01 + stage_03).
- stage_03 fresh PASS (badges=3) early in the run.
- stage_02 did not progress: stopped on no_progress_3.

## Stop

- Review #11 (15:55:26): stage_02 `no_progress_streak=3` → **decision=stop_group**,
  `bottleneck_trigger=no_progress_3`, `suspected_layer=sds`.
- Streak: reviews #9 (15:50:35, step 4514), #10 (15:52:33, step 4949),
  #11 (15:54:14, step 5284) — all no strict progress.
- stage_01 just passed (same review) → official 22.2% (2/9).
- States saved (8001/8002/8003 locked /save_state), evidence copied, stage_02 stopped,
  runner cleaned up (ports free).

## Signature

- stage_02 after step 4500 cycles Littleroot Town: MAYS HOUSE 2F (161 states),
  LITTLEROOT TOWN (137), BRENDANS HOUSE 2F (112), MAYS HOUSE 1F (72), BIRCHS LAB (63),
  BRENDANS HOUSE 1F (63).
- No new map since 4500; Combusken Lv22 hp67 money 3228 unchanged.
- COG_PLAN stall at 5149: GOTO_MAP:PETALBURGCITYHOUSE1 conf 0.253 (others RUSTBOROCITY,
  ROUTE115, ROUTE116, DEVONCORP2F, FLAT12F, FLAT22F ...) — low confidence, picks
  already-visited Littleroot houses.
- Before this, stage_02 had reached: Rustboro → Route104 → Petalburg Woods → Petalburg
  City → Oldale → Littleroot → houses.

## Working hypothesis (next layer)

After exploring Littleroot houses, SDS keeps re-entering Mays House 2F / Brendan House 2F
/ Birch Lab instead of leaving Littleroot for a new target (COG_PLAN low-confidence
GOTO_MAP to already visited houses). Need to check `cleared_minor_rooms` /
`epoch_exhausted_rooms` and candidate scoring for these houses (why still fresh).

## Next

- Replay from the stop state with PP_NAV_DEBUG + tracer: inspect SDS picks and whether
  cleared/exhausted room suppression applies to Mays/Brendan House 2F and Birch Lab.
- Fix owning layer; re-freeze; restart Group A (stage_01 already cleared; counts reset).


## 16:05 KST — stop-state replay (PP_NAV_DEBUG + tracer, 400 iters)

- report: steps 789, battles_seen 3, cog 1; 345 NAV_DEBUG lines.
- The replay **escaped Littleroot quickly**: 0 BRENDANSHOUSE1F → 27 2F → 48 LITTLEROOT →
  61 ROUTE101 → 197 OLDALETOWN → 232 ROUTE102 → 305 PETALBURGCITY → 312 MART → 338 PC →
  371 HOUSE1 → 414 HOUSE2 → 459 GYM → 536 WALLYSHOUSE → 570 ROUTE104 → 621 BRINEYHOUSE
  → 663 PETALBURGWOODS.
- Goals: None 66, ROUTE102→PETALBURGCITY border 29, ROUTE101→OLDALETOWN 20, Briney house
  20, PetalburgWoods→ROUTE104 19, Interact PETALBURGWOODS 7,32 16 ...
- Live-run evidence: COG_PLAN stall every 200 steps (4547..5549) picks
  GOTO_MAP:PETALBURGCITYHOUSE1 conf ~0.25 but the stage stays in Littleroot houses.
  In Littleroot Town the player never went above y=8 (min y=8; max y=18) — never reached
  the north exit to Route101.
- **Caveat**: the replay starts a fresh pilot process → in-memory graph/SDS state
  (visit_heat, cleared_minor_rooms, epoch_exhausted_rooms, blocked edges) is reset, so
  history-dependent loops (this one and the Rusturf tunnel one) do not reproduce.
  Need in-process diagnostics or a graph-state dump at stop for this class of loop.


## 16:05 KST — macro-target gating analysis (code reading)

- COG_PLAN stall sequence: 4145 GOTO_MAP:PETALBURGCITYHOUSE1 conf 0.713 (macro_allowed
  true) → 4547 SWEEP_ROOM 0.979 → 4749 GOTO_MAP:PETALBURGCITYHOUSE1 0.459 → 4949 0.231 →
  5149 0.253. After 4145 the stage still went Oldale → Route101 → Littleroot houses.
- `cognitive.rs::sds_row_bias`: uniform = 1/n_options (9 opts → 0.111);
  tau = clamp(2.2*uniform, 0.28, 0.50) = 0.28;
  conf_scale = ((conf - tau)/(0.85 - tau)).clamp(0,1); if <= 0 → return (no boost, no
  macro_target).
  → 4949 (0.231) and 5149 (0.253) < 0.28 → conf_scale = 0 → no macro target.
  → 4749 (0.459) → conf_scale 0.314; eff = conf_scale * healthy_scale * sweep_damp
  (sweep_damp = 0.15 if protect_sweep = room_pend != "none" || room_exit_blocked and
  goal_type != SWEEP_ROOM); GOTO_MAP: gm = eff * arena_damp; allow_macro_target=true →
  boost[5] += 0.25*gm*adv (adv=0.5); macro_target only if gm > 0.16.
  → 4145 (0.713) conf_scale 0.76 → if not sweep-damped, gm 0.76 → macro_target should be
  set, yet the stage did not follow it (went to Littleroot houses).
- Row 5 weight also needs has_macro_f (macro_target.is_some()) and the topology row mask;
  row 5 value = 0.94*bridge_damp*outside_damp*uturn / (1 + 0.08*(d_macro+1) + 0.004*path).
- Next: run Group A with PP_NAV_DEBUG=1 in the environment (inherited by stage-run) to
  capture live NAV_DEBUG (goal/topo/macro) — the logs so far lacked it; add macro_target
  to STALL_DIAG if needed.
