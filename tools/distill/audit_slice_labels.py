#!/usr/bin/env python3
"""Audit which Phase 3.5 slice labels actually exist in the local datasets.

This is a deliberately conservative inventory.  It never fabricates a label:
a dataset without a stage/slice tag contributes no stage slice.  The output
tells the next data-collection task exactly which of the 14 required slices
are still missing before a model candidate can be judged by Phase 3.5.
"""
from __future__ import annotations

import argparse
import collections
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
from check_slice_non_inferiority import REQUIRED_SLICES  # noqa: E402

STAGE_SLICES = [s for s in REQUIRED_SLICES if s.startswith("stage_")]
VULN_SLICES = [s for s in REQUIRED_SLICES if not s.startswith("stage_")]


def _stage_from_badge(v: object) -> str | None:
    if isinstance(v, bool) or not isinstance(v, int):
        return None
    if 0 <= v <= 8:
        return f"stage_{v + 1:02d}"
    return None


def audit_indoor(root: Path) -> dict:
    path = root / "pokemon-emerald-rust/shards/fly_clear_trajectories_vision.jsonl"
    counts: collections.Counter[str] = collections.Counter()
    untagged = 0
    if path.is_file():
        for line in path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            rec = json.loads(line)
            stage = rec.get("stage")
            if stage in STAGE_SLICES:
                counts[stage] += 1
            else:
                untagged += 1
    return _summary("indoor_policy", dict(counts), untagged)


def audit_jev(root: Path) -> dict:
    path = root / "pokemon-emerald-rust/shards/hoenn_jev_dataset.jsonl"
    counts: collections.Counter[str] = collections.Counter()
    untagged = 0
    if path.is_file():
        for line in path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            rec = json.loads(line)
            facts = rec.get("facts")
            stage = _stage_from_badge(facts.get("bdg") if isinstance(facts, dict) else None)
            if stage:
                counts[stage] += 1
            else:
                untagged += 1
    return _summary("jev_head_student", dict(counts), untagged)


def audit_ui(root: Path) -> dict:
    path = root / "pokemon-emerald-rust/shards/live_emerald_frames_v4.npz"
    counts: collections.Counter[str] = collections.Counter()
    untagged = 0
    if path.is_file():
        import numpy as np

        z = np.load(path, allow_pickle=True)
        if "stage_id" in z:
            for raw in z["stage_id"].tolist():
                stage = _stage_from_badge(int(raw)) if isinstance(raw, (int, float)) else None
                if stage:
                    counts[stage] += 1
                else:
                    untagged += 1
        else:
            untagged = int(z["labels"].shape[0]) if "labels" in z else 0
    return _summary("ui_head", dict(counts), untagged)


def _summary(component: str, stage_counts: dict[str, int], untagged: int) -> dict:
    missing_stage = [s for s in STAGE_SLICES if stage_counts.get(s, 0) == 0]
    return {
        "component": component,
        "stage_counts": dict(sorted(stage_counts.items())),
        "untagged_rows": untagged,
        "vulnerability_counts": {},
        "missing_stage_slices": missing_stage,
        "missing_vulnerability_slices": list(VULN_SLICES),
        "ready_for_phase_3_5": False,
        "reason": "vulnerability slices have no per-sample tags; missing stage slices listed",
    }


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", type=Path, default=ROOT)
    ap.add_argument("--out", type=Path, default=None)
    a = ap.parse_args(argv)
    root = a.root.resolve()
    report = {
        "schema": "slice-label-audit/1",
        "required_slices": list(REQUIRED_SLICES),
        "components": {
            "indoor_policy": audit_indoor(root),
            "jev_head_student": audit_jev(root),
            "ui_head": audit_ui(root),
        },
        "all_ready": False,
    }
    out = a.out or (root / "pokemon-emerald-rust/reports/slice_label_coverage.json")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for name, c in report["components"].items():
        print(
            f"{name}: stages={c['stage_counts']} missing_stage={c['missing_stage_slices']} "
            f"missing_vuln={len(c['missing_vulnerability_slices'])}"
        )
    print(f"report={out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
