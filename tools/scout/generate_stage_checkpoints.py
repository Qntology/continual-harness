"""Generate playable Stage 03..09 test checkpoints via live Emerald RAM injection + Fly-Warp.

Preserves genuine `Emerald-GBAdvance/splits/stage_02_start.state` untouched.
Mutates SaveBlock1/SaveBlock2/gPlayerParty (properly encrypted Gen 3 substructs + checksums),
warps cleanly from a real Rustboro Gym door state into each stage hub so map OnLoad/OnTransition
scripts initialize properly, settles overworld state, saves `stage_03_start.state`..`stage_09_start.state`,
and runs a full reload + door-entry verification pass.
"""
from __future__ import annotations

import json
import struct
import sys
from pathlib import Path
from typing import Any

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from pokemon_env.emulator import EmeraldEmulator, ffi, lib  # noqa: E402
from pokemon_env.emerald_utils import (  # noqa: E402
    ADDRESSES,
    BAG_ITEMS_COUNT,
    BAG_KEYITEMS_COUNT,
    BAG_TMHM_COUNT,
    Pokemon,
    Pokemon_format,
    SAVE_BLOCK_1_OFFSETS,
    parse_box_pokemon,
    read_experience_tables,
    read_species_info,
)

ROM_PATH = ROOT / "Emerald-GBAdvance" / "rom.gba"
SPLITS_DIR = ROOT / "Emerald-GBAdvance" / "splits"
REPORT_PATH = ROOT / "pokemon-emerald-rust" / "reports" / "parallel" / "checkpoints_report.json"

SUBSTRUCT_SELECTOR = [
    [0, 1, 2, 3], [0, 1, 3, 2], [0, 2, 1, 3], [0, 3, 1, 2],
    [0, 2, 3, 1], [0, 3, 2, 1], [1, 0, 2, 3], [1, 0, 3, 2],
    [2, 0, 1, 3], [3, 0, 1, 2], [2, 0, 3, 1], [3, 0, 2, 1],
    [1, 2, 0, 3], [1, 3, 0, 2], [2, 1, 0, 3], [3, 1, 0, 2],
    [2, 3, 0, 1], [3, 2, 0, 1], [1, 2, 3, 0], [1, 3, 2, 0],
    [2, 1, 3, 0], [3, 1, 2, 0], [2, 3, 1, 0], [3, 2, 1, 0],
]

# Emerald ASCII -> GBA Gen3 charmap encoding subset (uppercase + digits + terminator 0xFF).
GBA_CHAR = {
    " ": 0x00,
    "0": 0xA1, "1": 0xA2, "2": 0xA3, "3": 0xA4, "4": 0xA5,
    "5": 0xA6, "6": 0xA7, "7": 0xA8, "8": 0xA9, "9": 0xAA,
    "-": 0xAE, ".": 0xAD,
}
for _idx, _ch in enumerate("ABCDEFGHIJKLMNOPQRSTUVWXYZ"):
    GBA_CHAR[_ch] = 0xBB + _idx
for _idx, _ch in enumerate("abcdefghijklmnopqrstuvwxyz"):
    GBA_CHAR[_ch] = 0xD5 + _idx

# Verified pret/pokeemerald ROM Species IDs
SP_COMBUSKEN = 281
SP_BLAZIKEN = 282
SP_MARSHTOMP = 284
SP_SWAMPERT = 285
SP_MANECTRIC = 338
SP_GARDEVOIR = 394

# Verified Move IDs & base PP
MOVES = {
    "FLAMETHROWER": (53, 15),
    "BLAZE_KICK": (299, 10),
    "BRICK_BREAK": (280, 15),
    "SKY_UPPERCUT": (327, 15),
    "DOUBLE_KICK": (24, 30),
    "EMBER": (52, 25),
    "EARTHQUAKE": (89, 10),
    "SURF": (57, 15),
    "ICE_BEAM": (58, 10),
    "WATERFALL": (127, 15),
    "DIVE": (291, 10),
    "THUNDERBOLT": (85, 15),
    "SPARK": (209, 20),
    "BITE": (44, 25),
    "CRUNCH": (242, 15),
    "PSYCHIC": (94, 10),
    "CALM_MIND": (347, 20),
    "SHADOW_BALL": (247, 15),
    "AERIAL_ACE": (332, 20),
    "CUT": (15, 30),
    "ROCK_SMASH": (249, 15),
    "STRENGTH": (70, 15),
}

# Verified Flag IDs
BADGE_FLAGS = [0x867 + i for i in range(8)]
GYM_DEFEATED_FLAGS = [0x4F0 + i for i in range(8)]
FLAG_IS_CHAMPION = 0x87F
HM_FLAGS = {
    "HM01": 0x89,
    "HM02": 0x6E,
    "HM03": 0x7A,
    "HM04": 0x6A,
    "HM05": 0x6D,
    "HM06": 0x6B,
    "HM07": 0x138,
    "HM08": 0x7B,
}
FLAG_VISITED = {
    "MAUVILLE": 0x874,
    "LAVARIDGE": 0x872,
    "PETALBURG": 0x876,
    "FORTREE": 0x87A,
    "MOSSDEEP": 0x87C,
    "SOOTOPOLIS": 0x87D,
    "EVER_GRANDE": 0x87E,
}

