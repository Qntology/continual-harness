"""POKE-G2 parity: Python (reference writer) vs Rust (`pp-shard` / `pp-model`).

Uses the REAL trained distilled models under `pokemon-emerald-rust/models/` (plus real validation taps/grids from
`pokemon-emerald-rust/shards/`) and verifies:
1. Byte-for-byte shard equality (GDT1, GDG2-768, GDG2-1536, GDR1) + unit_64 norm error < 1e-6.
2. `RaonGemmaMetricHead` (6.51M F32) Python <-> Rust parity >= 0.99999 (768d & 256d MRL), 0 fallbacks.
3. `GemmaDensePatchHeadPokeUi` (5.91M F32) Python <-> Rust parity >= 0.99999 (pooled & per-patch, full & sparse open_cells),
   0 watchdog triggers, 0 FP16 tensors.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import shard_io as S  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
SEED = 20260501


def gen_inputs(rng: np.random.Generator) -> dict:
    def vec(n, scale=2.0):
        return S.f32_bits((rng.standard_normal(n) * scale).astype(np.float32))

    gdt1 = {"dim": 768, "entries": [
        {"role_id": i % 5, "mode_group": i % 8, "cohesion_bits": S.f32_bits([0.25 + 0.01 * i])[0], "key_hash": 0x1000 + i * 7919, "vec_bits": vec(768)}
        for i in range(16)
    ]}

    def gdg2(dim, gh, gw, doc):
        n = gh * gw
        return {"tap_dim": dim, "grid_h": gh, "grid_w": gw, "doc_id_hash": doc, "vision_plan_hash": doc * 3 + 1, "domain_tag": 2,
                "orig_w": 480, "orig_h": 320, "taps_bits": [vec(dim) for _ in range(n)], "legibility": [i % 3 for i in range(n)], "y_bits": vec(768)}

    gdr1 = {"doc_id_hash": 77, "crops": [
        {"bbox_px": [i, i + 1, 16 + i, 16], "role_kind": i % 4, "y_bits": vec(768), "pos_phrase_id": 100 + i,
         "hard_neg_phrase_ids": [200 + i, 201 + i, 202 + i, 203 + i], "neg_kinds": [0, 1, 3, 4]}
        for i in range(5)
    ]}
    return {"gdt1": gdt1, "gdg2_768": gdg2(768, 4, 3, 11), "gdg2_1536": gdg2(1536, 2, 3, 13), "gdr1": gdr1}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, default=ROOT / "pokemon-emerald-rust" / "reports" / "parity")
    ap.add_argument("--metric-weights", type=Path, default=MODELS / "raon_gemma_metric_head.safetensors")
    ap.add_argument("--dense-weights", type=Path, default=MODELS / "gemma_dense_poke_ui_head.safetensors")
    ap.add_argument("--cargo", default="cargo")
    ap.add_argument("--min-cos", type=float, default=0.99999)
    a = ap.parse_args()
    out: Path = a.out
    out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(SEED)

    for p in (a.metric_weights, a.dense_weights):
        if not p.exists():
            raise SystemExit(f"missing trained model: {p}")

    # 1. Golden binary shard inputs
    inputs = gen_inputs(rng)
    (out / "golden_inputs.json").write_text(json.dumps(inputs))
    (out / "poke_bank.gdt1").write_bytes(S.write_gdt1(inputs["gdt1"]["entries"]))
    (out / "ui_vision.gdg2").write_bytes(S.write_gdg2(inputs["gdg2_768"]))
    (out / "raon_taps_1536.gdg2").write_bytes(S.write_gdg2(inputs["gdg2_1536"]))
    (out / "ui_crops.gdr1").write_bytes(S.write_gdr1(inputs["gdr1"]))

    # 2. Real distilled metric head parity cases (from val Raon-1-nano taps + bank keys)
    wm = S.read_safetensors_f32(a.metric_weights)
    bank_protos = np.load(SHARDS / "ui_vision_dataset.npz")["protos"].astype(np.float32)
    raon_npz = np.load(SHARDS / "raon_taps_cache.npz")
    val_idx = np.nonzero(raon_npz["is_val"])[0]
    pick = val_idx[:8] if len(val_idx) >= 8 else np.arange(min(8, len(raon_npz["taps"])))
    keys = bank_protos[:8]
    head_cases = []
    for idx in pick:
        tap = raon_npz["taps"][idx].astype(np.float32)
        q = S.metric_head_forward(wm, tap)
        head_cases.append({
            "tap_bits": S.f32_bits(tap), "keys_bits": [S.f32_bits(k) for k in keys],
            "q768": q.astype(np.float32).tolist(),
            "scores_full": S.score_against(q, keys, "full768"),
            "scores_mrl256": S.score_against(q, keys, "mrl256"),
        })
    (out / "head_cases.json").write_text(json.dumps({"cases": head_cases}))

    # 3. Real distilled dense patch head parity cases (full grid + sparse open_cells)
    wd = S.read_safetensors_f32(a.dense_weights)
    ui_npz = np.load(SHARDS / "ui_vision_dataset.npz")
    gh, gw = [int(x) for x in ui_npz["grid"]]
    uval = np.nonzero(ui_npz["is_val"])[0]
    dense_cases = []
    for k, idx in enumerate(uval[:4]):
        tap = ui_npz["taps"][idx].astype(np.float32)  # [gh*gw, 768]
        open_cells = [] if k % 2 == 0 else [0, 2, 5, 9, 13, 17, 22]
        res = S.dense_patch_head_forward(wd, tap, (gh, gw), open_cells)
        dense_cases.append({
            "grid": [gh, gw], "open_cells": open_cells, "tap_bits": S.f32_bits(tap.reshape(-1)),
            "pooled": res["pooled_768"].tolist(), "patch_embeds": res["patch_embeds"].reshape(-1).tolist(),
        })
    (out / "dense_cases.json").write_text(json.dumps({"cases": dense_cases}))

    gate = out / "parity_gate.json"
    cmd = [a.cargo, "run", "--quiet", "--manifest-path", str(ROOT / "pokemon-emerald-rust" / "Cargo.toml"), "-p", "pp-bench", "--",
           "--suite", "vision-parity", "--split", "diag", "--parity-dir", str(out),
           "--head-weights", str(a.metric_weights), "--dense-weights", str(a.dense_weights), "--output", str(gate)]
    print("running:", " ".join(cmd), flush=True)
    rc = subprocess.call(cmd)
    if not gate.exists():
        print("FAIL: Rust did not produce a gate report")
        return 2
    rep = json.loads(gate.read_text())
    print(json.dumps({k: rep[k] for k in ("gate", "scenario", "passed", "metrics", "fallback_count")}, indent=2))
    m = rep["metrics"]
    ok = (rep["passed"] and rc == 0 and m.get("min_cosine_768", 0) >= a.min_cos and m.get("min_cosine_256", 0) >= a.min_cos
          and m.get("dense_min_cosine_pool", 0) >= a.min_cos and m.get("dense_min_cosine_patch", 0) >= a.min_cos and rep["fallback_count"] == 0)
    print("PARITY", "PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
