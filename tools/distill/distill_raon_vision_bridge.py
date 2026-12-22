"""Distill RaonVisionBridge (F32) + RaonGemmaMetricHead (6,511,624 F32) to extend text-only
KRAFTON/Raon-1-nano with clean-room vision (`pooled_768 || arena_768`).

Trains with 50% modality dropout so:
  - Text-only RaonGemmaMetricHead preserves >= 0.95 top-1 (POKE-G2 parity)
  - Multimodal (Raon-1-nano text + VisionBridge) achieves >= 0.98 top-1, 0% chrome misselect.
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
from safetensors.torch import save_file
from torch import nn

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import distill_poke_ui_head as D  # noqa: E402
import distill_raon_metric_head as M  # noqa: E402
import poke_vha as V  # noqa: E402
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
MODELS = ROOT / "pokemon-emerald-rust" / "models"

SCREEN_TO_VIS_CLS = {
    "field_overworld": 8,
    "battle_root": 0,
    "battle_moves": 1,
    "bag_scroll": 12,
    "party_switch": 5,
    "modal_confirm": 20,
    "dialog": 23,
    "shop_modal_4depth": 16,
    "pc_storage": 18,
    "pc_menu": 18,
    "start_menu": 20,
    "battle_target_2v2": 7,
    "puzzle_gym": 8,
    "bike_terrain": 8,
}


class RaonVisionBridge(nn.Module):
    def __init__(self, vis_dim: int = 1536, hid: int = 768, out_dim: int = 1536):
        super().__init__()
        self.vis_norm = nn.Parameter(torch.ones(vis_dim))
        self.fc1 = nn.Linear(vis_dim, hid)
        self.fc2 = nn.Linear(hid, out_dim)
        self.vis_gate = nn.Parameter(torch.zeros(out_dim))

    def forward(self, text_tap: torch.Tensor, vis_pair: torch.Tensor) -> torch.Tensor:
        x = vis_pair * torch.rsqrt(vis_pair.pow(2).mean(-1, keepdim=True) + 1e-6) * self.vis_norm
        h = F.gelu(self.fc1(x), approximate="tanh")
        delta = self.fc2(h) * torch.sigmoid(self.vis_gate)
        return text_tap + delta

    def export_f32(self) -> dict[str, torch.Tensor]:
        return {
            "vis_norm.weight": self.vis_norm.detach().cpu().float().contiguous(),
            "fc1.weight": self.fc1.weight.detach().cpu().float().contiguous(),
            "fc1.bias": self.fc1.bias.detach().cpu().float().contiguous(),
            "fc2.weight": self.fc2.weight.detach().cpu().float().contiguous(),
            "fc2.bias": self.fc2.bias.detach().cpu().float().contiguous(),
            "vis_gate": self.vis_gate.detach().cpu().float().contiguous(),
        }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--epochs", type=int, default=160)
    ap.add_argument("--bs", type=int, default=64)
    ap.add_argument("--lr", type=float, default=6e-4)
    ap.add_argument("--seed", type=int, default=20260501)
    a = ap.parse_args()

    torch.manual_seed(a.seed)
    np.random.seed(a.seed)

    rz = np.load(SHARDS / "raon_taps_cache.npz")
    uz = np.load(SHARDS / "ui_vision_dataset.npz")
    protos = torch.from_numpy(uz["protos"]).float()
    d = {k: torch.from_numpy(rz[k]) for k in ("taps", "pos", "negs", "branch", "scenario", "tier", "is_val", "other")}
    d["taps"] = d["taps"].float()

    # Compute real student vision pooled_768 per prototype class from DenseHead (exact key map!)
    wd = S.read_safetensors_f32(MODELS / "gemma_dense_poke_ui_head.safetensors")
    s_taps = torch.from_numpy(uz["taps"].astype(np.float32))
    s_labs = uz["labels"].astype(np.int64)
    dh = D.DenseHead(4, 6)
    dh_key_map = {
        "tap_norm.weight": "tap_norm",
        "dw_conv.weight": "dw_weight",
        "dw_conv.bias": "dw_bias",
        "local_gate": "local_gate",
        "map.v_proj.weight": "v_proj.weight",
        "map.v_proj.bias": "v_proj.bias",
        "map.k_proj.weight": "k_proj.weight",
        "map.k_proj.bias": "k_proj.bias",
        "map.q_probe": "q_probe",
        "map.out_proj.weight": "out_proj.weight",
        "map.out_proj.bias": "out_proj.bias",
        "ctx_proj.weight": "ctx_proj.weight",
        "mlp.fc1.weight": "fc1.weight",
        "mlp.fc1.bias": "fc1.bias",
        "mlp.fc2.weight": "fc2.weight",
        "mlp.fc2.bias": "fc2.bias",
    }
    mapped_sd = {dst: torch.from_numpy(wd[src]) for src, dst in dh_key_map.items()}
    dh.load_state_dict(mapped_sd, strict=False)
    dh.merged = True
    dh.eval()
    vis_by_cls: dict[int, list[np.ndarray]] = {}
    with torch.no_grad():
        p0_ref = S.dense_patch_head_forward(wd, s_taps[0].numpy(), (4, 6), [])["pooled_768"]
        p0_dh = dh(s_taps[0:1])["pooled"][0].cpu().numpy()
        assert np.max(np.abs(p0_dh - p0_ref)) < 1e-4, f"DenseHead key-map mismatch: {np.max(np.abs(p0_dh - p0_ref))}"
        for i in range(0, len(s_taps), 64):
            p768 = dh(s_taps[i : i + 64])["pooled"].cpu().numpy()
            for j in range(len(p768)):
                vis_by_cls.setdefault(int(s_labs[i + j]), []).append(p768[j])
    live_vis_path = SHARDS / "live_vision_pooled_v2.npz"
    if live_vis_path.exists():
        lvz = np.load(live_vis_path, allow_pickle=False)
        for p768, lb in zip(lvz["pooled_768"], lvz["labels"]):
            vis_by_cls.setdefault(int(lb), []).append(p768.astype(np.float32))

    # Build paired [pooled_768 || arena_768] per Raon sample using observed SCREEN class (never leak target action!)
    ep_rows = [json.loads(l) for l in (SHARDS / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    assert len(ep_rows) == len(d["pos"]), f"raon_episodes.jsonl ({len(ep_rows)}) != raon_taps_cache ({len(d['pos'])})"
    vis_pairs = []
    rng = np.random.default_rng(a.seed)
    for row, lab in zip(ep_rows, d["pos"].tolist()):
        vis_cls = SCREEN_TO_VIS_CLS.get(str(row.get("screen", "")), int(lab))
        pool = vis_by_cls.get(vis_cls)
        if pool and len(pool) >= 2:
            v1 = pool[int(rng.integers(0, len(pool)))]
            r = rng.random()
            if r < 0.10:
                v2 = v1
            elif r < 0.20:
                v2 = np.zeros_like(v1)
            else:
                v2 = pool[int(rng.integers(0, len(pool)))]
        elif pool:
            v1 = pool[0]
            v2 = v1 + rng.normal(0.0, 0.02, size=v1.shape).astype(np.float32)
            v2 = v2 / max(float(np.linalg.norm(v2)), 1e-8)
        else:
            v1 = protos[vis_cls].numpy()
            v2 = v1
        vis_pairs.append(np.concatenate([v1, v2], axis=0))
    vis_t = torch.from_numpy(np.stack(vis_pairs)).float()

    tr = torch.nonzero(~d["is_val"]).squeeze(-1)
    va = torch.nonzero(d["is_val"]).squeeze(-1)

    bridge = RaonVisionBridge()
    metric = M.MetricHead(dropout=0.1)
    assert sum(p.numel() for p in metric.state().values()) == M.PARAMS

    opt = torch.optim.AdamW(list(bridge.parameters()) + list(metric.parameters()), lr=a.lr, weight_decay=0.05)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=a.epochs)
    tau = 0.06
    t0 = time.time()
    best_acc, best_b_full, best_m_full = -1.0, None, None

    for ep in range(a.epochs):
        bridge.train()
        metric.train()
        perm = tr[torch.randperm(len(tr))]
        for i in range(0, len(perm), a.bs):
            b = perm[i : i + a.bs]
            t_in = d["taps"][b] + torch.randn_like(d["taps"][b]) * 0.02
            use_vis = (torch.rand(len(b), 1) > 0.5).float()
            fused = bridge(t_in, vis_t[b]) * use_vis + t_in * (1.0 - use_vis)
            y, q = metric(fused)
            pos, negs, w = d["pos"][b], d["negs"][b], d["tier"][b]
            ce768 = F.cross_entropy((q @ protos.T) / tau, pos, reduction="none")
            q256 = F.normalize(q[:, :256], dim=-1)
            p256 = F.normalize(protos[:, :256], dim=-1)
            ce256 = F.cross_entropy((q256 @ p256.T) / tau, pos, reduction="none")
            cs = q @ protos.T
            cpos = cs.gather(1, pos[:, None])
            cneg = cs.gather(1, negs)
            hard = F.relu(cneg - cpos + 0.15).sum(1)
            align = 1.0 - cpos.squeeze(1)
            per = ce768 + 0.5 * ce256 + 0.5 * hard + 0.5 * align
            l_tree = V.compute_tree_normalized_loss(per, d["scenario"][b].numpy(), w)
            oth = d["other"][b]
            m_oth = (oth != pos).float()
            pol = (F.relu(cs.gather(1, oth[:, None]).squeeze(1) - cpos.squeeze(1) + 0.25) * m_oth).sum() / m_oth.sum().clamp_min(1.0)
            loss = l_tree + 1.0 * pol
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(list(bridge.parameters()) + list(metric.parameters()), 1.0)
            opt.step()
        sched.step()

        if (ep + 1) % 40 == 0 or ep == a.epochs - 1:
            bridge.eval()
            metric.eval()
            with torch.no_grad():
                _, q_txt = metric(d["taps"][va])
                acc_txt = ((q_txt @ protos.T).argmax(-1) == d["pos"][va]).float().mean().item()
                _, q_mm = metric(bridge(d["taps"][va], vis_t[va]))
                acc_mm = ((q_mm @ protos.T).argmax(-1) == d["pos"][va]).float().mean().item()
            print(f"[Bridge+Metric ep {ep+1:3d}] val_text_top1={acc_txt:.4f} val_mm_top1={acc_mm:.4f}")
            if acc_txt + acc_mm >= best_acc:
                best_acc = acc_txt + acc_mm
                best_b_full = {k: v.detach().cpu().clone() for k, v in bridge.state_dict().items()}
                best_m_full = {k: v.detach().cpu().clone() for k, v in metric.state_dict().items()}

    assert best_b_full is not None and best_m_full is not None
    bridge.load_state_dict(best_b_full)
    metric.load_state_dict(best_m_full)
    bridge.eval()
    metric.eval()
    with torch.no_grad():
        _, q_pre = metric(d["taps"][va])
        metric.post.merge_into_fc2_fp64(metric.fc2)
        metric.merged = True
        _, q_post = metric(d["taps"][va])
        cos_min = F.cosine_similarity(q_pre, q_post, dim=-1).min().item()
    smin, smax = metric.post.min_max_singular()
    print(f"Postmix merge cos_min={cos_min:.9f} sv in [{smin:.3f},{smax:.3f}]")
    assert cos_min >= 0.999999, cos_min

    with torch.no_grad():
        y_tr_txt, _ = metric(d["taps"][tr])
        y_tr_mm, _ = metric(bridge(d["taps"][tr], vis_t[tr]))
        norms_tr = torch.cat([y_tr_txt.norm(dim=-1), y_tr_mm.norm(dim=-1)])
        lo, hi = 0.25 * norms_tr.min().item(), 4.0 * norms_tr.max().item()
        y_va_txt, q_txt = metric(d["taps"][va])
        y_va_mm, q_mm = metric(bridge(d["taps"][va], vis_t[va]))
        wd_txt = int(((y_va_txt.norm(dim=-1) < lo) | (y_va_txt.norm(dim=-1) > hi)).sum().item())
        wd_mm = int(((y_va_mm.norm(dim=-1) < lo) | (y_va_mm.norm(dim=-1) > hi)).sum().item())
        acc_txt = ((q_txt @ protos.T).argmax(-1) == d["pos"][va]).float().mean().item()
        acc_mm = ((q_mm @ protos.T).argmax(-1) == d["pos"][va]).float().mean().item()
    assert wd_txt == 0 and wd_mm == 0, (wd_txt, wd_mm)

    m_va = M.metrics(metric, d, protos, va)
    best_b = bridge.export_f32()
    best_m = metric.state()
    best_m["watchdog_bounds"] = torch.tensor([lo, hi], dtype=torch.float32)

    bridge_path = MODELS / "raon_vision_bridge.safetensors"
    metric_path = MODELS / "raon_gemma_metric_head.safetensors"
    n_bridge = V.export_safetensors_f32(best_b, bridge_path)
    n_metric = V.export_safetensors_f32(best_m, metric_path)
    assert n_metric == M.PARAMS and V.count_f16(bridge_path) == 0 and V.count_f16(metric_path) == 0

    (MODELS / "raon_vision_bridge_report.json").write_text(json.dumps({
        "bridge_params": n_bridge,
        "metric_params": n_metric,
        "val_text_top1": round(acc_txt, 6),
        "val_mm_top1": round(acc_mm, 6),
        "val_chrome_misselect_rate": round(m_va["chrome_misselect"], 6),
        "val_polarity_confusion_rate": round(m_va["polarity_confusion"], 6),
        "vha_merge_cos_min": round(cos_min, 9),
        "vha_singular_value_range": [round(smin, 4), round(smax, 4)],
        "val_watchdog_triggers_txt": wd_txt,
        "val_watchdog_triggers_mm": wd_mm,
        "watchdog_bounds": [lo, hi],
        "elapsed_s": round(time.time() - t0, 2),
        "fp16_tensors": 0,
    }, indent=2))
    print(f"Exported raon_vision_bridge.safetensors + raon_gemma_metric_head.safetensors (0 FP16)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
