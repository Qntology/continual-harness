# Headless Progression Acceleration

Last updated: 2026-12-20

## Purpose

Development play was slow because the 50x server was driven through HTTP with
fixed per-button sleeps and frequent full state/PNG capture. This document
records the acceleration work that removes those bottlenecks **without**
weakening final validation.

## Non-negotiable evidence boundary

| Activity | Development/progression | Final clear evidence |
|---|---|---|
| Read RAM (map, coordinates, party, badges, story vars) | Allowed | Allowed |
| Load genuine save-states | Allowed | Protocol-approved starts only |
| Real button inputs through the emulator | Allowed | Required |
| Fly, RAM warp, coordinate/story/party injection | Development-only, tagged `fly_derived`/`synthetic` | Forbidden |
| Stage-specific runtime branches or hardcoded routes | Development scripts may use explicit routes | Forbidden in runtime |
| Watchdog-off 50x groups `01~03 / 04~06 / 07~09` | Not required for development | Required |
| 1-minute multi-layer manual reviews | Optional during development | Required |

Fly/RAM-written states must never be mixed into authentic checkpoint chains.

## Implemented acceleration

### `tools/dev_fast_play.py`

- Runs `EmeraldEmulator` directly in the WSL `/opt/pokevenv` Python environment.
- Loads a genuine `.state` file and executes real button inputs with no HTTP,
  no fixed sleeps, and no per-action screenshot/state dump.
- Uses RAM reads only for logging and control flow:
  - `--auto` resolves battles and script locks with normal button presses.
  - Event-driven waits use `is_in_battle`, the field-control lock, location,
    coordinates, party HP/level, and badges.
- Writes compact JSONL action evidence and optional final screenshot/state.
- Never writes RAM, injects warps, changes story flags, heals the party, or
  otherwise fabricates progress.
- Supports `--goto x,y` for BFS over the current map's collision window, with
  waypoint re-planning, turn-in-place compensation, and warp settling.
- Defaults to `--hold 4 --release 12 --settle-frames 2`, which moves one tile
  per logical direction press on the overworld; menu/battle timing remains
  independently tunable via `--hold`, `--release`, and `--settle-frames`.

Example (WSL):

```bash
cd /mnt/c/Users/lp/Documents/GitHub/continual-harness
/opt/pokevenv/bin/python tools/dev_fast_play.py \
  --state pokemon-emerald-rust/reports/manual/stage00_manual_clean/checkpoints/route103_entry.state \
  --buttons "UP,UP,UP,A" \
  --auto --out-dir pokemon-emerald-rust/reports/manual/stage00_fast \
  --name route103_probe \
  --save-state pokemon-emerald-rust/reports/manual/stage00_fast/route103_probe.state \
  --screenshot
```

## Acceleration backlog

### Execution

1. Direct in-process emulator (implemented in `dev_fast_play.py`).
2. Long-lived emulator process for many state/action batches.
3. Frameskip/turbo action bursts with lossless frame restoration for captures.
4. Local/WSL-temp state and log writes; copy only milestones into the repo.
5. Parallel emulators for independent scenarios and model A/B tests.

### Input and control flow

1. Battle auto-resolution using normal FIGHT/move/party inputs.
2. Script-lock dialog advancement with event-driven termination.
3. Reusable naming, Yes/No, PC, mart, heal, and menu macros.
4. Event-driven waits instead of fixed sleeps.
5. No-op/loop detection from RAM deltas and frame hashes.

### Navigation

1. BFS/A* over Porymap/raw-tile collision data.
2. Runtime NPC/object/warp/ledge costs and re-planning on map changes.
3. Goal-directed movement (`rival`, `lab door`, `Pokémon Center`) rather than
   manually counted direction keys.
4. Optional grass avoidance or intentional grinding.
5. Stall recovery: sidestep, interact, re-plan, then checkpoint restore.

### Checkpoint tree

Target authentic chain:

```text
00_init -> moving_van -> house_1f -> house_2f_entry -> clock_set
-> met_may -> twin_go_save_birch -> route101 -> lab_starter_done
-> oldale_entry -> route103_entry -> route103_rival_won
-> lab_pokedex -> running_shoes -> north_exit_clear
```

Each checkpoint should record map, coordinates, badges, party, story vars,
authenticity (`authentic`, `fly_derived`, or `synthetic`), and the input range
that produced it. Failed attempts restore the latest checkpoint instead of
replaying the intro.

### Evidence and review

