"""Untracked 50x turbo launcher for unmodified continual-harness server/app.py (AR-01 compliant).

v4 improvements over v3:
- Active action bursts use mGBA `video.frameskip = 49` (2,850+ FPS, ~50x real GBA) and restore
  `frameskip = 0; frameskipCounter = 0` on burst-end/idle so every captured frame is 100% lossless.
- Idle loop sleeps 2ms during intro/title/moving-van and 0.4ms (~1,500-2,500 FPS) in gameplay.
- Eliminates 158ms `/state` disk/RAM bottleneck: no-ops `MapStitcher.save_to_file` & `_update_map_stitcher`,
  skips `read_map` RAM scan when location is a known Porymap map or in battle, and memoizes
  `build_json_map_for_llm` & `_format_porymap_info` in RAM.
- Keeps `memory_lock` around `load_state` & HTTP `get_comprehensive_state`, and fast PNG `compress_level=1`.
"""
import io
import json
import os
import struct as _struct
import sys
import threading
import time as _real_time

# No language model runs here, yet every button press rewrote its cost file (14 ms on
# the shared disk). Values in memory are kept as before.
os.environ.setdefault("LLM_METRICS_WRITE_ENABLED", "false")

import numpy as _np
from PIL import Image as _PILImage

import mgba.core as _mgba_core
import pydantic_core as _pydantic_core
from fastapi import Response as _Response
from mgba._pylib import ffi as _mgba_ffi
from mgba._pylib import lib as _mgba_lib
import pokemon_env.emulator as _pe_emu
import pokemon_env.memory_reader as _pe_mr
import server.app as _sa
import utils.mapping.map_stitcher as _ms
import utils.mapping.porymap_json_builder as _pjb
import utils.mapping.porymap_state as _ps
import utils.state_formatter as _sf


# Porymap's static object table keeps template coordinates even after scripts
# move an NPC (e.g. a story NPC relocated on map transition). The upstream
# formatter matches runtime objects but appends the static dict unchanged, so
# the agent can interact with a ghost tile. Reconcile coordinates here in the
# untracked launcher, keeping AR-01 upstream files untouched.
_orig_ps_format = _ps._format_porymap_info


def _norm_local_id(value):
    return str(value or "").strip().upper()


def _runtime_xy(obj):
    return obj.get("current_x", obj.get("x")), obj.get("current_y", obj.get("y"))


def _runtime_objects_untrusted(runtime):
    """True when every runtime object came from the IWRAM coordinate scan."""
    if not runtime:
        return False
    return all(str(o.get("source") or "").startswith("iwram_scan") for o in runtime)


_ATLAS_HM_CACHE = None


def _atlas_hm_graphics(location_name, x, y):
    """Resolve a numeric runtime graphics_id at (x, y) via the world atlas
    hm_obstacles table (e.g. 86 at (24,4) -> OBJ_EVENT_GFX_BREAKABLE_ROCK)."""
    global _ATLAS_HM_CACHE
    try:
        if _ATLAS_HM_CACHE is None:
            import os
            root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
            path = os.path.join(root, "pokemon-emerald-rust", "knowledge", "02_world_atlas_518.json")
            with open(path, "r", encoding="utf-8") as f:
                _ATLAS_HM_CACHE = json.load(f).get("maps", {})
        try:
            pm = _ps.ROM_TO_PORYMAP_MAP.get(location_name)
        except Exception:
            pm = None
        for key in (pm, location_name):
            m = _ATLAS_HM_CACHE.get(key) if key else None
            if not m:
                continue
            for h in m.get("hm_obstacles") or []:
                if h.get("x") == x and h.get("y") == y and h.get("graphics_id"):
                    return h.get("graphics_id")
    except Exception:
        return None
    return None


