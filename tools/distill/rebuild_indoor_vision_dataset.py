"""Rebuild verified indoor gym/league trajectories into pure-vision 15x9 prompts
matching `world_nav::build_indoor_policy_prompt_from_vision` in Rust.

Input : pokemon-emerald-rust/shards/fly_clear_trajectories.jsonl (1,132 verified rows across 17 ID maps)
Output: pokemon-emerald-rust/shards/fly_clear_trajectories_vision.jsonl
"""
from __future__ import annotations

import json
import sys
from collections import Counter
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
IN_SHARD = ROOT / "pokemon-emerald-rust" / "shards" / "fly_clear_trajectories.jsonl"
OUT_SHARD = ROOT / "pokemon-emerald-rust" / "shards" / "fly_clear_trajectories_vision.jsonl"
MAPS_DIR = ROOT / "pokemon_env" / "porymap" / "data" / "maps"
LAYOUTS_JSON = ROOT / "pokemon_env" / "porymap" / "data" / "layouts" / "layouts.json"

ALLOWED_VALS = {"f", "x", "w", "d", "n", "s", "l", "u"}


def canon(raw: str) -> str:
    up = raw.strip().upper()
    if up.startswith("MAP_"):
        up = up[4:]
    k = "".join(c for c in up if c.isascii() and c.isalnum())
    return k[:-3] if k.endswith("ALT") else k


def load_pory_metadata() -> dict[str, dict[str, Any]]:
    layouts: dict[str, tuple[int, int]] = {}
    if LAYOUTS_JSON.exists():
        ldata = json.loads(LAYOUTS_JSON.read_text(encoding="utf-8"))
        for lay in ldata.get("layouts") or []:
            lid = lay.get("id")
            if lid and "width" in lay and "height" in lay:
                layouts[lid] = (int(lay["width"]), int(lay["height"]))

    meta: dict[str, dict[str, Any]] = {}
    if not MAPS_DIR.is_dir():
        return meta
    for mp in MAPS_DIR.glob("*/map.json"):
        try:
            d = json.loads(mp.read_text(encoding="utf-8"))
        except Exception:
            continue
        ck = canon(str(d.get("name") or mp.parent.name))
        if not ck:
            continue
        w, h = layouts.get(str(d.get("layout") or ""), (999, 999))
        warps = {
            (int(x["x"]), int(x["y"]))
            for x in (d.get("warp_events") or [])
            if "x" in x and "y" in x
        }
        coords = {
            (int(x["x"]), int(x["y"]))
            for x in (d.get("coord_events") or [])
            if x.get("type") != "weather" and "x" in x and "y" in x
        }
        objs = {
            (int(x["x"]), int(x["y"]))
            for x in (d.get("object_events") or [])
            if "x" in x and "y" in x and "VAR_" not in str(x.get("graphics_id") or "")
        }
        meta[ck] = {"w": w, "h": h, "warps": warps, "coords": coords, "objs": objs}
    return meta


def beh_to_vision_tok(beh: str) -> str | None:
    b = beh.lower()
    if any(k in b for k in ("door", "warp", "escalator", "ladder")):
        return "d"
    if any(k in b for k in ("ice", "cracked", "slide", "switch", "trigger", "trick_house")):
        return "s"
    if "jump_" in b:
        return "l"
    return None


def convert_prompt(prompt: str, pory_meta: dict[str, dict[str, Any]]) -> str:
    parts = prompt.split()
    header = parts[:5]  # map=... pos=x,y prev=... vc=... h3=...
    map_key = header[0].split("=", 1)[1]
    px_s, py_s = header[1].split("=", 1)[1].split(",")
    px, py = int(px_s), int(py_s)

    base_cells: dict[tuple[int, int], str] = {}
    beh_cells: dict[tuple[int, int], str] = {}
    for tok in parts[5:]:
        k, v = tok.split("=", 1)
        if k.startswith(("t", "o")):
            dx_s, dy_s = k[1:].split("_")
            base_cells[(int(dx_s), int(dy_s))] = v
        elif k.startswith("b"):
            dx_s, dy_s = k[1:].split("_")
            beh_cells[(int(dx_s), int(dy_s))] = v

    pm = pory_meta.get(canon(map_key))
    out = list(header)
    for dy in range(-4, 5):
        for dx in range(-7, 8):
            if dx == 0 and dy == 0:
                continue
            tag = "t" if max(abs(dx), abs(dy)) <= 3 else "o"
            wx, wy = px + dx, py + dy
            raw_v = base_cells.get((dx, dy), "x")
            beh = beh_cells.get((dx, dy), "")

            if pm is not None and (wx < 0 or wy < 0 or wx >= pm["w"] or wy >= pm["h"]):
                ch = "u"
            elif pm is not None and (wx, wy) in pm["warps"]:
                ch = "d"
            elif beh and beh_to_vision_tok(beh) is not None:
                ch = beh_to_vision_tok(beh)  # type: ignore[assignment]
            elif pm is not None and "GYM" in map_key and (wx, wy) in pm["coords"]:
                ch = "s"
            elif pm is not None and raw_v == "x" and (wx, wy) in pm["objs"]:
                ch = "n"
            elif raw_v in ("f", "x", "w"):
                ch = raw_v
            else:
                ch = "x"
            out.append(f"{tag}{dx}_{dy}={ch}")
    return " ".join(out)


def main() -> int:
    if not IN_SHARD.exists():
        print(f"Missing {IN_SHARD}", file=sys.stderr)
        return 2
    pory_meta = load_pory_metadata()
    rows = [json.loads(line) for line in IN_SHARD.read_text(encoding="utf-8").splitlines() if line.strip()]

    by_stage: Counter[str] = Counter()
    val_hist: Counter[str] = Counter()
    out_rows: list[str] = []
    for r in rows:
        vp = convert_prompt(r["prompt"], pory_meta)
        toks = vp.split()
        assert len(toks) == 5 + (15 * 9 - 1), f"unexpected token count {len(toks)}"
        for tok in toks[5:]:
            k, v = tok.split("=", 1)
            assert not k.startswith("b"), f"unexpected behavior token {tok}"
            assert v in ALLOWED_VALS, f"invalid vision token {tok}"
            val_hist[v] += 1
        by_stage[str(r.get("stage", "?"))] += 1
        out_r = dict(r)
        out_r["prompt"] = vp
        out_rows.append(json.dumps(out_r, ensure_ascii=False))

    OUT_SHARD.write_text("\n".join(out_rows) + "\n", encoding="utf-8")
    print(f"Rebuilt {len(out_rows)} vision prompts -> {OUT_SHARD}")
    print(f"Per-stage rows: {dict(sorted(by_stage.items()))}")
    print(f"Vision token histogram: {dict(val_hist)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