# Verified Item IDs
ITEM_FULL_RESTORE = 19
ITEM_MAX_POTION = 20
ITEM_HYPER_POTION = 21
ITEM_SUPER_POTION = 22
ITEM_FULL_HEAL = 23
ITEM_REVIVE = 24
ITEM_MACH_BIKE = 259
ITEM_GO_GOGGLES = 279
ITEM_DEVON_SCOPE = 288
ITEM_HM01 = 339  # HM01..HM08 = 339..346


def frame_stats(rgb: np.ndarray) -> dict[str, float]:
    im = Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR)
    arr = np.asarray(im, dtype=np.float32) / 255.0
    luma = 0.299 * arr[:, :, 0] + 0.587 * arr[:, :, 1] + 0.114 * arr[:, :, 2]
    bot = arr[int(112 * 0.72) :, :, :]
    white_bot = float(np.mean((bot[:, :, 0] > 0.82) & (bot[:, :, 1] > 0.82) & (bot[:, :, 2] > 0.82)))
    return {
        "mean_luma": round(float(luma.mean()), 4),
        "dark_frac": round(float(np.mean(luma < 0.12)), 4),
        "bot_white_ratio": round(white_bot, 4),
    }


def write_u8(emu: EmeraldEmulator, address: int, val: int) -> None:
    region_id = address >> lib.BASE_OFFSET
    mem_core = emu.core.memory.u8._core
    size = ffi.new("size_t *")
    ptr = ffi.cast("uint8_t *", mem_core.getMemoryBlock(mem_core, region_id, size))
    mask = int(size[0]) - 1
    ptr[address & mask] = val & 0xFF
    emu._invalidate_mem_cache()


def write_bytes(emu: EmeraldEmulator, address: int, data: bytes) -> None:
    region_id = address >> lib.BASE_OFFSET
    mem_core = emu.core.memory.u8._core
    size = ffi.new("size_t *")
    ptr = ffi.cast("uint8_t *", mem_core.getMemoryBlock(mem_core, region_id, size))
    mask = int(size[0]) - 1
    for i, b in enumerate(data):
        ptr[(address + i) & mask] = b
    emu._invalidate_mem_cache()


def write_u16(emu: EmeraldEmulator, address: int, val: int) -> None:
    write_bytes(emu, address, int(val & 0xFFFF).to_bytes(2, "little", signed=False))


def write_i16(emu: EmeraldEmulator, address: int, val: int) -> None:
    write_bytes(emu, address, int(val).to_bytes(2, "little", signed=True))


def write_u32(emu: EmeraldEmulator, address: int, val: int) -> None:
    write_bytes(emu, address, int(val & 0xFFFFFFFF).to_bytes(4, "little", signed=False))


def encode_gba_name(name: str, length: int = 10) -> bytes:
    out = [GBA_CHAR.get(ch, 0x00) for ch in name[:length]]
    while len(out) < length:
        out.append(0xFF)
    return bytes(out[:length])


def set_flag(emu: EmeraldEmulator, sb1: int, flag_id: int, enabled: bool = True) -> None:
    addr = sb1 + SAVE_BLOCK_1_OFFSETS["flags"] + (flag_id >> 3)
    cur = emu.read_u8(addr)
    bit = 1 << (flag_id & 7)
    nxt = (cur | bit) if enabled else (cur & ~bit)
    write_u8(emu, addr, nxt)


def read_flag(emu: EmeraldEmulator, sb1: int, flag_id: int) -> bool:
    addr = sb1 + SAVE_BLOCK_1_OFFSETS["flags"] + (flag_id >> 3)
    return bool(emu.read_u8(addr) & (1 << (flag_id & 7)))


def set_var(emu: EmeraldEmulator, sb1: int, var_id: int, val: int) -> None:
    assert 0x4000 <= var_id <= 0x40FF, f"unexpected var_id 0x{var_id:X}"
    addr = sb1 + 0x139C + 2 * (var_id - 0x4000)
    write_u16(emu, addr, val)


def read_var(emu: EmeraldEmulator, sb1: int, var_id: int) -> int:
    assert 0x4000 <= var_id <= 0x40FF
    addr = sb1 + 0x139C + 2 * (var_id - 0x4000)
    return emu.read_u8(addr) | (emu.read_u8(addr + 1) << 8)


def write_pocket(emu: EmeraldEmulator, sb1: int, key16: int, field_name: str, max_slots: int, items: list[tuple[int, int]]) -> None:
    base = sb1 + SAVE_BLOCK_1_OFFSETS[field_name]
    for idx in range(max_slots):
        addr = base + idx * 4
        if idx < len(items):
            iid, qty = items[idx]
            write_u16(emu, addr, iid)
            write_u16(emu, addr + 2, qty ^ key16)
        else:
            write_u16(emu, addr, 0)
            write_u16(emu, addr + 2, 0 ^ key16)


