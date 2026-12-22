"""Build Vision DAgger v4 dataset (`pokemon-emerald-rust/shards/live_emerald_frames_v4.npz`).

Extends `live_emerald_frames_v3.npz` (596 real frames) with ALL 29 live GBA UI frames
captured in `pokemon-emerald-rust/knowledge/ui_frames/` (closing all 15/29 exposed blind spots)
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
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
KDIR = ROOT / "pokemon-emerald-rust" / "knowledge"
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
    "14_bag_items_pocket":     ("bag_use_potion",          28),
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
    "30_trainer_card":         ("modal_cancel_no",         24),
    "31_save_prompt":          ("modal_cancel_no",         24),
    "32_options_menu":         ("modal_cancel_no",         24),
    "33_bag_items_max_potion": ("bag_use_potion",          16),
    "34_bag_items_hyper_potion": ("bag_use_potion",        20),
    "35_bag_items_revive":     ("bag_use_potion",          16),
    "36_bag_items_full_heal":  ("bag_use_potion",          16),
    "37_bag_items_close_bag":  ("bag_use_potion",          16),
    "38_bag_pokeballs_great":  ("bag_use_ball",            16),
    "39_bag_pokeballs_premier": ("bag_use_ball",           16),
    "40_pokenav_main":         ("modal_cancel_no",         28),
    "41_pokenav_matchcall":    ("modal_cancel_no",         28),
    "42_rustboro_road_overworld": ("field_path_progress",  28),
    "43_route116_overworld":   ("field_path_progress",     16),
    "44_rusturf_tunnel_overworld": ("field_path_progress", 16),
    "45_battle_intro_swipe":   ("battle_fight",            24),
    "46_battle_wild_dialog_teal": ("battle_fight",         24),
    "47_battle_attack_anim":   ("battle_fight",            24),
    "48_battle_dmg_hp_drop":   ("battle_fight",            20),
    "49_battle_faint_exp":     ("battle_fight",            20),
    "50_battle_post_exp_teal": ("battle_fight",            20),
    "51_dewford_gym_dark_spotlight": ("field_path_progress", 24),
    "52_dewford_gym_dark_walk": ("field_path_progress",    20),
    "53_mauville_gym_overworld": ("field_path_progress",   16),
    "54_sootopolis_gym_ice":   ("field_path_progress",     16),
    "55_battle_move_anim":     ("battle_fight",            24),
    "56_battle_exp_gain":      ("battle_fight",            24),
    "57_bag_items_sparse_top": ("bag_use_potion",          28),
    "58_bag_items_sparse_potion": ("bag_use_potion",       28),
    "59_bag_items_sparse_close": ("bag_use_potion",        20),
    "60_bag_items_stage03_4items": ("bag_use_potion",      24),
    "61_bag_items_early_06road": ("bag_use_potion",        24),
    "62_bag_pokeballs_stage02": ("bag_use_ball",           20),
    "63_bag_tmhm_sparse_stage02": ("bag_pocket_switch",    20),
    "64_bag_berries_sparse_stage02": ("bag_pocket_switch", 20),
    "65_bag_keyitems_empty_stage02": ("bag_pocket_switch", 20),
    "66_route104_bridge_water_overworld": ("field_path_progress", 28),
    "67_route104_bridge_approach_overworld": ("field_path_progress", 24),
    "68_route104_beach_shore_overworld": ("field_path_progress", 20),
}


def hard_neg_for(lab: int, idx: int) -> int:
    if lab == PID["battle_fight"]:
        return (PID["field_path_progress"], PID["dialog_wait_spinner"], PID["modal_cancel_no"])[idx % 3]
    if lab == PID["bag_use_potion"]:
        return (PID["bag_use_ball"], PID["bag_pocket_switch"], PID["modal_cancel_no"])[idx % 3]
    if lab == PID["bag_use_ball"]:
        return (PID["bag_use_potion"], PID["bag_pocket_switch"], PID["modal_cancel_no"])[idx % 3]
    if lab == PID["bag_pocket_switch"]:
        return (PID["bag_use_potion"], PID["bag_use_ball"], PID["battle_party_switch"])[idx % 3]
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
    if lab == PID["field_path_progress"]:
        return (PID["modal_confirm_yes"], PID["modal_cancel_no"], PID["dialog_wait_spinner"], PID["bag_use_potion"], PID["bag_use_ball"], PID["bag_pocket_switch"])[idx % 6]
    return PID["dialog_wait_spinner"]


def augment_gba(
    arr: np.ndarray,
    rng: np.random.Generator,
    k: int,
    photometric_boost: bool = False,
) -> np.ndarray:
    if k == 0:
        return arr.copy()
    out = arr.astype(np.float32)
    if k % 2 == 1:
        dy = int(rng.integers(-1, 2))
        dx = int(rng.integers(-1, 2))
        out = np.roll(out, shift=(dy, dx), axis=(0, 1))
    # Real field frames include bright floors and dark gym interiors. Wider
    # photometric augmentation keeps those scenes in the field class instead
    # of letting brightness become a dialog/modal cue.
    gain_lo, gain_hi = (0.88, 1.12) if photometric_boost else (0.95, 1.05)
    bias_lim = 10.0 if photometric_boost else 4.0
    gain = float(rng.uniform(gain_lo, gain_hi))
    bias = float(rng.uniform(-bias_lim, bias_lim))
    out = out * gain + bias
    out += rng.normal(0.0, 1.8, size=out.shape).astype(np.float32)
    return np.clip(np.rint(out), 0, 255).astype(np.uint8)


def _fold_for(key: str) -> int:
    return sum(key.encode("utf-8")) % 5


def _regroup_v3_by_run(labels: list[int], stage_ids: list[int]) -> tuple[list[bool], list[str]]:
    """Keep contiguous capture runs on one side of the split.

    The old i % 5 split put adjacent, nearly identical frames on both sides.
    A run is the maximal contiguous span with the same stage and label.
    """
    is_val: list[bool] = [False] * len(labels)
    groups: list[str] = [""] * len(labels)
    start = 0
    for i in range(1, len(labels) + 1):
        if i < len(labels) and labels[i] == labels[start] and stage_ids[i] == stage_ids[start]:
            continue
        group = f"v3_run_{start:04d}_{i - 1:04d}_s{stage_ids[start]}_y{labels[start]}"
        val = _fold_for(group) == 0
        for j in range(start, i):
            is_val[j] = val
            groups[j] = group
        start = i
    return is_val, groups


def _ui_holdout_tags() -> tuple[set[str], dict[str, list[str]], list[str]]:
    """Select whole source images, never individual augmentations, for val."""
    by_cls: dict[str, list[str]] = {}
    for tag, (cls_name, _) in UI_FRAME_LABELS.items():
        by_cls.setdefault(cls_name, []).append(tag)
    val_tags: set[str] = set()
    singleton: list[str] = []
    for cls_name, tags in by_cls.items():
        tags.sort()
        if len(tags) < 2:
            singleton.append(cls_name)
            continue
        # Deterministic class-specific holdout. Other source images of the
        # same class remain available for training.
        pick = sum(cls_name.encode("utf-8")) % len(tags)
        val_tags.add(tags[pick])
    return val_tags, by_cls, singleton


def main() -> int:
    v3_path = SHARDS / "live_emerald_frames_v3.npz"
    if not v3_path.exists():
        raise SystemExit(f"missing {v3_path}")
    z3 = np.load(v3_path, allow_pickle=False)
    frames: list[np.ndarray] = [x for x in z3["rgb_168x112"]]
    labels: list[int] = [int(x) for x in z3["labels"]]
    stage_ids: list[int] = [int(x) for x in z3["stage_id"]]
    is_val_list, split_group = _regroup_v3_by_run(labels, stage_ids)

    ui_val_tags, ui_tags_by_cls, ui_singleton = _ui_holdout_tags()
    rng = np.random.default_rng(20261217)
    added_by_cls: dict[str, int] = {}

    for tag, (cls_name, n_copies) in sorted(UI_FRAME_LABELS.items()):
        p = FRAMES_DIR / f"{tag}.png"
        if not p.exists():
            raise SystemExit(f"missing live UI frame: {p}")
        base = np.asarray(Image.open(p).convert("RGB").resize((168, 112), Image.Resampling.BILINEAR), dtype=np.uint8)
        lab = PID[cls_name]
        tag_is_val = tag in ui_val_tags
        for k in range(n_copies):
            aug = augment_gba(base, rng, k, photometric_boost=(cls_name == "field_path_progress"))
            frames.append(aug)
            labels.append(lab)
            stage_ids.append(7)
            is_val_list.append(tag_is_val)
            split_group.append(f"ui_{tag}")
            added_by_cls[cls_name] = added_by_cls.get(cls_name, 0) + 1

    n = len(frames)
    rgb_arr = np.stack(frames).astype(np.uint8)
    lab_arr = np.array(labels, dtype=np.int64)
    st_arr = np.array(stage_ids, dtype=np.int64)
    is_val = np.array(is_val_list, dtype=bool)

    c_scene, c_mask, c_pos, c_neg, c_val = [], [], [], [], []
    crop_groups = ([18, 19], [20, 21], [22, 23], [4, 5, 10, 11, 16, 17])
    bag_pids = (PID["bag_use_potion"], PID["bag_use_ball"], PID["bag_pocket_switch"])
    for i in range(n):
        lab_i = int(lab_arr[i])
        neg = hard_neg_for(lab_i, i)
        groups = (*crop_groups, [0, 1, 2, 6, 7, 8]) if lab_i in bag_pids else crop_groups
        for cells in groups:
            m = np.zeros(24, dtype=np.float32)
            m[cells] = 1.0
            c_scene.append(i)
            c_mask.append(m)
            c_pos.append(lab_i)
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
        split_group=np.array(split_group, dtype=np.str_),
    )
    out_json = SHARDS / "live_emerald_frames_v4_summary.json"
    out_json.write_text(json.dumps({
        "schema": "live-emerald-frames-v4-summary/2",
        "split_strategy": "v3_contiguous_run_and_ui_whole_source_tag",
        "total_frames": n,
        "val_frames": int(is_val.sum()),
        "v3_base_frames": len(z3["labels"]),
        "v4_ui_frames_added": sum(added_by_cls.values()),
        "added_by_class": dict(sorted(added_by_cls.items())),
        "ui_source_val_tags": sorted(ui_val_tags),
        "ui_source_train_tags": sorted(
            tag for tags in ui_tags_by_cls.values() for tag in tags if tag not in ui_val_tags
        ),
        "ui_classes_without_source_disjoint_val": sorted(ui_singleton),
    }, indent=2), encoding="utf-8")
    print(f"Built {out_npz.name}: total={n} frames (val={int(is_val.sum())}, added={sum(added_by_cls.values())})")
    print(f"  source-disjoint UI val tags: {sorted(ui_val_tags)}")
    print(f"  singleton UI classes without source holdout: {sorted(ui_singleton)}")
    for k, v in sorted(added_by_cls.items()):
        print(f"  {k:26s}: +{v}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
