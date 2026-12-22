# minecraft_like_env — sandbox-runtime Sim adapter

Environment adapter for the **louis-vision `sandbox-game` `minecraft_like` Sim Sandbox
profile**. It is a thin HTTP client for the sandbox-runtime dev server
(`apps/vision/crates/sandbox-runtime/examples/serve.rs`, `POST /invoke/<cmd>`).

This is the continual-harness side of the Minecraft benchmark adapter: the original
Pokémon stacks are untouched and this module only speaks the sandbox-runtime API.

## Run the dev server (louis-vision)

```powershell
cd C:\Users\HP\Documents\GitHub\louis-vision\apps\vision
cargo run --offline -p sandbox-runtime --example serve -- 8787
```

## Use

```python
from minecraft_like_env import MinecraftLikeEnv, SandboxRuntimeClient

env = MinecraftLikeEnv(SandboxRuntimeClient("http://127.0.0.1:8787"), seed=20261222, size=64)
obs = env.reset()                       # world_new profile="minecraft_like"
obs, events = env.act({"type": "mine_block", "x": 12, "z": 8})
step = env.step(100)                    # sim_step (chunked at the server's 200-tick clamp)
score = env.oracle()["milestones"]["score_pct"]   # scoring harness only
```

* `observation()` → `game_snapshot` — agent-visible `GameObservation` (no oracle fields).
* `act(action)` → `game_action` → `(observation, events)`.
* `step(ticks)` → `sim_step` (chunks of ≤200 ticks).
* `oracle()` → `game_oracle_snapshot` — **scoring only**; the agent path must not call it.

## Selftest

```powershell
python -m minecraft_like_env.selftest                          # fake HTTP server, stdlib only
python -m minecraft_like_env.selftest --live http://127.0.0.1:8787
```

The live smoke prints profile, tick, milestones reached and score.

## Boundary

The `minecraft_like` profile is our own lightweight 2.5D simulator (13-rung public
CUA-bench ladder, all 13 rungs executable in the 2026-12-22 second cut), not Minecraft.
`api_assisted` baseline results are **local** (`official:false`); the official
CUA-bench Game trial/native grader has not been run and no official score is claimed.
