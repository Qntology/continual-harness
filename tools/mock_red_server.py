#!/usr/bin/env python3
"""Minimal mock Pokemon Red server for smoke-testing the Rust Red harness loop.

The real Red benchmark needs a ROM (`PokemonRed-GBC/pokered.gbc`) which is not
present.  This mock speaks the same HTTP surface that `RedPilot` / `run_red_splits`
consume (GET /health, GET /state, GET /milestones, POST /mcp/get_map_data,
POST /action, GET /queue_status, POST /load_state, POST /debug/reset_milestones)
so the state-only loop can be exercised end-to-end without an emulator.

The mock moves the player on direction buttons and completes the split's
`required` milestones one at a time every `actions_per_milestone` actions.

Usage:
    python tools/mock_red_server.py --port 8011
    pokemon-red-rust/target/release/raon-pokepilot.exe red-splits \
        --url http://127.0.0.1:8011 --repo . --stage 00_init
"""

from __future__ import annotations

import argparse
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
MANIFEST = REPO / "PokemonRed-GBC" / "splits" / "red_splits.json"

GRID = [
    "#########",
    "#.......#",
    "#.......#",
    "#.......#",
    "#...I...#",
    "#.......#",
    "#.......#",
    "#.......#",
    "#########",
]

DIRS = {"UP": (0, -1), "DOWN": (0, 1), "LEFT": (-1, 0), "RIGHT": (1, 0)}


class MockState:
    def __init__(self, splits: list[dict], actions_per_milestone: int = 2):
        self.splits = {s["name"]: s for s in splits}
        self.actions_per_milestone = actions_per_milestone
        self.lock = threading.Lock()
        self.reset("00_init")

    def reset(self, split_name: str) -> None:
        split = self.splits.get(split_name, next(iter(self.splits.values())))
        self.split_name = split.get("name", "00_init")
        self.required = list(split.get("required", []))
        self.completed: list[str] = ["GAME_RUNNING"] if "GAME_RUNNING" in self.required else []
        self.actions = 0
        self.grid = [list(row) for row in GRID]
        self.player = self._find_player()
        self.badges: list[str] = []
        self.last_buttons: list[str] = []

    def _find_player(self) -> tuple[int, int]:
        for y, row in enumerate(self.grid):
            for x, ch in enumerate(row):
                if ch == "I":
                    return x, y
        return 4, 4

    def _walkable(self, x: int, y: int) -> bool:
        if y < 0 or y >= len(self.grid) or x < 0 or x >= len(self.grid[0]):
            return False
        return self.grid[y][x] not in "#tGW!CBU^P=T"

    def apply_action(self, buttons: list[str]) -> None:
        self.last_buttons = [str(b).upper() for b in buttons]
        for b in self.last_buttons:
            if b in DIRS:
                dx, dy = DIRS[b]
                nx, ny = self.player[0] + dx, self.player[1] + dy
                if self._walkable(nx, ny):
                    self.grid[self.player[1]][self.player[0]] = "."
                    self.player = (nx, ny)
                    self.grid[ny][nx] = "I"
            self.actions += 1
            # Simulate the server's milestone tracker observing progress.
            if self.actions % self.actions_per_milestone == 0:
                for name in self.required:
                    if name not in self.completed:
                        self.completed.append(name)
                        break

    def state_json(self) -> dict:
        return {
            "visual": {"resolution": [160, 144], "screenshot_base64": ""},
            "player": {
                "position": {"x": self.player[0], "y": self.player[1]},
                "location": "PalletTown",
                "facing": "down",
                "name": "RED",
                "party": [
                    {
                        "species_name": "CHARMANDER",
                        "level": 5,
                        "current_hp": 18,
                        "max_hp": 18,
                        "moves": ["SCRATCH", "GROWL"],
                        "move_pp": [35, 40],
                    }
                ],
            },
            "game": {
                "money": 3000,
                "is_in_battle": False,
                "badges": self.badges,
                "dialog_text": "",
                "dialogue_detected": {"has_dialogue": False, "confidence": 0.0},
                "battle_info": None,
                "progress_context": {
                    "is_champion": False,
                    "badge_names": self.badges,
                },
            },
            "map": {},
        }

    def milestones_json(self) -> dict:
        entries = [
            {"id": i + 1, "name": n, "completed": n in self.completed}
            for i, n in enumerate(self.required)
        ]
        return {
            "milestones": entries,
            "completed": len(self.completed),
            "total": len(self.required),
        }

    def map_json(self) -> dict:
        return {
            "success": True,
            "location": "PalletTown",
            "player": {"x": self.player[0], "y": self.player[1]},
            "grid": ["".join(r) for r in self.grid],
            "dimensions": {"width": len(self.grid[0]), "height": len(self.grid)},
            "warps": [],
            "objects": [],
        }


def make_handler(state: MockState):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):  # noqa: D401 - silence request spam
            return

        def _send(self, body: dict, code: int = 200) -> None:
            raw = json.dumps(body).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def _read_json(self) -> dict:
            try:
                n = int(self.headers.get("Content-Length", "0") or 0)
                if n <= 0:
                    return {}
                return json.loads(self.rfile.read(n).decode("utf-8"))
            except Exception:  # noqa: BLE001
                return {}

        def do_GET(self):  # noqa: N802
            with state.lock:
                if self.path.startswith("/health"):
                    self._send({"status": "ok", "mock": True})
                elif self.path.startswith("/state"):
                    self._send(state.state_json())
                elif self.path.startswith("/milestones"):
                    self._send(state.milestones_json())
                elif self.path.startswith("/queue_status"):
                    self._send(
                        {
                            "queue_empty": True,
                            "queue_length": 0,
                            "action_frames_remaining": 0,
                            "release_frames_remaining": 0,
                        }
                    )
                else:
                    self._send({"error": "not found"}, 404)

        def do_POST(self):  # noqa: N802
            body = self._read_json()
            with state.lock:
                if self.path.startswith("/mcp/get_map_data"):
                    self._send(state.map_json())
                elif self.path.startswith("/action"):
                    state.apply_action(body.get("buttons", []))
                    self._send({"success": True, "buttons_queued": body.get("buttons", [])})
                elif self.path.startswith("/load_state"):
                    path = str(body.get("filepath", ""))
                    name = Path(path).name.replace(".state", "") or "00_init"
                    state.reset(name)
                    self._send({"success": True, "loaded": path})
                elif self.path.startswith("/debug/reset_milestones"):
                    state.completed = (
                        ["GAME_RUNNING"] if "GAME_RUNNING" in state.required else []
                    )
                    state.actions = 0
                    self._send({"success": True})
                elif self.path.startswith("/mcp/press_buttons"):
                    state.apply_action(body.get("buttons", []))
                    self._send({"success": True})
                else:
                    self._send({"error": "not found"}, 404)

    return Handler


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--port", type=int, default=8011)
    ap.add_argument("--actions-per-milestone", type=int, default=2)
    args = ap.parse_args()

    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    state = MockState(manifest.get("splits", []), actions_per_milestone=args.actions_per_milestone)
    server = ThreadingHTTPServer(("127.0.0.1", args.port), make_handler(state))
    print(f"[mock-red] listening on http://127.0.0.1:{args.port} (no ROM needed)", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
