# Stage Improvement Tracker

Last updated: 2026-12-20 09:45 KST

This is the standalone improvement log for stage-by-stage bottleneck fixes. It is intentionally
separate from the frozen validation/runtime documents: editing this file does **not** change the
runtime or frozen model set. Protocol rules remain in `MANUAL_REVIEW_PROTOCOL.md`,
`HEADLESS_PROGRESSION_ACCELERATION.md`, and `HEADLESS_FAILURE_POSTMORTEM.md`.

## Progress definitions

- **Official clear progress:** verified clear stages / 9 * 100. Only fresh post-reset
  `stage_XX.json` reports from the current frozen manifest, normal starts, 50x groups,
  `passed=true`, and `vision_watchdog_triggers=0` count.
- **Per-stage live progress (non-official):** stages 01-08 use relative badge gain from the
  stage's normal start badge count; stage 09 is 100% only when `is_champion=true`.

## Current progress

| Stage | Start -> Target | Current | Stage % | Official status | Bottleneck / next action |
|---|---|---:|---:|---|---|
| stage_01 | 0 -> 1 badge | 0 badges (Mudkip Lv10) | 0.0% | unverified | Stopped at 3-strike no-progress: reached Petalburg City/Route102 then looped Petalburg houses/Oldale without crossing Petalburg -> Route104. Evidence: `pokemon-emerald-rust/reports/postmortems/20261220_0944_stage01_petalburg_route104_exit_loop/`. Next: postmortem/fix Petalburg -> Route104 exit. |
| stage_02 | 1 -> 2 badges | Stone Badge | 0.0% | unverified | Pending after stage_01 clear. |
| stage_03 | 2 -> 3 badges | 3 badges | 100.0% | passed (1/9, 11.1%) | Fresh Group A run PASS badges=3 steps=2121 wall=141.4s wd=0 on current manifest `ff81778e...101c0a`; clear count preserved. |
| stage_04 | 3 -> 4 badges | 3 badges | 0.0% | unverified | Pending Group B. |
| stage_05 | 4 -> 5 badges | 4 badges | 0.0% | unverified | Pending Group B. |
| stage_06 | 5 -> 6 badges | 5 badges | 0.0% | unverified | Pending Group B. |
| stage_07 | 6 -> 7 badges | 6 badges | 0.0% | unverified | Pending Group C. |
| stage_08 | 7 -> 8 badges | 7 badges | 0.0% | unverified | Pending Group C. |
| stage_09 | 8 badges -> Champion | not champion | 0.0% | unverified | Pending Group C. |

**Official clear progress: 1/9 (11.1%)** (`stage_03` passed on current frozen manifest)  
**Current live run progress: 11.1%** (stage_01-only sequential validation stopped at 3-strike; stage_02~09 pending)

### 2026-12-20 09:44 KST — Stage 01-only 3-strike stop (Petalburg -> Route 104 loop)

- **Mode change:** Per user request, Group A parallel clear was replaced with stage_01-only sequential validation.
- **Progress made:** Stage 01 left intro house, obtained Mudkip, visited Route 101/103/102, reached Petalburg City, healed, and leveled Mudkip to Lv10.
- **Bottleneck:** For 3 consecutive 1-minute reviews stage_01 remained in the Petalburg City/Oldale/Route102 loop; `COG_PLAN` blocked/stall repeatedly selected `ROUTE104` then fell back to `HEAL_AT_CENTER`/`PETALBURGCITYHOUSE1/2`, never crossing Petalburg -> Route 104.
- **Action:** Stopped immediately under 3-strike rule; saved state/log/trace/snapshot/manifest preserved in
  `pokemon-emerald-rust/reports/postmortems/20261220_0944_stage01_petalburg_route104_exit_loop/`.
- **Official progress at stop:** `1/9 (11.1%)` (`stage_03` preserved); stage_01 0.0%.

## Change log

### 2026-12-20 07:55 KST — Stage 01/02 stale pending-room recovery loop

- **Observed:** Group A `stage_01` and `stage_02` spent 3+ consecutive 1-minute reviews revisiting
  known Littleroot/Petalburg houses without new badges, party levels, or quest flags.
- **Evidence:** `pokemon-emerald-rust/reports/postmortems/20261220_0745_group_A_stage01_stage02_repeat_houses/`
- **Generic fix applied:**
  - Exclude pending-object maps with `visit_counts >= 3` from cognitive `GOTO_MAP` candidates
    unless they are an arena retreat or have a fresh open frontier.
  - Gate `SWEEP_ROOM` with `room_sweep_allowed` (allow when visits <= 2, or arena, or open
    frontier).
  - Regression test: `rank_cognitive_candidates_excludes_stale_repeated_pending_rooms`.
