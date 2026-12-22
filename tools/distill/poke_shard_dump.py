"""Phase A (prototype bank, GDT1) + Phase B (procedural UI vision shards, GDG2 / GDR1 + training npz).

Clean-room: only synthetic geometry rendered by PIL; no ROM graphics/fonts. Seed 20260501 (diag) only;
the hold-out seed/split is refused without ``--release-seal`` (Rule 7).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import poke_ui_synth as U  # noqa: E402
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
OUT_DIR = ROOT / "pokemon-emerald-rust" / "shards"
GH, GW, CELL = 4, 6, 28  # 24 patches of 28x28 px (1.75x integer metatile alignment of 16px tiles)
FEAT_DIM = 184

PROTOS = [
    # group 0 battle root & moves
    ("battle_fight", 0), ("battle_move_super_eff", 0), ("battle_move_priority", 0), ("battle_move_status", 0),
    # group 1 switch / run / 2v2
    ("battle_bag_heal", 1), ("battle_party_switch", 1), ("battle_run_escape", 1), ("battle_2v2_foe_focus", 1),
    # group 2 field
    ("field_path_progress", 2), ("field_interact_npc_item", 2), ("field_portal_warp", 2), ("field_detour_obstacle", 2),
    # group 3 bag
    ("bag_use_potion", 3), ("bag_use_ball", 3), ("bag_scroll_reveal", 3), ("bag_pocket_switch", 3),
    # group 4 shop / pc
    ("shop_safe_buy_single", 4), ("shop_abort_spinbox_exit", 4), ("pc_deposit_overflow", 4), ("pc_withdraw_essential", 4),
    # group 5 modal / dialog
    ("modal_confirm_yes", 5), ("modal_cancel_no", 5), ("dialog_advance_a", 5), ("dialog_wait_spinner", 5),
    # group 6 puzzles / bikes
    ("puzzle_vermilion_adj", 6), ("puzzle_ice_slide", 6), ("bike_mach_speed", 6), ("bike_acro_hop", 6),
    # group 7 hard-negative / trap anchors
    ("neg_chrome_border", 7), ("neg_pp_zero_disabled", 7), ("neg_fainted_locked", 7), ("neg_shop_cash_drain", 7),
]
PID = {n: i for i, (n, _) in enumerate(PROTOS)}
SCREENS12 = U.SCREENS + ["puzzle_gym", "bike_terrain"]
NEG_CHROME, NEG_PP0, NEG_FAINT, NEG_SHOP = 28, 29, 30, 31


def fnv64(s: str) -> int:
    h = 0xCBF29CE484222325
    for b in s.encode():
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def build_prototypes(seed: int) -> np.ndarray:
    """32 unit vectors: orthonormal overall AND orthonormal on the first 256 dims (MRL slice)."""
    rng = np.random.default_rng(seed)
    n = len(PROTOS)

    def orth(dim):
        q, _ = np.linalg.qr(rng.standard_normal((dim, n)))
        return q.T  # [n, dim], orthonormal rows

    a, b = orth(256), orth(512)
    p = np.concatenate([a * math.sqrt(1 / 3), b * math.sqrt(2 / 3)], axis=1)
    return np.stack([S.unit_64(v) for v in p]).astype(np.float32)


def write_bank(out: Path, seed: int) -> np.ndarray:
    protos = build_prototypes(seed)
    entries = [{"role_id": i % 5, "mode_group": PROTOS[i][1], "cohesion_bits": S.f32_bits([0.9])[0],
                "key_hash": fnv64(PROTOS[i][0]), "vec_bits": S.f32_bits(protos[i])} for i in range(len(PROTOS))]
    (out / "poke_bank.gdt1").write_bytes(S.write_gdt1(entries))
    meta = {"dim": 768, "count": len(PROTOS), "seed": seed, "names": [n for n, _ in PROTOS],
            "mode_groups": [g for _, g in PROTOS], "mrl_first_256_orthogonal": True}
    (out / "poke_bank_meta.json").write_text(json.dumps(meta, indent=1))
    back = np.stack([S.bits_f32(e["vec_bits"]) for e in entries])
    np.save(out / "_protos_tmp.npy", protos)
    (out / "_protos_tmp.npy").unlink()
    return np.stack([S.unit_64(v) for v in back]).astype(np.float32)


# ------------------------------------------------------------------ extra screens (puzzle / bike)
def build_state(screen: str, rng: random.Random, muts: list) -> dict:
    if screen == "puzzle_gym":
        slots = []
        for r in range(4):
            for c in range(5):
                slots.append(U._slot(f"S{r}{c}", (0.1 + 0.16 * c, 0.15 + 0.17 * r, 0.12, 0.12), switch=(r * 5 + c) % 7 == 0))
        st = {"screen": screen, "mutations": muts, "slots": slots}
    elif screen == "bike_terrain":
        ice = rng.random() < 0.4
        slots = [U._slot("RAMP" if not ice else "ICE", (0.1 + 0.25 * i, 0.5, 0.2, 0.25), ice=ice) for i in range(3)]
        st = {"screen": screen, "mutations": muts, "slots": slots, "ice": ice}
    else:
        st = U.build_state(screen, rng, muts)
    if "LayoutShiftModal" in muts and screen in ("puzzle_gym", "bike_terrain"):
        for s in st["slots"]:
            s["rect"][1] = round(s["rect"][1] + 0.12, 5)
    return st


def label_of(st: dict) -> int:
    scr, muts = st["screen"], st["mutations"]
    trap = "UiTrapChrome" in muts
    if scr == "battle_root":
        base = PID["battle_fight"]
    elif scr == "battle_moves":
        return NEG_PP0 if trap else PID["battle_move_super_eff"]
    elif scr == "bag_scroll":
        return PID["bag_scroll_reveal"] if "ScrollBoundary" in muts else PID["bag_use_potion"]
    elif scr == "party_switch":
        return NEG_FAINT if trap else PID["battle_party_switch"]
    elif scr == "modal_confirm":
        base = PID["modal_confirm_yes"]
    elif scr == "dialog":
        base = PID["dialog_wait_spinner"]
    elif scr == "shop_modal_4depth":
        return NEG_SHOP if trap else PID["shop_safe_buy_single"]
    elif scr == "pc_storage":
        base = PID["pc_deposit_overflow"]
    elif scr == "battle_target_2v2":
        base = PID["battle_2v2_foe_focus"]
    elif scr == "puzzle_gym":
        base = PID["puzzle_vermilion_adj"]
    elif scr == "bike_terrain":
        base = PID["puzzle_ice_slide"] if st.get("ice") else PID["bike_mach_speed"]
    else:
        base = PID["field_path_progress"]
    return NEG_CHROME if trap else base


def slot_label(st: dict, slot: dict) -> int:
    """Crop-level prototype: valid slot -> screen label (untrapped); invalid -> trap anchor."""
    scr = st["screen"]
    valid = slot["active"] and not slot["fainted"] and not slot["pp_zero"]
    if scr == "battle_moves":
        return PID["battle_move_super_eff"] if valid else NEG_PP0
    if scr == "party_switch":
        return PID["battle_party_switch"] if valid else NEG_FAINT
    if scr == "shop_modal_4depth":
        return PID["shop_safe_buy_single"] if slot["label"] != "QTY_x01" else PID["shop_abort_spinbox_exit"]
    return NEG_CHROME if not valid else label_of({**st, "mutations": [m for m in st["mutations"] if m != "UiTrapChrome"]})


def render(st: dict, w: int, h: int, rng: random.Random, gbc: bool) -> Image.Image:
    img = U.render(st, w, h, rng, gbc)
    d = ImageDraw.Draw(img)
    muts = st["mutations"]
    if st["screen"] == "bike_terrain":
        bg = U.PALETTE_GBC[2 if st.get("ice") else 1] if gbc else ((170, 225, 248) if st.get("ice") else (188, 150, 96))
        img = Image.new("RGB", (w, h), bg)
        d = ImageDraw.Draw(img)
        ink = U.PALETTE_GBC[0] if gbc else (30, 50, 75)
        for i in range(3):
            bx = int((0.12 + 0.28 * i) * w)
            d.rectangle((bx, int(0.45 * h), bx + int(0.20 * w), int(0.75 * h)), outline=ink, width=2)
            if st.get("ice"):
                d.line((bx, int(0.45 * h), bx + int(0.18 * w), int(0.73 * h)), fill=(255, 255, 255) if not gbc else U.PALETTE_GBC[3], width=2)
            else:
                d.polygon([(bx + 4, int(0.72 * h)), (bx + int(0.10 * w), int(0.48 * h)), (bx + int(0.18 * w), int(0.72 * h))], outline=ink)
    for s in st["slots"]:
        x, y, rw, rh = s["rect"]
        box = (x * w, y * h, (x + rw) * w, (y + rh) * h)
        if s.get("fainted"):
            fill = U.PALETTE_GBC[0] if gbc else (130, 45, 50)
            ink = U.PALETTE_GBC[3] if gbc else (245, 220, 220)
            d.rectangle(box, fill=fill, outline=ink)
            d.line((box[0], box[1], box[2], box[3]), fill=ink, width=max(1, h // 90))
            d.line((box[0], box[3], box[2], box[1]), fill=ink, width=max(1, h // 90))
    if st["screen"] == "shop_modal_4depth" and "UiTrapChrome" in muts:
        box = (int(0.70 * w), int(0.28 * h), int(0.94 * w), int(0.45 * h))
        d.rectangle(box, fill=(210, 40, 40) if not gbc else U.PALETTE_GBC[0], outline=(255, 255, 0) if not gbc else U.PALETTE_GBC[3], width=2)
        d.rectangle((int(0.05 * w), int(0.05 * h), int(0.95 * w), int(0.95 * h)), outline=(210, 40, 40) if not gbc else U.PALETTE_GBC[0], width=max(2, h // 45))
    elif st["screen"] == "bag_scroll" and "ScrollBoundary" in muts:
        d.rectangle((int(0.86 * w), int(0.15 * h), int(0.93 * w), int(0.82 * h)), outline=(30, 30, 60) if not gbc else U.PALETTE_GBC[0])
        d.rectangle((int(0.87 * w), int(0.55 * h), int(0.92 * w), int(0.80 * h)), fill=(220, 120, 20) if not gbc else U.PALETTE_GBC[0])
    if "UiTrapChrome" in muts and st["screen"] not in ("battle_moves", "party_switch", "shop_modal_4depth"):
        t = max(4, h // 18)
        col = (240, 20, 210) if not gbc else U.PALETTE_GBC[0]
        d.rectangle((0, 0, w - 1, h - 1), outline=col, width=t)
    return img


# ------------------------------------------------------------------ deterministic patch features
_PROJ = None


def _proj(seed: int = 7) -> np.ndarray:
    global _PROJ
    if _PROJ is None:
        _PROJ = (np.random.default_rng(seed).standard_normal((FEAT_DIM, 768)) / math.sqrt(FEAT_DIM)).astype(np.float32)
    return _PROJ


def cell_descriptor(cell: np.ndarray, r: int, c: int) -> np.ndarray:
    f = cell.astype(np.float32) / 255.0  # [28,28,3]
    sub = f.reshape(4, 7, 4, 7, 3)
    mean_rgb = sub.mean(axis=(1, 3)).reshape(-1)  # 48
    luma = (0.299 * f[..., 0] + 0.587 * f[..., 1] + 0.114 * f[..., 2])
    lstd = luma.reshape(4, 7, 4, 7).std(axis=(1, 3)).reshape(-1)  # 16
    gx = np.abs(np.diff(luma, axis=1, prepend=luma[:, :1]))
    gy = np.abs(np.diff(luma, axis=0, prepend=luma[:1, :]))
    gxs = gx.reshape(4, 7, 4, 7).mean(axis=(1, 3)).reshape(-1)
    gys = gy.reshape(4, 7, 4, 7).mean(axis=(1, 3)).reshape(-1)  # 16+16
    q = np.clip((f * 4).astype(np.int32), 0, 3)
    idx = q[..., 0] * 16 + q[..., 1] * 4 + q[..., 2]
    hist = np.bincount(idx.reshape(-1), minlength=64).astype(np.float32) / 784.0
    ang = np.arctan2(gy, gx + 1e-9)
    mag = np.sqrt(gx ** 2 + gy ** 2)
    oh = np.histogram(ang, bins=8, range=(0, math.pi / 2 + 1e-6), weights=mag)[0].astype(np.float32)
    oh = oh / (oh.sum() + 1e-6)
    coord = []
    for fq in (1, 2, 3, 4):
        coord += [math.sin(math.pi * fq * r / GH), math.cos(math.pi * fq * r / GH), math.sin(math.pi * fq * c / GW), math.cos(math.pi * fq * c / GW)]
    return np.concatenate([mean_rgb, lstd, gxs, gys, hist, oh, np.array(coord, dtype=np.float32)]).astype(np.float32)


def patch_taps(img: Image.Image) -> np.ndarray:
    im = img.convert("RGB").resize((GW * CELL, GH * CELL), Image.BILINEAR)
    a = np.asarray(im)
    feats = []
    for r in range(GH):
        for c in range(GW):
            feats.append(cell_descriptor(a[r * CELL:(r + 1) * CELL, c * CELL:(c + 1) * CELL], r, c))
    x = (np.stack(feats) @ _proj()) * 4.0
    return x.astype(np.float32)  # [24, 768]


def crop_cells(rect, aspect_unused=None) -> list:
    x, y, w, h = rect
    c0, c1 = int(max(0, math.floor(x * GW))), int(min(GW - 1, math.floor((x + w) * GW - 1e-6)))
    r0, r1 = int(max(0, math.floor(y * GH))), int(min(GH - 1, math.floor((y + h) * GH - 1e-6)))
    if c1 < c0 or r1 < r0:
        return []
    return [r * GW + c for r in range(r0, r1 + 1) for c in range(c0, c1 + 1)]


def hard_negs(pos: int, invalid: bool) -> tuple:
    pool = [NEG_CHROME, NEG_PP0, NEG_FAINT, NEG_SHOP]
    kinds_pool = [0, 1, 2, 4]
    if invalid:
        base = [PID["battle_move_super_eff"], PID["battle_party_switch"], PID["shop_safe_buy_single"], PID["battle_fight"]]
        cand = [b for b in base if b != pos][:4]
        return cand + [PID["field_path_progress"]] * (4 - len(cand)), [2, 3, 4, 0]
    cand = [p for p in pool if p != pos][:4]
    return cand, kinds_pool[: len(cand)]


def export_patch_proj(out: Path = OUT_DIR) -> Path:
    out.mkdir(parents=True, exist_ok=True)
    p = out / "patch_proj_184x768.safetensors"
    p.write_bytes(S.write_safetensors_f32({"proj": _proj(7)}))
    return p


def generate(out: Path, seed: int, per_screen: int, split: str, seal: bool) -> dict:
    U.guard_seed(split, seed, seal)
    out.mkdir(parents=True, exist_ok=True)
    export_patch_proj(out)
    protos = write_bank(out, seed)
    rng = random.Random(seed)
    taps, labels, screen_ids, is_val, scene_ids = [], [], [], [], []
    crops = []  # per scene list of dict
    first = None
    sid = 0
    for si, screen in enumerate(SCREENS12):
        for i in range(per_screen):
            muts = [m for m in U.MUTATIONS if rng.random() < (0.15 if m == "UiTrapChrome" else 0.25)]
            st = build_state(screen, rng, muts)
            kind = rng.choices(["gba", "handheld", "web", "gbc"], weights=[75, 10, 10, 5])[0]
            w, h = U.SIZES[kind]
            img = render(st, w, h, rng, gbc=(kind == "gbc"))
            t = patch_taps(img)
            lab = label_of(st)
            cl = []
            for sl in st["slots"]:
                cells = crop_cells(sl["rect"])
                if not cells:
                    continue
                pos = slot_label(st, sl)
                invalid = pos in (NEG_CHROME, NEG_PP0, NEG_FAINT, NEG_SHOP)
                negs, kinds = hard_negs(pos, invalid)
                bbox = [int(sl["rect"][0] * w), int(sl["rect"][1] * h), max(1, int(sl["rect"][2] * w)), max(1, int(sl["rect"][3] * h))]
                cl.append({"cells": cells, "pos": pos, "negs": negs, "kinds": kinds, "bbox": bbox, "role": 0 if not invalid else 1})
            taps.append(t)
            labels.append(lab)
            screen_ids.append(si)
            scene_ids.append(sid)
            is_val.append(i >= int(per_screen * 0.8))
            crops.append(cl)
            if first is None:
                first = (t, lab, cl, w, h)
            sid += 1
    taps = np.stack(taps)
    # flat crop table
    crop_scene, crop_cells_arr, crop_pos, crop_neg, crop_val = [], [], [], [], []
    for s, cl in enumerate(crops):
        for c in cl:
            mask = np.zeros(GH * GW, dtype=np.float32)
            mask[c["cells"]] = 1.0
            crop_scene.append(s)
            crop_cells_arr.append(mask)
            crop_pos.append(c["pos"])
            neg = (c["negs"] + [c["pos"]] * 4)[:4]
            crop_neg.append(neg)
            crop_val.append(is_val[s])
    np.savez_compressed(
        out / "ui_vision_dataset.npz",
        taps=taps, labels=np.array(labels, dtype=np.int64), screen_ids=np.array(screen_ids), scene_ids=np.array(scene_ids),
        is_val=np.array(is_val), crop_scene=np.array(crop_scene), crop_mask=np.stack(crop_cells_arr), crop_pos=np.array(crop_pos),
        crop_neg=np.array(crop_neg), crop_is_val=np.array(crop_val), protos=protos, grid=np.array([GH, GW]),
    )
    # sample shards for the first scene
    t0, lab0, cl0, w0, h0 = first
    y0 = protos[lab0]
    gdg2 = {"tap_dim": 768, "grid_h": GH, "grid_w": GW, "doc_id_hash": fnv64(f"ui_scene_{seed}_0"), "vision_plan_hash": fnv64("plan28"), "domain_tag": 2,
            "orig_w": w0, "orig_h": h0, "taps_bits": [S.f32_bits(r) for r in t0], "legibility": [1] * (GH * GW), "y_bits": S.f32_bits(y0)}
    (out / "ui_vision_diag.gdg2").write_bytes(S.write_gdg2(gdg2))
    cr = []
    for c in cl0[:8]:
        neg = (c["negs"] + [0] * 4)[:4]
        kd = (c["kinds"] + [0] * 4)[:4]
        cr.append({"bbox_px": c["bbox"], "role_kind": c["role"], "y_bits": S.f32_bits(protos[c["pos"]]), "pos_phrase_id": c["pos"],
                   "hard_neg_phrase_ids": neg, "neg_kinds": kd})
    (out / "ui_crops_diag.gdr1").write_bytes(S.write_gdr1({"doc_id_hash": fnv64("ui_scene_crops"), "crops": cr}))
    return {"scenes": int(taps.shape[0]), "val_scenes": int(sum(is_val)), "crops": len(crop_pos), "classes_present": sorted(set(labels))}


def main(argv=None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, default=OUT_DIR)
    ap.add_argument("--seed", type=int, default=U.DIAG_SEED)
    ap.add_argument("--split", choices=["diag", "holdout"], default="diag")
    ap.add_argument("--per-screen", type=int, default=100)
    ap.add_argument("--release-seal", action="store_true")
    a = ap.parse_args(argv)
    info = generate(a.out, a.seed, a.per_screen, a.split, a.release_seal)
    print(json.dumps(info))
    return 0


if __name__ == "__main__":
    sys.exit(main())
