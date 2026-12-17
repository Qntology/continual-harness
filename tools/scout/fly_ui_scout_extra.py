"""Extra Live Fly-Mode UI Scout: capture real Poké Mart, Nurse Yes/No, PC, and Wild Battle screens."""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from pokemon_env.emulator import EmeraldEmulator  # noqa: E402
from tools.scout.fly_ui_scout import FRAMES_DIR, OUT_DIR, ROM_PATH, SPLITS_DIR, frame_stats, press  # noqa: E402


def snap_extra(emu: EmeraldEmulator, tag: str, exp: str, note: str) -> dict:
    im = emu.get_screenshot()
    rgb = np.asarray(im.convert("RGB"), dtype=np.uint8)
    Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR).save(FRAMES_DIR / f"{tag}.png")
    xy = emu.memory_reader.read_coordinates()
    loc = emu.memory_reader.read_location()
    in_b = emu.memory_reader.is_in_battle()
    return {
        "tag": tag, "expected_vision_family": exp, "png": f"ui_frames/{tag}.png", "notes": note,
        "telemetry": {"location": str(loc), "coords": {"x": xy[0], "y": xy[1]} if xy else {}, "in_battle": bool(in_b)},
        "pixel_stats": frame_stats(rgb),
    }


def walk_to(emu: EmeraldEmulator, tx: int, ty: int, max_steps: int = 80) -> bool:
    for _ in range(max_steps):
        xy = emu.memory_reader.read_coordinates()
        if not xy:
            return False
        x, y = xy
        if (x, y) == (tx, ty):
            return True
        # Try primary axis first, alternate if stuck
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


def main() -> int:
    emu = EmeraldEmulator(str(ROM_PATH), headless=True)
    emu.initialize()
    extra = []

    # 1. From 06_road (Rustboro City) -> Walk into Rustboro Mart (16,45) & Rustboro Pokemon Center (16,38)
    emu.load_state(str(SPLITS_DIR / "06_road" / "06_road.state"))
    emu.tick(15)
    print("06_road start:", emu.memory_reader.read_location(), emu.memory_reader.read_coordinates())

    # Enter Rustboro Pokemon Center at (16, 38)
    if walk_to(emu, 16, 39, 90):
        emu.press_buttons(["up"], hold_frames=10, release_frames=90)
        print("After center warp:", emu.memory_reader.read_location(), emu.memory_reader.read_coordinates())
        if "CENTER" in str(emu.memory_reader.read_location()).upper():
            # Nurse is at (7, 2); walk to (7, 4) and face up + A
            walk_to(emu, 7, 4, 30)
            press(emu, ["up"], hold=6, wait=15)
            press(emu, ["a", "a", "a"], hold=8, wait=35)
            extra.append(snap_extra(emu, "25_nurse_yes_no_dialog", "dialog_yes_no", "Pokemon Center Nurse Joy Yes/No heal prompt"))
            press(emu, ["b", "b", "b"], hold=8, wait=30)
            # PC is at (11, 3); walk to (11, 4) and face up + A
            walk_to(emu, 11, 4, 30)
            press(emu, ["up"], hold=6, wait=15)
            press(emu, ["a"], hold=8, wait=40)
            press(emu, ["a"], hold=8, wait=45)
            extra.append(snap_extra(emu, "26_pc_storage_menu", "pc_menu", "Pokemon Center PC menu overlay"))
            press(emu, ["b", "b", "b"], hold=8, wait=30)

    # Reload 06_road -> Enter Rustboro Mart at (16, 45)
    emu.load_state(str(SPLITS_DIR / "06_road" / "06_road.state"))
    emu.tick(15)
    if walk_to(emu, 16, 46, 90):
        emu.press_buttons(["up"], hold_frames=10, release_frames=90)
        print("After mart warp:", emu.memory_reader.read_location(), emu.memory_reader.read_coordinates())
        if "MART" in str(emu.memory_reader.read_location()).upper():
            # Mart clerk is at (1, 3); stand at (3, 3) facing left + A
            walk_to(emu, 3, 3, 30)
            press(emu, ["left"], hold=6, wait=15)
            press(emu, ["a"], hold=8, wait=35)
            press(emu, ["a"], hold=8, wait=35)
            extra.append(snap_extra(emu, "27_mart_welcome_buy_sell", "shop_modal_4depth", "Poke Mart Depth-1 BUY/SELL/QUIT menu"))
            press(emu, ["a"], hold=8, wait=55)
            extra.append(snap_extra(emu, "28_mart_item_list", "shop_modal_4depth", "Poke Mart Depth-2 item catalog list"))
            press(emu, ["a"], hold=8, wait=40)
            extra.append(snap_extra(emu, "29_mart_qty_spinbox", "shop_modal_4depth", "Poke Mart Depth-3 quantity spinbox (trap if spamming A!)"))
            press(emu, ["b", "b", "b", "b"], hold=8, wait=30)

    # 2. From 04_rival (Littleroot) -> Walk to (10, 0) -> Route 101 tall grass -> Real Wild Battle!
    emu.load_state(str(SPLITS_DIR / "04_rival" / "04_rival.state"))
    emu.tick(15)
    print("04_rival start:", emu.memory_reader.read_location(), emu.memory_reader.read_coordinates())
    walk_to(emu, 10, 1, 60)
    entered = False
    for step_i in range(120):
        b = "up" if step_i < 12 else (["left", "right", "up", "down"][step_i % 4])
        emu.press_buttons([b], hold_frames=10, release_frames=10)
        if emu.memory_reader.is_in_battle():
            entered = True
            break
    print("Wild battle entered:", entered, "loc:", emu.memory_reader.read_location(), emu.memory_reader.read_coordinates())
    if entered:
        emu.tick(180)
        for _ in range(12):
            press(emu, ["a"], hold=6, wait=30)
        extra.append(snap_extra(emu, "19_battle_wild_root", "battle_root", "Real Wild Battle 2x2 FIGHT/BAG/POKEMON/RUN box"))
        press(emu, ["a"], hold=8, wait=35)
        extra.append(snap_extra(emu, "20_battle_move_select", "battle_move_select", "Real Battle 4-move selection menu"))
        press(emu, ["b"], hold=8, wait=30)
        press(emu, ["right"], hold=8, wait=25)
        press(emu, ["a"], hold=8, wait=85)
        extra.append(snap_extra(emu, "21_battle_bag_menu", "battle_bag_heal", "Real In-Battle Bag screen"))
        press(emu, ["b"], hold=8, wait=75)
        press(emu, ["down", "left"], hold=8, wait=25)
        press(emu, ["a"], hold=8, wait=85)
        extra.append(snap_extra(emu, "22_battle_party_switch", "battle_party_switch", "Real In-Battle Party Switch screen"))

    emu.stop()

    jpath = OUT_DIR / "06_ui_states_fly_scout.json"
    data = json.loads(jpath.read_text(encoding="utf-8"))
    existing = {r["tag"]: r for r in data["captured_live_frames"]}
    for r in extra:
        existing[r["tag"]] = r
    data["captured_live_frames"] = sorted(existing.values(), key=lambda x: x["tag"])
    jpath.write_text(json.dumps(data, indent=2), encoding="utf-8")
    print(f"Merged {len(extra)} extra live frames -> total {len(data['captured_live_frames'])}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