def build_mon_bytes(
    template_100: bytes,
    sp_info: list[Any],
    exp_tbl: list[Any],
    slot_idx: int,
    species_id: int,
    name: str,
    level: int,
    move_names: list[str],
) -> bytes:
    """Construct a valid, properly checksummed & encrypted 100-byte Gen 3 Party Pokemon."""
    orig_pid, ot_id = struct.unpack("<II", template_100[0:8])
    language, flags = struct.unpack("<BB", template_100[18:20])
    ot_name = template_100[20:27]
    markings = template_100[27]

    # Decrypt original slot 0 substructs to preserve valid met info & IVs
    orig_key = orig_pid ^ ot_id
    orig_words = [w ^ orig_key for w in struct.unpack("<12I", template_100[32:80])]
    orig_perm = SUBSTRUCT_SELECTOR[orig_pid % 24]
    orig_s3 = orig_words[3 * orig_perm[3] : 3 * (orig_perm[3] + 1)]
    # Clear isEgg bit (bit 30 of word 1) and extract IVs (bits 0..29 of word 1)
    s3_words = (orig_s3[0], orig_s3[1] & ~(1 << 30), orig_s3[2])
    iv_pack = s3_words[1]
    ivs = [(iv_pack >> (5 * i)) & 0x1F for i in range(6)]

    new_pid = (orig_pid + slot_idx * 0x01010101) & 0xFFFFFFFF
    new_key = new_pid ^ ot_id
    perm = SUBSTRUCT_SELECTOR[new_pid % 24]

    si = sp_info[species_id]
    exp = int(exp_tbl[si.growthRate][level])

    # Substruct 0: species(H), heldItem(H), exp(I), ppBonuses(B), friendship(B), unknown(H)
    s0_bytes = struct.pack("<HHIBBH", species_id, 0, exp, 0, 180, 0)
    s0_words = struct.unpack("<3I", s0_bytes)

    # Substruct 1: moves[4](H), pp[4](B)
    padded_moves = (move_names + ["", "", "", ""])[:4]
    m_ids = [MOVES[m][0] if m else 0 for m in padded_moves]
    m_pps = [MOVES[m][1] if m else 0 for m in padded_moves]
    s1_bytes = struct.pack("<4H4B", *m_ids, *m_pps)
    s1_words = struct.unpack("<3I", s1_bytes)

    # Substruct 2: 6 EVs (64 each) + 6 Contest stats (0)
    s2_bytes = struct.pack("<12B", 64, 64, 64, 64, 64, 64, 0, 0, 0, 0, 0, 0)
    s2_words = struct.unpack("<3I", s2_bytes)

    dec_words = [0] * 12
    for sub_id, sub_w in enumerate((s0_words, s1_words, s2_words, s3_words)):
        pos = perm[sub_id]
        dec_words[3 * pos : 3 * (pos + 1)] = sub_w

    dec_bytes = struct.pack("<12I", *dec_words)
    checksum = sum(struct.unpack("<24H", dec_bytes)) & 0xFFFF
    enc_words = [w ^ new_key for w in dec_words]
    enc_bytes = struct.pack("<12I", *enc_words)

    nick = encode_gba_name(name.upper(), 10)
    box_bytes = struct.pack(
        "<II10sBB7sBHH48s",
        new_pid,
        ot_id,
        nick,
        language,
        flags | 0x02,  # hasSpecies=1, isBadEgg=0
        ot_name,
        markings,
        checksum,
        0,
        enc_bytes,
    )

    # Gen 3 stats formula (neutral nature, EV=64 -> EV//4=16)
    ev_bonus = 16
    max_hp = ((2 * si.baseHP + ivs[0] + ev_bonus) * level) // 100 + level + 10
    atk = ((2 * si.baseAttack + ivs[1] + ev_bonus) * level) // 100 + 5
    defn = ((2 * si.baseDefense + ivs[2] + ev_bonus) * level) // 100 + 5
    spd = ((2 * si.baseSpeed + ivs[3] + ev_bonus) * level) // 100 + 5
    spa = ((2 * si.baseSpAttack + ivs[4] + ev_bonus) * level) // 100 + 5
    spdf = ((2 * si.baseSpDefense + ivs[5] + ev_bonus) * level) // 100 + 5

    mon_bytes = box_bytes + struct.pack(
        "<IBBHHHHHHH",
        0,      # status
        level,
        0xFF,   # mail
        max_hp,
        max_hp,
        atk,
        defn,
        spd,
        spa,
        spdf,
    )
    assert len(mon_bytes) == 100
    # Sanity check against game parser
    parsed = parse_box_pokemon(box_bytes)
    assert parsed is not None and parsed["substructs"][0]["species"] == species_id
    return mon_bytes


