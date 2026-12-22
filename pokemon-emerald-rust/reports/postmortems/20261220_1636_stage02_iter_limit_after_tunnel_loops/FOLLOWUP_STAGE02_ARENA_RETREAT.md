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
`pokemon-emerald-rust/reports/dev_replays/20261220_1938_stage02_arena_exhaustion/`.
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
  `pokemon-emerald-rust/reports/dev_replays/20261220_1938_stage02_arena_exhaustion/stage_02_replay.log`.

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
`pokemon-emerald-rust/reports/dev_replays/20261220_2003_stage02_macro_ledger/`.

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
- Replay #3: `pokemon-emerald-rust/reports/dev_replays/20261220_2045_stage02_heal_arena/`.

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

## Briney checkpoint + screenshots — the second talk DOES sail (21:45 KST)

- `watch_and_save_state.py` captured `briney_house_0.state` (step 15260) and
  `_1.state` (15575) at the Briney house during replay #3. The first watcher
  passed a Windows path to the WSL server → files landed in the repo root with
  backslashes in the name; fixed with `wsl_path()` (/mnt/c/...) and the two
  states were moved into the replay dir.
- Replay from `briney_house_0.state` (state is AFTER the first Briney talk:
  FLAG_MR_BRINEY_SAILING_INTRO set): Peeko 0.940 → Briney → dialog pages
  "You have a LETTER bound for DEWFORD..." → "You've come to the right man!"
  → "Anchors aweigh! PEEKO, we're setting sail..." → **DEWFORDTOWN at step 34**
  (high-frequency screenshots: `.../20261220_2148_briney_shots_fast/shots/`).
  So the Yes/No prompt IS answered YES on a normal multi-page msgbox.
- Replay #3's FIRST talk (SailingIntro) has TWO consecutive msgboxes:
  WaitUpPeeko (1 page) then ItsYouLetsSailToDewford (MSGBOX_YESNO). At step
  7433 the trace shows `model_interact` A then one `model_dialog_a` A, and the
  next state is field_overworld again — the pilot sampled the gap between the
  two msgboxes, saw a plain overworld and walked away (object already marked
  interacted, no retry).

Change (dialog continuation grace, `pilot.rs`):
- new `dialog_grace_iters`; `advance_or_escape_dialog` sets it to 12 after any
  dialog advance. When the dialog has just disappeared and the grace is
  positive, the pilot holds still (20 ms sleep, no button) instead of taking a
  movement decision, so an immediately-following msgbox can appear.
- pp-app 153/153. Replay #4 from stage_02_start:
  `pokemon-emerald-rust/reports/dev_replays/20261220_2155_stage02_dialog_grace/`
  (watcher matches DEWFORD to capture the arrival state).

### Replay #4 — dialog grace not reached: arena_retreat came back via Rusturf Tunnel

- Replay #4 (with dialog grace) never got to use it: the arena row was active
  again from step ~6132 (`rw[2]=1.0`). At the Briney house visit 13524-13542 the
  matrix was `obj 0.800` vs exit-warp 0.899 (row 2) → exit again, no Briney talk.
- Source: `RUSTURFTUNNEL` is `arena_like=1` (343 `SDS_EXIT` samples; it has
  trainers so `is_arena_map` is true). After battles inside the tunnel
  (VIS_BATTLE 4931+) `battled_inside=true` → `pilot.rs` inserts it into
  `arena_retreat_maps` → `arena_f=1` everywhere (`!arena_retreat_maps.is_empty()`)
  → SDS row 2 active on every map. COG_PLAN at 13523 offers
  `GOTO_MAP:RUSTURFTUNNEL`, and from 15013 it picks `GOTO_MAP:PETALBURGCITYGYM`
  repeatedly.
- Next: `arena_retreat_maps` should not treat a dungeon-with-trainers as a
  retreat target (or the retreat must expire once the run has left the area).

## 22:40 KST — clear arena_retreat_maps on epoch advance (replay #5)

Replay #4's epoch went 32→33 between step 13472 and 13524 (just before the
Briney house visit). `observe_map` clears `epoch_exhausted_rooms`,
`empty_exit_counts`, `pending_object_maps`, `interacted_keys`, ... but NOT
`arena_retreat_maps`, so the stale retreat survived the milestone and kept
`arena_f=1` (`rw[2]=1.0` at 13535).

Change `world_nav.rs` epoch-advance block: `self.arena_retreat_maps.clear();`
— a retreat intent belongs to the epoch it was created in. Test adds
`STALERETREAT` before `observe_map(&town, 11)` and asserts it is cleared.
pp-app 153/153.

