#!/usr/bin/env python3
"""Create chaptered per-game stage videos from the turbo recordings.

Raw recordings are read from videos/pokemon_<game>/stages (see
record_server_wrapper.py). Outputs, one language per call (--lang ko|en):
  videos/Pokemon_<Game>_Full_<lang>.mp4        every recorded frame of every stage
  videos/Pokemon_<Game>_Highlights_<lang>.mp4  short scenes of each stage and its ending
No cards: both open and end on gameplay. The stage name is in a caption bar under the
picture, and every stage has a chapter marker. Intermediate files go to videos/pokemon_<game>/<lang>.
"""
from __future__ import annotations

import argparse
import json
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Any

import imageio_ffmpeg
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
FPS = 30
CAPTION_HEIGHT = 56

GAMES: dict[str, dict[str, Any]] = {
    "red": {
        "display": "POKÉMON RED",
        "display_ko": "포켓몬스터 레드",
        "short": "Red",
        "accent": "#ef4444",
        "accent2": "#fbbf24",
        "size": (960, 864),
        "playback_fps": 30,  # a Red step is about three button presses, one frame each
        "report": ROOT / "pokemon-red-rust/reports/red_rom_benchmark_report.json",
        "stages": [
            ("00_init", "태초마을 · 첫 포켓몬"),
            ("01_starter", "회색시티 · 회색배지"),
            ("03_cerulean", "블루시티 · 블루배지"),
            ("04_vermilion", "갈색시티 · 오렌지배지"),
            ("05_lavender", "보라타운 · 돌산터널 돌파"),
            ("06_celadon", "무지개시티 · 무지개배지"),
            ("07_fuchsia", "연분홍시티 · 핑크배지"),
            ("08_saffron", "노랑시티 · 골드배지"),
            ("09_cinnabar", "홍련섬 · 진홍색배지"),
            ("10_viridian", "상록시티 · 그린배지"),
            ("11_league", "포켓몬리그 · 챔피언"),
        ],
        "stages_en": [
            ("00_init", "Pallet Town · Starter Acquired"),
            ("01_starter", "Pewter City · Boulder Badge"),
            ("03_cerulean", "Cerulean City · Cascade Badge"),
            ("04_vermilion", "Vermilion City · Thunder Badge"),
            ("05_lavender", "Lavender Town · Rock Tunnel Cleared"),
            ("06_celadon", "Celadon City · Rainbow Badge"),
            ("07_fuchsia", "Fuchsia City · Soul Badge"),
            ("08_saffron", "Saffron City · Marsh Badge"),
            ("09_cinnabar", "Cinnabar Island · Volcano Badge"),
            ("10_viridian", "Viridian City · Earth Badge"),
            ("11_league", "Pokémon League · Champion"),
        ],
    },
    "emerald": {
        "display": "POKÉMON EMERALD",
        "display_ko": "포켓몬스터 에메랄드",
        "short": "Emerald",
        "accent": "#10b981",
        "accent2": "#6ee7b7",
        "size": (960, 640),
        "playback_fps": 15,
        "report": ROOT / "pokemon-emerald-rust/reports/parallel",
        "stages": [
            ("stage_01", "금탄도시 · 스톤배지"),
            ("stage_02", "무로마을 · 너클배지"),
            ("stage_03", "보라시티 · 다이너모배지"),
            ("stage_04", "용암마을 · 히트배지"),
            ("stage_05", "등화도시 · 밸런스배지"),
            ("stage_06", "검방울시티 · 페더배지"),
            ("stage_07", "이끼시티 · 마인드배지"),
            ("stage_08", "루네시티 · 레인배지"),
            ("stage_09", "포켓몬리그 · 챔피언"),
        ],
        "stages_en": [
            ("stage_01", "Rustboro City · Stone Badge"),
            ("stage_02", "Dewford Town · Knuckle Badge"),
            ("stage_03", "Mauville City · Dynamo Badge"),
            ("stage_04", "Lavaridge Town · Heat Badge"),
            ("stage_05", "Petalburg City · Balance Badge"),
            ("stage_06", "Fortree City · Feather Badge"),
            ("stage_07", "Mossdeep City · Mind Badge"),
            ("stage_08", "Sootopolis City · Rain Badge"),
            ("stage_09", "Pokémon League · Champion"),
        ],
    },
}