def build_gym_door_anchor(emu: EmeraldEmulator) -> tuple[bytes, int]:
    """Load genuine stage_02_start.state, enter Rustboro Gym door, and find warp dest RAM addr."""
    emu.load_state(str(SPLITS_DIR / "stage_02_start.state"))
    emu.tick(10)
    emu.press_buttons(["up"], hold_frames=10, release_frames=90)
    for _ in range(5):
        loc = str(emu.memory_reader.read_location())
        rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
        if "GYM" in loc.upper() and frame_stats(rgb)["mean_luma"] >= 0.15:
            break
        emu.tick(20)
    loc = str(emu.memory_reader.read_location())
    assert "RUSTBORO" in loc.upper() and "GYM" in loc.upper(), f"Unexpected anchor loc={loc}"
    door_state = emu.save_state()
    assert door_state is not None

    # Locate warp destination struct transitioning from Rustboro Gym to Rustboro City (0x00, 0x03)
    base = 0x020322C0
    emu.load_state(state_bytes=door_state)
    before = bytes(emu.read_memory(base, 0x80))
    emu.core.add_keys(emu.KEY_MAP["down"])
    cands = []
    for f in range(50):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        cur = bytes(emu.read_memory(base, 0x80))
        if cur != before:
            for off in range(len(cur) - 2):
                if cur[off] == 0x00 and cur[off + 1] == 0x03 and (before[off], before[off + 1]) != (0x00, 0x03):
                    addr = base + off
                    if addr not in cands:
                        cands.append(addr)
            before = cur

    test_order = []
    for a in [0x020322DC, 0x020322EC, 0x020322E4] + cands:
        if a not in test_order:
            test_order.append(a)

    for cand in test_order:
        emu.load_state(state_bytes=door_state)
        emu.core.add_keys(emu.KEY_MAP["down"])
        for f in range(70):
            emu.core.run_frame()
            if f == 8:
                emu.core.clear_keys(emu.KEY_MAP["down"])
            if (emu.read_u8(cand), emu.read_u8(cand + 1)) == (0x00, 0x03):
                # Redirect test to DEWFORD_TOWN (0x00, 0x0B, warp 0)
                write_u8(emu, cand, 0x00)
                write_u8(emu, cand + 1, 0x0B)
                write_u8(emu, cand + 2, 0x00)
                write_i16(emu, cand + 4, -1)
                write_i16(emu, cand + 6, -1)
        emu.tick(90)
        if "DEWFORD" in str(emu.memory_reader.read_location()).upper():
            print(f"[ANCHOR] verified warp_dest_addr=0x{cand:08X}")
            return door_state, cand

    raise RuntimeError("Could not verify warp_dest_addr from Rustboro Gym door anchor")


