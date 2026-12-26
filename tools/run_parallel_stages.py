"""Multi-port parallel stage & cascade runner for Raon-PokePilot (Stage 1..Stage 9).

Runs multiple independent WSL 50x mGBA servers across separate loopback ports
(default: 8001..8000+workers) and launches isolated `raon-pokepilot.exe stage-run`
processes so stages after Stage 1 (Track 2) can execute and checkpoint in parallel.
"""
from __future__ import annotations

import argparse
import json
import os
import shlex
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
WSL_ROOT = "/mnt/c/Users/lp/Documents/GitHub/continual-harness"
EXE_PATH = ROOT / "pokemon-emerald-rust" / "target" / "release" / "raon-pokepilot.exe"
OUT_DIR = ROOT / "pokemon-emerald-rust" / "reports" / "parallel"
CLEAR_LEDGER = OUT_DIR / "stage_clear_counts.json"
DEFAULT_CLEAR_COUNTS: dict[str, int] = {
    "stage_01": 0,
    "stage_02": 0,
    "stage_03": 0,
    "stage_04": 0,
    "stage_05": 0,
    "stage_06": 0,
    "stage_07": 0,
    "stage_08": 0,
    "stage_09": 0,
}

# Sequential Emerald stages. Stage 01 is the full Track 2 run through the
# first badge; later stages start from their normal post-badge checkpoints.
STAGE_DEFS: list[dict[str, Any]] = [
    {
        "name": "stage_01",
        "load_state": "Emerald-GBAdvance/splits/00_init/00_init.state",
        "target_badges": 1,
        "target_champion": False,
        "save_next_state": None,
        "max_iters": 12000,
    },
    {
        "name": "stage_02",
        "load_state": "Emerald-GBAdvance/splits/stage_02_start.state",
        "target_badges": 2,
        "target_champion": False,
        "save_next_state": "Emerald-GBAdvance/splits/stage_03_start.state",
    },
    {
        "name": "stage_03",
        "load_state": "Emerald-GBAdvance/splits/stage_03_start.state",
        "target_badges": 3,
        "target_champion": False,
        "save_next_state": "Emerald-GBAdvance/splits/stage_04_start.state",
    },
    {
        "name": "stage_04",
        "load_state": "Emerald-GBAdvance/splits/stage_04_start.state",
        "target_badges": 4,
        "target_champion": False,
        "save_next_state": "Emerald-GBAdvance/splits/stage_05_start.state",
    },
    {
        "name": "stage_05",
        "load_state": "Emerald-GBAdvance/splits/stage_05_start.state",
        "target_badges": 5,
        "target_champion": False,
        "save_next_state": "Emerald-GBAdvance/splits/stage_06_start.state",
    },
    {
        "name": "stage_06",
        "load_state": "Emerald-GBAdvance/splits/stage_06_start.state",
        "target_badges": 6,
        "target_champion": False,
        "save_next_state": "Emerald-GBAdvance/splits/stage_07_start.state",
    },
    {
        "name": "stage_07",
        "load_state": "Emerald-GBAdvance/splits/stage_07_start.state",
        "target_badges": 7,
        "target_champion": False,
        "save_next_state": "Emerald-GBAdvance/splits/stage_08_start.state",
    },
    {
        "name": "stage_08",
        "load_state": "Emerald-GBAdvance/splits/stage_08_start.state",
        "target_badges": 8,
        "target_champion": False,
        "save_next_state": "Emerald-GBAdvance/splits/stage_09_start.state",
    },
    {
        "name": "stage_09",
        "load_state": "Emerald-GBAdvance/splits/stage_09_start.state",
        "target_badges": None,
        "target_champion": True,
        "save_next_state": None,
    },
]
STAGE_BY_NAME = {s["name"]: s for s in STAGE_DEFS}


