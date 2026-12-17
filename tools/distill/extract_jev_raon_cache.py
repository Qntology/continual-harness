"""Single-pass KRAFTON/Raon-1-nano 0-Generation JEV pointer hidden-state extraction."""
from __future__ import annotations

import json
import os
import time
from pathlib import Path

import numpy as np
import torch
from transformers import AutoModel, AutoTokenizer

ROOT = Path(__file__).resolve().parents[2]
IN_JSONL = ROOT / "custom-rust" / "shards" / "hoenn_jev_dataset.jsonl"
OUT_NPZ = ROOT / "custom-rust" / "shards" / "hoenn_jev_cache.npz"
LOCAL_RAON = Path(r"C:\Users\lp\.cache\raon-1-nano-local")

CATS = ["stages", "yes_no", "multichoice", "hm", "puzzles", "recovery"]


def byte_to_char_offset(text: str, byte_off: int) -> int:
    return len(text.encode("utf-8")[:byte_off].decode("utf-8"))


def find_tok_idx(offsets: list[tuple[int, int]], char_pos: int) -> int:
    for ti, (s, e) in enumerate(offsets):
        if s <= char_pos < e:
            return ti
    # Fallback: closest token ending after char_pos
    for ti, (s, e) in enumerate(offsets):
        if e > char_pos:
            return ti
    return len(offsets) - 1


def main() -> int:
    rows = [json.loads(l) for l in IN_JSONL.read_text(encoding="utf-8").splitlines() if l.strip()]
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

    h_queries = []
    h_opts_all = []
    opt_offsets = [0]
    gold_idx = []
    cats = []
    is_val = []

    t_start = time.time()
    for i, r in enumerate(rows):
        text = r["text"]
        enc = tok(text, return_offsets_mapping=True, return_tensors="pt")
        ids = enc["input_ids"]
        offsets = [(int(s), int(e)) for (s, e) in enc["offset_mapping"][0].tolist()]
        opt_toks = [find_tok_idx(offsets, byte_to_char_offset(text, bo)) for bo in r["option_bytes"]]
        assert all(0 <= ti < ids.shape[1] - 1 for ti in opt_toks), f"bad opt_toks at {i}: {opt_toks}"

        with torch.no_grad():
            hs = model(input_ids=ids, use_cache=False).last_hidden_state[0].float().numpy()
        hq = hs[-1]
        ho = hs[opt_toks]
        if not (np.isfinite(hq).all() and np.isfinite(ho).all()):
            raise SystemExit(f"non-finite hidden state at {i}")

        h_queries.append(hq)
        h_opts_all.append(ho)
        opt_offsets.append(opt_offsets[-1] + len(opt_toks))
        gold_idx.append(int(r["gold_idx"]))
        cats.append(CATS.index(r["category"]))
        is_val.append(bool(r["is_val"]))

        if (i + 1) % 40 == 0 or i == len(rows) - 1:
            el = time.time() - t_start
            eta = (el / (i + 1)) * (len(rows) - (i + 1))
            print(f"{i + 1}/{len(rows)} prompts ({el / (i + 1):.2f}s/prompt, eta={eta:.0f}s)", flush=True)

    hq_arr = np.stack(h_queries).astype(np.float32)
    ho_arr = np.concatenate(h_opts_all, axis=0).astype(np.float32)
    np.savez_compressed(
        OUT_NPZ,
        h_query=hq_arr,
        h_opts_flat=ho_arr,
        opt_offsets=np.array(opt_offsets, dtype=np.int64),
        gold_idx=np.array(gold_idx, dtype=np.int64),
        category=np.array(cats, dtype=np.int64),
        is_val=np.array(is_val, dtype=bool),
    )
    print(f"saved {OUT_NPZ}: h_query={hq_arr.shape}, h_opts_flat={ho_arr.shape}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
