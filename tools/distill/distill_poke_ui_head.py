"""Distill GemmaDensePatchHead-PokeUI (5,913,600 F32 params) on clean-room synthetic UI patch grids.

Teacher signal = the 32 orthogonal prototypes of poke_bank.gdt1 (global label per scene, per-crop label per slot).
Architecture/tensor names mirror `pp-model::GemmaDensePatchHeadPokeUi` exactly (so Rust loads the export as-is).
VHA (Virtual-Q subgroup sharing) adapters wrap map.v_proj / map.k_proj during training and are absorbed in FP64.
"""
from __future__ import annotations

import argparse
import json
import math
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
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
D, H, HD, MLP = 768, 4, 192, 2304
PARAMS = 5_913_600


class DenseHead(nn.Module):
    def __init__(self, gh: int, gw: int):
        super().__init__()
        self.gh, self.gw = gh, gw
        self.tap_norm = nn.Parameter(torch.ones(D))
        self.dw_weight = nn.Parameter(torch.randn(9, D) * 0.1)
        self.dw_bias = nn.Parameter(torch.zeros(D))
        self.local_gate = nn.Parameter(torch.zeros(D))
        self.v_proj = nn.Linear(D, D)
        self.k_proj = nn.Linear(D, D)
        self.q_probe = nn.Parameter(torch.randn(H, HD) * 0.2)
        self.out_proj = nn.Linear(D, D)
        self.ctx_proj = nn.Linear(D, D, bias=False)
        self.fc1 = nn.Linear(D, MLP)
        self.fc2 = nn.Linear(MLP, D)
        self.vha_v = V.VhaReparamAdapter(D, 2, 2, 0.15)
        self.vha_k = V.VhaReparamAdapter(D, 2, 2, 0.15)
        self.merged = False
        nn.init.normal_(self.ctx_proj.weight, std=0.01)

    def rms(self, x):
        ms = x.pow(2).mean(-1, keepdim=True)
        return x * torch.rsqrt(ms + 1e-6) * self.tap_norm

    def dwconv(self, hn, mask):  # hn [B,C,D], mask [B,C] float
        B = hn.shape[0]
        g = (hn * mask[..., None]).view(B, self.gh, self.gw, D).permute(0, 3, 1, 2).contiguous()
        m = mask.view(B, 1, self.gh, self.gw)
        wk = self.dw_weight.t().contiguous().view(D, 1, 3, 3)
        acc = F.conv2d(g, wk, padding=1, groups=D)
        ones = torch.ones((1, 1, 3, 3), dtype=m.dtype, device=m.device)
        cnt = F.conv2d(m, ones, padding=1).clamp_min(1.0)
        out = (acc * (9.0 / cnt) + self.dw_bias.view(1, D, 1, 1)) * m
        return out.permute(0, 2, 3, 1).contiguous().view(B, -1, D)

    def forward(self, tap, mask=None):
        B, C, _ = tap.shape
        if mask is None:
            mask = torch.ones(B, C, device=tap.device)
        hn = self.rms(tap)
        dw = self.dwconv(hn, mask)
        x = hn + dw * torch.sigmoid(self.local_gate)
        if self.merged:
            v, k = self.v_proj(x), self.k_proj(x)
        else:
            v, k = self.vha_v.apply(self.v_proj, x), self.vha_k.apply(self.k_proj, x)
        vh = v.view(B, C, H, HD)
        kh = k.view(B, C, H, HD)
        sc = (kh * self.q_probe).sum(-1) / math.sqrt(HD)  # [B,C,H]
        sc = sc.masked_fill(mask[..., None] < 0.5, float("-inf"))
        a = torch.softmax(sc, dim=1)
        u = (a[..., None] * vh).sum(1).reshape(B, D)
        g_raw = self.out_proj(u)
        ctx = self.ctx_proj(g_raw.detach())  # Option B: unidirectional context residual
        pin = self.out_proj(v) + ctx[:, None, :]
        raw = pin + self.fc2(F.gelu(self.fc1(pin), approximate="tanh"))
        return {"pooled": F.normalize(g_raw, dim=-1), "g_raw": g_raw, "patch": F.normalize(raw, dim=-1), "raw": raw,
                "probe": a.mean(-1)}

    def state(self):
        w = {
            "tap_norm.weight": self.tap_norm, "dw_conv.weight": self.dw_weight, "dw_conv.bias": self.dw_bias, "local_gate": self.local_gate,
            "map.v_proj.weight": self.v_proj.weight, "map.v_proj.bias": self.v_proj.bias, "map.k_proj.weight": self.k_proj.weight,
            "map.k_proj.bias": self.k_proj.bias, "map.q_probe": self.q_probe, "map.out_proj.weight": self.out_proj.weight,
            "map.out_proj.bias": self.out_proj.bias, "ctx_proj.weight": self.ctx_proj.weight, "mlp.fc1.weight": self.fc1.weight,
            "mlp.fc1.bias": self.fc1.bias, "mlp.fc2.weight": self.fc2.weight, "mlp.fc2.bias": self.fc2.bias,
        }
        return {k: v.detach().clone() for k, v in w.items()}


