"""Stdlib-only selftest for the minecraft_like environment adapter.

    python -m minecraft_like_env.selftest

Starts a fake in-process HTTP server (no sandbox-runtime required) and checks the
client/env call shapes. For a live smoke test against the real dev server use
``python -m minecraft_like_env.selftest --live http://127.0.0.1:8787``.
"""

from __future__ import annotations

import json
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from .client import MinecraftLikeEnv, SandboxRuntimeClient, SandboxRuntimeError


class _FakeState:
    def __init__(self) -> None:
        self.calls: list[tuple[str, dict]] = []
        self.fail_next = False


class _Handler(BaseHTTPRequestHandler):
    state: _FakeState

    def log_message(self, *args):  # noqa: D401 - silence test server logging
        return

    def do_POST(self):  # noqa: N802 - http.server API
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length).decode("utf-8") or "{}")
        cmd = self.path.rsplit("/", 1)[-1]
        self.state.calls.append((cmd, body))
        if self.state.fail_next:
            self.state.fail_next = False
            self.send_response(400)
            self.end_headers()
            self.wfile.write(json.dumps({"error": "boom"}).encode())
            return
        if cmd == "world_new":
            result = {"tick": 0, "profile": "minecraft_like"}
        elif cmd == "game_snapshot":
            result = {"profile": "minecraft_like", "tick": 0, "inventory": [], "visible_blocks": []}
        elif cmd == "game_action":
            result = {"ok": True, "events": [{"seq": 1, "event": {"type": "player_moved"}}], "observation": {"tick": 0}}
        elif cmd == "sim_step":
            result = {"game": {"profile": "minecraft_like", "tick": body.get("ticks", 0)}}
        elif cmd == "game_oracle_snapshot":
            result = {"milestones": {"score_pct": 100.0}}
        elif cmd == "rt_revs":
            result = {"tick": 0}
        else:
            result = {"ok": True}
        payload = json.dumps(result).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


class AdapterSelftest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.state = _FakeState()
        handler = type("_BoundHandler", (_Handler,), {"state": cls.state})
        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()
        cls.url = f"http://127.0.0.1:{cls.server.server_address[1]}"

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self):
        self.state.calls.clear()
        self.state.fail_next = False

    def test_reset_sends_world_new_with_minecraft_like_profile(self):
        env = MinecraftLikeEnv(SandboxRuntimeClient(self.url), seed=20261222, size=64)
        obs = env.reset()
        self.assertEqual(obs["profile"], "minecraft_like")
        world_calls = [body for cmd, body in self.state.calls if cmd == "world_new"]
        self.assertEqual(len(world_calls), 1)
        body = world_calls[0]
        self.assertEqual(body["profile"], "minecraft_like")
        self.assertEqual(body["seed"], 20261222)
        self.assertEqual(body["size"], 64)
        self.assertEqual(self.state.calls[-1][0], "game_snapshot", "reset returns the observation")

    def test_act_and_step_and_oracle(self):
        env = MinecraftLikeEnv(SandboxRuntimeClient(self.url))
        obs, events = env.act({"type": "mine_command"})
        self.assertEqual(self.state.calls[-1][0], "game_action")
        self.assertEqual(self.state.calls[-1][1], {"type": "mine_command"})
        self.assertEqual(obs["tick"], 0)
        self.assertEqual(events[0]["seq"], 1)

        env.step(450)
        sim_calls = [b["ticks"] for c, b in self.state.calls if c == "sim_step"]
        self.assertEqual(sim_calls, [200, 200, 50], "step() must chunk at the server's 200-tick clamp")
        self.assertEqual(env.milestone_score(), 100.0)

    def test_http_error_becomes_sandbox_runtime_error(self):
        client = SandboxRuntimeClient(self.url)
        self.state.fail_next = True
        with self.assertRaises(SandboxRuntimeError) as ctx:
            client.invoke("game_snapshot", {})
        self.assertIn("boom", str(ctx.exception))

    def test_health_and_unreachable(self):
        self.assertTrue(SandboxRuntimeClient(self.url).health())
        unreachable = SandboxRuntimeClient("http://127.0.0.1:9", timeout=0.5)
        self.assertFalse(unreachable.health())

    def test_agent_observation_has_no_oracle_fields(self):
        env = MinecraftLikeEnv(SandboxRuntimeClient(self.url))
        obs = env.reset()
        for field in ("milestones", "events", "state_hash"):
            self.assertNotIn(field, obs)


def live(url: str) -> int:
    """Live smoke test against the real sandbox-runtime dev server."""
    env = MinecraftLikeEnv(SandboxRuntimeClient(url))
    obs = env.reset(seed=20261222, size=64)
    assert obs["profile"] == "minecraft_like", obs
    assert "milestones" not in obs
    oracle = env.oracle()
    print(json.dumps({
        "url": url,
        "profile": obs["profile"],
        "tick": obs["tick"],
        "view_radius": obs.get("view_radius"),
        "milestones_reached": oracle["milestones"]["reached_count"],
        "score_pct": oracle["milestones"]["score_pct"],
        "official_score": None,
    }, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    if len(sys.argv) >= 3 and sys.argv[1] == "--live":
        raise SystemExit(live(sys.argv[2]))
    unittest.main(verbosity=2)
