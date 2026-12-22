"""Development-only Fly warp from the lab exit to Route 101.

Uses the same RAM warp-injection technique as generate_stage_checkpoints.py.
Never used by the clean runtime.
"""
from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tools" / "scout"))

import generate_stage_checkpoints as G  # noqa: E402
from pokemon_env.emulator import EmeraldEmulator  # noqa: E402

LAB_STATE = ROOT / "pokemon-emerald-rust" / "reports" / "manual" / "stage01_lab" / "lab_exit_door.state"
OUT_STATE = ROOT / "pokemon-emerald-rust" / "reports" / "manual" / "stage01_lab" / "route101_fly.state"


def main() -> int:
    emu = EmeraldEmulator(str(G.ROM_PATH), headless=True)
    emu.initialize()
    _, warp_addr = G.build_gym_door_anchor(emu)
    print(f"warp_addr=0x{warp_addr:08X}", flush=True)
    emu.load_state(str(LAB_STATE))
    emu.core.add_keys(emu.KEY_MAP["down"])
    injected = False
    for frame in range(90):
        emu.core.run_frame()
        if frame == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        if (emu.read_u8(warp_addr), emu.read_u8(warp_addr + 1)) == (0x00, 0x09):
            G.write_u8(emu, warp_addr, 0x00)
            G.write_u8(emu, warp_addr + 1, 0x10)  # Route101, TownsAndRoutes[16]
            G.write_u8(emu, warp_addr + 2, 0x00)
            G.write_i16(emu, warp_addr + 4, -1)
            G.write_i16(emu, warp_addr + 6, -1)
            injected = True
    if not injected:
        raise RuntimeError("lab exit warp did not fire")
    for _ in range(12):
        emu.tick(20)
    loc = str(emu.memory_reader.read_location())
    print("location", loc, flush=True)
    emu.save_state(str(OUT_STATE))
    emu.load_state(str(OUT_STATE))
    print("reloaded", emu.memory_reader.read_location(), emu.memory_reader.read_coordinates(), flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
