"""Turbo launcher for the unmodified server/app.py on Pokemon Red.

Project-owned, like tools/fast_server.py on the Emerald side. It changes only:
- pacing: each queued button runs as one uncapped PyBoy burst (hold, release).
  The game clock stands still while the pilot decides, so runs are repeatable.
- locking: every PyBoy access goes through one lock. The stock server loads
  states and reads RAM from HTTP threads while the main loop ticks.
- text-box detection: read from the visible tilemap. The stock register check
  misses boxes such as YES/NO prompts.
- /state gains `game.screen` (18 rows of on-screen text, cursor included),
  `game.active_mon` (own battler) and `game.foe_storing` (the foe announced BIDE). All of
  it is visible to a human player.
- /state leaves out the dump of the whole map and is written by the compiled JSON
  encoder; /action reuses the state it was just asked for. The game does not run in
  between, so the pilot sees and does exactly the same.
"""
from __future__ import annotations

import functools
import os
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
sys.path[:0] = [str(ROOT / "tools" / "red_stubs"), str(ROOT)]
os.environ["GAME_TYPE"] = "red"
# No language model runs here, yet every press rewrote its cost file.
os.environ.setdefault("LLM_METRICS_WRITE_ENABLED", "false")

import numpy as np  # noqa: E402
import pydantic_core  # noqa: E402
from fastapi import Response  # noqa: E402

import pokemon_red_env.red_emulator as emu  # noqa: E402
import pokemon_red_env.red_map_reader as rr  # noqa: E402
import pokemon_red_env.red_memory_reader as mr  # noqa: E402
import server.app as sa  # noqa: E402

LOCK = threading.RLock()
GLYPH = {0x7F: " ", 0xED: "▶", 0xEC: "▷", 0xEE: "▼", 0xE1: "P", 0xE2: "M", 0x54: "é", 0xBA: "é",
         0xE0: "'", 0xE3: "-", 0xE6: "?", 0xE7: "!", 0xE8: ".", 0xF3: "/", 0xF4: ",", 0x9C: ":",
         0x9D: ";", 0x9A: "(", 0x9B: ")", 0x6E: "L", 0x79: "┌", 0x7B: "┐", 0x7D: "└", 0x7E: "┘",
         0x7A: "─", 0x7C: "│", 0xBB: "d", 0xBC: "l", 0xBD: "s", 0xBE: "t", 0xBF: "v", 0xE4: "r", 0xE5: "m"}
GLYPH.update({0x80 + i: chr(65 + i) for i in range(26)})
GLYPH.update({0xA0 + i: chr(97 + i) for i in range(26)})
GLYPH.update({0xF6 + i: str(i) for i in range(10)})


def locked(cls, *names):
    for name in names:
        fn = getattr(cls, name)

        def wrap(self, *a, _fn=fn, **k):
            with LOCK:
                return _fn(self, *a, **k)

        setattr(cls, name, functools.wraps(fn)(wrap))


def tilemap(reader) -> bytes:
    return bytes(reader.pyboy.memory[0xC3A0:0xC3A0 + 360])


def has_text_box(reader) -> bool:
    """A full-width text box is on the bottom six rows of the screen."""
    t = tilemap(reader)
    return (t[240], t[259], t[340], t[359]) == (0x79, 0x7B, 0x7D, 0x7E)


def is_in_dialog(self) -> bool:
    return not self.is_in_battle() and has_text_box(self)


def active_mon(reader):
    raw = bytes(reader.pyboy.memory[0xD014:0xD031])
    word = lambda i: raw[i] << 8 | raw[i + 1]  # noqa: E731
    name = lambda table, i: table.get(str(i), "NONE")  # noqa: E731
    return {
        "species": name(mr._SPECIES_NAMES, raw[0]), "current_hp": word(1), "max_hp": word(15),
        "status": reader._status_name(raw[4]), "level": raw[14],
        "types": [name(mr._TYPE_NAMES, raw[5]), name(mr._TYPE_NAMES, raw[6])],
        "moves": [name(mr._MOVE_NAMES, m) if m else "NONE" for m in raw[8:12]],
        "move_pp": [p & 0x3F for p in raw[25:29]],
        "attack": word(17), "defense": word(19), "speed": word(21), "special": word(23),
    }


