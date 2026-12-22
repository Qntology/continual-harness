"""Collect live GBA 16x16 tile dataset + battle/gym UI screenshots (WSL / mGBA offline supervision only).

Outputs:
- `pokemon-emerald-rust/shards/tile_vision_dataset.npz`:
    - `tiles_u8`: uint8 `[N, 135, 8, 8, 3]` (2x2 box-averaged 16x16 tiles across the 15x9 Emerald camera grid)
    - `labels`: int8 `[N, 135]` in {-1 (ignore), 0..9} where:
        0='.' walkable, 1='#' solid wall/obstacle, 2='~' tall grass, 3='W' water,
        4='D' door/warp/stairs/mat/ladder, 5='N' NPC/trainer/item/rock/tree,
        6='↓' jump south, 7='←' jump west, 8='→' jump east,
        9='*' special puzzle tile (thin/cracked ice, gym switch, slide)
    - `map_ids`: int32 `[N]` (for leak-free map/frame splitting)
    - `map_names`: S64 array (ASCII unique map keys)
- Also saves `55_battle_move_anim.png` & `56_battle_exp_gain.png` in `pokemon-emerald-rust/knowledge/ui_frames/`.
"""
from __future__ import annotations

import json
import sys
from pathlib import Path
from typing import Any

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tools" / "scout"))

from pokemon_env.emulator import EmeraldEmulator  # noqa: E402
from pokemon_env.enums import MetatileBehavior  # noqa: E402
from utils.mapping.porymap_json_builder import build_json_map  # noqa: E402
from utils.mapping.porymap_state import ROM_TO_PORYMAP_MAP, _get_pokeemerald_root  # noqa: E402
import generate_stage_checkpoints as G  # noqa: E402

OUT_NPZ = ROOT / "pokemon-emerald-rust" / "shards" / "tile_vision_dataset.npz"
UI_DIR = ROOT / "pokemon-emerald-rust" / "knowledge" / "ui_frames"
MAPS_DIR = ROOT / "pokemon_env" / "porymap" / "data" / "maps"

TILE_CHARS = (".", "#", "~", "W", "D", "N", "↓", "←", "→", "*")
CLS_IDX = {ch: i for i, ch in enumerate(TILE_CHARS)}

DOOR_BEHAVIORS = (
    "ANIMATED_DOOR",
    "NON_ANIMATED_DOOR",
    "SOUTH_ARROW_WARP",
    "NORTH_ARROW_WARP",
    "EAST_ARROW_WARP",
    "WEST_ARROW_WARP",
    "UP_ESCALATOR",
    "DOWN_ESCALATOR",
    "LADDER",
    "MOSSDEEP_GYM_WARP",
    "LAVARIDGE_GYM_1F_WARP",
    "LAVARIDGE_GYM_B1F_WARP",
    "AQUA_HIDEOUT_WARP",
    "WARP",
    "WATER_DOOR",
    "WATER_SOUTH_ARROW_WARP",
    "DEEP_SOUTH_WARP",
    "PETALBURG_GYM_DOOR",
)
PUZZLE_BEHAVIORS = ("THIN_ICE", "CRACKED_ICE", "ICE", "SLIDE_", "TRICK_HOUSE")


def canon(raw: str) -> str:
    up = raw.strip().upper()
    if up.startswith("MAP_"):
        up = up[4:]
    k = "".join(c for c in up if c.isascii() and c.isalnum())
    return k[:-3] if k.endswith("ALT") else k


def build_pory_index() -> dict[str, str]:
    idx: dict[str, str] = {}
    if MAPS_DIR.is_dir():
        for mp in MAPS_DIR.glob("*/map.json"):
            folder = mp.parent.name
            idx[canon(folder)] = folder
    return idx


def build_map_groups_index() -> dict[tuple[int, int], str]:
    mg_path = MAPS_DIR / "map_groups.json"
    out: dict[tuple[int, int], str] = {}
    if mg_path.exists():
        g = json.loads(mg_path.read_text(encoding="utf-8"))
        for bi, gn in enumerate(g.get("group_order") or []):
            for mi, nm in enumerate(g.get(gn) or []):
                out[(bi, mi)] = nm
    return out


PORY_FOLDERS = build_pory_index()
MAP_GROUPS_BY_ID = build_map_groups_index()
PORY_CACHE: dict[str, dict[str, Any] | None] = {}
PORY_ROOT = _get_pokeemerald_root()