def _reconciled_ps_format(*args, **kwargs):
    location_name = args[0] if args else kwargs.get("location_name")
    runtime = kwargs.get("runtime_object_events")
    if runtime is None and len(args) >= 5:
        runtime = args[4]
    if _runtime_objects_untrusted(runtime):
        # The IWRAM coordinate scan is a last-resort fallback (no template or
        # gobject-verified objects exist on this save state). Its local_ids and
        # coordinates are heuristic; reconciling against it mints phantom
        # objects (stage_01 postmortem 20261220_1047: 2F (8,2)/(4,2) loop).
        # Fall back to the static Porymap object list (flag-filtered) instead.
        if "runtime_object_events" in kwargs:
            kwargs = dict(kwargs)
            kwargs["runtime_object_events"] = None
        elif len(args) >= 5:
            args = list(args)
            args[4] = None
            args = tuple(args)
        return _orig_ps_format(*args, **kwargs)
    result = _orig_ps_format(*args, **kwargs)
    if not runtime or not getattr(result, "json_map", None):
        return result

    static_objects = list(result.json_map.get("objects") or [])
    runtime_objects = []
    for robj in runtime:
        rx, ry = _runtime_xy(robj)
        if isinstance(rx, int) and isinstance(ry, int):
            runtime_objects.append((robj, rx, ry))

    objects = []
    if runtime_objects:
        same_count = len(runtime_objects) == len(static_objects)
        remaining = list(static_objects)
        for idx, (robj, rx, ry) in enumerate(runtime_objects):
            if same_count:
                # Runtime object events and static templates normally share
                # template order. This also recovers script-moved NPCs whose
                # local_id is numeric at runtime but symbolic in Porymap.
                merged = dict(static_objects[idx])
                merged["x"], merged["y"] = rx, ry
                objects.append(merged)
                continue

            match_idx = None
            rid = _norm_local_id(robj.get("local_id"))
            if rid:
                for j, sobj in enumerate(remaining):
                    if _norm_local_id(sobj.get("local_id")) == rid:
                        match_idx = j
                        break
            if match_idx is None:
                best = None
                for j, sobj in enumerate(remaining):
                    sx, sy = sobj.get("x"), sobj.get("y")
                    if not isinstance(sx, int) or not isinstance(sy, int):
                        continue
                    dist = abs(rx - sx) + abs(ry - sy)
                    if dist <= 2 and (best is None or dist < best[0]):
                        best = (dist, j)
                if best is not None:
                    match_idx = best[1]
            if match_idx is not None:
                sobj = remaining.pop(match_idx)
                merged = dict(sobj)
                merged["x"], merged["y"] = rx, ry
            else:
                source = str(robj.get("source") or "")
                if source.startswith("iwram_scan"):
                    # The IWRAM coordinate scan is a last-resort fallback and
                    # can mint phantom objects on walkable tiles (stage_01
                    # postmortem 20261220_1047: 2F (8,2)/(4,2) Interact loop).
                    # Only template/gobject-verified runtime objects may add
                    # an unmatched object to the map.
                    continue
                gid = robj.get("graphics_id", "")
                if isinstance(gid, (int, float)):
                    resolved = _atlas_hm_graphics(location_name, rx, ry)
                    if resolved:
                        gid = resolved
                merged = {
                    "x": rx,
                    "y": ry,
                    "graphics_id": gid,
                    "movement_type": robj.get("movement_type", ""),
                    "trainer_type": "TRAINER_TYPE_NONE",
                    "range_x": 0,
                    "range_y": 0,
                }
            objects.append(merged)
        result.json_map["objects"] = objects

    for idx, part in enumerate(result.context_parts[:-1]):
        if part.strip() == "Map Data (JSON):":
            try:
                payload = json.loads(result.context_parts[idx + 1])
                payload["objects"] = objects
                result.context_parts[idx + 1] = json.dumps(payload, indent=2)
            except Exception:
                pass
            break
    return result


_sf._format_porymap_info = _reconciled_ps_format


# The canonical gObjectEvents reader can be empty on some save states even
# though the save-block scan finds valid active objects. Fall back to that
# scan so script-moved NPCs are visible to the reconciler above.
_orig_read_object_events = _pe_mr.PokemonEmeraldReader.read_object_events


def _fallback_read_object_events(self):
    events = _orig_read_object_events(self)
    if events:
        return events
    try:
        coords = self.read_coordinates()
        if not coords:
            return []
        px, py = int(coords[0]), int(coords[1])
        scanned = self._read_saveblock_object_events(px, py)
        scanned = [o for o in scanned if o.get("active", 1)]
        return self._filter_door_false_positives(scanned, px, py)
    except Exception:
        return []


_pe_mr.PokemonEmeraldReader.read_object_events = _fallback_read_object_events

_orig_cb_init = _mgba_core.CoreCallbacks.__init__


def _safe_cb_init(self):
    _orig_cb_init(self)
    # libmgba's mCorePythonCallbackCreate uses malloc(0x48) without zeroing
    # shutdown (+0x28), savedataUpdated (+0x38), and alarm (+0x40), causing
    # native SIGSEGV (NX fault) when GBA/RTC/savedata/shutdown invokes them.
    self.context.shutdown = _mgba_ffi.NULL
    self.context.savedataUpdated = _mgba_ffi.NULL
    self.context.alarm = _mgba_ffi.NULL


_mgba_core.CoreCallbacks.__init__ = _safe_cb_init

_orig_sleep = _real_time.sleep
_orig_print = print
_main_thread = threading.main_thread()
_busy_ticks = 0
_frame_idx = 0
_last_obs_ts = 0.0
_was_busy = False


def _in_intro() -> bool:
    loc = ""
    try:
        loc = str((_sa._state_cache or {}).get("location") or "").upper()
    except Exception:
        loc = ""
    return not loc or "TITLE" in loc or "MOVING" in loc or loc == "UNKNOWN"


def _is_busy() -> bool:
    return (
        bool(_sa.action_queue)
        or _sa.action_frames_remaining > 0
        or _sa.release_frames_remaining > 0
    )


class _FastTime:
    def sleep(self, sec: float) -> None:
        global _busy_ticks
        if sec <= 0.05:
            if _is_busy():
                _busy_ticks += 1
                if (_busy_ticks & 255) == 0:
                    _orig_sleep(0)
                return
            if _in_intro():
                _orig_sleep(0.003)
            else:
                _orig_sleep(0)
            return
        _orig_sleep(sec)

    def __getattr__(self, name: str):
        return getattr(_real_time, name)


# 1. Patch module-level time, FPS target, cache TTL, and unused streaming/stitcher overhead
_sa.time = _FastTime()
_sa.memory_lock = threading.RLock()
_sa.fps = 100000
_sa._state_cache_ttl = 0.0
_sa.ENABLE_MAP_STITCHER = False
_sa.update_frame_cache = lambda screenshot: None

