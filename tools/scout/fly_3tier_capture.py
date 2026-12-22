"""Live GBA Fly-Mode Tour Across Stages 00-09 for Full 3-Tier Audit.

Empirically verifies Emerald US (BPEE) warp-destination RAM injection on live mGBA,
warps cleanly from a real in-memory Mart-door state to 16 representative Stage 00-09 maps
(dark caves, gyms 1-8, surf route, Sky Pillar, Victory Road, Elite 4), captures real
168x112 RGB frames + pixel stats + RAM telemetry, and NEVER fakes unsupported warps.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from pokemon_env.emulator import EmeraldEmulator, ffi, lib  # noqa: E402
from pokemon_env.enums import MapLocation  # noqa: E402

OUT_DIR = ROOT / "pokemon-emerald-rust" / "knowledge"
FRAMES_DIR = OUT_DIR / "fly_audit_frames"
ROM_PATH = ROOT / "Emerald-GBAdvance" / "rom.gba"
SPLITS_DIR = ROOT / "Emerald-GBAdvance" / "splits"

TARGETS = [
    ("01_brendans_house_2f", "01", int(MapLocation.LITTLEROOT_TOWN_BRENDANS_HOUSE_2F), "LITTLEROOT_TOWN_BRENDANS_HOUSE_2F", None, "Stage 01 Bedroom / Wall Clock"),
    ("02_petalburg_woods",   "01", 0x180B, "PETALBURG_WOODS", (18, 30), "Stage 01 Multi-exit grass dungeon"),
    ("03_rustboro_gym",      "01", int(MapLocation.RUSTBORO_CITY_GYM), "RUSTBORO_CITY_GYM", None, "Stage 01 Gym 1 (Rock)"),
    ("04_dewford_gym",       "02", int(MapLocation.DEWFORD_TOWN_GYM), "DEWFORD_TOWN_GYM", None, "Stage 02 Gym 2 Dark fog/radius"),
    ("05_granite_cave_b1f",  "02", 0x1808, "GRANITE_CAVE_B1F", None, "Stage 02 Dark Cave (Flash required, Group 24)"),
    ("06_slateport_harbor",  "03", int(MapLocation.SLATEPORT_CITY_HARBOR), "SLATEPORT_CITY_HARBOR", None, "Stage 03 Ferry / Stern Dock"),
    ("07_mauville_gym",      "03", int(MapLocation.MAUVILLE_CITY_GYM), "MAUVILLE_CITY_GYM", None, "Stage 03 Gym 3 Electric switches"),
    ("08_lavaridge_gym_1f",  "04", int(MapLocation.LAVARIDGE_TOWN_GYM_1F), "LAVARIDGE_TOWN_GYM_1F", None, "Stage 04 Gym 4 Sand pit warps"),
    ("09_petalburg_gym",     "05", int(MapLocation.PETALBURG_CITY_GYM), "PETALBURG_CITY_GYM", None, "Stage 05 Gym 5 2-door puzzle"),
    ("10_fortree_gym",       "06", int(MapLocation.FORTREE_CITY_GYM), "FORTREE_CITY_GYM", None, "Stage 06 Gym 6 Rotating bar puzzle"),
    ("11_mossdeep_gym",      "07", int(MapLocation.MOSSDEEP_CITY_GYM), "MOSSDEEP_CITY_GYM", None, "Stage 07 Gym 7 Warp + 2v2 battle"),
    ("12_route_124",         "08", int(MapLocation.ROUTE_124), "ROUTE_124", (20, 40), "Stage 08 Ocean Surf + Dive tiles"),
    ("13_sootopolis_gym_1f", "08", int(MapLocation.SOOTOPOLIS_CITY_GYM_1F), "SOOTOPOLIS_CITY_GYM_1F", None, "Stage 08 Gym 8 Cracked ice puzzle"),
    ("14_sky_pillar_3f",     "08", 0x1851, "SKY_PILLAR_3F", None, "Stage 08 Sky Pillar cracked bike floor (Group 24)"),
    ("15_victory_road_b1f",  "09", 0x182C, "VICTORY_ROAD_B1F", None, "Stage 09 Dark Cave + Flash + Strength/RockSmash (Group 24)"),
    ("16_sidneys_room",      "09", int(MapLocation.EVER_GRANDE_CITY_SIDNEYS_ROOM), "EVER_GRANDE_CITY_SIDNEYS_ROOM", None, "Stage 09 Elite Four Gauntlet Room 1"),
]


def frame_stats(rgb: np.ndarray) -> dict:
    im = Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR)
    arr = np.asarray(im, dtype=np.float32) / 255.0
    luma = 0.299 * arr[:, :, 0] + 0.587 * arr[:, :, 1] + 0.114 * arr[:, :, 2]
    bot = luma[int(112 * 0.72):, :]
    top = luma[:int(112 * 0.30), :]
    white_bot = float(np.mean(
        (arr[int(112 * 0.72):, :, 0] > 0.82)
        & (arr[int(112 * 0.72):, :, 1] > 0.82)
        & (arr[int(112 * 0.72):, :, 2] > 0.82)
    ))
    return {
        "mean_luma": round(float(luma.mean()), 4),
        "top_luma": round(float(top.mean()), 4),
        "bot_luma": round(float(bot.mean()), 4),
        "bot_white_ratio": round(white_bot, 4),
        "dark_frac": round(float(np.mean(luma < 0.12)), 4),
        "rgb_mean": [round(float(arr[:, :, c].mean()), 4) for c in range(3)],
    }


def write_u8(emu: EmeraldEmulator, address: int, val: int) -> None:
    region_id = address >> lib.BASE_OFFSET
    mem_core = emu.core.memory.u8._core
    size = ffi.new("size_t *")
    ptr = ffi.cast("uint8_t *", mem_core.getMemoryBlock(mem_core, region_id, size))
    mask = int(size[0]) - 1
    ptr[address & mask] = val & 0xFF
    emu._invalidate_mem_cache()


def write_i16(emu: EmeraldEmulator, address: int, val: int) -> None:
    b = int(val).to_bytes(2, byteorder="little", signed=True)
    write_u8(emu, address, b[0])
    write_u8(emu, address + 1, b[1])


def walk_to(emu: EmeraldEmulator, tx: int, ty: int, max_steps: int = 80) -> bool:
    for _ in range(max_steps):
        xy = emu.memory_reader.read_coordinates()
        if not xy:
            return False
        x, y = xy
        if (x, y) == (tx, ty):
            return True
        dx, dy = tx - x, ty - y
        btn = ("right" if dx > 0 else "left") if abs(dx) >= abs(dy) else ("down" if dy > 0 else "up")
        emu.press_buttons([btn], hold_frames=10, release_frames=8)
        nxy = emu.memory_reader.read_coordinates()
        if nxy == xy:
            alt = ("down" if dy > 0 else "up") if btn in ("left", "right") else ("right" if dx > 0 else "left")
            if alt == btn:
                alt = "left"
            emu.press_buttons([alt], hold_frames=10, release_frames=8)
    return emu.memory_reader.read_coordinates() == (tx, ty)


def build_mart_door_state(emu: EmeraldEmulator) -> bytes:
    """From 06_road (18,59), step into Rustboro Mart (16,45) and return raw emulator state on exit mat."""
    emu.load_state(str(SPLITS_DIR / "06_road" / "06_road.state"))
    emu.tick(15)
    walk_to(emu, 16, 46, 60)
    emu.press_buttons(["up"], hold_frames=10, release_frames=90)
    for _ in range(4):
        loc = str(emu.memory_reader.read_location())
        rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
        if "MART" in loc.upper() and frame_stats(rgb)["mean_luma"] >= 0.15:
            break
        emu.tick(20)
    print(f"[PROBE] Mart door state ready: loc={emu.memory_reader.read_location()} coords={emu.memory_reader.read_coordinates()}")
    raw = emu.save_state()
    assert raw is not None, "Failed to capture in-memory mart door state"
    return raw


def find_warp_destination_addr(emu: EmeraldEmulator, mart_state: bytes) -> dict:
    """Scan 0x020322C0..0x02032340 when exiting Rustboro Mart (down) toward Rustboro City (0x00, 0x03)."""
    emu.load_state(state_bytes=mart_state)
    base = 0x020322C0
    before = bytes(emu.read_memory(base, 0x80))
    print(f"[PROBE] before exit 0x020322DC..FC={bytes(emu.read_memory(0x020322DC, 32)).hex()}")

    emu.core.add_keys(emu.KEY_MAP["down"])
    candidates = []
    seen_cands = set()
    for f in range(45):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        cur = bytes(emu.read_memory(base, 0x80))
        if cur != before:
            for off in range(len(cur) - 2):
                # Transition to Rustboro City (bank=0x00, num=0x03)
                if cur[off] == 0x00 and cur[off + 1] == 0x03 and (before[off], before[off + 1]) != (0x00, 0x03):
                    addr = base + off
                    if addr not in seen_cands:
                        seen_cands.add(addr)
                        candidates.append((f, addr, cur[off:off+8].hex()))
            before = cur

    print(f"[PROBE] candidates transitioning to (0x00, 0x03): {[(f, hex(a), h) for f, a, h in candidates]}")

    # Prioritize 0x020322DC, 0x020322E4, 0x020322EC, plus any scanned candidates
    test_order = []
    for a in [0x020322DC, 0x020322EC, 0x020322E4] + [a for _, a, _ in candidates]:
        if a not in test_order:
            test_order.append(a)

    for cand in test_order:
        emu.load_state(state_bytes=mart_state)
        emu.core.add_keys(emu.KEY_MAP["down"])
        redirected = False
        for f in range(70):
            emu.core.run_frame()
            if f == 8:
                emu.core.clear_keys(emu.KEY_MAP["down"])
            b, m = emu.read_u8(cand), emu.read_u8(cand + 1)
            if (b, m) == (0x00, 0x03):
                if not redirected:
                    print(f"[PROBE] testing cand=0x{cand:08X} at frame {f} -> RUSTBORO_CITY_GYM (0x0B, 0x03)")
                    redirected = True
                write_u8(emu, cand, 0x0B)
                write_u8(emu, cand + 1, 0x03)
                write_u8(emu, cand + 2, 0x00)
                write_i16(emu, cand + 4, -1)
                write_i16(emu, cand + 6, -1)
        emu.tick(90)
        test_loc = str(emu.memory_reader.read_location())
        test_xy = emu.memory_reader.read_coordinates()
        print(f"[PROBE] cand=0x{cand:08X} -> loc={test_loc} coords={test_xy}")
        if "GYM" in test_loc.upper():
            return {
                "warp_dest_addr": cand,
                "probe_redirect_ok": True,
                "probe_loc": test_loc,
                "probe_coords": list(test_xy) if test_xy else None,
                "candidates": [(f, hex(a), h) for f, a, h in candidates],
            }

    return {
        "warp_dest_addr": None,
        "probe_redirect_ok": False,
        "candidates": [(f, hex(a), h) for f, a, h in candidates],
    }


def _try_warp(emu: EmeraldEmulator, mart_state: bytes, warp_addr: int, bank: int, num: int, warp_id: int, x: int, y: int) -> tuple[bool, int, int, int, int]:
    emu.load_state(state_bytes=mart_state)
    emu.core.add_keys(emu.KEY_MAP["down"])
    injected = False
    for f in range(85):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        b, m = emu.read_u8(warp_addr), emu.read_u8(warp_addr + 1)
        if (b, m) == (0x00, 0x03):
            write_u8(emu, warp_addr, bank)
            write_u8(emu, warp_addr + 1, num)
            write_u8(emu, warp_addr + 2, warp_id & 0xFF)
            write_i16(emu, warp_addr + 4, x)
            write_i16(emu, warp_addr + 6, y)
            injected = True
    emu.tick(95)
    cur_bank = emu.read_u8(0x020322E4)
    cur_num = emu.read_u8(0x020322E5)
    sb1_ptr = emu.read_u32(0x03005D8C)
    sb1_bank = emu.read_u8(sb1_ptr + 4) if sb1_ptr else -1
    sb1_num = emu.read_u8(sb1_ptr + 5) if sb1_ptr else -1
    arrived = injected and (((cur_bank, cur_num) == (bank, num)) or ((sb1_bank, sb1_num) == (bank, num)))
    return arrived, cur_bank, cur_num, sb1_bank, sb1_num


def fly_warp_and_capture(emu: EmeraldEmulator, mart_state: bytes, warp_addr: int, idx_tag: str, stage: str, map_id: int, expected_name: str, fallback_xy, notes: str) -> dict:
    bank = (map_id >> 8) & 0xFF
    num = map_id & 0xFF

    attempts = [((0x00, -1, -1) if fallback_xy is None else (0xFF, fallback_xy[0], fallback_xy[1]))]
    if fallback_xy is not None:
        attempts.append((0x00, -1, -1))

    arrived = False
    cur_bank = cur_num = sb1_bank = sb1_num = -1
    for warp_id, wx, wy in attempts:
        arrived, cur_bank, cur_num, sb1_bank, sb1_num = _try_warp(emu, mart_state, warp_addr, bank, num, warp_id, wx, wy)
        if arrived:
            break

    rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
    stats = frame_stats(rgb)
    # Only wait a bit longer for non-dark fades if black screen right on transition edge
    if arrived and stats["mean_luma"] < 0.03:
        for _ in range(3):
            emu.tick(30)
            rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
            stats = frame_stats(rgb)
            if stats["mean_luma"] >= 0.03:
                break

    loc_now = str(emu.memory_reader.read_location())
    coords_now = emu.memory_reader.read_coordinates()
    objs = []
    try:
        st = emu.memory_reader.get_comprehensive_state()
        objs = st.get("map", {}).get("objects", []) if isinstance(st, dict) else []
        in_battle = bool(st.get("game", {}).get("in_battle", False))
    except Exception:
        in_battle = bool(emu.memory_reader.is_in_battle())

    status = "CAPTURED" if arrived else "FLY_WARP_UNSUPPORTED"
    png_path = FRAMES_DIR / f"{idx_tag}.png"
    Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR).save(png_path)
    png_rel = f"fly_audit_frames/{idx_tag}.png"

    rec = {
        "tag": idx_tag,
        "stage": stage,
        "target": expected_name,
        "target_hex": f"0x{map_id:04X}",
        "notes": notes,
        "status": status,
        "png": png_rel,
        "location": loc_now,
        "ram_bank_num": [cur_bank, cur_num],
        "sb1_bank_num": [sb1_bank, sb1_num],
        "coords": list(coords_now) if coords_now else None,
        "in_battle": in_battle,
        "objects_count": len(objs) if isinstance(objs, list) else 0,
        "pixel_stats": stats,
        "capture_guard_would_block": bool(stats["mean_luma"] < 0.03),
    }
    print(f"[FLY {status:21s}] {idx_tag:22s} target={expected_name:32s} got={loc_now:26s} luma={stats['mean_luma']:.4f} dark={stats['dark_frac']:.3f} guard_block={rec['capture_guard_would_block']}")
    return rec


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    FRAMES_DIR.mkdir(parents=True, exist_ok=True)

    emu = EmeraldEmulator(str(ROM_PATH), headless=True)
    emu.initialize()

    mart_state = build_mart_door_state(emu)
    probe = find_warp_destination_addr(emu, mart_state)
    warp_addr = probe.get("warp_dest_addr")
    if not warp_addr or not probe.get("probe_redirect_ok"):
        out = {"probe": probe, "captures": [], "error": "FLY_WARP_PROBE_FAILED"}
        (OUT_DIR / "09_fly_live_captures.json").write_text(json.dumps(out, indent=2), encoding="utf-8")
        emu.stop()
        print("ERROR: Fly-warp probe failed; see 09_fly_live_captures.json")
        return 2

    captures = []
    for idx_tag, stage, map_id, expected_name, fallback_xy, notes in TARGETS:
        captures.append(fly_warp_and_capture(emu, mart_state, warp_addr, idx_tag, stage, map_id, expected_name, fallback_xy, notes))

    emu.stop()
    captured_ok = sum(1 for c in captures if c["status"] == "CAPTURED")
    out = {
        "probe": probe,
        "captured_count": captured_ok,
        "total_targets": len(captures),
        "captures": captures,
    }
    (OUT_DIR / "09_fly_live_captures.json").write_text(json.dumps(out, indent=2), encoding="utf-8")
    print(f"FLY CAPTURE COMPLETE: {captured_ok}/{len(captures)} -> pokemon-emerald-rust/knowledge/09_fly_live_captures.json")
    return 0 if captured_ok > 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