STAGE_SPECS: list[dict[str, Any]] = [
    {
        "name": "stage_03",
        "out": SPLITS_DIR / "stage_03_start.state",
        "badges": 2,
        "bank": 0, "num": 2, "warp_id": 1, "heal_xy": (22, 6),  # Mauville City Pokemon Center door
        "expected_loc": "MAUVILLE CITY",
        "post_step": None,
        "money": 25000,
        "hms": ["HM01", "HM05", "HM06"],
        "key_items": [ITEM_MACH_BIKE],
        "extra_flags": [0xBE, 0x324, 0x325, FLAG_VISITED["MAUVILLE"]],  # Wally defeated/hidden
        "extra_vars": [(0x4059, 0)],
        "items": [(ITEM_HYPER_POTION, 8), (ITEM_SUPER_POTION, 10), (ITEM_FULL_HEAL, 5), (ITEM_REVIVE, 4)],
        "party": [
            (SP_COMBUSKEN, "COMBUSKEN", 29, ["FLAMETHROWER", "DOUBLE_KICK", "BRICK_BREAK", "AERIAL_ACE"]),
            (SP_MARSHTOMP, "MARSHTOMP", 28, ["SURF", "EARTHQUAKE", "ROCK_SMASH", "BITE"]),
        ],
    },
    {
        "name": "stage_04",
        "out": SPLITS_DIR / "stage_04_start.state",
        "badges": 3,
        "bank": 0, "num": 12, "warp_id": 3, "heal_xy": (9, 7),  # Lavaridge Town Pokemon Center door
        "expected_loc": "LAVARIDGE TOWN",
        "post_step": None,
        "money": 35000,
        "hms": ["HM01", "HM04", "HM05", "HM06"],
        "key_items": [ITEM_MACH_BIKE],
        "extra_flags": [0x3A1, 0x3A2, FLAG_VISITED["LAVARIDGE"]],  # Rival hidden in Lavaridge
        "extra_vars": [(0x4053, 0)],  # VAR_LAVARIDGE_TOWN_STATE = 0
        "items": [(ITEM_HYPER_POTION, 10), (ITEM_SUPER_POTION, 8), (ITEM_FULL_HEAL, 5), (ITEM_REVIVE, 5)],
        "party": [
            (SP_MARSHTOMP, "MARSHTOMP", 35, ["SURF", "EARTHQUAKE", "ICE_BEAM", "ROCK_SMASH"]),
            (SP_COMBUSKEN, "COMBUSKEN", 34, ["FLAMETHROWER", "BRICK_BREAK", "SKY_UPPERCUT", "AERIAL_ACE"]),
        ],
    },
    {
        "name": "stage_05",
        "out": SPLITS_DIR / "stage_05_start.state",
        "badges": 4,
        "bank": 0, "num": 0, "warp_id": 3, "heal_xy": (20, 17),  # Petalburg City Pokemon Center door
        "expected_loc": "PETALBURG CITY",
        "post_step": None,
        "money": 45000,
        "hms": ["HM01", "HM04", "HM05", "HM06"],
        "key_items": [ITEM_GO_GOGGLES, ITEM_MACH_BIKE],
        "extra_flags": [0xDD, FLAG_VISITED["PETALBURG"]],  # Go-Goggles received
        "extra_vars": [(0x4085, 6)],  # VAR_PETALBURG_GYM_STATE = 6 (4 badges unlocked)
        "items": [(ITEM_HYPER_POTION, 12), (ITEM_FULL_RESTORE, 4), (ITEM_FULL_HEAL, 6), (ITEM_REVIVE, 5)],
        "party": [
            (SP_BLAZIKEN, "BLAZIKEN", 40, ["BLAZE_KICK", "BRICK_BREAK", "SKY_UPPERCUT", "FLAMETHROWER"]),
            (SP_SWAMPERT, "SWAMPERT", 39, ["SURF", "EARTHQUAKE", "ICE_BEAM", "STRENGTH"]),
        ],
    },
    {
        "name": "stage_06",
        "out": SPLITS_DIR / "stage_06_start.state",
        "badges": 5,
        "bank": 0, "num": 4, "warp_id": 0, "heal_xy": (5, 7),  # Fortree City Pokemon Center door
        "expected_loc": "FORTREE CITY",
        "post_step": None,
        "money": 55000,
        "hms": ["HM01", "HM02", "HM03", "HM04", "HM05", "HM06"],
        "key_items": [ITEM_DEVON_SCOPE, ITEM_GO_GOGGLES, ITEM_MACH_BIKE],
        "extra_flags": [0x3C9, 0x127, 0x11D, FLAG_VISITED["FORTREE"]],  # Kecleon fled + Devon Scope
        "extra_vars": [],
        "items": [(ITEM_HYPER_POTION, 12), (ITEM_FULL_RESTORE, 6), (ITEM_FULL_HEAL, 6), (ITEM_REVIVE, 5)],
        "party": [
            (SP_MANECTRIC, "MANECTRIC", 45, ["THUNDERBOLT", "SPARK", "CRUNCH", "BITE"]),
            (SP_SWAMPERT, "SWAMPERT", 44, ["ICE_BEAM", "SURF", "EARTHQUAKE", "STRENGTH"]),
            (SP_BLAZIKEN, "BLAZIKEN", 44, ["FLAMETHROWER", "BRICK_BREAK", "SKY_UPPERCUT", "AERIAL_ACE"]),
        ],
    },
    {
        "name": "stage_07",
        "out": SPLITS_DIR / "stage_07_start.state",
        "badges": 6,
        "bank": 0, "num": 6, "warp_id": 2, "heal_xy": (28, 17),  # Mossdeep City Pokemon Center door
        "expected_loc": "MOSSDEEP CITY",
        "post_step": None,
        "money": 65000,
        "hms": ["HM01", "HM02", "HM03", "HM04", "HM05", "HM06"],
        "key_items": [ITEM_DEVON_SCOPE, ITEM_GO_GOGGLES, ITEM_MACH_BIKE],
        "extra_flags": [FLAG_VISITED["MOSSDEEP"]],
        "extra_vars": [],
        "items": [(ITEM_HYPER_POTION, 15), (ITEM_FULL_RESTORE, 8), (ITEM_FULL_HEAL, 8), (ITEM_REVIVE, 6)],
        # >=2 healthy mons mandatory for Tate & Liza 2v2 Double Battle
        "party": [
            (SP_SWAMPERT, "SWAMPERT", 51, ["SURF", "ICE_BEAM", "EARTHQUAKE", "CRUNCH"]),
            (SP_GARDEVOIR, "GARDEVOIR", 50, ["PSYCHIC", "THUNDERBOLT", "SHADOW_BALL", "CALM_MIND"]),
            (SP_BLAZIKEN, "BLAZIKEN", 49, ["FLAMETHROWER", "BRICK_BREAK", "SKY_UPPERCUT", "BLAZE_KICK"]),
        ],
    },
    {
        "name": "stage_08",
        "out": SPLITS_DIR / "stage_08_start.state",
        "badges": 7,
        "bank": 0, "num": 7, "warp_id": 2, "heal_xy": (43, 32),  # Sootopolis Gym Island door
        "expected_loc": "SOOTOPOLIS CITY",
        "post_step": None,
        "money": 75000,
        "hms": ["HM01", "HM02", "HM03", "HM04", "HM05", "HM06", "HM07", "HM08"],
        "key_items": [ITEM_DEVON_SCOPE, ITEM_GO_GOGGLES, ITEM_MACH_BIKE],
        # Unlock Sootopolis Gym door + calm weather / post-crisis city layout
        "extra_flags": [
            0x9E,   # FLAG_SOOTOPOLIS_ARCHIE_MAXIE_LEAVE (unlocks Gym door!)
            0x81,   # FLAG_KYOGRE_ESCAPED_SEAFLOOR_CAVERN
            0x137,  # FLAG_WALLACE_GOES_TO_SKY_PILLAR
            0x1C0,  # FLAG_DEFEATED_RAYQUAZA
            0x330,  # FLAG_HIDE_SOOTOPOLIS_CITY_WALLACE
            0x33A,  # FLAG_HIDE_SOOTOPOLIS_CITY_ARCHIE
            0x33B,  # FLAG_HIDE_SOOTOPOLIS_CITY_MAXIE
            0x3CD,  # FLAG_HIDE_SOOTOPOLIS_CITY_STEVEN
            0x3E4,  # FLAG_HIDE_SOOTOPOLIS_CITY_RAYQUAZA
            0x3E5,  # FLAG_HIDE_SOOTOPOLIS_CITY_KYOGRE
            0x3E6,  # FLAG_HIDE_SOOTOPOLIS_CITY_GROUDON
            FLAG_VISITED["SOOTOPOLIS"],
        ],
        "extra_vars": [(0x405E, 6), (0x40CA, 3)],  # VAR_SOOTOPOLIS_CITY_STATE=6, VAR_SKY_PILLAR_STATE=3
        "items": [(ITEM_HYPER_POTION, 15), (ITEM_FULL_RESTORE, 10), (ITEM_FULL_HEAL, 8), (ITEM_REVIVE, 6)],
        "party": [
            (SP_MANECTRIC, "MANECTRIC", 55, ["THUNDERBOLT", "CRUNCH", "SPARK", "BITE"]),
            (SP_GARDEVOIR, "GARDEVOIR", 54, ["PSYCHIC", "THUNDERBOLT", "SHADOW_BALL", "CALM_MIND"]),
            (SP_SWAMPERT, "SWAMPERT", 54, ["SURF", "EARTHQUAKE", "ICE_BEAM", "WATERFALL"]),
        ],
    },
    {
        "name": "stage_09",
        "out": SPLITS_DIR / "stage_09_start.state",
        "badges": 8,
        "bank": 16, "num": 10, "warp_id": 0, "heal_xy": (9, 7),  # Ever Grande Pokemon League 1F
        "expected_loc": "POKEMON LEAGUE",
        "post_steps": ["up", "up", "up"],  # walk safely into League 1F lobby off exit warp (9,11) -> y <= 9
        "money": 95000,
        "hms": ["HM01", "HM02", "HM03", "HM04", "HM05", "HM06", "HM07", "HM08"],
        "key_items": [ITEM_DEVON_SCOPE, ITEM_GO_GOGGLES, ITEM_MACH_BIKE],
        "extra_flags": [0x107, FLAG_VISITED["EVER_GRANDE"]],  # FLAG_ENTERED_ELITE_FOUR
        "extra_vars": [(0x409C, 0)],  # VAR_ELITE_4_STATE = 0
        "items": [(ITEM_FULL_RESTORE, 15), (ITEM_MAX_POTION, 10), (ITEM_HYPER_POTION, 15), (ITEM_REVIVE, 10), (ITEM_FULL_HEAL, 8)],
        "party": [
            (SP_BLAZIKEN, "BLAZIKEN", 66, ["FLAMETHROWER", "BRICK_BREAK", "SKY_UPPERCUT", "BLAZE_KICK"]),
            (SP_SWAMPERT, "SWAMPERT", 65, ["SURF", "EARTHQUAKE", "ICE_BEAM", "CRUNCH"]),
            (SP_MANECTRIC, "MANECTRIC", 64, ["THUNDERBOLT", "CRUNCH", "SPARK", "BITE"]),
            (SP_GARDEVOIR, "GARDEVOIR", 64, ["PSYCHIC", "THUNDERBOLT", "SHADOW_BALL", "CALM_MIND"]),
        ],
    },
]


