"""Development-only: verify the authentic Stage 00 checkpoint chain loads."""
from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from pokemon_env.emulator import EmeraldEmulator  # noqa: E402
from pokemon_env.emerald_utils import ADDRESSES  # noqa: E402

ROM_PATH = ROOT / "Emerald-GBAdvance" / "rom.gba"
BASE = ROOT / "pokemon-emerald-rust" / "reports" / "manual" / "stage00_manual_clean" / "checkpoints"
OUT = ROOT / "pokemon-emerald-rust" / "reports" / "manual" / "stage00_manual_clean" / "checkpoint_verification.json"


def read_var(emu: EmeraldEmulator, var_id: int) -> int:
    sb1 = emu.memory_reader._read_u32(ADDRESSES["gSaveBlock1Ptr"])
    addr = sb1 + 0x139C + 2 * (var_id - 0x4000)
    return int.from_bytes(bytes(emu.read_memory(addr, 2)), "little")


def main() -> int:
    emu = EmeraldEmulator(str(ROM_PATH), headless=True)
    emu.initialize()
    rows = []
    for path in sorted(BASE.glob("*.state")):
        emu.load_state(str(path))
        emu.tick(2)
        emu._cached_state_time = 0.0
        emu._cached_state = None
        st = emu.get_comprehensive_state()
        player = st.get("player") or {}
        game = st.get("game") or {}
        progress = game.get("progress_context") or {}
        rows.append(
            {
                "state": path.name,
                "location": player.get("location"),
                "position": player.get("position"),
                "party": [
                    {
                        "species": p.get("species_name"),
                        "level": p.get("level"),
                        "hp": p.get("current_hp"),
                        "max_hp": p.get("max_hp"),
                    }
                    for p in (player.get("party") or [])
                ],
                "badges": game.get("badges"),
                "has_pokedex": progress.get("has_pokedex"),
                "littleroot_town_state": read_var(emu, 0x4050),
                "littleroot_intro_state": read_var(emu, 0x4092),
                "clock_set": read_var(emu, 0x4092) >= 6,
            }
        )
        print(rows[-1], flush=True)
    OUT.write_text(json.dumps({"schema": "checkpoint-verification/1", "states": rows}, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"wrote {OUT}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())