"""Development-only headless fast player for authentic stage progression.

Loads a genuine emulator save-state and executes real button inputs at emulator
speed (no HTTP, no per-action sleep). RAM is read for logging/verification only;
this tool never writes RAM, injects warps, or alters story flags.

It is for development evidence and checkpoint generation only. Final validation
must still use the clean 50x harness without this tool.
"""
from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from pokemon_env.emulator import EmeraldEmulator  # noqa: E402

ROM_PATH = ROOT / "Emerald-GBAdvance" / "rom.gba"


def ram_snapshot(emu: EmeraldEmulator) -> dict[str, Any]:
    mr = emu.memory_reader
    try:
        loc = str(mr.read_location())
    except Exception:
        loc = ""
    try:
        x, y = mr.read_coordinates()
        pos = {"x": int(x), "y": int(y)}
    except Exception:
        pos = {}
    try:
        in_battle = bool(mr.is_in_battle())
    except Exception:
        in_battle = False
    try:
        party = []
        for p in mr.read_party_pokemon():
            party.append(
                {
                    "species": getattr(p, "species_name", None) or getattr(p, "species", None),
                    "level": getattr(p, "level", None),
                    "hp": getattr(p, "current_hp", None),
                    "max_hp": getattr(p, "max_hp", None),
                    "pp": list(getattr(p, "move_pp", []) or []),
                }
            )
    except Exception:
        party = []
    try:
        badges = len(mr.read_badges() or [])
    except Exception:
        badges = 0
    try:
        field_locked = bool(mr._read_u8(0x03000F2C) != 0)
    except Exception:
        field_locked = False
    try:
        littleroot_intro = int(mr.read_game_var(0x4092))
        littleroot_town = int(mr.read_game_var(0x4050))
    except Exception:
        littleroot_intro = 0
        littleroot_town = 0
    return {
        "location": loc,
        "position": pos,
        "in_battle": in_battle,
        "field_locked": field_locked,
        "badges": badges,
        "party": party,
        "littleroot_intro_state": littleroot_intro,
        "littleroot_town_state": littleroot_town,
        "clock_set": littleroot_intro >= 6,
    }


def advance_battle(emu: EmeraldEmulator, max_presses: int = 400) -> bool:
    """Resolve a battle using normal inputs only. Returns True when battle ends."""
    for i in range(max_presses):
        if not emu.memory_reader.is_in_battle():
            return True
        # A on FIGHT then A on the first move is the safest default. Avoid
        # directional menu moves that can open BAG/POKEMON by accident.
        seq = ["b", "a"] if i and i % 64 == 0 else ["a"]
        for btn in seq:
            emu.press_buttons([btn], hold_frames=2, release_frames=3)
    return not emu.memory_reader.is_in_battle()


def advance_script(emu: EmeraldEmulator, max_presses: int = 240) -> None:
    """Advance dialogs/script locks with normal A presses; stop when unlocked."""
    for _ in range(max_presses):
        if emu.memory_reader.is_in_battle():
            advance_battle(emu)
            continue
        try:
            if emu.memory_reader._read_u8(0x03000F2C) == 0:
                return
        except Exception:
            return
        emu.press_buttons(["a"], hold_frames=2, release_frames=4)
    emu.tick(10)


def step_button(
    emu: EmeraldEmulator,
    button: str,
    hold: int,
    release: int,
    settle_frames: int,
) -> None:
    """Execute one logical input, compensating for Emerald's turn-in-place step.

    A direction pressed while facing another direction first rotates the player
    without moving. Press once more when the tile did not change so a scripted
    path means one logical tile per direction button.
    """
    before = ram_snapshot(emu)
    emu.press_buttons([button], hold_frames=hold, release_frames=release)
    if settle_frames:
        emu.tick(settle_frames)
    if button not in {"up", "down", "left", "right"}:
        return
    after = ram_snapshot(emu)
    turned_only = (
        not after["in_battle"]
        and not after["field_locked"]
        and after["location"] == before["location"]
        and after["position"] == before["position"]
    )
    if turned_only:
        emu.press_buttons([button], hold_frames=hold, release_frames=release)
        if settle_frames:
            emu.tick(settle_frames)
    # Warp arrivals need a short settle before the next input; otherwise the
    # first button on the new map can be swallowed by the fade/script lock.
    try:
        if str(emu.memory_reader.read_location()) != before["location"]:
            emu.tick(120)
    except Exception:
        pass