1. RAM-delta logs by default; full state/PNG only at milestones or failures.
2. Frame hashes for change detection and loop clustering.
3. Automatic milestone detection and weighted stage progress.
4. Automatic draft entries for `manual_reviews.jsonl` during final validation.
5. Replay the exact pre-failure state and input suffix to reproduce bugs.

### Model/distillation acceleration

1. Collect failure frames and source-disjoint real examples from fast runs.
2. Keep synthetic scenes, real frames, Fly trajectories, and teacher caches
   separate.
3. Use DirectML for supported UI-head training; keep rejected candidates rolled
   back.
4. Re-distill students only when teacher/data/objective changes.
5. Stop all training before final validation; freeze and hash the model set.

## Current authentic progress

- Clean manual session: `pokemon-emerald-rust/reports/manual/stage00_manual_clean/`.
- Headless accelerated session: `pokemon-emerald-rust/reports/manual/stage00_fast/`.
- Completion record: `pokemon-emerald-rust/reports/manual/stage00_manual_clean/stage00_completion.json`.
- Checkpoint load verification:
  `pokemon-emerald-rust/reports/manual/stage00_manual_clean/checkpoint_verification.json`
  (generated by `tools/verify_checkpoint_chain.py`; confirms Pokédex and
  `littleroot_town_state=4` on the Running Shoes/Route 102 checkpoints).
- Authentic checkpoint chain now reaches:
  - Route 103 rival defeated (`route103_rival_won.state`).
  - Pokédex received (`lab_pokedex.state`, `has_pokedex=true`, 5 Poké Balls).
  - Running Shoes received (`running_shoes.state`).
  - Route 102 access after the Oldale west gate (`route102_entry.state`).
- Running Shoes evidence: `tools/dev_state_diff.py` shows flags `0x0112` and
  `0x08C0` set and `VAR_LITTLEROOT_TOWN_STATE` (`0x4050`) changing `3 -> 4`,
  matching `LittlerootTown_EventScript_SetReceivedRunningShoes`.
- Final development state: Torchic Lv8, 23/25 HP, no badges, Pokédex and Running
  Shoes obtained, at Route 102 `(49,11)`.
- Official stage clear counts remain all zero; this is development evidence,
  not a validation clear.

### Measured acceleration

Direct WSL emulator batches completed in roughly 0.03-3.7 seconds per command,
including Route 103 traversal, wild/rival battles, Oldale healing, lab return,
Running Shoes, and Route 102 entry. The previous HTTP manual loop spent
0.35-0.8 seconds per button plus full state/PNG capture and manual inspection.
The speedup comes from removing HTTP/sleeps, using event-driven waits, and
resuming from authentic checkpoints; RAM was not written and Fly was not used.

Tool hardening added after the first fast runs:

- Turn-in-place compensation: a direction pressed while facing another
  direction rotates first, so the tool presses once more when the tile did not
  change.
- Warp settle: map transitions wait 120 frames before the next input.
- Auto-battle and auto-dialog use normal buttons only and never restore party
  HP/PP through RAM.
- `tools/dev_state_diff.py` compares save-block flags/vars between genuine
  states to verify story progression.

## Next execution order

1. Preserve the authentic Stage 00 checkpoint chain and completion evidence.
2. Fix/verify the residual `visual_dialog_cleared` false-positive in
   `tools/manual_play_session.py` (now handled with bottom-box persistence).
3. Use the Stage 00 chain to reproduce the Stage 01 automation failure from
   `00_init` and apply generic runtime fixes.
4. Format, run debug/release/`pp-model` tests, rebuild, record hashes, and
   refreeze `frozen_model_set.json` (done: debug 143/143, release 143/143,
   pp-model 20/20).
5. Fix the Mauville Gym visual-only dialog loop found by the first clean Group
   A review: a gym barrier produced `dialog_wait_spinner=0.987` with
   `bottom_white_frac=0.808` and no RAM text. `advance_or_escape_dialog` now
   receives raw RAM `has_dl` for escape decisions, visual-only dialogs get a
   sidestep target after the grace period, and goal-less white-box states can
   use sidestep/corridor escape.
6. Fix the Stage 01 post-clock wall-sweep loop found by the next review:
   `VAR_LITTLEROOT_INTRO_STATE` (`0x4092`) was already 7 while the server
   milestone `CLOCK_SET` was absent, so `caps.clock_set` stayed false. The
   memory reader now exposes `clock_set` (intro >= 6) through
   `progress_context`, the pilot uses it, and capability changes clear the
   active goal.