Replay #5 from stage_02_start:
`pokemon-emerald-rust/reports/dev_replays/20261220_2235_stage02_epoch_retreat/`.

### Replay #5 — epoch clear works, Briney reached, grace sees no second msgbox

- At the Briney house visit (14465-14514) the matrix was
  `rw=[0,0,0,1,0.88,0]` — the epoch clear removed the arena row. Peeko 0.870 →
  Briney 0.904 → walked around the table (14477-14492) → 14494 `model_interact`
  A + `model_dialog_a` A (one page, WaitUpPeeko).
- `dialog_grace_iters=12` held the pilot for ~2.35 s (12 NAV_DEBUG lines at
  step 14495, all `scr=field_overworld`) — the second msgbox never appeared.
  Then `model_overworld_sidestep` + walk away. Dewford 0.
- So the gap theory was wrong: after the first page the follow-up msgbox does
  not show within the grace. The checkpoint experiment showed that a *second
  talk* (FLAG_MR_BRINEY_SAILING_INTRO already set) goes through
  SailBothDeliveries and sails to Dewford.

## 23:08 KST — one dialog retry per object (replay #6)

Change `pilot.rs::finish_obj_interact`: after the first opened dialog
(`tries == 1`) do NOT mark the object interacted — allow one more talk. The
second dialog (`tries >= 2`) or the third failed try marks it. Rationale: the
SailingIntro talk is lost after its first page; a retry reaches the
SailBothDeliveries msgbox which the checkpoint replay proved sails to Dewford.
pp-app 153/153. Replay #6:
`pokemon-emerald-rust/reports/dev_replays/20261220_2308_stage02_dialog_retry/`.

### Replay #6 — the tunnel arena-retreat returned (epoch 32)

- At step 21.5k: epoch stayed 32, Lv28, no Dewford; `rw[2]=1.0` and
  COG_PLAN 21678 `opt=GOTO_MAP:RUSTURFTUNNEL` 0.422. Trace locations show
  RUSTURF TUNNEL entered 6+ times; no Pokemon Center visit after the tunnel
  (no heal trip).
- Cause: after tunnel battles `battled_inside=true` and `pending_object_maps`
  still contains the tunnel (un-interacted NPCs) → the retreat condition
  `(heal_committed || pending_object_maps)` was true → `arena_retreat_maps`
  re-inserted after the epoch clear.

## 23:58 KST — retreat = recovery trip only (replay #7)

`pilot.rs` arena-retreat insert: replace the `pending_object_maps` branch with
`heal_committed || arena_whiteouts.contains_key(prev_map)` (together with the
`battled_inside || whiteout` requirement already added). A retreat means a trip
to recover and retry (heal or whiteout), not merely "some object is pending";
a trainer-filled dungeon (arena_like) re-entered on pending objects loops.
pp-app 153/153. Replay #7:
`pokemon-emerald-rust/reports/dev_replays/20261220_2358_stage02_retreat_tighten/`.

### Replay #7 — tighten works partially; retreat re-inserted via heal_committed

- rw[2] was 0 after the tunnel (tighten works) but `arena_retreat_maps` was
  re-inserted at the tunnel exit (step 11453) because `heal_committed` was
  true there (hp<0.95 during the battles; it is a dynamic "party needs heal"
  flag, not a "healing trip" flag).
- At the Briney house visit 12547-12568 `rw[2]=0.98` was back:
  obj 0.831 vs exit-warp 0.881 → exit again, no Briney talk. Dewford 0.

## 00:40 KST — cap: one retreat re-entry per epoch (replay #8)

`pilot.rs` arena exit: if the run leaves an arena that is ALREADY in
`arena_retreat_maps` without badge progress, drop the retreat and put the
arena into `epoch_exhausted_rooms` (also clear pending objects). So an arena
gets at most one retreat retry per epoch.
pp-app 153/153. Replay #8:
`pokemon-emerald-rust/reports/dev_replays/20261221_0040_stage02_retreat_cap/`.

### Replay #8 — PASS (Track D): stage_02 cleared, badges=2

- `stage_02_replay.json`: `passed=true`, `badges=2`, `steps=17607`,
  `wall_clock_s=2557.03`, `vision_watchdog_triggers=0`, `battles_seen=130`,
  `cognitive_calls=83` (all live).
- Sequence: after the retreat cap the arena row stayed 0; the run reached the
  Briney house again (15950), the dialog retry re-talked to Briney and this time
  the script continued → **DEWFORDTOWN at step 15979** → Dewford Gym at 16332
  (epoch 35) → second badge.
- Track D dev evidence only (dev port 8101, shared JEV 8765, state
  `stage_02_start.state`); official counts untouched (2/9). Track R needs a
  freeze + Group A→B→C rerun.
