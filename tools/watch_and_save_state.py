#!/usr/bin/env python3
"""Track D helper: save a locked state when the game reaches a target map.

Polls the read-only `/state` endpoint and, when the location contains the given
substring (case-insensitive), POSTs `/save_state` with an explicit filepath
(the server wraps save_state in memory_lock) and dumps a compact state + the
recent actions next to it.  Intended for targeted replays: the saved state can
be loaded into a fresh dev server to iterate on one interaction quickly.

Example::

    python tools/watch_and_save_state.py --port 8101 \
        --match "BRINEYS HOUSE" --out custom-rust/reports/dev_replays/.../briney

The watcher never sends game input and never writes the frozen manifest or the
official clear counts.
"""
from __future__ import annotations

import argparse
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


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--match", required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--interval", type=float, default=2.0)
    ap.add_argument("--min-gap", type=float, default=20.0)
    ap.add_argument("--max-saves", type=int, default=6)
    a = ap.parse_args()
    out = a.out
    out.parent.mkdir(parents=True, exist_ok=True)
    needle = a.match.lower()
    last_save = 0.0
    saved = 0
    print(f"[WATCH] port={a.port} match={a.match!r} out={out}", flush=True)
    while saved < a.max_saves:
        try:
            st = get_json(f"http://127.0.0.1:{a.port}/state")
        except Exception as e:  # server may be starting / stopping
            print(f"[WATCH] state error: {e}", flush=True)
            time.sleep(a.interval)
            continue
        loc = str((st.get("player") or {}).get("location") or "")
        step = st.get("step_number")
        if needle in loc.lower() and time.time() - last_save >= a.min_gap:
            idx = saved
            state_path = out.with_name(out.name + f"_{idx}.state")
            try:
                r = post_json(
                    f"http://127.0.0.1:{a.port}/save_state",
                    {"filepath": str(state_path.resolve())},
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
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
