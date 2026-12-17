"""Train 2-layer L2-norm Cosine RaonJevHead (F32, HIDDEN=1536, MLP=512, QK_DIM=256) + Vulkan fallback RaonJevStudent.

Uses stratified split over (category, gold_prefix, ev) on ALREADY-extracted `hoenn_jev_cache.npz` (zero re-extraction!).
"""
from __future__ import annotations

import copy
import json
import sys
import time
from collections import defaultdict
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from safetensors.torch import save_file
from torch import nn

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import distill_raon_tap_student as T  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "custom-rust" / "shards"
MODELS = ROOT / "custom-rust" / "models"
HIDDEN = 1536
MLP_HID = 512
QK_DIM = 256
CATS = ["stages", "yes_no", "multichoice", "hm", "puzzles", "recovery"]


def facts_to_tokens(f: dict) -> str:
    parts = []
    for k in sorted(f.keys()):
        v = str(f[k]).strip()
        parts.append(f"dlg {v}" if k == "dlg" else f"{k}={v}")
    return " ".join(parts)


class RaonJevHead(nn.Module):
    def __init__(self, dropout: float = 0.15) -> None:
        super().__init__()
        self.q_fc1 = nn.Linear(HIDDEN, MLP_HID)
        self.q_fc2 = nn.Linear(MLP_HID, QK_DIM)
        self.k_fc1 = nn.Linear(HIDDEN, MLP_HID)
        self.k_fc2 = nn.Linear(MLP_HID, QK_DIM)
        self.log_scale = nn.Parameter(torch.tensor([2.7]))  # exp(2.7) ~= 14.9
        self.drop = nn.Dropout(dropout)

    def scale(self) -> torch.Tensor:
        return self.log_scale.exp().clamp(min=1.0, max=50.0)

    def forward_one(self, h_q: torch.Tensor, h_opts: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
        q = F.normalize(self.q_fc2(F.gelu(self.q_fc1(self.drop(h_q)), approximate="tanh")), dim=-1)
        k = F.normalize(self.k_fc2(F.gelu(self.k_fc1(self.drop(h_opts)), approximate="tanh")), dim=-1)
        logits = (k @ q) * self.scale()
        return logits, q, k

    def export_f32(self) -> dict[str, torch.Tensor]:
        return {
            "q_fc1.weight": self.q_fc1.weight.detach().float().cpu().contiguous(),
            "q_fc1.bias": self.q_fc1.bias.detach().float().cpu().contiguous(),
            "q_fc2.weight": self.q_fc2.weight.detach().float().cpu().contiguous(),
            "q_fc2.bias": self.q_fc2.bias.detach().float().cpu().contiguous(),
            "k_fc1.weight": self.k_fc1.weight.detach().float().cpu().contiguous(),
            "k_fc1.bias": self.k_fc1.bias.detach().float().cpu().contiguous(),
            "k_fc2.weight": self.k_fc2.weight.detach().float().cpu().contiguous(),
            "k_fc2.bias": self.k_fc2.bias.detach().float().cpu().contiguous(),
            "logit_scale": self.scale().detach().float().cpu().reshape(1).contiguous(),
        }


class RaonJevStudent(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.q_fc1 = nn.Linear(T.IN_DIM, QK_DIM)
        self.q_fc2 = nn.Linear(QK_DIM, QK_DIM)
        self.k_fc1 = nn.Linear(T.IN_DIM, QK_DIM)
        self.k_fc2 = nn.Linear(QK_DIM, QK_DIM)
        self.log_scale = nn.Parameter(torch.tensor([2.7]))

    def scale(self) -> torch.Tensor:
        return self.log_scale.exp().clamp(min=1.0, max=50.0)

    def encode_q(self, x_q: torch.Tensor) -> torch.Tensor:
        return F.normalize(self.q_fc2(F.gelu(self.q_fc1(x_q), approximate="tanh")), dim=-1)

    def encode_k(self, x_k: torch.Tensor) -> torch.Tensor:
        return F.normalize(self.k_fc2(F.gelu(self.k_fc1(x_k), approximate="tanh")), dim=-1)

    def export_f32(self) -> dict[str, torch.Tensor]:
        return {
            "q_fc1.weight": self.q_fc1.weight.detach().float().cpu().contiguous(),
            "q_fc1.bias": self.q_fc1.bias.detach().float().cpu().contiguous(),
            "q_fc2.weight": self.q_fc2.weight.detach().float().cpu().contiguous(),
            "q_fc2.bias": self.q_fc2.bias.detach().float().cpu().contiguous(),
            "k_fc1.weight": self.k_fc1.weight.detach().float().cpu().contiguous(),
            "k_fc1.bias": self.k_fc1.bias.detach().float().cpu().contiguous(),
            "k_fc2.weight": self.k_fc2.weight.detach().float().cpu().contiguous(),
            "k_fc2.bias": self.k_fc2.bias.detach().float().cpu().contiguous(),
            "logit_scale": self.scale().detach().float().cpu().reshape(1).contiguous(),
        }


def main() -> int:
    torch.manual_seed(20260501)
    rng = np.random.default_rng(20260501)
    t0 = time.time()

    rows = [json.loads(l) for l in (SHARDS / "hoenn_jev_dataset.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
    z = np.load(SHARDS / "hoenn_jev_cache.npz")
    hq = torch.from_numpy(z["h_query"]).float()
    ho_flat = torch.from_numpy(z["h_opts_flat"]).float()
    offsets = z["opt_offsets"]
    gold = torch.from_numpy(z["gold_idx"]).long()
    cats = z["category"]

    groups = defaultdict(list)
    for i, r in enumerate(rows):
        gk = (r["category"], r["gold_opt"].split(":")[0], r["facts"].get("ev", ""))
        groups[gk].append(i)
    tr_idx, va_idx = [], []
    for gk, idxs in sorted(groups.items()):
        idxs = list(idxs)
        rng.shuffle(idxs)
        n_va = max(1, len(idxs) // 5) if len(idxs) >= 2 else 0
        va_idx.extend(idxs[:n_va])
        tr_idx.extend(idxs[n_va:])

    # 1. Train 2-layer L2-norm RaonJevHead
    head = RaonJevHead(dropout=0.15)
    opt = torch.optim.AdamW(head.parameters(), lr=1e-3, weight_decay=2e-2)
    epochs = 160
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs)
    best_acc, best_head_sd = -1.0, None

    for ep in range(epochs):
        head.train()
        perm = rng.permutation(tr_idx)
        opt.zero_grad()
        for step_i, idx in enumerate(perm):
            s, e = int(offsets[idx]), int(offsets[idx + 1])
            logits, _, _ = head.forward_one(hq[idx], ho_flat[s:e])
            loss = F.cross_entropy(logits.unsqueeze(0), gold[idx].unsqueeze(0), label_smoothing=0.03)
            (loss / 16.0).backward()
            if (step_i + 1) % 16 == 0 or step_i == len(perm) - 1:
                torch.nn.utils.clip_grad_norm_(head.parameters(), 1.0)
                opt.step()
                opt.zero_grad()
        sched.step()

        if (ep + 1) % 20 == 0 or ep == epochs - 1:
            head.eval()
            hits = 0
            with torch.no_grad():
                for idx in va_idx:
                    s, e = int(offsets[idx]), int(offsets[idx + 1])
                    logits, _, _ = head.forward_one(hq[idx], ho_flat[s:e])
                    hits += int(int(logits.argmax().item()) == int(gold[idx].item()))
            acc = hits / max(1, len(va_idx))
            if acc >= best_acc:
                best_acc = acc
                best_head_sd = copy.deepcopy(head.state_dict())

    head.load_state_dict(best_head_sd)
    head.eval()
    cat_hits, cat_tot = defaultdict(int), defaultdict(int)
    va_probs, va_golds = [], []
    with torch.no_grad():
        for idx in va_idx:
            s, e = int(offsets[idx]), int(offsets[idx + 1])
            logits, _, _ = head.forward_one(hq[idx], ho_flat[s:e])
            pred = int(logits.argmax().item())
            g = int(gold[idx].item())
            c = CATS[int(cats[idx])]
            cat_tot[c] += 1
            cat_hits[c] += int(pred == g)
            probs = F.softmax(logits, dim=-1)
            va_probs.append(float(probs[pred].item()))
            va_golds.append(1.0 if pred == g else 0.0)

    val_top1 = sum(cat_hits.values()) / max(1, sum(cat_tot.values()))
    per_cat = {c: round(cat_hits[c] / max(1, cat_tot[c]), 4) for c in CATS}
    ece = float(np.mean(np.abs(np.array(va_probs) - np.array(va_golds))))

    MODELS.mkdir(parents=True, exist_ok=True)
    head_sd = head.export_f32()
    assert all(v.dtype == torch.float32 for v in head_sd.values())
    save_file(head_sd, str(MODELS / "raon_jev_head.safetensors"))

    # 2. Train Space-Tokenized Pure-Option-Key Vulkan fallback RaonJevStudent
    xq_list, xk_list = [], []
    for r in rows:
        ft = facts_to_tokens(r["facts"])
        xq_list.append(T.hash_obs_prompt_2048(ft))
        for opt_s in r["options"]:
            target = opt_s.split(":", 1)[1] if ":" in opt_s else ""
            is_prev = int(bool(target) and f"prev={target}" in ft)
            is_cur = int(bool(target) and f"map={target}" in ft)
            o_clean = opt_s.replace(":", " ").replace("_", " ")
            xk_list.append(T.hash_obs_prompt_2048(f"opt={opt_s} {o_clean} is_prev={is_prev} is_cur={is_cur}"))
    xq = torch.from_numpy(np.stack(xq_list)).float()
    xk = torch.from_numpy(np.stack(xk_list)).float()

    with torch.no_grad():
        tq_all = F.normalize(head.q_fc2(F.gelu(head.q_fc1(hq), approximate="tanh")), dim=-1)
        tk_all = F.normalize(head.k_fc2(F.gelu(head.k_fc1(ho_flat), approximate="tanh")), dim=-1)

    stu = RaonJevStudent()
    s_opt = torch.optim.AdamW(stu.parameters(), lr=2e-3, weight_decay=1e-4)
    s_epochs = 180
    s_sched = torch.optim.lr_scheduler.CosineAnnealingLR(s_opt, T_max=s_epochs)
    best_stu_acc, best_stu_sd = -1.0, None

    for ep in range(s_epochs):
        stu.train()
        perm = rng.permutation(tr_idx)
        s_opt.zero_grad()
        for step_i, idx in enumerate(perm):
            s, e = int(offsets[idx]), int(offsets[idx + 1])
            sq = stu.encode_q(xq[idx].unsqueeze(0)).squeeze(0)
            sk = stu.encode_k(xk[s:e])
            logits = (sk @ sq) * stu.scale()
            ce = F.cross_entropy(logits.unsqueeze(0), gold[idx].unsqueeze(0))
            with torch.no_grad():
                t_probs = F.softmax((tk_all[s:e] @ tq_all[idx]) * head.scale(), dim=-1)
            kl = F.kl_div(F.log_softmax(logits, dim=-1), t_probs, reduction="batchmean")
            cos_q = 1.0 - F.cosine_similarity(sq.unsqueeze(0), tq_all[idx].unsqueeze(0)).mean()
            cos_k = 1.0 - F.cosine_similarity(sk, tk_all[s:e]).mean()
            loss = ce + 0.3 * kl + 0.1 * cos_q + 0.1 * cos_k
            (loss / 16.0).backward()
            if (step_i + 1) % 16 == 0 or step_i == len(perm) - 1:
                torch.nn.utils.clip_grad_norm_(stu.parameters(), 1.0)
                s_opt.step()
                s_opt.zero_grad()
        s_sched.step()

        if (ep + 1) % 20 == 0 or ep == s_epochs - 1:
            stu.eval()
            shits = 0
            with torch.no_grad():
                for idx in va_idx:
                    s, e = int(offsets[idx]), int(offsets[idx + 1])
                    sq = stu.encode_q(xq[idx].unsqueeze(0)).squeeze(0)
                    sk = stu.encode_k(xk[s:e])
                    shits += int(int((sk @ sq).argmax().item()) == int(gold[idx].item()))
            sacc = shits / max(1, len(va_idx))
            if sacc >= best_stu_acc:
                best_stu_acc = sacc
                best_stu_sd = copy.deepcopy(stu.state_dict())

    stu.load_state_dict(best_stu_sd)
    stu_val_top1 = best_stu_acc
    stu_sd = stu.export_f32()
    assert all(v.dtype == torch.float32 for v in stu_sd.values())
    save_file(stu_sd, str(MODELS / "raon_jev_student.safetensors"))

    rep = {
        "schema": "raon-jev-head-report/1",
        "head_params": sum(v.numel() for v in head_sd.values()),
        "student_params": sum(v.numel() for v in stu_sd.values()),
        "fp16_tensors": 0,
        "train_samples": len(tr_idx),
        "val_samples": len(va_idx),
        "val_top1": round(val_top1, 4),
        "per_category_val_top1": per_cat,
        "val_ece": round(ece, 4),
        "student_val_top1": round(stu_val_top1, 4),
        "train_seconds": round(time.time() - t0, 2),
        "passed": val_top1 >= 0.90 and stu_val_top1 >= 0.88,
    }
    (MODELS / "raon_jev_head_report.json").write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(json.dumps(rep, indent=2))
    return 0 if rep["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
