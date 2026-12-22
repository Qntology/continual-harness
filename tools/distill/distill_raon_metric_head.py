"""Distill RaonGemmaMetricHead (6,511,624 F32 params) on REAL KRAFTON/Raon-1-nano 1536-d hidden taps.

q768 = unit(fc2(PostmixVHA(gelu_tanh(fc1(rms_norm(tap)))))); score = q768 . k_ui with k_ui from poke_bank.gdt1.
PostmixVHA is absorbed into fc2.weight in FP64 before export (runtime has no adapter params).
"""
from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from torch import nn

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import poke_vha as V  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
IN, HID, OUT = 1536, 2824, 768
PARAMS = 6_511_624
TRAPS = (28, 29, 30, 31)


class MetricHead(nn.Module):
    def __init__(self, dropout=0.1):
        super().__init__()
        self.in_norm = nn.Parameter(torch.ones(IN))
        self.fc1 = nn.Linear(IN, HID)
        self.fc2 = nn.Linear(HID, OUT)
        self.post = V.PostmixVhaAdapter(HID, 4, 2, 0.15)
        self.drop = nn.Dropout(dropout)
        self.merged = False

    def forward(self, tap):
        x = tap * torch.rsqrt(tap.pow(2).mean(-1, keepdim=True) + 1e-6) * self.in_norm
        h = F.gelu(self.fc1(x), approximate="tanh")
        h = self.drop(h)
        if not self.merged:
            h = self.post.mix(h)
        y = self.fc2(h)
        return y, F.normalize(y, dim=-1)

    def state(self):
        return {"in_norm.weight": self.in_norm.detach().clone(), "fc1.weight": self.fc1.weight.detach().clone(), "fc1.bias": self.fc1.bias.detach().clone(),
                "fc2.weight": self.fc2.weight.detach().clone(), "fc2.bias": self.fc2.bias.detach().clone()}


