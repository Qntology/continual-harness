#!/usr/bin/env python3
"""Track D targeted replay: one dev WSL 50x server + shared JEV + one stage-run.

This is deliberately NOT the Track R runner: it writes the report and log into
the directory given by --out, and never touches frozen_model_set.json,
stage_clear_counts.json or reports/parallel/stage_XX.json.  Use it to verify a
single-stage fix (FAIL -> PASS or the predicted decision change) before a
freeze.  Results are dev-only evidence.

Example::

    python tools/dev_replay_stage.py --stage stage_02 \
        --state Emerald-GBAdvance/splits/stage_02_start.state \
        --port 8101 --jev-port 8765 --max-iters 12000 \
        --out pokemon-emerald-rust/reports/dev_replays/20261220_stage02_arena
"""
from __future__ import annotations

import argparse
import os
import shlex
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import run_parallel_stages as R  # noqa: E402

# The official runs give a stage 5,000 decisions unless its definition says otherwise. A
# replay with more hid a stage that could not make it.
OFFICIAL_MAX_ITERS = 5000


def official_cap(stage: str) -> int:
    return int(R.STAGE_BY_NAME[stage].get("max_iters", OFFICIAL_MAX_ITERS))


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--stage", default="stage_02")
    ap.add_argument("--state", required=True)
    ap.add_argument("--port", type=int, default=8101)
    ap.add_argument("--jev-port", type=int, default=8765)
    ap.add_argument("--max-iters", type=int, default=None, help="default: the official cap of the stage")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--no-jev", action="store_true")
    ap.add_argument("--watch-match", default=None)
    ap.add_argument("--shot-interval", type=float, default=0.25)
    ap.add_argument("--shot-max", type=int, default=200)
    ap.add_argument("--sds-debug-match", default=None,
                    help="widen the SDS_SCORE debug dump (PP_SDS_DEBUG_MATCH)")
    ap.add_argument("--full-state-match", default=None,
                    help="tracer: save the full /state JSON while location contains this substring")
    ap.add_argument("--full-state-pos", default=None,
                    help="tracer: x,y — also save the full /state JSON when the player is at this position")
    ap.add_argument("--save-state-pos", default=None,
                    help="tracer: x,y — POST /save_state once when the player is at this position")
    ap.add_argument("--full-state-max", type=int, default=20)
    a = ap.parse_args()
    if a.max_iters is None:
        a.max_iters = official_cap(a.stage)

    out = a.out if a.out.is_absolute() else R.ROOT / a.out
    out.mkdir(parents=True, exist_ok=True)
    stage = dict(R.STAGE_BY_NAME[a.stage])
    stage["load_state"] = a.state

    jev_proc = None
    jev_log = None
    servers = []
    worker = None
    worker_log = None
    tracer = None
    tracer_log = None
    watcher = None
    watcher_log = None
    try:
        if not a.no_jev:
            jev_proc, jev_log = R.start_jev_server(
                a.jev_port, "jev-only", "zena", out
            )
        extra_env = (
            "PP_SDS_DEBUG_MATCH=" + shlex.quote(a.sds_debug_match)
            if a.sds_debug_match
            else ""
        )
        servers = R.start_wsl_servers([a.port], a.state, out, extra_env=extra_env)
        # Read-only state/action tracer (same tool as the Track R runner) so a
        # failed interaction can be diagnosed from the recorded dialog text and
        # action sources instead of guessing from NAV_DEBUG alone.
        tracer_log = open(out / f"{a.stage}_trace.log", "w", encoding="utf-8", errors="replace")
        tracer_cmd = [
            sys.executable,
            "-u",
            str(R.ROOT / "tools" / "trace_stage_state.py"),
            "--port",
            str(a.port),
            "--out",
            str(out / f"{a.stage}_trace.jsonl"),
            "--interval",
            "0.20",
        ]
        if a.full_state_match:
            tracer_cmd += [
                "--full-state-match",
                a.full_state_match,
                "--full-state-max",
                str(a.full_state_max),
            ]
        if a.full_state_pos:
            tracer_cmd += [
                "--full-state-pos",
                a.full_state_pos,
                "--full-state-max",
                str(a.full_state_max),
            ]
        if a.save_state_pos:
            tracer_cmd += [
                "--save-state-pos",
                a.save_state_pos,
                "--save-state-out",
                str(out / f"{a.stage}_pos_{a.save_state_pos.replace(',', '_')}.state"),
            ]
        tracer = subprocess.Popen(
            tracer_cmd,
            cwd=str(R.ROOT),
            stdout=tracer_log,
            stderr=subprocess.STDOUT,
            text=True,
        )
        if a.watch_match:
            # Screenshot/state watcher for a target map: captures the visual
            # prompt (e.g. a Yes/No window the classifier may miss).
            shots_dir = out / "shots"
            shots_dir.mkdir(parents=True, exist_ok=True)
            watcher_log = open(out / "watcher.log", "w", encoding="utf-8", errors="replace")
            watcher = subprocess.Popen(
                [
                    sys.executable,
                    "-u",
                    str(R.ROOT / "tools" / "watch_and_save_state.py"),
                    "--port",
                    str(a.port),
                    "--match",
                    a.watch_match,
                    "--out",
                    str(out / "watch_target"),
                    "--shots",
                    str(shots_dir),
                    "--interval",
                    "0.4",
                    "--min-gap",
                    "60",
                    "--max-saves",
                    "1",
                    "--shot-interval",
                    str(a.shot_interval),
                    "--shot-max",
                    str(a.shot_max),
                    "--duration",
                    "3600",
                ],
                cwd=str(R.ROOT),
                stdout=watcher_log,
                stderr=subprocess.STDOUT,
                text=True,
            )
        report = out / f"{a.stage}_replay.json"
        log = out / f"{a.stage}_replay.log"
        cmd = [
            str(R.EXE_PATH),
            "stage-run",
            "--url",
            f"http://127.0.0.1:{a.port}",
            "--repo",
            str(R.ROOT),
            "--stage-name",
            a.stage,
            "--load-state",
            a.state,
            "--offset-frames",
            "0",
            "--max-iters",
            str(a.max_iters),
            "--vram-mode",
            "jev-only",
            "--jev-preset",
            "zena",
            "--rag",
            "off",
            "--report-out",
            str(report),
        ]
        if stage["target_badges"] is not None:
            cmd += ["--target-badges", str(stage["target_badges"])]
        if stage["target_champion"]:
            cmd.append("--target-champion")
        if not a.no_jev:
            cmd += ["--cognitive-url", f"http://127.0.0.1:{a.jev_port}"]
        env = dict(os.environ)
        env["PP_NAV_DEBUG"] = "1"
        if a.sds_debug_match:
            # SDS selection runs in the worker (pp-app), not in the WSL server.
            env["PP_SDS_DEBUG_MATCH"] = a.sds_debug_match
        worker_log = open(log, "w", encoding="utf-8", errors="replace")
        print(f"[DEV_REPLAY] {a.stage} port={a.port} state={a.state} out={out}", flush=True)
        worker = subprocess.Popen(
            cmd,
            cwd=str(R.ROOT),
            stdout=worker_log,
            stderr=subprocess.STDOUT,
            text=True,
            env=env,
        )
        rc = worker.wait()
        print(f"[DEV_REPLAY] stage-run rc={rc}", flush=True)
        if report.exists():
            print(report.read_text(encoding="utf-8"), flush=True)
        return rc
    finally:
        if worker is not None and worker.poll() is None:
            worker.terminate()
        if worker_log is not None:
            worker_log.close()
        if tracer is not None and tracer.poll() is None:
            tracer.terminate()
        if tracer_log is not None:
            tracer_log.close()
        if watcher is not None and watcher.poll() is None:
            watcher.terminate()
        if watcher_log is not None:
            watcher_log.close()
        R.cleanup_wsl_servers(servers)
        if jev_proc is not None:
            R.stop_processes([jev_proc])
        if jev_log is not None:
            jev_log.close()


if __name__ == "__main__":
    raise SystemExit(main())
