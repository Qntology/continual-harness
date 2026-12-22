# Follow-up — W1 isolation patch replay (2026-12-20 11:35 KST)

Track D replay from the preserved `stage_01.state` after the W1 changes. No fix is claimed until
the full replay PASSes; this note records what the patch changed and the next bottleneck.

## W1 changes applied before this replay

- `tools/fast_server.py`: (a) drop unmatched runtime objects whose source is the IWRAM coordinate
  scan; (b) when every runtime object is `iwram_scan_*`, ignore the runtime list entirely and
  use the static Porymap object list (flag-filtered).
- `pokemon-emerald-rust/crates/pp-app/src/situation_router.rs`: domain-neutral T0..T5 router (7 tests).
- `sds_nav.rs`: T4 FacilityService partial-row mask `[H,S,·,·,T,·]`, `last_topology`.
- `cognitive.rs`: HEAL_AT_CENTER only when `heal_needed` (pilot `need_heal_flag`).

## Replay results (dev port 8101, shared JEV 8765, PP_NAV_DEBUG=1, max-iters 300)

| Stage | State after patch | Result |
|---|---|---|
| after (a) only | runtime objects matched static decoration local_ids (2,3,4) → VAR_0@(4,2), VAR_1@(5,5), VAR_2@(1,2) still present | FAIL badges=0 steps=676 |
| after (a)+(b) | porymap objects = 12 static decorations only; `real_objects()` = 0 (VAR_ count ≥4 filter) | FAIL badges=0 steps=495 |

After (a)+(b) the phantom-object goals are gone. NAV_DEBUG goals over 300 samples:
`goal=None` 201, `TraverseEdge → 1F` 94, `wall:...:5,1` (wall clock) 2, other wall goals 3.
`objs=0` in SDS_EXIT. The player stays at (6,2) for every sample.

## New bottleneck (next layer, T1 VisualGate)

`/recent_actions` shows `sds_unbox_hidden_ui_slot_5` DOWN×6 and
`m_proto=bag_use_potion`, `b_proto=battle_bag_heal` — the pilot enters the hidden-UI unbox path
(`pilot.rs` goal=None → has_clearable_blockers → `menu_sds.select_action(... "sds_unbox_hidden_ui")`).
The UI head is a false positive on this state, and the unbox branch consumes every iteration,
so the wall-clock goal can never execute. This is a T1 VisualGate issue (L0→L1), not SDS.

Note: the pre-fix replay was also pinned at (6,2); the 1F↔2F transition loop observed live was
not reproduced from this state. The phantom-object goal churn (pre-fix: Interact (8,2)/(4,2)
139/92 of 300 samples) was reproduced and is fixed by the guard.

## 2026-12-20 11:55 — snapshot validity and `save_state` lock fix

- After loading the 10:47 `stage_01.state` (or the 09:44 state), input is ignored: DOWN×4,
  START, A, B → no position/dialog change. A clean split state (`stage_03_start.state`) loads
  and responds (DOWN 22,6→22,8).
- Root-cause hypothesis: `/save_state` ran without `memory_lock` while the game loop stepped a
  frame → a mid-frame snapshot. `tools/fast_server.py` now wraps
  `EmeraldEmulator.save_state` with `_sa.memory_lock` (same as `load_state`).
- Verification: stage_03_start → DOWN (22,6→22,8) → `/save_state` → `/load_state` → DOWN →
  22,10 → 22,11: interactive after reload. A locked save produces a consistent snapshot.
- Consequence: the 10:47 and 09:44 snapshots cannot be used as behavioral replay evidence.
  The goal-churn observations from the replay stand; movement-dependent conclusions are
  withdrawn. A valid replay needs a new snapshot from a fixed-server live run.
- Track D canary (clean split state, W1 code): stage_03 PASS badges=3 steps=1739 wall=103.5s
  wd=0 (topology samples: T3 86, T2 18; T4 lane not exercised in this run).

## Next

- Take a valid snapshot with the locked `save_state` (or use a clean split state) and re-run
  the Track D replay.
- T1 VisualGate: gate the hidden-UI unbox branch on a visual noise-band / interaction-structure
  signal instead of the raw `m_proto=bag_use_potion` (design section 2.1 T1).
- Then re-run this Track D replay; only after PASS continue W2 slice gate and Track R.
