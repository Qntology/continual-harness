"""Build complete 518-map Pokemon Emerald World Atlas, Obstacle Registry, and NPC/Roadblock Catalog.

Parses every map.json, scripts.inc, layout map.bin, and tileset metatile_attributes.bin directly.

Outputs:
  - pokemon-emerald-rust/knowledge/02_world_atlas_518.json
  - pokemon-emerald-rust/knowledge/03_obstacles_npcs_exceptions.md
"""
from __future__ import annotations

import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

# Load pokemon_env/enums.py without triggering pokemon_env/__init__.py (which requires mgba)
import importlib.util  # noqa: E402
import types  # noqa: E402

_pkg = types.ModuleType("pokemon_env")
_pkg.__path__ = [str(ROOT / "pokemon_env")]
sys.modules["pokemon_env"] = _pkg
_spec = importlib.util.spec_from_file_location("pokemon_env.enums", ROOT / "pokemon_env" / "enums.py")
_enums_mod = importlib.util.module_from_spec(_spec)
sys.modules["pokemon_env.enums"] = _enums_mod
_spec.loader.exec_module(_enums_mod)

from pokemon_env.enums import MetatileBehavior  # noqa: E402
from utils.mapping.ascii_map_loader import MAP_OVERRIDES  # noqa: E402
from utils.mapping.map_formatter import is_tile_walkable  # noqa: E402
from utils.mapping.pokeemerald_parser import PokeemeraldLayoutParser  # noqa: E402

PORYMAP_ROOT = ROOT / "pokemon_env" / "porymap"
MAPS_DIR = PORYMAP_ROOT / "data" / "maps"
OUT_DIR = ROOT / "pokemon-emerald-rust" / "knowledge"

HM_STATIC_KEYWORDS = {
    "CUTTABLE_TREE": "HM01_CUT",
    "BREAKABLE_ROCK": "HM06_ROCK_SMASH",
    "PUSHABLE_BOULDER": "HM04_STRENGTH",
    "BERRY_TREE": "STATIC_BERRY_TREE",
    "KECLEON": "DEVON_SCOPE_INVISIBLE",
    "SUDOWOODO": "WAILMER_PAIL_STATIC",
}

INTERACT_PICKUP_KEYWORDS = ("ITEM_BALL", "FOSSIL", "BIRCHS_BAG", "TM_BALL")

TERRAIN_BUCKETS = {
    "tall_grass": ("TALL_GRASS", "LONG_GRASS", "SHORT_GRASS", "ASHGRASS"),
    "water_surf": ("POND_WATER", "OCEAN_WATER", "SEMI_DEEP_WATER", "WATER_SPLASH", "WATER_DOOR"),
    "deep_dive": ("DEEP_WATER", "SEAWEED"),
    "waterfall": ("WATERFALL",),
    "ocean_current": ("EASTWARD_CURRENT", "WESTWARD_CURRENT", "NORTHWARD_CURRENT", "SOUTHWARD_CURRENT"),
    "ledge_oneway": ("JUMP_SOUTH", "JUMP_NORTH", "JUMP_EAST", "JUMP_WEST", "JUMP_NORTHEAST", "JUMP_NORTHWEST", "JUMP_SOUTHEAST", "JUMP_SOUTHWEST"),
    "ice_slide": ("ICE", "THIN_ICE", "CRACKED_ICE"),
    "cracked_floor_mach": ("CRACKED_FLOOR",),
    "muddy_slope_mach": ("MUDDY_SLOPE",),
    "acro_bike_rail": ("VERTICAL_RAIL", "HORIZONTAL_RAIL", "ISOLATED_VERTICAL_RAIL", "ISOLATED_HORIZONTAL_RAIL", "BUMPY_SLOPE"),
    "deep_sand_ash": ("DEEP_SAND", "SAND", "ASH"),
    "hot_springs": ("HOT_SPRINGS",),
    "indoor_warp_pad": ("WARP_TILE", "TELEPORT", "LADDER", "ESCALATOR"),
    "fortree_gate": ("ROTATING", "FORTREE_BRIDGE"),
    "mauville_switch": ("SWITCH", "ELECTRIC"),
    "pc_or_counter": ("PC", "COUNTER", "MART", "HEAL", "CLOCK"),
}

