"""Train GpuTileVisionNet (~61.7K F32 params): 15x9 Emerald tile grid -> 10 semantic tile classes.

Input : pokemon-emerald-rust/shards/tile_vision_dataset.npz
Output: pokemon-emerald-rust/models/poke_tile_vision.safetensors + poke_tile_vision_report.json
"""
from __future__ import annotations

import json
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from safetensors.torch import save_file
from torch import nn

ROOT = Path(__file__).resolve().parents[2]
DATA_PATH = ROOT / "pokemon-emerald-rust" / "shards" / "tile_vision_dataset.npz"
MODELS = ROOT / "pokemon-emerald-rust" / "models"

GH, GW, CELLS = 9, 15, 135
IN_DIM, HID, N_CLS = 192, 128, 10
TILE_CHARS = (".", "#", "~", "W", "D", "N", "↓", "←", "→", "*")


def rms_norm(x: torch.Tensor, weight: torch.Tensor) -> torch.Tensor:
    ms = x.pow(2).mean(dim=-1, keepdim=True)
    return x * torch.rsqrt(ms + 1e-6) * weight


def build_dw_scales(device: torch.device) -> torch.Tensor:
    cnt = torch.zeros((GH, GW), dtype=torch.float32, device=device)
    for r in range(GH):
        for c in range(GW):
            n = 0
            for dr in (-1, 0, 1):
                for dc in (-1, 0, 1):
                    if 0 <= r + dr < GH and 0 <= c + dc < GW:
                        n += 1
            cnt[r, c] = 9.0 / max(1, n)
    return cnt.view(1, GH, GW, 1)


def dw_conv3x3(
    x: torch.Tensor,
    w: torch.Tensor,
    b: torch.Tensor,
    scales: torch.Tensor,
) -> torch.Tensor:
    bsz = x.shape[0]
    g = x.view(bsz, GH, GW, HID).permute(0, 3, 1, 2).contiguous()
    wk = w.t().contiguous().view(HID, 1, 3, 3)
    acc = F.conv2d(g, wk, padding=1, groups=HID).permute(0, 2, 3, 1)
    out = acc * scales + b.view(1, 1, 1, HID)
    return out.view(bsz, CELLS, HID)


