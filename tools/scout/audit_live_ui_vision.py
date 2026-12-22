"""Audit v4 Vision stack (PokeVisionStudent + GemmaDensePatchHead-PokeUI) on all 29 real live GBA UI screens."""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image
import torch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "distill"))
import distill_poke_vision_student as DV  # noqa: E402
import shard_io as S  # noqa: E402

KDIR = ROOT / "pokemon-emerald-rust" / "knowledge"
FRAMES_DIR = KDIR / "ui_frames"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"

EXPECTED_CLASSES: dict[str, str] = {
    "01_title_screen":          "modal_confirm_yes",
    "02_intro_menu_or_birch":   "modal_confirm_yes",
    "03_birch_speech_dialog":   "dialog_wait_spinner",
    "04_moving_van_intro":      "field_path_progress",
    "05_indoor_bedroom":        "field_path_progress",
    "06_starter_route101":      "field_path_progress",
    "07_birch_lab":             "field_path_progress",
    "08_rival_outdoor":         "field_path_progress",
    "09_petalburg_outdoor":     "field_path_progress",
    "10_overworld_field":       "field_path_progress",
    "11_start_menu":            "modal_cancel_no",
    "12_pokedex_menu":          "modal_cancel_no",
    "13_party_menu":            "battle_party_switch",
    "14_bag_items_pocket":      "bag_use_potion",
    "15_bag_pokeballs_pocket":  "bag_use_ball",
    "16_bag_tmhm_pocket":       "bag_pocket_switch",
    "17_bag_berries_pocket":    "bag_pocket_switch",
    "18_bag_keyitems_pocket":   "bag_pocket_switch",
    "19_battle_wild_root":      "battle_fight",
    "20_battle_move_select":    "battle_move_super_eff",
    "21_battle_bag_menu":       "battle_bag_heal",
    "22_battle_party_switch":   "battle_party_switch",
    "23_naming_keyboard_grid":  "modal_confirm_yes",
    "24_dialog_wait_spinner":   "dialog_wait_spinner",
    "25_nurse_yes_no_dialog":   "dialog_wait_spinner",
    "26_pc_storage_menu":       "pc_withdraw_essential",
    "27_mart_welcome_buy_sell": "shop_safe_buy_single",
    "28_mart_item_list":        "shop_safe_buy_single",
    "29_mart_qty_spinbox":      "shop_abort_spinbox_exit",
}


def main() -> int:
    stu = DV.PokeVisionStudent()
    wsd = S.read_safetensors_f32(MODELS / "poke_vision_student.safetensors")
    stu.load_state_dict({
        (k.replace(".weight", "") if k.endswith(("norm.weight", "norm1.weight", "norm2.weight")) else k): torch.from_numpy(v)
        for k, v in wsd.items()
    })
    stu.eval()
    wd = S.read_safetensors_f32(MODELS / "gemma_dense_poke_ui_head.safetensors")
    uz = np.load(SHARDS / "ui_vision_dataset.npz")
    protos = uz["protos"].astype(np.float32)
    names = json.loads((SHARDS / "poke_bank_meta.json").read_text(encoding="utf-8"))["names"]

    exact_cnt = 0
    fam_cnt = 0
    rows = []
    for tag, exp in sorted(EXPECTED_CLASSES.items()):
        p = FRAMES_DIR / f"{tag}.png"
        arr = np.asarray(Image.open(p).convert("RGB").resize((168, 112), Image.Resampling.BILINEAR), dtype=np.uint8)
        feats = DV.extract_184_batch(arr[None, ...])
        with torch.no_grad():
            taps = stu(feats)[0].numpy()
        out = S.dense_patch_head_forward(wd, taps, (4, 6), [])
        scores = out["pooled_768"] @ protos[:28].T
        idx = int(np.argmax(scores))
        pred = names[idx]
        sc = float(scores[idx])
        exact_hit = (pred == exp)
        fam_hit = exact_hit or (exp.startswith("bag_") and pred.startswith("bag_"))
        exact_cnt += int(exact_hit)
        fam_cnt += int(fam_hit)
        rows.append((tag, exp, pred, sc, exact_hit, fam_hit))
        print(f"  {tag:26s} exp={exp:24s} pred={pred:24s} ({sc:.3f}) {'OK' if fam_hit else 'MISS'}")

    total = len(rows)
    print(f"v4 Live UI Vision Audit: exact={exact_cnt}/{total} ({exact_cnt/total:.1%}), family={fam_cnt}/{total} ({fam_cnt/total:.1%})")
    return 0 if fam_cnt >= 28 else 1


if __name__ == "__main__":
    raise SystemExit(main())