RE_SCRIPT_LABEL = re.compile(r"^([A-Za-z0-9_]+)::", re.MULTILINE)
RE_BADGE = re.compile(r"\bsetflag\s+(FLAG_BADGE0[1-8]_GET)")
RE_HM_GIVE = re.compile(r"\b(?:giveitem|additem|finditem)\s+(ITEM_HM0[1-8]|ITEM_[A-Z0-9_]+)")
RE_KEY_FLAGS = re.compile(r"\b(?:setflag|clearflag|checkflag)\s+(FLAG_[A-Z0-9_]+)")


def beh_name(beh) -> str:
    if hasattr(beh, "name"):
        return beh.name
    try:
        return MetatileBehavior(int(beh)).name
    except Exception:
        return f"UNK_{beh}"


def parse_script_blocks(txt: str) -> dict[str, str]:
    """Split a scripts.inc file into label -> body chunks (up to next label or 60 lines)."""
    blocks: dict[str, str] = {}
    lines = txt.splitlines()
    cur_lbl = None
    cur_buf: list[str] = []
    for line in lines:
        m = re.match(r"^([A-Za-z0-9_]+)::?(\s|$)", line)
        if m:
            if cur_lbl is not None:
                blocks[cur_lbl] = "\n".join(cur_buf)
            cur_lbl = m.group(1)
            cur_buf = []
        elif cur_lbl is not None and len(cur_buf) < 80:
            cur_buf.append(line)
    if cur_lbl is not None:
        blocks[cur_lbl] = "\n".join(cur_buf)
    return blocks


def classify_coord_script(script_name: str, blocks: dict[str, str]) -> str:
    body = blocks.get(script_name, "")
    low = (script_name + "\n" + body).lower()
    if "trainerbattle" in low or "battle" in low and ("rival" in low or "grunt" in low or "wally" in low):
        return "forced_battle_or_ambush"
    if "applymovement obj_event_id_player" in low or "applymovement localid_player" in low:
        if any(k in low for k in ("return", "back", "block", "stop", "escort", "guide", "wait", "cannot", "dont", "cant", "notyet", "guard", "grunt")):
            return "escort_or_pushback_roadblock"
        return "player_movement_cutscene"
    if "warp" in low or "tele" in low:
        return "scripted_warp_trigger"
    if "setvar" in low or "setflag" in low:
        return "story_trigger"
    return "other_coord_trigger"