def load_pory_bundle(loc_name: str) -> dict[str, Any] | None:
    key = loc_name.strip().upper()
    if key in PORY_CACHE:
        return PORY_CACHE[key]
    pory_name = ROM_TO_PORYMAP_MAP.get(key)
    if not pory_name:
        ck = canon(key)
        pory_name = PORY_FOLDERS.get(ck)
        if not pory_name and ck.endswith("MAP"):
            pory_name = PORY_FOLDERS.get(ck[:-3])
    if not pory_name or PORY_ROOT is None:
        PORY_CACHE[key] = None
        return None
    mj_path = MAPS_DIR / pory_name / "map.json"
    if not mj_path.exists():
        PORY_CACHE[key] = None
        return None
    try:
        meta_json = json.loads(mj_path.read_text(encoding="utf-8"))
        jm = build_json_map(pory_name, PORY_ROOT, include_grid=True, include_ascii=False)
    except Exception:
        PORY_CACHE[key] = None
        return None
    if not jm or not jm.get("grid"):
        PORY_CACHE[key] = None
        return None
    warps = {(int(w["x"]), int(w["y"])) for w in (meta_json.get("warp_events") or []) if "x" in w and "y" in w}
    coords = set()
    if "GYM" in key:
        for c in meta_json.get("coord_events") or []:
            if c.get("type") != "weather" and "x" in c and "y" in c:
                coords.add((int(c["x"]), int(c["y"])))
    bundle = {
        "name": pory_name,
        "grid": jm["grid"],
        "raw_tiles": jm.get("raw_tiles") or [],
        "width": len(jm["grid"][0]),
        "height": len(jm["grid"]),
        "has_conns": bool(meta_json.get("connections")),
        "warps": warps,
        "coords": coords,
    }
    PORY_CACHE[key] = bundle
    return bundle


def read_live_object_positions(emu: EmeraldEmulator, px: int, py: int) -> set[tuple[int, int]]:
    """Read exact active & visible gObjectEvents from pokeemerald USA RAM (0x02037350, stride 36)."""
    import struct

    pts: set[tuple[int, int]] = set()
    for i in range(1, 16):
        ea = 0x02037350 + i * 36
        raw = bytes(emu.read_memory(ea, 36))
        flags = struct.unpack_from("<I", raw, 0)[0]
        active = (flags & 1) != 0
        invisible = ((flags >> 13) & 1) != 0
        if not active or invisible:
            continue
        cx, cy = struct.unpack_from("<hh", raw, 16)
        wx, wy = int(cx - 7), int(cy - 7)
        if (wx, wy) != (px, py) and abs(wx - px) <= 8 and abs(wy - py) <= 5:
            pts.add((wx, wy))
    return pts


