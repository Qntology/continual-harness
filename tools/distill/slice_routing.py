#!/usr/bin/env python3
"""Decide shared vs per-slice synthetic-distillation routing from a slice gate.

Phase 3.5 gate (`check_slice_non_inferiority.py`) returns one of two verdicts.
This module turns that verdict into a `slice-router/1` decision:

* ``pass``      -> ``mode: shared``. The single shared model stays; no adapter
                   is needed and no runtime routing is activated.
* ``regressed`` -> ``mode: per_slice_required``. Only the failing slices get a
                   per-slice adapter. The adapter is keyed by a **domain-neutral
                   situation topology** (T0..T5), never by a stage id, so the
                   runtime can select it without a stage/map literal.

The slice -> topology map below is offline gate metadata and is allowed to use
stage tags (HARNESS_ISOLATION_CONTRACT.md section 3). Runtime code must not
read the slice names; it only sees the topology keys.

Exit codes (CLI): 0 pass/shared, 3 per_slice_required, 1 usage error.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

TOPOLOGIES = (
    "T0_guard_first",
    "T1_visual_gate",
    "T2_course_first",
    "T3_cross_testimony",
    "T4_facility_service",
    "T5_stall_recovery",
)

# Offline slice -> topology mapping from the design document section 2.2.
SLICE_TOPOLOGIES: dict[str, tuple[str, ...]] = {
    "stage_01": ("T1_visual_gate", "T2_course_first", "T5_stall_recovery"),
    "stage_02": ("T0_guard_first", "T3_cross_testimony", "T4_facility_service"),
    "stage_03": ("T1_visual_gate", "T3_cross_testimony", "T4_facility_service"),
    "stage_04": ("T1_visual_gate", "T3_cross_testimony"),
    "stage_05": ("T1_visual_gate", "T3_cross_testimony"),
    "stage_06": ("T1_visual_gate", "T3_cross_testimony"),
    "stage_07": ("T0_guard_first", "T1_visual_gate", "T3_cross_testimony", "T5_stall_recovery"),
    "stage_08": ("T0_guard_first", "T1_visual_gate", "T3_cross_testimony", "T5_stall_recovery"),
    "stage_09": ("T0_guard_first", "T1_visual_gate", "T3_cross_testimony", "T5_stall_recovery"),
    "visual_only_no_ram_dlg": ("T1_visual_gate",),
    "bright_floor_field": ("T1_visual_gate",),
    "multi_floor_warp": ("T3_cross_testimony",),
    "service_counter_mart_heal": ("T4_facility_service",),
    "gym_switch_barrier": ("T3_cross_testimony",),
}


def adapter_id(component: str, topology: str) -> str:
    """Stable id for a per-topology adapter (never contains a stage tag)."""
    return f"{component}@{topology}"


def decide(component: str, gate_report: dict, shared_artifact: str | None = None) -> dict:
    """Return a slice-router/1 decision document (pure function)."""
    verdict = gate_report.get("verdict")
    if verdict not in ("pass", "regressed"):
        raise ValueError(f"unknown slice gate verdict {verdict!r}")
    required: list[str] = []
    if verdict == "regressed":
        failed = sorted({f.get("slice") for f in gate_report.get("failures", []) if f.get("slice")})
        for name in failed:
            if name not in SLICE_TOPOLOGIES:
                raise ValueError(f"slice {name!r} has no topology mapping")
            for topo in SLICE_TOPOLOGIES[name]:
                if topo not in required:
                    required.append(topo)
        required.sort()
    by_topology: dict[str, dict] = {}
    if verdict == "regressed":
        for topo in required:
            slices = sorted(s for s, ts in SLICE_TOPOLOGIES.items() if topo in ts)
            by_topology[topo] = {
                "adapter_id": adapter_id(component, topo),
                "artifact": None,
                "slices": slices,
            }
    return {
        "schema": "slice-router/1",
        "component": component,
        "mode": "shared" if verdict == "pass" else "per_slice_required",
        "shared_artifact": shared_artifact,
        "required_topologies": required,
        "by_topology": by_topology,
        "gate": {
            "verdict": verdict,
            "failures": len(gate_report.get("failures", [])),
            "thresholds": gate_report.get("thresholds"),
        },
    }


def validate_router(doc: dict) -> list[str]:
    """Return a list of problems; empty list means the router is well formed."""
    problems: list[str] = []
    if doc.get("schema") != "slice-router/1":
        problems.append("bad schema")
    if doc.get("mode") not in ("shared", "per_slice_required"):
        problems.append("bad mode")
    by_topo = doc.get("by_topology") or {}
    for topo in by_topo:
        if topo not in TOPOLOGIES:
            problems.append(f"unknown topology key {topo!r}")
        if "stage" in topo.lower():
            problems.append(f"topology key leaks stage: {topo!r}")
        if "stage" in str(by_topo[topo].get("adapter_id", "")).lower():
            problems.append(f"adapter id leaks stage: {topo!r}")
    if doc.get("mode") == "shared" and by_topo:
        problems.append("shared mode must not carry per-topology adapters")
    if doc.get("mode") == "per_slice_required":
        for topo in doc.get("required_topologies", []):
            if topo not in by_topo:
                problems.append(f"missing adapter for required topology {topo}")
            elif by_topo[topo].get("artifact") is None:
                problems.append(f"adapter artifact not assigned for {topo}")
    return problems


def _self_test() -> int:
    base = {
        "schema": "slice-gate/1",
        "component": "indoor_policy",
        "verdict": "pass",
        "failures": [],
        "thresholds": {"floor": -0.02, "false_ui_slack": 0.005, "seed": 20260501},
    }
    shared = decide("indoor_policy", base, "custom-rust/models/raon_indoor_policy.safetensors")
    assert shared["mode"] == "shared" and shared["by_topology"] == {}
    assert validate_router(shared) == []

    reg = dict(base)
    reg["verdict"] = "regressed"
    reg["failures"] = [{"slice": "gym_switch_barrier", "reason": "slice regressed"}]
    d = decide("indoor_policy", reg, "custom-rust/models/raon_indoor_policy.safetensors")
    assert d["mode"] == "per_slice_required"
    assert d["required_topologies"] == ["T3_cross_testimony"], d["required_topologies"]
    assert d["by_topology"]["T3_cross_testimony"]["adapter_id"] == (
        "indoor_policy@T3_cross_testimony"
    )
    assert "stage" not in json.dumps(list(d["by_topology"])).lower()
    # Artifact must still be assigned before the router is valid (fail closed).
    assert any("artifact not assigned" in p for p in validate_router(d))
    d["by_topology"]["T3_cross_testimony"]["artifact"] = "custom-rust/models/indoor_T3.safetensors"
    assert validate_router(d) == []

    try:
        decide("jev", {"verdict": "regressed", "failures": [{"slice": "stage_99"}]})
        raise AssertionError("unknown slice should be rejected")
    except ValueError:
        pass
    print("self-test ok")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--gate-report", type=Path)
    ap.add_argument("--component", default=None)
    ap.add_argument("--shared-artifact", default=None)
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args(argv)
    if a.self_test:
        return _self_test()
    if not a.gate_report:
        ap.error("--gate-report is required (or use --self-test)")
    gate = json.loads(a.gate_report.read_text(encoding="utf-8"))
    component = a.component or gate.get("component") or "unknown"
    doc = decide(component, gate, a.shared_artifact)
    problems = validate_router(doc)
    if problems:
        print("router problems: " + "; ".join(problems), file=sys.stderr)
    text = json.dumps(doc, indent=2, ensure_ascii=False)
    if a.out:
        a.out.parent.mkdir(parents=True, exist_ok=True)
        a.out.write_text(text + "\n", encoding="utf-8")
    print(text)
    if doc["mode"] == "shared":
        return 0
    return 3 if not problems else 1


if __name__ == "__main__":
    raise SystemExit(main())