def configure_and_save_stage(
    emu: EmeraldEmulator,
    door_state: bytes,
    warp_addr: int,
    slot0_template: bytes,
    sp_info: list[Any],
    exp_tbl: list[Any],
    spec: dict[str, Any],
) -> dict[str, Any]:
    emu.load_state(state_bytes=door_state)
    mr = emu.memory_reader
    sb1 = mr._read_u32(ADDRESSES["gSaveBlock1Ptr"])
    sb2 = mr._read_u32(ADDRESSES["gSaveBlock2Ptr"])
    enc_key = mr._read_u32(sb2 + 0xAC)
    key16 = enc_key & 0xFFFF

    # 1. Badges & Champion cleared
    for i in range(8):
        set_flag(emu, sb1, BADGE_FLAGS[i], i < spec["badges"])
        set_flag(emu, sb1, GYM_DEFEATED_FLAGS[i], i < spec["badges"])
    set_flag(emu, sb1, FLAG_IS_CHAMPION, False)

    # 2. HMs & Story Flags & Vars (set BEFORE warping so target map OnLoad/OnTransition observes them)
    for hm in spec["hms"]:
        set_flag(emu, sb1, HM_FLAGS[hm], True)
    for fl in spec["extra_flags"]:
        set_flag(emu, sb1, fl, True)
    for vid, vval in spec["extra_vars"]:
        set_var(emu, sb1, vid, vval)

    # 3. Money & Bag Pockets
    write_u32(emu, sb1 + SAVE_BLOCK_1_OFFSETS["money"], spec["money"] ^ enc_key)
    write_pocket(emu, sb1, key16, "bagPocket_Items", BAG_ITEMS_COUNT, spec["items"])
    write_pocket(emu, sb1, key16, "bagPocket_KeyItems", BAG_KEYITEMS_COUNT, [(iid, 1) for iid in spec["key_items"]])
    hm_slots = [(ITEM_HM01 + (int(hm[2:]) - 1), 1) for hm in spec["hms"]]
    write_pocket(emu, sb1, key16, "bagPocket_TMHM", BAG_TMHM_COUNT, hm_slots)

    # 4. Party (both EWRAM gPlayerParty and SaveBlock1 mirror)
    n_party = len(spec["party"])
    write_u8(emu, ADDRESSES["gPlayerPartyCount"], n_party)
    write_u8(emu, sb1 + SAVE_BLOCK_1_OFFSETS["playerPartyCount"], n_party)
    for i, (sp_id, nick, lv, mv_list) in enumerate(spec["party"]):
        mon_b = build_mon_bytes(slot0_template, sp_info, exp_tbl, i, sp_id, nick, lv, mv_list)
        write_bytes(emu, ADDRESSES["gPlayerParty"] + i * 100, mon_b)
        write_bytes(emu, sb1 + SAVE_BLOCK_1_OFFSETS["playerParty"] + i * 100, mon_b)

    # 5. Respawn / lastHealLocation -> stage hub
    hx, hy = spec["heal_xy"]
    heal_packed = struct.pack("<bbbxHH", spec["bank"], spec["num"], -1, hx, hy)
    write_bytes(emu, sb1 + SAVE_BLOCK_1_OFFSETS["lastHealLocation"], heal_packed)

    # 6. Trigger Rustboro Gym exit warp & redirect to target stage hub
    emu.core.add_keys(emu.KEY_MAP["down"])
    injected = False
    for f in range(85):
        emu.core.run_frame()
        if f == 8:
            emu.core.clear_keys(emu.KEY_MAP["down"])
        if (emu.read_u8(warp_addr), emu.read_u8(warp_addr + 1)) == (0x00, 0x03):
            write_u8(emu, warp_addr, spec["bank"])
            write_u8(emu, warp_addr + 1, spec["num"])
            write_u8(emu, warp_addr + 2, spec["warp_id"])
            write_i16(emu, warp_addr + 4, -1)
            write_i16(emu, warp_addr + 6, -1)
            injected = True
    assert injected, f"{spec['name']}: warp injection did not fire"

    # Wait until fade completes & overworld stabilizes
    for _ in range(10):
        emu.tick(20)
        rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
        if frame_stats(rgb)["mean_luma"] >= 0.15:
            break

    # Re-apply any stage vars that OnTransition might touch (defensive) + step off indoor exit mats
    sb1_after = mr._read_u32(ADDRESSES["gSaveBlock1Ptr"])
    for vid, vval in spec["extra_vars"]:
        set_var(emu, sb1_after, vid, vval)
    emu.tick(35)
    steps = spec.get("post_steps") or ([spec["post_step"]] if spec.get("post_step") else [])
    for btn in steps:
        emu.press_buttons([btn], hold_frames=10, release_frames=16)
    emu.tick(20)

    emu.save_state(str(spec["out"]))
    return {"stage": spec["name"], "saved": str(spec["out"])}


