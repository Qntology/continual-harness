"""Train 2-layer L2-norm Cosine RaonJevHead (F32, HIDDEN=1536, MLP=512, QK_DIM=256) + Vulkan fallback RaonJevStudent.

Uses the dataset's leak-resistant fold assignments on ALREADY-extracted `hoenn_jev_cache.npz`
(zero re-extraction). The current candidate split is canonical-map-disjoint.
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
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
HIDDEN = 1536
MLP_HID = 512
QK_DIM = 256
CATS = ["stages", "yes_no", "multichoice", "hm", "puzzles", "recovery"]


def fit_full_zca(x_centered: torch.Tensor, lam: float = 3.0) -> torch.Tensor:
    m = x_centered.shape[0]
    _, s, vh = torch.linalg.svd(x_centered, full_matrices=False)
    inv = 1.0 / torch.sqrt((s ** 2) / m + lam)
    c = 1.0 / float(np.sqrt(lam))
    return (vh.T * (inv - c).unsqueeze(0)) @ vh + c * torch.eye(HIDDEN)


def facts_to_tokens(f: dict) -> str:
    parts = []
    for k in sorted(f.keys()):
        v = str(f[k]).strip()
        parts.append(f"dlg {v}" if k == "dlg" else f"{k}={v}")
    return " ".join(parts)


class RaonJevHead(nn.Module):
    def __init__(
        self,
        q_mu: torch.Tensor | None = None,
        k_mu: torch.Tensor | None = None,
        aq: torch.Tensor | None = None,
        ak: torch.Tensor | None = None,
        dropout: float = 0.15,
    ) -> None:
        super().__init__()
        self.q_fc1 = nn.Linear(HIDDEN, MLP_HID)
        self.q_fc2 = nn.Linear(MLP_HID, QK_DIM)
        self.k_fc1 = nn.Linear(HIDDEN, MLP_HID)
        self.k_fc2 = nn.Linear(MLP_HID, QK_DIM)
        self.log_scale = nn.Parameter(torch.tensor([2.7]))  # exp(2.7) ~= 14.9
        self.register_buffer("q_mu", q_mu.detach().float().clone() if q_mu is not None else torch.zeros(HIDDEN))
        self.register_buffer("k_mu", k_mu.detach().float().clone() if k_mu is not None else torch.zeros(HIDDEN))
        self.register_buffer("aq", aq.detach().float().clone() if aq is not None else torch.eye(HIDDEN))
        self.register_buffer("ak", ak.detach().float().clone() if ak is not None else torch.eye(HIDDEN))
        self.drop = nn.Dropout(dropout)

    def scale(self) -> torch.Tensor:
        return self.log_scale.exp().clamp(min=1.0, max=50.0)

    def _prep_in(self, x: torch.Tensor, mu: torch.Tensor, a_mat: torch.Tensor) -> torch.Tensor:
        return self.drop((x - mu) @ a_mat.T)

    def encode_q(self, h_q: torch.Tensor) -> torch.Tensor:
        return F.normalize(self.q_fc2(F.gelu(self.q_fc1(self._prep_in(h_q, self.q_mu, self.aq)), approximate="tanh")), dim=-1)

    def encode_k(self, h_opts: torch.Tensor) -> torch.Tensor:
        return F.normalize(self.k_fc2(F.gelu(self.k_fc1(self._prep_in(h_opts, self.k_mu, self.ak)), approximate="tanh")), dim=-1)

    def forward_batch(
        self,
        h_q: torch.Tensor,
        h_opts_pad: torch.Tensor,
        opt_mask: torch.Tensor,
        gold_idx: torch.Tensor | None = None,
        margin: float = 0.0,
    ) -> torch.Tensor:
        q = self.encode_q(h_q)  # [B, D]
        k = self.encode_k(h_opts_pad)  # [B, K, D]
        cos_sim = torch.einsum("bd,bkd->bk", q, k)
        if self.training and gold_idx is not None and margin > 0.0:
            cos_sim = cos_sim.clone()
            cos_sim[torch.arange(len(h_q), device=cos_sim.device), gold_idx] -= margin
        logits = cos_sim * self.scale()
        return logits.masked_fill(~opt_mask, -1e9)

    def forward_one(self, h_q: torch.Tensor, h_opts: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
        q = self.encode_q(h_q)
        k = self.encode_k(h_opts)
        logits = (k @ q) * self.scale()
        return logits, q, k

    def export_f32(self) -> dict[str, torch.Tensor]:
        qw = (self.q_fc1.weight.detach() @ self.aq).float().cpu().contiguous()
        qb = (self.q_fc1.bias.detach() - qw @ self.q_mu.detach().cpu()).float().cpu().contiguous()
        kw = (self.k_fc1.weight.detach() @ self.ak).float().cpu().contiguous()
        kb = (self.k_fc1.bias.detach() - kw @ self.k_mu.detach().cpu()).float().cpu().contiguous()
        return {
            "q_fc1.weight": qw,
            "q_fc1.bias": qb,
            "q_fc2.weight": self.q_fc2.weight.detach().float().cpu().contiguous(),
            "q_fc2.bias": self.q_fc2.bias.detach().float().cpu().contiguous(),
            "k_fc1.weight": kw,
            "k_fc1.bias": kb,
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

    gold_counts = defaultdict(int)
    for r in rows:
        gold_counts[(r["category"], r["gold_opt"])] += 1
    groups = defaultdict(list)
    for i, r in enumerate(rows):
        pair = (r["category"], r["gold_opt"])
        gk = r.get("split_group")
        if not gk:
            gk = pair if gold_counts[pair] >= 4 else (r["category"], r["gold_opt"].split(":")[0], r["facts"].get("ev", ""))
        groups[gk].append(i)
    tr_idx, va_idx = [], []
    for gk, idxs in sorted(groups.items(), key=lambda kv: str(kv[0])):
        idxs = list(idxs)
        rng.shuffle(idxs)
        if isinstance(gk, str) and gk.startswith(("fold_", "wg_fold_")):
            # Hold out an entire scenario/map fold. This keeps option-order
            # variants and repeated scripts on the same side of the split and
            # measures generalization to unseen maps/scenarios.
            fold = int(gk.rsplit("_", 1)[1])
            if fold == 0:
                va_idx.extend(idxs)
            else:
                tr_idx.extend(idxs)
            continue
        n_va = max(1, len(idxs) // 5) if len(idxs) >= 2 else 0
        va_idx.extend(idxs[:n_va])
        tr_idx.extend(idxs[n_va:])

    tr_t = torch.tensor(tr_idx, dtype=torch.long)
    va_t = torch.tensor(va_idx, dtype=torch.long)
    n_rows = len(rows)
    max_k = max(int(offsets[i + 1] - offsets[i]) for i in range(n_rows))
    ho_pad = torch.zeros(n_rows, max_k, HIDDEN)
    opt_mask = torch.zeros(n_rows, max_k, dtype=torch.bool)
    tr_opt_indices = []
    for i in range(n_rows):
        s, e = int(offsets[i]), int(offsets[i + 1])
        ho_pad[i, : e - s] = ho_flat[s:e]
        opt_mask[i, : e - s] = True
    for i in tr_idx:
        s, e = int(offsets[i]), int(offsets[i + 1])
        tr_opt_indices.extend(range(s, e))
    tr_opts_t = torch.tensor(tr_opt_indices, dtype=torch.long)
    q_mu = hq[tr_t].mean(dim=0)
    k_mu = ho_flat[tr_opts_t].mean(dim=0)
    aq = fit_full_zca(hq[tr_t] - q_mu, lam=3.0)
    ak = fit_full_zca(ho_flat[tr_opts_t] - k_mu, lam=3.0)
    q_scale = float(((hq[tr_t] - q_mu) @ aq.T).norm(dim=-1).mean().item())
    k_scale = float(((ho_flat[tr_opts_t] - k_mu) @ ak.T).norm(dim=-1).mean().item())
    aq = aq / max(q_scale, 1e-6)
    ak = ak / max(k_scale, 1e-6)

    # 1. Train centered ZCA 2-layer L2-norm RaonJevHead with vectorized minibatches
    head = RaonJevHead(q_mu=q_mu, k_mu=k_mu, aq=aq, ak=ak, dropout=0.15)
    opt = torch.optim.AdamW(head.parameters(), lr=1e-3, weight_decay=2e-2)
    epochs = 180
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs)
    best_score, best_head_sd = (-1.0, -1.0), None
    best_epoch = epochs
    ls_eps = 0.02
    margin = 0.05

    for ep in range(epochs):
        head.train()
        perm = torch.from_numpy(rng.permutation(tr_idx)).long()
        for b0 in range(0, len(perm), 32):
            bi = perm[b0 : b0 + 32]
            logits = head.forward_batch(hq[bi], ho_pad[bi], opt_mask[bi], gold_idx=gold[bi], margin=margin)
            log_p = F.log_softmax(logits, dim=-1)
            nll = -log_p.gather(1, gold[bi].unsqueeze(1)).squeeze(1)
            valid_cnt = opt_mask[bi].sum(dim=-1).float().clamp(min=1.0)
            smooth = -(log_p.masked_fill(~opt_mask[bi], 0.0).sum(dim=-1) / valid_cnt)
            loss = ((1.0 - ls_eps) * nll + ls_eps * smooth).mean()
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(head.parameters(), 1.0)
            opt.step()
        sched.step()

        if (ep + 1) % 5 == 0 or ep == epochs - 1:
            head.eval()
            with torch.no_grad():
                va_logits = head.forward_batch(hq[va_t], ho_pad[va_t], opt_mask[va_t])
                preds_va = va_logits.argmax(dim=-1)
                acc = float((preds_va == gold[va_t]).float().mean().item())
                ch, ct = defaultdict(int), defaultdict(int)
                for j, idx in enumerate(va_idx):
                    c = CATS[int(cats[idx])]
                    ct[c] += 1
                    ch[c] += int(int(preds_va[j].item()) == int(gold[idx].item()))
                min_cat = min(ch[c] / max(1, ct[c]) for c in CATS)
            if (acc, min_cat) >= best_score:
                best_score = (acc, min_cat)
                best_epoch = ep + 1
                best_head_sd = copy.deepcopy(head.state_dict())

    head.load_state_dict(best_head_sd)
    head.eval()
    cat_hits, cat_tot = defaultdict(int), defaultdict(int)
    wg_hits, wg_tot = 0, 0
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
            if rows[idx].get("source") == "world_graph":
                wg_tot += 1
                wg_hits += int(pred == g)
            probs = F.softmax(logits, dim=-1)
            va_probs.append(float(probs[pred].item()))
            va_golds.append(1.0 if pred == g else 0.0)

    val_top1 = sum(cat_hits.values()) / max(1, sum(cat_tot.values()))
    per_cat = {c: round(cat_hits[c] / max(1, cat_tot[c]), 4) for c in CATS}
    wg_val_top1 = round(wg_hits / max(1, wg_tot), 4)
    ece = float(np.mean(np.abs(np.array(va_probs) - np.array(va_golds))))
    tr_hits = 0
    with torch.no_grad():
        for idx in tr_idx:
            s, e = int(offsets[idx]), int(offsets[idx + 1])
            logits, _, _ = head.forward_one(hq[idx], ho_flat[s:e])
            tr_hits += int(int(logits.argmax().item()) == int(gold[idx].item()))
    train_top1 = tr_hits / max(1, len(tr_idx))

    MODELS.mkdir(parents=True, exist_ok=True)
    head_sd = head.export_f32()
    assert all(v.dtype == torch.float32 for v in head_sd.values())
    with torch.no_grad():
        max_abs_diff = 0.0
        for idx in va_idx[:16]:
            s, e = int(offsets[idx]), int(offsets[idx + 1])
            logits_ref, _, _ = head.forward_one(hq[idx], ho_flat[s:e])
            q_raw = F.normalize(
                F.linear(
                    F.gelu(F.linear(hq[idx], head_sd["q_fc1.weight"], head_sd["q_fc1.bias"]), approximate="tanh"),
                    head_sd["q_fc2.weight"],
                    head_sd["q_fc2.bias"],
                ),
                dim=-1,
            )
            k_raw = F.normalize(
                F.linear(
                    F.gelu(F.linear(ho_flat[s:e], head_sd["k_fc1.weight"], head_sd["k_fc1.bias"]), approximate="tanh"),
                    head_sd["k_fc2.weight"],
                    head_sd["k_fc2.bias"],
                ),
                dim=-1,
            )
            logits_raw = (k_raw @ q_raw) * float(head_sd["logit_scale"].item())
            max_abs_diff = max(max_abs_diff, float((logits_raw - logits_ref).abs().max().item()))
        assert max_abs_diff < 1e-4, f"exported weight raw vs scaled max_abs_diff={max_abs_diff}"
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
        tq_all = head.encode_q(hq)
        tk_all = head.encode_k(ho_flat)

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
        "split_strategy": "canonical_map_disjoint_fold_0",
        "best_epoch": int(best_epoch),
        "train_samples": len(tr_idx),
        "val_samples": len(va_idx),
        "train_top1": round(train_top1, 4),
        "val_top1": round(val_top1, 4),
        "per_category_val_top1": per_cat,
        "world_graph_val_top1": wg_val_top1,
        "world_graph_val_samples": wg_tot,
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
