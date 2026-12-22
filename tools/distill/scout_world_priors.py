"""Offline Fly-Mode World Scout: read-only scan of all 518 Hoenn Porymap maps."""
from __future__ import annotations

import json
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MAPS_DIR = ROOT / "pokemon_env" / "porymap" / "data" / "maps"
LAYOUTS_JSON = ROOT / "pokemon_env" / "porymap" / "data" / "layouts" / "layouts.json"
OUT = ROOT / "pokemon-emerald-rust" / "reports" / "world_scout_priors.json"


def main() -> int:
    layouts = {l["id"]: l for l in json.loads(LAYOUTS_JSON.read_text(encoding="utf-8"))["layouts"]}
    hm_objs = Counter()
    tall_sliced = []
    arenas = []
    total_maps = 0
    for mp in sorted(MAPS_DIR.glob("*/map.json")):
        total_maps += 1
        d = json.loads(mp.read_text(encoding="utf-8"))
        lay = layouts.get(d.get("layout", ""), {})
        h = int(lay.get("height", 0))
        conns = d.get("connections") or []
        if not conns and h >= 40:
            tall_sliced.append({"name": d.get("name", mp.parent.name), "w": lay.get("width", 0), "h": h})
        trainers = 0
        for o in d.get("object_events", []):
            gid = str(o.get("graphics_id", ""))
            if any(k in gid for k in ("BREAKABLE_ROCK", "CUTTABLE_TREE", "PUSHABLE_BOULDER", "BERRY_TREE")):
                hm_objs[gid] += 1
            tt = str(o.get("trainer_type", ""))
            if tt and tt != "TRAINER_TYPE_NONE":
                trainers += 1
        if not conns and trainers >= 2:
            arenas.append({"name": d.get("name", mp.parent.name), "trainers": trainers})

    summary = {
        "total_maps": total_maps,
        "hm_blocking_objects": dict(hm_objs.most_common()),
        "tall_sliced_indoor_count": len(tall_sliced),
        "tall_sliced_indoor": tall_sliced[:20],
        "trainer_arena_count": len(arenas),
        "trainer_arenas": arenas[:20],
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps({
        "total_maps": total_maps,
        "hm_blocking_objects": dict(hm_objs.most_common()),
        "tall_sliced_indoor_count": len(tall_sliced),
        "trainer_arena_count": len(arenas),
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
