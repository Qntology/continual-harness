#!/usr/bin/env python3
"""Drive the Pokemon Red benchmark end to end.

  1. prerequisite check (ROM / manifest / release binary)
  2. start the Python FastAPI game server with `--game red`
  3. run `raon-pokepilot red-splits --url ... --repo .`
  4. stop the server and print the produced report path

The provided `Pokemon Red GBC.zip` is an IPS patch (not a ROM).  If
`PokemonRed-GBC/pokered.gbc` is missing this script stops with a clear
message and the exact patch command to run with a clean US ROM.

Usage:
    python tools/run_red_benchmark.py               # full run
    python tools/run_red_benchmark.py --check       # prerequisites only
    python tools/run_red_benchmark.py --stage 01_starter
    python tools/run_red_benchmark.py --server-url http://127.0.0.1:8000
    python tools/run_red_benchmark.py --offset-frames 41 --out reports/pass2.json

The game stands still while the pilot decides, so a second run with the same offset is the
same run again. Two independent passes need two offsets.
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import subprocess
import sys
import time
import urllib.error
import urllib.request

REPO = pathlib.Path(__file__).resolve().parents[1]
ROM = REPO / "PokemonRed-GBC" / "pokered.gbc"
MANIFEST = REPO / "PokemonRed-GBC" / "splits" / "red_splits.json"
EXE = REPO / "pokemon-red-rust" / "target" / "release" / "raon-pokepilot.exe"
REPORT = REPO / "pokemon-red-rust" / "reports" / "red_rom_benchmark_report.json"
SERVER_LOG = REPO / "pokemon-red-rust" / "reports" / "red_server.log"


def _health(url: str, timeout: float = 1.5) -> bool:
    try:
        with urllib.request.urlopen(url.rstrip("/") + "/health", timeout=timeout) as r:
            return r.status == 200
    except (urllib.error.URLError, TimeoutError, OSError):
        return False


def check_prereqs(verbose: bool = True) -> list[str]:
    problems: list[str] = []
    if not ROM.is_file():
        problems.append(
            "ROM missing: PokemonRed-GBC/pokered.gbc\n"
            "    The supplied 'Pokemon Red GBC.zip' contains ONLY pokered.ips (an IPS patch)\n"
            "    and README.txt -- no playable ROM.  Apply it to a clean US Pokemon Red/Blue\n"
            "    ROM that you own:\n"
            "      python tools/apply_red_ips.py --rom <clean-us-pokemon-red.gb>"
        )
    elif ROM.stat().st_size < 1024 * 1024:
        problems.append(f"ROM looks too small: {ROM.stat().st_size} bytes (expected ~1 MiB)")
    if not MANIFEST.is_file():
        problems.append(f"split manifest missing: {MANIFEST}")
    if not EXE.is_file():
        problems.append(
            f"release binary missing: {EXE}\n"
            "    build it with: cargo build --release -p pp-app (from pokemon-red-rust/)"
        )
    if verbose:
        print(f"[check] ROM      : {'OK' if ROM.is_file() else 'MISSING'} {ROM}")
        print(f"[check] manifest : {'OK' if MANIFEST.is_file() else 'MISSING'} {MANIFEST}")
        print(f"[check] binary   : {'OK' if EXE.is_file() else 'MISSING'} {EXE}")
        if MANIFEST.is_file():
            try:
                man = json.loads(MANIFEST.read_text(encoding="utf-8"))
                print(f"[check] splits   : {', '.join(s['name'] for s in man.get('splits', []))}")
            except Exception as exc:  # noqa: BLE001 - diagnostic only
                print(f"[check] manifest parse error: {exc}")
    return problems


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--port", type=int, default=8000)
    ap.add_argument("--server-url", default=None, help="use an already-running Red server")
    ap.add_argument("--stage", default=None, help="run only this split (e.g. 01_starter)")
    ap.add_argument("--max-iters", type=int, default=None, help="override manifest max_iters")
    ap.add_argument("--offset-frames", type=int, default=0,
                    help="idle frames after loading each split; changes the game's luck")
    ap.add_argument("--manifest", type=pathlib.Path, default=MANIFEST)
    ap.add_argument("--out", type=pathlib.Path, default=REPORT, help="report path")
    ap.add_argument("--save-next", action="store_true",
                    help="refresh the next split's start state after each pass")
    ap.add_argument("--check", action="store_true", help="prerequisites only, do not run")
    ap.add_argument(
        "--record-video-root",
        default=None,
        help="record one MP4 per split under this directory (turbo server frame tap)",
    )
    ap.add_argument("--timeout", type=float, default=180.0, help="server readiness timeout (s)")
    args = ap.parse_args(argv)

    problems = check_prereqs()
    if args.check:
        return 0 if not problems else 2
    if problems:
        print("\nPREREQUISITE FAILURE:", file=sys.stderr)
        for p in problems:
            print("  - " + p, file=sys.stderr)
        return 2

    server_proc: subprocess.Popen | None = None
    log_f = None
    try:
        if args.server_url:
            url = args.server_url.rstrip("/")
            if not _health(url):
                print(f"error: no healthy server at {url}", file=sys.stderr)
                return 2
        else:
            url = f"http://127.0.0.1:{args.port}"
            if _health(url):
                print(f"[server] reusing healthy server at {url}")
            else:
                SERVER_LOG.parent.mkdir(parents=True, exist_ok=True)
                log_f = open(SERVER_LOG, "w", encoding="utf-8", errors="replace")
                env = os.environ.copy()
                env["GAME_TYPE"] = "red"
                # On Windows the mgba wheel (needed only by the Emerald memory reader)
                # does not exist.  tools/red_stubs provides an import-time stub so
                # utils.state_formatter can be imported on the Red path.
                env["PYTHONPATH"] = (
                    str(REPO / "tools" / "red_stubs") + os.pathsep + str(REPO)
                )
                # The server prints emoji; cp949 consoles (this machine) crash otherwise.
                env["PYTHONUTF8"] = "1"
                env["PYTHONIOENCODING"] = "utf-8"
                if args.record_video_root:
                    video_root = pathlib.Path(args.record_video_root)
                    if not video_root.is_absolute():
                        video_root = REPO / video_root
                    env["POKE_VIDEO_ROOT"] = str(video_root)
                    server_script = REPO / "tools" / "record_server_wrapper.py"
                    server_args = ["red"]
                else:
                    server_script = REPO / "tools" / "red_fast_server.py"
                    server_args = []
                cmd = [
                    sys.executable,
                    str(server_script),
                    *server_args,
                    "--game",
                    "red",
                    "--port",
                    str(args.port),
                    "--no-ocr",
                ]
                print("[server] " + " ".join(cmd))
                server_proc = subprocess.Popen(
                    cmd,
                    cwd=str(REPO),
                    env=env,
                    stdout=log_f,
                    stderr=subprocess.STDOUT,
                )
                deadline = time.time() + args.timeout
                ready = False
                while time.time() < deadline:
                    if server_proc.poll() is not None:
                        print(
                            f"[server] exited early with code {server_proc.returncode}",
                            file=sys.stderr,
                        )
                        break
                    if _health(url):
                        ready = True
                        break
                    time.sleep(0.5)
                if not ready:
                    print(f"[server] did not become healthy; see {SERVER_LOG}", file=sys.stderr)
                    return 2
                print(f"[server] healthy at {url}")

        cmd = [
            str(EXE),
            "red-splits",
            "--url",
            url,
            "--repo",
            str(REPO),
        ]
        manifest, report = args.manifest.resolve(), args.out.resolve()
        if args.max_iters is not None:
            data = json.loads(manifest.read_text(encoding="utf-8"))
            for split in data["splits"]:
                split["max_iters"] = args.max_iters
            manifest = report.with_suffix(".manifest.json")
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text(json.dumps(data, indent=2), encoding="utf-8")
        cmd += ["--manifest", str(manifest), "--out", str(report),
                "--offset-frames", str(args.offset_frames)]
        if args.save_next:
            cmd.append("--save-next")
        if args.stage:
            cmd += ["--stage", args.stage]
        print("[bench] " + " ".join(cmd))
        started = time.time()
        rc = subprocess.call(cmd, cwd=str(REPO))
        if not report.is_file() or report.stat().st_mtime < started - 2:
            # An older report on disk used to be read out as the result of this run.
            print(f"[bench] ABORTED: no new report, exit code {rc}", file=sys.stderr)
            return rc or 2
        if report.is_file():
            print(f"[bench] report: {report}")
            try:
                rep = json.loads(report.read_text(encoding="utf-8"))
                print(
                    "[bench] summary: "
                    f"{rep.get('stages_passed')}/{rep.get('stages_total')} passed, "
                    f"all_passed={rep.get('all_passed')}, offset_frames={rep.get('offset_frames')}"
                )
            except Exception as exc:  # noqa: BLE001
                print(f"[bench] could not parse report: {exc}")
        return rc
    finally:
        if server_proc is not None and server_proc.poll() is None:
            # Ask the server loop to exit normally so the recording wrapper can
            # finalize the MP4 index (a hard terminate leaves moov unwritten).
            try:
                req = urllib.request.Request(url.rstrip("/") + "/stop", data=b"", method="POST")
                urllib.request.urlopen(req, timeout=2.0).close()
            except (urllib.error.URLError, TimeoutError, OSError):
                pass
            try:
                server_proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                server_proc.terminate()
                try:
                    server_proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    server_proc.kill()
        if log_f is not None:
            log_f.close()


if __name__ == "__main__":
    raise SystemExit(main())
