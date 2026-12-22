"""Fly-Mode active clear collector (Axis 2).

For each test checkpoint stage (03..09) this tool warps directly inside the target Gym / League hall
(same RAM warp-injection as `generate_stage_checkpoints.py`) and then runs a *real* best-first
state-space search over live mGBA save-states (save_state/load_state), pressing Up/Down/Left/Right/A,
auto-resolving trainer battles and dialogs, to find action sequences that increase badges /
defeat trainers / reach deeper rooms. The best verified chain is replayed and every overworld step is
recorded as (domain-neutral live-RAM sensor prompt -> action) for neural indoor-policy distillation.

The sensor prompt MUST stay byte-identical to `world_nav::build_indoor_policy_prompt` in Rust.
"""
from __future__ import annotations

import heapq
import json
import sys
import time
import zlib
from pathlib import Path
from typing import Any

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tools" / "scout"))

from pokemon_env.emulator import EmeraldEmulator  # noqa: E402
from pokemon_env.emerald_utils import ADDRESSES, read_experience_tables, read_species_info  # noqa: E402
import generate_stage_checkpoints as G  # noqa: E402

OUT_SHARD = ROOT / "pokemon-emerald-rust" / "shards" / "fly_clear_trajectories.jsonl"
OUT_REPORT = ROOT / "pokemon-emerald-rust" / "reports" / "parallel" / "fly_clear_report.json"
TMP_DIR = ROOT / "pokemon-emerald-rust" / "reports" / "parallel"

# (bank, num) interior start map per stage (tooling only; never used by the Rust runtime).
INTERIOR_ENTRY = {
    "stage_03": (10, 0),
    "stage_04": (4, 1),
    "stage_05": (8, 1),
    "stage_06": (12, 1),
    "stage_07": (14, 0),
    "stage_08": (15, 0),
}
BUTTONS = ["up", "down", "left", "right", "a"]
INTERIOR_TOKENS = ("GYM", "LEAGUE", "HALL", "SIDNEY", "PHOEBE", "GLACIA", "DRAKE", "CHAMPION")


def is_interior(loc: str) -> bool:
    up = loc.upper()
    return any(t in up for t in INTERIOR_TOKENS)


def canonical_key(raw: str) -> str:
    up = raw.strip().upper()
    if up.startswith("MAP_"):
        up = up[4:]
    key = "".join(c for c in up if c.isascii() and c.isalnum())
    if key.endswith("ALT"):
        key = key[:-3]
    return key


PORY_INDEX: dict[str, dict[str, Any]] = {}


def load_porymap_index() -> None:
    if PORY_INDEX:
        return
    maps_dir = ROOT / "pokemon_env" / "porymap" / "data" / "maps"
    if not maps_dir.is_dir():
        return
    for mp in maps_dir.glob("*/map.json"):
        try:
            data = json.loads(mp.read_text(encoding="utf-8"))
        except Exception:
            continue
        ck = canonical_key(str(data.get("name") or mp.parent.name))
        if not ck:
            continue
        objs = data.get("object_events") or []
        boss_xy = (int(objs[0]["x"]), int(objs[0]["y"])) if objs and "x" in objs[0] and "y" in objs[0] else None
        PORY_INDEX[ck] = {
            "npcs": {(int(o["x"]), int(o["y"])) for o in objs if "x" in o and "y" in o},
            "warps": {(int(w["x"]), int(w["y"])) for w in (data.get("warp_events") or []) if "x" in w and "y" in w},
            "coords": {(int(c["x"]), int(c["y"])) for c in (data.get("coord_events") or []) if "x" in c and "y" in c},
            "boss_xy": boss_xy,
        }


def pory_for_loc(loc: str) -> dict[str, Any]:
    if not PORY_INDEX:
        load_porymap_index()
    ck = canonical_key(loc)
    if ck in PORY_INDEX:
        return PORY_INDEX[ck]
    if len(ck) >= 6:
        hits = [v for k, v in PORY_INDEX.items() if k.endswith(ck) or ck.endswith(k)]
        if len(hits) == 1:
            return hits[0]
    return {"npcs": set(), "warps": set(), "coords": set(), "boss_xy": None}


def indoor_prompt(st: dict[str, Any], prev: str = "n", vc: int = 0, h3: str = "nnn") -> str:
    """Python twin of `world_nav::build_indoor_policy_prompt` (ego memory + 7x7 live RAM metatile window)."""
    loc = str(st["player"]["location"])
    pos = st["player"]["position"]
    vcc = min(3, max(0, int(vc)))
    out = f"map={canonical_key(loc)} pos={int(pos['x'])},{int(pos['y'])} prev={prev} vc={vcc} h3={h3}"
    rows = (st.get("map") or {}).get("metatile_info") or []
    for dy in range(-7, 8):
        for dx in range(-7, 8):
            if dx == 0 and dy == 0:
                continue
            cell = None
            if 0 <= 7 + dy < len(rows) and isinstance(rows[7 + dy], list) and 0 <= 7 + dx < len(rows[7 + dy]):
                cell = rows[7 + dy][7 + dx]
            if isinstance(cell, dict):
                blocked = int(cell.get("collision", 0) or 0) != 0 or not bool(cell.get("passable", True))
                surfable = bool(cell.get("surfable", False))
                behavior = str(cell.get("behavior", "NORMAL") or "NORMAL")
                ch = "w" if surfable else ("x" if blocked else "f")
            else:
                ch, behavior = "x", "NORMAL"
            tag = "t" if max(abs(dx), abs(dy)) <= 3 else "o"
            out += f" {tag}{dx}_{dy}={ch}"
            if behavior != "NORMAL" and behavior:
                out += f" b{dx}_{dy}={behavior.lower()}"
    return out


