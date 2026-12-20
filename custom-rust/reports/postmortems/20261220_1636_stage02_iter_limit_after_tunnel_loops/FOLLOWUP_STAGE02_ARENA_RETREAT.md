# Stage 02 follow-up — story-locked arena retreat loop (2026-12-20 19:40 KST)

Source evidence: `stage_02.log` / `stage_02_trace.jsonl` in this postmortem
(5th Group A run, manifest b6f25919, binary ab2ae01a, PP_NAV_DEBUG=1).

## Finding

After the Stone badge the run entered Petalburg Gym at step 1688 and left at
step 1751. The window contains **zero battles** (`VIS_BATTLE` count 0) and no
badge. On exit, the arena was nevertheless registered in
`arena_retreat_maps` (the `pending_object_maps` branch of the condition at
`pilot.rs:4353-4360`).

Consequences in the same run:

- `arena_f` stayed 1 (`!arena_retreat_maps.is_empty()`), so SDS row 2
  (Arena retreat / recovery) had weight 0.98 on every map.
- `rank_cognitive_candidates` puts an `arena_retreat_maps` entry in tier 0
  (`world_nav.rs:2783`), so `GOTO_MAP:PETALBURGCITYGYM` appeared in the
  options and was chosen by JEV **14 times** (first at step 4823, conf 0.935;
  last at 10015, conf 0.996).
- At Mr. Briney's house (step 10442-10460, after the Rusturf Tunnel grunt win)
  the house has two runtime objects: `(9,3)` graphics 21 = `OBJ_EVENT_GFX_EXPERT_M`
  (Mr. Briney) and `(9,6)` graphics 211 = `OBJ_EVENT_GFX_WINGULL` (Peeko).
  The run talked to Peeko at (9,7), stepped to (9,6), could not move UP twice,
  then at (9,6) the matrix had `obj:...:9,3` (Interact, 0.870) and the exit
  warp (row 2 arena retreat, 0.872). `SDS_PICK win_r=2` chose the exit; Briney
  was never interacted with and the run left the house.
- After that the run cycled Route104 / Petalburg Woods / Route103 / Oldale.

So the stage_02 blocker is not the Route103→Route110 border (that connection is
water-gated before Surf: a BFS over the trace grid reaches only the west region,
238 tiles, max x=23) and not a missing Briney object. It is the tier-0
arena-retreat intent created by a **zero-battle** gym visit.

## Change (Track D candidate)

`world_nav.rs::record_indoor_exit_outcome`: a zero-progress, zero-heal,
zero-battle exit from an arena map now exhausts the arena immediately
(`epoch_exhausted_rooms`, clear pending/frontier/retreat flags) instead of
waiting for a second identical exit. A visit that involved a battle, a heal or
progress is unchanged (the existing ACTIVE GYM assertions still hold).
Test `indoor_zero_progress_exits_suppress_locked_room_until_epoch_while_battle_or_heal_preserves_gym`
updated; `cargo test -p pp-app` 152/152 pass.

## Replay

Track D replay (dev port 8101, shared JEV 8765, PP_NAV_DEBUG=1, max-iters 14000)
from `Emerald-GBAdvance/splits/stage_02_start.state` is running into
`custom-rust/reports/dev_replays/20261220_1938_stage02_arena_exhaustion/`.
Not official evidence until the report is PASS (badges=2, wd=0).
