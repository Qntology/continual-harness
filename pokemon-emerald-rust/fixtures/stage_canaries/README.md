# Stage canary fixtures (POKE-G7)

Static, offline router parity gate (`pp-bench --suite stage-canary`). It runs in
about a second and never touches the emulator or a save state, so it cannot
change official clear counts or the frozen model set.

## Files

- `manifest.json` — `stage-canary-manifest/1`, lists the nine required stage
  files.
- `stage_01.json` .. `stage_09.json` — `stage-canary/1`, each holds one or more
  fixtures. Stage tags are legal here (offline data); the runtime router stays
  domain-neutral.

## Fixture schema

```json
{
  "id": "s03_t3_indoor_puzzle",
  "expected_topology": "T3_cross_testimony",
  "expected_row_mask": [true, true, true, true, true, true],
  "signals": {"indoor": true, "puzzle_or_switch": true},
  "evidence": "short postmortem / design reference"
}
```

`signals` are the `NavSituationSignals` fields (missing = false). The suite
calls `pp_types::situation_router::route_nav_situation` — the same function the
runtime calls — and fails when either the topology name or the SDS row mask
differs from the golden value.

## Metrics and pass rule

| metric | threshold |
|---|---|
| `topology_route_flip_count` | `== 0` |
| `row_mask_flip_count` | `== 0` |
| `required_stages_missing` | `== 0` |
| `bad_canary_files` | `== 0` |
| `fixtures_total` | at least 3 per required stage |

An intended change (for example a margin delta recorded in a postmortem) must
update the golden vector in the same change and cite the postmortem id.

This gate covers the router only. `ui_proto_flip_count`,
`sds_top1_goal_flip_count`, `jev_yes_no_flip_count` and
`indoor_abstain_regression_count` still need recorded replay fixtures before a
Track R freeze (contract section 4.4).

## Run

```
cd pokemon-emerald-rust
cargo run -p pp-bench -- --suite stage-canary --output reports/parity/stage_canary_report.json
```