def load_clear_counts() -> dict[str, int]:
    """Load persistent per-stage clear counts, seeding defaults if absent."""
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    counts = dict(DEFAULT_CLEAR_COUNTS)
    wrote = not CLEAR_LEDGER.exists()
    if CLEAR_LEDGER.exists():
        try:
            raw = json.loads(CLEAR_LEDGER.read_text(encoding="utf-8"))
            if isinstance(raw, dict):
                for k, v in raw.items():
                    counts[str(k)] = int(v)
                for k in DEFAULT_CLEAR_COUNTS:
                    if k not in raw:
                        wrote = True
        except (OSError, ValueError, TypeError):
            wrote = True
    if wrote:
        CLEAR_LEDGER.write_text(json.dumps(counts, indent=2), encoding="utf-8")
    return counts


def record_stage_clear(stage_name: str) -> int:
    """Increment and persist clear count for a cleared stage."""
    counts = load_clear_counts()
    counts[stage_name] = int(counts.get(stage_name, 0)) + 1
    CLEAR_LEDGER.write_text(json.dumps(counts, indent=2), encoding="utf-8")
    return counts[stage_name]


def _health_ok(port: int, timeout: float = 2.0) -> bool:
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=timeout) as resp:
            return resp.status == 200
    except (urllib.error.URLError, TimeoutError, OSError):
        return False


def wait_for_servers(ports: list[int], procs: list[subprocess.Popen[bytes]], timeout_s: float = 120.0) -> None:
    """Wait until every worker port responds 200 on `/health`, failing early if any server exits."""
    deadline = time.time() + timeout_s
    ready: set[int] = set()
    while len(ready) < len(ports) and time.time() < deadline:
        for port, proc in zip(ports, procs):
            if port in ready:
                continue
            if proc.poll() is not None:
                raise RuntimeError(f"WSL server on port {port} exited early with code {proc.returncode}")
            if _health_ok(port):
                ready.add(port)
                print(f"[SERVER] port {port} healthy", flush=True)
        if len(ready) < len(ports):
            time.sleep(0.5)
    missing = [p for p in ports if p not in ready]
    if missing:
        raise TimeoutError(f"Timed out waiting for WSL server health on ports {missing}")


def start_jev_server(port: int, vram_mode: str, jev_preset: str, log_dir: Path) -> tuple[subprocess.Popen[str], Any]:
    """Start one shared Vulkan `raon-pokepilot.exe jev-serve` HTTP planner process."""
    log_f = open(log_dir / f"jev_serve_{port}.log", "w", encoding="utf-8", errors="replace")
    cmd = [
        str(EXE_PATH),
        "jev-serve",
        "--repo", str(ROOT),
        "--port", str(port),
        "--vram-mode", vram_mode,
        "--jev-preset", jev_preset,
        "--rag", "off",
    ]
    proc = subprocess.Popen(cmd, cwd=str(ROOT), stdout=log_f, stderr=subprocess.STDOUT, text=True)
    deadline = time.time() + 90.0
    while time.time() < deadline:
        if proc.poll() is not None:
            log_f.close()
            raise RuntimeError(f"Shared jev-serve exited early with code {proc.returncode}")
        if _health_ok(port):
            print(f"[JEV_SERVE] shared planner healthy on port {port}", flush=True)
            return proc, log_f
        time.sleep(0.4)
    stop_processes([proc])
    log_f.close()
    raise TimeoutError(f"Timed out waiting for shared jev-serve on port {port}")


