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
