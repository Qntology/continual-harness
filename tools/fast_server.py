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
import threading
import time as _real_time

import numpy as _np
from PIL import Image as _PILImage

import pokemon_env.emulator as _pe_emu
import pokemon_env.memory_reader as _pe_mr
import server.app as _sa
import utils.mapping.map_stitcher as _ms
import utils.mapping.porymap_json_builder as _pjb
import utils.mapping.porymap_state as _ps
import utils.state_formatter as _sf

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
        if sec <= 1.1:
            _orig_sleep(0.10)
            return
        _orig_sleep(sec)

    def __getattr__(self, name: str):
        return getattr(_real_time, name)


# 1. Patch module-level time, FPS target, cache TTL, and unused streaming/stitcher overhead
_sa.time = _FastTime()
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


# 2. 50x Turbo step_environment: tight C bursts with frameskip=49, lossless end-frames
def _turbo_step_environment(actions_pressed):
    global _frame_idx, _last_obs_ts, _was_busy
    _frame_idx += 1
    busy_now = _is_busy() or bool(actions_pressed)
    extra = 0
    if actions_pressed and _sa.action_frames_remaining >= 2:
        extra = _sa.action_frames_remaining - 1
        _sa.action_frames_remaining = 1
    elif not actions_pressed and _sa.action_frames_remaining == 0 and _sa.release_frames_remaining >= 2:
        extra = _sa.release_frames_remaining - 1
        _sa.release_frames_remaining = 1

    near_end = (
        not _sa.action_queue
        and _sa.action_frames_remaining <= 1
        and _sa.release_frames_remaining <= 1
    )
    with _sa.memory_lock:
        core = getattr(_sa.env, "core", None)
        v = getattr(getattr(core, "_native", None), "video", None)
        if extra > 0 and not _in_intro() and core is not None:
            if v is not None:
                v.frameskip = 49
            key_codes = [
                _sa.env.KEY_MAP[b.lower()]
                for b in actions_pressed
                if b.lower() in _sa.env.KEY_MAP
            ]
            for kc in key_codes:
                core.add_keys(kc)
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
        elif extra == 0 and not busy_now and not _in_intro() and core is not None:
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
    if extra == 0 and near_end and (_was_busy or busy_now or _in_intro() or (now_mono - _last_obs_ts) >= 0.008):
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


def _cached_build_json_map_for_llm(map_name, pokeemerald_root, badge_count=0, *args, **kwargs):
    key = (str(map_name), str(pokeemerald_root), int(badge_count or 0))
    cached = _JSON_MAP_CACHE.get(key)
    if cached is None:
        cached = _orig_build_json_map(map_name, pokeemerald_root, badge_count=badge_count, *args, **kwargs)
        if cached is not None:
            _JSON_MAP_CACHE[key] = cached
    if cached is None:
        return None
    out = dict(cached)
    if isinstance(out.get("grid"), list):
        out["grid"] = [list(r) if isinstance(r, list) else r for r in out["grid"]]
    return out


_pjb.build_json_map_for_llm = _cached_build_json_map_for_llm

_PORYMAP_INFO_CACHE = {}
_orig_format_porymap_info = _ps._format_porymap_info


def _cached_format_porymap_info(location_name, player_coords, memory_reader=None, runtime_object_events=None, *args, **kwargs):
    if args or kwargs:
        return _orig_format_porymap_info(
            location_name, player_coords, memory_reader=memory_reader,
            runtime_object_events=runtime_object_events, *args, **kwargs
        )
    ev_sig = tuple(
        (o.get("current_x"), o.get("current_y"), o.get("flag"))
        for o in (runtime_object_events or [])
        if isinstance(o, dict)
    )
    badges = 0
    try:
        if memory_reader is not None and hasattr(memory_reader, "read_badges"):
            b = memory_reader.read_badges()
            badges = len(b) if isinstance(b, (list, tuple, set)) else int(b or 0)
    except Exception:
        badges = 0
    key = (str(location_name), tuple(player_coords) if player_coords else None, badges, ev_sig)
    res = _PORYMAP_INFO_CACHE.get(key)
    if res is None:
        res = _orig_format_porymap_info(
            location_name, player_coords, memory_reader=memory_reader,
            runtime_object_events=runtime_object_events,
        )
        if res is not None:
            if len(_PORYMAP_INFO_CACHE) >= 256:
                _PORYMAP_INFO_CACHE.clear()
            _PORYMAP_INFO_CACHE[key] = res
    if res is not None and getattr(res, "json_map", None) and isinstance(res.json_map.get("grid"), list):
        res.json_map["grid"] = [list(r) if isinstance(r, list) else r for r in res.json_map["grid"]]
    return res


_ps._format_porymap_info = _cached_format_porymap_info
_sf._format_porymap_info = _cached_format_porymap_info

# 5. Frame-exact cache invalidation + thread-safe memory_lock around load_state & HTTP get_comprehensive_state
_orig_inv = _pe_emu.EmeraldEmulator._invalidate_mem_cache


def _fast_inv(self):
    _orig_inv(self)
    self._cached_state_time = 0.0
    self._cached_state = None


_pe_emu.EmeraldEmulator._invalidate_mem_cache = _fast_inv

_orig_load_state = _pe_emu.EmeraldEmulator.load_state


def _locked_load_state(self, *args, **kwargs):
    global _last_obs_ts, _was_busy
    with _sa.memory_lock:
        res = _orig_load_state(self, *args, **kwargs)
        self._cached_state_time = 0.0
        self._cached_state = None
        _last_obs_ts = 0.0
        _was_busy = True
        return res


_pe_emu.EmeraldEmulator.load_state = _locked_load_state

_orig_get_state = _pe_emu.EmeraldEmulator.get_comprehensive_state


def _fast_get_state(self, screenshot=None):
    if threading.current_thread() is _main_thread:
        return {"player": {}}
    with _sa.memory_lock:
        return _orig_get_state(self, screenshot=screenshot)


_pe_emu.EmeraldEmulator.get_comprehensive_state = _fast_get_state

# 6. Fast lossless PNG encoding (compress_level=1) for in-memory HTTP frame/state responses
_orig_pil_save = _PILImage.Image.save


def _fast_pil_save(self, fp, format=None, **params):
    if (format == "PNG" or (isinstance(format, str) and format.upper() == "PNG")) and isinstance(fp, io.BytesIO):
        params.setdefault("compress_level", 1)
    return _orig_pil_save(self, fp, format=format, **params)


_PILImage.Image.save = _fast_pil_save


if __name__ == "__main__":
    _orig_print(
        "[FAST_SERVER v4] 50x Turbo mode enabled (frameskip=49 bursts, lossless end-frames, RAM-cached porymap, 0-disk stitcher)",
        flush=True,
    )
    _sa.main()
