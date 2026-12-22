#!/usr/bin/env python3
"""Read-only capture of real map snapshots for the sds_top1 decision canary.

Polls ``/mcp/get_map_data`` on a running dev server and keeps the first
snapshots of every distinct map as ``decision-canary-input/1`` JSON lines.
Party data is dropped: the canary replays the navigation decision only.
It sends no input and never writes a save state.

    python tools/capture_map_snapshots.py --stage stage_04 --port 8111 \
        --out pokemon-emerald-rust/reports/dev_replays/<run>/maps.jsonl
"""
from __future__ import annotations

import argparse
import json
import time
import urllib.request
from pathlib import Path

KEEP = ("success", "location", "player", "grid", "warps", "objects", "connections")


def fetch(port: int) -> dict:
    req = urllib.request.Request(
        f"http://127.0.0.1:{port}/mcp/get_map_data", data=b"{}",
        headers={"Content-Type": "application/json"}, method="POST")
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.load(r)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--stage", required=True)
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--interval", type=float, default=3.0)
    ap.add_argument("--duration", type=float, default=7200.0)
    ap.add_argument("--per-map", type=int, default=1)
    a = ap.parse_args()
    a.out.parent.mkdir(parents=True, exist_ok=True)
    seen: dict[str, int] = {}
    deadline = time.time() + a.duration
    misses = 0
    ever_ok = False
    with a.out.open("a", encoding="utf-8") as f:
        while time.time() < deadline:
            try:
                d = fetch(a.port)
                ever_ok, misses = True, 0
            except (OSError, ValueError):
                misses += 1
                # The server went away after a run: the capture is complete.
                if ever_ok and misses >= 5:
                    break
                time.sleep(a.interval)
                continue
            loc = str(d.get("location") or "")
            if d.get("success") and d.get("grid") and seen.get(loc, 0) < a.per_map:
                seen[loc] = seen.get(loc, 0) + 1
                f.write(json.dumps({"schema": "decision-canary-input/1", "stage": a.stage,
                                    "map": {k: d.get(k) for k in KEEP}}, ensure_ascii=False) + "\n")
                f.flush()
            time.sleep(a.interval)
    print(f"captured {sum(seen.values())} snapshots from {len(seen)} maps")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
