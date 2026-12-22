"""Offline EmbeddingGemma-2 Teacher Extraction (Phase A: Semantic GDT1 Bank + Phase B: Vision Teacher Targets).

STRICTLY OFFLINE: EmbeddingGemma-2 is loaded ONLY here to generate training targets, then freed.
ZERO EmbeddingGemma-2 weights are ever loaded at runtime or distributed in pokemon-emerald-rust/models or HF.
Clean-room: only procedural PIL geometry; 0 ROM bytes; Rule 7 guard on holdout seed 20261126.
"""
from __future__ import annotations

import argparse
import json
import random
import sys
import time
from pathlib import Path

import numpy as np
import torch
from PIL import Image, ImageDraw, ImageFont
from transformers import AutoModel, AutoTokenizer

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import poke_shard_dump as P  # noqa: E402
import poke_ui_synth as U  # noqa: E402
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
GEMMA2_DIR = Path(r"C:\Users\lp\.cache\huggingface\embeddinggemma-2")
HOLDOUT_SEED = 20261126

PROTO_PROMPTS = {
    "battle_fight": ["pokemon battle root menu fight bag pokemon run", "gba battle action selection 2x2 menu"],
    "battle_move_super_eff": ["pokemon battle moves menu 4 attack slots super effective", "battle move selection panel with type and pp"],
    "battle_move_priority": ["pokemon battle moves menu quick priority attack finish", "fast priority attack move slot in battle"],
    "battle_move_status": ["pokemon battle moves menu status paralyze sleep protect", "status utility move slot in battle"],
    "battle_bag_heal": ["pokemon battle bag heal potion recovery item", "use healing potion from bag in battle"],
    "battle_party_switch": ["pokemon party switch screen 6 slots hp bars", "party pokemon roster hp bars switch"],
    "battle_run_escape": ["pokemon wild battle run escape bottom right", "escape from wild pokemon battle"],
    "battle_2v2_foe_focus": ["pokemon double battle 2v2 target selection foe focus", "double battle target foe selection"],
    "field_path_progress": ["pokemon overworld field road grass town map exploration", "rpg top-down overworld walking on road or town"],
    "field_interact_npc_item": ["pokemon overworld npc item ball interaction", "interact with npc or item ball in overworld"],
    "field_portal_warp": ["pokemon overworld door stairs warp portal transition", "enter door or stairs warp in overworld"],
    "field_detour_obstacle": ["pokemon overworld obstacle ledge trainer detour", "detour around obstacle or trainer in overworld"],
    "bag_use_potion": ["pokemon bag item scroll list use potion", "bag item list menu select potion"],
    "bag_use_ball": ["pokemon bag pokeball pocket throw ball", "bag pokeball pocket throw pokeball"],
    "bag_scroll_reveal": ["pokemon bag offscreen scroll down reveal item", "bag scroll bar down to reveal offscreen item"],
    "bag_pocket_switch": ["pokemon bag 5 pockets left right switch tab", "bag pocket tabs switch left or right"],
    "shop_safe_buy_single": ["pokemon mart shop menu money box potion price list buy", "pokemart shop buy menu with money and item prices"],
    "shop_abort_spinbox_exit": ["pokemon mart shop quantity x01 spinbox cancel exit", "pokemart quantity spinbox cancel and exit"],
    "pc_deposit_overflow": ["pokemon center pc item storage deposit box", "pokemon center pc storage deposit item"],
    "pc_withdraw_essential": ["pokemon center pc item storage withdraw essential", "pokemon center pc storage withdraw item"],
    "modal_confirm_yes": ["pokemon white dialog with yes no confirm box cursor", "yes no confirmation prompt box in dialog"],
    "modal_cancel_no": ["pokemon yes no confirm box cancel no", "yes no confirmation prompt cancel no"],
    "dialog_advance_a": ["pokemon bottom white dialog textbox dark text advance", "bottom rpg white dialog box with text"],
    "dialog_wait_spinner": ["pokemon bottom dialog textbox red triangle arrow wait", "bottom dialog box with red waiting arrow"],
    "puzzle_vermilion_adj": ["pokemon gym switch trash can puzzle grid", "gym switch grid puzzle"],
    "puzzle_ice_slide": ["pokemon gym ice slide cracked floor puzzle", "gym ice slide cracked floor puzzle"],
    "bike_mach_speed": ["pokemon mach bike cracked floor speed", "mach bike fast speed over cracked floor"],
    "bike_acro_hop": ["pokemon acro bike hopping stepping stones", "acro bike hopping over stepping stones"],
    "neg_chrome_border": ["invalid empty chrome border ui trap background", "empty decorative border ui trap"],
    "neg_pp_zero_disabled": ["disabled move slot zero pp empty gray", "zero pp disabled move slot"],
    "neg_fainted_locked": ["fainted pokemon hp zero locked party slot", "fainted pokemon zero hp locked slot"],
    "neg_shop_cash_drain": ["insufficient money shop cash drain trap", "not enough money shop trap"],
}