7. Fix the indoor A-only no-progress loop found in Birch Lab and Route 104
   Mr. Briney's house: `stuck` only incremented when `!is_real_ui` or the last
   action was a move, so visual-only UI plus A kept `stuck=1`. The gate now
   uses raw RAM `has_dl` (`!has_dl || last_action_was_move`), with a regression
   test. Rebuild/refreeze done: binary SHA256
   `fc698c56c0d587c1a198166f5b88c654d1a061ce31811dc489be95e2e6032a05`,
   manifest `3d542034cb8dc085fe483ab32cf63b2e8b49b1b5d0c025e47540d56787160068`.
8. Fix the post-clock 1F/2F warp ping-pong: house decorations kept
   `pending_object_maps` attractive after the clock was set. For empty-party
   post-clock play, SDS now ignores pending-object distance and macro urgency,
   so the player follows story/frontier progression instead of repeatedly
   going upstairs.
9. Fix the remaining indoor A-only loop at Route 104 Mr. Briney's house:
   visual UI flicker reset `stuck` through `ui_streak` transitions. A separate
   `stationary_turns` counter now increments on same-tile/no-RAM-text frames
   and drives dialog/goal-less sidestep and corridor escape, independent of UI
   flicker.
10. Fix the lab Yes/No loop: the safe-No default can repeat forever on
    progression-required prompts (`DeclineSeeingRival` loops). After six
    stationary turns on a visual Yes/No prompt, the policy escalates to Yes;
    one-shot optional prompts still default to No. Rebuild/refreeze done:
    binary SHA256
    `941146f6b85f4305ab4c1e7117750cc281b3152627069c157c89fe5fec129d8e`,
    manifest `a68c5d160591fbd9cf6444f2ade2085918bad61d3212c51a7fe72b48a93c53e8`.
11. Restart clean 50x Group A and resume 1-minute multi-layer reviews
    (running on ports 8001-8003 with watchdog disabled). Early live evidence:
    Stage 01 reaches Oldale with a starter and `clock_set=true` in
    `progress_context`; Stage 03 passes the former Mauville Gym barrier loop.
    A Stage 03 clear recorded at 01:51:16 was invalidated by the subsequent
    runtime fixes; all clear counts were reset to zero.
12. Avoid native per-stage JEV hangs: stage processes stopped emitting actions
    while their HTTP servers stayed healthy. Group A now runs with
    `--shared-jev on`, one `jev-serve` process on port 8765 (health 200), and
    stage-side HTTP timeout/fallback instead of three native Vulkan JEV
    contexts.
13. Fix the remaining hidden-UI/overworld unstick loop in the Route 111
    interior: those branches still used `self.stuck`, which UI flicker resets.
    They now use `stationary_turns` for cadence and direction rotation.
    Rebuild/refreeze done: binary SHA256
    `4627323e3dba359db17f33671686c904e9bed3d37ac5a59e5561fb114a2daa8f`,
    manifest `732a928fb5ae183881c7acd6cc51f2d13b5a1c8959cb05be624f485ebeabd83b`.
14. Monitoring cadence: blocking waits, status snapshots, and official
    multi-layer `manual_reviews.jsonl` entries all use one unified 60-second
    (1-minute) cadence. Current shared-JEV run: Stage
    01 reached Oldale with Treecko Lv6, Stage 02 reached Rusturf Tunnel with
    Combusken Lv22, and Stage 03 reached Rusturf Tunnel with
    Combusken Lv31/Marshtomp Lv28; no native JEV hangs observed.
15. Fix the transition-settle no-action loop: weak visual-only bottom-box
    dialog evidence could return before the normal dialog escape path, leaving
    Stage 01/02 alive but actionless for 17-20 minutes. The transition,
    intra-map jump, and battle-exit settle guards now defer only for battle or
    RAM-backed dialog.
16. Fix directional warp approaches: Oldale Pokemon Center 2F's stair warp
    rejects the direct south approach but accepts a side approach. Non-border
    warp edges now try alternate walkable neighbors with turn-aware one-tile
    movement (Emerald turn-in-place) before marking the edge blocked. A saved
    PC2F development probe reached 1F at step 36.