_SPAM_PREFIXES = (
    "📡 Server received actions:",
    "📋 Action queue",
    "🎮 Server processing action:",
    "✅ Action completed:",
    "📈 Step count incremented",
)


def _quiet_print(*args, **kwargs):
    if args and isinstance(args[0], str) and args[0].startswith(_SPAM_PREFIXES):
        return
    _orig_print(*args, **kwargs)


_sa.print = _quiet_print


# Game frames that pass at least between two button batches. A menu needs some to open, and
# the pilot used to give them without knowing: every request was held up for 50 ms on its way
# in. Counted in frames, the pause no longer depends on how fast the PC or the network is.
_MIN_IDLE_FRAMES = 60
_MIN_IDLE_FRAMES_INTRO = 17
_idle_frames = _MIN_IDLE_FRAMES


def _pause_before_buttons(core, intro):
    global _idle_frames
    missing = (_MIN_IDLE_FRAMES_INTRO if intro else _MIN_IDLE_FRAMES) - _idle_frames
    _idle_frames = 0
    if missing <= 0 or core is None:
        return
    with _sa.memory_lock:
        video = getattr(getattr(core, "_native", None), "video", None)
        if video is not None:
            video.frameskip = 49
        for _ in range(missing):
            core.run_frame()
        if video is not None:
            video.frameskip = 0
            video.frameskipCounter = 0
        _sa.frame_count_since_log += missing


# 2. 50x Turbo step_environment: tight C bursts with frameskip=49, lossless end-frames
def _turbo_step_environment(actions_pressed):
    global _frame_idx, _last_obs_ts, _was_busy, _idle_frames
    _frame_idx += 1
    busy_now = _is_busy() or bool(actions_pressed)
    core = getattr(_sa.env, "core", None)
    intro = _in_intro()
    if busy_now and not _was_busy:
        _pause_before_buttons(core, intro)
    elif not busy_now:
        _idle_frames += 1 if intro else 8
    extra = 0
    if not intro and core is not None:
        if actions_pressed and _sa.action_frames_remaining >= 2:
            extra = _sa.action_frames_remaining - 1
            _sa.action_frames_remaining = 1
        elif not actions_pressed and _sa.action_frames_remaining == 0 and _sa.release_frames_remaining >= 2:
            extra = _sa.release_frames_remaining - 1
            _sa.release_frames_remaining = 1

    near_end = (
        _sa.current_action is None
        and not _sa.action_queue
        and _sa.action_frames_remaining <= 1
        and _sa.release_frames_remaining <= 1
    )
    with _sa.memory_lock:
        v = getattr(getattr(core, "_native", None), "video", None)
        if extra > 0 and not intro and core is not None:
            if v is not None:
                v.frameskip = 49
            key_codes = [
                _sa.env.KEY_MAP[b.lower()]
                for b in actions_pressed
                if b.lower() in _sa.env.KEY_MAP
            ]
            for kc in key_codes:
                core.add_keys(kc)
            if near_end:
                for _ in range(extra):
                    core.run_frame()
                if v is not None:
                    v.frameskip = 0
                    v.frameskipCounter = 0
                core.run_frame()
            else:
                for _ in range(1 + extra):
                    core.run_frame()
            for kc in key_codes:
                core.clear_keys(kc)
            if hasattr(_sa.env, "_cached_state"):
                delattr(_sa.env, "_cached_state")
            if hasattr(_sa.env, "_cached_state_time"):
                delattr(_sa.env, "_cached_state_time")
            if actions_pressed and any(b.lower() == "a" for b in actions_pressed):
                if getattr(_sa.env, "memory_reader", None):
                    _sa.env.memory_reader.clear_dialogue_cache_on_button_press()
            _sa.frame_count_since_log += extra
        elif extra == 0 and not busy_now and not intro and core is not None:
            if v is not None:
                v.frameskip = 7
            for _ in range(7):
                core.run_frame()
            if v is not None:
                v.frameskip = 0
                v.frameskipCounter = 0
            _sa.env.run_frame_with_buttons([])
            _sa.frame_count_since_log += 7
        else:
            if v is not None:
                v.frameskip = 0
                v.frameskipCounter = 0
            _sa.env.run_frame_with_buttons(actions_pressed)
        if (near_end or (_frame_idx & 7) == 0) and hasattr(_sa.env, "memory_reader") and _sa.env.memory_reader:
            try:
                if _sa.env.memory_reader._check_area_transition():
                    _sa.env.memory_reader.invalidate_map_cache()
                    if hasattr(_sa.env.memory_reader, "_cached_behaviors"):
                        _sa.env.memory_reader._cached_behaviors = None
                    if hasattr(_sa.env.memory_reader, "_cached_behaviors_map_key"):
                        _sa.env.memory_reader._cached_behaviors_map_key = None
                    _sa.env.memory_reader._area_transition_detected = True
            except Exception:
                pass

    now_mono = _real_time.monotonic()
    if near_end and (extra > 0 or _was_busy or busy_now or intro or (now_mono - _last_obs_ts) >= 0.008):
        _last_obs_ts = now_mono
        try:
            with _sa.memory_lock:
                screenshot = _sa.env.get_screenshot()
            if screenshot is not None:
                with _sa.obs_lock:
                    _sa.current_obs = _np.array(screenshot)
        except Exception:
            pass
    _was_busy = busy_now