# Words in the caption bar and the video title that are not stage names.
TEXT: dict[str, dict[str, str]] = {
    "ko": {"steps": "{n:,}스텝", "full": "전체 영상", "highlights": "하이라이트"},
    "en": {"steps": "{n:,} STEPS", "full": "FULL VIDEO", "highlights": "HIGHLIGHTS"},
}

FONT_BOLD = [
    r"C:\Windows\Fonts\malgunbd.ttf",
    r"C:\Windows\Fonts\arialbd.ttf",
    r"C:\Windows\Fonts\malgun.ttf",
]
FONT_REG = [
    r"C:\Windows\Fonts\malgun.ttf",
    r"C:\Windows\Fonts\arial.ttf",
]


def font(size: int, bold: bool = False) -> ImageFont.FreeTypeFont:
    for candidate in FONT_BOLD if bold else FONT_REG:
        if Path(candidate).is_file():
            return ImageFont.truetype(candidate, size=size)
    return ImageFont.load_default()


def fmt_duration(seconds: float) -> str:
    seconds = max(0, int(round(seconds)))
    h, rem = divmod(seconds, 3600)
    m, s = divmod(rem, 60)
    return f"{h}:{m:02d}:{s:02d}" if h else f"{m}:{s:02d}"


def load_stats(report_path: Path) -> dict[str, dict[str, Any]]:
    """Per-stage results from one report file, or from every report in a directory."""
    files = sorted(report_path.glob("*.json")) if report_path.is_dir() else [report_path]
    out: dict[str, dict[str, Any]] = {}
    for path in files:
        try:
            raw = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        if not isinstance(raw, dict):
            continue
        # Red writes a list of splits, Emerald one file per stage.
        rows = raw.get("stages") if isinstance(raw.get("stages"), list) else [raw]
        for rec in rows:
            if isinstance(rec, dict) and rec.get("passed") is True and isinstance(rec.get("stage"), str):
                out[rec["stage"]] = rec
    return out


def canvas_size(game: str) -> tuple[int, int]:
    """Game picture plus the caption bar under it."""
    w, h = GAMES[game]["size"]
    return w, h + CAPTION_HEIGHT


def display_name(game: str, lang: str) -> str:
    return GAMES[game]["display_ko" if lang == "ko" else "display"]


