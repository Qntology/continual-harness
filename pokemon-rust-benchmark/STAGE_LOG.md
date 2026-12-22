# Pokemon Rust benchmark — stage log

Sequential OpenCode (`subagent_opencode`) work records for the
`custom-rust` → `pokemon-emerald-rust` rename, the `pokemon-red-rust` copy,
and the Pokemon Red benchmark stages.

Each stage is executed by one OpenCode subagent. Stage records are written as
`stage_XX_<name>.md` (human summary) and `stage_XX_<name>.json` (machine
record) in this directory.

| Stage | Scope | Status |
| --- | --- | --- |
| 01 | Rename `custom-rust` → `pokemon-emerald-rust`, fix references | completed |
| 02 | Copy `pokemon-emerald-rust` → `pokemon-red-rust`, paths/CLI/game title | completed |
| 03 | Red knowledge, milestones, state/map parsing | completed |
| 04 | Red harness loop + `red-splits` benchmark runner | completed |
| 05 | Build, unit/mock tests, live Red benchmark + records | completed (live blocked: ROM missing) |
| 06 | ROM validation + boot check with the supplied clean ROM | completed |
| 07 | Live Red benchmark attempts + RedPilot fixes | completed (live not completed: 00_init partial, queue timeout at OaksLab dialog) |
| 08 | Turbo server, world planner, live Red pass | completed (live 11/11; see stage_08_live_pass.md) |
