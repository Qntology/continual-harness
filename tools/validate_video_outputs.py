#!/usr/bin/env python3
"""Check the finished videos: every one decodes to the end, lasts as long as planned and has its chapters.

Run before the intermediate files are removed; it reads videos/pokemon_<game>/<lang>/edit_manifest.json.
"""
from __future__ import annotations

import json
import re
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import imageio_ffmpeg

from edit_stage_videos import GAMES, ROOT, canvas_size


def check(job: tuple[str, str, str, dict]) -> bool:
    game, lang, kind, manifest = job
    path, planned = Path(manifest[f"{kind}_video"]), float(manifest[f"{kind}_duration_s"])
    problems = []
    proc = subprocess.run(
        [imageio_ffmpeg.get_ffmpeg_exe(), "-hide_banner", "-nostdin", "-threads", "2", "-i", str(path), "-f", "null", "-"],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    text = proc.stderr
    if proc.returncode or re.search(r"error|invalid|corrupt", text, re.I):
        problems.append("decode error")
    # The last progress line is what was really decoded, not what the header claims.
    times = re.findall(r"time=(\d+):(\d+):([\d.]+)", text)
    seconds = int(times[-1][0]) * 3600 + int(times[-1][1]) * 60 + float(times[-1][2]) if times else 0.0
    if abs(seconds - planned) > 2.0:
        problems.append(f"lasts {seconds:.1f}s, planned {planned:.1f}s")
    # ffmpeg lists the chapters again for its output.
    chapters, wanted = len(re.findall(r"Chapter #", text.split("Output #0")[0])), len(GAMES[game]["stages"])
    if chapters != wanted:
        problems.append(f"{chapters} chapters, wanted {wanted}")
    if "{}x{}".format(*canvas_size(game)) not in text:
        problems.append("wrong picture size")
    print(f"{'FAIL' if problems else 'OK':<5}{path.name}  {seconds:.1f}s  {chapters} chapters  {'; '.join(problems)}", flush=True)
    return not problems


def main() -> int:
    jobs = []
    missing = False
    for game in GAMES:
        for lang in ("ko", "en"):
            path = ROOT / "videos" / f"pokemon_{game}" / lang / "edit_manifest.json"
            if not path.is_file():
                print(f"FAIL {game}/{lang}: not edited yet")
                missing = True
                continue
            manifest = json.loads(path.read_text(encoding="utf-8"))
            jobs += [(game, lang, kind, manifest) for kind in ("full", "highlight")]
    with ThreadPoolExecutor(max_workers=4) as pool:
        results = list(pool.map(check, jobs))
    return 0 if results and all(results) and not missing else 1


if __name__ == "__main__":
    raise SystemExit(main())