_sa.step_environment = _turbo_step_environment

# 3. Eliminate disk stitcher overhead
_ms.MapStitcher.save_to_file = lambda self, *a, **kw: None
_pe_mr.PokemonEmeraldReader._update_map_stitcher = lambda self, *a, **kw: None

# 4. Memoize build_json_map_for_llm & _format_porymap_info in RAM
_JSON_MAP_CACHE = {}
_orig_build_json_map = _pjb.build_json_map_for_llm


def _keep_drawn_water(json_map):
    """Take water back from the drawn map.

    A few city maps are drawn by hand and name their water 'W', but the shared
    conversion to tiles turns letters it does not know into floor. The pilot reads
    the grid, so it kept walking into the sea.
    """
    drawn, grid = json_map.get("ascii"), json_map.get("grid")
    if not isinstance(drawn, str) or not isinstance(grid, list):
        return json_map
    rows = drawn.split("\n")
    if len(rows) != len(grid):
        return json_map
    fixed = []
    for row, line in zip(grid, rows):
        new = ["W" if c == "." and x < len(line) and line[x] == "W" else c for x, c in enumerate(row)]
        fixed.append(new if isinstance(row, list) else "".join(new))
    json_map["grid"] = fixed
    return json_map


def _close_false_floor(json_map):
    """Draw solid tiles as walls.

    The shared formatter picks the symbol from the tile behaviour alone, so a
    cave wall (behaviour CAVE, collision 1) came out as floor: about 9,000 cells
    on 100 maps. Only '.' with a set collision bit changes; doors, ledges, water,
    grass and object markers keep their symbols.
    """
    raw = json_map.get("raw_tiles")
    if not raw:
        return json_map

    def fix(rows):
        if len(rows) != len(raw):
            return rows
        out = []
        for row, tiles in zip(rows, raw):
            out.append([
                "#" if c == "." and x < len(tiles) and tiles[x][2] else c
                for x, c in enumerate(row)
            ])
        return out

    if isinstance(json_map.get("ascii"), str):
        json_map["ascii"] = "\n".join("".join(r) for r in fix(json_map["ascii"].split("\n")))
    if isinstance(json_map.get("grid"), list):
        json_map["grid"] = [
            r if isinstance(old, list) else "".join(r)
            for old, r in zip(json_map["grid"], fix(json_map["grid"]))
        ]
    return json_map


def _cached_build_json_map_for_llm(map_name, pokeemerald_root, badge_count=0, *args, **kwargs):
    key = (str(map_name), str(pokeemerald_root), int(badge_count or 0))
    cached = _JSON_MAP_CACHE.get(key)
    if cached is None:
        cached = _orig_build_json_map(map_name, pokeemerald_root, badge_count=badge_count, *args, **kwargs)
        if cached is not None:
            cached = _close_false_floor(_keep_drawn_water(dict(cached)))
            _JSON_MAP_CACHE[key] = cached
    if cached is None:
        return None
    out = dict(cached)
    if isinstance(out.get("grid"), list):
        out["grid"] = [list(r) if isinstance(r, list) else r for r in out["grid"]]
    return out


_pjb.build_json_map_for_llm = _cached_build_json_map_for_llm

_PORYMAP_INFO_CACHE = {}
# The folder does not move, but finding it asked the disk a dozen times per request.
_find_porymap_root = _ps._get_pokeemerald_root
_porymap_root = None


def _kept_porymap_root():
    global _porymap_root
    if _porymap_root is None:
        _porymap_root = _find_porymap_root()
    return _porymap_root


_ps._get_pokeemerald_root = _kept_porymap_root


def _map_info_key(location_name, player_coords, badges, reader, objects):
    """Everything the formatted map depends on, or None when it must be built anew."""
    from utils.mapping.dynamic_map_overlay import is_dynamic_location

    if reader is None or is_dynamic_location(location_name):
        return None
    fields = ("current_x", "current_y", "x", "y", "local_id", "graphics_id", "movement_type", "flag", "source")
    try:
        with _sa.memory_lock:
            save = reader._read_u32(reader.addresses.SAVE_BLOCK1_PTR)
            flags = reader.read_memory(save + reader.addresses.SAVE_BLOCK1_FLAGS_OFFSET, 0x12C)
        seen = tuple(tuple(str(o.get(f)) for f in fields) for o in (objects or []))
        return (str(location_name), tuple(player_coords or ()), badges, bytes(flags), seen)
    except Exception:
        return None


# Locations no map file was found for. The formatter then compares the name with all
# 518 map folders, about a second per request, and finds nothing again.
_NO_MAP_FILE = {}


_DRAWN_MAP_LEVELS = {}