17. Fix warp-reentry ping-pong: Stage 01 alternated Brendan House 1F/2F every
    step because the arrival warp stayed the top candidate. Entry/arrival edges
    are now suppressed for 12 steps after a map transition, then become
    available again if the room has no other exit. A probe from the affected
    period progressed Littleroot -> Route 101 -> Oldale -> Route 103 without
    house ping-pong. Rebuild/refreeze: binary SHA256
    `6c944765d8228dc2ba9ddf9dbef8f614c793736a0c6e7957f2141891e94af13d`,
    manifest `54f98f52e90ff8fa57e0639023196b569bedf0ddc2afd909c4fa3502172d38df`.
    Official clear counts were reset because final validation must use one
    frozen binary/model set.
18. Standardize failure postmortems in `HEADLESS_FAILURE_POSTMORTEM.md`:
    preserve state/traces/screenshots, classify the failing layer, reproduce
    with development-only tools, make one general fix, run regression tests
    and targeted replay, then refreeze/restart clean 50x validation. Repeated
    signatures are linked in `pokemon-emerald-rust/reports/postmortems/` and the model
    improvement ledger.
19. Current frozen validation set (2026-12-20): binary SHA256
    `70cb8cbd45db2fe8fd265b33aae4c2da73eb16df11cb87f153104aa6509c85d4`,
    manifest SHA256
    `8aa939b249c896920a0dd33e87266b109cbe929790b4e2e43f3691e81c8f06b4`.
    Stage 03 has a fresh valid clear (`badges=3`, `steps=2159`,
    `vision_watchdog_triggers=0`). The earlier Stage 01/02 run stopped at
    05:33 with no active runner; its logs, traces, report, manifest, and
    baseline were preserved under
    `pokemon-emerald-rust/reports/postmortems/20261220_0533_group_A_interrupted/`.
20. Group A was relaunched at 06:03:13 KST with the same frozen set, 50x
    turbo, shared JEV, watchdog disabled, and no runtime/model changes. Status
    waits and official multi-layer reviews now share the same 60-second
    (1-minute) cadence. At the 06:09 snapshot Stage 01 was on Route 103 (step 1981),
    Stage 02 on Route 104 with the Stone Badge (step 1202), and Stage 03 in
    Mauville Gym with two badges (step 1949). Continue A -> B -> C group order.
6. Report official stage clear percentages only after valid group runs.

## Resume and execution runbook (existing tools only)

This runbook records the previous working method. Do not create a new helper script or a new
review format. Use the existing runner/snapshot tools and short inline `python -c` commands.
Do not run subagents. Run groups in A -> B -> C order; the three workers inside a group are
required by the validation protocol.

### 1. Recover the previous context

Read the current Markdown evidence first, then use Git and the OpenCode session database only
as read-only history:

```powershell
git log --oneline -12
git show --stat --oneline HEAD
git reflog -20
```

List recent OpenCode sessions without opening the database for writes:

```powershell
python -c "import sqlite3,datetime; conn=sqlite3.connect('file:C:/Users/lp/.local/share/opencode/opencode.db?mode=ro', uri=True); cur=conn.execute('SELECT id,title,directory,time_created,time_updated FROM session_v2 ORDER BY time_updated DESC LIMIT 20');
for r in cur:
 print(r[0], datetime.datetime.fromtimestamp(r[3]/1000).isoformat(), datetime.datetime.fromtimestamp(r[4]/1000).isoformat(), r[2], '|', r[1])"
```

Recover the previous shell/tool method from `session_part` (replace the session ID):

```powershell
$env:PYTHONIOENCODING='utf-8'
python -c "import sqlite3,json; conn=sqlite3.connect('file:C:/Users/lp/.local/share/opencode/opencode.db?mode=ro', uri=True); sid='ses_d7474b25affeLufZFm3pmo5O6N'; rows=conn.execute('SELECT data FROM session_part WHERE session_id=? ORDER BY time_created',(sid,));
for (data,) in rows:
 try: d=json.loads(data)
 except Exception: continue
 if d.get('type')=='tool' and d.get('name')=='shell':
  cmd=(d.get('state',{}).get('input',{}) or {}).get('command','')
  if 'manual_review' in cmd: print('---'); print(cmd)"
```

Never edit `opencode.db`. The previous session established that reviews were appended with
inline `python -c` commands, not a persistent helper script.

### 2. Verify the frozen set before launch

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath 'pokemon-emerald-rust\target\release\raon-pokepilot.exe','pokemon-emerald-rust\reports\parallel\frozen_model_set.json'
python -c "import json,hashlib,pathlib; root=pathlib.Path('.'); m=json.loads((root/'pokemon-emerald-rust/reports/parallel/frozen_model_set.json').read_text(encoding='utf-8')); bad=[]
for name,meta in m['artifacts'].items():
 p=root/name; h=hashlib.sha256(p.read_bytes()).hexdigest() if p.exists() else 'MISSING'
 if h!=meta['sha256']: bad.append((name,meta['sha256'],h))
