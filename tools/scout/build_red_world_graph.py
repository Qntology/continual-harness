"""Build the Pokemon Red knowledge file used by RedPilot.

Map connections, warps, the move table, the type chart and the tile-pair collision
list are read from the user's own ROM. Grids and NPC templates come from
pokemon_red_env/data/processed_map. No story knowledge is written here.

Usage: python tools/scout/build_red_world_graph.py
"""
from __future__ import annotations

import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "pokemon_red_env" / "data"
ROM = ROOT / "PokemonRed-GBC" / "pokered.gbc"
OUT = ROOT / "pokemon-red-rust" / "knowledge" / "red" / "world_graph.json"

HEADER_PTRS, HEADER_BANKS = 0x01AE, 0xC23D
MOVES, TYPE_CHART = 0x38000, 0x3E474
HIGH_CRITICAL = 0x3E01E  # moves with eight times the usual critical-hit rate
TILESETS = 0xC7BE
GYM_TILESET = 7
# Full 2x2 tiles of the spinner floor; processed_map draws them as plain floor.
GYM_SPINNERS = {(0x3C, 0x3D, 0x3C, 0x3D): "↑", (0x4C, 0x4D, 0x4C, 0x4D): "↓",
                (0x3C, 0x3C, 0x4C, 0x4C): "←", (0x3D, 0x3D, 0x4D, 0x4D): "→", (0x3F,) * 4: "*"}
LAND_PAIRS_HEAD = bytes([0x11, 0x20, 0x05, 0x11, 0x41, 0x05])


def key(name: str) -> str:
    return re.sub(r"[^A-Z0-9]", "", name.upper())


def signed(b: int) -> int:
    return b - 256 if b > 127 else b


def load(name: str):
    return json.loads((DATA / name).read_text(encoding="utf-8"))


def main() -> int:
    rom = ROM.read_bytes()
    names = load("map_names.json")
    files = {p.stem.lower(): p for p in (DATA / "processed_map").glob("*.json")}
    maps: dict[str, dict] = {}
    for sid, name in names.items():
        path = files.get(name.lower())
        if path is None:
            continue
        mid = int(sid)
        d = json.loads(path.read_text(encoding="utf-8"))
        bank = rom[HEADER_BANKS + mid]
        ptr = int.from_bytes(rom[HEADER_PTRS + 2 * mid:][:2], "little")
        off = bank * 0x4000 + (ptr - 0x4000 if ptr >= 0x4000 else ptr)
        tileset, h, w = rom[off:off + 3]
        grid = d["grid"]
        if (len(grid), len(grid[0])) != (h * 2, w * 2):
            print(f"warning: {name}: ROM {w*2}x{h*2} != grid {len(grid[0])}x{len(grid)}")
        # The ROM collision list decides what can be walked on. processed_map marks
        # some floor (a gangway) as wall and hidden items inside walls as floor.
        ts = rom[TILESETS + 12 * tileset:][:12]
        coll, floor = int.from_bytes(ts[5:7], "little"), set()
        while rom[coll] != 0xFF:
            floor.add(rom[coll])
            coll += 1
        doors = {(x["x"], x["y"]) for x in d["warps"]}
        grid = [list(r) for r in grid]
        for y, row in enumerate(d["raw_tile"]):
            for x, cell in enumerate(row):
                open_ = cell[0] in floor
                if open_ and grid[y][x] == "#":
                    grid[y][x] = "."
                elif not open_ and grid[y][x] in "~D?*" and (x, y) not in doors:
                    grid[y][x] = "#"
                if tileset == GYM_TILESET and open_:
                    t = d["tile_map"]
                    quad = (t[2 * y][2 * x], t[2 * y][2 * x + 1], t[2 * y + 1][2 * x], t[2 * y + 1][2 * x + 1])
                    grid[y][x] = GYM_SPINNERS.get(quad, grid[y][x])
        grid = ["".join(r) for r in grid]
        flags, p, conns = rom[off + 9], off + 10, []
        for bit, direction in ((8, "UP"), (4, "DOWN"), (2, "LEFT"), (1, "RIGHT")):
            if flags & bit:
                dest = names.get(str(rom[p]), "")
                conns.append({"dir": direction, "to": key(dest),
                              "y": signed(rom[p + 7]) if direction in ("LEFT", "RIGHT") else rom[p + 7],
                              "x": rom[p + 8] if direction in ("LEFT", "RIGHT") else signed(rom[p + 8])})
                p += 11
        # processed_map drops some warps, which shifts warp numbers: use the ROM list.
        obj = bank * 0x4000 + int.from_bytes(rom[p:p + 2], "little") - 0x4000
        warps = []
        for i in range(rom[obj + 1]):
            wy, wx, dest_warp, dest = rom[obj + 2 + 4 * i: obj + 6 + 4 * i]
            to = "LASTMAP" if dest == 0xFF else key(names.get(str(dest), ""))
            warps.append({"x": wx, "y": wy, "to": to, "warp": dest_warp + 1})
        maps[key(name)] = {
            "name": name, "id": mid, "lift": name.endswith("Elevator"), "tileset": tileset, "grid": grid,
            "tiles": [[c[0] for c in row] for row in d["raw_tile"]],
            "connections": conns,
            "warps": warps,
            "npcs": [{"sprite": n["sprite"], "text": n["text_id"], "x": n["x"], "y": n["y"],
                      "stay": n["movement"] == "STAY"}
                     for n in d["npc_data"]],
        }

    # LAST_MAP exits lead back to whichever map has a warp into this one.
    for k, m in maps.items():
        parents = [(pk, i + 1) for pk, pm in maps.items() if pk != k
                   for i, x in enumerate(pm["warps"]) if x["to"] == k]
        outside = [q for q in parents if maps[q[0]]["tileset"] in (0, 23)] or parents
        for x in m["warps"]:
            if x["to"] == "LASTMAP":
                match = [q for q in outside if q[1] == x["warp"]] or outside
                x["to"] = match[0][0] if match else ""

    type_names, move_names = load("type_names.json"), load("move_names.json")
    moves = {}
    for i in range(165):
        _, effect, power, typ, acc, pp = rom[MOVES + 6 * i: MOVES + 6 * i + 6]
        moves[move_names[str(i + 1)]] = {"power": power, "type": type_names.get(str(typ), ""),
                                         "acc": round(acc / 255, 3), "effect": effect, "pp": pp}
    p = HIGH_CRITICAL
    while rom[p] != 0xFF:
        moves[move_names[str(rom[p])]]["crit"] = True
        p += 1
    chart, p = [], TYPE_CHART
    while rom[p] != 0xFF:
        chart.append([type_names[str(rom[p])], type_names[str(rom[p + 1])], rom[p + 2] / 10])
        p += 3
    pairs, p = [], rom.index(LAND_PAIRS_HEAD)
    while rom[p] != 0xFF:
        pairs.append(list(rom[p:p + 3]))
        p += 3

    OUT.write_text(json.dumps({"schema": "red-world-graph/1", "maps": maps, "moves": moves,
                               "type_chart": chart, "pair_collisions": pairs},
                              ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf-8", newline="\n")
    bad = [(k, x) for k, m in maps.items() for x in m["warps"]
           if x["to"] not in maps or x["warp"] > len(maps[x["to"]]["warps"])]
    print(f"maps={len(maps)} conns={sum(len(m['connections']) for m in maps.values())} "
          f"moves={len(moves)} chart={len(chart)} pairs={pairs} unresolved_warps={len(bad)}")
    print(bad[:12])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