def _tell_real_elevations(json_map, location_name):
    """A few towns are drawn by hand, with elevation 3 on every tile. The pilot needs the real
    ones: a rope bridge and the yard below it look alike, and the step between is refused.
    Only what it is told changes; the drawn grid was made before and stays as it is."""
    raw = json_map.get("raw_tiles")
    folder = _ps.ROM_TO_PORYMAP_MAP.get(location_name)
    if not raw or not folder or not json_map.get("ascii_from_override"):
        return
    if folder not in _DRAWN_MAP_LEVELS:
        try:
            root = _ps._get_pokeemerald_root()
            layout = _pjb.PokeemeraldMapLoader(root).load_map(folder)["layout"]
            _DRAWN_MAP_LEVELS[folder] = _pjb.PokeemeraldLayoutParser(root).parse_map_bin(layout)
        except Exception as exc:
            print(f"[FAST_SERVER] no elevations for {folder}: {exc}", flush=True)
            _DRAWN_MAP_LEVELS[folder] = None
    real = _DRAWN_MAP_LEVELS[folder]
    if real and (len(real), len(real[0])) == (len(raw), len(raw[0])):
        json_map["raw_tiles"] = [
            [(*tile[:3], packed >> 12) for tile, packed in zip(row, real_row)]
            for row, real_row in zip(raw, real)
        ]


def _orig_format_porymap_info(location_name, player_coords=None, *args, **kwargs):
    if _NO_MAP_FILE.get(location_name, 0) >= 3:
        return _ps.PorymapResult(context_parts=[])
    result = _reconciled_ps_format(location_name, player_coords, *args, **kwargs)
    if getattr(result, "json_map", None):
        _tell_real_elevations(result.json_map, location_name)
    # Only complete requests count, and only for names outside the table: a map that is
    # found by its similar name must not be given up after one bad read.
    if player_coords and location_name and location_name not in _ps.ROM_TO_PORYMAP_MAP:
        if getattr(result, "json_map", None):
            _NO_MAP_FILE.pop(location_name, None)
        else:
            _NO_MAP_FILE[location_name] = _NO_MAP_FILE.get(location_name, 0) + 1
    return result


def _cached_format_porymap_info(location_name, player_coords, memory_reader=None, runtime_object_events=None, *args, **kwargs):
    if args or set(kwargs) - {"badge_count"}:
        return _orig_format_porymap_info(
            location_name, player_coords, memory_reader=memory_reader,
            runtime_object_events=runtime_object_events, *args, **kwargs
        )
    badges = ("given", kwargs["badge_count"]) if kwargs else 0
    try:
        if not kwargs and memory_reader is not None and hasattr(memory_reader, "read_badges"):
            with _sa.memory_lock:
                b = memory_reader.read_badges()
            badges = len(b) if isinstance(b, (list, tuple, set)) else int(b or 0)
    except Exception:
        badges = 0
    key = _map_info_key(location_name, player_coords, badges, memory_reader, runtime_object_events)
    res = _PORYMAP_INFO_CACHE.get(key) if key else None
    if res is None:
        with _sa.memory_lock:
            res = _orig_format_porymap_info(
                location_name, player_coords, memory_reader=memory_reader,
                runtime_object_events=runtime_object_events, **kwargs
            )
        if res is not None and key:
            if len(_PORYMAP_INFO_CACHE) >= 256:
                _PORYMAP_INFO_CACHE.clear()
            _PORYMAP_INFO_CACHE[key] = res
    if res is not None and getattr(res, "json_map", None) and isinstance(res.json_map.get("grid"), list):
        res.json_map["grid"] = [list(r) if isinstance(r, list) else r for r in res.json_map["grid"]]
    return res


_ps._format_porymap_info = _cached_format_porymap_info
_sf._format_porymap_info = _cached_format_porymap_info


def _missing_map_names():
    """Names for map ids the upstream enum lacks or gives to another map, from Porymap's own tables.

    The reader calls an unknown map "Map_18_2B": no map file, no doors, no walls. Its indoor
    groups 0x12 to 0x17 are off by one, so a rest house came with the walls, doors and people
    of another house. A name stays only if it leads to this very map and is the one its doors use.
    """
    from pokemon_env.enums import MapLocation

    def key(text):  # the way the pilot compares a place with a door that leads there
        return "".join(c for c in text.upper() if c.isalnum()).removesuffix("ALT")

    maps_dir = _ps._get_pokeemerald_root() / "data" / "maps"
    groups = json.loads((maps_dir / "map_groups.json").read_text(encoding="utf-8"))
    told = {int(m): m.name.replace("_", " ") for m in MapLocation}
    names = {}
    for bank, group in enumerate(groups["group_order"]):
        for num, folder in enumerate(groups[group]):
            old = told.get(bank << 8 | num, f"Map_{bank:02X}_{num:02X}")
            if _ps.ROM_TO_PORYMAP_MAP.get(old) == folder and key(old) == key(folder):
                continue
            map_id = json.loads((maps_dir / folder / "map.json").read_text(encoding="utf-8"))["id"]
            name = map_id[len("MAP_"):].replace("_", " ")
            if _ps.ROM_TO_PORYMAP_MAP.setdefault(name, folder) == folder:
                names[old] = name
    return names


try:
    _MISSING_MAP_NAMES = _missing_map_names()
except Exception as _exc:  # No Porymap data: keep the reader's own names.
    print(f"[FAST_SERVER] map names not extended: {_exc}", flush=True)
    _MISSING_MAP_NAMES = {}
_orig_read_location = _pe_mr.PokemonEmeraldReader.read_location


def _named_read_location(self):
    name = _orig_read_location(self)
    return _MISSING_MAP_NAMES.get(name, name)


_pe_mr.PokemonEmeraldReader.read_location = _named_read_location