def current_map(emu: EmeraldEmulator) -> tuple[list[list[list[int]]], int, int, str, bool]:
    emu._cached_state_time = 0.0
    emu._cached_state = None
    st = emu.get_comprehensive_state()
    map_state = st.get("map") or {}
    raw = (map_state.get("porymap") or {}).get("raw_tiles") or []
    is_window = False
    if not raw:
        # Direct emulator states expose a player-centered metatile window
        # instead of the server's full Porymap raw_tiles grid.
        raw = [
            [
                [int(cell.get("id", 0)), 0, 0 if cell.get("passable") else 1, int(cell.get("elevation", 0))]
                for cell in row
            ]
            for row in (map_state.get("metatile_info") or [])
        ]
        is_window = True
    pos = (st.get("player") or {}).get("position") or {}
    return raw, int(pos.get("x", 0)), int(pos.get("y", 0)), str((st.get("player") or {}).get("location", "")), is_window


def bfs_directions(raw: list[list[list[int]]], start: tuple[int, int], goal: tuple[int, int]) -> list[str]:
    from collections import deque

    h = len(raw)
    w = len(raw[0]) if h else 0

    def passable(x: int, y: int) -> bool:
        return 0 <= x < w and 0 <= y < h and raw[y][x][2] == 0

    if not passable(*goal):
        neighbors = [
            (goal[0] + dx, goal[1] + dy)
            for dx, dy in ((0, -1), (1, 0), (-1, 0), (0, 1))
            if passable(goal[0] + dx, goal[1] + dy)
        ]
        if not neighbors:
            return []
        goal = min(neighbors, key=lambda p: abs(p[0] - start[0]) + abs(p[1] - start[1]))
    if start == goal:
        return []
    q = deque([start])
    prev: dict[tuple[int, int], tuple[int, int] | None] = {start: None}
    while q:
        cur = q.popleft()
        if cur == goal:
            break
        x, y = cur
        for dx, dy in ((0, -1), (-1, 0), (1, 0), (0, 1)):
            nxt = (x + dx, y + dy)
            if passable(*nxt) and nxt not in prev:
                prev[nxt] = cur
                q.append(nxt)
    if goal not in prev:
        return []
    path = []
    cur: tuple[int, int] | None = goal
    while cur is not None:
        path.append(cur)
        cur = prev[cur]
    path.reverse()
    out = []
    for (x0, y0), (x1, y1) in zip(path, path[1:]):
        out.append({(0, -1): "UP", (0, 1): "DOWN", (-1, 0): "LEFT", (1, 0): "RIGHT"}[(x1 - x0, y1 - y0)])
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--state", required=True, help="Genuine .state to load")
    ap.add_argument("--buttons", default="", help="Comma-separated buttons: UP,DOWN,LEFT,RIGHT,A,B,START")
    ap.add_argument("--goto", default="", help="Optional map-local goal as x,y; BFS over raw collision tiles")
    ap.add_argument("--goto-max-steps", type=int, default=200)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--name", default="fast")
    ap.add_argument("--hold", type=int, default=4)
    ap.add_argument("--release", type=int, default=12)
    ap.add_argument("--settle-frames", type=int, default=2)
    ap.add_argument("--auto", action="store_true", help="Auto-advance battles and script locks")
    ap.add_argument("--save-state", default="", help="Optional output .state path")
    ap.add_argument("--screenshot", action="store_true")
    args = ap.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    log_path = out_dir / f"{args.name}_actions.jsonl"

    emu = EmeraldEmulator(str(ROM_PATH), headless=True)
    emu.initialize()
    emu.load_state(str(args.state))
    emu.tick(2)

    buttons = [b.strip().upper() for b in args.buttons.split(",") if b.strip()]
    start = time.time()
    with log_path.open("a", encoding="utf-8") as log:
        if args.goto:
            gx, gy = (int(v) for v in args.goto.split(",", 1))
            blocked_streak = 0
            for gidx in range(args.goto_max_steps):
                raw, x, y, loc, is_window = current_map(emu)
                if (x, y) == (gx, gy):
                    break
                if is_window and raw:
                    cx = len(raw[0]) // 2
                    cy = len(raw) // 2
                    start_local = (cx, cy)
                    goal_local = (gx - x + cx, gy - y + cy)
                else:
                    start_local = (x, y)
                    goal_local = (gx, gy)
                directions = bfs_directions(raw, start_local, goal_local)
                if not directions:
                    print(json.dumps({"goto": "no_path", "from": [x, y], "goal": [gx, gy], "location": loc}), flush=True)
                    break
                button = directions[0]
                if args.auto:
                    emu.tick(4)
                    if emu.memory_reader.is_in_battle():
                        advance_battle(emu)
                    else:
                        try:
                            if emu.memory_reader._read_u8(0x03000F2C) != 0:
                                advance_script(emu)
                        except Exception:
                            pass
                before = ram_snapshot(emu)
                step_button(
                    emu,
                    button.lower(),
                    hold=args.hold,
                    release=args.release,
                    settle_frames=args.settle_frames,
                )
                if args.auto:
                    emu.tick(4)
                    if emu.memory_reader.is_in_battle():
                        advance_battle(emu)
                    else:
                        try:
                            if emu.memory_reader._read_u8(0x03000F2C) != 0:
                                advance_script(emu)
                        except Exception:
                            pass
                after = ram_snapshot(emu)
                rec = {"i": f"goto_{gidx}", "button": button, "before": before, "after": after}
                log.write(json.dumps(rec, ensure_ascii=False, default=str) + "\n")
                log.flush()
                print(
                    json.dumps(
                        {
                            "i": f"goto_{gidx}",
                            "button": button,
                            "loc": after["location"],
                            "pos": after["position"],
                            "battle": after["in_battle"],
                            "badges": after["badges"],
                            "party": [(p["species"], p["level"], p["hp"]) for p in after["party"]],
                        },
                        ensure_ascii=False,
                    ),
                    flush=True,
                )
                if after["location"] == before["location"] and after["position"] == before["position"]:
                    blocked_streak += 1
                else:
                    blocked_streak = 0
                if blocked_streak >= 2:
                    print(json.dumps({"goto": "blocked", "at": after["position"], "goal": [gx, gy]}), flush=True)
                    break
        for idx, button in enumerate(buttons):
            if args.auto:
                if emu.memory_reader.is_in_battle():
                    advance_battle(emu)
                else:
                    try:
                        if emu.memory_reader._read_u8(0x03000F2C) != 0:
                            advance_script(emu)
                    except Exception:
                        pass
            before = ram_snapshot(emu)
            step_button(
                emu,
                button.lower(),
                hold=args.hold,
                release=args.release,
                settle_frames=args.settle_frames,
            )
            if args.auto:
                emu.tick(4)
                if emu.memory_reader.is_in_battle():
                    advance_battle(emu)
                else:
                    try:
                        if emu.memory_reader._read_u8(0x03000F2C) != 0:
                            advance_script(emu)
                    except Exception:
                        pass
            after = ram_snapshot(emu)
            rec = {"i": idx, "button": button, "before": before, "after": after}
            log.write(json.dumps(rec, ensure_ascii=False, default=str) + "\n")
            log.flush()
            print(
                json.dumps(
                    {
                        "i": idx,
                        "button": button,
                        "loc": after["location"],
                        "pos": after["position"],
                        "battle": after["in_battle"],
                        "badges": after["badges"],
                        "party": [(p["species"], p["level"], p["hp"]) for p in after["party"]],
                    },
                    ensure_ascii=False,
                ),
                flush=True,
            )

    if args.screenshot:
        img = emu.get_screenshot()
        if img is not None:
            img.save(out_dir / f"{args.name}_final.png")
    if args.save_state:
        emu.save_state(str(args.save_state))
    final = ram_snapshot(emu)
    print(
        json.dumps({"done": True, "seconds": round(time.time() - start, 3), "final": final}, ensure_ascii=False, default=str),
        flush=True,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())