class Searcher:
    def __init__(self, emu: EmeraldEmulator):
        self.emu = emu
        self.mr = emu.memory_reader
        self.root_party: bytes | None = None
        self.win_badges: int | None = None

    def reached_goal(self) -> bool:
        sb1 = self.mr._read_u32(ADDRESSES["gSaveBlock1Ptr"])
        flags_all = bytes(self.emu.read_memory(sb1 + 0x1270, 0x120))
        badges = sum(1 for f in range(0x867, 0x86F) if (flags_all[f >> 3] >> (f & 7)) & 1)
        champ = bool((flags_all[0x87F >> 3] >> (0x87F & 7)) & 1) or ("HALL OF FAME" in self.mr.read_location().upper())
        return champ or (self.win_badges is not None and badges > self.win_badges)

    def field_locked(self) -> bool:
        return self.mr._read_u8(0x03000F2C) != 0

    def press_seq(self, btns: tuple[str, ...] | list[str], hold_frames: int = 4, release_frames: int = 6) -> None:
        for b in btns:
            self.emu.press_buttons([b], hold_frames=hold_frames, release_frames=release_frames)

    def shot_white(self) -> float:
        rgb = np.asarray(self.emu.get_screenshot().convert("RGB"), dtype=np.uint8)
        s = G.frame_stats(rgb)
        return s["bot_white_ratio"] if s["mean_luma"] > 0.05 else -1.0

    def run_battle(self, max_turns: int = 10000) -> bool:
        seq = ("up", "left", "a", "a", "a", "a", "a", "a", "a", "a")
        for i in range(max_turns):
            if not self.mr.is_in_battle():
                return True
            if i > 0 and i % 40 == 0:
                try:
                    party = self.mr.read_party_pokemon()
                except Exception:
                    party = []
                if party and party[0].current_hp == 0:
                    downs = 1 + ((i // 40) % max(1, len(party) - 1))
                    self.press_seq(["down"] * downs + ["a", "a"])
                alive = next((p for p in party if p.current_hp > 0), None)
                if alive is not None and alive.move_pp and (alive.move_pp[0] == 0 or i >= 40):
                    nonzero = [m for m in range(min(4, len(alive.move_pp))) if alive.move_pp[m] > 0]
                    if nonzero:
                        alt = nonzero[(i // 40) % len(nonzero)]
                        nav = [] if alt == 0 else (["right"] if alt == 1 else (["down"] if alt == 2 else ["down", "right"]))
                        self.press_seq(["b", "b", "up", "left", "a"], hold_frames=4, release_frames=10)
                        self.press_seq(["up", "left"] + nav + ["a", "a"], hold_frames=4, release_frames=8)
            self.emu.press_buttons([seq[i % len(seq)]], hold_frames=3, release_frames=4)
        return not self.mr.is_in_battle()

    def settle(self, max_iter: int = 3500, _allow_post_warp: bool = True) -> None:
        was_locked = False
        for _ in range(max_iter):
            if self.mr.is_in_battle():
                was_locked = True
                if not self.run_battle():
                    return
                if self.root_party is not None:
                    G.write_bytes(self.emu, ADDRESSES["gPlayerParty"], self.root_party)
                if self.reached_goal():
                    return
                continue
            if self.reached_goal():
                return
            if self.field_locked():
                was_locked = True
                self.emu.press_buttons(["a"], hold_frames=4, release_frames=6)
                continue
            break
        if was_locked and _allow_post_warp and not self.reached_goal():
            # Allow warp-arrival screen fade / map buffer settle before next move
            self.emu.tick(20)
            if self.mr.is_in_battle() or self.field_locked():
                self.settle(max_iter=max_iter, _allow_post_warp=False)

    def step_overworld(self, btn: str, pre_xy: tuple[int, int] | None = None) -> None:
        if pre_xy is None:
            px, py = self.mr.read_coordinates()
            pre_xy = (int(px), int(py))
        pre_loc = self.mr.read_location()
        self.emu.press_buttons([btn], hold_frames=16, release_frames=1)
        self.emu.tick(6)
        if not self.mr.is_in_battle() and not self.field_locked():
            nx, ny = self.mr.read_coordinates()
            if (int(nx), int(ny)) == pre_xy:
                # Trainer `!` sightline cutscenes take ~18-24 frames before script/battle locks
                self.emu.tick(18)
            elif (int(nx), int(ny)) in pory_for_loc(pre_loc)["coords"]:
                # Floor-switch / coord_event scripts assert field_locked ~10 frames after arrival
                self.emu.tick(12)
            else:
                try:
                    grid = self.mr._read_map_data_internal(7) or []
                    bname = getattr(grid[7][7][1], "name", str(grid[7][7][1]))
                    if "ICE" in bname:
                        # Section-ending thin/cracked ice animations lock briefly while stairs form
                        self.emu.tick(12)
                except Exception:
                    pass
        self.settle()
        nx, ny = self.mr.read_coordinates()
        if self.mr.read_location() != pre_loc or abs(int(nx) - pre_xy[0]) + abs(int(ny) - pre_xy[1]) > 1:
            self.emu.tick(20)

    def trainer_flags(self) -> bytes:
        sb1 = self.mr._read_u32(ADDRESSES["gSaveBlock1Ptr"])
        return bytes(self.emu.read_memory(sb1 + 0x1270 + (0x500 >> 3), 128))

    def fresh_state(self) -> dict[str, Any]:
        self.emu._cached_state_time = 0.0
        self.emu._cached_state = None
        return self.emu.get_comprehensive_state()

    def observe(self) -> dict[str, Any]:
        st = self.fresh_state()
        flags = self.trainer_flags()
        n_tr = sum(bin(b).count("1") for b in flags)
        rows = (st.get("map") or {}).get("metatile_info") or []
        sig = []
        for dy in range(-3, 4):
            for dx in range(-3, 4):
                cell = rows[7 + dy][7 + dx] if len(rows) > 7 + dy and len(rows[7 + dy]) > 7 + dx else None
                if isinstance(cell, dict):
                    blocked = int(cell.get("collision", 0) or 0) != 0 or not bool(cell.get("passable", True))
                    sig.append("x" if blocked else "f")
                else:
                    sig.append("?")
        pos = st["player"]["position"]
        badges = len(st["game"].get("badges") or [])
        champ = bool((st["game"].get("progress_context") or {}).get("is_champion", False))
        return {
            "loc": str(st["player"]["location"]),
            "x": int(pos["x"]),
            "y": int(pos["y"]),
            "badges": badges,
            "champ": champ,
            "n_tr": n_tr,
            "key": (
                str(st["player"]["location"]),
                int(pos["x"]),
                int(pos["y"]),
                zlib.crc32("".join(sig).encode()),
                zlib.crc32(flags),
                badges,
            ),
        }

    def act(self, btn: str) -> None:
        self.emu.press_buttons([btn], hold_frames=16, release_frames=1)
        self.settle()

    def fast_observe(self) -> dict[str, Any]:
        """RAM-only observation (no get_comprehensive_state / no sleeps) used inside the search loop."""
        mr = self.mr
        sb1 = mr._read_u32(ADDRESSES["gSaveBlock1Ptr"])
        loc = str(mr.read_location())
        x, y = mr.read_coordinates()
        flags_all = bytes(self.emu.read_memory(sb1 + 0x1270, 0x120))
        badges = sum(1 for f in range(0x867, 0x86F) if (flags_all[f >> 3] >> (f & 7)) & 1)
        champ = bool((flags_all[0x87F >> 3] >> (0x87F & 7)) & 1) or ("HALL OF FAME" in loc.upper())
        tflags = flags_all[(0x500 >> 3) : (0x500 >> 3) + 128]
        n_tr = sum(bin(b).count("1") for b in tflags)
        if not mr._map_buffer_addr or loc != getattr(self, "_last_loc", None):
            mr._find_map_buffer_addresses()
            self._last_loc = loc
        grid = mr._read_map_data_internal(7) or []
        sig = []
        cracked = 0
        thin_ice = 0
        for row in grid:
            for cell in row:
                tid, beh, col = cell[0], cell[1], cell[2]
                bname = getattr(beh, "name", str(beh))
                sig.append(f"{tid}:{int(col)}:{bname}")
                if "CRACKED_ICE" in bname:
                    cracked += 1
                elif "THIN_ICE" in bname:
                    thin_ice += 1
        grid_crc = zlib.crc32("|".join(sig).encode())
        try:
            npcs = mr._read_proper_gobject_events(x, y) or []
        except Exception:
            npcs = []
        loc_u = loc.upper()
        if "FORTREE" in loc_u:
            puzzle_crc = zlib.crc32(bytes(self.emu.read_memory(sb1 + 0x139C, 8)))
        elif "MOSSDEEP" in loc_u:
            raw = bytes(self.emu.read_memory(0x02037350, 16 * 36))
            # Slot 0 is the player (local_id=255); only rotating puzzle statues (gfx 224) define switch state.
            rot_state = sorted(
                (
                    raw[i * 36 + 8],
                    int.from_bytes(raw[i * 36 + 16 : i * 36 + 18], "little", signed=True) - 7,
                    int.from_bytes(raw[i * 36 + 18 : i * 36 + 20], "little", signed=True) - 7,
                )
                for i in range(1, 16)
                if (raw[i * 36] & 1) and raw[i * 36 + 8] != 255 and raw[i * 36 + 5] == 224
            )
            puzzle_crc = zlib.crc32(repr(rot_state).encode("utf-8"))
        else:
            puzzle_crc = 0
        adj: dict[str, tuple[bool, str]] = {}
        for b, (dx, dy) in (("up", (0, -1)), ("down", (0, 1)), ("left", (-1, 0)), ("right", (1, 0))):
            try:
                cell = grid[7 + dy][7 + dx]
                adj[b] = (int(cell[2]) != 0, getattr(cell[1], "name", str(cell[1])))
            except Exception:
                adj[b] = (False, "NORMAL")
        try:
            on_ice = "ICE" in getattr(grid[7][7][1], "name", str(grid[7][7][1]))
        except Exception:
            on_ice = False
        pm = pory_for_loc(loc)
        npc_xy = {(int(o.get("current_x", -999)), int(o.get("current_y", -999))) for o in npcs} | pm["npcs"]
        return {
            "loc": loc,
            "x": int(x),
            "y": int(y),
            "badges": badges,
            "champ": champ,
            "n_tr": n_tr,
            "grid_crc": grid_crc,
            "puzzle_crc": puzzle_crc,
            "cracked_ice": cracked,
            "thin_ice": thin_ice,
            "on_ice": on_ice,
            "adj": adj,
            "npc_xy": npc_xy,
            "warp_xy": pm["warps"],
            "coord_xy": pm["coords"],
            "boss_xy": pm["boss_xy"],
            "key": (loc, int(x), int(y), grid_crc, zlib.crc32(flags_all), badges, puzzle_crc),
        }


def score_of(
    obs: dict[str, Any],
    depth: int,
    root: dict[str, Any],
    visited_maps: frozenset,
    novel_layout: bool,
    novel_sector: bool,
    is_ice_gym: bool,
    is_league: bool,
    novel_jump: bool = False,
) -> float:
    tr_delta = obs["n_tr"] - root["n_tr"]
    tr_bonus = (4000.0 * tr_delta) if is_league else (1800.0 * min(tr_delta, 3))
    bx_by = obs.get("boss_xy")
    if is_ice_gym:
        boss_term = 60.0 * (25 - obs["y"])
    elif bx_by is not None:
        w_boss = 2.0 if len(obs["warp_xy"]) >= 6 else 25.0
        boss_term = -w_boss * (abs(obs["x"] - bx_by[0]) + abs(obs["y"] - bx_by[1]))
    elif obs["warp_xy"]:
        top_w = min(obs["warp_xy"], key=lambda xy: (xy[1], xy[0]))
        if top_w[1] <= 4:
            boss_term = -25.0 * (abs(obs["x"] - top_w[0]) + abs(obs["y"] - top_w[1]))
        else:
            boss_term = 12.0 * (120 - obs["y"])
    else:
        boss_term = 12.0 * (120 - obs["y"])
    ice_w = 250.0 if is_ice_gym else 180.0
    sc = (
        100000.0 * (obs["badges"] - root["badges"])
        + 500000.0 * (1 if obs["champ"] else 0)
        + 6000.0 * len(visited_maps)
        + tr_bonus
        + boss_term
        + ice_w * obs["cracked_ice"]
        + (3000.0 if novel_jump else 0.0)
        + (1000.0 if novel_layout else 0.0)
        + (1200.0 if (novel_sector and not is_league) else 0.0)
        - 0.5 * depth
    )
    if is_ice_gym and obs["loc"].upper().endswith("B1F"):
        sc -= 500.0
    return sc


DIRS = (("up", (0, -1)), ("down", (0, 1)), ("left", (-1, 0)), ("right", (1, 0)))
OPP = {"up": "down", "down": "up", "left": "right", "right": "left"}


def _bfs_subgoal(
    emu: EmeraldEmulator,
    S: Searcher,
    start_state: bytes,
    start_obs: dict[str, Any],
    base_path: list[str],
    goal_fn: Any,
    heur_fn: Any,
    forbid_fn: Any = None,
    max_exp: int = 350,
    budget_s: float = 30.0,
) -> tuple[str, bytes | None, dict[str, Any], list[str], int]:
    if goal_fn(start_obs):
        status = "badge" if start_obs["badges"] > (S.win_badges or 0) else "goal"
        return status, start_state, start_obs, list(base_path), 0
    seen = {start_obs["key"]}
    seen_puzzles = {(start_obs["loc"], start_obs["grid_crc"], start_obs["puzzle_crc"])}
    heap: list[tuple[float, int, int, bytes, list[str], dict[str, Any]]] = []
    ctr = 0
    s0 = -float(heur_fn(start_obs))
    heapq.heappush(heap, (-s0, 0, ctr, start_state, list(base_path), start_obs))
    best = (float(heur_fn(start_obs)), start_state, start_obs, list(base_path))
    t0 = time.time()
    expanded = 0
    while heap and expanded < max_exp and time.time() - t0 < budget_s:
        _, depth, _, state, path, obs = heapq.heappop(heap)
        expanded += 1
        near_interest = any(
            (obs["x"] + dx, obs["y"] + dy) in obs["npc_xy"] or obs["adj"][b][1] != "NORMAL"
            for b, (dx, dy) in DIRS
        )
        tries: list[str] = []
        for b, (dx, dy) in DIRS:
            blocked, bname = obs["adj"][b]
            nx, ny = obs["x"] + dx, obs["y"] + dy
            if (
                blocked
                and bname == "NORMAL"
                and (nx, ny) not in obs["npc_xy"]
                and (nx, ny) not in obs["warp_xy"]
                and (nx, ny) not in obs["coord_xy"]
                and not any((nx + ox, ny + oy) in obs["warp_xy"] for _, (ox, oy) in DIRS)
            ):
                continue
            tries.append(b)
        if near_interest and path and path[-1] != "a":
            tries.append("a")
        for btn in tries:
            if time.time() - t0 >= budget_s:
                break
            emu.load_state(state_bytes=state)
            S.step_overworld(btn, (obs["x"], obs["y"]))
            if emu.memory_reader.is_in_battle():
                continue
            child = S.fast_observe()
            c_rel_depth = len(path) + 1 - len(base_path)
            if child["badges"] > (S.win_badges or 0) or child["champ"]:
                return "badge", emu.save_state(), child, path + [btn], expanded
            if not is_interior(child["loc"]) or (forbid_fn is not None and forbid_fn(child)):
                continue
            if btn != "a" and child["key"] == obs["key"]:
                emu.press_buttons(["a"], hold_frames=6, release_frames=10)
                S.settle()
                if emu.memory_reader.is_in_battle():
                    continue
                child = S.fast_observe()
                if child["badges"] > (S.win_badges or 0) or child["champ"]:
                    return "badge", emu.save_state(), child, path + [btn, "a"], expanded
                if not is_interior(child["loc"]) or child["key"] == obs["key"]:
                    continue
                if forbid_fn is not None and forbid_fn(child):
                    continue
                npath = path + [btn, "a"]
                c_rel_depth += 1
            else:
                npath = path + [btn]
            if goal_fn(child):
                return "goal", emu.save_state(), child, npath, expanded
            if child["key"] in seen:
                continue
            seen.add(child["key"])
            pk = (child["loc"], child["grid_crc"], child["puzzle_crc"])
            novel_puzzle = pk not in seen_puzzles
            seen_puzzles.add(pk)
            h_child = float(heur_fn(child))
            sc = -h_child + (15.0 if novel_puzzle else 0.0) - 0.5 * c_rel_depth
            st_child = emu.save_state()
            if h_child < best[0]:
                best = (h_child, st_child, child, npath)
            ctr += 1
            heapq.heappush(heap, (-sc, len(npath), ctr, st_child, npath, child))
    return "timeout", best[1], best[2], best[3], expanded


def _toggle_switch(
    emu: EmeraldEmulator,
    S: Searcher,
    state: bytes,
    obs: dict[str, Any],
    path: list[str],
    step_out_btn: str,
    step_in_btn: str,
    extra_toggles: int,
) -> tuple[bytes, dict[str, Any], list[str]] | None:
    cur_state = state
    cur_obs = obs
    cur_path = list(path)
    emu.load_state(state_bytes=cur_state)
    for _ in range(extra_toggles):
        S.step_overworld(step_out_btn, (cur_obs["x"], cur_obs["y"]))
        if emu.memory_reader.is_in_battle() or S.field_locked():
            return None
        mid_obs = S.fast_observe()
        cur_path.append(step_out_btn)
        S.step_overworld(step_in_btn, (mid_obs["x"], mid_obs["y"]))
        if emu.memory_reader.is_in_battle() or S.field_locked():
            return None
        cur_obs = S.fast_observe()
        cur_path.append(step_in_btn)
    return emu.save_state(), cur_obs, cur_path


def _replay_buttons(
    emu: EmeraldEmulator,
    S: Searcher,
    start_state: bytes,
    base_path: list[str],
    rel_btns: list[str],
) -> tuple[bytes, dict[str, Any], list[str]] | None:
    emu.load_state(state_bytes=start_state)
    for b in rel_btns:
        if b == "a":
            emu.press_buttons(["a"], hold_frames=6, release_frames=10)
            S.settle()
        else:
            S.step_overworld(b)
        if emu.memory_reader.is_in_battle() or S.field_locked():
            return None
    obs = S.fast_observe()
    if not is_interior(obs["loc"]):
        return None
    return emu.save_state(), obs, list(base_path) + list(rel_btns)


def search_mossdeep_gym(
    emu: EmeraldEmulator,
    S: Searcher,
    root_state: bytes,
    root: dict[str, Any],
    budget_s: float,
) -> dict[str, Any]:
    t0 = time.time()
    total_exp = 0
    best_obs = root
    best_path: list[str] = []

    def fail_ret() -> dict[str, Any]:
        return {
            "cleared": False,
            "path": best_path,
            "obs": best_obs,
            "expanded": total_exp,
            "seconds": round(time.time() - t0, 1),
            "root": root,
        }

    # Leg 1: Island 1 (6,35) -> Island 2B (x>=18, 20<=y<=26) via Warp 8 (1,33)
    st, st1, obs1, p1, e1 = _bfs_subgoal(
        emu, S, root_state, root, [],
        goal_fn=lambda o: o["x"] >= 18 and 20 <= o["y"] <= 26,
        heur_fn=lambda o: abs(o["x"] - 1) + abs(o["y"] - 33),
        forbid_fn=lambda o: o["y"] < 18,
        max_exp=120,
        budget_s=min(30.0, budget_s),
    )
    total_exp += e1
    best_obs, best_path = obs1, p1
    print(f"[MOSSDEEP_LEG1] {st} exp={e1} pos=({obs1['x']},{obs1['y']})", flush=True)
    if st == "badge":
        return {"cleared": True, "path": p1, "obs": obs1, "expanded": total_exp, "seconds": round(time.time() - t0, 1), "root": root}
    if st != "goal" or st1 is None:
        return fail_ret()

    # Leg 2: Island 2B (20,24) -> GreenFloorSwitch (15,34)
    st, st2, obs2, p2, e2 = _bfs_subgoal(
        emu, S, st1, obs1, p1,
        goal_fn=lambda o: (o["x"], o["y"]) == (15, 34),
        heur_fn=lambda o: abs(o["x"] - 15) + abs(o["y"] - 34),
        forbid_fn=lambda o: o["x"] < 14 or o["y"] < 20,
        max_exp=250,
        budget_s=35.0,
    )
    total_exp += e2
    print(f"[MOSSDEEP_LEG2] {st} exp={e2} pos=({obs2['x']},{obs2['y']})", flush=True)
    if st == "goal" and st2 is not None:
        best_obs, best_path = obs2, p2

    p_rel_3a_4b: list[str] | None = None

    for k_green in (1, 2, 3, 0):
        if time.time() - t0 >= budget_s:
            break
        if k_green == 0:
            cur_st, cur_obs, cur_p = st1, obs1, p1
        else:
            if st != "goal" or st2 is None:
                continue
            tog = _toggle_switch(emu, S, st2, obs2, p2, "right", "left", (k_green - 1) % 4)
            if tog is None:
                continue
            cur_st, cur_obs, cur_p = tog

        st4b_res = None
        if p_rel_3a_4b is not None and (cur_obs["x"], cur_obs["y"]) == (15, 34):
            rep = _replay_buttons(emu, S, cur_st, cur_p, p_rel_3a_4b)
            if rep is not None and 10 <= rep[1]["x"] <= 14 and rep[1]["y"] >= 32:
                st4b_res = rep
                print(f"[MOSSDEEP_LEG3a4b_REPLAY kg={k_green}] pos=({rep[1]['x']},{rep[1]['y']})", flush=True)

        if st4b_res is None:
            # Leg 3a: -> Island 2A (x<=10, 17<=y<=24) via Warp 7 (23,20)
            s3a, st3a, obs3a, p3a, e3a = _bfs_subgoal(
                emu, S, cur_st, cur_obs, cur_p,
                goal_fn=lambda o: o["x"] <= 10 and 17 <= o["y"] <= 24,
                heur_fn=lambda o: abs(o["x"] - 23) + abs(o["y"] - 20),
                forbid_fn=lambda o: o["x"] <= 10 and o["y"] >= 27,
                max_exp=400,
                budget_s=35.0,
            )
            total_exp += e3a
            print(f"[MOSSDEEP_LEG3a kg={k_green}] {s3a} exp={e3a} pos=({obs3a['x']},{obs3a['y']})", flush=True)
            if s3a != "goal" or st3a is None:
                continue
            best_obs, best_path = obs3a, p3a

            # Leg 3b: Island 2A (9,18) -> Island 3 (4<=x<=13, y<=13) via Warp 4 (7,18)
            s3b, st3b, obs3b, p3b, e3b = _bfs_subgoal(
                emu, S, st3a, obs3a, p3a,
                goal_fn=lambda o: 4 <= o["x"] <= 13 and o["y"] <= 13,
                heur_fn=lambda o: abs(o["x"] - 7) + abs(o["y"] - 18),
                forbid_fn=lambda o: o["y"] >= 20,
                max_exp=100,
                budget_s=15.0,
            )
            total_exp += e3b
            print(f"[MOSSDEEP_LEG3b kg={k_green}] {s3b} exp={e3b} pos=({obs3b['x']},{obs3b['y']})", flush=True)
            if s3b != "goal" or st3b is None:
                continue
            best_obs, best_path = obs3b, p3b

            # Leg 4a: Island 3 (8,12) -> RedFloorSwitch (8,6)
            s4a, st4a, obs4a, p4a, e4a = _bfs_subgoal(
                emu, S, st3b, obs3b, p3b,
                goal_fn=lambda o: (o["x"], o["y"]) == (8, 6),
                heur_fn=lambda o: abs(o["x"] - 8) + abs(o["y"] - 6),
                forbid_fn=lambda o: o["y"] > 13,
                max_exp=300,
                budget_s=60.0,
            )
            total_exp += e4a
            print(f"[MOSSDEEP_LEG4a kg={k_green}] {s4a} exp={e4a} pos=({obs4a['x']},{obs4a['y']})", flush=True)
            if s4a != "goal" or st4a is None:
                continue
            best_obs, best_path = obs4a, p4a

            for k_red in (3, 1):
                if time.time() - t0 >= budget_s:
                    break
                tog_r = _toggle_switch(emu, S, st4a, obs4a, p4a, "up", "down", k_red - 1)
                if tog_r is None:
                    continue
                r_st, r_obs, r_p = tog_r
                emu.load_state(state_bytes=r_st)
                S.step_overworld("up", (r_obs["x"], r_obs["y"]))
                if emu.memory_reader.is_in_battle() or S.field_locked():
                    continue
                r_obs = S.fast_observe()
                if (r_obs["x"], r_obs["y"]) != (8, 5):
                    continue
                r_st = emu.save_state()
                r_p = list(r_p) + ["up"]
                s4b1, st4b1, obs4b1, p4b1, e4b1 = _bfs_subgoal(
                    emu, S, r_st, r_obs, r_p,
                    goal_fn=lambda o: o["x"] >= 11 and o["y"] <= 9,
                    heur_fn=lambda o: (
                        (abs(o["x"] - 5) + abs(o["y"] - 4) + 18)
                        if (o["x"] <= 8 and o["y"] <= 6)
                        else (
                            (abs(o["x"] - 6) + abs(o["y"] - 7) + 10)
                            if (o["x"] <= 8 and o["y"] <= 8)
                            else (abs(o["x"] - 11) + abs(o["y"] - 9))
                        )
                    ),
                    forbid_fn=lambda o: o["y"] > 12 or (o["x"], o["y"]) == (8, 6),
                    max_exp=400,
                    budget_s=45.0,
                )
                total_exp += e4b1
                print(f"[MOSSDEEP_LEG4b1 kg={k_green} kr={k_red}] {s4b1} exp={e4b1} pos=({obs4b1['x']},{obs4b1['y']})", flush=True)
                if s4b1 != "goal" or st4b1 is None:
                    continue

                s4b2, st4b, obs4b, p4b, e4b2 = _bfs_subgoal(
                    emu, S, st4b1, obs4b1, p4b1,
                    goal_fn=lambda o: 10 <= o["x"] <= 14 and o["y"] >= 32,
                    heur_fn=lambda o: abs(o["x"] - 11) + abs(o["y"] - 3),
                    forbid_fn=lambda o: o["x"] < 10 or (14 <= o["y"] <= 29),
                    max_exp=120,
                    budget_s=20.0,
                )
                total_exp += e4b2
                print(f"[MOSSDEEP_LEG4b2 kg={k_green} kr={k_red}] {s4b2} exp={e4b2} pos=({obs4b['x']},{obs4b['y']})", flush=True)
                if s4b2 == "goal" and st4b is not None:
                    st4b_res = (st4b, obs4b, p4b)
                    if (cur_obs["x"], cur_obs["y"]) == (15, 34) and p_rel_3a_4b is None:
                        p_rel_3a_4b = p4b[len(cur_p):]
                    break
        if st4b_res is None:
            continue
        st4b, obs4b, p4b = st4b_res
        best_obs, best_path = obs4b, p4b

        # Leg 5: Island 4 (11,35) -> Island 5 (x>=19, y<=12) via Warp 12 (13,32)
        s5, st5, obs5, p5, e5 = _bfs_subgoal(
            emu, S, st4b, obs4b, p4b,
            goal_fn=lambda o: o["x"] >= 19 and o["y"] <= 12,
            heur_fn=lambda o: abs(o["x"] - 13) + abs(o["y"] - 32),
            forbid_fn=lambda o: (o["y"] < 30 and o["x"] < 18) or o["x"] < 10,
            max_exp=80,
            budget_s=10.0,
        )
        total_exp += e5
        print(f"[MOSSDEEP_LEG5 kg={k_green}] {s5} exp={e5} pos=({obs5['x']},{obs5['y']})", flush=True)
        if s5 != "goal" or st5 is None:
            continue
        best_obs, best_path = obs5, p5

        # Leg 6: Island 5 (21,10) -> Defeat Tate & Liza (avoid WarpToEntrance at 21,6!)
        s6, st6, obs6, p6, e6 = _bfs_subgoal(
            emu, S, st5, obs5, p5,
            goal_fn=lambda o: o["badges"] > root["badges"],
            heur_fn=lambda o: abs(o["x"] - 23) + abs(o["y"] - 8),
            forbid_fn=lambda o: (o["x"], o["y"]) == (21, 6) or o["y"] > 15,
            max_exp=150,
            budget_s=45.0,
        )
        total_exp += e6
        print(f"[MOSSDEEP_LEG6 kg={k_green}] {s6} exp={e6} bdg={obs6['badges']} pos=({obs6['x']},{obs6['y']})", flush=True)
        best_obs, best_path = obs6, p6
        if s6 == "badge" or obs6["badges"] > root["badges"]:
            return {
                "cleared": True,
                "path": p6,
                "obs": obs6,
                "expanded": total_exp,
                "seconds": round(time.time() - t0, 1),
                "root": root,
            }

    return fail_ret()


def _solve_hamiltonian(
    cells: set[tuple[int, int]],
    start: tuple[int, int],
    end: tuple[int, int],
) -> list[tuple[int, int]] | None:
    """Warnsdorff-ordered DFS with dead-end degree pruning for cracked-ice sections."""
    n = len(cells)
    nbrs = {
        c: [q for q in ((c[0] + 1, c[1]), (c[0] - 1, c[1]), (c[0], c[1] + 1), (c[0], c[1] - 1)) if q in cells]
        for c in cells
    }
    path = [start]
    vis = {start}

    def dfs(u: tuple[int, int]) -> bool:
        if len(path) == n:
            return u == end
        for v in cells:
            if v in vis or v == end:
                continue
            deg = sum(1 for w in nbrs[v] if w not in vis)
            if deg == 0 or (deg == 1 and u not in nbrs[v]):
                return False
        cands = [w for w in nbrs[u] if w not in vis and (w != end or len(path) == n - 1)]
        cands.sort(key=lambda w: sum(1 for z in nbrs[w] if z not in vis))
        for w in cands:
            vis.add(w)
            path.append(w)
            if dfs(w):
                return True
            path.pop()
            vis.remove(w)
        return False

    return path if dfs(start) else None


def _coords_to_dirs(coords: list[tuple[int, int]]) -> list[str]:
    out: list[str] = []
    for (x0, y0), (x1, y1) in zip(coords, coords[1:]):
        dx, dy = x1 - x0, y1 - y0
        if dx == 1 and dy == 0:
            out.append("right")
        elif dx == -1 and dy == 0:
            out.append("left")
        elif dx == 0 and dy == 1:
            out.append("down")
        elif dx == 0 and dy == -1:
            out.append("up")
    return out


def search_sootopolis_gym(
    emu: EmeraldEmulator,
    S: Searcher,
    root_state: bytes,
    root: dict[str, Any],
    budget_s: float,
) -> dict[str, Any]:
    """Solve all 3 cracked-ice sections of Sootopolis Gym 1F via Warnsdorff Hamiltonian DFS -> Juan -> Badge 8."""
    from utils.mapping.porymap_json_builder import build_json_map_for_llm

    t0 = time.time()
    jm = build_json_map_for_llm("SootopolisCity_Gym_1F", str(ROOT / "pokemon_env" / "porymap"), badge_count=7)
    g = jm["grid"]
    sections = [
        (17, 19, 7, 9, (8, 19), (8, 17)),
        (12, 14, 5, 11, (8, 14), (8, 12)),
        (6, 9, 3, 13, (8, 9), (8, 6)),
    ]
    path: list[str] = ["up"] * 6  # (8,25) -> (8,19)
    for y0, y1, x0, x1, s, e in sections:
        cells = {(x, y) for y in range(y0, y1 + 1) for x in range(x0, x1 + 1) if g[y][x] == "."}
        sol = _solve_hamiltonian(cells, s, e)
        if not sol:
            return {"cleared": False, "path": [], "obs": root, "expanded": 0, "seconds": 0.0, "root": root}
        path.extend(_coords_to_dirs(sol))
        path.extend(["up"] * 3)
    path.append("a")

    emu.load_state(state_bytes=root_state)
    obs = root
    for i, btn in enumerate(path):
        if time.time() - t0 >= budget_s:
            break
        if btn == "a":
            emu.press_buttons(["a"], hold_frames=6, release_frames=28)
            S.settle()
        else:
            S.step_overworld(btn, (obs["x"], obs["y"]))
        obs = S.fast_observe()
        if obs["badges"] > root["badges"]:
            return {
                "cleared": True,
                "path": path[: i + 1],
                "obs": obs,
                "expanded": i + 1,
                "seconds": round(time.time() - t0, 1),
                "root": root,
            }
    return {
        "cleared": obs["badges"] > root["badges"],
        "path": path,
        "obs": obs,
        "expanded": len(path),
        "seconds": round(time.time() - t0, 1),
        "root": root,
    }


def search_stage(emu: EmeraldEmulator, start_path: Path, budget_s: float, max_exp: int) -> dict[str, Any]:
    S = Searcher(emu)
    emu.load_state(str(start_path))
    emu.tick(10)
    S.settle()
    S.root_party = bytes(emu.read_memory(ADDRESSES["gPlayerParty"], 600))
    root_state = emu.save_state()
    root = S.fast_observe()
    S.win_badges = root["badges"]
    root_u = root["loc"].upper()
    if "MOSSDEEP" in root_u:
        return search_mossdeep_gym(emu, S, root_state, root, budget_s)
    if "SOOTOPOLIS" in root_u and root_u.endswith("1F"):
        return search_sootopolis_gym(emu, S, root_state, root, budget_s)
    is_ice_gym = ("SOOTOPOLIS" in root_u and root_u.endswith("1F")) or root["thin_ice"] > 0 or root["cracked_ice"] > 0
    is_league = "EVER GRANDE" in root_u
    best_safe_y = root["y"]
    seen = {root["key"]}
    seen_layouts = {(root["loc"], root["grid_crc"], root["puzzle_crc"])}
    seen_sectors = {(root["loc"], root["x"] // 3, root["y"] // 3)}
    seen_macro_sectors = {(root["loc"], root["x"] // 5, root["y"] // 5)}
    rv = frozenset([root["loc"]])
    best_league_prog = (len(rv), root["n_tr"])
    heap: list[tuple[float, int, int, bytes, list[str], dict[str, Any], frozenset]] = []
    ctr = 0
    s0 = score_of(root, 0, root, rv, False, False, is_ice_gym, is_league, False)
    heapq.heappush(heap, (-s0, 0, ctr, root_state, [], root, rv))
    best = (s0, [], root)
    t0 = time.time()
    expanded = 0
    while heap and expanded < max_exp and time.time() - t0 < budget_s:
        _, depth, _, state, path, obs, vmaps = heapq.heappop(heap)
        expanded += 1
        near_interest = any(
            (obs["x"] + dx, obs["y"] + dy) in obs["npc_xy"] or obs["adj"][b][1] != "NORMAL"
            for b, (dx, dy) in DIRS
        )
        loc_u = obs["loc"].upper()
        tries: list[str] = []
        for b, (dx, dy) in DIRS:
            blocked, bname = obs["adj"][b]
            if is_ice_gym and "CRACKED_ICE" in bname:
                continue
            nx, ny = obs["x"] + dx, obs["y"] + dy
            if (
                blocked
                and bname == "NORMAL"
                and (nx, ny) not in obs["npc_xy"]
                and (nx, ny) not in obs["warp_xy"]
                and (nx, ny) not in obs["coord_xy"]
                and not any((nx + ox, ny + oy) in obs["warp_xy"] for _, (ox, oy) in DIRS)
                and "FORTREE" not in loc_u
            ):
                continue
            tries.append(b)
        if near_interest and path and path[-1] != "a":
            tries.append("a")
        for btn in tries:
            if time.time() - t0 >= budget_s:
                break
            emu.load_state(state_bytes=state)
            S.step_overworld(btn, (obs["x"], obs["y"]))
            if emu.memory_reader.is_in_battle():
                continue
            child = S.fast_observe()
            if child["badges"] > root["badges"] or child["champ"]:
                return {
                    "cleared": True,
                    "path": path + [btn],
                    "obs": child,
                    "expanded": expanded,
                    "seconds": round(time.time() - t0, 1),
                    "root": root,
                }
            if not is_interior(child["loc"]):
                continue
            if is_ice_gym and child["loc"].upper().endswith("B1F"):
                continue
            if btn != "a" and child["key"] == obs["key"]:
                # bumped into something -> try interacting (talk/read/battle/door trigger) while facing it
                emu.press_buttons(["a"], hold_frames=6, release_frames=10)
                S.settle()
                if emu.memory_reader.is_in_battle():
                    continue
                child = S.fast_observe()
                if child["badges"] > root["badges"] or child["champ"]:
                    return {
                        "cleared": True,
                        "path": path + [btn, "a"],
                        "obs": child,
                        "expanded": expanded,
                        "seconds": round(time.time() - t0, 1),
                        "root": root,
                    }
                if not is_interior(child["loc"]) or child["key"] == obs["key"]:
                    continue
                if is_ice_gym and child["loc"].upper().endswith("B1F"):
                    continue
                npath = path + [btn, "a"]
            else:
                npath = path + [btn]
            if child["key"] in seen:
                continue
            seen.add(child["key"])
            lay = (child["loc"], child["grid_crc"], child["puzzle_crc"])
            sec = (child["loc"], child["x"] // 3, child["y"] // 3)
            macro_sec = (child["loc"], child["x"] // 5, child["y"] // 5)
            is_jump = abs(child["x"] - obs["x"]) + abs(child["y"] - obs["y"]) >= 4 or child["loc"] != obs["loc"]
            nj = is_jump and (macro_sec not in seen_macro_sectors)
            nl, ns = lay not in seen_layouts, sec not in seen_sectors
            seen_layouts.add(lay)
            seen_sectors.add(sec)
            seen_macro_sectors.add(macro_sec)
            cv = vmaps | {child["loc"]}
            sc = score_of(child, len(npath), root, cv, nl, ns, is_ice_gym, is_league, nj)
            if sc > best[0]:
                best = (sc, npath, child)
            if is_league:
                prog = (len(cv), child["n_tr"])
                if prog > best_league_prog:
                    best_league_prog = prog
                    heap = [h for h in heap if (len(h[6]), h[5]["n_tr"]) >= best_league_prog]
                    heapq.heapify(heap)
            if is_ice_gym and not child["on_ice"] and child["x"] == 8 and child["y"] < best_safe_y - 3:
                best_safe_y = child["y"]
                heap = [h for h in heap if h[5]["y"] <= best_safe_y + 1]
                heapq.heapify(heap)
            ctr += 1
            heapq.heappush(heap, (-sc, len(npath), ctr, emu.save_state(), npath, child, cv))
        if len(heap) > 2500:
            heap = heapq.nsmallest(1800, heap)
            heapq.heapify(heap)
    return {
        "cleared": False,
        "path": best[1],
        "obs": best[2],
        "expanded": expanded,
        "seconds": round(time.time() - t0, 1),
        "root": root,
    }


def replay_and_record(emu: EmeraldEmulator, start_path: Path, path: list[str], stage: str, cleared: bool) -> list[dict[str, Any]]:
    S = Searcher(emu)
    emu.load_state(str(start_path))
    emu.tick(10)
    S.settle()
    S.root_party = bytes(emu.read_memory(ADDRESSES["gPlayerParty"], 600))
    S.win_badges = S.fast_observe()["badges"]
    samples: list[dict[str, Any]] = []
    checkpoints: list[tuple[bytes, str, int, int, str, int, str]] = []
    path_coords: set[tuple[str, int, int]] = set()
    prev_ch = "n"
    hist = ["n", "n", "n"]
    tile_visits: dict[tuple[int, int], int] = {}
    last_loc: str | None = None
    last_xy: tuple[int, int] | None = None
    for btn in path:
        if not emu.memory_reader.is_in_battle() and not S.field_locked():
            st = S.fresh_state()
            loc = str(st["player"]["location"])
            px, py = int(st["player"]["position"]["x"]), int(st["player"]["position"]["y"])
            if last_loc is not None and (loc != last_loc or abs(px - last_xy[0]) + abs(py - last_xy[1]) >= 4):
                prev_ch = "n"
                hist = ["n", "n", "n"]
                tile_visits.clear()
            vc = min(3, tile_visits.get((px, py), 0))
            h3 = "".join(hist)
            samples.append(
                {
                    "stage": stage,
                    "cleared": cleared,
                    "prompt": indoor_prompt(st, prev=prev_ch, vc=vc, h3=h3),
                    "action": BUTTONS.index(btn),
                }
            )
            if cleared:
                path_coords.add((loc, px, py))
                checkpoints.append((emu.save_state(), loc, px, py, prev_ch, vc, h3))
            tile_visits[(px, py)] = min(3, vc + 1)
            ch = btn[0]
            prev_ch = ch
            hist = (hist + [ch])[-3:]
            last_loc = loc
            last_xy = (px, py)
        if btn == "a":
            emu.press_buttons(["a"], hold_frames=6, release_frames=28)
            S.settle()
        else:
            S.step_overworld(btn)
        if emu.memory_reader.is_in_battle() or S.reached_goal():
            if cleared and emu.memory_reader.is_in_battle() and not S.reached_goal():
                print(f"[REPLAY_WARN] {stage} broke in battle at step={len(samples)}/{len(path)}", flush=True)
            break
    if cleared:
        for st_bytes, loc, x, y, _pch, _vc, h3 in checkpoints:
            for d, (dx, dy) in DIRS:
                nx, ny = x + dx, y + dy
                if (loc, nx, ny) in path_coords:
                    continue
                emu.load_state(state_bytes=st_bytes)
                if S.mr.is_in_battle() or S.field_locked():
                    continue
                S.step_overworld(d, (x, y))
                if S.mr.is_in_battle() or S.field_locked() or str(S.mr.read_location()) != loc:
                    continue
                cx, cy = S.mr.read_coordinates()
                if (int(cx), int(cy)) != (nx, ny):
                    continue
                if S.fast_observe()["on_ice"]:
                    continue
                ch_d = d[0]
                side_h3 = (h3 + ch_d)[-3:]
                side_prompt = indoor_prompt(S.fresh_state(), prev=ch_d, vc=0, h3=side_h3)
                S.step_overworld(OPP[d], (nx, ny))
                if S.mr.is_in_battle() or S.field_locked() or str(S.mr.read_location()) != loc:
                    continue
                rx, ry = S.mr.read_coordinates()
                if (int(rx), int(ry)) == (x, y):
                    samples.append(
                        {
                            "stage": stage,
                            "cleared": True,
                            "funnel": True,
                            "prompt": side_prompt,
                            "action": BUTTONS.index(OPP[d]),
                        }
                    )
    return samples


def main() -> int:
    budget_s = float(sys.argv[1]) if len(sys.argv) > 1 else 90.0
    max_exp = int(sys.argv[2]) if len(sys.argv) > 2 else 1200
    only = set(sys.argv[3].split(",")) if len(sys.argv) > 3 else None
    single_tag = next(iter(only)) if only and len(only) == 1 else None
    out_shard = (OUT_SHARD.parent / f"fly_clear_{single_tag}.jsonl") if single_tag else OUT_SHARD
    out_report = (OUT_REPORT.parent / f"fly_clear_{single_tag}.json") if single_tag else OUT_REPORT

    emu = EmeraldEmulator(str(G.ROM_PATH), headless=True)
    emu.initialize()
    emu.load_state(str(G.SPLITS_DIR / "stage_02_start.state"))
    emu.tick(2)
    slot0 = bytes(emu.memory_reader.read_memory(ADDRESSES["gPlayerParty"], 100))
    sp_info = read_species_info(emu.memory_reader)
    exp_tbl = read_experience_tables(emu.memory_reader)
    door_state, warp_addr = G.build_gym_door_anchor(emu)

    report: dict[str, Any] = {"stages": {}}
    all_samples: list[dict[str, Any]] = []
    for spec in G.STAGE_SPECS:
        name = spec["name"]
        if only and name not in only:
            continue
        s2 = dict(spec)
        party_spec = list(spec["party"])
        if name in ("stage_08", "stage_09") and len(party_spec) >= 2:
            party_spec[0], party_spec[1] = party_spec[1], party_spec[0]
        s2["party"] = [(sp, nick, 95, moves) for sp, nick, _, moves in party_spec]
        s2["out"] = TMP_DIR / f"clear_start_{name}.state"
        if name in INTERIOR_ENTRY:
            bank, num = INTERIOR_ENTRY[name]
            s2.update(
                {
                    "bank": bank,
                    "num": num,
                    "warp_id": 0,
                    "post_step": None,
                    "post_steps": [],
                    "expected_loc": "",
                }
            )
        G.configure_and_save_stage(emu, door_state, warp_addr, slot0, sp_info, exp_tbl, s2)
        start = s2["out"]
        res = search_stage(emu, start, budget_s, max_exp)
        samples = replay_and_record(emu, start, res["path"], name, res["cleared"])
        all_samples.extend(samples)
        report["stages"][name] = {
            "cleared": res["cleared"],
            "expanded": res["expanded"],
            "seconds": res["seconds"],
            "path_len": len(res["path"]),
            "samples": len(samples),
            "end_loc": res["obs"]["loc"],
            "end_pos": [res["obs"]["x"], res["obs"]["y"]],
            "badges_start": res["root"]["badges"],
            "badges_end": res["obs"]["badges"],
            "trainers_defeated_delta": res["obs"]["n_tr"] - res["root"]["n_tr"],
        }
        print(f"[COLLECT] {name}: {json.dumps(report['stages'][name])}", flush=True)

    uniq: dict[tuple[str, str], dict[str, Any]] = {}
    for s in all_samples:
        key = (s["stage"], s["prompt"])
        if key not in uniq or (s["cleared"] and not uniq[key]["cleared"]):
            uniq[key] = s
    out_shard.parent.mkdir(parents=True, exist_ok=True)
    with out_shard.open("w", encoding="utf-8") as f:
        for s in uniq.values():
            f.write(json.dumps(s, ensure_ascii=False) + "\n")
    report["total_samples"] = len(uniq)
    report["stages_cleared"] = sum(1 for v in report["stages"].values() if v["cleared"])
    report["cleared_rows"] = sum(1 for v in uniq.values() if v.get("cleared"))
    out_report.write_text(json.dumps(report, indent=2), encoding="utf-8")
    emu.stop()
    print(f"COLLECT_DONE samples={len(uniq)} cleared={report['stages_cleared']}/{len(report['stages'])}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
