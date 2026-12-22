#!/usr/bin/env python3
"""
Porymap JSON Map Builder

Builds a complete JSON map structure from porymap data (map.json + map.bin)
that can be passed to the LLM for navigation.

The JSON structure includes:
- Full grid with walkability (from map.bin)
- Warp points (from map.json)
- Object events/NPCs (from map.json)
- Connections to adjacent maps (from map.json)
- Dimensions and metadata
"""

import re
import sys
import json
import copy
from collections import deque
from functools import lru_cache
from pathlib import Path
from typing import Dict, List, Optional, Tuple, Any

# Add parent directory to path for imports
sys.path.insert(0, str(Path(__file__).parent.parent))

from utils.mapping.map_formatter import format_tile_to_symbol
from utils.mapping.pokeemerald_parser import PokeemeraldMapLoader, PokeemeraldLayoutParser
from pokemon_env.enums import MetatileBehavior

# Metatile behaviors that make a warp event actually trigger when the player
# steps on it (pokeemerald IsWarpMetatileBehavior + arrow warps). A map header
# can also carry warp events on plain (behavior 0) tiles - e.g. Lavaridge Gym
# has 4 such decoys per floor - and the game ignores those completely. The
# runtime must not treat them as usable warp candidates.
WARP_TRIGGER_BEHAVIORS = frozenset({
    13, 14, 15, 41, 96, 97, 98, 99, 100, 101, 103, 104, 105, 106, 107, 108, 109,
    110, 112, 139, 140, 141, 190, 234,
})

# Elite Four rooms: the static layout shows the CLOSED door metatile (behavior
# NORMAL), and a post-battle script opens it with setmetatile
# (PokemonLeague_EliteFour_SetAdvanceToNextRoomMetatiles: 6,1 OpenDoor_Frame and
# 6,2 OpenDoor_Opening; WalkInCloseDoor closes the entry door behind you).
# The warp events are real - keep them even though the static behavior is 0.
SCRIPTED_DOOR_MAPS = frozenset({
    "EverGrandeCity_SidneysRoom",
    "EverGrandeCity_PhoebesRoom",
    "EverGrandeCity_GlaciasRoom",
    "EverGrandeCity_DrakesRoom",
    "EverGrandeCity_ChampionsRoom",
})

_SCRIPTED_DOOR_RE = re.compile(r"^\s*setmetatile\s+(\d+)\s*,\s*(\d+)\s*,\s*(\w+)", re.M)


@lru_cache(maxsize=None)
def scripted_door_tiles(pokeemerald_root: Path, map_name: str) -> frozenset:
    """Tiles that the map's own script turns into a door or room entrance.

    The static layout shows such a door closed (behavior NORMAL), so the
    behavior check alone would drop a warp the player can use later.
    """
    folder = Path(pokeemerald_root) / "data" / "maps" / map_name
    try:
        text = (folder / "scripts.inc").read_text(encoding="utf-8", errors="replace")
        signs = json.loads((folder / "map.json").read_text(encoding="utf-8")).get("bg_events") or []
    except (OSError, ValueError):
        return frozenset()
    entrances = {
        (int(x), int(y))
        for x, y, tile in _SCRIPTED_DOOR_RE.findall(text)
        if "RoomEntrance" in tile
    }
    # A sign on the warp tile itself whose script runs `warpdoor`: pressing A
    # opens the door and moves the player.
    if re.search(r"^\s*warpdoor\s", text, re.M):
        entrances |= {(s["x"], s["y"]) for s in signs if s.get("type") == "sign"}
    return frozenset(entrances)


def tile_to_symbol(tile_tuple: Tuple[int, Any, int, int], location_name: str = "") -> str:
    """Proxy to shared formatter so behaviour-based symbols stay in sync."""
    if not tile_tuple:
        return '?'
    return format_tile_to_symbol(tile_tuple, location_name=location_name)


def _ice_neighbors(p):
    x, y = p
    return ((x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1))


def _ice_hamiltonian_path(tiles, starts, ends, limit=2_000_000):
    """DFS Hamiltonian path over a small ice component (Warnsdorff order)."""
    tiles = set(tiles)
    ends = set(ends)
    if not tiles:
        return []
    for start in sorted(starts):
        if start not in tiles:
            continue
        path = [start]
        seen = {start}
        budget = [limit]

        def dfs(p):
            budget[0] -= 1
            if budget[0] < 0:
                raise RuntimeError("ice plan search budget exhausted")
            if len(path) == len(tiles):
                return p in ends
            cand = [n for n in _ice_neighbors(p) if n in tiles and n not in seen]
            cand.sort(
                key=lambda n: sum(
                    1 for q in _ice_neighbors(n) if q in tiles and q not in seen
                )
            )
            for n in cand:
                seen.add(n)
                path.append(n)
                if dfs(n):
                    return True
                seen.discard(n)
                path.pop()
            return False

        if dfs(start):
            return path
    return None