def verify_stage_checkpoint(emu: EmeraldEmulator, spec: dict[str, Any]) -> dict[str, Any]:
    emu.load_state(str(spec["out"]))
    emu.tick(25)
    mr = emu.memory_reader
    rgb = np.asarray(emu.get_screenshot().convert("RGB"), dtype=np.uint8)
    stats = frame_stats(rgb)
    st = emu.get_comprehensive_state()
    loc = str(st["player"]["location"])
    pos = st["player"]["position"]
    badges = st["game"]["badges"]
    is_champ = bool(st["game"].get("progress_context", {}).get("is_champion", False))
    in_battle = bool(st["game"].get("in_battle", False))
    game_state = str(st["game"].get("game_state", ""))
    party = st["player"]["party"]
    inv = mr.read_full_inventory()

    assert stats["mean_luma"] >= 0.15, f"{spec['name']}: dark screen luma={stats['mean_luma']}"
    assert spec["expected_loc"] in loc.upper(), f"{spec['name']}: unexpected loc={loc!r}"
    assert len(badges) == spec["badges"], f"{spec['name']}: badges={badges}"
    assert not is_champ, f"{spec['name']}: unexpectedly champion"
    assert game_state == "overworld" and not in_battle, f"{spec['name']}: game_state={game_state} battle={in_battle}"
    assert stats["bot_white_ratio"] < 0.45, f"{spec['name']}: active textbox suspected bot_white_ratio={stats['bot_white_ratio']}"
    assert len(party) == len(spec["party"]), f"{spec['name']}: party len={len(party)}"
    if spec["name"] in ("stage_07", "stage_08", "stage_09"):
        assert len(party) >= 2, f"{spec['name']}: 2v2/E4 needs >=2 mons"
    for p in party:
        assert not p.get("is_egg", False), f"{spec['name']}: Bad Egg detected in {p}"
        assert p["current_hp"] > 0 and p["current_hp"] == p["max_hp"], f"{spec['name']}: invalid HP {p}"
        assert any(m for m in p["moves"]), f"{spec['name']}: empty moves {p}"

    # Verify PokéCenter/Gym door & critical progression gates (in-memory only!)
    sb1 = mr._read_u32(ADDRESSES["gSaveBlock1Ptr"])
    probe_note = "ok"
    if spec["name"] in ("stage_03", "stage_04", "stage_05", "stage_06", "stage_07"):
        pos_before = mr.read_coordinates()
        moved_pos = pos_before
        for d in ("left", "right", "down"):
            emu.press_buttons([d], hold_frames=10, release_frames=14)
            moved_pos = mr.read_coordinates()
            if moved_pos != pos_before:
                break
        assert moved_pos != pos_before, f"{spec['name']}: player frozen at {pos_before}"
        probe_note = f"moved {pos_before}->{moved_pos}"
        if spec["name"] == "stage_05":
            pg_state = read_var(emu, sb1, 0x4085)
            assert pg_state == 6, f"stage_05 VAR_PETALBURG_GYM_STATE={pg_state} != 6"
            probe_note = f"VAR_PETALBURG_GYM_STATE={pg_state}; {probe_note}"
        elif spec["name"] == "stage_06":
            k_hide = read_flag(emu, sb1, 0x3C9)
            k_fled = read_flag(emu, sb1, 0x127)
            assert k_hide and k_fled, f"stage_06 kecleon flags={k_hide}/{k_fled}"
            probe_note = f"Kecleon cleared; {probe_note}"
    elif spec["name"] == "stage_08":
        # Standing on Sootopolis Gym door threshold (31,33): step up to verify Gym enters!
        emu.press_buttons(["up"], hold_frames=12, release_frames=90)
        gloc = str(mr.read_location())
        assert "GYM" in gloc.upper(), f"stage_08 Sootopolis Gym door blocked! loc={gloc!r}"
        probe_note = f"Gym door open -> {gloc}"
    elif spec["name"] == "stage_09":
        assert int(pos["y"]) <= 9, f"stage_09 too close to bottom exit warp: pos={pos}"
        # Walk up hallway from (9,8..9) toward (9,1) to verify E4 Door Guards are clear!
        for _ in range(14):
            emu.press_buttons(["up"], hold_frames=8, release_frames=10)
            cur_l = str(mr.read_location()).upper()
            if "HALL" in cur_l or "SIDNEY" in cur_l:
                break
        eloc = str(mr.read_location())
        assert "HALL" in eloc.upper() or "SIDNEY" in eloc.upper(), (
            f"stage_09 E4 hall blocked: loc={eloc!r} pos={mr.read_coordinates()}"
        )
        probe_note = f"E4 hall open -> loc={eloc}"

    return {
        "stage": spec["name"],
        "loc": loc,
        "pos": pos,
        "luma": stats["mean_luma"],
        "badges": badges,
        "party": [(p["species_name"], p["level"], p["current_hp"], p["moves"]) for p in party],
        "items_count": len(inv["items"]),
        "key_items": [x["name"] for x in inv["key_items"]],
        "hms": [x["name"] for x in inv["tms_hms"]],
        "probe": probe_note,
    }


