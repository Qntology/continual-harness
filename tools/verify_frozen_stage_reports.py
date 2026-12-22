"""Verify frozen runtime artifacts and fresh stage reports for final validation."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "pokemon-emerald-rust" / "reports" / "parallel"
MANIFEST = OUT / "frozen_model_set.json"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    failures: list[str] = []
    artifacts = {}
    for rel, expected in manifest.get("artifacts", {}).items():
        p = ROOT / rel
        if not p.exists():
            failures.append(f"missing:{rel}")
            continue
        actual = sha256(p)
        artifacts[rel] = actual
        if actual.lower() != str(expected.get("sha256", "")).lower():
            failures.append(f"hash_mismatch:{rel}")
    reports = {}
    for i in range(1, 10):
        stage = f"stage_{i:02d}"
        p = OUT / f"{stage}.json"
        if not p.exists():
            reports[stage] = {"present": False}
            continue
        try:
            data = json.loads(p.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            failures.append(f"bad_report:{stage}:{exc}")
            continue
        fresh = p.stat().st_mtime >= MANIFEST.stat().st_mtime
        passed = bool(data.get("passed"))
        wd = int(data.get("vision_watchdog_triggers") or 0)
        reports[stage] = {
            "present": True,
            "fresh": fresh,
            "passed": passed,
            "badges": data.get("badges"),
            "is_champion": data.get("is_champion"),
            "vision_watchdog_triggers": wd,
            "steps": data.get("steps"),
            "wall_clock_s": data.get("wall_clock_s"),
        }
        if not fresh:
            failures.append(f"stale_report:{stage}")
        if not passed:
            failures.append(f"not_passed:{stage}")
        if wd != 0:
            failures.append(f"vision_watchdog:{stage}:{wd}")
    counts = json.loads((OUT / "stage_clear_counts.json").read_text(encoding="utf-8"))
    result = {
        "manifest": str(MANIFEST),
        "manifest_sha256": sha256(MANIFEST),
        "artifacts_match": not any(x.startswith(("missing:", "hash_mismatch:")) for x in failures),
        "reports": reports,
        "clear_counts": counts,
        "failures": failures,
    }
    print(json.dumps(result, indent=2))
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