def _build_ice_plan(metatiles, thin, stairs, entrance_pts):
    """Ordered walk plan: each ice component once, then its unlocked stairs.

    `stairs` is [[x, y, threshold], ...]; thresholds open the stair pairs from
    the bottom up.  Returns [] when no plan can be built (runtime falls back).
    """
    remaining = set(thin)
    walkable = set()
    for y, row in enumerate(metatiles):
        for x, t in enumerate(row):
            try:
                beh = int(t[1]) & 0xFF
                coll = int(t[2])
            except (TypeError, ValueError, IndexError):
                continue
            if coll == 0 and beh not in (38, 39, 71):
                walkable.add((x, y))

    frontier = set()
    queue = deque(p for p in entrance_pts if p in walkable)
    frontier.update(queue)
    while queue:
        p = queue.popleft()
        for n in _ice_neighbors(p):
            if n in walkable and n not in frontier:
                frontier.add(n)
                queue.append(n)

    groups = {}
    for x, y, thr in stairs:
        groups.setdefault(int(thr), set()).add((x, y))

    plan = []
    prev_stairs = None
    for thr in sorted(groups):
        st = groups[thr]
        anchor = prev_stairs if prev_stairs is not None else frontier
        starts = {
            p for p in remaining if any(n in anchor for n in _ice_neighbors(p))
        }
        ends = {p for p in remaining if any(n in st for n in _ice_neighbors(p))}
        comp = set()
        if starts:
            stack = [next(iter(starts))]
            comp = {stack[0]}
            while stack:
                p = stack.pop()
                for n in _ice_neighbors(p):
                    if n in remaining and n not in comp:
                        comp.add(n)
                        stack.append(n)
        path = _ice_hamiltonian_path(comp, starts & comp, ends & comp) if comp else None
        if path is None:
            return []
        plan.extend(path)
        remaining -= set(path)
        # walk the stair pair in the order that continues from the path end
        cur = path[-1]
        pending = set(st)
        while pending:
            nxt = next((n for n in _ice_neighbors(cur) if n in pending), None)
            if nxt is None:
                return []
            plan.append(nxt)
            pending.discard(nxt)
            cur = nxt
        prev_stairs = st
    if remaining:
        return []
    return plan


