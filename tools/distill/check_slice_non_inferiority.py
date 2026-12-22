#!/usr/bin/env python3
"""Phase 3.5 stage/vulnerability slice non-inferiority gate.

The gate reads two slice-metrics files (baseline and candidate) with the same
schema and returns GateExit-like exit codes:

    0  pass (every required slice is non-inferior)
    2  regressed (at least one slice is below its floor)
    1  usage / schema error

Schema (slice-metrics/1)::

    {
      "schema": "slice-metrics/1",
      "component": "jev|ui_head|indoor_policy|runtime",
      "seed": 20260501,
      "metrics": {
        "stage_01": {"accuracy": 0.93},
        ...
        "gym_switch_barrier": {"accuracy": 0.91, "false_ui_rate": 0.02}
      }
    }

Rules (see HARNESS_ISOLATION_CONTRACT.md section 4):

* Higher-is-better metrics: candidate >= baseline - 0.020 (-2.00pp).
* Error-like metrics (name contains false/error/loss): candidate <= baseline + 0.005 (+0.50pp).
* Every required slice must exist in both files. A missing slice is a regression.
* Per-slice seed is 20260501 + i; the file-level `seed` must be 20260501 when present.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

REQUIRED_SLICES = (
    [f"stage_{i:02d}" for i in range(1, 10)]
    + [
        "visual_only_no_ram_dlg",
        "bright_floor_field",
        "multi_floor_warp",
        "service_counter_mart_heal",
        "gym_switch_barrier",
    ]
)
BASE_SEED = 20260501
FLOOR = 0.020
FALSE_UI_SLACK = 0.005


def _is_error_metric(name: str) -> bool:
    n = name.lower()
    return ("false" in n) or ("error" in n) or ("loss" in n)


def evaluate(baseline: dict, candidate: dict) -> dict:
    """Return a slice-gate/1 report (pure function, no I/O)."""
    failures: list[dict] = []
    slices: dict[str, dict] = {}

    for name in ("baseline", "candidate"):
        doc = baseline if name == "baseline" else candidate
        if doc.get("schema") not in (None, "slice-metrics/1"):
            failures.append({"slice": None, "reason": f"{name}: bad schema {doc.get('schema')!r}"})
        seed = doc.get("seed")
        if seed is not None and int(seed) != BASE_SEED:
            failures.append({"slice": None, "reason": f"{name}: seed {seed} != {BASE_SEED}"})
    bc = baseline.get("component")
    cc = candidate.get("component")
    if bc is not None and cc is not None and bc != cc:
        failures.append(
            {"slice": None, "reason": f"component mismatch: baseline={bc!r}, candidate={cc!r}"}
        )

    bm = baseline.get("metrics") or {}
    cm = candidate.get("metrics") or {}
    for name in REQUIRED_SLICES:
        if name not in bm:
            failures.append({"slice": name, "reason": "missing baseline slice"})
            continue
        if name not in cm:
            failures.append({"slice": name, "reason": "missing candidate slice"})
            continue
        b = bm[name] or {}
        c = cm[name] or {}
        # An empty dict is not evidence of parity: a candidate that silently
        # dropped a slice's metric must fail closed instead of passing the loop
        # below (which only iterates baseline keys).
        if not b:
            failures.append({"slice": name, "reason": "empty baseline metrics"})
            continue
        if not c:
            failures.append({"slice": name, "reason": "empty candidate metrics"})
            continue
        detail: dict[str, dict] = {}
        for metric, bv in b.items():
            if not isinstance(bv, (int, float)):
                continue
            if metric not in c:
                failures.append({"slice": name, "metric": metric, "reason": "missing candidate metric"})
                continue
            cv = c[metric]
            if not isinstance(cv, (int, float)):
                failures.append({"slice": name, "metric": metric, "reason": "non-numeric candidate"})
                continue
            if _is_error_metric(metric):
                floor = bv + FALSE_UI_SLACK
                ok = cv <= floor + 1e-12
                delta = cv - bv
            else:
                floor = bv - FLOOR
                ok = cv >= floor - 1e-12
                delta = cv - bv
            detail[metric] = {
                "baseline": bv,
                "candidate": cv,
                "delta": round(delta, 6),
                "floor": round(floor, 6),
                "ok": bool(ok),
            }
            if not ok:
                failures.append(
                    {
                        "slice": name,
                        "metric": metric,
                        "baseline": bv,
                        "candidate": cv,
                        "delta": round(delta, 6),
                        "floor": round(floor, 6),
                        "reason": "slice regressed",
                    }
                )
        slices[name] = detail

    return {
        "schema": "slice-gate/1",
        "component": candidate.get("component") or baseline.get("component"),
        "verdict": "pass" if not failures else "regressed",
        "required_slices": list(REQUIRED_SLICES),
        "thresholds": {"floor": -FLOOR, "false_ui_slack": FALSE_UI_SLACK, "seed": BASE_SEED},
        "failures": failures,
        "slices": slices,
    }


def _self_test() -> int:
    good = {"schema": "slice-metrics/1", "seed": BASE_SEED, "metrics": {}}
    for i, s in enumerate(REQUIRED_SLICES):
        good["metrics"][s] = {"accuracy": 0.9, "false_ui_rate": 0.02}
    cand = json.loads(json.dumps(good))
    cand["metrics"]["stage_01"]["accuracy"] = 0.91
    r = evaluate(good, cand)
    assert r["verdict"] == "pass", r["failures"]

    bad = json.loads(json.dumps(good))
    bad["metrics"]["gym_switch_barrier"]["accuracy"] = 0.85
    r = evaluate(good, bad)
    assert r["verdict"] == "regressed", r
    assert any(f.get("metric") == "accuracy" for f in r["failures"])

    bad2 = json.loads(json.dumps(good))
    bad2["metrics"]["stage_02"]["false_ui_rate"] = 0.03
    r = evaluate(good, bad2)
    assert r["verdict"] == "regressed", r

    missing = json.loads(json.dumps(good))
    del missing["metrics"]["stage_09"]
    assert evaluate(good, missing)["verdict"] == "regressed"

    empty = json.loads(json.dumps(good))
    empty["metrics"]["stage_09"] = {}
    assert evaluate(good, empty)["verdict"] == "regressed"

    other_component = json.loads(json.dumps(good))
    other_component["component"] = "ui_head"
    good_component = json.loads(json.dumps(good))
    good_component["component"] = "indoor_policy"
    assert evaluate(good_component, other_component)["verdict"] == "regressed"
    print("self-test ok")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--baseline", type=Path)
    ap.add_argument("--candidate", type=Path)
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        return _self_test()
    if not a.baseline or not a.candidate:
        ap.error("--baseline and --candidate are required (or use --self-test)")
    try:
        baseline = json.loads(a.baseline.read_text(encoding="utf-8"))
        candidate = json.loads(a.candidate.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        print(f"slice gate: cannot read input: {e}", file=sys.stderr)
        return 1
    report = evaluate(baseline, candidate)
    text = json.dumps(report, indent=2, ensure_ascii=False)
    if a.out:
        a.out.parent.mkdir(parents=True, exist_ok=True)
        a.out.write_text(text, encoding="utf-8")
    print(text)
    return 0 if report["verdict"] == "pass" else 2


if __name__ == "__main__":
    raise SystemExit(main())
