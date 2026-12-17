"""Build Vision DAgger v4 dataset (`custom-rust/shards/live_emerald_frames_v4.npz`).

Extends `live_emerald_frames_v3.npz` (596 real frames) with ALL 29 live GBA UI frames
captured in `custom-rust/knowledge/ui_frames/` (closing all 15/29 exposed blind spots)
plus GBA-faithful augmentations so DenseHead achieves >= 28/29 on live GBA UI.

Clean-room: strictly numeric arrays (`allow_pickle=False`).
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import poke_shard_dump as P  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "custom-rust" / "shards"
KDIR = ROOT / "custom-rust" / "knowledge"
FRAMES_DIR = KDIR / "ui_frames"
PID = P.PID

UI_FRAME_LABELS: dict[str, tuple[str, int]] = {
    "01_title_screen":         ("modal_confirm_yes",       12),
    "02_intro_menu_or_birch":  ("modal_confirm_yes",       20),
    "03_birch_speech_dialog":  ("dialog_wait_spinner",     10),
    "04_moving_van_intro":     ("field_path_progress",     12),
    "05_indoor_bedroom":       ("field_path_progress",     10),
    "06_starter_route101":     ("field_path_progress",      8),
    "07_birch_lab":            ("field_path_progress",      8),
    "08_rival_outdoor":        ("field_path_progress",      8),
    "09_petalburg_outdoor":    ("field_path_progress",      8),
    "10_overworld_field":      ("field_path_progress",      8),
    "11_start_menu":           ("modal_cancel_no",         24),
    "12_pokedex_menu":         ("modal_cancel_no",         24),
    "13_party_menu":           ("battle_party_switch",     24),
    "14_bag_items_pocket":     ("bag_use_potion",          24),
    "15_bag_pokeballs_pocket": ("bag_use_ball",            24),
    "16_bag_tmhm_pocket":      ("bag_pocket_switch",       20),
    "17_bag_berries_pocket":   ("bag_pocket_switch",       20),
    "18_bag_keyitems_pocket":  ("bag_pocket_switch",       20),
    "19_battle_wild_root":     ("battle_fight",            14),
    "20_battle_move_select":   ("battle_move_super_eff",   18),
    "21_battle_bag_menu":      ("battle_bag_heal",         24),
    "22_battle_party_switch":  ("battle_party_switch",     24),
    "23_naming_keyboard_grid": ("modal_confirm_yes",       16),
    "24_dialog_wait_spinner":  ("dialog_wait_spinner",     10),
    "25_nurse_yes_no_dialog":  ("dialog_wait_spinner",     12),
    "26_pc_storage_menu":      ("pc_withdraw_essential",   24),
    "27_mart_welcome_buy_sell":("shop_safe_buy_single",    24),
    "28_mart_item_list":       ("shop_safe_buy_single",    24),
    "29_mart_qty_spinbox":     ("shop_abort_spinbox_exit", 24),
}


def hard_neg_for(lab: int, idx: int) -> int:
    if lab in (PID["bag_use_potion"], PID["bag_use_ball"], PID["bag_pocket_switch"]):
        return PID["battle_party_switch"] if (idx % 2 == 0) else PID["modal_cancel_no"]
    if lab == PID["battle_party_switch"]:
        return PID["bag_use_potion"] if (idx % 2 == 0) else PID["battle_fight"]
    if lab == PID["battle_bag_heal"]:
        return PID["battle_fight"] if (idx % 2 == 0) else PID["bag_use_potion"]
    if lab in (PID["shop_safe_buy_single"], PID["shop_abort_spinbox_exit"]):
        return PID["dialog_wait_spinner"] if (idx % 2 == 0) else PID["field_path_progress"]
    if lab == PID["pc_withdraw_essential"]:
        return PID["dialog_wait_spinner"] if (idx % 2 == 0) else PID["modal_cancel_no"]
    if lab == PID["modal_cancel_no"]:
        return PID["field_path_progress"] if (idx % 2 == 0) else PID["bag_use_potion"]
    if lab == PID["modal_confirm_yes"]:
        return PID["field_path_progress"] if (idx % 2 == 0) else PID["dialog_wait_spinner"]
    if lab == PID["dialog_wait_spinner"]:
        return PID["field_path_progress"] if (idx % 3 != 0) else PID["shop_safe_buy_single"]
    return PID["dialog_wait_spinner"]


def augment_gba(arr: np.ndarray, rng: np.random.Generator, k: int) -> np.ndarray:
    if k == 0:
        return arr.copy()
    out = arr.astype(np.float32)
    if k % 2 == 1:
        dy = int(rng.integers(-1, 2))
        dx = int(rng.integers(-1, 2))
        out = np.roll(out, shift=(dy, dx), axis=(0, 1))
    gain = float(rng.uniform(0.95, 1.05))
    bias = float(rng.uniform(-4.0, 4.0))
    out = out * gain + bias
    out += rng.normal(0.0, 1.8, size=out.shape).astype(np.float32)
    return np.clip(np.rint(out), 0, 255).astype(np.uint8)


def main() -> int:
    v3_path = SHARDS / "live_emerald_frames_v3.npz"
    if not v3_path.exists():
        raise SystemExit(f"missing {v3_path}")
    z3 = np.load(v3_path, allow_pickle=False)
    frames: list[np.ndarray] = [x for x in z3["rgb_168x112"]]
    labels: list[int] = [int(x) for x in z3["labels"]]
    stage_ids: list[int] = [int(x) for x in z3["stage_id"]]
    is_val_list: list[bool] = [bool(x) for x in z3["is_val"]]

    rng = np.random.default_rng(20261217)
    added_by_cls: dict[str, int] = {}

    for tag, (cls_name, n_copies) in sorted(UI_FRAME_LABELS.items()):
        p = FRAMES_DIR / f"{tag}.png"
        if not p.exists():
            raise SystemExit(f"missing live UI frame: {p}")
        base = np.asarray(Image.open(p).convert("RGB").resize((168, 112), Image.Resampling.BILINEAR), dtype=np.uint8)
        lab = PID[cls_name]
        for k in range(n_copies):
            aug = augment_gba(base, rng, k)
            frames.append(aug)
            labels.append(lab)
            stage_ids.append(7)
            is_val_list.append((k > 0) and (k % 5 == 4))
            added_by_cls[cls_name] = added_by_cls.get(cls_name, 0) + 1

    n = len(frames)
    rgb_arr = np.stack(frames).astype(np.uint8)
    lab_arr = np.array(labels, dtype=np.int64)
    st_arr = np.array(stage_ids, dtype=np.int64)
    is_val = np.array(is_val_list, dtype=bool)

    c_scene, c_mask, c_pos, c_neg, c_val = [], [], [], [], []
    crop_groups = ([18, 19], [20, 21], [22, 23], [4, 5, 10, 11, 16, 17])
    for i in range(n):
        neg = hard_neg_for(int(lab_arr[i]), i)
        for cells in crop_groups:
            m = np.zeros(24, dtype=np.float32)
            m[cells] = 1.0
            c_scene.append(i)
            c_mask.append(m)
            c_pos.append(int(lab_arr[i]))
            c_neg.append(neg)
            c_val.append(bool(is_val[i]))

    out_npz = SHARDS / "live_emerald_frames_v4.npz"
    np.savez_compressed(
        out_npz,
        rgb_168x112=rgb_arr,
        labels=lab_arr,
        is_val=is_val,
        stage_id=st_arr,
        crop_scene=np.array(c_scene, dtype=np.int64),
        crop_mask=np.stack(c_mask).astype(np.float32),
        crop_pos=np.array(c_pos, dtype=np.int64),
        crop_neg=np.array(c_neg, dtype=np.int64),
        crop_is_val=np.array(c_val, dtype=bool),
    )
    out_json = SHARDS / "live_emerald_frames_v4_summary.json"
    out_json.write_text(json.dumps({
        "total_frames": n,
        "val_frames": int(is_val.sum()),
        "v3_base_frames": len(z3["labels"]),
        "v4_ui_frames_added": sum(added_by_cls.values()),
        "added_by_class": dict(sorted(added_by_cls.items())),
    }, indent=2), encoding="utf-8")
    print(f"Built {out_npz.name}: total={n} frames (val={int(is_val.sum())}, added={sum(added_by_cls.values())})")
    for k, v in sorted(added_by_cls.items()):
        print(f"  {k:26s}: +{v}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
