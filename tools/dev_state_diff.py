"""Development-only: diff save-block flags/vars between two genuine states."""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from pokemon_env.emulator import EmeraldEmulator  # noqa: E402
from pokemon_env.emerald_utils import ADDRESSES  # noqa: E402

ROM_PATH = ROOT / "Emerald-GBAdvance" / "rom.gba"


def snapshot(emu: EmeraldEmulator) -> tuple[bytes, bytes]:
    mr = emu.memory_reader
    sb1 = mr._read_u32(ADDRESSES["gSaveBlock1Ptr"])
    flags = bytes(emu.read_memory(sb1 + 0x1270, 0x120))
    variables = bytes(emu.read_memory(sb1 + 0x139C, 0x200))
    return flags, variables


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("before")
    ap.add_argument("after")
    args = ap.parse_args()

    emu = EmeraldEmulator(str(ROM_PATH), headless=True)
    emu.initialize()
    emu.load_state(args.before)
    emu.tick(2)
    f0, v0 = snapshot(emu)
    emu.load_state(args.after)
    emu.tick(2)
    f1, v1 = snapshot(emu)

    print("FLAG_DIFFS")
    for i, (a, b) in enumerate(zip(f0, f1)):
        if a != b:
            for bit in range(8):
                if ((a >> bit) & 1) != ((b >> bit) & 1):
                    print(f"flag_id=0x{i * 8 + bit:04X} before={(a >> bit) & 1} after={(b >> bit) & 1}")
    print("VAR_DIFFS")
    for i in range(0, len(v0), 2):
        a = int.from_bytes(v0[i : i + 2], "little")
        b = int.from_bytes(v1[i : i + 2], "little")
        if a != b:
            print(f"var_id=0x{0x4000 + i // 2:04X} before={a} after={b}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())