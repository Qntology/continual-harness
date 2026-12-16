"""Resumable (HTTP Range) downloader for KRAFTON/Raon-1-nano. HF token (optional) is read from env HF_TOKEN only."""
from __future__ import annotations

import os
import sys
import time
from pathlib import Path

import requests

REPO = "KRAFTON/Raon-1-nano"
DEST = Path(os.environ.get("RAON_LOCAL", str(Path.home() / ".cache" / "raon-1-nano-local")))
FILES = [
    "config.json", "configuration_raon1_nano.py", "modeling_raon1_nano.py", "tokenizer.json", "tokenizer_config.json",
    "chat_template.jinja", "generation_config.json", "model.safetensors.index.json", "LICENSE",
    "model-00001-of-00002.safetensors", "model-00002-of-00002.safetensors", "model-tied-lm-head.safetensors",
]


def headers(extra=None):
    h = {}
    tok = os.environ.get("HF_TOKEN")
    if tok:
        h["Authorization"] = f"Bearer {tok}"
    h.update(extra or {})
    return h


_SIZES: dict = {}


def remote_size(name: str) -> int:
    if not _SIZES:
        r = requests.get(f"https://huggingface.co/api/models/{REPO}?blobs=true", headers=headers(), timeout=(15, 60))
        r.raise_for_status()
        for s in r.json()["siblings"]:
            _SIZES[s["rfilename"]] = int(s["size"])
    return _SIZES[name]


def fetch(name: str) -> None:
    out = DEST / name
    size = remote_size(name)
    for attempt in range(1, 31):
        have = out.stat().st_size if out.exists() else 0
        if have == size:
            print(f"OK {name} {size}", flush=True)
            return
        if have > size:
            out.unlink()
            have = 0
        try:
            with requests.get(f"https://huggingface.co/{REPO}/resolve/main/{name}", headers=headers({"Range": f"bytes={have}-"}),
                              stream=True, timeout=(15, 60), allow_redirects=True) as r:
                if r.status_code not in (200, 206):
                    raise RuntimeError(f"HTTP {r.status_code}")
                if r.status_code == 200 and have:
                    have = 0
                    out.unlink(missing_ok=True)
                mode = "ab" if have else "wb"
                last = time.time()
                got = have
                with open(out, mode) as f:
                    for chunk in r.iter_content(chunk_size=1 << 20):
                        if chunk:
                            f.write(chunk)
                            got += len(chunk)
                            if time.time() - last > 15:
                                print(f"  {name}: {got / 1e6:.0f}/{size / 1e6:.0f} MB", flush=True)
                                last = time.time()
        except Exception as e:  # noqa: BLE001
            wait = min(60, 2 ** min(attempt, 6))
            print(f"  retry {attempt} for {name}: {type(e).__name__}: {str(e)[:100]} (sleep {wait}s)", flush=True)
            time.sleep(wait)
    raise SystemExit(f"failed to download {name}")


def main() -> int:
    DEST.mkdir(parents=True, exist_ok=True)
    for n in FILES:
        fetch(n)
    for n in FILES:
        assert (DEST / n).stat().st_size == remote_size(n), n
    print("ALL DONE", DEST)
    return 0


if __name__ == "__main__":
    sys.exit(main())
