"""Distill a compact, Python<->Rust bit-exact F32 student (`RaonTextTapStudent`) from real `KRAFTON/Raon-1-nano` 1536-d taps.

Input: 2048-d signed FNV-1a 64-bit hashed unigram+bigram bag-of-features (L2-normalized).
Architecture: Linear(2048 -> 512) + GELU(tanh) + LayerNorm(512) + Linear(512 -> 1536), F32-only `.safetensors`.
Also evaluates end-to-end cosine & top-1 accuracy through the frozen `RaonGemmaMetricHead` + `poke_bank.gdt1`.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from safetensors.torch import load_file, save_file
from torch import nn

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
MODELS = ROOT / "pokemon-emerald-rust" / "models"

IN_DIM = 2048
HID_DIM = 512
OUT_DIM = 1536
FNV_OFFSET = 14695981039346656037
FNV_PRIME = 1099511628211
MASK64 = (1 << 64) - 1


def fnv1a_64(text: str) -> int:
    h = FNV_OFFSET
    for b in text.encode("utf-8"):
        h ^= b
        h = (h * FNV_PRIME) & MASK64
    return h


def hash_obs_prompt_2048(prompt: str) -> np.ndarray:
    """Bit-exact FNV-1a 64-bit signed feature hashing matching `pp_model::candle_gpu::hash_obs_prompt_2048`."""
    toks = [t for t in prompt.lower().split() if t]
    v = np.zeros(IN_DIM, dtype=np.float32)
    for i, t in enumerate(toks):
        h = fnv1a_64(t)
        v[h % IN_DIM] += 1.0 if ((h >> 63) == 0) else -1.0
        if i + 1 < len(toks):
            bg = f"{t}_{toks[i + 1]}"
            hb = fnv1a_64(bg)
            v[hb % IN_DIM] += 0.75 if ((hb >> 63) == 0) else -0.75
    n = float(np.linalg.norm(v))
    if n > 1e-8:
        v /= n
    return v


class RaonTextTapStudent(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.fc1 = nn.Linear(IN_DIM, HID_DIM)
        self.ln1 = nn.LayerNorm(HID_DIM, eps=1e-5)
        self.fc2 = nn.Linear(HID_DIM, OUT_DIM)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        h = F.gelu(self.fc1(x), approximate="tanh")
        h = self.ln1(h)
        return self.fc2(h)

    def state_f32(self) -> dict[str, torch.Tensor]:
        return {k: v.detach().float().cpu().contiguous() for k, v in self.state_dict().items()}


def forward_frozen_metric_head(taps_pred: torch.Tensor, metric_sd: dict[str, torch.Tensor]) -> torch.Tensor:
    x = taps_pred * torch.rsqrt(taps_pred.pow(2).mean(-1, keepdim=True) + 1e-6) * metric_sd["in_norm.weight"]
    h = F.gelu(F.linear(x, metric_sd["fc1.weight"], metric_sd["fc1.bias"]), approximate="tanh")
    y = F.linear(h, metric_sd["fc2.weight"], metric_sd["fc2.bias"])
    return F.normalize(y, dim=-1)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--epochs", type=int, default=260)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--seed", type=int, default=20260501)
    a = ap.parse_args()
    torch.manual_seed(a.seed)
    np.random.seed(a.seed)

    rows = [json.loads(l) for l in (SHARDS / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    z = np.load(SHARDS / "raon_taps_cache.npz")
    taps = torch.from_numpy(z["taps"]).float()
    pos = torch.tensor([r["pos"] for r in rows], dtype=torch.long)
    is_val = torch.tensor([r["is_val"] for r in rows], dtype=torch.bool)
    X = torch.from_numpy(np.stack([hash_obs_prompt_2048(r["prompt"]) for r in rows])).float()

    protos = torch.from_numpy(np.load(SHARDS / "ui_vision_dataset.npz")["protos"]).float()
    metric_sd = load_file(str(MODELS / "raon_gemma_metric_head.safetensors"))

    tr = torch.nonzero(~is_val).squeeze(-1)
    va = torch.nonzero(is_val).squeeze(-1)
    model = RaonTextTapStudent()
    opt = torch.optim.AdamW(model.parameters(), lr=a.lr, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=a.epochs)

    for ep in range(a.epochs):
        model.train()
        perm = tr[torch.randperm(len(tr))]
        for i in range(0, len(perm), 64):
            b = perm[i:i + 64]
            pred = model(X[b])
            tgt = taps[b]
            loss_cos = (1.0 - F.cosine_similarity(pred, tgt, dim=-1)).mean()
            loss_mse = F.mse_loss(pred, tgt)
            # End-to-end frozen MetricHead alignment
            mz = forward_frozen_metric_head(pred, metric_sd)
            loss_ce = F.cross_entropy((mz @ protos.T) * 14.0, pos[b])
            loss = loss_cos + 0.05 * loss_mse + 0.35 * loss_ce
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
        sched.step()

    model.eval()
    with torch.no_grad():
        vp = model(X[va])
        tp = model(X[tr])
        val_cos = F.cosine_similarity(vp, taps[va], dim=-1).mean().item()
        tr_cos = F.cosine_similarity(tp, taps[tr], dim=-1).mean().item()
        # End-to-end through frozen RaonGemmaMetricHead
        def e2e_acc(p, idx):
            mz = forward_frozen_metric_head(p, metric_sd)
            return ((mz @ protos.T).argmax(-1) == pos[idx]).float().mean().item()
        tr_e2e = e2e_acc(tp, tr)
        va_e2e = e2e_acc(vp, va)

    sd = model.state_f32()
    assert all(v.dtype == torch.float32 for v in sd.values())
    MODELS.mkdir(parents=True, exist_ok=True)
    out_w = MODELS / "raon_text_tap_student.safetensors"
    save_file(sd, str(out_w))
    n_params = sum(v.numel() for v in sd.values())
    passed = val_cos >= 0.97 and va_e2e >= 0.94
    rep = {
        "schema": "raon-tap-student-report/1",
        "params": n_params,
        "fp16_tensors": 0,
        "train_tap_cosine": round(tr_cos, 6),
        "val_tap_cosine": round(val_cos, 6),
        "train_e2e_top1_768": round(tr_e2e, 6),
        "val_e2e_top1_768": round(va_e2e, 6),
        "passed": passed,
    }
    (MODELS / "raon_tap_student_report.json").write_text(json.dumps(rep, indent=2))
    print(json.dumps(rep, indent=2))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