_orig_read_player_name = _pe_mr.PokemonEmeraldReader.read_player_name


def _any_player_name(self):
    """A single letter is a name, too. The reader took it for none and reported the title
    screen for the rest of the game: no map, no doors, and stage 01 never got out."""
    name = _orig_read_player_name(self)
    if name:
        return name
    try:
        base = self._read_u32(self.addresses.SAVE_BLOCK2_PTR)
        return self._decode_pokemon_text(self._read_bytes(base, 8)).strip() if base else name
    except Exception:
        return name


_pe_mr.PokemonEmeraldReader.read_player_name = _any_player_name

# 5. Frame-exact cache invalidation + thread-safe memory_lock around load_state & HTTP get_comprehensive_state
_orig_inv = _pe_emu.EmeraldEmulator._invalidate_mem_cache


def _fast_inv(self):
    _orig_inv(self)
    self._cached_state_time = 0.0
    self._cached_state = None


_pe_emu.EmeraldEmulator._invalidate_mem_cache = _fast_inv

_orig_load_state = _pe_emu.EmeraldEmulator.load_state


def _locked_load_state(self, *args, **kwargs):
    global _last_obs_ts, _was_busy, _last_state
    with _sa.memory_lock:
        res = _orig_load_state(self, *args, **kwargs)
        self._cached_state_time = 0.0
        self._cached_state = None
        mr = getattr(self, "memory_reader", None)
        if mr is not None:
            mr._last_layout_sig = None
            mr._cached_behaviors_layout_sig = None
        _last_obs_ts = 0.0
        _was_busy = True
        _last_state = None
        return res


_pe_emu.EmeraldEmulator.load_state = _locked_load_state


_orig_save_state = _pe_emu.EmeraldEmulator.save_state


def _locked_save_state(self, *args, **kwargs):
    # save_state used to run without memory_lock while the game loop stepped a
    # frame. A mid-frame snapshot can be non-interactive after load
    # (stage_01 postmortem 20261220_1047: inputs ignored after loading the
    # saved state, while a clean split state still responded). Serialize the
    # snapshot with the frame step so evidence states are consistent.
    with _sa.memory_lock:
        return _orig_save_state(self, *args, **kwargs)


_pe_emu.EmeraldEmulator.save_state = _locked_save_state


def _frame_memo(reader):
    """Results that hold until the next frame. The reader drops `_mem_cache` on every
    frame, so the same dict means the same memory."""
    memo = reader.__dict__.get("_frame_memo")
    if memo is None or memo[0] is not reader._mem_cache:
        memo = reader._frame_memo = (reader._mem_cache, {})
    return memo[1]


def _sync_layout_cache(reader):
    if reader is None:
        return None
    memo = _frame_memo(reader)
    if "layout" not in memo:
        memo["layout"] = _check_layout(reader)
    return memo["layout"]


def _check_layout(reader):
    layout_base = reader.get_map_layout_base_address()
    if not layout_base:
        return None
    primary_addr, secondary_addr = reader.get_tileset_pointers(layout_base)
    sig = (layout_base, primary_addr, secondary_addr)
    if sig != getattr(reader, "_last_layout_sig", None):
        reader.invalidate_map_cache(clear_buffer_address=True)
        reader._cached_behaviors_layout_sig = None
        reader._last_layout_sig = sig
    return sig


_orig_invalidate_map_cache = _pe_mr.PokemonEmeraldReader.invalidate_map_cache


def _synced_invalidate_map_cache(self, clear_buffer_address=True):
    _orig_invalidate_map_cache(self, clear_buffer_address=clear_buffer_address)
    self._cached_behaviors_layout_sig = None


_pe_mr.PokemonEmeraldReader.invalidate_map_cache = _synced_invalidate_map_cache

# The map-buffer search walks all 32 KB of IWRAM in Python and runs about four
# times per state request. The header sits at a fixed address, so remember where
# the full scan found the preferred buffer and re-check that slot first with the
# scan's own acceptance test. Anything unexpected falls back to the full scan.
# PP_MAP_SLOT_HINT=0 disables the hint.
_PREFERRED_MAP_PTR = 0x02032318
_MAP_SLOT_HINT = os.environ.get("PP_MAP_SLOT_HINT", "1") != "0"
_orig_find_map_buffer = _pe_mr.PokemonEmeraldReader._find_map_buffer_addresses


def _map_header_at(reader, addr):
    width, height = reader._read_u32(addr), reader._read_u32(addr + 4)
    if 10 <= width <= 200 and 10 <= height <= 200 and reader._read_u32(addr + 8) == _PREFERRED_MAP_PTR:
        return width, height
    return None


def _hinted_find_map_buffer(self):
    slot = getattr(self, "_map_header_slot", None) if _MAP_SLOT_HINT else None
    if slot is not None:
        try:
            dims = _map_header_at(self, slot)
        except Exception:
            dims = None
        if dims is not None:
            self._map_buffer_addr = _PREFERRED_MAP_PTR
            self._map_width, self._map_height = dims
            return True
    found = _orig_find_map_buffer(self)
    if _MAP_SLOT_HINT and slot is None and found and self._map_buffer_addr == _PREFERRED_MAP_PTR:
        for addr in range(0x03000000, 0x03000000 + 0x8000 - 12, 4):
            if _map_header_at(self, addr) is not None:
                self._map_header_slot = addr
                break
    return found