def make_caption(game: str, left: str, right: str, dest: Path) -> Path:
    cfg = GAMES[game]
    w = cfg["size"][0]
    img = Image.new("RGB", (w, CAPTION_HEIGHT), "#080d18")
    draw = ImageDraw.Draw(img)
    draw.rectangle((0, 0, w, 3), fill=cfg["accent"])
    draw.text((20, CAPTION_HEIGHT // 2 + 1), left, font=font(24, True), fill="#f8fafc", anchor="lm")
    draw.text((w - 20, CAPTION_HEIGHT // 2 + 1), right, font=font(18, False), fill="#94a3b8", anchor="rm")
    img.save(dest)
    return dest


def run(cmd: list[str], log_path: Path) -> None:
    with log_path.open("a", encoding="utf-8", errors="replace") as log:
        log.write("\n$ " + subprocess.list2cmdline(cmd) + "\n")
        proc = subprocess.run(cmd, stdout=log, stderr=subprocess.STDOUT)
    if proc.returncode:
        raise RuntimeError(f"ffmpeg failed ({proc.returncode}); see {log_path}")


def highlight_windows(duration: float, scenes: int, scene_s: float, finale_s: float) -> list[tuple[float, float]]:
    """Evenly spread scenes followed by the uncut ending, in recording seconds."""
    finale = max(0.0, duration - finale_s)
    if finale <= scenes * scene_s:
        return [(max(0.0, duration - finale_s - scenes * scene_s), duration)]
    gap = finale / scenes
    out = [(i * gap + (gap - scene_s) / 2, i * gap + (gap + scene_s) / 2) for i in range(scenes)]
    return out + [(finale, duration)]


def encode_stage(
    ffmpeg: str,
    raw: Path,
    caption: Path,
    out: Path,
    size: tuple[int, int],
    playback_fps: int,
    windows: list[tuple[float, float]] | None,
    log: Path,
) -> None:
    """The whole recording, or only the given parts of it, with the caption bar below."""
    w, h = size
    tmp = out.with_suffix(".tmp.mp4")
    if windows is None:
        cut = "[0:v]null[raw];"
    else:
        n = len(windows)
        cut = f"[0:v]split={n}" + "".join(f"[s{i}]" for i in range(n)) + ";"
        cut += "".join(
            f"[s{i}]trim=start={a:.3f}:end={b:.3f},setpts=PTS-STARTPTS[c{i}];" for i, (a, b) in enumerate(windows)
        )
        cut += "".join(f"[c{i}]" for i in range(n)) + f"concat=n={n}:v=1:a=0[raw];"
    filt = (
        f"{cut}"
        f"[raw]scale={w}:{h}:flags=neighbor,fps={FPS},pad={w}:{h + CAPTION_HEIGHT}:0:0[p];"
        f"[p][1:v]overlay=0:{h}:shortest=1,format=yuv420p,setsar=1[out]"
    )
    run(
        [
            ffmpeg, "-y", "-v", "error", "-r", str(playback_fps), "-i", str(raw),
            "-framerate", str(FPS), "-loop", "1", "-i", str(caption),
            "-filter_complex", filt, "-map", "[out]", "-an", "-c:v", "libx264",
            "-preset", "veryfast", "-crf", "18", "-r", str(FPS), "-threads", "3",
            "-movflags", "+faststart", str(tmp),
        ],
        log,
    )
    tmp.replace(out)


def ffmetadata(path: Path, title: str, chapters: list[tuple[int, int, str]]) -> None:
    lines = ["FFMETADATA1", f"title={title}", "artist=Continual Harness", ""]
    for start, end, name in chapters:
        lines += ["[CHAPTER]", "TIMEBASE=1/1000", f"START={start}", f"END={end}", f"title={name}", ""]
    path.write_text("\n".join(lines), encoding="utf-8")


def concat_with_chapters(
    ffmpeg: str,
    clips: list[Path],
    out: Path,
    work: Path,
    title: str,
    chapters: list[tuple[int, int, str]],
    log: Path,
) -> None:
    listing = work / f"{out.stem}_concat.txt"
    listing.write_text(
        "\n".join("file '" + str(p).replace("'", "'\\''") + "'" for p in clips) + "\n",
        encoding="utf-8",
    )
    metadata = work / f"{out.stem}_metadata.txt"
    ffmetadata(metadata, title, chapters)
    tmp = out.with_suffix(".tmp.mp4")
    run(
        [
            ffmpeg, "-y", "-v", "error", "-f", "concat", "-safe", "0", "-i", str(listing),
            "-f", "ffmetadata", "-i", str(metadata), "-map", "0:v:0", "-map_metadata", "1",
            "-map_chapters", "1", "-c", "copy", "-movflags", "+faststart", str(tmp),
        ],
        log,
    )
    tmp.replace(out)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("game", choices=sorted(GAMES))
    ap.add_argument("--source", type=Path, default=None, help="raw recording directory")
    ap.add_argument("--report", type=Path, default=None, help="clear report JSON, or a directory of them")
    ap.add_argument("--out-dir", type=Path, default=ROOT / "videos")
    ap.add_argument("--highlight-scenes", type=int, default=5, help="scenes per stage before the ending")
    ap.add_argument("--scene-seconds", type=float, default=3.0)
    ap.add_argument("--finale-seconds", type=float, default=22.0, help="uncut ending of each stage")
    ap.add_argument("--jobs", type=int, default=3, help="stages encoded at the same time")
    ap.add_argument("--lang", choices=["ko", "en"], default="ko")
    ap.add_argument("--force", action="store_true")
    args = ap.parse_args()

    cfg = GAMES[args.game]
    text = TEXT[args.lang]
    source_root = (args.source or (ROOT / "videos" / f"pokemon_{args.game}")).resolve()
    root = source_root / args.lang
    recorded = ROOT / "videos" / "_source_reports" / args.game
    report = args.report or (recorded if recorded.is_dir() else cfg["report"])
    stage_out, highlight_out, work = root / "full", root / "highlights", root / "work"
    for d in (stage_out, highlight_out, work, args.out_dir):
        d.mkdir(parents=True, exist_ok=True)
    log = root / "edit_ffmpeg.log"
    if args.force and log.exists():
        log.unlink()
    ffmpeg = imageio_ffmpeg.get_ffmpeg_exe()
    stats = load_stats(report)
    name = display_name(args.game, args.lang)

    stage_defs = cfg["stages_en" if args.lang == "en" else "stages"]
    items: list[dict[str, Any]] = []
    for index, (stage_id, subtitle) in enumerate(stage_defs, 1):
        raw = source_root / "stages" / f"{stage_id}.mp4"
        sidecar = raw.with_suffix(".json")
        if not raw.is_file() or not sidecar.is_file():
            raise FileNotFoundError(f"missing completed recording: {raw} / {sidecar}")
        if stage_id not in stats:
            raise RuntimeError(f"no passed report for {stage_id} in {report}")
        meta = json.loads(sidecar.read_text(encoding="utf-8"))
        duration = int(meta.get("frames") or 0) / cfg["playback_fps"]
        if duration <= 0:
            raise RuntimeError(f"recording has no frames: {raw}")
        windows = highlight_windows(duration, args.highlight_scenes, args.scene_seconds, args.finale_seconds)
        items.append({
            "index": index, "id": stage_id, "subtitle": subtitle, "raw": raw, "windows": windows,
            "full": duration,
            "highlight": sum(b - a for a, b in windows),
        })
    total = len(items)

    def build(item: dict[str, Any]) -> None:
        stage_id = item["id"]
        left = f"{item['index']} / {total}   {item['subtitle']}"
        for kind, folder, windows in (
            ("full", stage_out, None),
            ("highlights", highlight_out, item["windows"]),
        ):
            out = folder / f"{stage_id}.mp4"
            if out.exists() and not args.force:
                continue
            right = text["steps"].format(n=int(stats[stage_id]["steps"]))
            caption = make_caption(args.game, left, right, work / f"{stage_id}_{kind}_caption.png")
            encode_stage(ffmpeg, item["raw"], caption, out, cfg["size"], cfg["playback_fps"], windows, log)
        print(f"  [{args.game}/{args.lang}] {stage_id}", flush=True)

    with ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        list(pool.map(build, items))

    manifest: dict[str, Any] = {"game": args.game, "language": args.lang, "source_report": str(report)}
    for kind, folder, key in (("full", stage_out, "full"), ("highlights", highlight_out, "highlight")):
        clips = [folder / f"{it['id']}.mp4" for it in items]
        parts = [(it[key], f"{it['index']}. {it['subtitle']}") for it in items]
        chapters, cursor = [], 0.0
        for seconds, label in parts:
            chapters.append((round(cursor * 1000), round((cursor + seconds) * 1000), label))
            cursor += seconds
        final = args.out_dir.resolve() / f"Pokemon_{cfg['short']}_{kind.capitalize()}_{args.lang}.mp4"
        concat_with_chapters(ffmpeg, clips, final, work, f"{name} · {text[kind]}", chapters, log)
        manifest[f"{key}_video"], manifest[f"{key}_duration_s"] = str(final), cursor
        print(f"[{args.game}/{args.lang}] done: {final} ({fmt_duration(cursor)})", flush=True)
    (root / "edit_manifest.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
