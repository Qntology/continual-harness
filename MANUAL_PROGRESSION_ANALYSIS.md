# Manual Progression Analysis

Last updated: 2026-12-20

## Purpose

Use development-only manual/Fly play to understand actual game progression before changing SDS,
JEV, neural policies, or runtime gates. Manual control evidence is **not** final validation evidence.

Manual and harness logs are separated:

- Manual: `pokemon-emerald-rust/reports/manual/<session>/`
- Harness: `pokemon-emerald-rust/reports/parallel/stage_XX_trace.jsonl`
- Review decisions: `pokemon-emerald-rust/reports/parallel/manual_reviews.jsonl`

Every manual record has `control_mode=manual`. Final 50x validation must restart all servers and
load clean checkpoints so manual state cannot leak into the run.

## Tool

```powershell
python tools/manual_play_session.py --port 8001 --session stage01_north_exit --buttons UP,LEFT,A
```

The tool records, for every button:

- request and `/mcp/press_buttons` response
- `/recent_actions` execution confirmation
- before/after RAM state: map, position, money, badges, party, HP/PP/status, inventory, dialog,
  battle, progress flags
- before/after screenshots and UI-head top-3 predictions
- bottom-box geometry and `strong_visual_dialog`
- map warps, static objects, runtime objects, Porymap ASCII
- outcome classification and improvement hints

Outputs per session:

- `actions.jsonl`: one synchronized record per button
- `states.jsonl`: full RAM/UI/map summaries
- `frames/`: before/after screenshots
- `improvement_notes.jsonl`: machine-readable improvement hypotheses
- `session.md`: human-readable timeline and next steps
- `session.json`: session metadata and counters

## Confirmed Findings

### 1. Input delivery is real

`/mcp/press_buttons` returns success, `/recent_actions` shows `completed=true`, and RAM positions
change. Repeated buttons are still useful as a delivery test, but they are not a valid policy.

### 2. Mays House 1F has a real local-navigation trap

Manual path from `(10,8)`:

- Moving left reaches `(4,8)` and then blocks.
- Moving down at `(4,8)` also blocks.
- Going up to `y7`, left to `x2`, then down twice exits to Littleroot at `(14,9)`.

This shows the exit is reachable, but the agent's wall/object/warp goal oscillation does not find
the same path reliably.

### 3. Littleroot north exit has a visual dialog/lock without RAM text

At `(10,1)` and `(11,1)`:

- UI head predicts `dialog_wait_spinner` with high score (about 0.95-0.98).
- RAM `dialog_text` is empty and `in_battle=false`.
- Movement is locked while the visual dialog state is present.
- B can change the lock/position state, but repeated A/B is not a reliable policy.

This is a distinct problem from a simple wall collision and must be modeled separately.

### 4. Clock and Route 101 progression are distinct

`/milestones` shows `CLOCK_SET` and `RIVAL_HOUSE` were already completed during the automated
run before manual play began. Manual play then used the development-only Fly warp to reach Route
101, triggered the Birch/Zigzagoon rescue sequence, won the battle, and obtained a level-5
Torchic. The starter and battle were recorded in `stage01_route101` manual session logs.

The north exit still presents a visual dialog after the starter is obtained (OCR observed
`Om, um, um:`). Therefore the earlier `It's dangerous if you don't have your own POKeMON` message
is not the whole story. The remaining gate must be checked against lab/Birch/rival/Pokedex
progression, not assumed to be a simple starter check.

### 5. Authentic Stage 00 completion is now checkpointed

The clean `00_init` route is no longer blocked at the north exit. A development-only,
button-only headless run completed the authentic early-game sequence:

- naming/intro/moving van → player house clock → May's house rival event
- north-exit twin event → Route 101 Birch rescue → Torchic
- Oldale → Route 103 rival defeat → Birch Lab Pokédex
- Mom's Running Shoes → Route 102 access

Evidence:

- `pokemon-emerald-rust/reports/manual/stage00_manual_clean/stage00_completion.json`
- `pokemon-emerald-rust/reports/manual/stage00_manual_clean/checkpoints/route102_entry.state`
- `tools/dev_state_diff.py` confirms `VAR_LITTLEROOT_TOWN_STATE` (`0x4050`) `3 -> 4`
  and flags `0x0112`/`0x08C0` set for Running Shoes.

This chain used save-state resumes and real button inputs only. It did not use Fly,
RAM writes, or injected warps, but it is still **development evidence**, not a
final validation clear. It gives Stage 01 a known-good progression reference and
checkpoint set for reproducing automation failures.

## Open Hypotheses

1. **Post-clock empty-party sweep policy:** `party_size == 0` enabled wall sweep even after
   `CLOCK_SET`, and JEV could select `SWEEP_ROOM`. This is now being changed so post-clock
   empty-party recovery prefers frontier/story progression instead of sweeping houses.
2. **Visual dialog semantics:** the north-exit dialog is a real script/sign state with no RAM
   dialog text. Determine the correct dismiss/advance action from synchronized UI/RAM evidence
   rather than A/B spam.
3. **Lab/Pokedex follow-up:** after the Route 101 rescue and starter, the lab/Birch/rival sequence
   still needs verification. The north-exit dialog changed after the starter, so the remaining
   gate is not a simple starter check.
4. **SDS goal arbitration:** Mays House alternates between wall, object, stairs, and exit goals.
   Compare candidate scores and JEV row boosts for the same state before changing weights.

## Required Before/After Evidence

For each proposed fix:

1. Capture the same state with RAM, screenshot, UI prediction, map objects, SDS goal, JEV option,
   and neural action.
2. State a falsifiable hypothesis and the expected side effects on other stages.
3. Apply the smallest generic change; no stage-specific coordinates or map branches.
4. Add regression tests for the affected layer and cross-stage tests for battle/dialog/shop/heal.
5. Re-run the manual scenario, then clean 50x validation with a new frozen manifest.

## Push Policy

Do not push per edit. Push only when a validation group succeeds, as requested.
