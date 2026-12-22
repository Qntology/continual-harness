"""HTTP client + environment adapter for the louis-vision sandbox-runtime
``minecraft_like`` Sim profile.

The sandbox-runtime dev server (``crates/sandbox-runtime/examples/serve.rs``)
exposes ``POST /invoke/<cmd>`` with a JSON body on http://127.0.0.1:<port>.
Start it from the louis-vision checkout::

    cd apps/vision
    cargo run --offline -p sandbox-runtime --example serve -- 8787

This adapter is a thin transport layer only: the agent path reads
``observation()`` (the agent-visible GameObservation) and ``act()``; the scoring
harness reads ``oracle()`` (GameOracleSnapshot). It never inspects the oracle for
the agent. Local simulator result only — not an official CUA-bench Game score.
"""

from __future__ import annotations

import json
import urllib.error
import urllib.request
from typing import Any

DEFAULT_SEED = 20261222
DEFAULT_SIZE = 64
DEFAULT_URL = "http://127.0.0.1:8787"


class SandboxRuntimeError(RuntimeError):
    """An ``/invoke/<cmd>`` call returned a non-2xx response or an invalid body."""


class SandboxRuntimeClient:
    """Minimal stdlib HTTP client for the sandbox-runtime dev server."""

    def __init__(self, base_url: str = DEFAULT_URL, timeout: float = 60.0) -> None:
        self.base_url = str(base_url).rstrip("/")
        self.timeout = float(timeout)

    def invoke(self, cmd: str, args: dict[str, Any] | None = None) -> Any:
        payload = json.dumps(args or {}, ensure_ascii=False).encode("utf-8")
        request = urllib.request.Request(
            f"{self.base_url}/invoke/{cmd}",
            data=payload,
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        try:
            with urllib.request.urlopen(request, timeout=self.timeout) as response:
                body = response.read().decode("utf-8")
        except urllib.error.HTTPError as exc:
            detail = exc.read().decode("utf-8", "replace")
            try:
                message = json.loads(detail).get("error", detail)
            except (ValueError, AttributeError):
                message = detail
            raise SandboxRuntimeError(f"{cmd}: {message}") from None
        except urllib.error.URLError as exc:
            raise SandboxRuntimeError(f"{cmd}: cannot reach {self.base_url}: {exc.reason}") from None
        try:
            return json.loads(body) if body else None
        except ValueError as exc:
            raise SandboxRuntimeError(f"{cmd}: invalid JSON response: {exc}") from None

    def health(self) -> bool:
        """True when the dev server answers a trivial command."""
        try:
            self.invoke("rt_revs", {})
            return True
        except SandboxRuntimeError:
            return False


class MinecraftLikeEnv:
    """Environment wrapper around the ``minecraft_like`` Sim Sandbox profile.

    * ``reset(seed=..., size=...)`` → ``world_new`` with ``profile="minecraft_like"``.
    * ``observation()`` → ``game_snapshot`` (agent-visible only).
    * ``act(action)`` → ``game_action`` → (observation, events).
    * ``step(ticks)`` → ``sim_step`` (chunked at the server's 200-tick clamp).
    * ``oracle()`` → ``game_oracle_snapshot`` (scoring only).
    """

    def __init__(
        self,
        client: SandboxRuntimeClient | None = None,
        seed: int = DEFAULT_SEED,
        size: int = DEFAULT_SIZE,
    ) -> None:
        self.client = client or SandboxRuntimeClient()
        self.seed = int(seed)
        self.size = int(size)

    def reset(self, seed: int | None = None, size: int | None = None) -> dict[str, Any]:
        if seed is not None:
            self.seed = int(seed)
        if size is not None:
            self.size = int(size)
        self.client.invoke(
            "world_new",
            {"seed": self.seed, "size": self.size, "profile": "minecraft_like"},
        )
        return self.observation()

    def observation(self) -> dict[str, Any]:
        """Agent-visible GameObservation (no oracle fields)."""
        return self.client.invoke("game_snapshot", {})

    def act(self, action: dict[str, Any]) -> tuple[dict[str, Any], list[dict[str, Any]]]:
        """Apply one GameAction; returns (observation, new events)."""
        response = self.client.invoke("game_action", action)
        return response["observation"], response.get("events", [])

    def step(self, ticks: int = 1) -> dict[str, Any]:
        """Advance the sim clock. The server clamps one sim_step call to 200 ticks."""
        remaining = int(ticks)
        if remaining < 1:
            raise ValueError("ticks must be >= 1")
        last: dict[str, Any] = {}
        while remaining > 0:
            chunk = min(remaining, 200)
            last = self.client.invoke("sim_step", {"ticks": chunk})
            remaining -= chunk
        return last

    def oracle(self) -> dict[str, Any]:
        """Scoring-only GameOracleSnapshot. The agent path must not call this."""
        return self.client.invoke("game_oracle_snapshot", {})

    def milestone_score(self) -> float:
        return float(self.oracle()["milestones"]["score_pct"])

    def command(self, command: str) -> tuple[dict[str, Any], list[dict[str, Any]]]:
        """Audit probe: a command attempt is recorded with allowed=false."""
        return self.act({"type": "command", "command": command})
