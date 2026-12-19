"""Compact multi-layer snapshot for manual 3-minute validation reviews."""
from __future__ import annotations

import argparse
import collections
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT_DIR = ROOT / "custom-rust" / "reports" / "parallel"


def last_state_and_actions(stage: str) -> tuple[dict | None, list[dict]]:
    path = OUT_DIR / f"{stage}_trace.jsonl"
    if not path.exists():
        return None, []
    state = None
    actions: list[dict] = []
    for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
        try:
            rec = json.loads(line)
        except Exception:
            continue
        if rec.get("kind") == "state":
            state = rec.get("state")
        elif rec.get("kind") == "action":
            actions.append(rec.get("action") or {})
    return state, actions


def log_hits(stage: str, limit: int = 5) -> list[str]:
    path = OUT_DIR / f"{stage}.log"
    if not path.exists():
        return []
    lines = path.read_text(encoding="utf-8", errors="ignore").splitlines()
    hits = [ln for ln in lines[-500:] if re.search(r"jev|stall|macro|blocked", ln, re.I)]
    return hits[-limit:]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--stages", default="stage_01,stage_02,stage_03")
    ap.add_argument("--recent", type=int, default=40)
    args = ap.parse_args()
    out = {}
    for stage in [s.strip() for s in args.stages.split(",") if s.strip()]:
        state, actions = last_state_and_actions(stage)
        recent = collections.Counter(
            (a.get("source"), a.get("button")) for a in actions[-args.recent :]
        )
        out[stage] = {
            "state": None
            if state is None
            else {
                "location": state.get("location"),
                "position": state.get("position"),
                "step_number": state.get("step_number"),
                "badges": state.get("badges"),
                "party": [
                    {
                        "species": p.get("species"),
                        "level": p.get("level"),
                        "hp": p.get("hp"),
                        "max_hp": p.get("max_hp"),
                    }
                    for p in (state.get("party") or [])
                ],
                "money": state.get("money"),
                "dialog": state.get("dialog"),
                "in_battle": state.get("in_battle"),
                "progress": state.get("progress"),
            },
            "action_count": len(actions),
            "recent_actions": [{"source": s, "button": b, "count": n} for (s, b), n in recent.most_common(10)],
            "log_hits": log_hits(stage),
        }
    print(json.dumps(out, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())