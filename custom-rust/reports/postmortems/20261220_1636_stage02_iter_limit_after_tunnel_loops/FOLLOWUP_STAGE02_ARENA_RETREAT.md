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

### Intermediate observation (step ~5.4k, 19:57 KST)

- The arena-retreat attractor is gone: no `GOTO_MAP:PETALBURGCITYGYM` in any
  COG_PLAN option after the Petalburg Gym exit (it was chosen 14× before).
- The next bottleneck is a Littleroot/Oldale **house sweep** loop: COG_PLAN
  `opt=GOTO_MAP:PETALBURGCITYHOUSE2` 0.75–0.88 (3143..4146), while the SDS
  local goal is e.g. `TraverseEdge -> LITTLEROOTTOWNBRENDANSHOUSE1F`; the run
  cycles Oldale House1/House2, Route101/103 and Littleroot May/Brendan/Birch
  houses (visit counts 3+). Macro row 5 (weight 0.98) is weaker than the local
  Interact/sweep row for house candidates.
- Replay still running at the time of writing; result not yet claimed.
- Replay stopped at step 6632 (still cycling Littleroot houses). Log:
  `custom-rust/reports/dev_replays/20261220_1938_stage02_arena_exhaustion/stage_02_replay.log`.

## Next change — macro directive must survive the local ledger (20:03 KST)

At step 5745 (Littleroot Town) the log shows
`SDS_PICK ... win_r=4 key=LITTLEROOTTOWN->warp:1:LITTLEROOTTOWNBRENDANSHOUSE1F@5,8
top1=0.010 top2=0.010 n=3 macro=Some("PETALBURGCITYHOUSE2")` and
`SDS_CANDS ... d_macro=5 ... ROUTE101`.

Every candidate is saturated at the 0.01 floor. `candidate_sds_adjustment`
applies the local no-progress ledger to **all** rows: following a multi-hop
macro route revisits maps without local progress (`vc_now>1`), so each chosen
macro edge gets `record_reject(no_progress)` → `mult→0.15`, `friction→0.35` →
the row-5 macro candidate (`0.94/(1+0.08*(d_macro+1)+0.004*path_len) ≈ 0.63`)
clamps to 0.01. The directive is erased exactly when it is needed.

Change in `sds_nav.rs`:
- `SdsChoiceSnapshot.macro_directed` (winner row == 5). `observe_outcome` skips
  the no-progress reject for macro-directed choices.
- Row 5 is exempt from the local ledger multiplier/friction at scoring time
  (raw macro score kept; other rows unchanged).
- New test `macro_directed_choice_is_exempt_from_no_progress_ledger`;
  `cargo test -p pp-app` 153/153 pass.

Replay (dev port 8101, shared JEV 8765, max-iters 14000):
`custom-rust/reports/dev_replays/20261220_2003_stage02_macro_ledger/`.

### Replay #2 result — the arena loop survived via heal_committed (20:45 KST)

Replay #2 got further (Rusturf Tunnel 3390→4070, epoch 29→33, Lv26 by step 20k)
but at step 5459-5461 the Briney house matrix was still
`rw=[0,0,0.98,1,0.88,0]` — `arena_f` still 1 — and the exit warp (row 2, 0.872)
again beat Briney Interact (0.870). Why: the run entered Petalburg Gym
1558-1621 with 0 battles, then walked to the Pokemon Center (heal_committed).
The heal branch returned early before the arena exhaustion check, and
`pilot.rs:4353` inserted the gym into `arena_retreat_maps` via the
`heal_committed` branch.

Change:
- `world_nav.rs::record_indoor_exit_outcome`: the zero-battle arena check now
  runs **before** the heal/progress clear branch and ignores `heal_committed`
  (a heal trip without a battle is not a failed attempt).
- `pilot.rs`: `arena_retreat_maps.insert` now also requires
  `battled_inside || arena_whiteouts.contains_key(prev_map)`.
- Test updated (`...while_battle_preserves_gym`, heal-only now exhausts);
  `cargo test -p pp-app` 153/153.
- Replay #3: `custom-rust/reports/dev_replays/20261220_2045_stage02_heal_arena/`.

### Replay #3 — the fix works: the run reached Briney (21:05 KST)

- At the post-tunnel Briney house visit (step 7413-7449) the matrix now has
  `rw=[0,0,0,1,0.88,0]` (arena row gone): Peeko 0.940 → Briney 0.904 → after the
  Peeko dialog Briney is still selected (0.870) and the run walks
  (9,6)→(10,6)→(10,5)→(10,4)→(9,4), i.e. around the table instead of giving up.
- At step 7433 it stands at (9,4) facing Briney (9,3) with the Interact goal.
  After that both objects are marked interacted (`objs=0`), the goal switches to
  the exit, and no dialog/modal screen appears in NAV_DEBUG (`scr=field_overworld`).
  Dewford is never entered (0 occurrences in the log).
- Next bottleneck: the Briney interaction does not produce the Dewford sail
  (Yes/No prompt handling or interaction confirmation). Replay still running
  (step 9214, Rusturf Tunnel again) — no PASS claimed.