def extract_8x8_tiles(rgb_240x160: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """Extract [135, 8, 8, 3] uint8 (2x2 box-averaged from 16x16 tiles at y0=8+(4+dy)*16, x0=(7+dx)*16)
    plus float32 [135] per-tile mean luma in [0, 1].
    """
    tiles = np.empty((135, 8, 8, 3), dtype=np.uint8)
    lumas = np.empty((135,), dtype=np.float32)
    idx = 0
    for dy in range(-4, 5):
        y0 = 8 + (4 + dy) * 16
        for dx in range(-7, 8):
            x0 = (7 + dx) * 16
            patch = rgb_240x160[y0 : y0 + 16, x0 : x0 + 16]
            # 2x2 integer box average with exact rounding matching Rust
            box = patch.reshape(8, 2, 8, 2, 3).astype(np.uint16).sum(axis=(1, 3))
            box_u8 = ((box + 2) >> 2).astype(np.uint8)
            tiles[idx] = box_u8
            pf = patch.astype(np.float32)
            lumas[idx] = float((0.299 * pf[..., 0] + 0.587 * pf[..., 1] + 0.114 * pf[..., 2]).mean() / 255.0)
            idx += 1
    return tiles, lumas


def behavior_name_from_raw(raw_tiles: list[Any], wx: int, wy: int) -> str:
    if 0 <= wy < len(raw_tiles) and 0 <= wx < len(raw_tiles[wy]):
        t = raw_tiles[wy][wx]
        if len(t) >= 2 and isinstance(t[1], int):
            try:
                return MetatileBehavior(t[1]).name
            except ValueError:
                return ""
    return ""


def label_frame_tiles(
    emu: EmeraldEmulator,
    st: dict[str, Any],
    bundle: dict[str, Any],
    tile_lumas: np.ndarray,
) -> np.ndarray:
    labels = np.full((135,), -1, dtype=np.int8)
    px = int(st["player"]["position"]["x"])
    py = int(st["player"]["position"]["y"])
    loc = str(st["player"]["location"]).upper()
    is_gym_puzzle = "GYM" in loc
    objs = read_live_object_positions(emu, px, py)
    meta = (st.get("map") or {}).get("metatile_info") or []
    grid = bundle["grid"]
    raw_tiles = bundle["raw_tiles"]
    w, h = bundle["width"], bundle["height"]
    warps = bundle["warps"]
    coords = bundle["coords"]
    has_conns = bundle["has_conns"]

    idx = 0
    for dy in range(-4, 5):
        for dx in range(-7, 8):
            cur = idx
            idx += 1
            if dx == 0 and dy == 0:
                continue  # center player sprite
            luma = float(tile_lumas[cur])
            if luma < 0.025:
                continue  # pitch black unlit fog / void
            wx, wy = px + dx, py + dy

            if (wx, wy) in objs:
                labels[cur] = CLS_IDX["N"]
                continue

            ram_cell = None
            if len(meta) == 15 and 0 <= 7 + dy < 15 and 0 <= 7 + dx < 15:
                ram_cell = meta[7 + dy][7 + dx]
            ram_beh = str(ram_cell.get("behavior", "NORMAL") if isinstance(ram_cell, dict) else "NORMAL")

            if 0 <= wx < w and 0 <= wy < h:
                pch = grid[wy][wx]
                pbeh = behavior_name_from_raw(raw_tiles, wx, wy)
                beh = pbeh if pbeh else ram_beh
                if (wx, wy) in warps or pch in ("D", "S") or any(k in beh for k in DOOR_BEHAVIORS):
                    if "CLOSED_SOOTOPOLIS_DOOR" in beh:
                        labels[cur] = CLS_IDX["#"]
                    else:
                        labels[cur] = CLS_IDX["D"]
                elif (wx, wy) in coords or any(k in beh for k in PUZZLE_BEHAVIORS) or any(k in ram_beh for k in PUZZLE_BEHAVIORS):
                    labels[cur] = CLS_IDX["*"]
                elif pch == "↓" or "JUMP_SOUTH" in beh:
                    labels[cur] = CLS_IDX["↓"]
                elif pch == "←" or "JUMP_WEST" in beh:
                    labels[cur] = CLS_IDX["←"]
                elif pch == "→" or "JUMP_EAST" in beh:
                    labels[cur] = CLS_IDX["→"]
                elif pch == "~" or beh in ("TALL_GRASS", "LONG_GRASS", "ASHGRASS"):
                    labels[cur] = CLS_IDX["~"]
                elif pch == "W":
                    labels[cur] = CLS_IDX["W"]
                elif pch in ("#", "C", "B", "PC") or "COUNTER" in beh:
                    # For dynamic Petalburg/Mauville gym doors/barriers: if live RAM says passable, trust dynamic opening
                    if is_gym_puzzle and isinstance(ram_cell, dict) and int(ram_cell.get("collision", 1)) == 0 and ram_cell.get("passable", False):
                        labels[cur] = CLS_IDX["."]
                    else:
                        labels[cur] = CLS_IDX["#"]
                else:
                    if is_gym_puzzle and isinstance(ram_cell, dict) and (int(ram_cell.get("collision", 0)) != 0 or not ram_cell.get("passable", True)):
                        labels[cur] = CLS_IDX["#"]
                    else:
                        labels[cur] = CLS_IDX["."]
            else:
                if has_conns and isinstance(ram_cell, dict):
                    if any(k in ram_beh for k in DOOR_BEHAVIORS) and "CLOSED_SOOTOPOLIS_DOOR" not in ram_beh:
                        labels[cur] = CLS_IDX["D"]
                    elif "JUMP_SOUTH" in ram_beh:
                        labels[cur] = CLS_IDX["↓"]
                    elif "JUMP_WEST" in ram_beh:
                        labels[cur] = CLS_IDX["←"]
                    elif "JUMP_EAST" in ram_beh:
                        labels[cur] = CLS_IDX["→"]
                    elif ram_beh in ("TALL_GRASS", "LONG_GRASS", "ASHGRASS"):
                        labels[cur] = CLS_IDX["~"]
                    elif ram_cell.get("surfable"):
                        labels[cur] = CLS_IDX["W"]
                    elif int(ram_cell.get("collision", 0)) != 0 or not ram_cell.get("passable", True):
                        labels[cur] = CLS_IDX["#"]
                    else:
                        labels[cur] = CLS_IDX["."]
                elif not has_conns:
                    labels[cur] = CLS_IDX["#"]
    return labels


def capture_missing_battle_ui(emu: EmeraldEmulator, door_state: bytes, warp_addr: int) -> None:
    """Capture authentic mid-attack animation (55) and post-KO/EXP gain dialog (56)."""
    if (UI_DIR / "55_battle_move_anim.png").exists() and (UI_DIR / "56_battle_exp_gain.png").exists():
        return
    emu.load_state(state_bytes=door_state)
    emu.core.add_keys(emu.KEY_MAP["down"])
    for f in range(85):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        if (emu.read_u8(warp_addr), emu.read_u8(warp_addr + 1)) == (0x00, 0x03):
            G.write_u8(emu, warp_addr, 0)
            G.write_u8(emu, warp_addr + 1, 31)  # Route 116
            G.write_u8(emu, warp_addr + 2, 0)
            G.write_i16(emu, warp_addr + 4, -1)
            G.write_i16(emu, warp_addr + 6, -1)
    emu.tick(90)


def warp_into_xy(
    emu: EmeraldEmulator,
    door_state: bytes,
    warp_addr: int,
    bank: int,
    num: int,
    x: int,
    y: int,
    tick_frames: int = 220,
) -> None:
    emu.load_state(state_bytes=door_state)
    emu.core.add_keys(emu.KEY_MAP["down"])
    for f in range(85):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        if (emu.read_u8(warp_addr), emu.read_u8(warp_addr + 1)) == (0x00, 0x03):
            G.write_u8(emu, warp_addr, bank)
            G.write_u8(emu, warp_addr + 1, num)
            G.write_u8(emu, warp_addr + 2, 0xFF)
            G.write_i16(emu, warp_addr + 4, x)
            G.write_i16(emu, warp_addr + 6, y)
    emu.tick(tick_frames)
    for _ in range(2):
        emu.press_buttons(["down"], hold_frames=10, release_frames=12)
    for _ in range(12):
        emu.press_buttons(["left"], hold_frames=10, release_frames=12)

    entered = False
    for step in range(250):
        d = "down" if (step // 3) % 2 == 0 else "up"
        emu.core.add_keys(emu.KEY_MAP[d])
        for _ in range(14):
            emu.core.run_frame()
            if emu.memory_reader.is_in_battle():
                entered = True
                break
        emu.core.clear_keys(emu.KEY_MAP[d])
        if entered:
            break
    if not entered:
        print("[WARN] could not trigger Route 116 wild battle for 55/56 UI frames")
        return

    # Advance until Fight/Bag/Pokemon/Run white menu appears (top-left FIGHT box, bottom-right luma >= 0.7)
    for _ in range(220):
        emu.tick(6)
        rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.float32) / 255.0
        bl = float(rgb[112:, :120].mean())
        br = float(rgb[112:, 120:].mean())
        if bl < 0.62 and br >= 0.68:
            break
        emu.press_buttons(["a"], hold_frames=3, release_frames=6)

    # Enter FIGHT -> pick EMBER (slot 3: Down + Right + A) -> capture move animation & HP drop / EXP!
    emu.press_buttons(["up", "left", "a"], hold_frames=4, release_frames=12)
    emu.tick(8)
    emu.press_buttons(["down", "right", "a"], hold_frames=4, release_frames=2)

    saved_anim = False
    saved_exp = False
    for k in range(45):
        emu.tick(6)
        if not emu.memory_reader.is_in_battle():
            break
        arr = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
        lum = float(arr.mean() / 255.0)
        if not saved_anim and k >= 6 and 0.12 < lum < 0.88:
            Image.fromarray(arr).save(UI_DIR / "55_battle_move_anim.png")
            print(f"Saved 55_battle_move_anim.png luma={lum:.3f} (k={k})")
            saved_anim = True
        elif saved_anim and not saved_exp and k >= 18 and 0.12 < lum < 0.88:
            Image.fromarray(arr).save(UI_DIR / "56_battle_exp_gain.png")
            print(f"Saved 56_battle_exp_gain.png luma={lum:.3f} (k={k})")
            saved_exp = True
            break
        if k > 20 and k % 5 == 0:
            emu.press_buttons(["a"], hold_frames=3, release_frames=4)


def next_explore_btn(
    bundle: dict[str, Any],
    start: tuple[int, int],
    seen_xy: set[tuple[str, int, int]],
    loc_key: str,
    rng: np.random.Generator,
    bumped_edges: set[tuple[int, int, int, int]],
    blocked_pts: set[tuple[int, int]] | None = None,
) -> str:
    """BFS toward the closest unvisited walkable tile in `bundle['grid']` for rich dataset coverage."""
    from collections import deque

    grid = bundle["grid"]
    w, h = bundle["width"], bundle["height"]
    warps = bundle["warps"]
    blk = blocked_pts or set()
    sx, sy = start
    if not (0 <= sx < w and 0 <= sy < h):
        return ("up", "down", "left", "right")[int(rng.integers(0, 4))]

    dirs = [(0, -1, "up"), (0, 1, "down"), (-1, 0, "left"), (1, 0, "right")]
    rng.shuffle(dirs)
    q = deque([(sx, sy, None)])
    vis = {(sx, sy)}
    while q:
        cx, cy, first_btn = q.popleft()
        if (cx, cy) != (sx, sy) and (loc_key, cx, cy) not in seen_xy and first_btn is not None:
            return first_btn
        for dx, dy, btn in dirs:
            nx, ny = cx + dx, cy + dy
            if (cx, cy, nx, ny) in bumped_edges or (nx, ny) in vis or (nx, ny) in blk:
                continue
            if not (0 <= nx < w and 0 <= ny < h):
                continue
            if (nx, ny) in warps:
                continue
            ch = grid[ny][nx]
            if ch not in (".", "~", "^", "&"):
                continue
            vis.add((nx, ny))
            q.append((nx, ny, first_btn or btn))
    return ("up", "down", "left", "right")[int(rng.integers(0, 4))]


# Verified Dewford Gym minor trainer opponent IDs (defeating each widens Flash radius 7->6->5->4->3->2->1)
DEWFORD_GYM_TRAINER_IDS = (572, 573, 179, 425, 574, 426)
DARK_REFRESH_MAP_NAMES = {"DewfordTown_Gym", "GraniteCave_B1F", "GraniteCave_1F"}


def step_one_tile(emu: EmeraldEmulator, btn: str) -> None:
    """Execute one clean GBA overworld tile step (10f input + 10f settle)."""
    for _ in range(10):
        emu.run_frame_with_buttons([btn])
    for _ in range(10):
        emu.run_frame_with_buttons([])


def collect_map_pass(
    emu: EmeraldEmulator,
    root_loc: str,
    root_bundle: dict[str, Any],
    target_n: int,
    rng: np.random.Generator,
    seen_xy: set[tuple[str, int, int]],
    all_tiles: list[np.ndarray],
    all_labels: list[np.ndarray],
    all_map_ids: list[int],
    map_id_tbl: dict[str, int],
    class_counts: np.ndarray,
    min_luma: float = 0.015,
    extra_steps_mult: int = 4,
    is_gym_map: bool = False,
) -> int:
    """Explore one loaded map state with BFS and append unique labeled frames."""
    safe_save = emu.save_state()
    assert safe_save is not None
    bumped_edges: set[tuple[int, int, int, int]] = set()
    last_edge: tuple[int, int, int, int] | None = None
    collected = 0

    for _ in range(target_n * extra_steps_mult):
        if collected >= target_n:
            break
        in_bat = emu.memory_reader.is_in_battle()
        loc_now = str(emu.memory_reader.read_location()).strip().upper()
        dlg_now = emu.memory_reader._read_u8(0x03000F2C)
        if in_bat or loc_now != root_loc or dlg_now != 0:
            if last_edge is not None and (is_gym_map or loc_now != root_loc or dlg_now != 0):
                bumped_edges.add(last_edge)
            last_edge = None
            emu.load_state(state_bytes=safe_save)
            emu.memory_reader.invalidate_map_cache()
            for _ in range(int(rng.integers(2, 9))):
                emu.run_frame_with_buttons([])
            continue

        safe_save = emu.save_state()
        assert safe_save is not None
        st = emu.get_comprehensive_state()
        rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
        fstats = G.frame_stats(rgb)
        pos_xy = (int(st["player"]["position"]["x"]), int(st["player"]["position"]["y"]))

        if fstats["mean_luma"] >= min_luma and (root_loc, pos_xy[0], pos_xy[1]) not in seen_xy:
            seen_xy.add((root_loc, pos_xy[0], pos_xy[1]))
            tiles_u8, lumas = extract_8x8_tiles(rgb)
            lbl = label_frame_tiles(emu, st, root_bundle, lumas)
            valid = lbl >= 0
            if int(valid.sum()) >= 4:
                mid = map_id_tbl.setdefault(root_bundle["name"], len(map_id_tbl))
                all_tiles.append(tiles_u8)
                all_labels.append(lbl)
                all_map_ids.append(mid)
                collected += 1
                for c in range(10):
                    class_counts[c] += int((lbl == c).sum())

        objs = read_live_object_positions(emu, pos_xy[0], pos_xy[1])
        btn = next_explore_btn(root_bundle, pos_xy, seen_xy, root_loc, rng, bumped_edges, objs)
        dx, dy = {"up": (0, -1), "down": (0, 1), "left": (-1, 0), "right": (1, 0)}[btn]
        last_edge = (pos_xy[0], pos_xy[1], pos_xy[0] + dx, pos_xy[1] + dy)
        step_one_tile(emu, btn)
        in_bat2 = emu.memory_reader.is_in_battle()
        loc_now2 = str(emu.memory_reader.read_location()).strip().upper()
        dlg_now2 = emu.memory_reader._read_u8(0x03000F2C)
        if in_bat2 or loc_now2 != root_loc or dlg_now2 != 0:
            if is_gym_map or loc_now2 != root_loc or dlg_now2 != 0:
                bumped_edges.add(last_edge)
            last_edge = None
            emu.load_state(state_bytes=safe_save)
            emu.memory_reader.invalidate_map_cache()
            for _ in range(int(rng.integers(2, 9))):
                emu.run_frame_with_buttons([])
            continue
        post_pos = emu.memory_reader.read_coordinates()
        if post_pos == pos_xy:
            bumped_edges.add(last_edge)
    return collected


def warp_into_map(
    emu: EmeraldEmulator,
    door_state: bytes,
    warp_addr: int,
    bank: int,
    num: int,
    wid: int,
    defeated_trainer_ids: tuple[int, ...] = (),
) -> None:
    emu.load_state(state_bytes=door_state)
    if defeated_trainer_ids:
        sb1 = emu.memory_reader._read_u32(G.ADDRESSES["gSaveBlock1Ptr"])
        for tid in defeated_trainer_ids:
            G.set_flag(emu, sb1, 0x500 + tid, True)
    emu.core.add_keys(emu.KEY_MAP["down"])
    for f in range(85):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        if (emu.read_u8(warp_addr), emu.read_u8(warp_addr + 1)) == (0x00, 0x03):
            G.write_u8(emu, warp_addr, bank)
            G.write_u8(emu, warp_addr + 1, num)
            G.write_u8(emu, warp_addr + 2, wid)
            G.write_i16(emu, warp_addr + 4, -1)
            G.write_i16(emu, warp_addr + 6, -1)
    emu.tick(90)


def warp_into_xy(
    emu: EmeraldEmulator,
    door_state: bytes,
    warp_addr: int,
    bank: int,
    num: int,
    x: int,
    y: int,
    tick_frames: int = 220,
) -> None:
    emu.load_state(state_bytes=door_state)
    emu.core.add_keys(emu.KEY_MAP["down"])
    for f in range(85):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        if (emu.read_u8(warp_addr), emu.read_u8(warp_addr + 1)) == (0x00, 0x03):
            G.write_u8(emu, warp_addr, bank)
            G.write_u8(emu, warp_addr + 1, num)
            G.write_u8(emu, warp_addr + 2, 0xFF)
            G.write_i16(emu, warp_addr + 4, x)
            G.write_i16(emu, warp_addr + 6, y)
    emu.tick(tick_frames)


def main() -> int:
    rng = np.random.default_rng(20261218)
    emu = EmeraldEmulator(str(ROOT / "Emerald-GBAdvance" / "rom.gba"), headless=True)
    emu.initialize()
    door_state, warp_addr = G.build_gym_door_anchor(emu)

    capture_missing_battle_ui(emu, door_state, warp_addr)

    specs: list[tuple[str, Any, int]] = [
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "04_rival" / "04_rival.state", 30),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "05_petalburg" / "05_petalburg.state", 30),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "06_road" / "06_road.state", 45),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_02_start.state", 50),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_03_start.state", 45),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_04_start.state", 40),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_05_start.state", 45),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_06_start.state", 45),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_07_start.state", 45),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_08_start.state", 45),
        ("state", ROOT / "Emerald-GBAdvance" / "splits" / "stage_09_start.state", 30),
        # Towns & Diverse Routes (including east/west ledges on Route 112/113/114/115)
        ("warp", (0, 9, 0), 30),    # Littleroot Town
        ("warp", (0, 10, 0), 30),   # Oldale Town
        ("warp", (0, 16, 0), 40),   # Route 101
        ("warp", (0, 17, 0), 40),   # Route 102
        ("warp", (0, 19, 0), 45),   # Route 104
        ("warp", (0, 11, 0), 45),   # Dewford Town (outside Dewford Hall)
        ("warp", (0, 11, 2), 45),   # Dewford Town (outside Dewford Gym (8,17))
        ("warp", (0, 11, 3), 35),   # Dewford Town (outside House 1 (17,14))
        ("warp", (0, 21, 0), 35),   # Route 106 (outside Granite Cave)
        ("warp", (0, 25, 0), 40),   # Route 110
        ("warp", (0, 27, 0), 55),   # Route 112 (38 east ledges!)
        ("warp", (0, 28, 0), 55),   # Route 113 (east/west ledges + ash grass)
        ("warp", (0, 29, 0), 55),   # Route 114 (east/west ledges)
        ("warp", (0, 30, 0), 50),   # Route 115 (west ledges + water)
        ("warp", (0, 31, 0), 55),   # Route 116
        ("warp", (0, 33, 0), 50),   # Route 118
        ("warp", (0, 35, 0), 50),   # Route 120
        ("warp", (0, 1, 0), 40),    # Slateport City
        ("warp", (0, 5, 0), 40),    # Lilycove City
        ("warp", (0, 14, 0), 35),   # Verdanturf Town
        # Caves & Forests
        ("warp", (24, 11, 0), 55),  # Petalburg Woods
        ("warp", (24, 4, 0), 65),   # Rusturf Tunnel Alt
        ("warp", (24, 7, 0), 45),   # Granite Cave 1F Alt
        ("warp", (24, 8, 0), 55),   # Granite Cave B1F
        ("warp", (24, 10, 0), 25),  # Granite Cave Steven's Room
        # Centers, Marts, Interior Buildings
        ("warp", (11, 5, 0), 35),   # Rustboro Center 1F
        ("warp", (11, 7, 0), 30),   # Rustboro Mart
        ("warp", (11, 0, 0), 35),   # Devon Corp 1F
        ("warp", (11, 1, 0), 30),   # Devon Corp 2F
        ("warp", (11, 11, 0), 25),  # Rustboro City Cutter's House
        ("warp", (17, 0, 0), 25),   # Mr Briney's House Alt
        ("warp", (17, 1, 0), 25),   # Route 104 Pretty Petal Flower Shop
        ("warp", (3, 0, 0), 25),    # Dewford Town House 1
        ("warp", (3, 4, 0), 35),    # Dewford Town Hall
        ("warp", (3, 5, 0), 25),    # Dewford Town House 2
        ("warp", (1, 4, 0), 30),    # Birch's Lab
        # All 8 Gyms + League
        ("warp", (11, 3, 0), 45),   # Rustboro Gym
        ("warp", (3, 3, 0), 55),    # Dewford Gym (multi-flash dark spotlight)
        ("warp", (10, 0, 0), 65),   # Mauville Gym (switches)
        ("warp", (4, 1, 0), 50),    # Lavaridge Gym 1F
        ("warp", (4, 2, 0), 50),    # Lavaridge Gym B1F
        ("warp", (8, 1, 0), 45),    # Petalburg Gym
        ("warp", (12, 1, 0), 55),   # Fortree Gym (rotating gates + ledges)
        ("warp", (14, 0, 0), 55),   # Mossdeep Gym (warps)
        ("warp", (15, 0, 0), 75),   # Sootopolis Gym 1F (thin/cracked ice)
        ("warp", (15, 1, 0), 45),   # Sootopolis Gym B1F
        ("warp", (16, 10, 0), 35),  # Pokemon League 1F
        ("warp", (16, 2, 0), 30),   # Glacia's Room (ice)
    ]

    append_missing = "--append-missing" in sys.argv[1:]
    refresh_dark = "--refresh-dark-maps" in sys.argv[1:]
    refresh_route104 = "--refresh-route104" in sys.argv[1:]
    all_tiles: list[np.ndarray] = []
    all_labels: list[np.ndarray] = []
    all_map_ids: list[int] = []
    map_id_tbl: dict[str, int] = {}
    existing_map_names: set[str] = set()
    class_counts = np.zeros((10,), dtype=np.int64)
    seen_by_loc: dict[str, set[tuple[str, int, int]]] = {}

    if (append_missing or refresh_dark or refresh_route104) and OUT_NPZ.exists():
        z_old = np.load(OUT_NPZ, allow_pickle=False)
        old_tiles = z_old["tiles_u8"]
        old_labels = z_old["labels"]
        old_mids = z_old["map_ids"]
        old_names = [
            x.decode("ascii", "replace") if isinstance(x, (bytes, np.bytes_)) else str(x)
            for x in z_old["map_names"]
        ]
        skip_names: set[str] = set()
        if refresh_dark:
            skip_names |= DARK_REFRESH_MAP_NAMES
        if refresh_route104:
            skip_names.add("Route104")
        for i_old in range(len(old_tiles)):
            nm = old_names[int(old_mids[i_old])]
            if nm in skip_names:
                continue
            mid = map_id_tbl.setdefault(nm, len(map_id_tbl))
            existing_map_names.add(nm)
            all_tiles.append(old_tiles[i_old])
            all_labels.append(old_labels[i_old])
            all_map_ids.append(mid)
            for c in range(10):
                class_counts[c] += int((old_labels[i_old] == c).sum())
        print(f"[PRELOAD] Kept {len(all_tiles)} frames across {len(existing_map_names)} maps (dropped={sorted(skip_names)})", flush=True)

    for s_idx, (kind, payload, target_n) in enumerate(specs):
        if kind == "state":
            if refresh_dark or refresh_route104:
                continue
            p = Path(payload)
            if not p.exists():
                continue
            emu.load_state(str(p))
            emu.tick(12)
        else:
            bank, num, wid = payload
            map_nm = MAP_GROUPS_BY_ID.get((bank, num))
            if refresh_dark and not (refresh_route104 and map_nm == "Route104") and map_nm not in DARK_REFRESH_MAP_NAMES:
                continue
            if refresh_route104 and not refresh_dark and map_nm != "Route104":
                continue
            warp_into_map(emu, door_state, warp_addr, bank, num, wid)

        emu.memory_reader.invalidate_map_cache()
        root_loc = str(emu.memory_reader.read_location()).strip().upper()
        root_bundle = load_pory_bundle(root_loc)
        if root_bundle is None and kind == "warp":
            fallback_name = MAP_GROUPS_BY_ID.get((payload[0], payload[1]))
            if fallback_name:
                root_bundle = load_pory_bundle(fallback_name)
        if root_bundle is None:
            print(f"[SKIP] {s_idx}: no Porymap bundle for {root_loc!r}")
            continue
        if (append_missing or refresh_dark or refresh_route104) and root_bundle["name"] in existing_map_names:
            print(f"[KEEP] {s_idx+1:2d}/{len(specs)}: {root_bundle['name']}", flush=True)
            continue

        if root_bundle["name"] == "Route104":
            seen_r104 = seen_by_loc.setdefault(root_loc, set())
            total_r104 = 0
            r104_passes = [
                ("south_wid0", ("wid", 0), 40, 3),
                ("north_wid1", ("wid", 1), 35, 3),
                ("bridge_xy30_18", ("xy", (30, 18)), 45, 4),
            ]
            for tag, pspec, pass_n, step_mult in r104_passes:
                if pspec[0] == "wid":
                    warp_into_map(emu, door_state, warp_addr, 0, 19, int(pspec[1]))
                    emu.tick(130)
                else:
                    px_w, py_w = pspec[1]
                    warp_into_xy(emu, door_state, warp_addr, 0, 19, px_w, py_w, tick_frames=220)
                emu.memory_reader.invalidate_map_cache()
                g_loc = str(emu.memory_reader.read_location()).strip().upper()
                c_pass = collect_map_pass(
                    emu,
                    g_loc,
                    root_bundle,
                    pass_n,
                    rng,
                    seen_r104,
                    all_tiles,
                    all_labels,
                    all_map_ids,
                    map_id_tbl,
                    class_counts,
                    min_luma=0.015,
                    extra_steps_mult=step_mult,
                )
                total_r104 += c_pass
                print(f"  [Route104 {tag}] frames={c_pass}/{pass_n} total_r104={total_r104}", flush=True)
            print(f"[{s_idx+1:2d}/{len(specs)}] {root_bundle['name']:32s} frames={total_r104} total={len(all_tiles)}", flush=True)
            continue

        if root_bundle["name"] == "DewfordTown_Gym":
            flash_passes = [
                (0, 35),
                (1, 50),
                (2, 50),
                (3, 50),
                (4, 50),
                (6, 85),
            ]
            total_gym = 0
            for k_def, pass_n in flash_passes:
                warp_into_map(
                    emu,
                    door_state,
                    warp_addr,
                    3,
                    3,
                    0,
                    defeated_trainer_ids=DEWFORD_GYM_TRAINER_IDS[:k_def],
                )
                emu.memory_reader.invalidate_map_cache()
                g_loc = str(emu.memory_reader.read_location()).strip().upper()
                c_pass = collect_map_pass(
                    emu,
                    g_loc,
                    root_bundle,
                    pass_n,
                    rng,
                    set(),
                    all_tiles,
                    all_labels,
                    all_map_ids,
                    map_id_tbl,
                    class_counts,
                    min_luma=0.010,
                    extra_steps_mult=5,
                    is_gym_map=True,
                )
                total_gym += c_pass
                print(f"  [DewfordGym pass k={k_def}] frames={c_pass}/{pass_n} total_gym={total_gym}", flush=True)
            print(f"[{s_idx+1:2d}/{len(specs)}] {root_bundle['name']:32s} frames={total_gym} total={len(all_tiles)}", flush=True)
            continue

        seen_xy = seen_by_loc.setdefault(root_loc, set())
        min_luma = 0.010 if root_bundle["name"] in DARK_REFRESH_MAP_NAMES else 0.015
        collected = collect_map_pass(
            emu,
            root_loc,
            root_bundle,
            target_n,
            rng,
            seen_xy,
            all_tiles,
            all_labels,
            all_map_ids,
            map_id_tbl,
            class_counts,
            min_luma=min_luma,
            extra_steps_mult=4 if root_bundle["name"] in DARK_REFRESH_MAP_NAMES else 3,
        )
        print(f"[{s_idx+1:2d}/{len(specs)}] {root_bundle['name']:32s} frames={collected:2d}/{target_n} total={len(all_tiles)}", flush=True)

    emu.stop()

    tiles_arr = np.stack(all_tiles).astype(np.uint8)
    labels_arr = np.stack(all_labels).astype(np.int8)
    map_ids_arr = np.array(all_map_ids, dtype=np.int32)
    inv_map = [""] * len(map_id_tbl)
    for k, v in map_id_tbl.items():
        inv_map[v] = k
    map_names_arr = np.array([m.encode("ascii", "replace") for m in inv_map], dtype="S64")

    OUT_NPZ.parent.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(
        OUT_NPZ,
        tiles_u8=tiles_arr,
        labels=labels_arr,
        map_ids=map_ids_arr,
        map_names=map_names_arr,
    )
    print("\n=== Tile Vision Dataset Summary ===")
    print(f"Frames: {len(tiles_arr)}, Maps: {len(inv_map)}, Valid tiles: {int((labels_arr >= 0).sum())}")
    for c, ch in enumerate(TILE_CHARS):
        print(f"  class {c} ({ch}): {int(class_counts[c])}")
    print(f"Saved -> {OUT_NPZ} ({OUT_NPZ.stat().st_size / (1024*1024):.2f} MB)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