def main() -> int:
    assert (SPLITS_DIR / "stage_02_start.state").exists(), "Missing genuine stage_02_start.state"
    emu = EmeraldEmulator(str(ROM_PATH), headless=True)
    emu.initialize()

    # Grab Slot 0 template + ROM tables from stage_02_start.state
    emu.load_state(str(SPLITS_DIR / "stage_02_start.state"))
    emu.tick(2)
    slot0_template = bytes(emu.memory_reader.read_memory(ADDRESSES["gPlayerParty"], 100))
    sp_info = read_species_info(emu.memory_reader)
    exp_tbl = read_experience_tables(emu.memory_reader)

    door_state, warp_addr = build_gym_door_anchor(emu)

    verified = []
    for spec in STAGE_SPECS:
        configure_and_save_stage(emu, door_state, warp_addr, slot0_template, sp_info, exp_tbl, spec)
        res = verify_stage_checkpoint(emu, spec)
        verified.append(res)
        print(
            f"[PASS] {res['stage']} loc={res['loc']} pos={res['pos']} bdg={len(res['badges'])} "
            f"luma={res['luma']:.3f} party={[(s,l) for s,l,_,_ in res['party']]} probe={res['probe']}",
            flush=True,
        )

    emu.stop()
    REPORT_PATH.parent.mkdir(parents=True, exist_ok=True)
    REPORT_PATH.write_text(json.dumps(verified, indent=2), encoding="utf-8")
    print(f"CHECKPOINT_GEN_PASS: {len(verified)}/7 verified -> {REPORT_PATH}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