- **Result:** targeted replay was inconclusive; next fresh Group A still showed repeated
  wandering/no progress, leading to the 08:11 stop below.

### 2026-12-20 08:11 KST — Group A fresh run stop: gym switch loop + house/map wandering

- **Observed:** Fresh Group A (manifest `549a6570...23a09f`, binary `cc00b21d...99a2`) produced
  0/9 after 7 one-minute reviews. `stage_03` looped on Mauville Gym switch triggers
  (`WalkTile (0,15) <-> (4,12)`) with unchanged `STALL_DIAG`; `stage_01` returned to
  Littleroot/Oldale houses; `stage_02` wandered Petalburg/Oldale/Route 102/104 without a new
  badge, party level, or quest flag.
- **Evidence:** `pokemon-emerald-rust/reports/postmortems/20261220_0811_group_A_stage03_gym_stall_stage01_02_wander/`
  - `stage_01.log`, `stage_02.log`, `stage_03.log`, traces, saved states, snapshot, manifests.
- **Root causes found (generic):**
  1. **Runtime NPC object reader fell back to a noisy IWRAM coordinate scan** because
     `_read_known_npc_addresses` read the wrong SaveBlock1/objectEventTemplates address.
     Reconciliation then dropped key stationary NPCs (Wattson, Mr. Briney, etc.) from map
     objects, so SDS could not target them.
  2. **Visited dead-end rooms stayed in JEV `GOTO_MAP` options** even without fresh pending
     objects/frontier, so recovery kept sending stages back into known houses.
  3. **The learned indoor policy overrode concrete SDS goals** and ignored them, causing local
     oscillation in the gym (and indoor rooms generally) instead of following SDS A* paths.
- **Fixes applied:**
  - `pokemon_env/memory_reader.py`: read all map `ObjectEventTemplate` slots from
    `gSaveBlock1Ptr + SAVE_BLOCK_1_OFFSETS["objectEventTemplates"] + 4` (64 slots, no distance
    filter, hide-flag filtering, trainer_type read).
  - `utils/mapping/porymap_json_builder.py`: fallback `local_id = index + 1` when map JSON has no
    explicit local_id, matching runtime ObjectEventTemplate localId.
  - `pokemon-emerald-rust/crates/pp-app/src/world_nav.rs`: exclude visited dead-end rooms (no unvisited
    neighbor, no fresh pending objects, no unfinished arena, no open frontier) from cognitive
    `GOTO_MAP` candidates; regression test
    `rank_cognitive_candidates_excludes_visited_dead_end_rooms`.
  - `pokemon-emerald-rust/crates/pp-app/src/pilot.rs`: only allow `model_indoor_policy` local override
    when SDS has no active goal (`goal_opt.is_none()`); SDS owns goal-directed indoor movement.
- **Validation so far:**
  - `cargo test -p pp-app` debug: 150/150 passed.
  - `/mcp/get_map_data` in Mauville Gym now returns all 7 objects including Wattson at (5,2).
  - Targeted stage_03 replay from saved stuck state after fixes: **PASS badges=3 steps=401
    wall=66.5s wd=0**.
- **Status:** release tests/build/refreeze/Group A restart pending.

## Stage-by-stage improvement notes

### stage_01
- Previous blocked symptom: early house ping-pong and later house recovery loop; after Route 103
  it attempted Oldale west border once, then COG_PLAN selected houses/Route 103 again.
- Fixes affecting stage_01: object-template reader (full NPC list), dead-end room pruning,
  indoor-policy goal gate, stale pending-room exclusion.
- Next: fresh Group A rerun; verify it crosses Oldale -> Route 102 -> Petalburg -> Rustboro and
  gains first badge.

### stage_02
- Previous blocked symptom: Rustboro/Devon Corp 2F-3F warp ping-pong (fixed: arrival warp tile
  temporary obstacle). New fresh run wandered Petalburg/Oldale/Route 102/104/Mr. Briney's house
  without dialog/progress; likely missing key NPC objects and house GOTO_MAP pollution.
- Fixes affecting stage_02: shared object-template reader, dead-end room pruning, indoor-policy
  goal gate.
- Next: fresh Group A rerun; verify route to Dewford/2nd badge.

### stage_03
- Fixed Mauville Gym `goal=None` (trainer-as-service-counter false positive + gym trigger tiles).
- Earlier targeted replay: PASS badges=3 steps=266 wall=62.2s watchdog=0.
- Fresh run blocked on gym switch loop due to missing Wattson object + indoor policy override.
- After 08:11 fixes, targeted replay from saved stuck state: PASS badges=3 steps=401 wall=66.5s
  watchdog=0.
- Next: fresh Group A rerun.

### stage_04-stage_09
- Not yet run on the current fixed set; start in order after Group A passes:
  Group B (`stage_04,05,06`) then Group C (`stage_07,08,09`).