_pe_mr.PokemonEmeraldReader._find_map_buffer_addresses = _hinted_find_map_buffer

_orig_read_map = _pe_mr.PokemonEmeraldReader.read_map


def _synced_read_map(self, state):
    _sync_layout_cache(self)
    return _orig_read_map(self, state)


_pe_mr.PokemonEmeraldReader.read_map = _synced_read_map

_orig_get_all_metatile_behaviors = _pe_mr.PokemonEmeraldReader.get_all_metatile_behaviors


def _synced_get_all_metatile_behaviors(self):
    try:
        sig = _sync_layout_cache(self)
        if sig is None:
            return []
        if getattr(self, "_cached_behaviors_layout_sig", None) == sig and self._cached_behaviors is not None:
            return self._cached_behaviors
        primary_addr, secondary_addr = sig[1], sig[2]
        all_behaviors = []
        if primary_addr:
            all_behaviors.extend(self.read_metatile_behaviors_from_tileset(primary_addr, 0x200))
        if secondary_addr:
            all_behaviors.extend(self.read_metatile_behaviors_from_tileset(secondary_addr, 0x200))
        self._cached_behaviors = all_behaviors
        self._cached_behaviors_layout_sig = sig
        return all_behaviors
    except Exception:
        return _orig_get_all_metatile_behaviors(self)


_pe_mr.PokemonEmeraldReader.get_all_metatile_behaviors = _synced_get_all_metatile_behaviors

# The same values with fewer calls. One request read 1,350 tiles through seven calls each
# and 11,000 bytes one at a time, while the game had to wait for it.
_BEHAVIORS = []
for _byte in range(256):
    try:
        _BEHAVIORS.append(_pe_mr.MetatileBehavior(_byte))
    except ValueError:
        _BEHAVIORS.append(_pe_mr.MetatileBehavior.NORMAL)
_ROM_REGIONS = {}


def _keep_rom_region(cls):
    """The cartridge never changes, but its 16 MB were copied again after every frame."""
    fresh = cls._get_memory_region

    def region(self, region_id):
        if region_id < 8:
            return fresh(self, region_id)
        if region_id not in _ROM_REGIONS:
            _ROM_REGIONS[region_id] = fresh(self, region_id)
        return _ROM_REGIONS[region_id]

    cls._get_memory_region = region


_keep_rom_region(_pe_mr.PokemonEmeraldReader)
_keep_rom_region(_pe_emu.EmeraldEmulator)
_orig_read_bytes = _pe_mr.PokemonEmeraldReader._read_bytes
_orig_read_map_metatiles = _pe_mr.PokemonEmeraldReader.read_map_metatiles
_orig_read_map_window = _pe_mr.PokemonEmeraldReader._read_map_data_internal


def _sliced_read_bytes(self, address, length):
    try:
        region = self._get_memory_region(address >> _mgba_lib.BASE_OFFSET)
        start = address & (len(region) - 1)
        if 0 < length and start + length <= len(region):
            return bytes(region[start:start + length])
    except Exception:
        pass
    return _orig_read_bytes(self, address, length)


def _block_read_map_metatiles(self, x_start=0, y_start=0, width=None, height=None):
    base, map_width, map_height = self._map_buffer_addr, self._map_width, self._map_height
    if base and map_width and map_height and x_start >= 0 and y_start >= 0:
        w = min(map_width if width is None else width, map_width - x_start)
        h = min(map_height if height is None else height, map_height - y_start)
        behaviors = self.get_all_metatile_behaviors()
        if w > 0 and h > 0 and len(behaviors) == 0x400:
            rows = []
            for y in range(y_start, y_start + h):
                raw = self._read_bytes(base + 2 * (x_start + y * map_width), 2 * w)
                rows.append([
                    (v & 0x3FF, _BEHAVIORS[behaviors[v & 0x3FF]], (v & 0xC00) >> 10, (v & 0xF000) >> 12)
                    for v in _struct.unpack(f"<{w}H", raw)
                ])
            return rows
    return _orig_read_map_metatiles(self, x_start, y_start, width, height)


def _read_map_window_once(self, radius=7):
    memo = _frame_memo(self)
    key = ("window", radius, self._map_buffer_addr, self._map_width, self._map_height)
    if key not in memo:
        rows = _orig_read_map_window(self, radius)
        if not rows:
            return rows
        memo[key] = rows
    return [list(row) for row in memo[key]]


_pe_mr.PokemonEmeraldReader._read_bytes = _sliced_read_bytes
_pe_mr.PokemonEmeraldReader.read_map_metatiles = _block_read_map_metatiles
_pe_mr.PokemonEmeraldReader._read_map_data_internal = _read_map_window_once

# The upstream reader reports party slot 0 as the active battler. After a switch
# that is the fainted lead, so the pilot saw "active HP 0" for the rest of the
# fight: it reopened the party menu every turn and skipped heals. gBattleMons
# follows gBattlersCount (0x0202406C) and holds the mon that is really out.
_G_BATTLE_MONS = 0x02024084
_BATTLE_MON_SIZE = 0x58
_BATTLE_MON_LEVEL, _BATTLE_MON_MAX_HP = 0x2A, 0x2C
_orig_battle_info = _pe_mr.PokemonEmeraldReader.read_comprehensive_battle_info