def is_corridor_chokepoint(walkable: list[list[bool]], x: int, y: int, h: int, w: int) -> bool:
    """True if tile (x,y) sits in a narrow 1-tile corridor (2 opposite walls, 2 opposite walkable)."""
    if not (0 <= x < w and 0 <= y < h):
        return False
    up = (y > 0 and walkable[y - 1][x])
    dn = (y + 1 < h and walkable[y + 1][x])
    lf = (x > 0 and walkable[y][x - 1])
    rt = (x + 1 < w and walkable[y][x + 1])
    # Narrow vertical corridor (walls left & right) or horizontal corridor (walls up & down)
    if (up and dn and not lf and not rt) or (lf and rt and not up and not dn):
        return True
    # Also check 2-tile doorway bottleneck (e.g. only 2 walkable neighbors total)
    if (int(up) + int(dn) + int(lf) + int(rt)) == 2 and walkable[y][x]:
        return True
    return False


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    parser = PokeemeraldLayoutParser(PORYMAP_ROOT)
    # Register any secondary tilesets missing from upstream tileset_to_dir (e.g. SecretBase variants)
    for ts_dir in (PORYMAP_ROOT / "data" / "tilesets" / "secondary").iterdir():
        if ts_dir.is_dir():
            camel = "".join(p.capitalize() for p in ts_dir.name.split("_"))
            parser.tileset_to_dir.setdefault(f"gTileset_{camel}", f"secondary/{ts_dir.name}")

    atlas = {}
    stats = Counter()
    hm_counts = Counter()
    terrain_map_lists = defaultdict(list)
    chokepoint_stationary = []
    chokepoint_wandering = []
    coord_roadblocks = []
    tall_sliced = []
    dark_caves = []
    hidden_items_all = []
    trainer_sight_stats = Counter()
    movement_type_counts = Counter()
    override_maps = sorted(MAP_OVERRIDES.keys())

    for mp in sorted(MAPS_DIR.glob("*/map.json")):
        mname = mp.parent.name
        d = json.loads(mp.read_text(encoding="utf-8"))
        spath = mp.parent / "scripts.inc"
        stxt = spath.read_text(encoding="utf-8", errors="ignore") if spath.exists() else ""
        sblocks = parse_script_blocks(stxt)

        layout_id = d.get("layout", "")
        lay_info = parser.get_layout_info(layout_id) or {}
        w = int(lay_info.get("width", 0))
        h = int(lay_info.get("height", 0))

        # Parse binary metatiles & walkability grid
        try:
            metatiles = parser.get_metatiles_with_behavior(layout_id) if layout_id else None
        except Exception:
            metatiles = None
        terrain_counts = Counter()
        walkable_grid: list[list[bool]] = []
        walkable_tiles = 0
        wall_tiles = 0
        if metatiles:
            h = len(metatiles)
            w = len(metatiles[0]) if h else 0
            for row in metatiles:
                wrow = []
                for tile in row:
                    wk = is_tile_walkable(tile)
                    wrow.append(wk)
                    if wk:
                        walkable_tiles += 1
                    else:
                        wall_tiles += 1
                    bn = beh_name(tile[1])
                    for bucket, kws in TERRAIN_BUCKETS.items():
                        if any(k in bn for k in kws):
                            terrain_counts[bucket] += 1
                walkable_grid.append(wrow)

        for bucket, cnt in terrain_counts.items():
            if cnt > 0:
                terrain_map_lists[bucket].append((mname, cnt))

        conns = d.get("connections") or []
        warps = d.get("warp_events") or []
        objs = d.get("object_events") or []
        coords = d.get("coord_events") or []
        bgs = d.get("bg_events") or []

        is_tall_sliced = (not conns) and h >= 40
        if is_tall_sliced:
            tall_sliced.append({"map": mname, "w": w, "h": h, "in_harness_override": mname in MAP_OVERRIDES})
        if d.get("requires_flash"):
            dark_caves.append(mname)

        # Classify every object_event
        hm_obstacles = []
        pickups = []
        stationary_npcs = []
        wandering_npcs = []
        trainers = []

        for o in objs:
            gid = str(o.get("graphics_id", ""))
            ox, oy = int(o.get("x", 0)), int(o.get("y", 0))
            mtype = str(o.get("movement_type", ""))
            rx, ry = int(o.get("movement_range_x", 0)), int(o.get("movement_range_y", 0))
            ttype = str(o.get("trainer_type", "TRAINER_TYPE_NONE"))
            sight = str(o.get("trainer_sight_or_berry_tree_id", "0"))
            flag = str(o.get("flag", "0"))
            script = str(o.get("script", "0x0"))
            movement_type_counts[mtype] += 1

            # Check HM / static blocker
            matched_hm = None
            for kw, hcat in HM_STATIC_KEYWORDS.items():
                if kw in gid:
                    matched_hm = hcat
                    break
            if matched_hm:
                hm_counts[matched_hm] += 1
                hm_obstacles.append({"kind": matched_hm, "graphics_id": gid, "x": ox, "y": oy, "flag": flag})
                continue

            if any(kw in gid for kw in INTERACT_PICKUP_KEYWORDS):
                pickups.append({"graphics_id": gid, "x": ox, "y": oy, "script": script, "flag": flag})
                continue

            if "VAR_" in gid:
                stats["var_template_objs"] += 1
                continue

            is_trainer = bool(ttype and ttype != "TRAINER_TYPE_NONE")
            is_moving = any(k in mtype for k in ("WANDER", "WALK", "RUN", "COPY_PLAYER", "JOG"))

            # Check narrow corridor chokepoint
            choke = False
            if walkable_grid:
                if is_moving:
                    # Check patrol bounding box for any 1-tile corridor intersection
                    for py in range(max(0, oy - ry), min(h, oy + ry + 1)):
                        for px in range(max(0, ox - rx), min(w, ox + rx + 1)):
                            if is_corridor_chokepoint(walkable_grid, px, py, h, w):
                                choke = True
                                break
                        if choke:
                            break
                else:
                    choke = is_corridor_chokepoint(walkable_grid, ox, oy, h, w)

            rec = {
                "graphics_id": gid, "x": ox, "y": oy, "movement_type": mtype,
                "range": [rx, ry], "flag": flag, "script": script, "chokepoint": choke,
            }
            if is_trainer:
                sight_i = int(sight) if sight.isdigit() else 0
                rec["trainer_type"] = ttype
                rec["sight_range"] = sight_i
                trainers.append(rec)
                trainer_sight_stats[ttype] += 1
            elif is_moving:
                wandering_npcs.append(rec)
                if choke:
                    chokepoint_wandering.append({"map": mname, **rec})
            else:
                stationary_npcs.append(rec)
                if choke:
                    chokepoint_stationary.append({"map": mname, **rec})

        # Coord events (scripted roadblocks / ambushes / triggers)
        parsed_coords = []
        for ce in coords:
            sc = str(ce.get("script", ""))
            kind = classify_coord_script(sc, sblocks)
            crec = {
                "x": int(ce.get("x", 0)), "y": int(ce.get("y", 0)),
                "var": str(ce.get("var", "")), "var_value": str(ce.get("var_value", "")),
                "script": sc, "kind": kind,
            }
            parsed_coords.append(crec)
            if kind in ("escort_or_pushback_roadblock", "forced_battle_or_ambush", "player_movement_cutscene"):
                coord_roadblocks.append({"map": mname, **crec})

        # BG events (hidden items, signs, clocks, PCs)
        hidden_items = []
        bg_specials = []
        for bg in bgs:
            btype = str(bg.get("type", ""))
            if btype == "hidden_item":
                hi = {"x": int(bg.get("x", 0)), "y": int(bg.get("y", 0)), "item": str(bg.get("item", "")), "flag": str(bg.get("flag", ""))}
                hidden_items.append(hi)
                hidden_items_all.append({"map": mname, **hi})
            else:
                sc = str(bg.get("script", ""))
                if any(k in sc for k in ("Clock", "PC", "Mart", "Heal", "Elevator", "Switch", "Regi")):
                    bg_specials.append({"x": int(bg.get("x", 0)), "y": int(bg.get("y", 0)), "script": sc})

        # Progression signals in scripts.inc
        badges_in_script = sorted(set(RE_BADGE.findall(stxt)))
        items_in_script = sorted(set(RE_HM_GIVE.findall(stxt)))
        has_pokemart = "pokemart " in stxt
        has_heal_nurse = ("Common_EventScript_PkmnCenterNurse" in stxt) or ("special HealPlayerParty" in stxt)

        # Structural classification
        if has_heal_nurse and not conns:
            fkind = "heal_center_or_bed"
        elif has_pokemart and not conns:
            fkind = "poke_mart"
        elif badges_in_script and not conns:
            fkind = "gym_arena"
        elif d.get("requires_flash"):
            fkind = "dark_cave"
        elif d.get("map_type") == "MAP_TYPE_UNDERWATER":
            fkind = "underwater"
        elif len(trainers) >= 2 and not conns:
            fkind = "indoor_trainer_arena"
        elif conns:
            fkind = "outdoor_town" if "CITY" in d.get("map_type", "") or "TOWN" in d.get("map_type", "") else "outdoor_route"
        else:
            fkind = "indoor_room_or_dungeon"

        stats[f"kind:{fkind}"] += 1
        stats["total_maps"] += 1
        stats["total_warps"] += len(warps)
        stats["total_connections"] += len(conns)
        stats["total_stationary_npcs"] += len(stationary_npcs)
        stats["total_wandering_npcs"] += len(wandering_npcs)
        stats["total_trainers"] += len(trainers)
        stats["total_pickups"] += len(pickups)
        stats["total_coord_events"] += len(parsed_coords)
        stats["total_hidden_items"] += len(hidden_items)

        atlas[mname] = {
            "id": d.get("id", ""),
            "name": mname,
            "map_type": d.get("map_type", ""),
            "facility_kind": fkind,
            "dimensions": {"w": w, "h": h, "walkable": walkable_tiles, "walls": wall_tiles},
            "flags": {
                "requires_flash": bool(d.get("requires_flash", False)),
                "allow_cycling": bool(d.get("allow_cycling", False)),
                "allow_escaping": bool(d.get("allow_escaping", False)),
                "allow_running": bool(d.get("allow_running", False)),
                "weather": d.get("weather", ""),
                "is_tall_sliced_indoor": is_tall_sliced,
                "has_harness_override": mname in MAP_OVERRIDES,
                "has_heal_nurse": has_heal_nurse,
                "has_pokemart": has_pokemart,
            },
            "connections": [{"dir": c.get("direction", ""), "dest": c.get("map", ""), "offset": c.get("offset", 0)} for c in conns],
            "warps": [{"x": int(wr.get("x", 0)), "y": int(wr.get("y", 0)), "dest": wr.get("dest_map", ""), "dest_warp_id": str(wr.get("dest_warp_id", ""))} for wr in warps],
            "terrain_hazards": dict(terrain_counts),
            "hm_obstacles": hm_obstacles,
            "pickups": pickups,
            "hidden_items": hidden_items,
            "bg_specials": bg_specials,
            "stationary_npcs": stationary_npcs,
            "wandering_npcs": wandering_npcs,
            "trainers": trainers,
            "coord_events": parsed_coords,
            "script_badges": badges_in_script,
            "script_items": items_in_script,
        }

    # Write 02_world_atlas_518.json
    p_02 = OUT_DIR / "02_world_atlas_518.json"
    p_02.write_text(json.dumps({
        "summary_counts": dict(stats),
        "hm_obstacle_counts": dict(hm_counts),
        "trainer_sight_types": dict(trainer_sight_stats),
        "movement_type_counts": dict(movement_type_counts.most_common(25)),
        "harness_map_overrides": override_maps,
        "tall_sliced_indoor_maps": tall_sliced,
        "dark_cave_maps": dark_caves,
        "chokepoint_stationary_count": len(chokepoint_stationary),
        "chokepoint_wandering_count": len(chokepoint_wandering),
        "coord_roadblocks_count": len(coord_roadblocks),
        "maps": atlas,
    }, indent=2), encoding="utf-8")

    # Write 03_obstacles_npcs_exceptions.md (Exhaustive Human + Agent Reference)
    coord_by_kind = Counter(r["kind"] for r in coord_roadblocks)
    escort_maps = defaultdict(list)
    ambush_maps = defaultdict(list)
    for r in coord_roadblocks:
        if r["kind"] == "escort_or_pushback_roadblock":
            escort_maps[r["map"]].append(r)
        elif r["kind"] == "forced_battle_or_ambush":
            ambush_maps[r["map"]].append(r)

    # Group story-gated stationary NPCs (those with FLAG_HIDE_* on chokepoints or key story routes)
    gated_choke_npcs = [n for n in chokepoint_stationary if n["flag"] != "0"]
    perm_choke_npcs = [n for n in chokepoint_stationary if n["flag"] == "0"]

    md = []
    md.append("# Pokémon Emerald — Complete Obstacles, NPCs, Roadblocks & Terrain Exceptions (All 518 Maps)\n")
    md.append("> Auto-extracted directly from all 518 `map.json`, `scripts.inc`, `map.bin`, and tileset `metatile_attributes.bin` files.\n")
    md.append("> **Zero-Hardcoding Design Rule**: Every exception cataloged here MUST be solved at runtime by a **generic physical/structural mechanism** or **distilled neural policy** — NEVER by map-name `if` checks.\n")

    md.append("## 1. Global Census (518 Hoenn Maps)\n")
    md.append("| Category | Exact Count | Runtime Generic Solution |")
    md.append("| --- | ---: | --- |")
    md.append(f"| Total Maps Scanned | {stats['total_maps']} | Dynamic graph built live from `/mcp/get_map_data` + `/state` |")
    md.append(f"| Warps / Border Connections | {stats['total_warps']} / {stats['total_connections']} | Bidirectional edge discovery + distinct doorway visit counts |")
    md.append(f"| Stationary NPCs (total / corridor chokepoint) | {stats['total_stationary_npcs']} / {len(chokepoint_stationary)} | Solid tile in A* `obj_set`; if `flag`-gated roadblock, re-check after `progress_epoch` |")
    md.append(f"| Wandering / Patrol NPCs (total / corridor chokepoint) | {stats['total_wandering_npcs']} / {len(chokepoint_wandering)} | Soft repulsion + **short-TTL dynamic obstacle** (NEVER permanent!) + 1-step sidestep/wait |")
    md.append(f"| Trainers (total) | {stats['total_trainers']} | Solid tile + sightline repulsion when avoiding, direct interact when clearing arena |")
    md.append(f"| Floor Pickup Item Balls / Hidden Items | {stats['total_pickups']} / {stats['total_hidden_items']} | Solid until collected; interactable pickup when reachable & non-HM-gated |")
    md.append(f"| `coord_events` (total / pushback roadblock / ambush) | {stats['total_coord_events']} / {coord_by_kind['escort_or_pushback_roadblock']} / {coord_by_kind['forced_battle_or_ambush']} | Detect `escorted_back` (same-map displacement ≥ 3 during dialog) & cumulative `goal_attempt_steps` |")
    md.append(f"| Tall Sliced Indoor Maps (`height >= 40`) | {len(tall_sliced)} | Generic `subgrid_origin` rebasing when `/state` player coords fall outside server subgrid |")
    md.append(f"| Dark Caves (`requires_flash=true`) | {len(dark_caves)} | Use HM05 Flash when learned; otherwise navigate by Porymap/BFS graph without vision reliance |")
    md.append(f"| Harness `MAP_OVERRIDES` | {len(override_maps)} | Handle coordinate offsets & ASCII overrides generically via `subgrid_origin` |\n")

    md.append("## 2. Static HM & Field Obstacles (MUST Block A*, MUST NOT Be NPC-Interact Targets Unless HM Ready)\n")
    md.append("| Obstacle Class | Total Across 518 Maps | Unlock Requirement | Current Bug Caught in `world_nav.rs` |")
    md.append("| --- | ---: | --- | --- |")
    bug_notes = {
        "STATIC_BERRY_TREE": "`real_objects()` filtered it out -> **missing from A* `obj_set`!** Must stay in `solid_obstacle_set`!",
        "HM04_STRENGTH": "Left inside `real_objects()` -> agent tried talking to boulders as NPCs! Separate `solid_obstacles` vs `interactable_objects`.",
        "HM06_ROCK_SMASH": "Left inside `real_objects()` -> Rusturf Tunnel infinite boulder loop! Separate `solid_obstacles` vs `interactable_objects`.",
        "HM01_CUT": "`real_objects()` filtered it out -> **missing from A* `obj_set`!** Must stay in `solid_obstacle_set`!",
        "DEVON_SCOPE_INVISIBLE": "Invisible Kecleon on Route 119/120/Fortree -> blocks path until Devon Scope used (`A` prompt).",
        "WAILMER_PAIL_STATIC": "Optional Battle Frontier Sudowoodo.",
    }
    for k, cnt in hm_counts.most_common():
        md.append(f"| `{k}` | {cnt} | See HM/Key-Item table | {bug_notes.get(k, '')} |")
    md.append("")

    md.append("## 3. People (NPC) Obstacles — 3 Distinct Physical Failure Modes\n")
    md.append("### 3A. Stationary Story-Gated Human Roadblocks (`flag != 0`, Corridor Chokepoints: " + f"{len(gated_choke_npcs)} found)\n")
    md.append("Examples (showing map, coords, graphics, hide-flag — agent clears them automatically when `progress_epoch` advances):\n")
    for n in gated_choke_npcs[:30]:
        md.append(f"- `{n['map']}` ({n['x']},{n['y']}) `{n['graphics_id']}` `flag={n['flag']}` `script={n['script']}`")
    md.append("")

    md.append("### 3B. Permanent Stationary Corridor NPCs (`flag == 0`, Corridor Chokepoints: " + f"{len(perm_choke_npcs)} found)\n")
    md.append("Always solid in A* `obj_set`; if standing next to counter (Nurse/Mart), interact across counter.\n")
    for n in perm_choke_npcs[:20]:
        md.append(f"- `{n['map']}` ({n['x']},{n['y']}) `{n['graphics_id']}` `mtype={n['movement_type']}` `script={n['script']}`")
    md.append("")

    md.append(f"### 3C. Dynamic Wandering / Patrol People Blocking Narrow Corridors ({len(chokepoint_wandering)} found)\n")
    md.append("**CRITICAL BUG FOUND**: Previously, `WANDER`/`WALK` NPCs were omitted from `obj_set` and only given soft repulsion for `d2 > 0`. When a wandering NPC stepped onto the sole tile directly in front (`d2 == 0`), A* walked into them and permanently added that corridor tile to `virtual_obstacles`, sealing the corridor forever!\n")
    md.append("**Generic Physical Fix**:\n")
    md.append("1. Never add a tile to permanent `virtual_obstacles` if a `WANDER`/`WALK` NPC's patrol bounding box `[x-rx..x+rx, y-ry..y+ry]` covers that tile!\n")
    md.append("2. Instead, add it to `temp_dynamic_obstacles` with a **short TTL (e.g. 6 steps)** + neural `field_detour_obstacle` action (sidestep perpendicular or wait 1 beat for NPC to move off the tile).\n")
    md.append("3. If `/mcp/get_map_data` / live RAM reports updated NPC coordinates, treat their *current* tile as `temp_dynamic_obstacles` directly.\n")
    md.append("Notable narrow-corridor wandering NPCs:\n")
    for n in chokepoint_wandering[:25]:
        md.append(f"- `{n['map']}` ({n['x']},{n['y']}) range={n['range']} `{n['graphics_id']}` `{n['movement_type']}`")
    md.append("")

    md.append(f"## 4. Scripted Roadblocks, Escort Pushbacks & Forced Ambushes (`coord_events`)\n")
    md.append(f"- **Escort / Pushback Roadblocks**: {len(escort_maps)} maps ({coord_by_kind['escort_or_pushback_roadblock']} triggers)\n")
    for m, lst in sorted(escort_maps.items())[:25]:
        pts = ", ".join(f"({x['x']},{x['y']})" for x in lst[:6])
        md.append(f"  - `{m}`: {pts} -> `{lst[0]['script']}` (`var={lst[0]['var']}=={lst[0]['var_value']}`)")
    md.append(f"- **Forced Battle / Rival / Grunt Ambushes**: {len(ambush_maps)} maps ({coord_by_kind['forced_battle_or_ambush']} triggers)\n")
    for m, lst in sorted(ambush_maps.items())[:25]:
        pts = ", ".join(f"({x['x']},{x['y']})" for x in lst[:6])
        md.append(f"  - `{m}`: {pts} -> `{lst[0]['script']}` (`var={lst[0]['var']}=={lst[0]['var_value']}`)")
    md.append("\n**Generic Physical Detection**:\n")
    md.append("- Track `(map_key, x, y)` before dialog/cutscene starts. If dialog ends on the SAME map with `manhattan_dist >= 3`, mark `escorted_back = true` and temporarily block the attempted edge/direction until `progress_epoch` advances!\n")
    md.append("- If a forced battle triggers on a `coord_event`, do NOT mark the edge blocked — battle completion clears the `var` automatically!\n")

    md.append("## 5. Terrain & Traversal Mechanics Across All 518 Maps (from `map.bin` + `metatile_attributes.bin`)\n")
    md.append("| Terrain / Hazard | Maps Containing It | Top Examples (tile count) | Generic Requirement |")
    md.append("| --- | ---: | --- | --- |")
    for bucket in TERRAIN_BUCKETS:
        ml = sorted(terrain_map_lists[bucket], key=lambda t: -t[1])
        top = ", ".join(f"`{m}`({c})" for m, c in ml[:5])
        md.append(f"| `{bucket}` | {len(ml)} | {top} | Physical metatile behavior rule |")
    md.append("")

    md.append(f"## 6. Tall Sliced Indoor Maps (`height >= 40`: {len(tall_sliced)}) & Dark Caves (`requires_flash`: {len(dark_caves)})\n")
    md.append("- **Tall Sliced Indoors**: " + ", ".join(f"`{x['map']}`({x['w']}x{x['h']})" for x in tall_sliced))
    md.append("- **Dark Caves (`requires_flash=true`)**: " + ", ".join(f"`{m}`" for m in sorted(dark_caves)))
    md.append("- **Harness `MAP_OVERRIDES`**: " + ", ".join(f"`{m}`" for m in override_maps))
    md.append("")

    md.append("## 7. Trainer Sightline Types\n")
    for tt, cnt in trainer_sight_stats.most_common():
        md.append(f"- `{tt}`: {cnt} trainers")
    md.append("\n**Generic Handling**: `TRAINER_TYPE_SEE_ALL_DIRECTIONS` rotates in place (4-way cone); `TRAINER_TYPE_BURIED` springs from sand/ash tiles; paired adjacent trainers trigger **2v2 Double Battles** (`battle_target_2v2` -> `battle_2v2_foe_focus`).\n")

    p_03 = OUT_DIR / "03_obstacles_npcs_exceptions.md"
    p_03.write_text("\n".join(md), encoding="utf-8")

    print(f"Wrote {p_02.name} & {p_03.name}")
    print(f"  Maps={stats['total_maps']}, Warps={stats['total_warps']}, Conns={stats['total_connections']}")
    print(f"  HM obstacles={dict(hm_counts)}")
    print(f"  Stationary NPCs={stats['total_stationary_npcs']} (chokepoint={len(chokepoint_stationary)}, flag-gated={len(gated_choke_npcs)})")
    print(f"  Wandering NPCs={stats['total_wandering_npcs']} (chokepoint={len(chokepoint_wandering)})")
    print(f"  Trainers={stats['total_trainers']} ({dict(trainer_sight_stats)})")
    print(f"  Coord events={stats['total_coord_events']} (pushback={coord_by_kind['escort_or_pushback_roadblock']}, ambush={coord_by_kind['forced_battle_or_ambush']})")
    print(f"  Pickups={stats['total_pickups']}, Hidden items={stats['total_hidden_items']}, Dark caves={len(dark_caves)}, Tall sliced={len(tall_sliced)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
