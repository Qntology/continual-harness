#!/usr/bin/env python3
"""Track D helper: watch a target map, save locked states and screenshots.

Polls the read-only `/state` endpoint. When the location contains the given
substring (case-insensitive) it:
  * POSTs `/save_state` (the server wraps save_state in memory_lock) with an
    explicit WSL path and writes a compact snapshot next to it;
  * optionally GETs `/screenshot` and stores the PNGs (for diagnosing visual
    prompts such as a Yes/No window that the classifier may miss).

The watcher never sends game input and never writes the frozen manifest or the
official clear counts.

Example::

    python tools/watch_and_save_state.py --port 8101 \
        --match "BRINEYS HOUSE" --out pokemon-emerald-rust/reports/dev_replays/.../briney \
        --shots pokemon-emerald-rust/reports/dev_replays/.../briney_shots \
        --shot-interval 0.3 --shot-max 80
"""
from __future__ import annotations

import argparse
import base64
import json
import time
import urllib.request
from pathlib import Path


def get_json(url: str, timeout: float = 3.0):
    with urllib.request.urlopen(url, timeout=timeout) as r:
        return json.load(r)


def post_json(url: str, payload: dict, timeout: float = 10.0):
    data = json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(
        url, data=data, headers={"Content-Type": "application/json"}, method="POST"
    )
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.load(r)


def wsl_path(p: Path) -> str:
    """The server runs inside WSL: a Windows path must become /mnt/c/...

    Passing a raw ``C:\\...`` string makes Linux treat it as one relative
    filename (the first watcher run created such a file in the repo root).
    """
    s = str(p.resolve())
    if len(s) >= 3 and s[1] == ":":
        return "/mnt/" + s[0].lower() + s[2:].replace("\\", "/")
    return s.replace("\\", "/")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--match", required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--interval", type=float, default=1.0)
    ap.add_argument("--min-gap", type=float, default=20.0)
    ap.add_argument("--max-saves", type=int, default=6)
    ap.add_argument("--shots", type=Path, default=None)
    ap.add_argument("--shot-interval", type=float, default=0.35)
    ap.add_argument("--shot-max", type=int, default=80)
    ap.add_argument("--duration", type=float, default=0.0, help="0 = until caps reached")
    a = ap.parse_args()
    out = a.out
    out.parent.mkdir(parents=True, exist_ok=True)
    if a.shots:
        a.shots.mkdir(parents=True, exist_ok=True)
    needle = a.match.lower()
    last_save = 0.0
    saved = 0
    last_shot = 0.0
    shots = 0
    start = time.time()
    print(f"[WATCH] port={a.port} match={a.match!r} out={out}", flush=True)
    while True:
        if a.duration and time.time() - start >= a.duration:
            break
        if saved >= a.max_saves and shots >= a.shot_max:
            break
        try:
            st = get_json(f"http://127.0.0.1:{a.port}/state")
        except Exception as e:  # server may be starting / stopping
            print(f"[WATCH] state error: {e}", flush=True)
            time.sleep(a.interval)
            continue
        loc = str((st.get("player") or {}).get("location") or "")
        step = st.get("step_number")
        in_match = needle in loc.lower()
        if in_match and a.shots and shots < a.shot_max and time.time() - last_shot >= a.shot_interval:
            try:
                shot = get_json(f"http://127.0.0.1:{a.port}/screenshot", timeout=5.0)
                b64 = shot.get("screenshot_base64") or ""
                if b64:
                    path = a.shots / f"shot_{shots:03d}_step{step}.png"
                    path.write_bytes(base64.b64decode(b64))
                    shots += 1
                    last_shot = time.time()
            except Exception as e:
                print(f"[WATCH] screenshot error: {e}", flush=True)
        if in_match and saved < a.max_saves and time.time() - last_save >= a.min_gap:
            idx = saved
            state_path = out.with_name(out.name + f"_{idx}.state")
            try:
                r = post_json(
                    f"http://127.0.0.1:{a.port}/save_state",
                    {"filepath": wsl_path(state_path)},
                )
                saved += 1
                last_save = time.time()
                snap = out.with_name(out.name + f"_{idx}.json")
                snap.write_text(
                    json.dumps(
                        {
                            "step": step,
                            "location": loc,
                            "position": (st.get("player") or {}).get("position"),
                            "dialog": (st.get("game") or {}).get("dialog_text") or "",
                            "dialogue_detected": (st.get("game") or {}).get(
                                "dialogue_detected"
                            ),
                        },
                        ensure_ascii=False,
                        indent=2,
                    ),
                    encoding="utf-8",
                )
                print(f"[WATCH] saved {state_path} step={step} loc={loc} resp={r}", flush=True)
            except Exception as e:
                print(f"[WATCH] save_state error: {e}", flush=True)
        time.sleep(a.interval)
    print(f"[WATCH] done saved={saved} shots={shots}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
