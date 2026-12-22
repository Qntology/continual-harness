#!/usr/bin/env python3
"""Build Phase 3.5 ``slice-metrics/1`` files from per-sample predictions.

The Phase 3.5 gate is only as honest as the slice labels it is given.  This
producer therefore consumes *per-sample* prediction records (never a manually
pre-aggregated summary) and emits deterministic slice metrics plus bootstrap
confidence intervals.  A missing required slice is left missing and the gate
fails closed; the producer never invents a placeholder score.

Input: JSONL, one record per sample::

    {"slice": "stage_03", "correct": true, "false_ui": false}
    {"slice": "gym_switch_barrier", "correct": false, "weight": 2.0}
    {"slice": "multi_floor_warp", "metrics": {"accuracy": 1.0, "mean_margin": 0.2}}

Recognised convenience fields:

* ``correct`` (bool) -> ``accuracy`` (1.0/0.0)
* ``false_ui`` (bool) -> ``false_ui_rate`` (1.0/0.0)
* ``weight`` (optional positive number) -> weighted mean
* ``metrics`` (optional mapping of name -> finite number) -> custom metrics

Exit codes: 0 report written and complete, 2 report written but incomplete
(missing required slice or no metrics for a slice), 1 usage/schema error.
"""
from __future__ import annotations

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from check_slice_non_inferiority import BASE_SEED, REQUIRED_SLICES  # noqa: E402

SLICE_INDEX = {name: i for i, name in enumerate(REQUIRED_SLICES)}
DEFAULT_BOOTSTRAP = 1000


def _is_number(v: object) -> bool:
    return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(float(v))


def _weighted_mean(values: list[float], weights: list[float]) -> float:
    denom = sum(weights)
    if denom <= 0:
        raise ValueError("sum of weights must be positive")
    return sum(v * w for v, w in zip(values, weights)) / denom


def _bootstrap_ci(
    values: list[float],
    weights: list[float],
    *,
    slice_name: str,
    metric: str,
    resamples: int,
) -> list[float] | None:
    """Deterministic per-slice bootstrap 95% interval (seed 20260501 + i)."""
    if resamples <= 0 or len(values) < 2:
        return None
    rng = np.random.default_rng(BASE_SEED + SLICE_INDEX[slice_name])
    arr = np.asarray(values, dtype=np.float64)
    w = np.asarray(weights, dtype=np.float64)
    n = len(arr)
    idx = rng.integers(0, n, size=(resamples, n))
    ws = w[idx].sum(axis=1)
    means = (arr[idx] * w[idx]).sum(axis=1) / ws
    lo, hi = np.quantile(means, [0.025, 0.975])
    return [round(float(lo), 6), round(float(hi), 6)]


def build_report(
    component: str,
    records: list[dict],
    *,
    seed: int = BASE_SEED,
    bootstrap_resamples: int = DEFAULT_BOOTSTRAP,
    source: str | None = None,
) -> dict:
    """Aggregate per-sample records into a ``slice-metrics/1`` document."""
    if not component:
        raise ValueError("component is required")
    if int(seed) != BASE_SEED:
        raise ValueError(f"seed must be {BASE_SEED}")
    per_slice: dict[str, dict[str, list[tuple[float, float]]]] = {
        s: {} for s in REQUIRED_SLICES
    }
    counts: dict[str, int] = {s: 0 for s in REQUIRED_SLICES}
    unknown: list[str] = []

    for lineno, rec in enumerate(records, 1):
        if not isinstance(rec, dict):
            raise ValueError(f"record {lineno}: expected object")
        slice_name = rec.get("slice")
        if slice_name not in SLICE_INDEX:
            unknown.append(str(slice_name))
            continue
        weight = rec.get("weight", 1.0)
        if not _is_number(weight) or float(weight) <= 0:
            raise ValueError(f"record {lineno}: weight must be a positive finite number")
        weight = float(weight)
        counts[slice_name] += 1
        bucket = per_slice[slice_name]
        if "correct" in rec:
            if not isinstance(rec["correct"], bool):
                raise ValueError(f"record {lineno}: correct must be bool")
            bucket.setdefault("accuracy", []).append((1.0 if rec["correct"] else 0.0, weight))
        if "false_ui" in rec:
            if not isinstance(rec["false_ui"], bool):
                raise ValueError(f"record {lineno}: false_ui must be bool")
            bucket.setdefault("false_ui_rate", []).append((1.0 if rec["false_ui"] else 0.0, weight))
        custom = rec.get("metrics") or {}
        if not isinstance(custom, dict):
            raise ValueError(f"record {lineno}: metrics must be an object")
        for name, value in custom.items():
            if not _is_number(value):
                raise ValueError(f"record {lineno}: metric {name!r} must be a finite number")
            bucket.setdefault(str(name), []).append((float(value), weight))

    if unknown:
        raise ValueError("unknown slice(s): " + ", ".join(sorted(set(unknown))))

    metrics: dict[str, dict[str, float]] = {}
    bootstrap: dict[str, dict[str, list[float]]] = {}
    for slice_name in REQUIRED_SLICES:
        bucket = per_slice[slice_name]
        if not bucket:
            continue
        metrics[slice_name] = {}
        for metric in sorted(bucket):
            values = [v for v, _ in bucket[metric]]
            weights = [w for _, w in bucket[metric]]
            metrics[slice_name][metric] = round(_weighted_mean(values, weights), 6)
            ci = _bootstrap_ci(
                values,
                weights,
                slice_name=slice_name,
                metric=metric,
                resamples=bootstrap_resamples,
            )
            if ci is not None:
                bootstrap.setdefault(slice_name, {})[metric] = ci

    missing = [s for s in REQUIRED_SLICES if s not in metrics]
    report = {
        "schema": "slice-metrics/1",
        "component": component,
        "seed": BASE_SEED,
        "metrics": metrics,
        "sample_counts": counts,
        "bootstrap_95ci": bootstrap,
        "missing_slices": missing,
        "producer": "tools/distill/build_slice_metrics.py",
    }
    if source is not None:
        report["source"] = source
    return report