print('artifact_count',len(m['artifacts'])); print('mismatches',bad); raise SystemExit(bool(bad))"
```

Do not launch if an artifact mismatches, a model is training, or another runner owns the ports.

### 3. Launch one group with the existing runner

The protocol command is `python -u tools/run_parallel_stages.py ...`. For a long-lived detached
Windows process that survives the shell tool's foreground timeout, use PowerShell
`Start-Process` with the same arguments (example: Group A):

```powershell
$ts = Get-Date -Format 'yyyyMMdd_HHmmss'
$out = "pokemon-emerald-rust\reports\parallel\group_A_resume_$ts.out.log"
$err = "pokemon-emerald-rust\reports\parallel\group_A_resume_$ts.err.log"
$argList = @('-u','tools/run_parallel_stages.py','--mode','stages','--stages','stage_01,stage_02,stage_03','--workers','3','--base-port','8001','--max-iters','5000','--exclude-cleared','0','--shared-jev','on','--jev-port','8765','--watchdog-seconds','0')
$p = Start-Process -FilePath (Get-Command python).Source -ArgumentList $argList -WorkingDirectory (Get-Location).Path -WindowStyle Hidden -RedirectStandardOutput $out -RedirectStandardError $err -PassThru
$p | Select-Object Id, ProcessName, StartTime
```

Use the documented port/JEV pairs for B (`8011-8013`, `8766`) and C (`8021-8023`, `8767`).

### 4. Unified one-minute status check and review

Use only the existing snapshot tool. PowerShell `>` writes UTF-16LE, so read the snapshot with
`encoding='utf-16'`:

```powershell
Start-Sleep -Seconds 60
Get-Date -Format 'yyyy-MM-dd HH:mm:ss'
python tools/manual_review_snapshot.py --stages stage_01,stage_02,stage_03 > pokemon-emerald-rust/reports/parallel/review_snapshot_latest.json
python -c "import json; d=json.load(open('pokemon-emerald-rust/reports/parallel/review_snapshot_latest.json',encoding='utf-16')); [print(k, (v.get('state') or {}).get('location'), (v.get('state') or {}).get('position'), 'step', (v.get('state') or {}).get('step_number'), 'actions', v.get('action_count'), 'badges', (v.get('state') or {}).get('badges'), 'battle', (v.get('state') or {}).get('in_battle')) for k,v in d.items()]"
Get-Content pokemon-emerald-rust/reports/parallel/group_A_resume_*.out.log -Tail 10
```

Every check (once per minute), append one record to `manual_reviews.jsonl` with an inline
command. Keep the schema in `MANUAL_REVIEW_PROTOCOL.md`; include process, RAM, map/position,
party/HP/PP, items, money, badges, battle/dialog, recent actions, `STALL_DIAG`/`COG_PLAN`,
cross-stage comparison, and the continue/stop decision:

```powershell
python -c "import json,datetime,pathlib; p=pathlib.Path('pokemon-emerald-rust/reports/parallel/manual_reviews.jsonl'); rec={'ts':datetime.datetime.now().astimezone().isoformat(),'group':'A','model_manifest_sha256':'8aa939b249c896920a0dd33e87266b109cbe929790b4e2e43f3691e81c8f06b4','binary_sha256':'70cb8cbd45db2fe8fd265b33aae4c2da73eb16df11cb87f153104aa6509c85d4','stages':{},'cross_stage':{'shared_signature':'none','affected_stages':[],'suspected_layer':'none','evidence':['review_snapshot_latest.json']},'notes':'Fill stages from the snapshot and record continue/stop evidence.'}
with p.open('a',encoding='utf-8') as f: f.write(json.dumps(rec,ensure_ascii=False)+'\n')"
```

For a real review, populate `stages` from `review_snapshot_latest.json` and the current logs;
the empty object above is only the append skeleton, not a completed review.

### 5. Stop/fix rules (mandatory escalation)

- **3-strike rule:** after 3 consecutive 1-minute reviews with no *strict meaningful progress*
  for a stage, the next review record MUST be `decision=stop`; no further `continue` reviews are
  allowed. Strict meaningful progress excludes step-count increases, revisiting known houses/maps,
  and same-tile movement (see `MANUAL_REVIEW_PROTOCOL.md` section 2.1).
- **Immediate triggers:** same map pair round-tripped >= 3 times, same tile/local loop for 2
  consecutive reviews, repeated `goal=None`/`STALL_DIAG` without recovery, report `passed=false`,
  trace/action age > 90 seconds, or shared failure signature in 2+ stages. A fixed position during
  a real battle/RAM-backed dialog is not a stall.
- On a trigger: write the review with evidence, save state (`/save_state`), copy logs/traces/
  report/snapshot/frozen manifest into `pokemon-emerald-rust/reports/postmortems/<timestamp>_<stage>_<sig>/`,
  then stop the affected stage process(es). Stop the whole group when the signature is shared or
  a runtime fix is required.
- Stop a specific Windows stage process with `Stop-Process -Id <stage-pid>`; verify the runner log
  and the remaining stage PIDs. Do not kill the whole group for a proven one-stage non-runtime
  issue.
- If runtime code changes, all existing clear evidence is invalid: reset counts, run the test
  matrix, rebuild release, refreeze, and restart the affected groups. Do not change code in the
  middle of a validation group; stop the group first. Losing an old clear to fix a bottleneck is
  expected and must not delay the stop.
- A previously valid clear remains evidence only when its report, trace, binary hash, and manifest
  hash are preserved and match the frozen set.
- The runner's automatic watchdog remains disabled; the mandatory manual review stop above is
  what prevents repeated no-progress reviews.

## Progress percentage reporting (required)

Every 1-minute status update, manual review record, and final report must show progress as an
explicit percentage. Use two clearly separated numbers; never present targeted bug-fix replays
as official progress.

### Official stage-clear progress (primary)

```text
official_clear_pct = verified_clear_stages / 9 * 100
```

- `verified_clear_stages` counts only stages with a fresh post-reset `stage_XX.json` from the
  current frozen manifest, normal start checkpoint, 50x group run, `passed=true`, and
  `vision_watchdog_triggers=0`.
- Report as `공식 클리어 진행도: N/9 (P%)`, rounded to one decimal. Never round 8/9 up to 100%;
  use 88.9%.
- After any runtime/binary/model change, reset the count and report `0/9 (0.0%)` until the new
  frozen run produces fresh reports.
- Targeted replays from development states are labeled `targeted (non-official)` and are never
  added to `official_clear_pct`.

### Current-run progress (secondary, non-official)

For stages 01-08, with the stage's normal start badge count `start_badges` and target
`target_badges`:

```text
stage_run_pct = clamp((current_badges - start_badges) / (target_badges - start_badges), 0, 1) * 100
```

For stage 09, `stage_run_pct` is 100% only when `is_champion=true`, otherwise 0%. Stages that
have passed the frozen group report count as 100%; stages not started count as 0%. Report the
live average as `현재 실행 진행도: L%` (mean of the nine `stage_run_pct` values), and always show
the per-stage table:

| Stage | Start → Target | Current | Stage % | Official |
|---|---|---|---|---:|---|
| stage_01 | 0 → 1 badge | 0 | 0.0% | unverified |

Store the percentages in each `manual_reviews.jsonl` record:

```json
{
  "progress_pct": {
    "official_clear_pct": 0.0,
    "live_run_pct": 0.0,
    "stages": {"stage_01": 0.0, "stage_02": 0.0, "stage_03": 0.0}
  }
}
```

`live_run_pct` is useful for seeing movement during a run; only `official_clear_pct` is a clear
claim. When a stage is stopped or stalled, its `stage_run_pct` does not advance just because the
step counter increases. A stage whose `live_run_pct` stays flat for 3 consecutive 1-minute
reviews is a mandatory `no_progress_3` bottleneck stop (section 5). Do not keep printing the same
percentage while continuing the same stage: trigger the stop, preserve evidence, fix, refreeze,
and restart.

### Current bottleneck stop (2026-12-20 07:45 KST)

Group A (`stage_01`, `stage_02`, `stage_03`) was stopped under the new 3-strike rule after
`stage_01` and `stage_02` spent 3+ consecutive 1-minute reviews revisiting known
Littleroot/Petalburg houses with no strict meaningful progress (`stage_01` 0 badges, `stage_02`
Stone Badge only). Evidence and states are preserved in
`pokemon-emerald-rust/reports/postmortems/20261220_0745_group_A_stage01_stage02_repeat_houses/`.
Current official progress is `1/9 (11.1%)` (`stage_03` passed on the current frozen set);
`stage_01`/`stage_02` are 0% and require postmortem/fix before restarting validation.