def crop_embed(patch, cmask):  # patch [N,C,D], cmask [N,C]
    e = (patch * cmask[..., None]).sum(1) / cmask.sum(1, keepdim=True).clamp_min(1.0)
    return F.normalize(e, dim=-1)


def evaluate(model, d, protos, idx_scene, idx_crop, batch: int = 512):
    model.eval()
    with torch.no_grad():
        cos_sum, cos_min, top1_hits, mrl_sum = 0.0, float("inf"), 0, 0.0
        for i in range(0, len(idx_scene), batch):
            ids = idx_scene[i : i + batch]
            out = model(d["taps"][ids])
            lab = d["labels"][ids]
            cos = (out["pooled"] * protos[lab]).sum(-1)
            cos_sum += float(cos.sum().item())
            cos_min = min(cos_min, float(cos.min().item()))
            top1_hits += int(((out["pooled"] @ protos.T).argmax(-1) == lab).sum().item())
            m256 = F.normalize(out["pooled"][:, :256], dim=-1)
            p256 = F.normalize(protos[lab][:, :256], dim=-1)
            mrl_sum += float((m256 * p256).sum(-1).sum().item())
        crop_hits = 0
        for i in range(0, len(idx_crop), batch):
            ci = idx_crop[i : i + batch]
            out_c = model(d["taps"][d["crop_scene"][ci]])
            ce = crop_embed(out_c["patch"], d["crop_mask"][ci])
            crop_hits += int(((ce @ protos.T).argmax(-1) == d["crop_pos"][ci]).sum().item())
        n_scene = max(1, len(idx_scene))
        n_crop = max(1, len(idx_crop))
        return {
            "global_cos": cos_sum / n_scene,
            "global_cos_min": cos_min,
            "scene_top1": top1_hits / n_scene,
            "crop_top1": crop_hits / n_crop,
            "mrl256_cos": mrl_sum / n_scene,
        }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--epochs", type=int, default=120)
    ap.add_argument("--stage1", type=int, default=40)
    ap.add_argument("--bs", type=int, default=64)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--seed", type=int, default=20260501)
    ap.add_argument("--data", type=Path, default=SHARDS / "ui_vision_dataset.npz")
    a = ap.parse_args()
    torch.manual_seed(a.seed)
    np.random.seed(a.seed)
    z = np.load(a.data)
    d = {k: torch.from_numpy(z[k]) for k in ("taps", "labels", "is_val", "crop_scene", "crop_mask", "crop_pos", "crop_neg", "crop_is_val")}
    protos = torch.from_numpy(z["protos"]).float()
    gh, gw = [int(x) for x in z["grid"]]
    model = DenseHead(gh, gw)
    total = sum(p.numel() for n, p in model.state().items())
    assert total == PARAMS, total
    tr_s = torch.nonzero(~d["is_val"]).squeeze(-1)
    va_s = torch.nonzero(d["is_val"]).squeeze(-1)
    tr_c = torch.nonzero(~d["crop_is_val"]).squeeze(-1)
    va_c = torch.nonzero(d["crop_is_val"]).squeeze(-1)
    params = [p for n, p in model.named_parameters()]
    opt = torch.optim.AdamW(params, lr=a.lr, weight_decay=1e-2)
    steps_per_epoch = math.ceil(len(tr_s) / a.bs)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=a.lr, total_steps=a.epochs * steps_per_epoch, pct_start=0.1)
    tau = 0.05
    t0 = time.time()
    best = None
    for ep in range(a.epochs):
        model.train()
        perm = tr_s[torch.randperm(len(tr_s))]
        for i in range(0, len(perm), a.bs):
            ids = perm[i:i + a.bs]
            tap = d["taps"][ids] * (1 + 0.02 * torch.randn(len(ids), 1, 1))
            tap = tap + 0.02 * torch.randn_like(tap) * tap.std()
            out = model(tap)
            lab = d["labels"][ids]
            tgt = protos[lab]
            l_glob = (1 - (out["pooled"] * tgt).sum(-1)).mean()
            l_ce = F.cross_entropy(out["pooled"] @ protos.T / tau, lab)
            m256 = F.normalize(out["pooled"][:, :256], dim=-1)
            l_mrl = (1 - (m256 * F.normalize(tgt[:, :256], dim=-1)).sum(-1)).mean()
            l_patch = (1 - (out["patch"] * tgt[:, None, :]).sum(-1)).mean()
            loss = 2.0 * l_glob + 0.5 * l_ce + 0.7 * l_mrl + 0.5 * l_patch
            if ep >= a.stage1:
                # crop InfoNCE with hard negatives (all 32 prototypes in the denominator, hard negs up-weighted)
                cid = tr_c[torch.randint(len(tr_c), (a.bs,))]
                oc = model(d["taps"][d["crop_scene"][cid]])
                ce = crop_embed(oc["patch"], d["crop_mask"][cid])
                logits = ce @ protos.T / tau
                hn = d["crop_neg"][cid]
                bonus = torch.zeros_like(logits).scatter(1, hn, 0.5)
                l_crop = F.cross_entropy(logits + bonus, d["crop_pos"][cid])
                # sparse open_cells consistency: a random 60% subset must still pool to the same label
                msk = (torch.rand(len(ids), gh * gw) < 0.6).float()
                msk[torch.arange(len(ids)), torch.randint(gh * gw, (len(ids),))] = 1.0
                osp = model(tap, msk)
                l_sparse = (1 - (osp["pooled"] * tgt).sum(-1)).mean()
                loss = loss + 0.7 * l_crop + 0.3 * l_sparse
            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(params, 1.0)
            opt.step()
            sched.step()
        if ep % 10 == 0 or ep == a.epochs - 1:
            m = evaluate(model, d, protos, va_s, va_c)
            print(f"ep {ep:3d} loss {loss.item():.4f} val gcos {m['global_cos']:.4f} scene_top1 {m['scene_top1']:.3f} crop_top1 {m['crop_top1']:.3f} ({time.time() - t0:.0f}s)", flush=True)

    # ---- VHA absorption (FP64) and exactness check
    model.eval()
    with torch.no_grad():
        pre = model(d["taps"][va_s])
        model.vha_v.merge_into_linear_fp64(model.v_proj)
        model.vha_k.merge_into_linear_fp64(model.k_proj)
        model.merged = True
        post = model(d["taps"][va_s])
        cos_pool = F.cosine_similarity(pre["pooled"], post["pooled"], dim=-1).min().item()
        cos_patch = F.cosine_similarity(pre["patch"].reshape(-1, D), post["patch"].reshape(-1, D), dim=-1).min().item()
    vmin_v, vmax_v = model.vha_v.min_max_singular()
    print(f"VHA merge cos_pool={cos_pool:.8f} cos_patch={cos_patch:.8f} sv(M_v) in [{vmin_v:.3f},{vmax_v:.3f}]")
    # ---- watchdog calibration on TRAIN only, verified on val
    with torch.no_grad():
        o_tr = model(d["taps"][tr_s])
        o_va = model(d["taps"][va_s])
        norms_tr = torch.cat([o_tr["g_raw"].norm(dim=-1), o_tr["raw"].norm(dim=-1).reshape(-1)])
        lo, hi = 0.25 * norms_tr.min().item(), 4.0 * norms_tr.max().item()
        norms_va = torch.cat([o_va["g_raw"].norm(dim=-1), o_va["raw"].norm(dim=-1).reshape(-1)])
        wd_trig = int(((norms_va < lo) | (norms_va > hi) | ~torch.isfinite(norms_va)).sum().item())
    m = evaluate(model, d, protos, va_s, va_c)
    state = model.state()
    state["watchdog_bounds"] = torch.tensor([lo, hi], dtype=torch.float32)
    out_path = MODELS / "gemma_dense_poke_ui_head.safetensors"
    n_params = V.export_safetensors_f32(state, out_path)
    rep = {"model": "GemmaDensePatchHead-PokeUI", "param_count": n_params, "dtype": "F32", "f16_tensors": V.count_f16(out_path),
           "grid": [gh, gw], "train_scenes": int(len(tr_s)), "val_scenes": int(len(va_s)), "val_crops": int(len(va_c)),
           "val_global_cosine": m["global_cos"], "val_global_cosine_min": m["global_cos_min"], "val_scene_top1": m["scene_top1"],
           "val_crop_top1": m["crop_top1"], "val_mrl256_cosine": m["mrl256_cos"], "vha_merge_cos_pool": cos_pool, "vha_merge_cos_patch": cos_patch,
           "vha_singular_value_range": [vmin_v, vmax_v], "watchdog_bounds": [lo, hi], "val_watchdog_triggers": wd_trig,
           "epochs": a.epochs, "seed": a.seed, "train_seconds": time.time() - t0, "data": "clean-room procedural UI frames (no ROM bytes)"}
    (MODELS / "gemma_dense_train_report.json").write_text(json.dumps(rep, indent=1))
    print(json.dumps(rep, indent=1))
    ok = (n_params == PARAMS and rep["f16_tensors"] == 0 and m["global_cos"] >= 0.95 and m["crop_top1"] >= 0.90
          and cos_pool >= 0.99999 and cos_patch >= 0.99999 and wd_trig == 0)
    print("TARGETS", "PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