def metrics(model, d, protos, idx):
    model.eval()
    with torch.no_grad():
        y, q = model(d["taps"][idx])
        pos = d["pos"][idx]
        oth = d["other"][idx]
        p768 = (q @ protos.T).argmax(-1)
        q256 = F.normalize(q[:, :256], dim=-1)
        p256 = F.normalize(protos[:, :256], dim=-1)
        pr256 = (q256 @ p256.T).argmax(-1)
        top1 = (p768 == pos).float().mean().item()
        top1_256 = (pr256 == pos).float().mean().item()
        chrome = torch.isin(p768, torch.tensor(TRAPS)).float().mean().item()
        confusable = oth != pos
        pol = ((p768 == oth) & confusable).float().sum().item() / max(1, int(confusable.sum().item()))
        return {"top1_768": top1, "top1_mrl256": top1_256, "chrome_misselect": chrome, "polarity_confusion": pol,
                "cos_pos": (q * protos[pos]).sum(-1).mean().item(), "raw_norms": y.norm(dim=-1)}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--epochs", type=int, default=200)
    ap.add_argument("--bs", type=int, default=64)
    ap.add_argument("--lr", type=float, default=5e-4)
    ap.add_argument("--wd", type=float, default=0.05)
    ap.add_argument("--seed", type=int, default=20260501)
    ap.add_argument("--cache", type=Path, default=SHARDS / "raon_taps_cache.npz")
    ap.add_argument("--bank", type=Path, default=SHARDS / "ui_vision_dataset.npz")
    ap.add_argument("--noise", type=float, default=0.02)
    a = ap.parse_args()
    torch.manual_seed(a.seed)
    z = np.load(a.cache)
    protos = torch.from_numpy(np.load(a.bank)["protos"]).float()
    d = {k: torch.from_numpy(z[k]) for k in ("taps", "pos", "negs", "branch", "scenario", "tier", "is_val", "other")}
    d["taps"] = d["taps"].float()
    model = MetricHead()
    n_params = sum(v.numel() for v in model.state().values())
    assert n_params == PARAMS, n_params
    tr = torch.nonzero(~d["is_val"]).squeeze(-1)
    va = torch.nonzero(d["is_val"]).squeeze(-1)
    print(f"train taps {len(tr)} val taps {len(va)}")
    opt = torch.optim.AdamW(model.parameters(), lr=a.lr, weight_decay=a.wd)
    steps = a.epochs * ((len(tr) + a.bs - 1) // a.bs)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=a.lr, total_steps=steps, pct_start=0.1)
    tau = 0.05
    p256 = F.normalize(protos[:, :256], dim=-1)
    t0 = time.time()
    scen_of = {int(s): torch.nonzero(d["scenario"] == s).squeeze(-1) for s in torch.unique(d["scenario"][tr])}
    for ep in range(a.epochs):
        model.train()
        perm = tr[torch.randperm(len(tr))]
        for i in range(0, len(perm), a.bs):
            ids = perm[i:i + a.bs]
            tap = d["taps"][ids]
            tap = tap + a.noise * tap.std() * torch.randn_like(tap)
            y, q = model(tap)
            pos, negs, w = d["pos"][ids], d["negs"][ids], d["tier"][ids]
            ce768 = F.cross_entropy(q @ protos.T / tau, pos, reduction="none")
            q256 = F.normalize(q[:, :256], dim=-1)
            ce256 = F.cross_entropy(q256 @ p256.T / tau, pos, reduction="none")
            cs = q @ protos.T
            cpos = cs.gather(1, pos[:, None])
            cneg = cs.gather(1, negs)
            hard = F.relu(cneg - cpos + 0.1).sum(1)
            align = 1 - cpos.squeeze(1)
            per = ce768 + 0.5 * ce256 + 0.5 * hard + 0.5 * align
            l_tree = V.compute_tree_normalized_loss(per, d["scenario"][ids].numpy(), w)
            # polarity margin: the other branch's target must score clearly lower than our own target
            oth = d["other"][ids]
            m = (oth != pos).float()
            pol = (F.relu(cs.gather(1, oth[:, None]).squeeze(1) - cpos.squeeze(1) + 0.25) * m).sum() / m.sum().clamp_min(1.0)
            loss = l_tree + 1.0 * pol
            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
            sched.step()
        if ep % 20 == 0 or ep == a.epochs - 1:
            m = metrics(model, d, protos, va)
            print(f"ep {ep:3d} loss {loss.item():.4f} val top1_768 {m['top1_768']:.3f} mrl256 {m['top1_mrl256']:.3f} chrome {m['chrome_misselect']:.3f} pol {m['polarity_confusion']:.3f} ({time.time() - t0:.0f}s)", flush=True)

    model.eval()
    with torch.no_grad():
        _, q_pre = model(d["taps"][va])
        model.post.merge_into_fc2_fp64(model.fc2)
        model.merged = True
        _, q_post = model(d["taps"][va])
        cos_min = F.cosine_similarity(q_pre, q_post, dim=-1).min().item()
        _, q_all = model(d["taps"])
    smin, smax = model.post.min_max_singular()
    print(f"Postmix merge cos_min={cos_min:.9f} sv in [{smin:.3f},{smax:.3f}]")
    with torch.no_grad():
        ytr, _ = model(d["taps"][tr])
        lo, hi = 0.25 * ytr.norm(dim=-1).min().item(), 4.0 * ytr.norm(dim=-1).max().item()
    m = metrics(model, d, protos, va)
    wd = int(((m["raw_norms"] < lo) | (m["raw_norms"] > hi)).sum().item())
    mt = metrics(model, d, protos, tr)
    state = model.state()
    state["watchdog_bounds"] = torch.tensor([lo, hi], dtype=torch.float32)
    out_path = MODELS / "raon_gemma_metric_head.safetensors"
    n = V.export_safetensors_f32(state, out_path)
    rep = {"model": "RaonGemmaMetricHead", "base_model": "KRAFTON/Raon-1-nano", "param_count": n, "dtype": "F32", "f16_tensors": V.count_f16(out_path),
           "hidden": HID, "in_dim": IN, "out_dim": OUT, "train_taps": int(len(tr)), "val_taps": int(len(va)),
           "train_top1_768": mt["top1_768"], "val_top1_768": m["top1_768"], "val_top1_mrl256": m["top1_mrl256"],
           "val_chrome_misselect_rate": m["chrome_misselect"], "val_polarity_confusion_rate": m["polarity_confusion"], "val_mean_cos_pos": m["cos_pos"],
           "vha_merge_cos_min": cos_min, "vha_singular_value_range": [smin, smax], "watchdog_bounds": [lo, hi], "val_watchdog_triggers": wd,
           "epochs": a.epochs, "seed": a.seed, "train_seconds": time.time() - t0, "data": "real Raon-1-nano last-token hidden taps over synthetic text prompts"}
    (MODELS / "raon_metric_train_report.json").write_text(json.dumps(rep, indent=1))
    print(json.dumps(rep, indent=1))
    ok = (n == PARAMS and rep["f16_tensors"] == 0 and m["top1_768"] >= 0.95 and m["top1_mrl256"] >= 0.92 and m["chrome_misselect"] == 0.0
          and m["polarity_confusion"] <= 0.02 and cos_min >= 0.999999 and wd == 0)
    print("TARGETS", "PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
