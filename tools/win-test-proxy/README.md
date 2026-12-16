# win-test-proxy (T0)

Thin Windows launcher for the existing WSL test setup (PRD §7A). **Execution happens in WSL;**
Windows only launches, relays logs/exit codes and shows results. It never modifies repo files.

```powershell
.\proxy.ps1 -Command doctor                                   # WSL / repo / ROM sha1 / python modules
.\proxy.ps1 -Command test -Target tests/test_emerald_states.py -PytestArgs '-k','house'
.\proxy.ps1 -Command serve -Port 8000                         # starts server in WSL, Ctrl+C cleans up
.\proxy.ps1 -Command stop  -Port 8000
```

- ROM is searched at `Emerald-GBAdvance\rom.gba`, then `rom.gba`; SHA-1 must be
  `f3ae088181bf583e55daf962a92bb46f4f1d07b7`.
- `doctor` distinguishes: WSL missing / no distro / distro not found / python / mgba / ROM errors.
- Log: `%TEMP%\win-test-proxy\proxy.log` (command, time, exit code; no environment values).
