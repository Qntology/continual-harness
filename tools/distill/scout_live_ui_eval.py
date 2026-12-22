"""Offline Fly-Mode Live UI Scout: evaluate current v3 vision models on real GBA frames."""
from __future__ import annotations

import argparse
import base64
import io
import json
import sys
import time
import urllib.request
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import distill_poke_vision_student as DV  # noqa: E402
import poke_shard_dump as P  # noqa: E402
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
MODELS = ROOT / "pokemon-emerald-rust" / "models"
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"


def http_json(url: str, data: dict | None = None) -> dict:
    body = json.dumps(data).encode("utf-8") if data is not None else None
    req = urllib.request.Request(
        url, data=body,
        headers={"Content-Type": "application/json"} if body is not None else {},
        method="POST" if body is not None else "GET",
    )
    with urllib.request.urlopen(req, timeout=10.0) as resp:
        return json.loads(resp.read().decode("utf-8"))


def eval_rgb(rgb: np.ndarray, stu, wd: dict, protos: np.ndarray, names: list[str]) -> tuple[str, float]:
    im = Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR)
    arr = np.asarray(im, dtype=np.uint8)
    feats = DV.extract_184_batch(arr[None, ...])
    import torch
    with torch.no_grad():
        taps = stu(feats)[0].numpy()
    out = S.dense_patch_head_forward(wd, taps, (4, 6), [])
    scores = out["pooled_768"] @ protos[:28].T
    idx = int(np.argmax(scores))
    return names[idx], float(scores[idx])


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", default="http://127.0.0.1:8000")
    a = ap.parse_args()

    import torch
    stu = DV.PokeVisionStudent()
    wsd = S.read_safetensors_f32(MODELS / "poke_vision_student.safetensors")
    stu.load_state_dict({
        (k.replace(".weight", "") if k.endswith(("norm.weight", "norm1.weight", "norm2.weight")) else k): torch.from_numpy(v)
        for k, v in wsd.items()
    })
    stu.eval()
    wd = S.read_safetensors_f32(MODELS / "gemma_dense_poke_ui_head.safetensors")
    uz = np.load(SHARDS / "ui_vision_dataset.npz")
    protos = uz["protos"].astype(np.float32)
    names = json.loads((SHARDS / "poke_bank_meta.json").read_text(encoding="utf-8"))["names"]

    tests = []
    scratch = Path(r"C:\Users\lp\.gemini\antigravity\brain\02006a2e-bb43-43cb-8a6c-ee95d957a0f7\scratch")
    for fname, exp in [("birch_stall.png", "modal"), ("run2_check.png", "dialog")]:
        p = scratch / fname
        if p.exists():
            arr = np.asarray(Image.open(p).convert("RGB"), dtype=np.uint8)
            pred, sc = eval_rgb(arr, stu, wd, protos, names)
            tests.append((fname, exp, pred, sc))

    # Live frames from 00_init (Title), 06_road (Overworld + Bag)
    http_json(f"{a.url}/load_state", {"filepath": "Emerald-GBAdvance/splits/00_init/00_init.state"})
    time.sleep(0.12)
    st0 = http_json(f"{a.url}/state")
    rgb0 = np.asarray(Image.open(io.BytesIO(base64.b64decode(st0["visual"]["screenshot_base64"]))).convert("RGB"), dtype=np.uint8)
    pred0, sc0 = eval_rgb(rgb0, stu, wd, protos, names)
    tests.append(("00_init_title", "modal", pred0, sc0))

    http_json(f"{a.url}/load_state", {"filepath": "Emerald-GBAdvance/splits/06_road/06_road.state"})
    time.sleep(0.12)
    st6 = http_json(f"{a.url}/state")
    rgb6 = np.asarray(Image.open(io.BytesIO(base64.b64decode(st6["visual"]["screenshot_base64"]))).convert("RGB"), dtype=np.uint8)
    pred6, sc6 = eval_rgb(rgb6, stu, wd, protos, names)
    tests.append(("06_road_overworld", "field", pred6, sc6))

    ok = 0
    for nm, exp, pred, sc in tests:
        hit = pred.startswith(exp)
        ok += int(hit)
        print(f"  {nm:20s} exp={exp:8s} pred={pred:24s} score={sc:.4f} {'OK' if hit else 'MISS'}")
    print(f"Fly-Scout UI Eval: {ok}/{len(tests)} ({ok/max(1,len(tests)):.2%})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
