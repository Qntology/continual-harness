#!/usr/bin/env python3
"""Static W0/W1/W2 harness-isolation gate (no model or runtime execution).

This is the single entry point that answers: "is the routing-isolation harness
infrastructure internally consistent and are its fail-closed gates armed?"
It checks documents, the Phase 3.5 gate/router/adapter self-tests, the static
stage-canary report, and the domain-neutral routing code for hardcoded
stage/map literals.

It deliberately does **not** claim a synthetic-distillation candidate has been
promoted.  That requires real slice-metrics files and the Phase 3.5 gate; this
report only proves the gate that would reject a bad candidate is present and
fail-closed.  Exit 0 = static infrastructure pass, 2 = at least one blocker.
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

DOC_KEYWORDS = {
    "HARNESS_ISOLATION_CONTRACT.md": [
        "ConditionalChainStat",
        "Zero-hardcoding rule",
        "Track D",
        "Track R",
        "T0 GuardFirst",
        "T5 StallRecovery",
        "HD-04",
    ],
    "VALIDATION_PROTOCOL.md": ["Track D", "Track R", "official_clear_pct"],
    "MODEL_DEVELOPMENT_WORKFLOW.md": ["Phase 3.5", "Phase 5.5", "slice-router/1"],
    "STAGE_DIAGNOSTIC_CHECKLIST.md": ["HD-04", "heuristic debt"],
    "HARNESS_IMPROVEMENT_PLAN.md": ["W0", "W1", "W2", "W3"],
}

SELF_TEST_SCRIPTS = [
    "tools/distill/check_slice_non_inferiority.py",
    "tools/distill/slice_routing.py",
    "tools/distill/build_slice_metrics.py",
    "tools/distill/orthogonal_adapter.py",
]

ROUTER_SOURCES = [
    "pokemon-emerald-rust/crates/pp-types/src/situation_router.rs",
    "pokemon-emerald-rust/crates/pp-app/src/situation_router.rs",
    "pokemon-emerald-rust/crates/pp-app/src/sds_nav.rs",
    "pokemon-emerald-rust/crates/pp-app/src/cognitive.rs",
    "pokemon-emerald-rust/crates/pp-app/src/world_nav.rs",
]

FORBIDDEN_RUNTIME = re.compile(
    r"stage[_ -]?0?[1-9]\b|STAGE[_ -]?0?[1-9]\b|"
    r"LITTLEROOT|MAUVILLE|DEWFORD|RUSTBORO|PETALBURG|FORTREE|LAVARIDGE|"
    r"SOOTOPOLIS|MOSSDEEP|EVERGRANDE|VICTORYROAD|"
    r"ROUTE10[1-9]|ROUTE1[1-3][0-9]",
    re.IGNORECASE,
)


def _now() -> str:
    return dt.datetime.now(dt.timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")


def _check(name: str, ok: bool, detail: str = "", *, required: bool = True) -> dict:
    return {"name": name, "ok": bool(ok), "required": required, "detail": detail}


def _runtime_code_lines(path: Path) -> list[tuple[int, str]]:
    """Return non-comment, non-test lines from a Rust source file."""
    text = path.read_text(encoding="utf-8")
    # Test modules are at file end in this workspace; drop the first test mod.
    text = re.split(r"(?m)^\s*#\[cfg\(test\)\]\s*\n\s*(?:pub\s+)?mod\s+\w+\s*\{", text, maxsplit=1)[0]
    out: list[tuple[int, str]] = []
    in_block = False
    for i, line in enumerate(text.splitlines(), 1):
        if in_block:
            if "*/" in line:
                in_block = False
            continue
        if "/*" in line:
            # Keep any code before the block comment; these files use whole-line
            # block comments for documentation, so dropping the line is safe.
            line = line.split("/*", 1)[0]
            if "*/" not in line:
                in_block = True
        code = line.split("//", 1)[0]
        out.append((i, code))
    return out


def _hardcoding_audit(root: Path) -> tuple[list[dict], list[str]]:
    violations: list[dict] = []
    warnings: list[str] = []
    for rel in ROUTER_SOURCES:
        path = root / rel
        if not path.is_file():
            violations.append({"file": rel, "line": 0, "text": "missing runtime source"})
            continue
        for lineno, code in _runtime_code_lines(path):
            if FORBIDDEN_RUNTIME.search(code):
                violations.append({"file": rel, "line": lineno, "text": code.strip()[:240]})
    # pilot.rs keeps the public CANONICAL_GYM1_MILESTONES progression table
    # (telemetry labels, not routing branches). Report it as a scoped warning
    # instead of pretending the whole file is literal-free.
    pilot = root / "pokemon-emerald-rust/crates/pp-app/src/pilot.rs"
    if pilot.is_file():
        hits = [
            (i, c.strip()[:160])
            for i, c in _runtime_code_lines(pilot)
            if FORBIDDEN_RUNTIME.search(c)
        ]
        if hits:
            warnings.append(
                f"pilot.rs has {len(hits)} progress-table literal(s) outside routing code "
                f"(first: line {hits[0][0]}); excluded from router hardcoding gate"
            )
    return violations, warnings


def _canary_check(root: Path, report_path: Path) -> tuple[dict, dict]:
    if not report_path.is_file():
        return _check("stage_canary_report", False, f"missing {report_path}"), {}
    try:
        rep = json.loads(report_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        return _check("stage_canary_report", False, f"invalid JSON: {e}"), {}
    metrics = rep.get("metrics") or {}
    required_zero = [
        "topology_route_flip_count",
        "row_mask_flip_count",
        "required_stages_missing",
        "bad_canary_files",
    ]
    values_ok = all(float(metrics.get(k, -1)) == 0.0 for k in required_zero)
    covered_ok = float(metrics.get("stages_covered", 0)) == 9.0
    fixtures_ok = float(metrics.get("fixtures_total", 0)) >= 27.0
    ok = (
        rep.get("schema") == "gate-report/1"
        and rep.get("gate") == "POKE-G7"
        and rep.get("passed") is True
        and values_ok
        and covered_ok
        and fixtures_ok
    )
    # Freshness: the report must be newer than every input that defines G7.
    inputs = [
        root / "pokemon-emerald-rust/crates/pp-bench/src/suites.rs",
        root / "pokemon-emerald-rust/crates/pp-types/src/situation_router.rs",
        root / "pokemon-emerald-rust/crates/pp-app/src/situation_router.rs",
    ]
    inputs += sorted((root / "pokemon-emerald-rust/fixtures/stage_canaries").glob("*.json"))
    inputs = [p for p in inputs if p.exists()]
    newest_input = max((p.stat().st_mtime for p in inputs), default=0.0)
    fresh = report_path.stat().st_mtime + 1.0 >= newest_input
    if not fresh:
        ok = False
    detail = (
        f"passed={rep.get('passed')} stages={metrics.get('stages_covered')} "
        f"fixtures={metrics.get('fixtures_total')} flips="
        f"{ {k: metrics.get(k) for k in required_zero} } fresh={fresh}"
    )
    info = {
        "static_router_parity": bool(ok),
        "full_decision_parity": False,
        "note": "POKE-G7 covers topology_route/row_mask parity only; "
        "ui_proto/sds_top1/jev_yes_no/indoor_abstain decision canaries are not yet populated",
    }
    return _check("stage_canary_report", ok, detail), info


def run_gate(root: Path, *, skip_self_tests: bool = False) -> dict:
    checks: list[dict] = []
    for rel, words in DOC_KEYWORDS.items():
        path = root / rel
        if not path.is_file():
            checks.append(_check(f"doc:{rel}", False, "missing"))
            continue
        text = path.read_text(encoding="utf-8")
        missing = [w for w in words if w not in text]
        checks.append(
            _check(
                f"doc:{rel}",
                not missing,
                "ok" if not missing else f"missing required section/keyword: {missing}",
            )
        )

    if skip_self_tests:
        checks.append(_check("self_tests", True, "skipped by --skip-self-tests"))
    else:
        for rel in SELF_TEST_SCRIPTS:
            script = root / rel
            if not script.is_file():
                checks.append(_check(f"self_test:{rel}", False, "missing script"))
                continue
            proc = subprocess.run(
                [sys.executable, str(script), "--self-test"],
                cwd=str(root),
                capture_output=True,
                text=True,
                timeout=180,
            )
            checks.append(
                _check(
                    f"self_test:{rel}",
                    proc.returncode == 0,
                    (proc.stdout + proc.stderr).strip().splitlines()[-1][:240]
                    if (proc.stdout + proc.stderr).strip()
                    else f"exit {proc.returncode}",
                )
            )

    canary_report = root / "pokemon-emerald-rust/reports/stage_canary_report.json"
    canary_check, canary_scope = _canary_check(root, canary_report)
    checks.append(canary_check)

    violations, warnings = _hardcoding_audit(root)
    checks.append(
        _check(
            "router_zero_hardcoding",
            not violations,
            "ok" if not violations else f"{len(violations)} forbidden literal(s): {violations[:3]}",
        )
    )

    # Static-only guarantees: make sure the W2 gate is armed fail-closed and
    # does not silently pass a missing slice.
    gate_script = root / "tools/distill/check_slice_non_inferiority.py"
    gate_text = gate_script.read_text(encoding="utf-8") if gate_script.is_file() else ""
    checks.append(
        _check(
            "slice_gate_fail_closed_guards",
            all(s in gate_text for s in ("empty candidate metrics", "missing candidate slice", "component mismatch")),
            "empty/missing slices and component mismatch must fail",
        )
    )

    passed = all(c["ok"] for c in checks if c["required"])
    return {
        "schema": "harness-isolation-gate/1",
        "generated_at": _now(),
        "root": str(root),
        "passed": passed,
        "summary": {
            "checks": len(checks),
            "passed": sum(1 for c in checks if c["ok"]),
            "failed": sum(1 for c in checks if not c["ok"]),
        },
        "checks": checks,
        "canary_scope": canary_scope,
        "warnings": warnings,
        "scope_note": (
            "Static harness infrastructure only. A shared model is promoted only after "
            "real per-sample slice-metrics files pass check_slice_non_inferiority.py; "
            "this report does not claim any candidate was trained or promoted."
        ),
    }


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", type=Path, default=ROOT)
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--skip-self-tests", action="store_true")
    a = ap.parse_args(argv)
    root = a.root.resolve()
    report = run_gate(root, skip_self_tests=a.skip_self_tests)
    out = a.out or (root / "pokemon-emerald-rust/reports/harness_isolation_gate.json")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    for c in report["checks"]:
        print(f"{'PASS' if c['ok'] else 'FAIL'} {c['name']}: {c['detail']}")
    print(f"passed={report['passed']} report={out}")
    return 0 if report["passed"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
