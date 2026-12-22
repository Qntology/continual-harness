"""Environment adapter for the louis-vision sandbox-runtime ``minecraft_like`` Sim profile.

This module is transport + environment wrapper only. It talks HTTP to the
sandbox-runtime dev server (``crates/sandbox-runtime/examples/serve.rs``):

    cd louis-vision/apps/vision
    cargo run --offline -p sandbox-runtime --example serve -- 8787

and exposes:

* ``SandboxRuntimeClient`` — ``POST /invoke/<cmd>`` JSON client.
* ``MinecraftLikeEnv`` — ``reset()`` / ``observation()`` / ``act(action)`` / ``step(ticks)``
  for the 13-rung minecraft_like profile.
* ``oracle()`` is for the scoring harness only; the agent path uses ``observation()``.
"""

from .client import (
    DEFAULT_SEED,
    DEFAULT_SIZE,
    MinecraftLikeEnv,
    SandboxRuntimeClient,
    SandboxRuntimeError,
)

__all__ = [
    "DEFAULT_SEED",
    "DEFAULT_SIZE",
    "MinecraftLikeEnv",
    "SandboxRuntimeClient",
    "SandboxRuntimeError",
]