def build_json_map(map_name: str, pokeemerald_root: Path, 
                   include_grid: bool = True,
                   include_ascii: bool = True,
                   badge_count: int = 0) -> Optional[Dict[str, Any]]:
    """
    Build a complete JSON map structure from porymap data.
    
    Args:
        map_name: Map name (e.g., "OldaleTown", "LittlerootTown")
        pokeemerald_root: Root directory of pokeemerald project
        include_grid: Include full grid data as JSON (True) or just metadata (False)
        include_ascii: Include ASCII representation for visualization
        badge_count: Number of badges player has (for game-state-aware map selection)
        
    Returns:
        Dictionary with complete map data in JSON-serializable format
        {
            "name": "OldaleTown",
            "id": "MAP_OLDALE_TOWN",
            "dimensions": {"width": 20, "height": 20},
            "grid": [[".", "#", ...], ...],  # Optional: full grid
            "ascii": "...",  # Optional: ASCII visualization
            "warps": [...],
            "objects": [...],
            "connections": [...],
            "metadata": {...}
        }
    """
    pokeemerald_root = Path(pokeemerald_root)
    
    # Load map data
    map_loader = PokeemeraldMapLoader(pokeemerald_root)
    map_data = map_loader.load_map(map_name)
    
    if not map_data:
        return None
    
    # Get layout parser
    layout_parser = PokeemeraldLayoutParser(pokeemerald_root)
    
    # Get layout name
    layout_name = map_loader.get_layout_name_from_map(map_name)

    # Real layout metatiles (with metatile behavior). Used only for the warp
    # triggerable decision: an ASCII override can omit door symbols (e.g.
    # LavaridgeTown's gym door is '#' in the override but ANIMATED_DOOR in the
    # layout), so behavior must come from the layout itself.
    layout_beh_metatiles = None
    if layout_name:
        try:
            layout_beh_metatiles = layout_parser.get_metatiles_with_behavior(layout_name)
        except Exception:
            layout_beh_metatiles = None

    # Parse tile data if layout available
    grid = None
    ascii_map = None
    dimensions = {"width": 0, "height": 0}

    # Check for map overrides (game-state-aware selection + partial/full overrides)
    from utils.mapping.ascii_map_loader import get_effective_map_name, get_override, ascii_to_metatiles
    
    effective_map_name = get_effective_map_name(map_name, badge_count=badge_count)
    override = get_override(effective_map_name)
    
    # Load base metatiles from porymap (or override ASCII if provided)
    metatiles = None
    if override and 'ascii' in override:
        # Use override ASCII - convert to metatiles
        metatiles = ascii_to_metatiles(override['ascii'], effective_map_name)
        if metatiles:
            dimensions = {"width": len(metatiles[0]), "height": len(metatiles)}
    
    # Fall back to binary map.bin files if no ASCII override
    if metatiles is None and layout_name:
        # Get metatiles with behavior
        metatiles = layout_parser.get_metatiles_with_behavior(layout_name)

        if metatiles:
            height = len(metatiles)
            width = len(metatiles[0]) if height > 0 else 0
            dimensions = {"width": width, "height": height}

    # Build grid and ASCII for any metatiles (corrected or binary)
    ascii_from_override = False
    if metatiles:
        height = len(metatiles)
        width = len(metatiles[0]) if height > 0 else 0

        # Build grid
        if include_grid:
            grid = []
            for row in metatiles:
                grid_row = []
                for tile in row:
                    symbol = tile_to_symbol(tile, map_name)
                    grid_row.append(symbol)
                grid.append(grid_row)

        # Store raw tiles with elevation for pathfinding
        raw_tiles = metatiles  # Already in format (tile_id, behavior, collision, elevation)

        # Build ASCII representation
        if include_ascii:
            ascii_lines = []
            for row in metatiles:
                line = "".join(tile_to_symbol(tile, map_name) for tile in row)
                ascii_lines.append(line)

            # Overlay special object markers (TV, Clock, etc.)
            # This must be done BEFORE joining ascii_lines into ascii_map
            ascii_grid = [list(line) for line in ascii_lines]

            # Define special object graphics IDs and their symbols
            special_object_markers = {
                # TVs - common graphics_id for TV objects
                "OBJ_EVENT_GFX_ITEM_BALL": "I",  # Item balls
                "OBJ_EVENT_GFX_CUTTABLE_TREE": "T",  # Tree
                # Add more as needed
            }

            # Mark background events (clocks, PCs, etc.) on the ASCII map
            for bg_event in map_data.get("bg_events", []):
                bg_x = bg_event.get("x", 0)
                bg_y = bg_event.get("y", 0)
                script = bg_event.get("script", "")

                # Check if position is valid
                if 0 <= bg_y < len(ascii_grid) and 0 <= bg_x < len(ascii_grid[bg_y]):
                    # Clock events
                    if "WallClock" in script or "Clock" in script:
                        ascii_grid[bg_y][bg_x] = 'K'  # Clock marker
                    # PC events (script often ends with _PC or contains EventScript_PC)
                    elif "PC" in script:
                        ascii_grid[bg_y][bg_x] = 'P'  # PC marker
                    # TV/GameCube/Notebook events
                    elif "TV" in script or "GameCube" in script or "Notebook" in script:
                        ascii_grid[bg_y][bg_x] = 'V'  # TV/notebook marker

            # Convert back to strings
            ascii_lines = [''.join(row) for row in ascii_grid]
            ascii_map = "\n".join(ascii_lines)

            # When an override provides ASCII, use it verbatim so P/V/K/S/I/D match exactly
            # (rebuilding from metatiles can change symbols, and binary fallback can differ)
            if override and "ascii" in override:
                override_ascii = "\n".join(
                    line.strip() for line in override["ascii"].strip().split("\n") if line.strip()
                )
                if override_ascii:
                    ascii_map = override_ascii
                    ascii_from_override = True
    
    # Extract warps
    warps = []
    warp_positions = set()  # Track warp positions for grid overlay
    needs_north_extension = False  # Track if we need to extend the grid north
    needs_south_extension = False  # Track if we need to extend the grid south
    needs_east_extension = False  # Track if we need to extend the grid east
    needs_west_extension = False  # Track if we need to extend the grid west
    max_warp_y = 0  # Track the maximum warp Y position
    max_warp_x = 0  # Track the maximum warp X position
    min_warp_x = float('inf')  # Track the minimum warp X position
    min_warp_y = float('inf')  # Track the minimum warp Y position

    for warp in map_data.get("warp_events", []):
        original_warp_x = warp.get("x", 0)
        original_warp_y = warp.get("y", 0)
        warp_x = original_warp_x
        warp_y = original_warp_y
        triggerable = True
        try:
            # Override maps with a coordinate offset (local = rom - offset)
            # cannot be looked up in the raw layout; leave them unfiltered.
            has_offset = bool(
                override and (override.get('offset_x') or override.get('offset_y'))
            )
            if map_name in SCRIPTED_DOOR_MAPS or (
                original_warp_x, original_warp_y
            ) in scripted_door_tiles(pokeemerald_root, map_name):
                triggerable = True
            elif not has_offset and layout_beh_metatiles is not None:
                beh = layout_beh_metatiles[original_warp_y][original_warp_x][1]
                triggerable = int(beh) in WARP_TRIGGER_BEHAVIORS
        except (TypeError, IndexError, KeyError, ValueError):
            triggerable = True

        # Adjust warps that are AT map edges (detected by blocked tiles beyond them)
        # Map edge warps need offset since players transition from adjacent maps
        # BUT: Skip adjustment for override maps since coordinates are already exact
        if layout_name and metatiles and include_grid and grid and not override:
            height = len(grid)
            width = len(grid[0]) if height > 0 else 0

            # Check if north of warp is blocked (edge warp going north)
            # Bounds check: ensure warp_x is valid for the row above
            north_blocked = False
            if warp_y - 1 < 0:
                north_blocked = True  # Out of bounds (top edge)
            elif warp_y - 1 < len(grid) and warp_x < len(grid[warp_y - 1]):
                north_blocked = grid[warp_y - 1][warp_x] == '#'
            else:
                north_blocked = True  # Out of bounds (row width)

            if north_blocked:
                # Check if entire row north is blocked
                is_north_edge = True
                if warp_y - 1 >= 0:
                    # Check surrounding tiles to confirm it's a map edge
                    for check_x in range(max(0, warp_x - 2), min(width, warp_x + 3)):
                        if warp_y - 1 >= 0 and warp_y - 1 < len(grid) and check_x < len(grid[warp_y - 1]):
                            if grid[warp_y - 1][check_x] != '#':
                                is_north_edge = False
                                break

                if is_north_edge:
                    warp_y -= 1
                    if warp_y < 0:
                        needs_north_extension = True

            # Check if south of warp is blocked (edge warp going south)
            south_blocked = False
            if warp_y + 1 >= height:
                south_blocked = True  # Out of bounds (bottom edge)
            elif warp_y + 1 < len(grid) and warp_x < len(grid[warp_y + 1]):
                south_blocked = grid[warp_y + 1][warp_x] == '#'
            else:
                south_blocked = True  # Out of bounds (row width)

            if south_blocked:
                # Check if entire row south is blocked
                is_south_edge = True
                if warp_y + 1 < height:
                    # Check surrounding tiles to confirm it's a map edge
                    for check_x in range(max(0, warp_x - 2), min(width, warp_x + 3)):
                        if warp_y + 1 < height and warp_y + 1 < len(grid) and check_x < len(grid[warp_y + 1]):
                            if grid[warp_y + 1][check_x] != '#':
                                is_south_edge = False
                                break

                if is_south_edge:
                    warp_y += 1
                    if warp_y >= height:
                        needs_south_extension = True

            # Check if east of warp is blocked (edge warp going east)
            east_blocked = False
            if warp_x + 1 >= width:
                east_blocked = True  # Out of bounds (right edge)
            elif warp_y < len(grid) and warp_x + 1 < len(grid[warp_y]):
                east_blocked = grid[warp_y][warp_x + 1] == '#'
            else:
                east_blocked = True  # Out of bounds (row width)

            if east_blocked:
                # Check if entire column east is blocked
                is_east_edge = True
                if warp_x + 1 < width:
                    for check_y in range(max(0, warp_y - 2), min(height, warp_y + 3)):
                        if check_y < len(grid) and warp_x + 1 < len(grid[check_y]):
                            if grid[check_y][warp_x + 1] != '#':
                                is_east_edge = False
                                break

                if is_east_edge:
                    warp_x += 1
                    if warp_x >= width:
                        needs_east_extension = True

            # Check if west of warp is blocked (edge warp going west)
            west_blocked = False
            if warp_x - 1 < 0:
                west_blocked = True  # Out of bounds (left edge)
            elif warp_y < len(grid) and warp_x - 1 < len(grid[warp_y]):
                west_blocked = grid[warp_y][warp_x - 1] == '#'
            else:
                west_blocked = True  # Out of bounds (row width)

            if west_blocked:
                # Check if entire column west is blocked
                is_west_edge = True
                if warp_x - 1 >= 0:
                    for check_y in range(max(0, warp_y - 2), min(height, warp_y + 3)):
                        if check_y < len(grid) and warp_x - 1 < len(grid[check_y]):
                            if grid[check_y][warp_x - 1] != '#':
                                is_west_edge = False
                                break

                if is_west_edge:
                    warp_x -= 1
                    if warp_x < 0:
                        needs_west_extension = True

            # Clear the original door marker if we adjusted the position
            if (warp_x != original_warp_x or warp_y != original_warp_y) and include_ascii and ascii_map:
                ascii_lines = ascii_map.split('\n')
                if 0 <= original_warp_y < len(ascii_lines) and 0 <= original_warp_x < len(ascii_lines[0]):
                    ascii_grid = [list(line) for line in ascii_lines]
                    if ascii_grid[original_warp_y][original_warp_x] in ['D', 'S']:
                        ascii_grid[original_warp_y][original_warp_x] = '.'
                    ascii_map = '\n'.join([''.join(row) for row in ascii_grid])

        max_warp_y = max(max_warp_y, warp_y)
        max_warp_x = max(max_warp_x, warp_x)
        min_warp_x = min(min_warp_x, warp_x)
        min_warp_y = min(min_warp_y, warp_y)

        warps.append({
            "x": warp_x,
            "y": warp_y,
            "elevation": warp.get("elevation", 0),
            "dest_map": warp.get("dest_map", "?"),
            "dest_warp_id": warp.get("dest_warp_id", 0),
            "triggerable": triggerable,
        })

        # Track warp position for grid overlay. Non-triggerable warp events are
        # plain floor tiles in the game, so do not overlay them as D/S (the
        # runtime's A* blocks D/S tiles as warp tiles).
        if triggerable:
            warp_positions.add((warp_x, warp_y))

    # Extend grid and ASCII if warps go out of bounds
    if layout_name and metatiles:
        # North extension (prepend rows)
        if needs_north_extension:
            extra_rows_needed = abs(min_warp_y)

            if include_grid and grid:
                # Prepend blocked rows at the top
                for _ in range(extra_rows_needed):
                    grid.insert(0, ['#'] * len(grid[0]))

            if include_ascii and ascii_map:
                ascii_lines = ascii_map.split('\n')
                # Prepend blocked rows at the top
                for _ in range(extra_rows_needed):
                    ascii_lines.insert(0, '#' * len(ascii_lines[0]))
                ascii_map = '\n'.join(ascii_lines)

            # Adjust all warp Y positions to account for the prepended rows
            for w in warps:
                w["y"] += extra_rows_needed

            # Also update warp_positions set with adjusted coordinates
            warp_positions = {(x, y + extra_rows_needed) for x, y in warp_positions}

            height = len(metatiles) + extra_rows_needed
            dimensions["height"] = height

        # South extension
        if needs_south_extension:
            extra_rows_needed = max_warp_y - len(metatiles) + 1

            if include_grid and grid:
                for _ in range(extra_rows_needed):
                    grid.append(['#'] * len(grid[0]))

            if include_ascii and ascii_map:
                ascii_lines = ascii_map.split('\n')
                for _ in range(extra_rows_needed):
                    ascii_lines.append('#' * len(ascii_lines[0]))
                ascii_map = '\n'.join(ascii_lines)

            height = len(metatiles) + extra_rows_needed
            dimensions["height"] = height

        # East extension
        if needs_east_extension:
            extra_cols_needed = max_warp_x - len(metatiles[0]) + 1

            if include_grid and grid:
                for row in grid:
                    row.extend(['#'] * extra_cols_needed)

            if include_ascii and ascii_map:
                ascii_lines = ascii_map.split('\n')
                ascii_lines = [line + '#' * extra_cols_needed for line in ascii_lines]
                ascii_map = '\n'.join(ascii_lines)

            width = len(metatiles[0]) + extra_cols_needed
            dimensions["width"] = width

        # West extension (prepend columns)
        if needs_west_extension:
            extra_cols_needed = abs(min_warp_x)

            if include_grid and grid:
                for row in grid:
                    # Prepend blocked tiles to the left
                    for _ in range(extra_cols_needed):
                        row.insert(0, '#')

            if include_ascii and ascii_map:
                ascii_lines = ascii_map.split('\n')
                ascii_lines = ['#' * extra_cols_needed + line for line in ascii_lines]
                ascii_map = '\n'.join(ascii_lines)

            # Adjust all warp X positions to account for the prepended columns
            for w in warps:
                w["x"] += extra_cols_needed

            # Also update warp_positions set with adjusted coordinates
            warp_positions = {(x + extra_cols_needed, y) for x, y in warp_positions}

            width = len(metatiles[0]) + extra_cols_needed
            dimensions["width"] = width

    # CRITICAL: Overlay warp symbols on grid and ASCII after extracting warp positions
    # This ensures warps are always marked as walkable, even if the underlying tile
    # is NORMAL with collision (like Petalburg Gym doors)
    if layout_name and metatiles:
        # Update grid (JSON format)
        if include_grid and grid:
            for warp_x, warp_y in warp_positions:
                if 0 <= warp_y < len(grid) and 0 <= warp_x < len(grid[0]):
                    # Get current symbol
                    current_symbol = grid[warp_y][warp_x]
                    # Only override if it's not already a door/stairs
                    # Use 'D' for exit doors (to Petalburg City), 'S' for internal warps
                    warp_dest = None
                    for warp in warps:
                        if warp['x'] == warp_x and warp['y'] == warp_y:
                            warp_dest = warp.get('dest_map', '')
                            break

                    if current_symbol not in ['D', 'S']:
                        # External doors (exits) use 'D', internal warps use 'S'
                        if warp_dest and 'PETALBURG_CITY_GYM' not in warp_dest:
                            grid[warp_y][warp_x] = 'D'
                        else:
                            grid[warp_y][warp_x] = 'S'

        # Update ASCII representation
        if include_ascii and ascii_map:
            ascii_grid = [list(line) for line in ascii_map.split('\n')]
            for warp_x, warp_y in warp_positions:
                if 0 <= warp_y < len(ascii_grid) and 0 <= warp_x < len(ascii_grid[0]):
                    current_symbol = ascii_grid[warp_y][warp_x]

                    # Get warp destination
                    warp_dest = None
                    for warp in warps:
                        if warp['x'] == warp_x and warp['y'] == warp_y:
                            warp_dest = warp.get('dest_map', '')
                            break

                    if current_symbol not in ['D', 'S']:
                        # External doors use 'D', internal warps use 'S'
                        if warp_dest and 'PETALBURG_CITY_GYM' not in warp_dest:
                            ascii_grid[warp_y][warp_x] = 'D'
                        else:
                            ascii_grid[warp_y][warp_x] = 'S'

            # Rebuild ASCII map from grid
            ascii_map = '\n'.join(''.join(row) for row in ascii_grid)
    
    # Extract objects - use override if provided, else porymap data
    if override and 'objects' in override:
        objects = override['objects']
    else:
        objects = []
        for idx, obj in enumerate(map_data.get("object_events", [])):
            objects.append({
                # Map JSONs without explicit local_id use 1-based object order,
                # matching the runtime ObjectEventTemplate localId.
                "local_id": obj.get("local_id") or str(idx + 1),
                "x": obj.get("x", 0),
                "y": obj.get("y", 0),
                "elevation": obj.get("elevation", 0),
                "graphics_id": obj.get("graphics_id", "?"),
                "movement_type": obj.get("movement_type", "?"),
                "movement_range_x": obj.get("movement_range_x", 0),
                "movement_range_y": obj.get("movement_range_y", 0),
                "trainer_type": obj.get("trainer_type", "?"),
                "trainer_sight_or_berry_tree_id": obj.get("trainer_sight_or_berry_tree_id", "?"),
                "flag": obj.get("flag", "0"),
            })
    
    # Extract connections - use override if provided, else porymap data
    if override and 'connections' in override:
        connections = override['connections']
    else:
        connections = []
        connections_data = map_data.get("connections")
        if connections_data is not None:
            for conn in connections_data:
                connections.append({
                    "direction": conn.get("direction", "?"),
                    "offset": conn.get("offset", 0),
                    "map": conn.get("map", "?")
                })
    
    # Extract bg_events (PC, clock, TV, notebook, etc.) - use override if provided, else porymap data
    if override and 'bg_events' in override:
        bg_events = override['bg_events']
    else:
        bg_events = []
        for bg in map_data.get("bg_events", []):
            bg_events.append({
                "type": bg.get("type", "?"),
                "x": bg.get("x", 0),
                "y": bg.get("y", 0),
                "elevation": bg.get("elevation", 0),
                "player_facing_dir": bg.get("player_facing_dir", "?"),
                "script": bg.get("script", "?")
            })
    
    # Use override warps if provided (already extracted above, but override takes precedence)
    if override and 'warps' in override:
        warps = override['warps']
        # Rebuild warp_positions for grid overlay
        warp_positions = {(w['x'], w['y']) for w in warps}

    # Coord-event triggers (gym switches, puzzle floor triggers, scripted
    # roadblocks) are not represented in map.bin. Expose them so the runtime
    # can mark reachable trigger tiles as '*' instead of treating the room as
    # having no remaining goals.
    if override and 'coord_events' in override:
        coord_events = override['coord_events']
    else:
        coord_events = [
            {
                "type": ce.get("type", "trigger"),
                "x": ce.get("x", 0),
                "y": ce.get("y", 0),
                "elevation": ce.get("elevation", 0),
                "var": ce.get("var", ""),
                "var_value": ce.get("var_value", ""),
                "script": ce.get("script", ""),
            }
            for ce in map_data.get("coord_events", [])
        ]

    # Only gym switch/puzzle coord-events are exposed as runtime trigger tiles.
    # Other indoor coord-events are story/escort triggers and must not change
    # arena/puzzle classification as a side effect.
    is_gym_map = map_data.get("battle_scene") == "MAP_BATTLE_SCENE_GYM"
    trigger_tiles = [
        {"x": ce.get("x", 0), "y": ce.get("y", 0), "elevation": ce.get("elevation", 0)}
        for ce in coord_events
        if is_gym_map and ce.get("type", "trigger") == "trigger"
    ]

    # Build complete JSON structure
    json_map = {
        "name": effective_map_name if override else map_data.get("name", map_name),
        "id": map_data.get("id", f"MAP_{map_name.upper()}"),
        "dimensions": dimensions,
        "warps": warps,
        "objects": objects,
        "bg_events": bg_events,
        "coord_events": coord_events,
        "trigger_tiles": trigger_tiles,
        "connections": connections,
    }
    
    # Add grid and ASCII if requested
    if include_grid and grid:
        json_map["grid"] = grid
    
    if include_ascii and ascii_map:
        json_map["ascii"] = ascii_map
        if ascii_from_override:
            json_map["ascii_from_override"] = True
    
    # Include raw tiles with elevation for pathfinding elevation checks
    if metatiles:
        json_map["raw_tiles"] = metatiles

    # Rotating-tile puzzle (Mossdeep Gym): the arrow metatiles 0x250..0x277
    # encode (color row, direction) as color=(mt-0x250)//8, dir=(mt-0x250)%8
    # (dir 0..3 = right/down/left/up; row width 8 per METATILE_ROW_WIDTH).
    # Stepping on a same-color floor switch shifts every statue standing on
    # that color's arrow one tile along the arrow and turns its facing
    # (pokeemerald src/rotating_tile_puzzle.c). Expose the puzzle so the
    # runtime can model the moving statue obstacles instead of the stale grid.
    if metatiles:
        rot_tiles = []
        for ry, row in enumerate(metatiles):
            for rx, t in enumerate(row):
                try:
                    mt = int(t[0]) & 0x3FF
                except (TypeError, ValueError, IndexError):
                    continue
                if 0x250 <= mt < 0x250 + 5 * 8:
                    d = mt - 0x250
                    if d % 8 < 4:
                        rot_tiles.append([rx, ry, d // 8, d % 8])
        if rot_tiles:
            statue_pts = [
                [o.get("x", 0), o.get("y", 0)]
                for o in map_data.get("object_events", [])
                if str(o.get("graphics_id", "")) == "OBJ_EVENT_GFX_TRICK_HOUSE_STATUE"
            ]
            switch_colors = {"Yellow": 0, "Blue": 1, "Green": 2, "Purple": 3, "Red": 4}
            rot_switches = []
            for ce in coord_events:
                sc = str(ce.get("script", ""))
                for cname, cnum in switch_colors.items():
                    if cname + "FloorSwitch" in sc:
                        rot_switches.append([ce.get("x", 0), ce.get("y", 0), cnum])
                        break
            # raw (game) self-map teleport pairs - the builder-shifted warp list
            # is only the runtime's approach-tile view, so use warp_events here.
            warp_pairs = []
            we = map_data.get("warp_events", [])
            for w in we:
                if w.get("dest_map") == map_data.get("id"):
                    try:
                        dw = we[int(w.get("dest_warp_id", -1))]
                    except (ValueError, IndexError, TypeError):
                        continue
                    warp_pairs.append([w.get("x", 0), w.get("y", 0), dw.get("x", 0), dw.get("y", 0)])
            # Goal objects of the puzzle: the gym leaders (Tate & Liza). The
            # solver goal is a state whose reachable component touches one of
            # them (not just "max reachable area", which stalls in a local
            # purple-switch cycle after an off-plan press).
            leader_pts = [
                [o.get("x", 0), o.get("y", 0)]
                for o in map_data.get("object_events", [])
                if str(o.get("graphics_id", "")) in (
                    "OBJ_EVENT_GFX_TATE", "OBJ_EVENT_GFX_LIZA")
            ]
            # Static solid objects (trainers, gym guide, ...). The state's Map
            # Data (JSON) objects list is reconciled/filtered at gym entry
            # (observed: objects=1), so the solver cannot rely on map.objects
            # for NPC obstacles -> the NPC-aware solution needs these static
            # blockers from the template.
            blocker_pts = [
                [o.get("x", 0), o.get("y", 0)]
                for o in map_data.get("object_events", [])
                if "STATUE" not in str(o.get("graphics_id", ""))
            ]
            json_map["rotating_tiles"] = {
                "tiles": rot_tiles,
                "statues": statue_pts,
                "switches": rot_switches,
                "warp_pairs": warp_pairs,
                "leaders": leader_pts,
                "blockers": blocker_pts,
            }

    # Sootopolis Gym ice puzzle: THIN_ICE (38) cracks when stepped on and
    # breaks on the next step (fall to B1F); the three stair pairs
    # (SLIDE_SOUTH 71 tiles) unlock at VAR_ICE_STEP_COUNT 8 / 28 / 67
    # (pokeemerald field_tasks.c / SootopolisCity_Gym_1F/scripts.inc).
    # The count starts at 1 and each unlock adds 1 -> 7 + 19 + 38 = 64 =
    # the number of THIN_ICE tiles: a Hamiltonian path over the ice.
    if metatiles:
        ice_thin = []
        ice_stair_tiles = []
        for ry, row in enumerate(metatiles):
            for rx, t in enumerate(row):
                try:
                    b = int(t[1]) & 0xFF
                except (TypeError, ValueError, IndexError):
                    continue
                if b == 38:
                    ice_thin.append((rx, ry))
                elif b == 71:
                    ice_stair_tiles.append((rx, ry))
        if ice_thin and ice_stair_tiles:
            ice_thresholds = (8, 28, 67)
            stair_rows = sorted({y for _, y in ice_stair_tiles}, reverse=True)
            stair_threshold = {
                y: ice_thresholds[min(i // 2, len(ice_thresholds) - 1)]
                for i, y in enumerate(stair_rows)
            }
            ice_stairs = [[x, y, stair_threshold[y]] for x, y in ice_stair_tiles]
            entrance_pts = [
                (int(w.get("x", 0)), int(w.get("y", 0)))
                for w in map_data.get("warp_events", [])
                if str(w.get("dest_map", "")) != str(map_data.get("id", ""))
            ]
            ice_plan = _build_ice_plan(metatiles, ice_thin, ice_stairs, entrance_pts)
            json_map["ice_puzzle"] = {
                "thin": [[x, y] for x, y in ice_thin],
                "stairs": ice_stairs,
                "plan": [[x, y] for x, y in ice_plan],
            }

    return json_map


@lru_cache(maxsize=3)
def _build_json_map_for_llm_cached(
    map_name: str,
    pokeemerald_root_str: str,
    badge_count: int,
) -> Optional[Dict[str, Any]]:
    """Cache static porymap builds to avoid repeated filesystem parsing."""
    return build_json_map(
        map_name=map_name,
        pokeemerald_root=Path(pokeemerald_root_str),
        include_grid=True,
        include_ascii=True,
        badge_count=badge_count,
    )


def build_json_map_for_llm(map_name: str, pokeemerald_root: Path, badge_count: int = 0) -> Optional[Dict[str, Any]]:
    """
    Build a JSON map optimized for LLM consumption.
    
    This version includes:
    - Full grid as nested arrays (for coordinate-based queries)
    - ASCII visualization (for human readability)
    - All important navigation features (warps, objects, connections)
    - Game-state-aware map selection (e.g., Petalburg Gym lobby vs full gym)
    
    Args:
        map_name: Map name (e.g., "OldaleTown")
        pokeemerald_root: Root directory of pokeemerald project
        badge_count: Number of badges player has (for game-state-aware map selection)
        
    Returns:
        JSON-serializable dictionary optimized for LLM
    """
    cached_map = _build_json_map_for_llm_cached(
        map_name=map_name,
        pokeemerald_root_str=str(Path(pokeemerald_root).resolve()),
        badge_count=badge_count,
    )
    if cached_map is None:
        return None
    # Callers mutate map data (overlay/elevation filtering), so return a deep copy.
    return copy.deepcopy(cached_map)


def save_json_map(map_name: str, pokeemerald_root: Path, output_path: Path):
    """
    Build and save a JSON map to file.
    
    Args:
        map_name: Map name to build
        pokeemerald_root: Root directory of pokeemerald project
        output_path: Where to save the JSON file
    """
    json_map = build_json_map_for_llm(map_name, pokeemerald_root)
    
    if not json_map:
        raise ValueError(f"Could not build map for: {map_name}")
    
    output_path = Path(output_path)
    output_path.parent.mkdir(parents=True, exist_ok=True)
    
    with open(output_path, 'w') as f:
        json.dump(json_map, f, indent=2)
    
    print(f"✅ Saved JSON map to: {output_path}")
    print(f"   Map: {map_name}")
    print(f"   Dimensions: {json_map['dimensions']['width']}x{json_map['dimensions']['height']}")
    print(f"   Warps: {len(json_map['warps'])}")
    print(f"   Objects: {len(json_map['objects'])}")


if __name__ == "__main__":
    import argparse
    
    parser = argparse.ArgumentParser(description="Build JSON map from porymap data")
    parser.add_argument("--map", type=str, required=True, help="Map name (e.g., OldaleTown)")
    parser.add_argument("--root", type=str, default="../pokeemerald", help="Pokeemerald root directory")
    parser.add_argument("--output", type=str, help="Output JSON file path")
    parser.add_argument("--print", action="store_true", help="Print JSON to stdout")
    
    args = parser.parse_args()
    
    pokeemerald_root = Path(args.root).resolve()
    
    json_map = build_json_map_for_llm(args.map, pokeemerald_root)
    
    if not json_map:
        print(f"Error: Could not build map for {args.map}")
        exit(1)
    
    if args.print:
        print(json.dumps(json_map, indent=2))
    elif args.output:
        save_json_map(args.map, pokeemerald_root, Path(args.output))
    else:
        # Default: save to maps_json/{map_name}.json
        output_dir = Path("maps_json")
        output_dir.mkdir(exist_ok=True)
        output_path = output_dir / f"{args.map}.json"
        save_json_map(args.map, pokeemerald_root, output_path)