def validate_report(doc: dict) -> list[str]:
    """Return schema/completeness problems; empty list means gate-ready."""
    problems: list[str] = []
    if doc.get("schema") != "slice-metrics/1":
        problems.append(f"bad schema {doc.get('schema')!r}")
    if not doc.get("component"):
        problems.append("missing component")
    if int(doc.get("seed", -1)) != BASE_SEED:
        problems.append(f"seed {doc.get('seed')!r} != {BASE_SEED}")
    metrics = doc.get("metrics") or {}
    for s in REQUIRED_SLICES:
        m = metrics.get(s)
        if not isinstance(m, dict) or not m:
            problems.append(f"missing metrics for required slice {s}")
            continue
        for name, value in m.items():
            if not _is_number(value):
                problems.append(f"{s}.{name}: non-numeric value {value!r}")
    return problems


def _self_test() -> int:
    recs: list[dict] = []
    for i, s in enumerate(REQUIRED_SLICES):
        for j in range(10):
            recs.append(
                {
                    "slice": s,
                    "correct": (j + i) % 3 != 0,
                    "false_ui": (j + i) % 7 == 0,
                }
            )
    doc = build_report("indoor_policy", recs, bootstrap_resamples=50)
    assert validate_report(doc) == [], validate_report(doc)
    assert set(doc["metrics"]) == set(REQUIRED_SLICES)
    assert doc["sample_counts"]["stage_01"] == 10
    assert 0.0 <= doc["metrics"]["stage_01"]["accuracy"] <= 1.0
    assert all(0.0 <= x <= 1.0 for x in doc["bootstrap_95ci"]["stage_01"]["accuracy"])

    missing = build_report(
        "ui_head", [r for r in recs if r["slice"] != "stage_09"], bootstrap_resamples=0
    )
    assert "stage_09" in missing["missing_slices"]
    assert any("stage_09" in p for p in validate_report(missing))

    try:
        build_report("jev", [{"slice": "not_a_slice", "correct": True}])
        raise AssertionError("unknown slice must fail")
    except ValueError:
        pass
    print("self-test ok")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--component", required=False)
    ap.add_argument("--predictions", type=Path, required=False)
    ap.add_argument("--out", type=Path, required=False)
    ap.add_argument("--bootstrap", type=int, default=DEFAULT_BOOTSTRAP)
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        return _self_test()
    if not a.component or not a.predictions or not a.out:
        ap.error("--component, --predictions and --out are required (or use --self-test)")
    try:
        records = [
            json.loads(line)
            for line in a.predictions.read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]
        doc = build_report(
            a.component,
            records,
            bootstrap_resamples=a.bootstrap,
            source=str(a.predictions),
        )
    except (OSError, ValueError) as e:
        print(f"slice metrics: {e}", file=sys.stderr)
        return 1
    problems = validate_report(doc)
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(doc, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    if problems:
        print("incomplete slice metrics: " + "; ".join(problems), file=sys.stderr)
        return 2
    print(f"wrote {a.out} ({len(doc['metrics'])} slices)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