def start_wsl_servers(ports: list[int], initial_load_state: str, log_dir: Path, extra_env: str = "") -> list[tuple[int, subprocess.Popen[bytes], Any]]:
    """Spawn one 50x turbo WSL server process per loopback port."""
    servers: list[tuple[int, subprocess.Popen[bytes], Any]] = []
    for port in ports:
        log_f = open(log_dir / f"server_{port}.log", "w", encoding="utf-8", errors="replace")
        record_root = os.environ.get("POKE_VIDEO_ROOT_WSL")
        if record_root:
            server_cmd = (
                "tools/record_server_wrapper.py emerald --game emerald "
                f"--port {port} --no-ocr --load-state {initial_load_state}"
            )
            record_env = f"POKE_VIDEO_ROOT={shlex.quote(record_root)} "
        else:
            server_cmd = (
                "tools/fast_server.py "
                f"--game emerald --port {port} --no-ocr --load-state {initial_load_state}"
            )
            record_env = ""
        bash_cmd = (
            f"cd {WSL_ROOT} && PYTHONPATH=. HAS_DIRECT_OBJECTIVES=1 {extra_env} {record_env}"
            f"exec /opt/pokevenv/bin/python -u {server_cmd}"
        )
        # A server names its cache after the second it starts in, so a group started together
        # shared one milestone file and wiped it: half of the groups began without theirs.
        # One stream, because wsl.exe writes the two over each other in the log.
        bash_cmd = f"export RUN_NAME=p{port}; {bash_cmd} 2>&1"
        proc = subprocess.Popen(
            ["wsl.exe", "-d", "PokeUbuntu", "--", "bash", "-c", bash_cmd],
            stdout=log_f,
            stderr=subprocess.STDOUT,
        )
        servers.append((port, proc, log_f))
    wait_for_servers([p for p, _, _ in servers], [pr for _, pr, _ in servers])
    return servers


def stop_processes(procs: list[subprocess.Popen[Any]]) -> None:
    """Terminate and wait cleanly on a list of subprocesses."""
    for p in procs:
        if p.poll() is None:
            p.terminate()
    deadline = time.time() + 4.0
    for p in procs:
        if p.poll() is None:
            rem = max(0.1, deadline - time.time())
            try:
                p.wait(timeout=rem)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait()