class TileVisionNet(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.fc0 = nn.Linear(IN_DIM, HID)
        self.norm0 = nn.Parameter(torch.ones(1, HID))
        self.dw1_w = nn.Parameter(torch.randn(9, HID) * 0.05)
        self.dw1_b = nn.Parameter(torch.zeros(1, HID))
        self.pw1 = nn.Linear(HID, HID)
        self.norm1 = nn.Parameter(torch.ones(1, HID))
        self.dw2_w = nn.Parameter(torch.randn(9, HID) * 0.05)
        self.dw2_b = nn.Parameter(torch.zeros(1, HID))
        self.pw2 = nn.Linear(HID, HID)
        self.norm2 = nn.Parameter(torch.ones(1, HID))
        self.head = nn.Linear(HID, N_CLS)
        self.drop = nn.Dropout(0.08)

    def forward(self, x: torch.Tensor, scales: torch.Tensor) -> torch.Tensor:
        h0 = rms_norm(F.gelu(self.fc0(x), approximate="tanh"), self.norm0)
        d1 = dw_conv3x3(h0, self.dw1_w, self.dw1_b, scales)
        p1 = F.gelu(self.pw1(self.drop(d1)), approximate="tanh")
        h1 = rms_norm(h0 + p1, self.norm1)
        d2 = dw_conv3x3(h1, self.dw2_w, self.dw2_b, scales)
        p2 = F.gelu(self.pw2(self.drop(d2)), approximate="tanh")
        h2 = rms_norm(h1 + p2, self.norm2)
        return self.head(h2)

    def export_state(self) -> dict[str, torch.Tensor]:
        return {
            "fc0.weight": self.fc0.weight.detach().float().cpu().contiguous(),
            "fc0.bias": self.fc0.bias.detach().float().cpu().reshape(1, -1).contiguous(),
            "norm0.weight": self.norm0.detach().float().cpu().reshape(1, -1).contiguous(),
            "dw1.weight": self.dw1_w.detach().float().cpu().contiguous(),
            "dw1.bias": self.dw1_b.detach().float().cpu().reshape(1, -1).contiguous(),
            "pw1.weight": self.pw1.weight.detach().float().cpu().contiguous(),
            "pw1.bias": self.pw1.bias.detach().float().cpu().reshape(1, -1).contiguous(),
            "norm1.weight": self.norm1.detach().float().cpu().reshape(1, -1).contiguous(),
            "dw2.weight": self.dw2_w.detach().float().cpu().contiguous(),
            "dw2.bias": self.dw2_b.detach().float().cpu().reshape(1, -1).contiguous(),
            "pw2.weight": self.pw2.weight.detach().float().cpu().contiguous(),
            "pw2.bias": self.pw2.bias.detach().float().cpu().reshape(1, -1).contiguous(),
            "norm2.weight": self.norm2.detach().float().cpu().reshape(1, -1).contiguous(),
            "head.weight": self.head.weight.detach().float().cpu().contiguous(),
            "head.bias": self.head.bias.detach().float().cpu().reshape(1, -1).contiguous(),
        }


def compute_metrics(logits: torch.Tensor, y: torch.Tensor) -> dict[str, float]:
    valid = y >= 0
    yv = y[valid]
    pv = logits.argmax(dim=-1)[valid]
    top1 = float((pv == yv).float().mean())
    # Walkable {0,2,4,6,7,8,9} vs blocked {1,3,5}
    is_walk_true = (yv == 0) | (yv == 2) | (yv == 4) | (yv >= 6)
    is_walk_pred = (pv == 0) | (pv == 2) | (pv == 4) | (pv >= 6)
    walk_acc = float((is_walk_true == is_walk_pred).float().mean())
    per_cls = {}
    for c, ch in enumerate(TILE_CHARS):
        m = yv == c
        if m.any():
            per_cls[ch] = {
                "n": int(m.sum()),
                "recall": round(float((pv[m] == c).float().mean()), 4),
            }
        else:
            per_cls[ch] = {"n": 0, "recall": 1.0}
    return {
        "top1": top1,
        "walk_vs_block": walk_acc,
        "door_recall": per_cls["D"]["recall"],
        "npc_recall": per_cls["N"]["recall"],
        "per_class": per_cls,
    }


def main() -> int:
    if not DATA_PATH.exists():
        print(f"Missing {DATA_PATH}", file=sys.stderr)
        return 2

    z = np.load(DATA_PATH, allow_pickle=False)
    tiles_u8 = z["tiles_u8"]  # [N, 135, 8, 8, 3]
    labels_i8 = z["labels"]   # [N, 135]
    map_ids = z["map_ids"]    # [N]
    map_names = [
        x.decode("ascii", "replace") if isinstance(x, (bytes, np.bytes_)) else str(x)
        for x in z["map_names"]
    ]
    n_frames = len(tiles_u8)

    rng = np.random.default_rng(20261218)
    # Stratified split within each map_id so every biome appears in both train and val
    tr_list, va_list = [], []
    for mid in sorted(set(map_ids.tolist())):
        idxs = np.where(map_ids == mid)[0]
        rng.shuffle(idxs)
        n_va = max(1, int(round(0.15 * len(idxs)))) if len(idxs) >= 4 else 0
        va_list.extend(idxs[:n_va].tolist())
        tr_list.extend(idxs[n_va:].tolist())
    tr_idx = np.array(tr_list, dtype=np.int64)
    va_idx = np.array(va_list, dtype=np.int64)

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    X_all = torch.from_numpy(tiles_u8.reshape(n_frames, CELLS, IN_DIM).astype(np.float32) / 127.5 - 1.0)
    Y_all = torch.from_numpy(labels_i8.astype(np.int64))

    # Balanced class weights on train split
    y_tr_flat = Y_all[tr_idx]
    valid_tr = y_tr_flat[y_tr_flat >= 0]
    counts = np.bincount(valid_tr.numpy(), minlength=N_CLS).astype(np.float64)
    med = float(np.median(counts[counts > 0]))
    cls_w = np.ones((N_CLS,), dtype=np.float32)
    for c in range(N_CLS):
        if counts[c] > 0:
            cls_w[c] = float(np.clip((med / counts[c]) ** 0.40, 0.45, 5.0))
    cls_w /= float(cls_w.mean())
    cls_w_t = torch.from_numpy(cls_w).to(device)

    X_va = X_all[va_idx].to(device)
    Y_va = Y_all[va_idx].to(device)
    scales = build_dw_scales(device)

    torch.manual_seed(20261218)
    model = TileVisionNet().to(device)
    opt = torch.optim.AdamW(model.parameters(), lr=3e-3, weight_decay=1e-4)
    epochs = 220
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs)

    t0 = time.time()
    best_score = -1.0
    best_sd = None
    best_metrics: dict[str, object] = {}

    for ep in range(epochs):
        model.train()
        perm = rng.permutation(len(tr_idx))
        for b0 in range(0, len(tr_idx), 48):
            bi = tr_idx[perm[b0 : b0 + 48]]
            xb = X_all[bi].to(device)
            yb = Y_all[bi].to(device)
            # Mild GBA gain/offset augmentation scaled per frame
            if rng.random() < 0.7:
                gain = torch.empty((len(bi), 1, 1), device=device).uniform_(0.93, 1.07)
                noise = torch.randn_like(xb) * 0.015
                xb = torch.clamp(xb * gain + noise, -1.0, 1.0)
            logits = model(xb, scales)
            loss = F.cross_entropy(
                logits.view(-1, N_CLS),
                yb.view(-1),
                weight=cls_w_t,
                ignore_index=-1,
                label_smoothing=0.02,
            )
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
        sched.step()

        if ep >= epochs // 3 and ((ep + 1) % 5 == 0 or ep == epochs - 1):
            model.eval()
            with torch.no_grad():
                m_va = compute_metrics(model(X_va, scales), Y_va)
            score = 0.55 * m_va["top1"] + 0.25 * m_va["walk_vs_block"] + 0.10 * m_va["door_recall"] + 0.10 * m_va["npc_recall"]
            if score >= best_score:
                best_score = score
                best_sd = {k: v.clone() for k, v in model.state_dict().items()}
                best_metrics = m_va

    if best_sd is not None:
        model.load_state_dict(best_sd)
    model.eval()
    with torch.no_grad():
        tr_m = compute_metrics(model(X_all[tr_idx].to(device), scales), Y_all[tr_idx].to(device))
        va_m = compute_metrics(model(X_va, scales), Y_va)

    sd = model.export_state()
    fp16_tensors = sum(1 for v in sd.values() if v.dtype != torch.float32)
    assert fp16_tensors == 0, f"Found non-F32 tensors: {fp16_tensors}"
    MODELS.mkdir(parents=True, exist_ok=True)
    save_file(sd, str(MODELS / "poke_tile_vision.safetensors"))

    passed = bool(
        va_m["top1"] >= 0.93
        and va_m["walk_vs_block"] >= 0.96
        and va_m["door_recall"] >= 0.80
        and va_m["npc_recall"] >= 0.80
        and fp16_tensors == 0
    )
    rep = {
        "schema": "poke-tile-vision-report/1",
        "frames_total": int(n_frames),
        "frames_train": int(len(tr_idx)),
        "frames_val": int(len(va_idx)),
        "params": int(sum(v.numel() for v in sd.values())),
        "fp16_tensors": fp16_tensors,
        "train_top1": round(tr_m["top1"], 4),
        "val_top1": round(va_m["top1"], 4),
        "val_walk_vs_block": round(va_m["walk_vs_block"], 4),
        "val_door_recall": round(va_m["door_recall"], 4),
        "val_npc_recall": round(va_m["npc_recall"], 4),
        "val_per_class": va_m["per_class"],
        "class_weights": [round(float(x), 3) for x in cls_w],
        "train_seconds": round(time.time() - t0, 2),
        "passed": passed,
    }
    if "DewfordTown" in map_names:
        dew_id = map_names.index("DewfordTown")
        dew_mask = map_ids[va_idx] == dew_id
        if dew_mask.any():
            with torch.no_grad():
                dew_m = compute_metrics(model(X_va[dew_mask], scales), Y_va[dew_mask])
            rep["dewford_val_frames"] = int(dew_mask.sum())
            rep["dewford_val_top1"] = round(dew_m["top1"], 4)
            rep["dewford_val_door_recall"] = round(dew_m["door_recall"], 4)
            rep["dewford_val_per_class"] = dew_m["per_class"]
    if "DewfordTown_Hall" in map_names:
        hall_id = map_names.index("DewfordTown_Hall")
        hall_mask = map_ids[va_idx] == hall_id
        if hall_mask.any():
            with torch.no_grad():
                hall_m = compute_metrics(model(X_va[hall_mask], scales), Y_va[hall_mask])
            rep["dewford_hall_val_frames"] = int(hall_mask.sum())
            rep["dewford_hall_val_top1"] = round(hall_m["top1"], 4)
            rep["dewford_hall_val_per_class"] = hall_m["per_class"]
    if "DewfordTown_Gym" in map_names:
        gym_id = map_names.index("DewfordTown_Gym")
        gym_mask = map_ids[va_idx] == gym_id
        if gym_mask.any():
            with torch.no_grad():
                gym_m = compute_metrics(model(X_va[gym_mask], scales), Y_va[gym_mask])
            rep["dewford_gym_val_frames"] = int(gym_mask.sum())
            rep["dewford_gym_val_top1"] = round(gym_m["top1"], 4)
            rep["dewford_gym_val_walk_vs_block"] = round(gym_m["walk_vs_block"], 4)
            rep["dewford_gym_val_per_class"] = gym_m["per_class"]
    (MODELS / "poke_tile_vision_report.json").write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(json.dumps(rep, indent=2))
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