def unit64(v: np.ndarray) -> np.ndarray:
    v64 = v.astype(np.float64)
    n = np.linalg.norm(v64, axis=-1, keepdims=True)
    return (v64 / np.maximum(n, 1e-12)).astype(np.float32)


def build_gemma2_bank(model, tok, out_dir: Path) -> np.ndarray:
    vecs = []
    for name, _ in P.PROTOS:
        prompts = PROTO_PROMPTS[name]
        embs = []
        for txt in prompts:
            q = f"task: classification | query: {txt}"
            ids = tok.encode(q, return_tensors="pt")
            with torch.no_grad():
                out = model(input_ids=ids, attention_mask=torch.ones_like(ids))
                v = out.last_hidden_state.mean(dim=1).squeeze(0).cpu().numpy()
            embs.append(unit64(v))
        vecs.append(unit64(np.mean(embs, axis=0)))
    raw = np.stack(vecs).astype(np.float64)  # [32, 768]
    centered = raw - raw.mean(axis=0, keepdims=True)
    cov = (centered.T @ centered) / len(raw) + 0.15 * np.eye(768)
    eigvals, eigvecs = np.linalg.eigh(cov)
    inv_sqrt = eigvecs @ np.diag(1.0 / np.sqrt(np.maximum(eigvals, 1e-6))) @ eigvecs.T
    whitened = centered @ inv_sqrt
    blended = 0.70 * centered + 0.30 * whitened
    protos = unit64(blended)

    off_diag = protos @ protos.T - np.eye(len(protos), dtype=np.float32)
    print(f"[Phase A] EmbeddingGemma-2 GDT1 bank: shape={protos.shape} max_off_diag_cos={off_diag.max():.4f}")
    assert np.all(np.isfinite(protos))

    entries = [
        {
            "role_id": i % 5,
            "mode_group": P.PROTOS[i][1],
            "cohesion_bits": S.f32_bits([0.9])[0],
            "key_hash": P.fnv64(P.PROTOS[i][0]),
            "vec_bits": S.f32_bits(protos[i]),
        }
        for i in range(len(P.PROTOS))
    ]
    (out_dir / "poke_bank.gdt1").write_bytes(S.write_gdt1(entries))
    meta = {
        "dim": 768,
        "count": len(P.PROTOS),
        "seed": 20260501,
        "names": [n for n, _ in P.PROTOS],
        "mode_groups": [g for _, g in P.PROTOS],
        "mrl_first_256_orthogonal": False,
        "teacher_source": "offline-embeddinggemma2-semantic",
        "runtime_requires_gemma2": False,
    }
    (out_dir / "poke_bank_meta.json").write_text(json.dumps(meta, indent=1))
    return protos


DIALOG_PHRASES = [
    "Welcome to the town!",
    "Press A to continue...",
    "Watch out for wild monsters!",
    "Your party is fully healed.",
    "Professor Birch needs help!",
    "Choose your partner carefully.",
    "Would you like to save?",
    "A wild creature appeared!",
]

STRATIFIED_SCREENS = (
    ["field_overworld"] * 22
    + ["dialog"] * 20
    + ["modal_confirm"] * 10
    + ["battle_root"] * 10
    + ["battle_moves"] * 10
    + ["shop_modal_4depth"] * 6
    + ["bag_scroll"] * 5
    + ["party_switch"] * 5
    + ["pc_storage"] * 3
    + ["battle_target_2v2"] * 3
    + ["puzzle_gym"] * 3
    + ["bike_terrain"] * 3
)


