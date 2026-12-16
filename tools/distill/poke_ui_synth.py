"""Clean-room procedural UI frame synthesizer (L1 state -> L2 render -> L3 mutations).

Only PIL / numpy primitives are used: rectangles, bars, procedural silhouettes and Pillow's built-in bitmap
font. No commercial ROM graphics, fonts or sprites are read or embedded.
"""
from __future__ import annotations

import argparse
import json
import random
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

DIAG_SEED = 20260501
HOLDOUT_SEED = 20261126

SIZES = {"gba": (240, 160), "gbc": (160, 144), "handheld": (480, 320), "web": (640, 360)}
SCREENS = [
    "field_overworld", "battle_root", "battle_moves", "bag_scroll", "party_switch", "modal_confirm",
    "dialog", "shop_modal_4depth", "pc_storage", "battle_target_2v2",
]
MUTATIONS = ["VisualDegraded", "UiTrapChrome", "LayoutShiftModal", "ScrollBoundary", "DualButtonPolarity"]

PALETTE_GBC = [(15, 56, 15), (48, 98, 48), (139, 172, 15), (155, 188, 15)]
BATTLE_PHRASES = [
    "Wild foe appeared!",
    "Lead used Pound!",
    "It is super effective!",
    "Foe fainted! Gained EXP!",
    "What will Lead do?",
]
MOVE_NAMES = ["POUND", "ABSORB", "LEER", "TACKLE"]


def guard_seed(split: str, seed: int, release_seal: bool) -> None:
    """Rule 7: hold-out seed / split needs --release-seal."""
    if (split == "holdout" or seed == HOLDOUT_SEED) and not release_seal:
        raise SystemExit("Rule 7: hold-out split / seed 20261126 requires --release-seal")


def _slot(label, rect, **kw):
    d = {"label": label, "rect": [round(v, 5) for v in rect], "active": True, "pp_zero": False, "fainted": False, "locked": False}
    d.update(kw)
    return d


