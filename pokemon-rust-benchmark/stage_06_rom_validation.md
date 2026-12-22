# Stage 06 — ROM validation + boot check

- Status: **completed**
- Timestamp: `2026-12-22T22:40:19+09:00`
- Repo: `C:\Users\HP\Documents\GitHub\continual-harness`
- Outcome: clean US/EU DMG ROM validated, IPS patch applied and archived, patched
  CGB ROM found incompatible with the existing DMG savestate; clean DMG ROM
  restored at `PokemonRed-GBC/pokered.gbc` and the Red server booted successfully.

## 1. Supplied clean ROM validation

The user supplied `Pokemon Red.gb` at the repo root. It is byte-identical to
`Pokemon - Red Version (USA, Europe).gb`:

| Check | Value |
| --- | --- |
| Size | 1,048,576 bytes (1 MiB) |
| Header title | `POKEMON RED` |
| Header checksum | computed `0x91e6` == stored `0x91e6` |
| Cartridge type | `0x13` (MBC3+RAM+BATTERY) |
| CGB flag | `0x00` (DMG mode) |
| SHA-256 | `5ca7ba01642a3b27b0cc0b5349b52792795b62d3ed977e98a09390659af96b7b` |
| SHA-1 | `ea9bcae617fdf159b045185467ae58b2e4a48b9a` |

This is the expected clean US/EU Pokemon Red ROM.

## 2. IPS patch result

Command:

```powershell
.venv\Scripts\python.exe tools\apply_red_ips.py --rom "Pokemon - Red Version (USA, Europe).gb"
```

- Source archive: `Pokemon Red GBC.zip` — contains **only** `pokered.ips` + README
  (not a ROM). `pokered.ips` has 3958 IPS records.
- Output: `PokemonRed-GBC/pokered.gbc` (now preserved as
  `PokemonRed-GBC/pokered_gbc_patched.gbc`):

| Check | Value |
| --- | --- |
| CGB flag | `0xC0` (CGB + DMG compatible, CGB mode) |
| Header checksum | `0x4f99` (valid) |
| SHA-256 | `cc1a058eca2d367039510989765925c0f02ce263b46a9dcea5a44cf233c0f1e8` |
| SHA-1 | `da3cdf9f0b9c3f54fe826cb01385f319bae43023` |

## 3. CGB-state mismatch

Booting the Red server with the patched (CGB) ROM failed:

```text
Failed to initialize emulator: Failed to initialize PyBoy: Loading state which *is not* CGB-mode, but PyBoy *is* in CGB mode!
```

Cause: `pokemon_red_env/red_emulator.py` auto-loads the savestate sitting next
to the ROM (`PokemonRed-GBC/pokered.gbc.state`, a DMG savestate). The patched
ROM is CGB (`0xC0`) while the state is DMG, so PyBoy refuses to load it.

## 4. Resolution

- Kept the patched CGB ROM at `PokemonRed-GBC/pokered_gbc_patched.gbc`.
- Copied the **clean DMG ROM** to `PokemonRed-GBC/pokered.gbc`
  (SHA-256 `5ca7ba01642a3b27b0cc0b5349b52792795b62d3ed977e98a09390659af96b7b`),
  matching the DMG savestates (`pokered.gbc.state`, split states) so they load.
- Boot check then passed:
  - `GET /health` -> HTTP 200
  - `GET /state` -> location `RedsHouse2f`, pos `(3, 6)`, party `0`,
    `is_in_battle: false`

## 5. Logs and file handling

- Boot server logs: `pokemon-rust-benchmark/stage_06_boot_server.log` (empty
  stdout) and `stage_06_boot_server.err.log` (startup warnings only).
- `pokemon-rust-benchmark/stage_06_live_benchmark.log`: 0 bytes, from an earlier
  interrupted benchmark attempt.
- `PokemonRed-GBC/pokered.gbc` and `pokered_gbc_patched.gbc` are gitignored.
- User ROM/zip files (`Pokemon Red GBC.zip`, `Pokemon Red.gb`,
  `Pokemon - Red Version (USA, Europe).gb`, `Pokemon - Red Version (UE)[!].zip`,
  `Pokemon - Red Version (UE)[!]/`) were not modified and are not git-added.

## 6. Next step

With the clean DMG ROM booting, the live Red benchmark attempt moved to
Stage 07 (`stage_07_live_benchmark.md`).