def changed_tiles(reader):
    """Cells of the current map whose tile differs from the static map data
    (opened doors, cut trees, thrown switches): [x, y, walkable]."""
    m = reader.pyboy.memory
    static = reader.map_reader._load_map_data(reader.read_location()).get("raw_tile", [])
    if not static:
        return []
    w, h = m[0xD369], m[0xD368]
    if (len(static[0]), len(static)) != (2 * w, 2 * h):
        return []
    blocks = bytes(m[0xC6E8:0xC6E8 + (w + 6) * (h + 6)])
    memo_key = (m[0xD35E], bytes(m[0xD52B:0xD532]), blocks)
    if getattr(reader, "_changed_key", None) == memo_key:
        return reader._changed
    bank, ptr = m[0xD52B], m[0xD52C] | m[0xD52D] << 8
    if not (0x4000 <= ptr and ptr + 16 * max(blocks) + 15 < 0x8000):
        return []  # map and tileset are still being swapped
    coll, floor = m[0xD530] | m[0xD531] << 8, set()
    while (t := m[coll]) != 0xFF:
        floor.add(t)
        coll += 1
    out = []
    for y in range(2 * h):
        for x in range(2 * w):
            block = blocks[(y // 2 + 3) * (w + 6) + x // 2 + 3]
            tile = m[bank, ptr + 16 * block + 8 * (y % 2) + 4 + 2 * (x % 2)]
            if tile != static[y][x][0]:
                out.append([x, y, tile in floor])
    reader._changed_key, reader._changed = memo_key, out
    return out


stock_state = mr.RedMemoryReader.get_comprehensive_state


def get_comprehensive_state(self, screenshot=None):
    state = stock_state(self, screenshot)
    t = tilemap(self)
    game = state["game"]
    game["screen"] = ["".join(GLYPH.get(b, "·") for b in t[r * 20:r * 20 + 20]) for r in range(18)]
    state["map"]["changed_tiles"] = changed_tiles(self)
    game["surfing"] = self._read_u8(0xD700) == 2
    game["active_mon"] = active_mon(self) if self.is_in_battle() else None
    # "used BIDE!" was on screen, but only for a moment between two looks.
    game["foe_storing"] = self.is_in_battle() and bool(self._read_u8(0xD067) & 1)
    return state


mr.RedMemoryReader.is_in_dialog = is_in_dialog
mr.RedMemoryReader.get_comprehensive_state = get_comprehensive_state
locked(emu.RedEmulator, "load_state", "save_state", "get_comprehensive_state", "get_screenshot",
       "get_milestones", "check_and_update_milestones", "get_party_pokemon", "get_location",
       "get_coordinates", "get_money")


def drop_state_cache(env) -> None:
    for name in ("_cached_state", "_cached_state_time", "_told"):
        env.__dict__.pop(name, None)


# /whole_map still answers. As part of every /state the dump cost up to 30 ms on a large
# map, and no pilot code reads it.
stock_whole_map = rr.RedMapReader.get_whole_map_data
emu.RedEmulator.get_whole_map = lambda self: stock_whole_map(self.memory_reader.map_reader)


def no_whole_map(self):
    name = self.read_map_name()  # the dump also forgot cut trees when the map changed
    self._ensure_npc_cache(name, self._load_map_data(name).get("npc_data", []))
    return {}


rr.RedMapReader.get_whole_map_data = no_whole_map

read_state = emu.RedEmulator.get_comprehensive_state


def env_state(self, *a, **k):
    """/action asks twice, for its log and the milestones. The clock stands still between
    two bursts, so what /state said holds until `drop_state_cache`."""
    if sys._getframe(1).f_code.co_name == "take_action" and "_told" in self.__dict__:
        return self._told
    state = read_state(self, *a, **k)
    self._told = {k: v for k, v in state.items() if k not in ("map", "visual")}
    return state


emu.RedEmulator.get_comprehensive_state = env_state


stock_load = emu.RedEmulator.load_state


def load_state(self, *a, **k):
    with LOCK:
        stock_load(self, *a, **k)
        drop_state_cache(self)


emu.RedEmulator.load_state = load_state


def game_loop(manual_mode=False):
    env, frames, busy = sa.env, 0, 0.0
    last_log = time.time()
    while sa.running:
        if not sa.action_queue:
            time.sleep(0.0003)
            continue
        sa.current_action = "BUSY"  # keeps /queue_status non-empty until the burst is done
        act = sa.action_queue.pop(0)
        act = act if isinstance(act, dict) else {"button": act}
        preset = sa.SPEED_PRESETS.get(act.get("speed"), sa.SPEED_PRESETS[sa.DEFAULT_SPEED])
        hold, release = act.get("hold_frames"), act.get("release_frames")
        hold = preset["hold"] if hold is None else hold
        release = preset["release"] if release is None else release
        key = env.KEY_MAP.get(act["button"].lower())
        t0 = time.perf_counter()
        with LOCK:
            if key and hold:
                env.pyboy.button_press(key)
                env.pyboy.tick(hold, False)
                env.pyboy.button_release(key)
            env.pyboy.tick(max(1, release), True)
            env.memory_reader._check_area_transition()
            drop_state_cache(env)
            shot = env.get_screenshot()
            xy, place = env.memory_reader.read_coordinates(), env.memory_reader.read_location()
        with sa.obs_lock:
            sa.current_obs = np.array(shot)
        frames += hold + release
        busy += time.perf_counter() - t0
        for item in reversed(sa.recent_button_presses):
            if not item["completed"]:
                item["completed"] = True
                item["end_pos"] = (*xy, place)
                break
        with sa.step_lock:
            sa.step_count += 1
        sa.current_action = None
        if time.time() - last_log > 10:
            print(f"[red-fast] frames={frames} emulation={frames / max(busy, 1e-6) / 60:.0f}x "
                  f"queue={len(sa.action_queue)}", flush=True)
            last_log = time.time()


sa.game_loop = game_loop
# The stock /state reuses map data (sprites included) for seconds per location.
# At turbo speed that is minutes of game time.
sa._state_cache_ttl = -1.0

for route in sa.app.router.routes:
    if getattr(route, "path", None) == "/state":
        handler = route.dependant.call

        async def encoded(_handler=handler):
            return Response(pydantic_core.to_json(await _handler()), media_type="application/json")

        route.dependant.call = encoded

if __name__ == "__main__":
    if "--game" not in sys.argv:
        sys.argv += ["--game", "red"]
    sa.main()
