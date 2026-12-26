"""Lightweight per-stage gameplay recorder used by the turbo server wrappers.

The recorder is intentionally independent of the benchmark logic. It taps the
server's already-rendered ``current_obs`` frame whenever the action/step counter
changes, so recording does not add emulator work or alter game inputs.

Each process writes a private temporary MP4. On close, recordings with enough
frames are atomically moved to the canonical per-stage filename. This prevents
parallel servers that all load the same bootstrap state from corrupting or
overwriting the real stage video with a one-frame placeholder.
"""
from __future__ import annotations

import atexit
import json
import os
import threading
import time
from pathlib import Path
from typing import Any

import cv2
import numpy as np


def _stage_name(game: str, state_path: str | os.PathLike[str] | None) -> str:
    if not state_path:
        return "unknown"
    raw = str(state_path).replace("\\", "/")
    path = Path(raw)
    if game == "red":
        # Red split states are named after their parent directory:
        # PokemonRed-GBC/splits/03_cerulean/03_cerulean.state
        return path.parent.name if path.parent.name not in (".", "splits") else path.stem
    # Emerald's first normal start is 00_init; later starts are stage_XX_start.
    if path.stem == "00_init":
        return "stage_01"
    return path.stem.removesuffix("_start")


class StageVideoRecorder:
    """Write one native-resolution MP4 per loaded stage state."""

    def __init__(self, root: str | os.PathLike[str], game: str, fps: float | None = None):
        self.root = Path(root)
        self.game = game
        self.fps = float(fps or os.environ.get("POKE_VIDEO_FPS", "15"))
        self.min_frames = int(os.environ.get("POKE_VIDEO_MIN_FRAMES", "8"))
        self.stages_dir = self.root / "stages"
        self.stages_dir.mkdir(parents=True, exist_ok=True)
        self.manifest_path = self.root / "recording_manifest.jsonl"
        self._lock = threading.RLock()
        self._writer: cv2.VideoWriter | None = None
        self._path: Path | None = None
        self._final_path: Path | None = None
        self._stage: str | None = None
        self._size: tuple[int, int] | None = None
        self._frames = 0
        self._started_at = 0.0
        self._state_path: str | None = None
        self.generation = 0
        atexit.register(self.close)

    def _event(self, kind: str, **extra: Any) -> None:
        rec = {
            "ts": time.time(),
            "event": kind,
            "game": self.game,
            "state": self._state_path,
            "video": str(self._path) if self._path else None,
            "final_video": str(self._final_path) if self._final_path else None,
            "frames": self._frames,
            **extra,
        }
        with self.manifest_path.open("a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")

    def rotate_for_state(self, state_path: str | os.PathLike[str] | None) -> None:
        """Switch output to the stage represented by ``state_path``."""
        stage = _stage_name(self.game, state_path)
        final_path = self.stages_dir / f"{stage}.mp4"
        with self._lock:
            if self._final_path == final_path:
                self._state_path = str(state_path) if state_path else None
                return
            self._close_locked()
            self._final_path = final_path
            self._stage = stage
            # Private per-process file: no two servers can write the same inode.
            self._path = self.stages_dir / f".{stage}.{os.getpid()}.{self.generation + 1}.tmp.mp4"
            self._state_path = str(state_path) if state_path else None
            self._size = None
            self._frames = 0
            self._started_at = time.time()
            self.generation += 1
            self._event("stage_started", stage=stage, fps=self.fps)

    def write(self, frame: Any) -> None:
        """Append an RGB/RGBA/gray frame; the encoder opens lazily."""
        if frame is None:
            return
        arr = np.asarray(frame)
        if arr.size == 0:
            return
        if arr.ndim == 2:
            arr = cv2.cvtColor(arr, cv2.COLOR_GRAY2BGR)
        elif arr.ndim == 3 and arr.shape[2] == 4:
            arr = cv2.cvtColor(arr, cv2.COLOR_RGBA2BGR)
        elif arr.ndim == 3 and arr.shape[2] == 3:
            arr = cv2.cvtColor(arr, cv2.COLOR_RGB2BGR)
        else:
            return
        h, w = arr.shape[:2]
        with self._lock:
            if self._path is None:
                return
            if self._writer is None:
                self._path.parent.mkdir(parents=True, exist_ok=True)
                fourcc = cv2.VideoWriter_fourcc(*"mp4v")
                self._writer = cv2.VideoWriter(str(self._path), fourcc, self.fps, (w, h))
                if not self._writer.isOpened():
                    self._event("encoder_error", stage=self._stage, width=w, height=h)
                    self._writer = None
                    return
                self._size = (w, h)
                self._event("encoder_opened", stage=self._stage, width=w, height=h)
            if self._size != (w, h):
                arr = cv2.resize(arr, self._size, interpolation=cv2.INTER_NEAREST)
            self._writer.write(arr)
            self._frames += 1

    @staticmethod
    def _existing_frames(path: Path) -> int:
        try:
            return int(json.loads(path.with_suffix(".json").read_text(encoding="utf-8")).get("frames") or 0)
        except (OSError, ValueError, TypeError, json.JSONDecodeError):
            return -1

    def _close_locked(self) -> None:
        tmp = self._path
        final = self._final_path
        stage = self._stage
        frames = self._frames
        size = self._size
        state_path = self._state_path
        if self._writer is not None:
            self._writer.release()
            self._writer = None

        saved = False
        if tmp is not None and final is not None and tmp.exists() and frames >= self.min_frames:
            if self._existing_frames(final) <= frames:
                tmp.replace(final)
                duration = frames / self.fps if self.fps > 0 else 0.0
                final.with_suffix(".json").write_text(
                    json.dumps(
                        {
                            "game": self.game,
                            "stage": stage,
                            "state": state_path,
                            "video": str(final),
                            "frames": frames,
                            "fps": self.fps,
                            "duration_s": duration,
                            "width": size[0] if size else None,
                            "height": size[1] if size else None,
                        },
                        ensure_ascii=False,
                        indent=2,
                    ),
                    encoding="utf-8",
                )
                saved = True
        if tmp is not None and tmp.exists():
            try:
                tmp.unlink()
            except OSError:
                pass
        if final is not None:
            duration = frames / self.fps if self.fps > 0 else 0.0
            self._event(
                "stage_finished",
                stage=stage,
                saved=saved,
                duration_s=round(duration, 3),
                width=size[0] if size else None,
                height=size[1] if size else None,
            )
        self._path = None
        self._final_path = None
        self._stage = None
        self._size = None
        self._frames = 0

    def close(self) -> None:
        with self._lock:
            self._close_locked()