def _pick_active_mon(party, species, level, max_hp):
    """The one party mon that matches the battler on the field, or None."""
    hits = [
        m
        for m in party or []
        if (m.species_id, m.level, m.max_hp) == (species, level, max_hp)
    ]
    return hits[0] if len(hits) == 1 else None


def _battler_dict(mon):
    return {
        "species": mon.species_name,
        "nickname": mon.nickname or mon.species_name,
        "level": mon.level,
        "current_hp": mon.current_hp,
        "max_hp": mon.max_hp,
        "hp_percentage": round(mon.current_hp / mon.max_hp * 100, 1) if mon.max_hp else 0,
        "status": mon.status.get_status_name() if mon.status else "Normal",
        "types": [t.name for t in (mon.type1, mon.type2) if t],
        "moves": mon.moves,
        "move_pp": mon.move_pp,
        "is_fainted": mon.current_hp == 0,
    }


def _partner_battler(self):
    """Our own second member in a double battle (battler 2), or None."""
    base = _G_BATTLE_MONS + 2 * _BATTLE_MON_SIZE
    mon = _pick_active_mon(
        self.read_party_pokemon(),
        self._read_u16(base),
        self._read_u8(base + _BATTLE_MON_LEVEL),
        self._read_u16(base + _BATTLE_MON_MAX_HP),
    )
    return _battler_dict(mon) if mon is not None else None


def _active_battle_info(self):
    info = _orig_battle_info(self)
    shown = (info or {}).get("player_pokemon")
    if not shown:
        return info
    if info.get("is_double_battle"):
        try:
            info["partner_pokemon"] = _partner_battler(self)
        except Exception:
            info["partner_pokemon"] = None
    try:
        species = self._read_u16(_G_BATTLE_MONS)
        level = self._read_u8(_G_BATTLE_MONS + _BATTLE_MON_LEVEL)
        max_hp = self._read_u16(_G_BATTLE_MONS + _BATTLE_MON_MAX_HP)
        if (level, max_hp) == (shown["level"], shown["max_hp"]):
            return info
        mon = _pick_active_mon(self.read_party_pokemon(), species, level, max_hp)
    except Exception:
        return info
    if mon is None:
        return info
    info["player_pokemon"] = _battler_dict(mon)
    return info


_pe_mr.PokemonEmeraldReader.read_comprehensive_battle_info = _active_battle_info

_orig_get_state = _pe_emu.EmeraldEmulator.get_comprehensive_state
# sLockFieldControls: 1 while a script, a menu, a door or the return from a battle holds
# the controls on the field. Found by comparing memory with the menu open and closed.
_FIELD_CONTROLS_LOCKED = 0x03000F2C
_last_state = None


def _fast_get_state(self, screenshot=None):
    global _last_state
    if threading.current_thread() is _main_thread:
        return {"player": {}}
    # /action asks twice for the state, only for its own log and the milestones. What the
    # pilot was just told is good enough; two full reads held the game up for 75 ms.
    if _last_state is not None and sys._getframe(1).f_code.co_name == "take_action":
        return _last_state
    with _sa.memory_lock:
        state = _orig_get_state(self, screenshot=screenshot)
        try:
            state["game"]["controls_locked"] = self.read_u8(_FIELD_CONTROLS_LOCKED) != 0
        except Exception:
            pass
    _last_state = {k: v for k, v in state.items() if k not in ("map", "visual")}
    return state


_pe_emu.EmeraldEmulator.get_comprehensive_state = _fast_get_state


def _wrap_locked(cls, attr):
    orig = getattr(cls, attr, None)
    if orig is None:
        return

    def _locked(self, *args, **kwargs):
        with _sa.memory_lock:
            return orig(self, *args, **kwargs)

    setattr(cls, attr, _locked)


for _m in ("get_screenshot", "get_party_pokemon", "get_location", "get_money", "get_coordinates"):
    _wrap_locked(_pe_emu.EmeraldEmulator, _m)
_wrap_locked(_pe_mr.PokemonEmeraldReader, "read_badges")

# 6. Fast lossless PNG encoding (compress_level=1) for in-memory HTTP frame/state responses
_orig_pil_save = _PILImage.Image.save


def _fast_pil_save(self, fp, format=None, **params):
    if (format == "PNG" or (isinstance(format, str) and format.upper() == "PNG")) and isinstance(fp, io.BytesIO):
        params.setdefault("compress_level", 1)
    return _orig_pil_save(self, fp, format=format, **params)


_PILImage.Image.save = _fast_pil_save


# 7. The generic encoder walks 80 KB of state in Python (17 ms); the compiled one writes
# the same JSON.
def _encode_natively(path):
    for route in _sa.app.router.routes:
        if getattr(route, "path", None) == path:
            handler = route.dependant.call

            async def encoded(_handler=handler):
                return _Response(_pydantic_core.to_json(await _handler()), media_type="application/json")

            route.dependant.call = encoded


_encode_natively("/state")
_encode_natively("/mcp/get_map_data")


if __name__ == "__main__":
    _orig_print(
        "[FAST_SERVER v4] 50x Turbo mode enabled (frameskip=49 bursts, lossless end-frames, RAM-cached porymap, 0-disk stitcher)",
        flush=True,
    )
    _sa.main()
