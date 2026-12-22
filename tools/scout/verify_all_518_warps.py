"""1-second offline exhaustive warp-geometry audit across all 518 Pokemon Emerald Porymap maps."""
from __future__ import annotations

import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from utils.mapping.porymap_json_builder import build_json_map_for_llm  # noqa: E402

WALKABLE = set(".~DS&PI^")


def cell(grid: list[str], w: int, h: int, x: int, y: int) -> str | None:
    if x < 0 or y < 0 or x >= w or y >= h:
        return None
    return grid[y][x]


def is_walk(c: str | None) -> bool:
    return c is not None and c in WALKABLE


def resolve_warp_tile(grid: list[str], w: int, h: int, wx: int, wy: int):
    if cell(grid, w, h, wx, wy + 1) == "S":
        return (wx, wy + 1), "Up"
    if cell(grid, w, h, wx, wy - 1) == "S" and not is_walk(cell(grid, w, h, wx, wy + 1)):
        return (wx, wy - 1), "Down"
    has_nbr = any(is_walk(cell(grid, w, h, wx + dx, wy + dy)) for dx, dy in [(0, 1), (0, -1), (1, 0), (-1, 0)])
    if is_walk(cell(grid, w, h, wx, wy)) and has_nbr:
        if wy == h - 1 or cell(grid, w, h, wx, wy + 1) is None or (cell(grid, w, h, wx, wy + 1) == "#" and is_walk(cell(grid, w, h, wx, wy - 1))):
            push = "Down"
        elif wy == 0 or cell(grid, w, h, wx, wy - 1) is None or (cell(grid, w, h, wx, wy - 1) == "#" and is_walk(cell(grid, w, h, wx, wy + 1))):
            push = "Up"
        elif wx == w - 1 or cell(grid, w, h, wx + 1, wy) is None or (cell(grid, w, h, wx + 1, wy) == "#" and is_walk(cell(grid, w, h, wx - 1, wy))):
            push = "Right"
        elif wx == 0 or cell(grid, w, h, wx - 1, wy) is None or (cell(grid, w, h, wx - 1, wy) == "#" and is_walk(cell(grid, w, h, wx + 1, wy))):
            push = "Left"
        elif wx >= w // 2 and cell(grid, w, h, wx + 1, wy) in ("#", None):
            push = "Right"
        elif wx < w // 2 and cell(grid, w, h, wx - 1, wy) in ("#", None):
            push = "Left"
        else:
            push = "Down"
        return (wx, wy), push
    for dx, dy in [(0, 1), (0, -1), (-1, 0), (1, 0), (1, 1), (-1, 1), (1, -1), (-1, -1)]:
        sx, sy = wx + dx, wy + dy
        if cell(grid, w, h, sx, sy) == "S":
            push = "Up" if sy > wy else ("Down" if sy < wy else ("Left" if sx > wx else "Right"))
            return (sx, sy), push
    for dx, dy, push in [(0, 1, "Up"), (0, -1, "Down"), (-1, 0, "Right"), (1, 0, "Left")]:
        if is_walk(cell(grid, w, h, wx + dx, wy + dy)):
            return (wx + dx, wy + dy), push
    return (wx, wy), None


def main() -> int:
    atlas = json.loads((ROOT / "pokemon-emerald-rust" / "knowledge" / "02_world_atlas_518.json").read_text(encoding="utf-8"))
    pory_root = ROOT / "pokemon_env" / "porymap"
    total_maps = 0
    total_warps = 0
    misdirected = []
    for map_name in atlas["maps"]:
        try:
            d = build_json_map_for_llm(map_name, pory_root)
        except Exception:
            continue
        if not d or not d.get("grid"):
            continue
        total_maps += 1
        grid = d["grid"]
        h, w = len(grid), len(grid[0])
        for wp in d.get("warps", []):
            total_warps += 1
            wx, wy = wp["x"], wp["y"]
            tile, push = resolve_warp_tile(grid, w, h, wx, wy)
            if wy == h - 1 and is_walk(cell(grid, w, h, wx, wy)) and push in ("Left", "Right"):
                misdirected.append((map_name, wx, wy, tile, push))
            if wy == 0 and is_walk(cell(grid, w, h, wx, wy)) and push in ("Left", "Right"):
                misdirected.append((map_name, wx, wy, tile, push))
    print(f"518-MAP WARP AUDIT: maps={total_maps} warps={total_warps} misdirected_boundary_warps={len(misdirected)}")
    for m in misdirected[:10]:
        print("  MISDIRECTED:", m)
    return 1 if misdirected else 0


if __name__ == "__main__":
    raise SystemExit(main())
