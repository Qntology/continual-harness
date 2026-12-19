"""Refit the JEV head/student on all rows after map-disjoint validation.

The holdout run selects the architecture/hyperparameters and provides honest
generalization metrics. This final fit uses the same schedule and all maps so
the deployed model does not lose the maps held out for validation.
"""
from __future__ import annotations

import argparse
import json
import sys
import time
from collections import defaultdict
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F
from safetensors.torch import save_file

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import distill_raon_tap_student as T  # noqa: E402
from train_raon_jev_head import (  # noqa: E402
    CATS,
    HIDDEN,
    MODELS,
    SHARDS,
    RaonJevHead,
    RaonJevStudent,
    facts_to_tokens,
    fit_full_zca,
)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--head-epochs", type=int, default=180)
    ap.add_argument("--student-epochs", type=int, default=180)
    ap.add_argument("--holdout-report", type=Path, default=MODELS / "raon_jev_head_report.json")
    args = ap.parse_args()
    torch.manual_seed(20260501)
    rng = np.random.default_rng(20260501)
    t0 = time.time()

    rows = [json.loads(line) for line in (SHARDS / "hoenn_jev_dataset.jsonl").read_text(encoding="utf-8").splitlines() if line.strip()]
    z = np.load(SHARDS / "hoenn_jev_cache.npz")
    hq = torch.from_numpy(z["h_query"]).float()
    ho_flat = torch.from_numpy(z["h_opts_flat"]).float()
    offsets = z["opt_offsets"]
    gold = torch.from_numpy(z["gold_idx"]).long()
    cats = z["category"]
    n_rows = len(rows)
    all_idx = np.arange(n_rows, dtype=np.int64)
    max_k = max(int(offsets[i + 1] - offsets[i]) for i in range(n_rows))
    ho_pad = torch.zeros(n_rows, max_k, HIDDEN)
    opt_mask = torch.zeros(n_rows, max_k, dtype=torch.bool)
    all_opt_indices = []
    for i in range(n_rows):
        s, e = int(offsets[i]), int(offsets[i + 1])
        ho_pad[i, : e - s] = ho_flat[s:e]
        opt_mask[i, : e - s] = True
        all_opt_indices.extend(range(s, e))

    q_mu = hq.mean(dim=0)
    k_mu = ho_flat.mean(dim=0)
    aq = fit_full_zca(hq - q_mu, lam=3.0)
    ak = fit_full_zca(ho_flat - k_mu, lam=3.0)
    q_scale = float(((hq - q_mu) @ aq.T).norm(dim=-1).mean().item())
    k_scale = float(((ho_flat - k_mu) @ ak.T).norm(dim=-1).mean().item())
    aq = aq / max(q_scale, 1e-6)
    ak = ak / max(k_scale, 1e-6)

    head = RaonJevHead(q_mu=q_mu, k_mu=k_mu, aq=aq, ak=ak, dropout=0.15)
    opt = torch.optim.AdamW(head.parameters(), lr=1e-3, weight_decay=2e-2)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=args.head_epochs)
    for ep in range(args.head_epochs):
        head.train()
        perm = torch.from_numpy(rng.permutation(all_idx)).long()
        for b0 in range(0, len(perm), 32):
            bi = perm[b0 : b0 + 32]
            logits = head.forward_batch(hq[bi], ho_pad[bi], opt_mask[bi], gold_idx=gold[bi], margin=0.05)
            log_p = F.log_softmax(logits, dim=-1)
            nll = -log_p.gather(1, gold[bi].unsqueeze(1)).squeeze(1)
            valid_cnt = opt_mask[bi].sum(dim=-1).float().clamp(min=1.0)
            smooth = -(log_p.masked_fill(~opt_mask[bi], 0.0).sum(dim=-1) / valid_cnt)
            loss = (0.98 * nll + 0.02 * smooth).mean()
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(head.parameters(), 1.0)
            opt.step()
        sched.step()
    head.eval()
    head_sd = head.export_f32()
    assert all(v.dtype == torch.float32 for v in head_sd.values())
    save_file(head_sd, str(MODELS / "raon_jev_head.safetensors"))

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
    s_sched = torch.optim.lr_scheduler.CosineAnnealingLR(s_opt, T_max=args.student_epochs)
    for ep in range(args.student_epochs):
        stu.train()
        perm = rng.permutation(all_idx)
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
    stu.eval()
    stu_sd = stu.export_f32()
    assert all(v.dtype == torch.float32 for v in stu_sd.values())
    save_file(stu_sd, str(MODELS / "raon_jev_student.safetensors"))

    cat_hits, cat_tot = defaultdict(int), defaultdict(int)
    stu_hits = 0
    with torch.no_grad():
        for idx in all_idx:
            s, e = int(offsets[idx]), int(offsets[idx + 1])
            logits, _, _ = head.forward_one(hq[idx], ho_flat[s:e])
            pred = int(logits.argmax().item())
            g = int(gold[idx].item())
            c = CATS[int(cats[idx])]
            cat_tot[c] += 1
            cat_hits[c] += int(pred == g)
            sq = stu.encode_q(xq[idx].unsqueeze(0)).squeeze(0)
            sk = stu.encode_k(xk[s:e])
            stu_hits += int(int((sk @ sq).argmax().item()) == g)
    all_top1 = sum(cat_hits.values()) / max(1, sum(cat_tot.values()))
    per_cat = {c: round(cat_hits[c] / max(1, cat_tot[c]), 4) for c in CATS}
    holdout = {}
    if args.holdout_report.exists():
        holdout = json.loads(args.holdout_report.read_text(encoding="utf-8"))
    rep = {
        "schema": "raon-jev-head-report/2",
        "split_strategy": "refit_all_rows_after_canonical_map_holdout",
        "holdout_metrics": {
            k: holdout.get(k)
            for k in ("val_top1", "student_val_top1", "world_graph_val_top1", "per_category_val_top1", "val_ece")
        },
        "head_params": sum(v.numel() for v in head_sd.values()),
        "student_params": sum(v.numel() for v in stu_sd.values()),
        "fp16_tensors": 0,
        "train_samples": n_rows,
        "val_samples": int(holdout.get("val_samples", 0)),
        "refit_head_epochs": args.head_epochs,
        "refit_student_epochs": args.student_epochs,
        "train_top1": round(all_top1, 4),
        "per_category_train_top1": per_cat,
        "student_train_top1": round(stu_hits / max(1, n_rows), 4),
        "train_seconds": round(time.time() - t0, 2),
        "passed": bool(all_top1 >= 0.90 and stu_hits / max(1, n_rows) >= 0.88),
    }
    (MODELS / "raon_jev_head_report.json").write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(json.dumps(rep, indent=2))
    return 0 if rep["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())