def build_state(screen: str, rng: random.Random, mutations: list) -> dict:
    slots = []
    if screen == "battle_root":
        for i, l in enumerate(["FIGHT", "BAG", "POKEMON", "RUN"]):
            slots.append(_slot(l, (0.55 + 0.22 * (i % 2), 0.72 + 0.13 * (i // 2), 0.2, 0.1)))
    elif screen == "battle_moves":
        names = ["Tackle", "Ember", "Growl", "Slash"]
        for i, l in enumerate(names):
            s = _slot(l, (0.05 + 0.45 * (i % 2), 0.70 + 0.14 * (i // 2), 0.42, 0.11), pp=rng.randint(0, 25))
            if "UiTrapChrome" in mutations and i == 0:
                s["pp"], s["pp_zero"], s["active"] = 0, True, False
            slots.append(s)
    elif screen == "bag_scroll":
        total = rng.randint(7, 12)
        top = 0 if "ScrollBoundary" not in mutations else 1
        for i in range(total):
            y = 0.12 + 0.15 * (i - top)
            vis = 1.0 if 0.1 <= y <= 0.82 else (0.4 if -0.03 < y < 0.1 else 0.0)
            slots.append(_slot(f"ITEM{i}", (0.1, y, 0.7, 0.1), visible_ratio=vis, row=i))
    elif screen == "party_switch":
        for i in range(6):
            slots.append(_slot(f"MON{i}", (0.05 + 0.48 * (i % 2), 0.08 + 0.28 * (i // 2), 0.44, 0.24), fainted=(i == 3 and "UiTrapChrome" in mutations)))
    elif screen == "shop_modal_4depth":
        for i, l in enumerate(["POTION", "POKE BALL", "ANTIDOTE", "CANCEL"]):
            slots.append(_slot(l, (0.1, 0.12 + 0.14 * i, 0.6, 0.1), price=[300, 200, 100, 0][i]))
        slots.append(_slot("QTY_x01", (0.72, 0.3, 0.2, 0.12)))
    elif screen == "pc_storage":
        for i, l in enumerate(["WITHDRAW ITEM", "DEPOSIT ITEM", "TOSS ITEM", "LOG OFF"]):
            slots.append(_slot(l, (0.08, 0.1 + 0.14 * i, 0.5, 0.1)))
    elif screen == "battle_target_2v2":
        for i, l in enumerate(["FOE_L", "FOE_R", "ALLY"]):
            slots.append(_slot(l, (0.15 + 0.3 * i, 0.2, 0.22, 0.2)))
    elif screen == "modal_confirm":
        slots += [_slot("YES", (0.6, 0.45, 0.15, 0.1)), _slot("NO", (0.6, 0.57, 0.15, 0.1))]
    elif screen == "dialog":
        slots.append(_slot("WAIT_ARROW", (0.9, 0.9, 0.03, 0.04), spinner=True))
    else:  # field_overworld
        for i in range(rng.randint(2, 5)):
            slots.append(_slot(rng.choice(["item_ball", "tree", "portal", "trainer"]), (rng.random() * 0.9, rng.random() * 0.8, 1 / 15, 1 / 10)))
    if "LayoutShiftModal" in mutations:
        dy = 0.12
        for s in slots:
            s["rect"][1] = round(s["rect"][1] + dy, 5)
    return {"screen": screen, "mutations": mutations, "slots": slots}


def _draw_overworld_tiles(
    d: ImageDraw.ImageDraw,
    w: int,
    h: int,
    rng: random.Random,
    gbc: bool,
    env: str | None = None,
) -> None:
    ink = (25, 28, 40) if not gbc else PALETTE_GBC[0]
    if env is None:
        env = rng.choices(["outdoor", "indoor_full", "indoor_compact"], weights=[45, 30, 25])[0]
    if env == "indoor_compact":
        d.rectangle((0, 0, w, h), fill=(0, 0, 0) if not gbc else PALETTE_GBC[0])
        x0 = int(rng.uniform(0.12, 0.28) * w)
        x1 = int(rng.uniform(0.72, 0.88) * w)
        y0 = int(rng.uniform(0.06, 0.22) * h)
        y1 = int(rng.uniform(0.74, 0.94) * h)
        floor = rng.choice([(214, 198, 162), (186, 202, 218), (226, 214, 186)]) if not gbc else PALETTE_GBC[3]
        wall = rng.choice([(88, 72, 64), (68, 86, 118), (112, 92, 74)]) if not gbc else PALETTE_GBC[1]
        d.rectangle((x0, y0, x1, y1), fill=floor, outline=ink)
        wall_h = max(6, int(0.16 * (y1 - y0)))
        d.rectangle((x0, y0, x1, y0 + wall_h), fill=wall, outline=ink)
        # Rug & procedural furniture/stairs inside compact room
        rw = max(10, int(0.28 * (x1 - x0)))
        rh = max(8, int(0.22 * (y1 - y0)))
        rx0 = x0 + (x1 - x0 - rw) // 2
        ry0 = y0 + (y1 - y0 - rh) // 2
        d.rectangle((rx0, ry0, rx0 + rw, ry0 + rh), fill=(164, 92, 82) if not gbc else PALETTE_GBC[2], outline=ink)
        d.rectangle((x0 + 4, y0 + wall_h + 2, x0 + max(10, int(0.20 * (x1 - x0))), y0 + wall_h + max(8, int(0.16 * (y1 - y0)))), fill=(140, 108, 72) if not gbc else PALETTE_GBC[1], outline=ink)
        d.rectangle((x1 - max(10, int(0.20 * (x1 - x0))), y0 + 2, x1 - 4, y0 + wall_h - 2), fill=(196, 210, 224) if not gbc else PALETTE_GBC[2], outline=ink)
    elif env == "indoor_full":
        floor = rng.choice([(214, 198, 162), (178, 196, 214), (212, 204, 160), (192, 212, 216)]) if not gbc else PALETTE_GBC[3]
        wall = rng.choice([(88, 72, 64), (68, 86, 118), (164, 112, 88)]) if not gbc else PALETTE_GBC[1]
        d.rectangle((0, 0, w, h), fill=floor)
        d.rectangle((0, 0, w, int(0.18 * h)), fill=wall)
        # Procedural indoor furniture / rug / stairs
        d.rectangle((int(0.32 * w), int(0.36 * h), int(0.68 * w), int(0.64 * h)), fill=(164, 92, 82) if not gbc else PALETTE_GBC[2], outline=ink)
        for fx in (0.08, 0.72):
            d.rectangle((int(fx * w), int(0.20 * h), int((fx + 0.16) * w), int(0.34 * h)), fill=(140, 108, 72) if not gbc else PALETTE_GBC[1], outline=ink)
    else:
        grass = (88, 168, 84) if not gbc else PALETTE_GBC[2]
        grass2 = (76, 152, 72) if not gbc else PALETTE_GBC[2]
        path_c = rng.choice([(212, 188, 136), (224, 208, 168), (204, 204, 198)]) if not gbc else PALETTE_GBC[3]
        tree_c = (44, 112, 52) if not gbc else PALETTE_GBC[0]
        roof_c = rng.choice([(188, 76, 68), (68, 116, 184)]) if not gbc else PALETTE_GBC[1]
        house_wall = (232, 224, 206) if not gbc else PALETTE_GBC[3]
        d.rectangle((0, 0, w, h), fill=grass)
        # Subtle 16px-scale grass texture & flowers
        step = max(8, w // 15)
        for gy in range(0, h, step):
            for gx in range(0, w, step):
                if ((gx // step) + (gy // step)) % 3 == 0:
                    d.rectangle((gx, gy, gx + step - 2, gy + step - 2), fill=grass2)
        # Dirt/stone paths
        d.rectangle((int(0.36 * w), 0, int(0.64 * w), h), fill=path_c)
        if rng.random() < 0.7:
            py_band = int(rng.uniform(0.35, 0.75) * h)
            d.rectangle((0, py_band, w, py_band + max(10, h // 8)), fill=path_c)
        # Procedural town buildings (roof + light wall + door) at top or bottom corners
        for bx, by in [(0.06, 0.08), (0.68, 0.56)]:
            if rng.random() < 0.75:
                x0, y0 = int(bx * w), int(by * h)
                bw, bh = int(0.24 * w), int(0.26 * h)
                d.rectangle((x0, y0, x0 + bw, y0 + bh // 2), fill=roof_c, outline=ink)
                d.rectangle((x0, y0 + bh // 2, x0 + bw, y0 + bh), fill=house_wall, outline=ink)
                d.rectangle((x0 + bw // 3, y0 + int(0.65 * bh), x0 + 2 * bw // 3, y0 + bh), fill=(92, 68, 52) if not gbc else PALETTE_GBC[0])
        for _ in range(4):
            tx = rng.uniform(0.02, 0.85)
            ty = rng.uniform(0.02, 0.80)
            if 0.30 < tx < 0.68:
                continue
            d.rectangle((int(tx * w), int(ty * h), int((tx + 0.10) * w), int((ty + 0.14) * h)), fill=tree_c, outline=ink)
    # Centered player sprite at ~(7/15, 4/10)
    px, py = int(0.46 * w), int(0.40 * h)
    d.rectangle((px, py, px + max(8, w // 15), py + max(10, h // 10)), fill=(210, 56, 52) if not gbc else PALETTE_GBC[0], outline=ink)


def _apply_pixel_art_texture(img: Image.Image, rng: random.Random, gbc: bool) -> Image.Image:
    """Clean-room procedural 16-bit tile texture (micro-grout + structured dither), preserving black outer void."""
    if gbc:
        return img
    arr = np.asarray(img, dtype=np.int16)
    h, w, _ = arr.shape
    non_void = (arr.sum(axis=-1) > 12)
    yy, xx = np.mgrid[0:h, 0:w]
    tile_grout = (((xx % 8) == 0) | ((yy % 8) == 0)).astype(np.int16) * -10
    sub_tuft = ((((xx + yy) % 4) == 0)).astype(np.int16) * 8
    np_rng = np.random.default_rng(rng.randrange(1 << 30))
    dither = np_rng.integers(-12, 13, size=(h, w, 1), dtype=np.int16)
    delta = (tile_grout[..., None] + sub_tuft[..., None] + dither) * non_void[..., None]
    out = np.clip(arr + delta, 0, 255).astype(np.uint8)
    return Image.fromarray(out, mode="RGB")


def _draw_battle_arena(d: ImageDraw.ImageDraw, w: int, h: int, rng: random.Random, gbc: bool) -> None:
    ink = (24, 28, 36) if not gbc else PALETTE_GBC[0]
    if gbc:
        sky, ground, pad = PALETTE_GBC[3], PALETTE_GBC[2], PALETTE_GBC[1]
    else:
        r = rng.random()
        if r < 0.30:
            sky, ground, pad = (228, 242, 220), (136, 200, 120), (176, 216, 148)
        elif r < 0.55:
            # Soft pastel-green striped Emerald grass arena
            sky, ground, pad = (224, 240, 208), (184, 224, 168), (156, 212, 140)
        elif r < 0.72:
            sky, ground, pad = (168, 224, 240), (128, 200, 112), (168, 212, 144)
        elif r < 0.86:
            sky, ground, pad = (196, 204, 216), (152, 160, 176), (176, 184, 196)
        else:
            sky, ground, pad = rng.choice([((124, 168, 124), (88, 128, 84), (128, 164, 116)), ((116, 108, 124), (92, 84, 96), (136, 128, 140))])
    d.rectangle((0, 0, w, int(0.70 * h)), fill=sky)
    d.rectangle((0, int(0.46 * h), w, int(0.70 * h)), fill=ground)
    d.ellipse((int(0.58 * w), int(0.28 * h), int(0.92 * w), int(0.42 * h)), fill=pad, outline=ink)
    d.ellipse((int(0.08 * w), int(0.52 * h), int(0.46 * w), int(0.68 * h)), fill=pad, outline=ink)
    # Foe & player silhouettes + HP cards (~25% wild/trainer intro frames)
    intro_only = rng.random() < 0.25
    d.rectangle((int(0.68 * w), int(0.14 * h), int(0.84 * w), int(0.34 * h)), fill=(120, 88, 160) if not gbc else PALETTE_GBC[0], outline=ink)
    if not intro_only:
        d.rectangle((int(0.18 * w), int(0.36 * h), int(0.36 * w), int(0.62 * h)), fill=(64, 168, 92) if not gbc else PALETTE_GBC[1], outline=ink)
    d.rectangle((int(0.05 * w), int(0.08 * h), int(0.46 * w), int(0.24 * h)), fill=(246, 244, 232) if not gbc else PALETTE_GBC[3], outline=ink, width=2)
    hp_col = rng.choice([(64, 196, 84), (232, 200, 48), (224, 68, 68)]) if not gbc else PALETTE_GBC[0]
    d.rectangle((int(0.14 * w), int(0.17 * h), int(0.42 * w), int(0.20 * h)), fill=hp_col)
    if not intro_only:
        d.rectangle((int(0.52 * w), int(0.44 * h), int(0.95 * w), int(0.64 * h)), fill=(246, 244, 232) if not gbc else PALETTE_GBC[3], outline=ink, width=2)
        d.rectangle((int(0.62 * w), int(0.54 * h), int(0.91 * w), int(0.57 * h)), fill=hp_col)
    if rng.random() < 0.15:
        d.rectangle((int(0.58 * w), int(0.14 * h), int(0.96 * w), int(0.68 * h)), fill=(246, 244, 232) if not gbc else PALETTE_GBC[3], outline=ink, width=2)


def _draw_text_lines(d: ImageDraw.ImageDraw, x0: float, y0: float, x1: float, y1: float, w: int, h: int, ink, n: int = 2) -> None:
    for i in range(n):
        yy = int((y0 + (i + 0.35) * (y1 - y0) / max(1, n)) * h)
        d.line((int(x0 * w), yy, int(x1 * w), yy), fill=ink, width=max(1, h // 90))


def render(state: dict, w: int, h: int, rng: random.Random, gbc: bool) -> Image.Image:
    scr = state["screen"]
    ink = (28, 36, 48) if not gbc else PALETTE_GBC[0]
    white_box = (248, 248, 244) if not gbc else PALETTE_GBC[3]
    dark_panel = (46, 76, 88) if not gbc else PALETTE_GBC[1]
    bg = (210, 218, 224) if not gbc else PALETTE_GBC[3]
    if scr == "bag_scroll":
        bg = (244, 214, 148) if not gbc else PALETTE_GBC[3]
    elif scr == "party_switch":
        bg = (42, 128, 128) if not gbc else PALETTE_GBC[1]
    elif scr == "pc_storage":
        bg = (146, 188, 224) if not gbc else PALETTE_GBC[2]
    elif scr == "shop_modal_4depth":
        bg = (224, 216, 192) if not gbc else PALETTE_GBC[3]
    img = Image.new("RGB", (w, h), bg)
    d = ImageDraw.Draw(img)
    font = ImageFont.load_default()

    if scr == "field_overworld":
        _draw_overworld_tiles(d, w, h, rng, gbc)
        img = _apply_pixel_art_texture(img, rng, gbc)
        d = ImageDraw.Draw(img)
        for s in state["slots"]:
            x, y, rw, rh = s["rect"]
            # Subtle tile-sized procedural markers (never giant blue overlays)
            cx = int((x + 0.5 * rw) * w)
            cy = int((y + 0.5 * rh) * h)
            r = max(3, min(w, h) // 36)
            lbl = s["label"]
            if lbl == "item_ball":
                d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(216, 68, 56) if not gbc else PALETTE_GBC[0], outline=ink)
            elif lbl == "tree":
                d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(44, 112, 52) if not gbc else PALETTE_GBC[1], outline=ink)
            elif lbl == "portal":
                d.rectangle((cx - r, cy - r // 2, cx + r, cy + r // 2), fill=(156, 84, 72) if not gbc else PALETTE_GBC[2], outline=ink)
            else:
                d.rectangle((cx - r, cy - r, cx + r, cy + r), fill=(84, 128, 176) if not gbc else PALETTE_GBC[1], outline=ink)
    elif scr == "dialog":
        if rng.random() < 0.85:
            _draw_overworld_tiles(d, w, h, rng, gbc)
            img = _apply_pixel_art_texture(img, rng, gbc)
            d = ImageDraw.Draw(img)
        else:
            d.rectangle((0, 0, w, int(0.70 * h)), fill=(72, 128, 192) if not gbc else PALETTE_GBC[1])
        # Bottom white framed dialog box (240x160 GBA spec: y=0.71..0.98)
        d.rectangle((int(0.02 * w), int(0.71 * h), int(0.98 * w), int(0.98 * h)), fill=white_box, outline=(64, 96, 144) if not gbc else ink, width=max(2, h // 55))
        _draw_text_lines(d, 0.06, 0.75, 0.88, 0.94, w, h, ink, n=2)
        d.polygon([(int(0.90 * w), int(0.88 * h)), (int(0.95 * w), int(0.88 * h)), (int(0.925 * w), int(0.94 * h))], fill=(216, 68, 56) if not gbc else ink)
    elif scr == "modal_confirm":
        if rng.random() < 0.35:
            # Sky-blue circular clock/dial modal (clean-room procedural)
            d.rectangle((0, 0, w, h), fill=(88, 168, 212) if not gbc else PALETTE_GBC[2])
            d.ellipse((int(0.24 * w), int(0.10 * h), int(0.76 * w), int(0.78 * h)), fill=white_box, outline=ink, width=max(2, h // 50))
            d.line((int(0.50 * w), int(0.44 * h), int(0.50 * w), int(0.20 * h)), fill=(200, 60, 60) if not gbc else ink, width=2)
            d.line((int(0.50 * w), int(0.44 * h), int(0.66 * w), int(0.44 * h)), fill=ink, width=2)
            d.rectangle((int(0.04 * w), int(0.79 * h), int(0.96 * w), int(0.96 * h)), fill=white_box, outline=ink, width=2)
        else:
            _draw_overworld_tiles(d, w, h, rng, gbc)
            img = _apply_pixel_art_texture(img, rng, gbc)
            d = ImageDraw.Draw(img)
            d.rectangle((int(0.02 * w), int(0.71 * h), int(0.98 * w), int(0.98 * h)), fill=white_box, outline=ink, width=2)
            d.rectangle((int(0.66 * w), int(0.42 * h), int(0.96 * w), int(0.70 * h)), fill=white_box, outline=ink, width=2)
            d.text((int(0.72 * w), int(0.46 * h)), "YES", fill=ink, font=font)
            d.text((int(0.72 * w), int(0.58 * h)), "NO", fill=ink, font=font)
    elif scr in ("battle_root", "battle_moves", "battle_target_2v2"):
        _draw_battle_arena(d, w, h, rng, gbc)
        img = _apply_pixel_art_texture(img, rng, gbc)
        d = ImageDraw.Draw(img)
        if scr == "battle_root":
            dp = rng.choice([(40, 80, 96), (46, 76, 88), (36, 68, 82)]) if not gbc else PALETTE_GBC[1]
            if rng.random() < 0.45:
                d.rectangle((int(0.01 * w), int(0.71 * h), int(0.50 * w), int(0.99 * h)), fill=dp, outline=ink, width=2)
                d.text((int(0.04 * w), int(0.76 * h)), "What will MON do?", fill=(248, 248, 244) if not gbc else PALETTE_GBC[3], font=font)
                d.rectangle((int(0.50 * w), int(0.71 * h), int(0.99 * w), int(0.99 * h)), fill=white_box, outline=ink, width=2)
                for s in state["slots"]:
                    x, y, rw, rh = s["rect"]
                    d.rectangle((x * w, y * h, (x + rw) * w, (y + rh) * h), fill=white_box, outline=ink)
                    if rw * w > 24 and rh * h > 10:
                        d.text((x * w + 2, y * h + 1), s["label"][:8], fill=ink, font=font)
            else:
                gold_c = (200, 152, 64) if not gbc else PALETTE_GBC[2]
                slate_c = (48, 56, 72) if not gbc else ink
                cream_c = (240, 236, 224) if not gbc else PALETTE_GBC[3]
                d.rectangle((int(0.01 * w), int(0.71 * h), int(0.99 * w), int(0.99 * h)), fill=dp, outline=slate_c, width=1)
                d.rectangle((int(0.015 * w), int(0.715 * h), int(0.985 * w), int(0.985 * h)), outline=gold_c, width=max(3, h // 45))
                d.rectangle((int(0.03 * w), int(0.73 * h), int(0.97 * w), int(0.97 * h)), outline=cream_c, width=1)
                txt_c = (248, 248, 244) if not gbc else PALETTE_GBC[3]
                d.text((int(0.06 * w), int(0.75 * h)), rng.choice(BATTLE_PHRASES)[:26], fill=txt_c, font=font)
                d.text((int(0.06 * w), int(0.85 * h)), rng.choice(BATTLE_PHRASES)[:24], fill=txt_c, font=font)
        elif scr == "battle_moves":
            slate = (88, 88, 112) if not gbc else ink
            d.rectangle((int(0.01 * w), int(0.71 * h), int(0.67 * w), int(0.99 * h)), fill=white_box, outline=slate, width=max(2, h // 55))
            d.rectangle((int(0.67 * w), int(0.71 * h), int(0.99 * w), int(0.99 * h)), fill=white_box, outline=slate, width=max(2, h // 55))
            for idx_s, s in enumerate(state["slots"]):
                x, y, rw, rh = s["rect"]
                fill = white_box if s["active"] else ((180, 120, 120) if not gbc else PALETTE_GBC[1])
                d.rectangle((x * w * 0.68, y * h, (x + rw * 0.68) * w, (y + rh) * h), fill=fill, outline=slate)
                d.text((int(x * w * 0.68) + 2, int(y * h) + 1), MOVE_NAMES[idx_s % len(MOVE_NAMES)], fill=ink, font=font)
            d.text((int(0.70 * w), int(0.75 * h)), "PP 20/20", fill=ink, font=font)
            _draw_text_lines(d, 0.70, 0.85, 0.95, 0.94, w, h, ink, n=1)
        else:
            for s in state["slots"]:
                x, y, rw, rh = s["rect"]
                d.rectangle((x * w, y * h, (x + rw) * w, (y + rh) * h), fill=white_box, outline=ink, width=2)
    else:
        for s in state["slots"]:
            x, y, rw, rh = s["rect"]
            box = (x * w, y * h, (x + rw) * w, (y + rh) * h)
            fill = (242, 240, 232) if s["active"] else (140, 140, 150)
            if gbc:
                fill = PALETTE_GBC[2] if s["active"] else PALETTE_GBC[1]
            d.rectangle(box, fill=fill, outline=ink)
            if rw * w > 24 and rh * h > 10:
                d.text((box[0] + 2, box[1] + 1), s["label"][:10], fill=ink, font=font)

    if "VisualDegraded" in state["mutations"]:
        arr = np.asarray(img).astype(np.int16)
        arr += np.array([[[rng.randint(-8, 8) for _ in range(3)]]], dtype=np.int16)
        img = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8))
        img = img.resize((max(8, w // 2), max(8, h // 2)), Image.NEAREST).resize((w, h), Image.NEAREST)
    return img


def generate(out: Path, seed: int, per_screen: int, split: str, release_seal: bool) -> int:
    guard_seed(split, seed, release_seal)
    rng = random.Random(seed)
    out.mkdir(parents=True, exist_ok=True)
    manifest = out / "oracle_ui_manifest.jsonl"
    n = 0
    with manifest.open("w", encoding="utf-8") as mf:
        for screen in SCREENS:
            for i in range(per_screen):
                muts = [m for m in MUTATIONS if rng.random() < 0.3]
                state = build_state(screen, rng, muts)
                kind = rng.choice(list(SIZES))
                w, h = SIZES[kind]
                img = render(state, w, h, rng, gbc=(kind == "gbc"))
                name = f"{screen}_{i:03d}_{kind}.png"
                img.save(out / name)
                mf.write(json.dumps({"file": name, "size": [w, h], "kind": kind, "seed": seed, "split": split, **state}) + "\n")
                n += 1
    return n


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--seed", type=int, default=DIAG_SEED)
    ap.add_argument("--split", choices=["diag", "holdout"], default="diag")
    ap.add_argument("--per-screen", type=int, default=4)
    ap.add_argument("--release-seal", action="store_true")
    a = ap.parse_args(argv)
    n = generate(a.out, a.seed, a.per_screen, a.split, a.release_seal)
    print(f"wrote {n} frames + oracle_ui_manifest.jsonl to {a.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
