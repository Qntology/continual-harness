"""Single-pass real KRAFTON/Raon-1-nano 1536-d tap extraction for hoenn_cognitive_sft.jsonl."""
from __future__ import annotations

import json
import os
import time
from pathlib import Path

import numpy as np
import torch
from transformers import AutoModel, AutoTokenizer

ROOT = Path(__file__).resolve().parents[2]
SFT_JSONL = ROOT / "pokemon-emerald-rust" / "shards" / "hoenn_cognitive_sft.jsonl"
OUT_NPZ = ROOT / "pokemon-emerald-rust" / "shards" / "hoenn_cognitive_taps.npz"
LOCAL_RAON = Path(r"C:\Users\lp\.cache\raon-1-nano-local")


def main() -> int:
    rows = [json.loads(l) for l in SFT_JSONL.read_text(encoding="utf-8").splitlines() if l.strip()]
    torch.set_num_threads(os.cpu_count() or 4)
    tok = AutoTokenizer.from_pretrained(str(LOCAL_RAON), trust_remote_code=True, local_files_only=True)
    t0 = time.time()
    model = AutoModel.from_pretrained(
        str(LOCAL_RAON),
        trust_remote_code=True,
        dtype=torch.bfloat16,
        low_cpu_mem_usage=True,
        local_files_only=True,
    )
    model.eval()
    print(f"loaded Raon-1-nano in {time.time() - t0:.1f}s; n={len(rows)}", flush=True)

    taps = []
    t_start = time.time()
    for i, r in enumerate(rows):
        p = f"{r['prompt']} JSON:"
        ids = tok(p, return_tensors="pt")["input_ids"]
        with torch.no_grad():
            v = model(input_ids=ids, use_cache=False).last_hidden_state[0, -1].float().numpy()
        if not np.isfinite(v).all():
            raise SystemExit(f"non-finite tap at {i}")
        taps.append(v)
        if (i + 1) % 40 == 0 or i == len(rows) - 1:
            el = time.time() - t_start
            eta = (el / (i + 1)) * (len(rows) - (i + 1))
            print(f"{i + 1}/{len(rows)} taps ({el / (i + 1):.2f}s/tap, eta={eta:.0f}s)", flush=True)

    X = np.stack(taps).astype(np.float32)
    np.savez_compressed(
        OUT_NPZ,
        tap_final=X,
        goal_type=np.array([r["goal_type_idx"] for r in rows], dtype=np.int64),
        yes_no=np.array([r["yes_no_idx"] for r in rows], dtype=np.int64),
        choice_idx=np.array([r["choice_idx"] for r in rows], dtype=np.int64),
        hm_puzzle=np.array([r["hm_puzzle_idx"] for r in rows], dtype=np.int64),
        target_idx=np.array([r["target_idx"] for r in rows], dtype=np.int64),
        is_val=np.array([r["is_val"] for r in rows], dtype=bool),
    )
    print(f"saved {OUT_NPZ} shape={X.shape}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
