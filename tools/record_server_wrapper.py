#!/usr/bin/env python3
"""Run a turbo game server while recording one MP4 per loaded stage.

Usage (arguments after the game are forwarded to ``server.app.main``):
    python tools/record_server_wrapper.py red --game red --port 8000 --no-ocr
    python tools/record_server_wrapper.py emerald --game emerald --port 8001 --no-ocr

Set POKE_VIDEO_ROOT to the desired output directory.  POKE_VIDEO_FPS defaults
to 15 and each recorded frame corresponds to one completed agent action.
"""
from __future__ import annotations

import os
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
os.chdir(ROOT)
sys.path.insert(0, str(ROOT))

if len(sys.argv) < 2 or sys.argv[1] not in {"red", "emerald"}:
    raise SystemExit("usage: record_server_wrapper.py {red|emerald} [server args ...]")

game = sys.argv.pop(1)
os.environ["GAME_TYPE"] = game
video_root = os.environ.get("POKE_VIDEO_ROOT")
if not video_root:
    raise SystemExit("POKE_VIDEO_ROOT must point to the recording output directory")

# Import the project-owned turbo launcher first so its emulator/server patches
# are installed before we add the read-only recording tap.
if game == "red":
    import tools.red_fast_server as turbo  # noqa: F401,E402
    import pokemon_red_env.red_emulator as emulator_module  # noqa: E402

    emulator_cls = emulator_module.RedEmulator
else:
    import tools.fast_server as turbo  # noqa: F401,E402
    import pokemon_env.emulator as emulator_module  # noqa: E402

    emulator_cls = emulator_module.EmeraldEmulator

import server.app as sa  # noqa: E402
from tools.stage_video_recorder import StageVideoRecorder  # noqa: E402

recorder = StageVideoRecorder(video_root, game)
_original_load_state = emulator_cls.load_state


def _recording_load_state(self, *args, **kwargs):
    state_path = args[0] if args else kwargs.get("filepath") or kwargs.get("state_path")
    recorder.rotate_for_state(state_path)
    return _original_load_state(self, *args, **kwargs)


emulator_cls.load_state = _recording_load_state
_stop = threading.Event()


def _frame_tap() -> None:
    last_step = None
    seen_generation = -1
    while not _stop.is_set():
        try:
            with sa.obs_lock:
                frame = None if sa.current_obs is None else sa.current_obs.copy()
                step = int(sa.step_count)
            generation = recorder.generation
            if generation != seen_generation:
                seen_generation = generation
                last_step = None
            if frame is not None and step != last_step:
                recorder.write(frame)
                last_step = step
        except Exception:
            # Recording must never interfere with the benchmark server.
            pass
        # Event.wait() rounds up to about 15 ms on Windows and skipped a quarter of the presses.
        time.sleep(0.001)


threading.Thread(target=_frame_tap, name="stage-video-tap", daemon=True).start()

try:
    sa.main()
finally:
    _stop.set()
    recorder.close()