def cleanup_wsl_servers(servers: list[tuple[int, subprocess.Popen[bytes], Any]]) -> None:
    """Stop local wsl.exe wrappers and ensure Linux turbo servers on our ports exit."""
    ports = [port for port, _, _ in servers]
    if ports and os.environ.get("POKE_VIDEO_ROOT_WSL"):
        # Recording servers must leave through their normal main-loop exit so
        # the MP4 moov atom and per-stage metadata are finalized.
        for port in ports:
            try:
                req = urllib.request.Request(
                    f"http://127.0.0.1:{port}/stop", data=b"", method="POST"
                )
                urllib.request.urlopen(req, timeout=2.0).close()
            except (urllib.error.URLError, TimeoutError, OSError):
                pass
        deadline = time.time() + 20.0
        while time.time() < deadline:
            if not any(_health_ok(port, timeout=0.4) for port in ports):
                break
            time.sleep(0.2)
        time.sleep(1.0)
    stop_processes([proc for _, proc, _ in servers])
    if ports:
        pat = "|".join(str(p) for p in ports)
        subprocess.run(
            [
                "wsl.exe", "-d", "PokeUbuntu", "--", "pkill", "-f",
                f"(fast_server|record_server_wrapper)\\.py.*--port ({pat})",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )
    for _, _, f in servers:
        try:
            f.close()
        except OSError:
            pass


def launch_stage_worker(
    stage: dict[str, Any],
    port: int,
    offset_frames: int,
    max_iters: int,
    vram_mode: str,
    jev_preset: str,
    cognitive_url: str | None,
    report_path: Path,
    log_path: Path,
) -> tuple[subprocess.Popen[str], Any]:
    """Spawn an isolated `raon-pokepilot.exe stage-run` worker against one server port."""
    cmd = [
        str(EXE_PATH),
        "stage-run",
        "--url", f"http://127.0.0.1:{port}",
        "--repo", str(ROOT),
        "--stage-name", stage["name"],
        "--load-state", stage["load_state"],
        "--offset-frames", str(offset_frames),
        "--max-iters", str(max_iters),
        "--vram-mode", vram_mode,
        "--jev-preset", jev_preset,
        "--rag", "off",
        "--report-out", str(report_path),
    ]
    if stage["target_badges"] is not None:
        cmd.extend(["--target-badges", str(stage["target_badges"])])
    if stage["target_champion"]:
        cmd.append("--target-champion")
    if stage["save_next_state"]:
        cmd.extend(["--save-next-state", stage["save_next_state"]])
    if cognitive_url:
        cmd.extend(["--cognitive-url", cognitive_url])
    log_f = open(log_path, "w", encoding="utf-8", errors="replace")
    proc = subprocess.Popen(cmd, cwd=str(ROOT), stdout=log_f, stderr=subprocess.STDOUT, text=True)
    return proc, log_f


def launch_state_tracer(port: int, stage_name: str) -> tuple[subprocess.Popen[str], Any]:
    """Spawn the read-only detailed state/action JSONL tracer for one stage."""
    trace_path = OUT_DIR / f"{stage_name}_trace.jsonl"
    trace_log = OUT_DIR / f"{stage_name}_trace.log"
    try:
        trace_path.unlink()
    except FileNotFoundError:
        pass
    log_f = open(trace_log, "w", encoding="utf-8", errors="replace")
    proc = subprocess.Popen(
        [
            sys.executable,
            "-u",
            str(ROOT / "tools" / "trace_stage_state.py"),
            "--port",
            str(port),
            "--out",
            str(trace_path),
            "--interval",
            "0.20",
        ],
        cwd=str(ROOT),
        stdout=log_f,
        stderr=subprocess.STDOUT,
        text=True,
    )
    return proc, log_f


def read_report_safe(path: Path) -> dict[str, Any] | None:
    if not path.exists():
        return None
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None


WATCHDOG_LOG = OUT_DIR / "watchdog.jsonl"


def _tail_lines(path: Path, max_bytes: int = 131072) -> list[str]:
    try:
        with path.open("rb") as f:
            f.seek(0, 2)
            size = f.tell()
            f.seek(max(0, size - max_bytes))
            return f.read().decode("utf-8", errors="replace").splitlines()
    except OSError:
        return []


def _party_signature(party: Any) -> tuple[Any, ...]:
    out: list[tuple[Any, ...]] = []
    if isinstance(party, list):
        for p in party:
            if isinstance(p, dict):
                out.append(
                    (
                        p.get("species"),
                        p.get("level"),
                        p.get("hp"),
                        p.get("max_hp"),
                        p.get("status"),
                        tuple(p.get("moves") or []),
                        tuple(p.get("move_pp") or []),
                    )
                )
    return tuple(out)


def _inventory_signature(inv: Any) -> tuple[Any, ...]:
    out: list[tuple[Any, ...]] = []
    if isinstance(inv, dict):
        for pocket, items in inv.items():
            if isinstance(items, list):
                for item in items:
                    if isinstance(item, dict):
                        out.append((pocket, item.get("name"), item.get("quantity")))
    return tuple(sorted(out, key=lambda x: (str(x[0]), str(x[1]))))


def trace_progress_signature(state: dict[str, Any]) -> tuple[Any, ...]:
    """Meaningful progress signature; position is deliberately excluded."""
    badges = state.get("badges")
    return (
        state.get("location"),
        state.get("money"),
        tuple(str(b) for b in badges) if isinstance(badges, list) else str(badges),
        bool(state.get("in_battle")),
        str(state.get("dialog") or ""),
        _party_signature(state.get("party")),
        _inventory_signature(state.get("inventory")),
    )


def trace_position_signature(state: dict[str, Any]) -> tuple[Any, ...]:
    pos = state.get("position") or {}
    return (state.get("location"), pos.get("x"), pos.get("y"))


def latest_trace_snapshot(stage_name: str) -> tuple[dict[str, Any] | None, list[dict[str, Any]]]:
    lines = _tail_lines(OUT_DIR / f"{stage_name}_trace.jsonl")
    state: dict[str, Any] | None = None
    actions: list[dict[str, Any]] = []
    for line in reversed(lines):
        try:
            rec = json.loads(line)
        except json.JSONDecodeError:
            continue
        if rec.get("kind") == "state" and state is None:
            state = rec.get("state") or {}
        elif rec.get("kind") == "action" and isinstance(rec.get("action"), dict):
            actions.append(rec["action"])
    actions.reverse()
    return state, actions[-40:]


def watchdog_check(item: dict[str, Any], timeout_s: float, now: float | None = None) -> str | None:
    """Return a stop reason when a stage is clearly stuck, else None.

    Conservative rules:
    - Never stop during battle or non-empty dialog.
    - Any meaningful state change (party/HP/PP/items/money/badges/dialog) resets the timer.
    - After the timeout, stop only if the agent is confined to <=3 positions or repeats one
      action signature at least 12 times. Broad exploration is allowed to continue.
    """
    now = time.time() if now is None else now
    if now - float(item.get("wd_last_check", 0.0)) < 1.0:
        return None
    item["wd_last_check"] = now
    state, actions = latest_trace_snapshot(item["stage"])
    if state is None:
        return None
    if state.get("in_battle") or str(state.get("dialog") or "").strip():
        item["wd_last_progress"] = now
        item["wd_progress_sig"] = None
        item["wd_positions"] = []
        return None

    progress = trace_progress_signature(state)
    if item.get("wd_progress_sig") != progress:
        item["wd_progress_sig"] = progress
        item["wd_last_progress"] = now
        item["wd_positions"] = []

    pos = trace_position_signature(state)
    if item.get("wd_last_pos") != pos:
        item["wd_last_pos"] = pos
        item.setdefault("wd_positions", []).append((now, pos))
        item["wd_positions"] = item["wd_positions"][-32:]

    if actions:
        a = actions[-1]
        asig = (
            a.get("source"),
            a.get("button"),
            json.dumps(a.get("start_pos"), sort_keys=True, ensure_ascii=False),
        )
        if asig == item.get("wd_last_action_sig"):
            item["wd_repeat_actions"] = int(item.get("wd_repeat_actions", 0)) + 1
        else:
            item["wd_last_action_sig"] = asig
            item["wd_repeat_actions"] = 1

    if now - float(item.get("wd_last_progress", now)) < timeout_s:
        return None

    window_s = min(timeout_s, 60.0)
    recent_positions = {
        p for t, p in item.get("wd_positions", []) if now - t <= window_s
    }
    repeats = int(item.get("wd_repeat_actions", 0))
    xs = [p[1] for p in recent_positions if isinstance(p[1], int)]
    ys = [p[2] for p in recent_positions if isinstance(p[2], int)]
    same_map = len({p[0] for p in recent_positions}) == 1
    local_bbox = (
        same_map
        and bool(xs)
        and bool(ys)
        and (max(xs) - min(xs)) <= 12
        and (max(ys) - min(ys)) <= 12
    )
    action_counts: dict[tuple[Any, Any], int] = {}
    for a in actions:
        key = (a.get("source"), a.get("button"))
        action_counts[key] = action_counts.get(key, 0) + 1
    dominant_action, dominant_count = max(
        action_counts.items(), key=lambda kv: kv[1], default=((None, None), 0)
    )
    if len(recent_positions) <= 3 or local_bbox or repeats >= 12:
        return (
            f"no_progress_{int(timeout_s)}s positions={len(recent_positions)} "
            f"bbox={local_bbox} action={dominant_action} dominant={dominant_count} "
            f"repeats={repeats}"
        )
    return None


def record_watchdog_stop(item: dict[str, Any], reason: str) -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    rec = {
        "ts": time.time(),
        "stage": item["stage"],
        "reason": reason,
        "action": "terminate_stage",
    }
    with WATCHDOG_LOG.open("a", encoding="utf-8") as f:
        f.write(json.dumps(rec, ensure_ascii=False) + "\n")


def run_cascade_mode(args: argparse.Namespace, ports: list[int]) -> int:
    """Race parallel RNG-offset workers per stage and cascade forward on each clear."""
    start_idx = next((i for i, s in enumerate(STAGE_DEFS) if s["name"] == args.start_stage), None)
    if start_idx is None:
        raise ValueError(f"Unknown start stage {args.start_stage!r}; choose from {list(STAGE_BY_NAME)}")
    offsets = [int(x.strip()) for x in args.offsets.split(",") if x.strip()]
    if not offsets:
        raise ValueError("No valid RNG offsets supplied")
    while len(offsets) < len(ports):
        offsets.append(offsets[-1] + 6)
    offsets = offsets[: len(ports)]

    first_state = STAGE_DEFS[start_idx]["load_state"]
    if not (ROOT / first_state).exists():
        raise FileNotFoundError(f"Missing initial state file: {ROOT / first_state}")

    servers = start_wsl_servers(ports, first_state, OUT_DIR)
    stage_summaries: list[dict[str, Any]] = []
    t_all = time.time()
    try:
        for stage in STAGE_DEFS[start_idx:]:
            st_file = ROOT / stage["load_state"]
            if not st_file.exists():
                print(f"[CASCADE] stopping before {stage['name']}: missing {stage['load_state']}", flush=True)
                break
            print(
                f"[CASCADE] starting {stage['name']} on ports={ports} offsets={offsets} state={stage['load_state']}",
                flush=True,
            )
            active: list[dict[str, Any]] = []
            for port, off in zip(ports, offsets):
                rep = OUT_DIR / f"{stage['name']}_p{port}_off{off}.json"
                log = OUT_DIR / f"{stage['name']}_p{port}_off{off}.log"
                if rep.exists():
                    rep.unlink()
                proc, lf = launch_stage_worker(
                    stage, port, off, args.max_iters, args.vram_mode, args.jev_preset, args.cognitive_url, rep, log
                )
                active.append({"port": port, "off": off, "proc": proc, "log_f": lf, "rep": rep, "done": False})

            winner: dict[str, Any] | None = None
            t_stage = time.time()
            try:
                while True:
                    for w in active:
                        if w["done"]:
                            continue
                        rc = w["proc"].poll()
                        if rc is not None:
                            w["done"] = True
                            w["rc"] = rc
                            w["data"] = read_report_safe(w["rep"])
                            passed = rc == 0 and bool(w["data"] and w["data"].get("passed"))
                            print(
                                f"[CASCADE] {stage['name']} worker port={w['port']} off={w['off']}f exited rc={rc} passed={passed}",
                                flush=True,
                            )
                            if passed and winner is None:
                                winner = w["data"]
                                if args.stop_after_first_clear:
                                    break
                    if (winner is not None and args.stop_after_first_clear) or all(w["done"] for w in active):
                        break
                    time.sleep(1.0)
            finally:
                stop_processes([w["proc"] for w in active])
                for w in active:
                    try:
                        w["log_f"].close()
                    except OSError:
                        pass

            stage_wall = round(time.time() - t_stage, 2)
            cleared = winner is not None
            stage_summaries.append({
                "stage": stage["name"],
                "cleared": cleared,
                "stage_wall_clock_s": stage_wall,
                "winner": winner,
                "worker_reports": [w.get("data") for w in active if w.get("data") is not None],
            })
            summary = {
                "schema": "parallel-cascade-summary/1",
                "ports": ports,
                "offsets": offsets,
                "total_wall_clock_s": round(time.time() - t_all, 2),
                "stages": stage_summaries,
            }
            (OUT_DIR / "cascade_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
            if not cleared:
                print(f"[CASCADE] HALT: no worker cleared {stage['name']}", flush=True)
                return 1
            if stage["save_next_state"] and not (ROOT / stage["save_next_state"]).exists():
                print(f"[CASCADE] HALT: next state not written: {stage['save_next_state']}", flush=True)
                return 1
    finally:
        cleanup_wsl_servers(servers)
    return 0


def run_stages_mode(args: argparse.Namespace, ports: list[int]) -> int:
    """Execute distinct existing stages in parallel across the worker server pool."""
    req = [s.strip() for s in args.stages.split(",") if s.strip()]
    counts = load_clear_counts()
    thresh = int(getattr(args, "exclude_cleared", 0) or 0)
    excluded = [nm for nm in req if thresh > 0 and counts.get(nm, 0) >= thresh]
    eligible = [nm for nm in req if nm not in excluded]
    stages = [STAGE_BY_NAME[nm] for nm in eligible if nm in STAGE_BY_NAME and (ROOT / STAGE_BY_NAME[nm]["load_state"]).exists()]
    missing = [nm for nm in eligible if nm not in STAGE_BY_NAME or not (ROOT / STAGE_BY_NAME[nm]["load_state"]).exists()]
    print(f"[STAGES] clear_counts={counts}", flush=True)
    if excluded:
        print(f"[STAGES] excluding sealed (>= {thresh} clears): {excluded}", flush=True)
    if missing:
        print(f"[STAGES] skipping stages without .state checkpoint: {missing}", flush=True)
    if not stages:
        if excluded and not missing:
            print(f"[STAGES] all requested stages already have >= {thresh} clears!", flush=True)
            return 0
        print("[STAGES] no runnable stages found", file=sys.stderr)
        return 1
    print(f"[STAGES] active stages: {[s['name'] for s in stages]}", flush=True)

    active_ports = ports[: len(stages)]
    servers = start_wsl_servers(active_ports, stages[0]["load_state"], OUT_DIR)
    pending = list(stages)
    running: dict[int, dict[str, Any]] = {}
    results: list[dict[str, Any]] = []
    t_all = time.time()
    try:
        while pending or running:
            for port in active_ports:
                if port not in running and pending:
                    st = pending.pop(0)
                    st_run = dict(st)
                    st_run["save_next_state"] = f"pokemon-emerald-rust/reports/parallel/cleared_{st['name']}.state"
                    rep = OUT_DIR / f"{st['name']}.json"
                    log = OUT_DIR / f"{st['name']}.log"
                    if rep.exists():
                        rep.unlink()
                    proc, lf = launch_stage_worker(
                        st_run,
                        port,
                        0,
                        int(st_run.get("max_iters", args.max_iters)),
                        args.vram_mode,
                        args.jev_preset,
                        args.cognitive_url,
                        rep,
                        log,
                    )
                    tracer_proc, tracer_log = launch_state_tracer(port, st["name"])
                    running[port] = {
                        "stage": st["name"],
                        "proc": proc,
                        "log_f": lf,
                        "rep": rep,
                        "tracer_proc": tracer_proc,
                        "tracer_log": tracer_log,
                        "wd_last_check": 0.0,
                        "wd_last_progress": time.time(),
                        "wd_progress_sig": None,
                        "wd_positions": [],
                        "wd_last_pos": None,
                        "wd_last_action_sig": None,
                        "wd_repeat_actions": 0,
                        "auto_stopped": False,
                        "stall_reason": None,
                    }
                    print(f"[STAGES] launched {st['name']} on port {port} (trace=on)", flush=True)

            watchdog_s = float(getattr(args, "watchdog_seconds", 180) or 0)
            if watchdog_s > 0:
                for item in running.values():
                    if item["proc"].poll() is not None or item.get("auto_stopped"):
                        continue
                    reason = watchdog_check(item, watchdog_s)
                    if reason:
                        item["auto_stopped"] = True
                        item["stall_reason"] = reason
                        record_watchdog_stop(item, reason)
                        print(
                            f"[WATCHDOG] {item['stage']} terminate: {reason}",
                            flush=True,
                        )
                        stop_processes([item["proc"]])

            finished_ports: list[int] = []
            for port, item in running.items():
                rc = item["proc"].poll()
                if rc is not None:
                    finished_ports.append(port)
                    try:
                        item["log_f"].close()
                    except OSError:
                        pass
                    stop_processes([item["tracer_proc"]])
                    try:
                        item["tracer_log"].close()
                    except OSError:
                        pass
                    data = read_report_safe(item["rep"])
                    ok = rc == 0 and bool(data and data.get("passed"))
                    if ok:
                        new_cnt = record_stage_clear(item["stage"])
                        print(
                            f"[STAGES] {item['stage']} (port {port}) finished rc={rc} passed={ok} clears={new_cnt}/{thresh}",
                            flush=True,
                        )
                    else:
                        print(f"[STAGES] {item['stage']} (port {port}) finished rc={rc} passed={ok}", flush=True)
                    results.append(
                        {
                            "stage": item["stage"],
                            "port": port,
                            "rc": rc,
                            "passed": ok,
                            "auto_stopped": bool(item.get("auto_stopped")),
                            "stall_reason": item.get("stall_reason"),
                            "report": data,
                        }
                    )
            for p in finished_ports:
                del running[p]
            if pending or running:
                time.sleep(0.5)
    finally:
        stop_processes([v["proc"] for v in running.values()])
        stop_processes([v["tracer_proc"] for v in running.values()])
        for v in running.values():
            try:
                v["log_f"].close()
            except OSError:
                pass
            try:
                v["tracer_log"].close()
            except OSError:
                pass
        cleanup_wsl_servers(servers)

    all_ok = len(results) == len(stages) and all(r["passed"] for r in results)
    summary = {
        "schema": "parallel-stages-summary/1",
        "stages_passed": sum(1 for r in results if r["passed"]),
        "stages_total": len(stages),
        "all_passed": all_ok,
        "auto_stopped": sum(1 for r in results if r.get("auto_stopped")),
        "total_wall_clock_s": round(time.time() - t_all, 2),
        "clear_counts": load_clear_counts(),
        "results": results,
    }
    (OUT_DIR / "stages_summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    return 0 if all_ok else 1


def main() -> int:
    ap = argparse.ArgumentParser(description="Multi-port parallel stage & cascade runner for Emerald Stage 1..9")
    ap.add_argument("--mode", choices=["stages", "cascade"], default="cascade")
    ap.add_argument("--stages", default=",".join(s["name"] for s in STAGE_DEFS))
    ap.add_argument("--start-stage", default="stage_02")
    ap.add_argument("--offsets", default="0,7,19")
    ap.add_argument("--workers", type=int, default=3)
    ap.add_argument("--base-port", type=int, default=8001)
    ap.add_argument("--stop-after-first-clear", action="store_true")
    ap.add_argument("--max-iters", type=int, default=25000)
    ap.add_argument("--vram-mode", default="jev-only")
    ap.add_argument("--jev-preset", default="zena")
    ap.add_argument("--cognitive-url", default=None)
    ap.add_argument("--jev-port", type=int, default=8765)
    ap.add_argument("--shared-jev", choices=["auto", "on", "off"], default="auto")
    ap.add_argument(
        "--watchdog-seconds",
        type=int,
        default=0,
        help="Optional automatic stall stopper; 0 disables it (default). Manual periodic review is preferred.",
    )
    ap.add_argument("--exclude-cleared", type=int, default=2)
    ap.add_argument(
        "--record-video-root",
        default=None,
        help="WSL-visible output directory for per-stage MP4 recording (frame tap)",
    )
    args = ap.parse_args()
    if args.record_video_root:
        os.environ["POKE_VIDEO_ROOT_WSL"] = args.record_video_root

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    if not EXE_PATH.exists():
        raise FileNotFoundError(f"Missing binary: {EXE_PATH}")
    ports = [args.base_port + i for i in range(max(1, args.workers))]
    use_shared_jev = (
        args.cognitive_url is None
        and (args.shared_jev == "on" or (args.shared_jev == "auto" and len(ports) >= 4))
    )
    jev_pair: tuple[subprocess.Popen[str], Any] | None = None
    try:
        if use_shared_jev:
            jev_pair = start_jev_server(args.jev_port, args.vram_mode, args.jev_preset, OUT_DIR)
            args.cognitive_url = f"http://127.0.0.1:{args.jev_port}"
        if args.mode == "cascade":
            return run_cascade_mode(args, ports)
        return run_stages_mode(args, ports)
    finally:
        if jev_pair is not None:
            stop_processes([jev_pair[0]])
            try:
                jev_pair[1].close()
            except OSError:
                pass


if __name__ == "__main__":
    raise SystemExit(main())
