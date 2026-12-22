"""Distill clean-room PokeVisionStudent (F32) + GemmaDensePatchHead-PokeUI (5,913,600 F32)
from offline EmbeddingGemma-2 teacher targets (`gemma2_vision_teacher.npz`).

ZERO EmbeddingGemma-2 weights are included in any exported .safetensors file.
Exports F32-only:
  - pokemon-emerald-rust/models/poke_vision_student.safetensors
  - pokemon-emerald-rust/models/gemma_dense_poke_ui_head.safetensors (5,913,600 params, VHA absorbed in FP64)
  - pokemon-emerald-rust/shards/ui_vision_dataset.npz (updated with student_taps & new EmbeddingGemma-2 protos)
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
from safetensors.torch import save_file
from torch import nn

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import distill_poke_ui_head as D  # noqa: E402
import extract_gemma2_teacher as E  # noqa: E402
import poke_shard_dump as P  # noqa: E402
import poke_vha as V  # noqa: E402
import shard_io as S  # noqa: E402
from torch_optim_utils import AdamWNoLerp  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
DEVICE = torch.device("cpu")


def _td(array) -> torch.Tensor:
    return torch.from_numpy(array).to(DEVICE)


def _norms_batched(model, taps: torch.Tensor, batch: int = 256) -> tuple[torch.Tensor, torch.Tensor]:
    g_norms, raw_norms = [], []
    for i in range(0, len(taps), batch):
        out = model(taps[i : i + batch])
        g_norms.append(out["g_raw"].norm(dim=-1))
        raw_norms.append(out["raw"].norm(dim=-1).reshape(-1))
    return torch.cat(g_norms), torch.cat(raw_norms)


def _pooled_batched(model, taps: torch.Tensor, batch: int = 256) -> torch.Tensor:
    pooled = []
    for i in range(0, len(taps), batch):
        pooled.append(model(taps[i : i + batch])["pooled"])
    return torch.cat(pooled, dim=0)


def rms_norm(x: torch.Tensor, w: torch.Tensor, eps: float = 1e-6) -> torch.Tensor:
    return x * torch.rsqrt(x.pow(2).mean(-1, keepdim=True) + eps) * w


class VisionBlock(nn.Module):
    def __init__(self, d: int = 384, heads: int = 6, mlp: int = 1024):
        super().__init__()
        self.d, self.heads, self.hd = d, heads, d // heads
        self.norm1 = nn.Parameter(torch.ones(d))
        self.qkv = nn.Linear(d, 3 * d)
        self.proj = nn.Linear(d, d)
        self.norm2 = nn.Parameter(torch.ones(d))
        self.fc1 = nn.Linear(d, mlp)
        self.fc2 = nn.Linear(mlp, d)

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        b, n, d = x.shape
        h1 = rms_norm(x, self.norm1)
        qkv = self.qkv(h1).view(b, n, 3, self.heads, self.hd)
        q, k, v = qkv.unbind(dim=2)
        q, k, v = q.transpose(1, 2), k.transpose(1, 2), v.transpose(1, 2)
        att = torch.softmax((q @ k.transpose(-1, -2)) / math.sqrt(self.hd), dim=-1)
        y = (att @ v).transpose(1, 2).contiguous().view(b, n, d)
        x = x + self.proj(y)
        h2 = rms_norm(x, self.norm2)
        return x + self.fc2(F.gelu(self.fc1(h2), approximate="tanh"))


class PokeVisionStudent(nn.Module):
    """Clean-room 28px translation-invariant per-patch 184d -> [24, 768] vision student."""

    def __init__(self, in_dim: int = 184, hid: int = 768, out_dim: int = 768):
        super().__init__()
        self.in_norm = nn.Parameter(torch.ones(in_dim))
        self.skip = nn.Linear(in_dim, out_dim, bias=False)
        nn.init.orthogonal_(self.skip.weight)
        self.fc1 = nn.Linear(in_dim, hid)
        self.fc2 = nn.Linear(hid, out_dim)

    def forward(self, feat_24x184: torch.Tensor) -> torch.Tensor:
        xn = rms_norm(feat_24x184, self.in_norm)
        return self.skip(xn) + self.fc2(F.gelu(self.fc1(xn), approximate="tanh"))

    def export_f32(self) -> dict[str, torch.Tensor]:
        return {
            "in_norm.weight": self.in_norm.detach().cpu().float().contiguous(),
            "skip.weight": self.skip.weight.detach().cpu().float().contiguous(),
            "fc1.weight": self.fc1.weight.detach().cpu().float().contiguous(),
            "fc1.bias": self.fc1.bias.detach().cpu().float().contiguous(),
            "fc2.weight": self.fc2.weight.detach().cpu().float().contiguous(),
            "fc2.bias": self.fc2.bias.detach().cpu().float().contiguous(),
        }


def extract_184_batch(rgb_u8: np.ndarray) -> torch.Tensor:
    out = np.empty((len(rgb_u8), 24, 184), dtype=np.float32)
    for i, a in enumerate(rgb_u8):
        for r in range(4):
            for c in range(6):
                out[i, r * 6 + c] = P.cell_descriptor(a[r * 28 : (r + 1) * 28, c * 28 : (c + 1) * 28], r, c)
    return _td(out)


def gram_mat(x: torch.Tensor) -> torch.Tensor:
    u = F.normalize(x, dim=-1)
    return torch.bmm(u, u.transpose(1, 2))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--seed", type=int, default=20260501)
    ap.add_argument("--student-epochs", type=int, default=80)
    ap.add_argument("--head-epochs", type=int, default=80)
    ap.add_argument("--extra-scenes", type=int, default=2560)
    ap.add_argument("--bs", type=int, default=32)
    ap.add_argument("--bs-head", type=int, default=128)
    ap.add_argument("--skip-student", action="store_true")
    ap.add_argument("--live-frames", type=Path, default=None, help="optional live_emerald_frames_v2.npz")
    ap.add_argument("--init-head", type=Path, default=None, help="optional converged gemma_dense_poke_ui_head.safetensors for warm-start")
    ap.add_argument("--head-lr", type=float, default=1e-3)
    ap.add_argument("--device", choices=["cpu", "cuda", "directml"], default="cpu")
    a = ap.parse_args()

    global DEVICE
    if a.device == "directml":
        import torch_directml
        DEVICE = torch_directml.device()
    elif a.device == "cuda" and torch.cuda.is_available():
        DEVICE = torch.device("cuda")
    else:
        DEVICE = torch.device("cpu")
    torch.manual_seed(a.seed)
    np.random.seed(a.seed)
    MODELS.mkdir(parents=True, exist_ok=True)

    z = np.load(SHARDS / "gemma2_vision_teacher.npz")
    feats_640 = extract_184_batch(z["rgb_168x112"])
    t_taps = _td(z["teacher_patch_taps"]).float()
    t_taps_rms = t_taps / (t_taps.pow(2).mean(-1, keepdim=True).sqrt() + 1e-6)
    t_g768 = _td(z["teacher_global_768"]).float()
    labels_640 = _td(z["labels"]).long()
    is_val_640 = _td(z["is_val"]).bool()
    crop_scene_640 = _td(z["crop_scene"]).long()
    crop_mask_640 = _td(z["crop_mask"]).float()
    crop_pos_640 = _td(z["crop_pos"]).long()
    crop_neg_640 = _td(z["crop_neg"]).long()
    crop_is_val_640 = _td(z["crop_is_val"]).bool()
    protos = _td(z["protos"]).float()
    gh, gw = [int(x) for x in z["grid"]]

    tr_s = torch.nonzero(~is_val_640).squeeze(-1)
    va_s = torch.nonzero(is_val_640).squeeze(-1)

    # ---------------- Stage 1: Distill or load translation-invariant PokeVisionStudent
    student_path = MODELS / "poke_vision_student.safetensors"
    student = PokeVisionStudent()
    t0 = time.time()
    if a.skip_student and student_path.exists():
        wsd = S.read_safetensors_f32(student_path)
        student.load_state_dict({
            (k.replace(".weight", "") if k.endswith(("norm.weight", "norm1.weight", "norm2.weight")) else k): _td(v)
            for k, v in wsd.items()
        })
        student = student.to(DEVICE)
        student.eval()
        print(f"[Student] Loaded existing {student_path.name} (--skip-student)")
    else:
        student = student.to(DEVICE)
        opt_s = (
            AdamWNoLerp(student.parameters(), lr=2e-3, weight_decay=5e-2)
            if DEVICE.type == "privateuseone"
            else torch.optim.AdamW(student.parameters(), lr=2e-3, weight_decay=5e-2)
        )
        steps_s = math.ceil(len(tr_s) / a.bs)
        sched_s = torch.optim.lr_scheduler.OneCycleLR(opt_s, max_lr=2e-3, total_steps=a.student_epochs * steps_s, pct_start=0.1)
        best_score_s, best_p_cos, best_g_cos = -1.0, 0.0, 0.0
        best_student_full = None
        eye_184 = torch.eye(184, device=DEVICE)
        for ep in range(a.student_epochs):
            student.train()
            perm = tr_s[torch.randperm(len(tr_s), device=DEVICE)]
            for i in range(0, len(perm), a.bs):
                b = perm[i : i + a.bs]
                xin = feats_640[b] + 0.04 * torch.randn_like(feats_640[b]) * feats_640[b].std()
                pred = student(xin)
                tgt = t_taps_rms[b]
                cos_loss = (1.0 - (F.normalize(pred, dim=-1) * F.normalize(tgt, dim=-1)).sum(-1)).mean()
                l1_loss = F.smooth_l1_loss(pred, tgt)
                gram_loss = F.mse_loss(gram_mat(pred), gram_mat(tgt))
                ortho_loss = F.mse_loss(student.skip.weight.T @ student.skip.weight, eye_184)
                loss = 2.0 * cos_loss + 2.0 * gram_loss + 0.5 * l1_loss + 0.15 * ortho_loss
                opt_s.zero_grad()
                loss.backward()
                torch.nn.utils.clip_grad_norm_(student.parameters(), 1.0)
                opt_s.step()
                sched_s.step()
            if (ep + 1) % 10 == 0 or ep == a.student_epochs - 1:
                student.eval()
                with torch.no_grad():
                    vp = student(feats_640[va_s])
                    vt = t_taps_rms[va_s]
                    p_cos = (F.normalize(vp, dim=-1) * F.normalize(vt, dim=-1)).sum(-1).mean().item()
                    g_cos = F.cosine_similarity(gram_mat(vp).flatten(1), gram_mat(vt).flatten(1)).mean().item()
                print(f"[Student ep {ep+1:3d}] val_patch_cos={p_cos:.4f} val_gram_cos={g_cos:.4f}")
                if p_cos + g_cos > best_score_s:
                    best_score_s = p_cos + g_cos
                    best_p_cos, best_g_cos = p_cos, g_cos
                    best_student_full = {k: v.detach().cpu().clone() for k, v in student.state_dict().items()}

        assert best_student_full is not None
        student.load_state_dict(best_student_full)
        student.eval()
        best_sd = student.export_f32()
        V.export_safetensors_f32(best_sd, student_path)
        (MODELS / "poke_vision_student_report.json").write_text(json.dumps({
            "params": sum(v.numel() for v in best_sd.values()),
            "val_patch_cos": round(best_p_cos, 6),
            "val_gram_cos": round(best_g_cos, 6),
            "elapsed_s": round(time.time() - t0, 2),
        }, indent=2))

    with torch.no_grad():
        s_taps_640 = torch.cat([student(feats_640[i : i + 64]) for i in range(0, len(feats_640), 64)], dim=0)
    assert torch.isfinite(s_taps_640).all()

    # ---------------- Stage 2: Generate extra clean-room scenes -> 3,200 total for DenseHead
    import random
    from PIL import Image
    rng_ex = random.Random(a.seed + 101)
    ex_feats, ex_labs, ex_val = [], [], []
    ex_cs, ex_cm, ex_cp, ex_cn, ex_cv = [], [], [], [], []
    base_idx = len(s_taps_640)
    for idx in range(a.extra_scenes):
        scr = E.STRATIFIED_SCREENS[idx % len(E.STRATIFIED_SCREENS)]
        if idx % 2 == 0:
            muts = [m for m in E.U.MUTATIONS if rng_ex.random() < (0.06 if m == "UiTrapChrome" else 0.22)]
            st_ex = P.build_state(scr, rng_ex, muts)
            img_ex = P.render(st_ex, 240, 160, rng_ex, gbc=(rng_ex.random() < 0.08))
            if "UiTrapChrome" not in muts and scr in ("dialog", "field_overworld"):
                px = "DIALOG" if scr == "dialog" else "FIELD_ROW3"
                st_ex["slots"].extend([
                    E.U._slot(f"{px}_L", (0.02, 0.76, 0.30, 0.22)),
                    E.U._slot(f"{px}_M", (0.35, 0.76, 0.30, 0.22)),
                    E.U._slot(f"{px}_R", (0.68, 0.76, 0.30, 0.22)),
                ])
            elif "UiTrapChrome" not in muts and scr == "battle_root":
                st_ex["slots"].extend([
                    E.U._slot("BATTLE_ROW3_L", (0.02, 0.76, 0.30, 0.22)),
                    E.U._slot("BATTLE_ROW3_M", (0.35, 0.76, 0.30, 0.22)),
                    E.U._slot("BATTLE_ROW3_R", (0.68, 0.76, 0.30, 0.22)),
                ])
            elif "UiTrapChrome" not in muts and scr == "battle_moves":
                st_ex["slots"].extend([
                    E.U._slot("BMOVE_ROW3_L", (0.02, 0.76, 0.30, 0.22)),
                    E.U._slot("BMOVE_ROW3_M", (0.35, 0.76, 0.30, 0.22)),
                    E.U._slot("BMOVE_ROW3_R", (0.68, 0.76, 0.30, 0.22)),
                ])
        elif idx % 16 == 15:
            # Clean-room synthetic Naming Keyboard / Title Screen -> modal_confirm_yes
            st_ex = P.build_state("modal_confirm", rng_ex, [])
            arr_syn = np.full((160, 240, 3), 240, dtype=np.uint8)
            for ry in range(16, 160, 4):
                arr_syn[ry : ry + 2, :, :] = 225
            arr_syn[0:14, :, :] = (32, 104, 200)  # top bar
            arr_syn[72:152, 16:184, :] = (112, 160, 196)  # keyboard grid
            arr_syn[124:146, 188:228, :] = (232, 208, 72)  # OK button
            for _ in range(18):
                gx = rng_ex.randint(24, 172)
                gy = rng_ex.randint(80, 144)
                arr_syn[gy : gy + 6, gx : gx + 5, :] = (248, 248, 248)
            img_ex = Image.fromarray(arr_syn)
        else:
            st_ex, img_ex = E.render_diverse_scene(scr, rng_ex, 240, 160)
        rgb_168 = np.asarray(img_ex.resize((168, 112), Image.Resampling.BILINEAR), dtype=np.uint8)
        f24 = np.stack([P.cell_descriptor(rgb_168[r * 28 : (r + 1) * 28, c * 28 : (c + 1) * 28], r, c) for r in range(4) for c in range(6)])
        vf = (idx % 7) == 0
        ex_feats.append(f24)
        ex_labs.append(P.label_of(st_ex))
        ex_val.append(vf)
        for sl in st_ex["slots"]:
            cells = P.crop_cells(sl["rect"])
            if not cells:
                continue
            m = np.zeros(24, dtype=np.float32)
            m[cells] = 1.0
            ex_cs.append(base_idx + idx)
            ex_cm.append(m)
            ex_cp.append(P.slot_label(st_ex, sl))
            if scr == "dialog" and sl["label"].startswith("DIALOG_"):
                ex_cn.append(P.PID["field_path_progress"] if (idx % 20 < 17) else P.PID["battle_fight"])
            elif scr == "field_overworld" and sl["label"].startswith("FIELD_ROW3_"):
                ex_cn.append(P.PID["dialog_wait_spinner"])
            elif scr == "battle_root" and sl["label"].startswith("BATTLE_ROW3_"):
                ex_cn.append(P.PID["dialog_wait_spinner"])
            elif scr == "battle_moves" and sl["label"].startswith("BMOVE_ROW3_"):
                ex_cn.append(P.PID["dialog_wait_spinner"])
            else:
                ex_cn.append(P.NEG_PP0 if scr == "battle_moves" else (P.NEG_FAINT if scr == "party_switch" else P.NEG_CHROME))
            ex_cv.append(vf)

    if ex_feats:
        ex_f_t = _td(np.stack(ex_feats)).float()
        with torch.no_grad():
            s_taps_ex = torch.cat([student(ex_f_t[i : i + 64]) for i in range(0, len(ex_f_t), 64)], dim=0)
        s_taps = torch.cat([s_taps_640, s_taps_ex], dim=0)
        labels = torch.cat([labels_640, torch.tensor(ex_labs, dtype=torch.long, device=DEVICE)], dim=0)
        is_val = torch.cat([is_val_640, torch.tensor(ex_val, dtype=torch.bool, device=DEVICE)], dim=0)
        crop_scene = torch.cat([crop_scene_640, torch.tensor(ex_cs, dtype=torch.long, device=DEVICE)], dim=0)
        crop_mask = torch.cat([crop_mask_640, _td(np.stack(ex_cm)).float()], dim=0)
        crop_pos = torch.cat([crop_pos_640, torch.tensor(ex_cp, dtype=torch.long, device=DEVICE)], dim=0)
        crop_neg = torch.cat([crop_neg_640, torch.tensor(ex_cn, dtype=torch.long, device=DEVICE)], dim=0)
        crop_is_val = torch.cat([crop_is_val_640, torch.tensor(ex_cv, dtype=torch.bool, device=DEVICE)], dim=0)
    else:
        s_taps, labels, is_val = s_taps_640, labels_640, is_val_640
        crop_scene, crop_mask, crop_pos, crop_neg, crop_is_val = crop_scene_640, crop_mask_640, crop_pos_640, crop_neg_640, crop_is_val_640

    clean_640 = labels_640 != P.NEG_CHROME
    live_n = 0
    live_tr_idx = torch.empty(0, dtype=torch.long, device=DEVICE)
    live_va_idx = torch.empty(0, dtype=torch.long, device=DEVICE)
    if a.live_frames is not None and a.live_frames.exists():
        lz = np.load(a.live_frames, allow_pickle=False)
        lf_t = extract_184_batch(lz["rgb_168x112"])
        with torch.no_grad():
            s_taps_live = torch.cat([student(lf_t[i : i + 64]) for i in range(0, len(lf_t), 64)], dim=0)
        live_base = len(s_taps)
        live_n = len(s_taps_live)
        s_taps = torch.cat([s_taps, s_taps_live], dim=0)
        l_labs = _td(lz["labels"]).long()
        l_val = _td(lz["is_val"]).bool()
        l_groups = (
            np.asarray(lz["split_group"]).astype(str)
            if "split_group" in lz.files
            else np.array([""] * len(l_labs), dtype=str)
        )
        labels = torch.cat([labels, l_labs], dim=0)
        is_val = torch.cat([is_val, l_val], dim=0)
        crop_scene = torch.cat([crop_scene, _td(lz["crop_scene"]).long() + live_base], dim=0)
        crop_mask = torch.cat([crop_mask, _td(lz["crop_mask"]).float()], dim=0)
        crop_pos = torch.cat([crop_pos, _td(lz["crop_pos"]).long()], dim=0)
        crop_neg = torch.cat([crop_neg, _td(lz["crop_neg"]).long()], dim=0)
        crop_is_val = torch.cat([crop_is_val, _td(lz["crop_is_val"]).bool()], dim=0)
        live_tr_idx = torch.nonzero(~l_val).squeeze(-1) + live_base
        live_va_idx = torch.nonzero(l_val).squeeze(-1) + live_base
        print(f"[LiveFrames] added {live_n} real GBA frames (train={len(live_tr_idx)}, val={len(live_va_idx)})")

    is_clean = torch.cat([clean_640, torch.ones(len(s_taps) - base_idx, dtype=torch.bool, device=DEVICE)])
    tr_s = torch.nonzero((~is_val) & is_clean).squeeze(-1)
    if len(live_tr_idx) > 0:
        tr_s = torch.cat([tr_s, live_tr_idx, live_tr_idx], dim=0)  # 3x total weight for real GBA frames
    va_s = torch.nonzero(is_val & is_clean).squeeze(-1)
    tr_c = torch.nonzero(~crop_is_val).squeeze(-1)
    va_c = torch.nonzero(crop_is_val).squeeze(-1)
    print(f"[DenseHead] total scenes={len(s_taps)} (clean train={len(tr_s)}, clean val={len(va_s)}, crops={len(crop_scene)})")

    head = D.DenseHead(gh, gw).to(DEVICE)
    if a.init_head is not None and a.init_head.exists():
        hsd = S.read_safetensors_f32(a.init_head)
        h_map = head.state()
        with torch.no_grad():
            for name, param in h_map.items():
                if name in hsd and hsd[name].shape == tuple(param.shape):
                    param.copy_(_td(hsd[name]))
            head.vha_v.u.zero_()
            head.vha_k.u.zero_()
        print(f"[DenseHead] Warm-started from {a.init_head.name}")
    assert sum(p.numel() for p in head.state().values()) == D.PARAMS
    bs_h = a.bs_head
    opt_h = (
        AdamWNoLerp(head.parameters(), lr=a.head_lr, weight_decay=1e-2)
        if DEVICE.type == "privateuseone"
        else torch.optim.AdamW(head.parameters(), lr=a.head_lr, weight_decay=1e-2)
    )
    steps_ep = math.ceil(len(tr_s) / bs_h)
    sched_h = torch.optim.lr_scheduler.OneCycleLR(opt_h, max_lr=a.head_lr, total_steps=a.head_epochs * steps_ep, pct_start=0.1)
    tau = 0.05
    best_score, best_head_full = -1.0, None
    eval_every = 3 if a.head_epochs <= 20 else 10
    cb_mask = torch.tensor([((r + c) % 2 == 0) for r in range(gh) for c in range(gw)], dtype=torch.float32, device=DEVICE)

    for ep in range(a.head_epochs):
        head.train()
        perm = tr_s[torch.randperm(len(tr_s), device=DEVICE)]
        for i in range(0, len(perm), bs_h):
            b = perm[i : i + bs_h]
            tap_in = s_taps[b] * (1.0 + 0.02 * torch.randn(len(b), 1, 1, device=DEVICE))
            tap_centered = tap_in - tap_in.mean()
            tap_std = (tap_centered.pow(2).sum() / max(1, tap_in.numel() - 1)).sqrt()
            tap_in = tap_in + 0.02 * torch.randn_like(tap_in) * tap_std
            out = head(tap_in)
            lab = labels[b]
            tgt_g = protos[lab]
            loss_g = 2.0 * (1.0 - (out["pooled"] * tgt_g).sum(-1)).mean() + 0.5 * F.cross_entropy((out["pooled"] @ protos.T) / tau, lab)
            loss_patch = 0.4 * (1.0 - (out["patch"] * tgt_g[:, None, :]).sum(-1)).mean()
            t_mask = b < base_idx
            if t_mask.any():
                tb = b[t_mask]
                loss_gram = 0.5 * F.mse_loss(gram_mat(out["patch"][t_mask]), gram_mat(t_taps_rms[tb]))
                loss_rel = 0.15 * F.mse_loss(out["pooled"][t_mask] @ out["pooled"][t_mask].T, t_g768[tb] @ t_g768[tb].T)
            else:
                loss_gram = torch.tensor(0.0, device=DEVICE)
                loss_rel = torch.tensor(0.0, device=DEVICE)
            m256 = F.normalize(out["pooled"][:, :256], dim=-1)
            p256 = F.normalize(protos[lab][:, :256], dim=-1)
            loss_mrl = (1.0 - (m256 * p256).sum(-1)).mean()
            ci = tr_c[torch.randint(0, len(tr_c), (len(b),), device=DEVICE)]
            out_c = head(s_taps[crop_scene[ci]])
            ce = D.crop_embed(out_c["patch"], crop_mask[ci])
            c_pos = (ce * protos[crop_pos[ci]]).sum(-1)
            c_neg = (ce * protos[crop_neg[ci]]).sum(-1)
            loss_crop = F.relu(0.35 - (c_pos - c_neg)).mean() + (1.0 - c_pos).mean() + 0.5 * F.cross_entropy((ce @ protos.T) / tau, crop_pos[ci])
            out_cb = head(s_taps[b], mask=cb_mask.unsqueeze(0).expand(len(b), -1))
            loss_cb = (1.0 - (out_cb["pooled"] * out["pooled"].detach()).sum(-1)).mean()

            loss = loss_g + loss_patch + loss_gram + loss_rel + 0.7 * loss_mrl + 0.8 * loss_crop + 0.3 * loss_cb
            opt_h.zero_grad()
            loss.backward()
            torch.nn.utils.clip_grad_norm_(head.parameters(), 1.0)
            opt_h.step()
            sched_h.step()

        if (ep + 1) % eval_every == 0 or ep == a.head_epochs - 1:
            d_eval = {"taps": s_taps, "labels": labels, "crop_scene": crop_scene, "crop_mask": crop_mask, "crop_pos": crop_pos}
            ev = D.evaluate(head, d_eval, protos, va_s, va_c)
            sc = ev["scene_top1"] + ev["crop_top1"]
            print(f"[DenseHead ep {ep+1:3d}] scene_top1={ev['scene_top1']:.4f} crop_top1={ev['crop_top1']:.4f} gcos={ev['global_cos']:.4f}", flush=True)
            if sc >= best_score:
                best_score = sc
                best_head_full = {k: v.detach().cpu().clone() for k, v in head.state_dict().items()}

    # Absorb VHA in FP64 & calibrate NormWatchdog over BOTH g_raw and raw patch norms
    assert best_head_full is not None
    head.load_state_dict(best_head_full)
    head.eval()
    # VHA merge uses FP64/SVD-heavy operations. Do it on CPU, then move the
    # merged head back to the training device for calibration/export.
    head_cpu = head.to("cpu")
    head_cpu.eval()
    with torch.no_grad():
        pre = head_cpu(s_taps[va_s].cpu())
        head_cpu.vha_v.merge_into_linear_fp64(head_cpu.v_proj)
        head_cpu.vha_k.merge_into_linear_fp64(head_cpu.k_proj)
        head_cpu.merged = True
        post = head_cpu(s_taps[va_s].cpu())
        cos_pool = F.cosine_similarity(pre["pooled"], post["pooled"], dim=-1).min().item()
        cos_patch = F.cosine_similarity(pre["patch"].reshape(-1, D.D), post["patch"].reshape(-1, D.D), dim=-1).min().item()
    vmin_v, vmax_v = head_cpu.vha_v.min_max_singular()
    print(f"VHA merge cos_pool={cos_pool:.8f} cos_patch={cos_patch:.8f} sv(M_v) in [{vmin_v:.3f},{vmax_v:.3f}]")
    assert cos_pool >= 0.99999 and cos_patch >= 0.99999, (cos_pool, cos_patch)
    head = head_cpu.to(DEVICE)
    head.eval()

    with torch.no_grad():
        tr_g, tr_raw = _norms_batched(head, s_taps[tr_s])
        va_g, va_raw = _norms_batched(head, s_taps[va_s])
        # Include synthetic byte-stress noise patterns matching POKE-G6 ((i + turn*37) % 251)
        noise_rgbs = np.stack([
            np.fromfunction(lambda y, x, c, t=t: ((y * 168 * 3 + x * 3 + c + t * 37) % 251), (112, 168, 3), dtype=np.int64).astype(np.uint8)
            for t in range(0, 60, 4)
        ])
        noise_g, noise_raw = _norms_batched(head, student(extract_184_batch(noise_rgbs)))
        norms_tr = torch.cat([tr_g, tr_raw, noise_g, noise_raw])
        lo, hi = 0.25 * norms_tr.min().item(), 4.0 * norms_tr.max().item()
        norms_va = torch.cat([va_g, va_raw])
        wd_trig = int(((norms_va < lo) | (norms_va > hi) | ~torch.isfinite(norms_va)).sum().item())
        if live_n > 0:
            o_live_pooled = _pooled_batched(head, s_taps[live_base : live_base + live_n])
            live_labels = labels[live_base : live_base + live_n]
            live_pred = (o_live_pooled @ protos.T).argmax(-1)
            live_ok = (live_pred == live_labels).cpu().numpy()
            live_acc = float(live_ok.mean())
            print(f"[LiveFrames] DenseHead live_all_top1={live_acc:.4f}")
            np.savez_compressed(
                SHARDS / "live_vision_pooled_v2.npz",
                pooled_768=o_live_pooled.cpu().numpy().astype(np.float32),
                labels=live_labels.cpu().numpy().astype(np.int64),
                is_val=is_val[live_base : live_base + live_n].cpu().numpy().astype(bool),
            )
            live_group_np = l_groups
            live_val_np = l_val.cpu().numpy()
            live_y_np = live_labels.cpu().numpy()
            live_pred_np = live_pred.cpu().numpy()

            def _masked_acc(mask: np.ndarray) -> float:
                return round(float(live_ok[mask].mean()), 6) if mask.any() else 0.0

            live_metrics = {
                "live_train_top1": _masked_acc(~live_val_np),
                "live_val_top1": _masked_acc(live_val_np),
                "v3_run_val_top1": _masked_acc(live_val_np & np.char.startswith(live_group_np.astype(str), "v3_run_")),
                "ui_source_val_top1": _masked_acc(live_val_np & np.char.startswith(live_group_np.astype(str), "ui_")),
            }
            inv_pid = {int(v): k for k, v in P.PID.items()}
            per_live_class = {}
            for lab_id in sorted(set(live_y_np[live_val_np].tolist())):
                m = live_val_np & (live_y_np == lab_id)
                per_live_class[inv_pid.get(int(lab_id), str(lab_id))] = _masked_acc(m)
            live_metrics["per_class_val_top1"] = per_live_class
            field_id = int(P.PID["field_path_progress"])
            false_ui_ids = {
                int(P.PID["dialog_wait_spinner"]),
                int(P.PID["modal_confirm_yes"]),
                int(P.PID["modal_cancel_no"]),
            }
            field_val = live_val_np & (live_y_np == field_id)
            live_metrics["field_val_false_ui_rate"] = (
                round(float(np.isin(live_pred_np[field_val], list(false_ui_ids)).mean()), 6)
                if field_val.any() else 0.0
            )
            print(f"[LiveFrames] source-split metrics: {json.dumps(live_metrics, sort_keys=True)}")
        else:
            live_metrics = {}
    assert wd_trig == 0, f"val_watchdog_triggers={wd_trig}"

    d_eval = {"taps": s_taps, "labels": labels, "crop_scene": crop_scene, "crop_mask": crop_mask, "crop_pos": crop_pos}
    ev_final = D.evaluate(head, d_eval, protos, va_s, va_c)
    ev_train = D.evaluate(head, d_eval, protos, tr_s, tr_c)
    state = head.state()
    state["watchdog_bounds"] = torch.tensor([lo, hi], dtype=torch.float32)
    head_path = MODELS / "gemma_dense_poke_ui_head.safetensors"
    n_params = V.export_safetensors_f32(state, head_path)
    assert n_params == D.PARAMS and V.count_f16(head_path) == 0

    # Update ui_vision_dataset.npz with the 640 teacher-set student taps so verify_parity.py stays fast & exact
    np.savez(
        SHARDS / "ui_vision_dataset.npz",
        taps=s_taps_640.cpu().numpy().astype(np.float32),
        labels=z["labels"],
        is_val=z["is_val"],
        crop_scene=z["crop_scene"],
        crop_mask=z["crop_mask"],
        crop_pos=z["crop_pos"],
        crop_neg=z["crop_neg"],
        crop_is_val=z["crop_is_val"],
        protos=z["protos"],
        grid=z["grid"],
    )
    (MODELS / "gemma_dense_train_report.json").write_text(json.dumps({
        "params": n_params,
        "device": str(DEVICE),
        "split_strategy": "v3_contiguous_run_and_ui_whole_source_tag",
        "train_scene_top1": round(ev_train["scene_top1"], 6),
        "train_crop_top1": round(ev_train["crop_top1"], 6),
        "val_scene_top1": round(ev_final["scene_top1"], 6),
        "val_crop_top1": round(ev_final["crop_top1"], 6),
        "val_global_cos": round(ev_final["global_cos"], 6),
        **live_metrics,
        "vha_merge_cos_pool": round(cos_pool, 8),
        "vha_merge_cos_patch": round(cos_patch, 8),
        "vha_singular_value_range": [round(vmin_v, 4), round(vmax_v, 4)],
        "val_watchdog_triggers": wd_trig,
        "watchdog_bounds": [lo, hi],
        "fp16_tensors": 0,
    }, indent=2))
    print(f"Exported {student_path.name} + {head_path.name} (0 FP16)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
