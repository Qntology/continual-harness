"""Distill Fly-Mode clear trajectories into `raon_indoor_policy.safetensors` (CPU, 0 VRAM in Rust).

Input : pokemon-emerald-rust/shards/fly_clear_trajectories_vision.jsonl  (runtime-matched 15x9 vision prompts)
Model : hash_obs_prompt_2048 -> 384 -> 192 -> 6  (GELU tanh, F32; class 5 = ABSTAIN)
        + unit-normalized 192-d h2 per-map centroids `ood_protos` & scalar `ood_cos_thresh`
Output: pokemon-emerald-rust/models/raon_indoor_policy.safetensors + raon_indoor_policy_report.json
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
import distill_raon_tap_student as T  # noqa: E402

ROOT = HERE.parents[1]
SRC = ROOT / "pokemon-emerald-rust" / "shards" / "fly_clear_trajectories_vision.jsonl"
REPORT_SRC = ROOT / "pokemon-emerald-rust" / "reports" / "parallel" / "fly_clear_report.json"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
HID1, HID2, N_ACT = 384, 192, 6
ABSTAIN_CLASS = 5
# Must match Rust INDOOR_MAP_* weights.
MAP_TOKEN_WEIGHT = 4.5
MAP_BIGRAM_WEIGHT = 2.0


def hash_indoor_prompt_2048(prompt: str) -> np.ndarray:
    """Bit-exact FNV-1a 64-bit hashed 2048-d feature vector matching Rust `hash_indoor_prompt_2048` (4 salted `map=` hashes)."""
    toks = [t for t in prompt.lower().split() if t]
    v = np.zeros(2048, dtype=np.float32)
    for i, t in enumerate(toks):
        if t.startswith("map="):
            for k in range(4):
                hk = T.fnv1a_64(f"mk{k}:{t}")
                idx = hk & 2047
                v[idx] += MAP_TOKEN_WEIGHT if ((hk >> 63) == 0) else -MAP_TOKEN_WEIGHT
        else:
            h = T.fnv1a_64(t)
            idx = h & 2047
            v[idx] += 1.0 if ((h >> 63) == 0) else -1.0
        if i + 1 < len(toks):
            bg = f"{t}_{toks[i + 1]}"
            hb = T.fnv1a_64(bg)
            bidx = hb & 2047
            bw = MAP_BIGRAM_WEIGHT if t.startswith("map=") else 0.75
            v[bidx] += bw if ((hb >> 63) == 0) else -bw
    n = float(np.linalg.norm(v))
    if n > 1e-8:
        v /= n
    return v


def canonical_key(raw: str) -> str:
    up = raw.strip().upper()
    if up.startswith("MAP_"):
        up = up[4:]
    key = "".join(c for c in up if c.isascii() and c.isalnum())
    if key.endswith("ALT"):
        key = key[:-3]
    return key


def extract_map_key(prompt: str) -> str:
    for tok in prompt.split():
        if tok.startswith("map="):
            return canonical_key(tok[4:])
    return ""


def collect_unseen_indoor_map_keys(id_maps: set[str]) -> list[str]:
    maps_dir = ROOT / "pokemon_env" / "porymap" / "data" / "maps"
    keys: set[str] = set()
    if maps_dir.is_dir():
        for mp in maps_dir.glob("*/map.json"):
            try:
                data = json.loads(mp.read_text(encoding="utf-8"))
            except Exception:
                continue
            if data.get("connections") or []:
                continue
            ck = canonical_key(str(data.get("name") or mp.parent.name))
            if ck and ck not in id_maps:
                keys.add(ck)
    return sorted(keys)


def _synth_indoor_prompt(map_key: str, rng: np.random.Generator) -> str:
    px = int(rng.integers(1, 21))
    py = int(rng.integers(1, 21))
    prev = ("n", "u", "d", "l", "r")[int(rng.integers(0, 5))]
    vc = int(rng.integers(0, 4))
    h3 = "".join(("n", "u", "d", "l", "r")[int(rng.integers(0, 5))] for _ in range(3))
    rw = int(rng.integers(5, 16))
    rh = int(rng.integers(5, 14))
    cx = int(rng.integers(1, max(2, rw)))
    cy = int(rng.integers(1, max(2, rh)))
    toks = [f"map={map_key}", f"pos={px},{py}", f"prev={prev}", f"vc={vc}", f"h3={h3}"]
    for dy in range(-4, 5):
        for dx in range(-7, 8):
            if dx == 0 and dy == 0:
                continue
            tag = "t" if max(abs(dx), abs(dy)) <= 3 else "o"
            wx, wy = cx + dx, cy + dy
            in_room = 1 <= wx <= rw and 1 <= wy <= rh
            if not in_room:
                ch = "u" if rng.random() < 0.70 else "x"
            else:
                r = float(rng.random())
                if r < 0.72:
                    ch = "f"
                elif r < 0.88:
                    ch = "x"
                elif r < 0.92:
                    ch = "w"
                elif r < 0.95:
                    ch = "d"
                elif r < 0.97:
                    ch = "n"
                elif r < 0.985:
                    ch = "s"
                else:
                    ch = "l"
            toks.append(f"{tag}{dx}_{dy}={ch}")
    return " ".join(toks)


def split_unseen_maps(unseen_maps: list[str], rng: np.random.Generator) -> tuple[list[str], list[str]]:
    if not unseen_maps:
        unseen_maps = [f"UNSEENINDOORROOM{i:03d}" for i in range(1, 81)]
    shuffled = list(unseen_maps)
    rng.shuffle(shuffled)
    n_tr_maps = max(1, int(0.75 * len(shuffled)))
    if n_tr_maps >= len(shuffled) and len(shuffled) > 1:
        n_tr_maps = len(shuffled) - 1
    tr_maps = shuffled[:n_tr_maps]
    va_maps = shuffled[n_tr_maps:] if n_tr_maps < len(shuffled) else shuffled
    return tr_maps, va_maps


def _swap_map_in_prompt(prompt: str, mk: str, jitter_pos: bool, rng: np.random.Generator) -> str:
    parts = prompt.split()
    out: list[str] = []
    for t in parts:
        if t.startswith("map="):
            out.append(f"map={mk}")
        elif jitter_pos and t.startswith("pos="):
            out.append(f"pos={int(rng.integers(1, 26))},{int(rng.integers(1, 26))}")
        else:
            out.append(t)
    return " ".join(out)


def _augment_prompt_tokens(
    prompt: str,
    rng: np.random.Generator,
    map_dropout: float,
) -> str:
    toks = [
        t for t in prompt.split()
        if not (t.startswith("o") and rng.random() < 0.15)
    ]
    if map_dropout > 0.0 and rng.random() < map_dropout:
        toks = [t for t in toks if not t.startswith("map=")]
    return " ".join(toks)


def make_paired_swaps(
    row_list: list[dict[str, object]],
    map_pool: list[str],
    rng: np.random.Generator,
    n_synth: int = 450,
) -> list[str]:
    out: list[str] = []
    for idx_r, r in enumerate(row_list):
        src = str(r["prompt"])
        mk1 = map_pool[int(rng.integers(0, len(map_pool)))]
        out.append(_swap_map_in_prompt(src, mk1, jitter_pos=False, rng=rng))
        if idx_r % 2 == 0:
            mk2 = map_pool[int(rng.integers(0, len(map_pool)))]
            out.append(_swap_map_in_prompt(src, mk2, jitter_pos=True, rng=rng))
    for _ in range(n_synth):
        mk = map_pool[int(rng.integers(0, len(map_pool)))]
        out.append(_synth_indoor_prompt(mk, rng))
    return out


def build_ood_samples(
    rows: list[dict[str, object]],
    unseen_maps: list[str],
    rng: np.random.Generator,
) -> tuple[list[str], list[str]]:
    tr_maps, va_maps = split_unseen_maps(unseen_maps, rng)

    def make_val_pool(map_pool: list[str], count: int) -> list[str]:
        out: list[str] = []
        n_swap = count // 2
        for i in range(count):
            mk = map_pool[int(rng.integers(0, len(map_pool)))]
            if i < n_swap and rows:
                src = str(rows[int(rng.integers(0, len(rows)))]["prompt"])
                out.append(_swap_map_in_prompt(src, mk, jitter_pos=(rng.random() < 0.5), rng=rng))
            else:
                out.append(_synth_indoor_prompt(mk, rng))
        return out

    n_ood_val = max(200, int(0.25 * len(rows)))
    return make_paired_swaps(rows, tr_maps, rng), make_val_pool(va_maps, n_ood_val)


class IndoorPolicy(nn.Module):
    def __init__(self) -> None:
        super().__init__()
        self.fc1 = nn.Linear(2048, HID1)
        self.fc2 = nn.Linear(HID1, HID2)
        self.fc3 = nn.Linear(HID2, N_ACT)
        self.drop = nn.Dropout(0.15)

    def encode_h2(self, x: torch.Tensor) -> torch.Tensor:
        h1 = F.gelu(self.fc1(x), approximate="tanh")
        return F.gelu(self.fc2(h1), approximate="tanh")

    def forward_with_h2(self, x: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        h1 = self.drop(F.gelu(self.fc1(x), approximate="tanh"))
        h2 = F.gelu(self.fc2(h1), approximate="tanh")
        return h2, self.fc3(self.drop(h2))

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return self.forward_with_h2(x)[1]


def train_epochs(
    seed: int,
    X_tr: torch.Tensor,
    y_tr: torch.Tensor,
    w_tr: torch.Tensor,
    m_tr: torch.Tensor,
    X_va: torch.Tensor | None = None,
    y_va: torch.Tensor | None = None,
    epochs: int = 320,
) -> tuple[IndoorPolicy, float, float, float, int]:
    torch.manual_seed(seed)
    rng = np.random.default_rng(seed)
    model = IndoorPolicy()
    opt = torch.optim.AdamW(model.parameters(), lr=2.5e-3, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=epochs)
    best_acc, best_hi80, best_cov, best_sd = -1.0, 0.0, 0.0, None
    best_epoch = epochs
    n = len(X_tr)
    for ep in range(epochs):
        model.train()
        perm = rng.permutation(n)
        for b0 in range(0, n, 128):
            bi = torch.from_numpy(perm[b0 : b0 + 128]).long()
            xb, yb, wb, mb = X_tr[bi], y_tr[bi], w_tr[bi], m_tr[bi]
            h2_raw, logits = model.forward_with_h2(xb)
            loss = (F.cross_entropy(logits, yb, reduction="none", label_smoothing=0.02) * wb).mean()
            h2_u = F.normalize(h2_raw, dim=-1)
            is_id = yb != ABSTAIN_CLASS
            is_ood = yb == ABSTAIN_CLASS
            if is_id.any() and is_ood.any():
                cos_io = h2_u[is_id] @ h2_u[is_ood].T
                loss = loss + 2.5 * F.relu(cos_io - 0.05).pow(2).mean()
            if int(is_id.sum()) >= 2:
                mi = mb[is_id]
                same = (mi.unsqueeze(1) == mi.unsqueeze(0)) & (mi.unsqueeze(1) >= 0)
                if same.any():
                    cos_ii = h2_u[is_id] @ h2_u[is_id].T
                    loss = loss + 0.20 * F.relu(0.75 - cos_ii[same]).pow(2).mean()
            opt.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
        sched.step()
        if X_va is not None and y_va is not None and ep >= epochs // 3 and ((ep + 1) % 10 == 0 or ep == epochs - 1):
            model.eval()
            with torch.no_grad():
                probs = F.softmax(model(X_va), dim=-1)
                mx, pred = probs.max(-1)
                acc = float((pred == y_va).float().mean())
                hi = mx >= 0.80
                hi_acc = float((pred[hi] == y_va[hi]).float().mean()) if hi.any() else 0.0
                cov = float(hi.float().mean())
                if (acc, hi_acc) >= (best_acc, best_hi80):
                    best_acc, best_hi80, best_cov = acc, hi_acc, cov
                    best_epoch = ep + 1
                    best_sd = {k: v.clone() for k, v in model.state_dict().items()}
    if best_sd is not None:
        model.load_state_dict(best_sd)
    return model, best_acc, best_hi80, best_cov, best_epoch


def load_verified_rows() -> list[dict[str, object]]:
    raw_rows = [json.loads(l) for l in SRC.read_text(encoding="utf-8").splitlines() if l.strip()]
    eligible_stages: set[str] | None = None
    if REPORT_SRC.exists():
        rep = json.loads(REPORT_SRC.read_text(encoding="utf-8"))
        stages_meta = rep.get("stages") or {}
        eligible_stages = {
            k
            for k, v in stages_meta.items()
            if v.get("cleared") or (int(v.get("trainers_defeated_delta", 0)) >= 4 and int(v.get("samples", 0)) >= 50)
        }
    if eligible_stages:
        filtered = [r for r in raw_rows if r.get("stage") in eligible_stages]
        if len(filtered) >= 80:
            raw_rows = filtered
    grouped: dict[str, dict[int, float]] = {}
    prompt_cleared: dict[str, bool] = {}
    prompt_core: dict[str, bool] = {}
    for r in raw_rows:
        p = str(r["prompt"])
        a = int(r["action"])
        is_core = not bool(r.get("funnel", False))
        wt = (2.0 if r.get("cleared") else 1.5) * (2.0 if is_core else 1.0)
        grouped.setdefault(p, {})[a] = grouped.get(p, {}).get(a, 0.0) + wt
        prompt_cleared[p] = prompt_cleared.get(p, False) or bool(r.get("cleared"))
        prompt_core[p] = prompt_core.get(p, False) or is_core
    return [
        {
            "prompt": p,
            "action": max(votes.items(), key=lambda kv: (kv[1], -kv[0]))[0],
            "cleared": prompt_cleared[p],
            "is_core": prompt_core[p],
        }
        for p, votes in grouped.items()
    ]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--map-token-weight", type=float, default=4.5)
    ap.add_argument("--map-bigram-weight", type=float, default=2.0)
    ap.add_argument("--map-dropout", type=float, default=0.0)
    args = ap.parse_args()
    global MAP_TOKEN_WEIGHT, MAP_BIGRAM_WEIGHT
    MAP_TOKEN_WEIGHT = float(args.map_token_weight)
    MAP_BIGRAM_WEIGHT = float(args.map_bigram_weight)
    rng = np.random.default_rng(20260518)
    rows = load_verified_rows()
    if len(rows) < 20:
        print(f"too few unique samples: {len(rows)}")
        return 2
    core_mask = torch.tensor([bool(r["is_core"]) for r in rows], dtype=torch.bool)
    X_pos = torch.from_numpy(np.stack([hash_indoor_prompt_2048(str(r["prompt"])) for r in rows])).float()
    y_pos = torch.tensor([int(r["action"]) for r in rows], dtype=torch.long)
    w_pos = torch.tensor([2.0 if r["is_core"] else 1.0 for r in rows], dtype=torch.float32)

    map_keys = [extract_map_key(str(r["prompt"])) for r in rows]
    id_maps = sorted({m for m in map_keys if m})
    map_to_idx = {m: i for i, m in enumerate(id_maps)}
    m_pos = torch.tensor([map_to_idx.get(m, -1) for m in map_keys], dtype=torch.long)
    unseen_maps = collect_unseen_indoor_map_keys(set(id_maps))
    tr_maps, va_maps = split_unseen_maps(unseen_maps, np.random.default_rng(20260518))

    # Canonical-map-disjoint validation: no prompt from a validation map may
    # appear in the training side. This replaces the old random-row split,
    # which put nearly identical prompts from the same map on both sides.
    val_maps = {m for m in id_maps if sum(m.encode("utf-8")) % 5 == 0}
    if not val_maps or len(val_maps) >= len(id_maps):
        val_maps = {sorted(id_maps)[-1]}
    va_map_idx = [i for i, m in enumerate(map_keys) if m in val_maps]
    tr_map_idx = [i for i, m in enumerate(map_keys) if m not in val_maps]
    if not va_map_idx or not tr_map_idx:
        raise SystemExit("map-disjoint split requires both train and validation maps")
    tr_rows_sub = [rows[i] for i in tr_map_idx]
    ood_tr_prompts, ood_va_prompts = build_ood_samples(tr_rows_sub, unseen_maps, rng)
    X_ood_tr = torch.from_numpy(np.stack([hash_indoor_prompt_2048(p) for p in ood_tr_prompts])).float()
    y_ood_tr = torch.full((len(ood_tr_prompts),), ABSTAIN_CLASS, dtype=torch.long)
    w_ood_tr = torch.full((len(ood_tr_prompts),), 1.0, dtype=torch.float32)
    m_ood_tr = torch.full((len(ood_tr_prompts),), -1, dtype=torch.long)
    X_ood_va = torch.from_numpy(np.stack([hash_indoor_prompt_2048(p) for p in ood_va_prompts])).float()
    y_ood_va = torch.full((len(ood_va_prompts),), ABSTAIN_CLASS, dtype=torch.long)

    rng_aug = np.random.default_rng(99)
    Xp_aug = torch.from_numpy(
        np.stack([
            hash_indoor_prompt_2048(
                _augment_prompt_tokens(str(r["prompt"]), rng_aug, args.map_dropout)
            )
            for r in rows
        ])
    ).float()
    rng_aug2 = np.random.default_rng(101)
    Xp_aug2 = torch.from_numpy(
        np.stack([
            hash_indoor_prompt_2048(
                _augment_prompt_tokens(str(r["prompt"]), rng_aug2, args.map_dropout)
            )
            for r in rows
        ])
    ).float()
    w_aug = w_pos * 0.60

    rng_p = np.random.default_rng(42)
    Xp = torch.from_numpy(
        np.stack(
            [
                hash_indoor_prompt_2048(
                    " ".join(t for t in str(r["prompt"]).split() if not (t.startswith("o") and rng_p.random() < 0.15))
                )
                for r in rows
            ]
        )
    ).float()

    va_t = torch.tensor(va_map_idx, dtype=torch.long)
    tr_t = torch.tensor(tr_map_idx, dtype=torch.long)
    t0 = time.time()

    # Leak-free paired swaps built strictly from map-disjoint training rows.
    X_tr_all = torch.cat([X_pos[tr_t], Xp_aug[tr_t], Xp_aug2[tr_t], X_ood_tr], dim=0)
    y_tr_all = torch.cat([y_pos[tr_t], y_pos[tr_t], y_pos[tr_t], y_ood_tr], dim=0)
    w_tr_all = torch.cat([w_pos[tr_t], w_aug[tr_t], w_aug[tr_t], w_ood_tr], dim=0)
    m_tr_all = torch.cat([m_pos[tr_t], m_pos[tr_t], m_pos[tr_t], m_ood_tr], dim=0)
    X_va_all = torch.cat([X_pos[va_t], X_ood_va], dim=0)
    y_va_all = torch.cat([y_pos[va_t], y_ood_va], dim=0)

    val_model, unseen_val_top1, unseen_val_hi80_acc, unseen_val_hi80_cov, best_epoch = train_epochs(
        20260518, X_tr_all, y_tr_all, w_tr_all, m_tr_all, X_va_all, y_va_all, epochs=320
    )

    ood_final_prompts = make_paired_swaps(rows, tr_maps, np.random.default_rng(20260520))
    X_ood_final = torch.from_numpy(np.stack([hash_indoor_prompt_2048(p) for p in ood_final_prompts])).float()
    y_ood_final = torch.full((len(ood_final_prompts),), ABSTAIN_CLASS, dtype=torch.long)
    w_ood_final = torch.full((len(ood_final_prompts),), 1.0, dtype=torch.float32)
    m_ood_final = torch.full((len(ood_final_prompts),), -1, dtype=torch.long)
    X_fin = torch.cat([X_pos, Xp_aug, Xp_aug2, X_ood_final], dim=0)
    y_fin = torch.cat([y_pos, y_pos, y_pos, y_ood_final], dim=0)
    w_fin = torch.cat([w_pos, w_aug, w_aug, w_ood_final], dim=0)
    m_fin = torch.cat([m_pos, m_pos, m_pos, m_ood_final], dim=0)
    final_model, _, _, _, _ = train_epochs(
        20260518, X_fin, y_fin, w_fin, m_fin, epochs=max(20, best_epoch)
    )
    final_model.eval()
    val_model.eval()
    with torch.no_grad():
        train_acc = float((val_model(X_tr_all).argmax(-1) == y_tr_all).float().mean())
        id_val_probs = F.softmax(val_model(X_pos[va_t]), dim=-1)
        id_val_mx, id_val_pred = id_val_probs.max(-1)
        id_map_val_top1 = float((id_val_pred == y_pos[va_t]).float().mean())
        id_map_val_hi = id_val_mx >= 0.80
        id_map_val_hi80_acc = (
            float((id_val_pred[id_map_val_hi] == y_pos[va_t][id_map_val_hi]).float().mean())
            if id_map_val_hi.any() else 0.0
        )
        id_map_val_hi80_cov = float(id_map_val_hi.float().mean())

        # Per-map L2-normalized h2 centroids & calibrated cosine OOD threshold (F32 only)
        h2_pos = F.normalize(final_model.encode_h2(X_pos), dim=-1)
        proto_rows: list[torch.Tensor] = []
        for mk in id_maps:
            mask_m = torch.tensor([m == mk for m in map_keys], dtype=torch.bool)
            centroid = F.normalize(h2_pos[mask_m].mean(dim=0, keepdim=True), dim=-1).squeeze(0)
            proto_rows.append(centroid)
        ood_protos = torch.stack(proto_rows, dim=0).float().cpu().contiguous()

        h2_ood_va = F.normalize(final_model.encode_h2(X_ood_va), dim=-1)
        max_cos_id = (h2_pos @ ood_protos.T).max(dim=-1).values
        max_cos_ood = (h2_ood_va @ ood_protos.T).max(dim=-1).values
        p01_id = float(torch.quantile(max_cos_id, 0.01))
        p99_ood = float(torch.quantile(max_cos_ood, 0.99))
        ood_cos_thresh = float(max(0.35, min(0.90, min(p01_id - 0.03, 0.5 * (p01_id + p99_ood)))))

        probs = F.softmax(final_model(X_pos), dim=-1)
        mx, pred = probs.max(-1)
        id_gate = (pred != ABSTAIN_CLASS) & (max_cos_id >= ood_cos_thresh)
        all_fit_top1 = float(((pred == y_pos) & id_gate).float().mean())
        core_fit_top1 = float(((pred[core_mask] == y_pos[core_mask]) & id_gate[core_mask]).float().mean())
        core_conf_ge_080 = float(((mx[core_mask] >= 0.80) & id_gate[core_mask]).float().mean())
        conf_hi = float(((mx >= 0.80) & id_gate).float().mean())
        id_cos_pass_rate = float((max_cos_id >= ood_cos_thresh).float().mean())

        h2_p = F.normalize(final_model.encode_h2(Xp), dim=-1)
        max_cos_p = (h2_p @ ood_protos.T).max(dim=-1).values
        prp = F.softmax(final_model(Xp), dim=-1)
        mxp, predp = prp.max(-1)
        p_gate = (predp != ABSTAIN_CLASS) & (max_cos_p >= ood_cos_thresh)
        pert_all_top1 = float(((predp == y_pos) & p_gate).float().mean())
        pert_core_top1 = float(((predp[core_mask] == y_pos[core_mask]) & p_gate[core_mask]).float().mean())
        hi_p = (mxp >= 0.80) & p_gate
        pert_hi80_acc = float((predp[hi_p] == y_pos[hi_p]).float().mean()) if hi_p.any() else 0.0

        pred_ood_va = F.softmax(final_model(X_ood_va), dim=-1).argmax(-1)
        ood_abstain = (pred_ood_va == ABSTAIN_CLASS) | (max_cos_ood < ood_cos_thresh)
        ood_val_abstain_acc = float(ood_abstain.float().mean())
        ood_softmax_only_acc = float((pred_ood_va == ABSTAIN_CLASS).float().mean())
        ood_cos_only_acc = float((max_cos_ood < ood_cos_thresh).float().mean())

    passed = bool(
        core_fit_top1 >= 0.98
        and pert_core_top1 >= 0.94
        and pert_hi80_acc >= 0.96
        and ood_val_abstain_acc >= 0.95
        and id_cos_pass_rate >= 0.98
        and id_map_val_top1 >= 0.85
        and unseen_val_top1 >= 0.88
        and unseen_val_hi80_acc >= 0.90
    )
    sd = {k: v.detach().float().cpu().contiguous() for k, v in final_model.state_dict().items() if k.startswith("fc")}
    sd = {k: (v.reshape(1, -1) if k.endswith(".bias") else v) for k, v in sd.items()}
    sd["ood_protos"] = ood_protos
    sd["ood_cos_thresh"] = torch.tensor([ood_cos_thresh], dtype=torch.float32)
    assert all(v.dtype == torch.float32 for v in sd.values())
    MODELS.mkdir(parents=True, exist_ok=True)
    save_file(sd, str(MODELS / "raon_indoor_policy.safetensors"))
    rep = {
        "schema": "raon-indoor-policy-report/5",
        "prompt_format": "vision_15x9",
        "split_strategy": "canonical_map_disjoint_fold_0",
        "map_token_weight": MAP_TOKEN_WEIGHT,
        "map_bigram_weight": MAP_BIGRAM_WEIGHT,
        "map_dropout": float(args.map_dropout),
        "val_maps": sorted(val_maps),
        "best_epoch": int(best_epoch),
        "samples": len(rows),
        "core_samples": int(core_mask.sum().item()),
        "funnel_samples": int((~core_mask).sum().item()),
        "cleared_samples": int(sum(1 for r in rows if r.get("cleared"))),
        "ood_train_samples": int(len(X_ood_tr)),
        "final_ood_train_samples": int(len(X_ood_final)),
        "ood_val_samples": int(len(X_ood_va)),
        "unseen_indoor_maps_total": len(unseen_maps),
        "id_maps": id_maps,
        "n_ood_protos": int(ood_protos.shape[0]),
        "ood_cos_thresh": round(ood_cos_thresh, 4),
        "p01_id_cos": round(p01_id, 4),
        "p99_ood_cos": round(p99_ood, 4),
        "id_cos_pass_rate": round(id_cos_pass_rate, 4),
        "ood_val_abstain_acc": round(ood_val_abstain_acc, 4),
        "ood_softmax_only_acc": round(ood_softmax_only_acc, 4),
        "ood_cos_only_acc": round(ood_cos_only_acc, 4),
        "train_samples": int(len(X_tr_all)),
        "val_samples": int(len(X_va_all)),
        "train_top1": round(train_acc, 4),
        "id_map_val_top1": round(id_map_val_top1, 4),
        "id_map_val_hi80_acc": round(id_map_val_hi80_acc, 4),
        "id_map_val_hi80_cov": round(id_map_val_hi80_cov, 4),
        "unseen_val_top1": round(unseen_val_top1, 4),
        "unseen_val_hi80_acc": round(unseen_val_hi80_acc, 4),
        "unseen_val_hi80_cov": round(unseen_val_hi80_cov, 4),
        "all_fit_top1": round(all_fit_top1, 4),
        "core_fit_top1": round(core_fit_top1, 4),
        "core_conf_ge_0.80": round(core_conf_ge_080, 4),
        "frac_conf_ge_0.80": round(conf_hi, 4),
        "pert_all_top1": round(pert_all_top1, 4),
        "pert_core_top1": round(pert_core_top1, 4),
        "pert_hi80_acc": round(pert_hi80_acc, 4),
        "params": int(sum(v.numel() for v in sd.values())),
        "train_seconds": round(time.time() - t0, 2),
        "passed": passed,
    }
    (MODELS / "raon_indoor_policy_report.json").write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(json.dumps(rep, indent=2))
    return 0 if rep["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