def _draw_rich_overworld(img: Image.Image, rng: random.Random, w: int, h: int, gbc: bool) -> Image.Image:
    d = ImageDraw.Draw(img)
    ink = (24, 28, 36) if not gbc else U.PALETTE_GBC[0]
    style = rng.choice(["compact_indoor", "compact_indoor", "grass_route", "grass_route", "stone_city", "full_indoor", "dark_forest_cave", "town_banner"])
    if style == "compact_indoor":
        U._draw_overworld_tiles(d, w, h, rng, gbc, env="indoor_compact")
    elif style == "full_indoor":
        sub = rng.choice(["center", "mart", "gym"])
        floor = (232, 224, 208) if sub == "center" else ((206, 218, 230) if sub == "mart" else (188, 194, 202))
        if gbc:
            floor = U.PALETTE_GBC[3]
        d.rectangle((0, 0, w, h), fill=floor)
        d.rectangle((0, 0, w, int(0.18 * h)), fill=(196, 84, 76) if sub == "center" else ((68, 120, 184) if sub == "mart" else (96, 104, 118)))
        if sub == "center":
            d.rectangle((int(0.28 * w), int(0.14 * h), int(0.72 * w), int(0.32 * h)), fill=(224, 96, 88), outline=ink, width=2)
            d.rectangle((int(0.46 * w), int(0.10 * h), int(0.54 * w), int(0.22 * h)), fill=(240, 140, 160), outline=ink)
        elif sub == "mart":
            d.rectangle((int(0.06 * w), int(0.28 * h), int(0.30 * w), int(0.68 * h)), fill=(84, 136, 196), outline=ink, width=2)
            d.rectangle((int(0.56 * w), int(0.28 * h), int(0.88 * w), int(0.44 * h)), fill=(96, 168, 120), outline=ink)
        else:
            for px in (0.18, 0.76):
                d.rectangle((int(px * w), int(0.24 * h), int((px + 0.08) * w), int(0.76 * h)), fill=(120, 128, 142), outline=ink)
        d.rectangle((int(0.46 * w), int(0.42 * h), int(0.52 * w), int(0.52 * h)), fill=(210, 56, 52), outline=ink)
    elif style == "dark_forest_cave":
        bg = rng.choice([(36, 72, 42), (76, 62, 52)]) if not gbc else U.PALETTE_GBC[0]
        path = (164, 144, 108) if not gbc else U.PALETTE_GBC[2]
        d.rectangle((0, 0, w, h), fill=bg)
        d.rectangle((int(0.32 * w), 0, int(0.66 * w), h), fill=path)
        d.rectangle((int(0.15 * w), int(0.40 * h), int(0.85 * w), int(0.62 * h)), fill=path)
        d.rectangle((int(0.46 * w), int(0.40 * h), int(0.52 * w), int(0.50 * h)), fill=(210, 56, 52), outline=ink)
    elif style in ("stone_city", "town_banner"):
        plaza = rng.choice([(208, 206, 196), (192, 196, 204), (218, 210, 186)]) if not gbc else U.PALETTE_GBC[3]
        d.rectangle((0, 0, w, h), fill=plaza)
        for bx, by, rc in [(0.05, 0.06, (188, 76, 68)), (0.66, 0.08, (68, 116, 184)), (0.64, 0.58, (188, 76, 68))]:
            x0, y0 = int(bx * w), int(by * h)
            bw, bh = int(0.26 * w), int(0.26 * h)
            d.rectangle((x0, y0, x0 + bw, y0 + bh // 2), fill=rc if not gbc else U.PALETTE_GBC[1], outline=ink)
            d.rectangle((x0, y0 + bh // 2, x0 + bw, y0 + bh), fill=(238, 232, 218) if not gbc else U.PALETTE_GBC[3], outline=ink)
        if rng.random() < 0.5:
            d.rectangle((int(0.08 * w), int(0.64 * h), int(0.34 * w), int(0.86 * h)), fill=(88, 164, 224) if not gbc else U.PALETTE_GBC[2], outline=ink)
        d.rectangle((int(0.46 * w), int(0.40 * h), int(0.52 * w), int(0.50 * h)), fill=(210, 56, 52), outline=ink)
        if style == "town_banner":
            font = ImageFont.load_default()
            d.rectangle((4, 4, int(w * 0.48), int(h * 0.19)), fill=(246, 246, 240), outline=(48, 88, 128), width=2)
            d.text((10, 9), "PETALBURG CITY", fill=ink, font=font)
    else:
        U._draw_overworld_tiles(d, w, h, rng, gbc, env="outdoor")
        if rng.random() < 0.40 and not gbc:
            # Bottom-half town building (blue or red roof + cream wall + door)
            bx = int(rng.uniform(0.08, 0.58) * w)
            bw, bh = int(0.30 * w), int(0.30 * h)
            by = int(0.66 * h)
            rc = rng.choice([(68, 116, 184), (188, 76, 68)])
            d.rectangle((bx, by, bx + bw, by + bh // 2), fill=rc, outline=ink)
            d.rectangle((bx, by + bh // 2, bx + bw, min(h - 2, by + bh)), fill=(238, 232, 218), outline=ink)
            d.rectangle((bx + bw // 3, by + int(0.65 * bh), bx + 2 * bw // 3, min(h - 2, by + bh)), fill=(92, 68, 52))
    return U._apply_pixel_art_texture(img, rng, gbc)


def _apply_chrome_trap(img: Image.Image, gbc: bool) -> Image.Image:
    d = ImageDraw.Draw(img)
    w, h = img.size
    t = max(4, h // 18)
    col = (240, 20, 210) if not gbc else U.PALETTE_GBC[0]
    d.rectangle((0, 0, w - 1, h - 1), outline=col, width=t)
    return img


def render_diverse_scene(scr: str, rng: random.Random, w: int = 240, h: int = 160) -> tuple[dict, Image.Image]:
    muts = []
    trap_prob = 0.06 if scr in ("field_overworld", "dialog", "modal_confirm") else 0.10
    if rng.random() < trap_prob:
        muts.append("UiTrapChrome")
    if rng.random() < 0.22:
        muts.append("LayoutShiftModal")
    st = P.build_state(scr, rng, muts)
    gbc = rng.random() < 0.08
    font = ImageFont.load_default()
    ink = (28, 36, 48) if not gbc else U.PALETTE_GBC[0]
    white_box = (248, 248, 244) if not gbc else U.PALETTE_GBC[3]

    if scr == "field_overworld":
        img = Image.new("RGB", (w, h), (210, 218, 224))
        img = _draw_rich_overworld(img, rng, w, h, gbc)
        if "UiTrapChrome" not in muts:
            st["slots"].extend([
                U._slot("FIELD_ROW3_L", (0.02, 0.76, 0.30, 0.22)),
                U._slot("FIELD_ROW3_M", (0.35, 0.76, 0.30, 0.22)),
                U._slot("FIELD_ROW3_R", (0.68, 0.76, 0.30, 0.22)),
            ])
        return st, (_apply_chrome_trap(img, gbc) if "UiTrapChrome" in muts else img)

    if scr == "dialog":
        img = Image.new("RGB", (w, h), (48, 88, 128))
        if rng.random() < 0.80:
            img = _draw_rich_overworld(img, rng, w, h, gbc)
        d = ImageDraw.Draw(img)
        border_c = rng.choice([(64, 96, 144), (56, 128, 120), (144, 68, 68), (64, 72, 88)]) if not gbc else ink
        d.rectangle((int(0.015 * w), int(0.70 * h), int(0.985 * w), int(0.985 * h)), fill=white_box, outline=border_c, width=max(2, h // 50))
        d.rectangle((int(0.03 * w), int(0.72 * h), int(0.97 * w), int(0.965 * h)), outline=(180, 192, 208) if not gbc else ink, width=1)
        phrase = rng.choice(DIALOG_PHRASES)
        d.text((int(0.06 * w), int(0.75 * h)), phrase[:28], fill=ink, font=font)
        if len(phrase) > 14:
            d.text((int(0.06 * w), int(0.85 * h)), rng.choice(DIALOG_PHRASES)[:24], fill=ink, font=font)
        if rng.random() < 0.55:
            d.polygon([(int(0.90 * w), int(0.87 * h)), (int(0.95 * w), int(0.87 * h)), (int(0.925 * w), int(0.93 * h))], fill=(216, 68, 56) if not gbc else ink)
        if "UiTrapChrome" not in muts:
            st["slots"].extend([
                U._slot("DIALOG_L", (0.02, 0.76, 0.30, 0.22)),
                U._slot("DIALOG_M", (0.35, 0.76, 0.30, 0.22)),
                U._slot("DIALOG_R", (0.68, 0.76, 0.30, 0.22)),
            ])
        return st, (_apply_chrome_trap(img, gbc) if "UiTrapChrome" in muts else img)

    if scr == "modal_confirm":
        if rng.random() < 0.75:
            img = Image.new("RGB", (w, h), (210, 218, 224))
            img = _draw_rich_overworld(img, rng, w, h, gbc)
            d = ImageDraw.Draw(img)
            d.rectangle((int(0.015 * w), int(0.70 * h), int(0.985 * w), int(0.985 * h)), fill=white_box, outline=ink, width=2)
            d.text((int(0.06 * w), int(0.76 * h)), rng.choice(DIALOG_PHRASES)[:24], fill=ink, font=font)
            d.rectangle((int(0.66 * w), int(0.42 * h), int(0.96 * w), int(0.70 * h)), fill=white_box, outline=ink, width=2)
            d.text((int(0.70 * w), int(0.46 * h)), "> YES", fill=ink, font=font)
            d.text((int(0.74 * w), int(0.58 * h)), "NO", fill=ink, font=font)
            return st, (_apply_chrome_trap(img, gbc) if "UiTrapChrome" in muts else img)

    img = P.render(st, w, h, rng, gbc=gbc)
    if "UiTrapChrome" not in muts:
        if scr == "battle_root":
            st["slots"].extend([
                U._slot("BATTLE_ROW3_L", (0.02, 0.76, 0.30, 0.22)),
                U._slot("BATTLE_ROW3_M", (0.35, 0.76, 0.30, 0.22)),
                U._slot("BATTLE_ROW3_R", (0.68, 0.76, 0.30, 0.22)),
            ])
        elif scr == "battle_moves":
            st["slots"].extend([
                U._slot("BMOVE_ROW3_L", (0.02, 0.76, 0.30, 0.22)),
                U._slot("BMOVE_ROW3_M", (0.35, 0.76, 0.30, 0.22)),
                U._slot("BMOVE_ROW3_R", (0.68, 0.76, 0.30, 0.22)),
            ])
    d = ImageDraw.Draw(img)
    if scr == "shop_modal_4depth" and not gbc:
        d.rectangle((4, 4, int(w * 0.36), int(h * 0.22)), fill=(248, 248, 248), outline=(72, 88, 120), width=2)
        d.rectangle((int(w * 0.44), 6, w - 6, int(h * 0.66)), fill=(248, 224, 184), outline=(96, 80, 64), width=2)
        d.rectangle((6, int(h * 0.72), w - 6, h - 6), fill=(248, 248, 248), outline=(48, 176, 152), width=2)
    return st, img


def extract_gemma2_vision(model, img: Image.Image) -> tuple[np.ndarray, np.ndarray]:
    """Run offline EmbeddingGemma-2 vision_tower + multimodal forward on 288x192 (4x6=24 tokens)."""
    im_288 = img.resize((288, 192), Image.Resampling.BILINEAR)
    arr = np.asarray(im_288, dtype=np.float32) / 127.5 - 1.0  # [192, 288, 3]
    gh, gw = 12, 18
    patches = arr.reshape(gh, 16, gw, 16, 3).transpose(0, 2, 1, 3, 4).reshape(1, gh * gw, 16 * 16 * 3)
    pv = torch.from_numpy(patches)
    ys, xs = torch.meshgrid(torch.arange(gh), torch.arange(gw), indexing="ij")
    pos = torch.stack([xs.flatten(), ys.flatten()], dim=-1).unsqueeze(0)

    # Input IDs: [BOS=2, BOI=255999, IMAGE_TOKEN=258880 * 24, EOI=258882]
    ids = torch.tensor([[2, 255999] + [258880] * 24 + [258882]], dtype=torch.long)
    mask = torch.ones_like(ids)
    with torch.no_grad():
        vout = model.vision_tower(pixel_values=pv, pixel_position_ids=pos)
        taps = vout.last_hidden_state.squeeze(0).cpu().numpy().astype(np.float32)  # [24, 768]
        mout = model(input_ids=ids, attention_mask=mask, pixel_values=pv, image_position_ids=pos)
        g768 = unit64(mout.last_hidden_state.mean(dim=1).squeeze(0).cpu().numpy())
    return taps, g768


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--count", type=int, default=640)
    ap.add_argument("--seed", type=int, default=20260501)
    ap.add_argument("--release-seal", action="store_true")
    a = ap.parse_args()

    if a.seed == HOLDOUT_SEED and not a.release_seal:
        raise SystemExit(f"Rule 7 guard: holdout seed {HOLDOUT_SEED} refused without --release-seal")

    t0 = time.time()
    SHARDS.mkdir(parents=True, exist_ok=True)
    tok = AutoTokenizer.from_pretrained(str(GEMMA2_DIR), local_files_only=True)
    tok.pad_token_id = 0
    model = AutoModel.from_pretrained(str(GEMMA2_DIR), local_files_only=True, dtype=torch.float32)
    model.eval()
    print(f"Loaded offline EmbeddingGemma-2 teacher in {time.time() - t0:.2f}s")

    protos = build_gemma2_bank(model, tok, SHARDS)

    rng = random.Random(a.seed)
    rgbs, taps_list, g768_list, labels, is_val = [], [], [], [], []
    crop_scene, crop_mask, crop_pos, crop_neg, crop_val = [], [], [], [], []

    t1 = time.time()
    for idx in range(a.count):
        scr = STRATIFIED_SCREENS[idx % len(STRATIFIED_SCREENS)]
        st, img = render_diverse_scene(scr, rng, 240, 160)
        rgb_168 = np.asarray(img.resize((168, 112), Image.Resampling.BILINEAR), dtype=np.uint8)
        taps, g768 = extract_gemma2_vision(model, img)
        lab = P.label_of(st)
        val_flag = (idx % 7) == 0

        rgbs.append(rgb_168)
        taps_list.append(taps)
        g768_list.append(g768)
        labels.append(lab)
        is_val.append(val_flag)

        for sl in st["slots"]:
            cells = P.crop_cells(sl["rect"])
            if not cells:
                continue
            m = np.zeros(24, dtype=np.float32)
            m[cells] = 1.0
            pos_id = P.slot_label(st, sl)
            neg_id = P.NEG_PP0 if scr == "battle_moves" else (P.NEG_FAINT if scr == "party_switch" else P.NEG_CHROME)
            crop_scene.append(idx)
            crop_mask.append(m)
            crop_pos.append(pos_id)
            crop_neg.append(neg_id)
            crop_val.append(val_flag)

        if (idx + 1) % 80 == 0:
            print(f"  [Phase B] {idx + 1}/{a.count} scenes extracted ({time.time() - t1:.1f}s)")

    out_npz = SHARDS / "gemma2_vision_teacher.npz"
    np.savez(
        out_npz,
        rgb_168x112=np.stack(rgbs).astype(np.uint8),
        teacher_patch_taps=np.stack(taps_list).astype(np.float32),
        teacher_global_768=np.stack(g768_list).astype(np.float32),
        labels=np.array(labels, dtype=np.int64),
        is_val=np.array(is_val, dtype=bool),
        crop_scene=np.array(crop_scene, dtype=np.int64),
        crop_mask=np.stack(crop_mask).astype(np.float32),
        crop_pos=np.array(crop_pos, dtype=np.int64),
        crop_neg=np.array(crop_neg, dtype=np.int64),
        crop_is_val=np.array(crop_val, dtype=bool),
        protos=protos.astype(np.float32),
        grid=np.array([4, 6], dtype=np.int64),
    )
    print(f"Saved {out_npz} ({a.count} scenes, {len(crop_scene)} crops) in {time.time() - t0:.1f}s")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
