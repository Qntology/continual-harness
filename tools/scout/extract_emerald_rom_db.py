"""Extract complete ground-truth Pokemon Emerald (BPEE) databases from rom.gba + Porymap scripts.inc.

Outputs:
  - pokemon-emerald-rust/knowledge/01_pokedex_moves_items.json
  - pokemon-emerald-rust/knowledge/04_encounters_trainers_marts.json
"""
from __future__ import annotations

import json
import re
import struct
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ROM_PATH = ROOT / "rom.gba"
MAPS_DIR = ROOT / "pokemon_env" / "porymap" / "data" / "maps"
MAP_GROUPS_JSON = MAPS_DIR / "map_groups.json"
OUT_DIR = ROOT / "pokemon-emerald-rust" / "knowledge"

# Verified BPEE (US Pokemon Emerald) ROM offsets
OFF_TRAINER_CLASS_NAMES = 0x30FCD4  # 13 bytes each
OFF_TRAINERS = 0x310030             # 40 bytes each, 855 entries (0..854)
OFF_SPECIES_NAMES = 0x3185C8        # 11 bytes each, 412 entries
OFF_MOVE_NAMES = 0x31977C           # 13 bytes each, 355 entries
OFF_BATTLE_MOVES = 0x31C898         # 12 bytes each, 355 entries
OFF_SPECIES_INFO = 0x3203CC         # 28 bytes each, 412 entries
OFF_EVOLUTIONS = 0x32531C           # 40 bytes each (5 x 8B), 412 entries
OFF_LEARNSET_PTRS = 0x32937C        # 4 bytes each, 412 entries
OFF_WILD_HEADERS = 0x552D48         # 20 bytes each, terminated by 0xFF 0xFF
OFF_ITEMS = 0x5839A0                # 44 bytes each, 377 entries

NUM_SPECIES = 412
NUM_MOVES = 355
NUM_ITEMS = 377
NUM_TRAINERS = 855

TYPES = {
    0: "Normal", 1: "Fighting", 2: "Flying", 3: "Poison", 4: "Ground",
    5: "Rock", 6: "Bug", 7: "Ghost", 8: "Steel", 9: "Mystery",
    10: "Fire", 11: "Water", 12: "Grass", 13: "Electric", 14: "Psychic",
    15: "Ice", 16: "Dragon", 17: "Dark",
}
SPECIAL_TYPES = {"Fire", "Water", "Grass", "Electric", "Psychic", "Ice", "Dragon", "Dark"}

POCKETS = {
    0: "None", 1: "Items", 2: "Balls", 3: "TM_HM", 4: "Berries", 5: "KeyItems",
}

EVO_METHODS = {
    1: "FRIENDSHIP", 2: "FRIENDSHIP_DAY", 3: "FRIENDSHIP_NIGHT",
    4: "LEVEL", 5: "TRADE", 6: "TRADE_ITEM", 7: "ITEM",
    8: "LEVEL_ATK_GT_DEF", 9: "LEVEL_ATK_EQ_DEF", 10: "LEVEL_ATK_LT_DEF",
    11: "LEVEL_SILCOON", 12: "LEVEL_CASCOON", 13: "LEVEL_NINJASK",
    14: "LEVEL_SHEDINJA", 15: "BEAUTY",
}

# Gen 3 complete type effectiveness chart (attacking -> defending -> multiplier != 1.0)
GEN3_TYPE_CHART = {
    "Normal":   {"Rock": 0.5, "Ghost": 0.0, "Steel": 0.5},
    "Fighting": {"Normal": 2.0, "Flying": 0.5, "Poison": 0.5, "Rock": 2.0, "Bug": 0.5, "Ghost": 0.0, "Steel": 2.0, "Psychic": 0.5, "Ice": 2.0, "Dark": 2.0},
    "Flying":   {"Fighting": 2.0, "Rock": 0.5, "Bug": 2.0, "Steel": 0.5, "Grass": 2.0, "Electric": 0.5},
    "Poison":   {"Poison": 0.5, "Ground": 0.5, "Rock": 0.5, "Ghost": 0.5, "Steel": 0.0, "Grass": 2.0},
    "Ground":   {"Flying": 0.0, "Poison": 2.0, "Rock": 2.0, "Bug": 0.5, "Steel": 2.0, "Fire": 2.0, "Grass": 0.5, "Electric": 2.0},
    "Rock":     {"Fighting": 0.5, "Flying": 2.0, "Ground": 0.5, "Bug": 2.0, "Steel": 0.5, "Fire": 2.0, "Ice": 2.0},
    "Bug":      {"Fighting": 0.5, "Flying": 0.5, "Poison": 0.5, "Ghost": 0.5, "Steel": 0.5, "Fire": 0.5, "Grass": 2.0, "Psychic": 2.0, "Dark": 2.0},
    "Ghost":    {"Normal": 0.0, "Ghost": 2.0, "Steel": 0.5, "Psychic": 2.0, "Dark": 0.5},
    "Steel":    {"Rock": 2.0, "Steel": 0.5, "Fire": 0.5, "Water": 0.5, "Electric": 0.5, "Ice": 2.0},
    "Fire":     {"Rock": 0.5, "Bug": 2.0, "Steel": 2.0, "Fire": 0.5, "Water": 0.5, "Grass": 2.0, "Ice": 2.0, "Dragon": 0.5},
    "Water":    {"Ground": 2.0, "Rock": 2.0, "Fire": 2.0, "Water": 0.5, "Grass": 0.5, "Dragon": 0.5},
    "Grass":    {"Flying": 0.5, "Poison": 0.5, "Ground": 2.0, "Rock": 2.0, "Bug": 0.5, "Steel": 0.5, "Fire": 0.5, "Water": 2.0, "Grass": 0.5, "Dragon": 0.5},
    "Electric": {"Flying": 2.0, "Ground": 0.0, "Water": 2.0, "Grass": 0.5, "Electric": 0.5, "Dragon": 0.5},
    "Psychic":  {"Fighting": 2.0, "Poison": 2.0, "Steel": 0.5, "Psychic": 0.5, "Dark": 0.0},
    "Ice":      {"Flying": 2.0, "Ground": 2.0, "Steel": 0.5, "Fire": 0.5, "Water": 0.5, "Grass": 2.0, "Ice": 0.5, "Dragon": 2.0},
    "Dragon":   {"Steel": 0.5, "Dragon": 2.0},
    "Dark":     {"Fighting": 0.5, "Ghost": 2.0, "Steel": 0.5, "Psychic": 2.0, "Dark": 0.5},
}

HM_BADGE_UNLOCKS = [
    {"hm": "HM01", "move": "CUT", "field_use": "Cuttable trees blocking paths", "badge_num": 1, "badge": "STONE_BADGE", "gym": "RustboroCity_Gym", "obtained_at": "RustboroCity_CuttersHouse"},
    {"hm": "HM05", "move": "FLASH", "field_use": "Illuminate dark caves (requires_flash=true)", "badge_num": 2, "badge": "KNUCKLE_BADGE", "gym": "DewfordTown_Gym", "obtained_at": "GraniteCave_1F"},
    {"hm": "HM06", "move": "ROCK SMASH", "field_use": "Breakable rocks blocking tunnels/routes", "badge_num": 3, "badge": "DYNAMO_BADGE", "gym": "MauvilleCity_Gym", "obtained_at": "MauvilleCity_House1"},
    {"hm": "HM04", "move": "STRENGTH", "field_use": "Pushable boulders in caves/dungeons", "badge_num": 4, "badge": "HEAT_BADGE", "gym": "LavaridgeTown_Gym_1F", "obtained_at": "RusturfTunnel"},
    {"hm": "HM03", "move": "SURF", "field_use": "Cross water bodies (required for East Hoenn)", "badge_num": 5, "badge": "BALANCE_BADGE", "gym": "PetalburgCity_Gym", "obtained_at": "PetalburgCity_WallysHouse"},
    {"hm": "HM02", "move": "FLY", "field_use": "Fast travel to visited outdoor towns/cities", "badge_num": 6, "badge": "FEATHER_BADGE", "gym": "FortreeCity_Gym", "obtained_at": "Route119 (Rival)"},
    {"hm": "HM08", "move": "DIVE", "field_use": "Dive into deep dark water to reach Underwater maps", "badge_num": 7, "badge": "MIND_BADGE", "gym": "MossdeepCity_Gym", "obtained_at": "MossdeepCity_StevensHouse"},
    {"hm": "HM07", "move": "WATERFALL", "field_use": "Climb waterfalls (Ever Grande City / Victory Road)", "badge_num": 8, "badge": "RAIN_BADGE", "gym": "SootopolisCity_Gym_1F", "obtained_at": "CaveOfOrigin_B1F (Wallace)"},
]

MOVE_TARGETS = {
    0: "SELECTED", 1: "DEPENDS", 2: "USER_OR_SELECTED", 4: "RANDOM",
    8: "BOTH_FOES", 16: "USER", 32: "FOES_AND_ALLY", 64: "OPPONENTS_FIELD",
}


def dec_gba(b: bytes) -> str:
    tbl = {
        0x00: " ", 0x1B: "e", 0x53: "PK", 0x54: "MN",
        0xA1: "0", 0xA2: "1", 0xA3: "2", 0xA4: "3", 0xA5: "4",
        0xA6: "5", 0xA7: "6", 0xA8: "7", 0xA9: "8", 0xAA: "9",
        0xAB: "!", 0xAC: "?", 0xAD: ".", 0xAE: "-", 0xB0: "...",
        0xB1: '"', 0xB2: '"', 0xB3: "'", 0xB4: "'", 0xB5: "M", 0xB6: "F",
        0xB8: ",", 0xBA: "/", 0xF0: ":",
    }
    for i in range(26):
        tbl[0xBB + i] = chr(ord("A") + i)
    for i in range(26):
        tbl[0xD5 + i] = chr(ord("a") + i)
    out = []
    for x in b:
        if x == 0xFF:
            break
        out.append(tbl.get(x, ""))
    return "".join(out).strip()


def ptr_to_off(ptr: int) -> int | None:
    if 0x08000000 <= ptr < 0x09000000:
        return ptr - 0x08000000
    return None


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    rom = ROM_PATH.read_bytes()

    # 1. Moves
    moves = {}
    move_names = {}
    for mid in range(NUM_MOVES):
        name = dec_gba(rom[OFF_MOVE_NAMES + mid * 13 : OFF_MOVE_NAMES + (mid + 1) * 13])
        eff, pwr, mtype, acc, pp, sec, target, prio, flags = struct.unpack_from("<BBBBBBBbb", rom, OFF_BATTLE_MOVES + mid * 12)
        tname = TYPES.get(mtype, "Normal")
        cat = "Status" if pwr == 0 else ("Special" if tname in SPECIAL_TYPES else "Physical")
        move_names[mid] = name
        if mid > 0 and name:
            moves[mid] = {
                "id": mid, "name": name, "power": pwr, "type": tname, "category": cat,
                "accuracy": acc, "pp": pp, "priority": prio, "effect_id": eff,
                "target": MOVE_TARGETS.get(target, str(target)), "flags": flags & 0xFF,
            }

    # 2. Items
    items = {}
    item_names = {}
    for iid in range(NUM_ITEMS):
        base = OFF_ITEMS + iid * 44
        name = dec_gba(rom[base : base + 14])
        item_id, price, hold_eff, hold_param = struct.unpack_from("<HHBB", rom, base + 14)
        importance, unk19, pocket, itype = struct.unpack_from("<BBBB", rom, base + 24)
        battle_usage = struct.unpack_from("<I", rom, base + 32)[0]
        sec_id = struct.unpack_from("<I", rom, base + 40)[0]
        item_names[iid] = name
        if iid > 0 and name and not name.startswith("?"):
            items[iid] = {
                "id": iid, "name": name, "price": price,
                "pocket": POCKETS.get(pocket, str(pocket)),
                "item_type": itype, "battle_usage": battle_usage,
                "hold_effect": hold_eff, "hold_param": hold_param,
            }

    # 3. Species (Pokédex + Base Stats + Evolutions + Level-Up Learnsets)
    species_names = {}
    for sid in range(NUM_SPECIES):
        species_names[sid] = dec_gba(rom[OFF_SPECIES_NAMES + sid * 11 : OFF_SPECIES_NAMES + (sid + 1) * 11])

    species = {}
    learnsets_raw = {}
    for sid in range(1, NUM_SPECIES):
        name = species_names[sid]
        if not name or name.startswith("?"):
            continue
        base = OFF_SPECIES_INFO + sid * 28
        hp, atk, df, spd, spa, spdef, t1, t2, catch, exp_y = struct.unpack_from("<BBBBBBBBBB", rom, base)
        tlist = [TYPES.get(t1, "Normal")]
        if t2 != t1:
            tlist.append(TYPES.get(t2, "Normal"))

        # Evolutions
        evos = []
        ebase = OFF_EVOLUTIONS + sid * 40
        for e in range(5):
            meth, param, tgt, _ = struct.unpack_from("<HHHH", rom, ebase + e * 8)
            if meth != 0 and tgt != 0:
                evos.append({
                    "method": EVO_METHODS.get(meth, str(meth)),
                    "param": param if meth != 7 else item_names.get(param, str(param)),
                    "target_id": tgt,
                    "target": species_names.get(tgt, f"Species_{tgt}"),
                })

        # Learnset
        lptr = struct.unpack_from("<I", rom, OFF_LEARNSET_PTRS + sid * 4)[0]
        loff = ptr_to_off(lptr)
        lset = []
        if loff is not None:
            for k in range(40):
                val = struct.unpack_from("<H", rom, loff + k * 2)[0]
                if val == 0xFFFF:
                    break
                lv = val >> 9
                mid = val & 0x1FF
                lset.append([lv, move_names.get(mid, f"Move_{mid}")])
        learnsets_raw[sid] = lset

        species[sid] = {
            "id": sid, "name": name, "types": tlist,
            "base_stats": {"hp": hp, "atk": atk, "def": df, "spd": spd, "spa": spa, "spdef": spdef, "bst": hp + atk + df + spd + spa + spdef},
            "catch_rate": catch, "exp_yield": exp_y,
            "evolutions": evos, "level_up_moves": lset,
        }

    def default_moves_for(sid: int, level: int) -> list[str]:
        learned = [m for lv, m in learnsets_raw.get(sid, []) if lv <= level]
        return learned[-4:] if learned else []

    # Save 01_pokedex_moves_items.json
    p_01 = OUT_DIR / "01_pokedex_moves_items.json"
    p_01.write_text(json.dumps({
        "ruleset": "GEN3_EMERALD_BPEE",
        "special_types_gen3": sorted(SPECIAL_TYPES),
        "physical_types_gen3": sorted(set(TYPES.values()) - SPECIAL_TYPES - {"Mystery"}),
        "type_chart": GEN3_TYPE_CHART,
        "hm_badge_unlocks": HM_BADGE_UNLOCKS,
        "counts": {"species": len(species), "moves": len(moves), "items": len(items)},
        "species": list(species.values()),
        "moves": list(moves.values()),
        "items": list(items.values()),
    }, indent=2), encoding="utf-8")

    # 4. Map Group -> Map Name mapping
    mg_data = json.loads(MAP_GROUPS_JSON.read_text(encoding="utf-8"))
    group_order = mg_data["group_order"]
    gid_to_map = {}
    for g_idx, g_name in enumerate(group_order):
        for m_idx, m_name in enumerate(mg_data.get(g_name, [])):
            gid_to_map[(g_idx, m_idx)] = m_name

    # 5. Wild Encounters
    LAND_RATES = [20, 20, 10, 10, 10, 10, 5, 5, 4, 4, 1, 1]
    WATER_RATES = [60, 30, 5, 4, 1]
    FISH_RATES = [70, 30, 60, 20, 20, 40, 40, 15, 4, 1]

    def parse_wild_table(ptr: int, rates: list[int]):
        off = ptr_to_off(ptr)
        if off is None:
            return None
        enc_rate = rom[off]
        arr_off = ptr_to_off(struct.unpack_from("<I", rom, off + 4)[0])
        if arr_off is None:
            return None
        slots = []
        for idx, pct in enumerate(rates):
            min_lv, max_lv, sp = struct.unpack_from("<BBH", rom, arr_off + idx * 4)
            sp_info = species.get(sp, {})
            slots.append({
                "rate_pct": pct, "species": sp_info.get("name", species_names.get(sp, f"Sp_{sp}")),
                "types": sp_info.get("types", []), "min_lv": min_lv, "max_lv": max_lv,
            })
        return {"encounter_rate": enc_rate, "slots": slots}

    wild_encounters = {}
    off = OFF_WILD_HEADERS
    for _ in range(300):
        mg, mn, _ = struct.unpack_from("<BBH", rom, off)
        if mg == 0xFF and mn == 0xFF:
            break
        p_land, p_water, p_rock, p_fish = struct.unpack_from("<IIII", rom, off + 4)
        off += 20
        mname = gid_to_map.get((mg, mn), f"Map_{mg:02d}_{mn:02d}")
        entry = {"map": mname, "map_group": mg, "map_num": mn}
        for key, ptr, rates in [
            ("land", p_land, LAND_RATES),
            ("water", p_water, WATER_RATES),
            ("rock_smash", p_rock, WATER_RATES),
            ("fishing", p_fish, FISH_RATES),
        ]:
            if ptr:
                tbl = parse_wild_table(ptr, rates)
                if tbl:
                    entry[key] = tbl
        # Summarize min/max wild levels for land/water
        all_lvs = []
        for k in ("land", "water"):
            if k in entry:
                for s in entry[k]["slots"]:
                    all_lvs.extend([s["min_lv"], s["max_lv"]])
        if all_lvs:
            entry["level_range"] = [min(all_lvs), max(all_lvs)]
        wild_encounters[mname] = entry

    # 6. Trainers from ROM
    tclass_names = {}
    for cid in range(66):
        tclass_names[cid] = dec_gba(rom[OFF_TRAINER_CLASS_NAMES + cid * 13 : OFF_TRAINER_CLASS_NAMES + (cid + 1) * 13])

    trainers = []
    for tid in range(1, NUM_TRAINERS):
        base = OFF_TRAINERS + tid * 40
        pflags, tclass, emus, pic = rom[base : base + 4]
        tname = dec_gba(rom[base + 4 : base + 16])
        t_items = [item_names.get(x, "") for x in struct.unpack_from("<HHHH", rom, base + 16) if x != 0]
        dbl = bool(rom[base + 24])
        ai_flags = struct.unpack_from("<I", rom, base + 28)[0]
        psize = rom[base + 32]
        poff = ptr_to_off(struct.unpack_from("<I", rom, base + 36)[0])
        if not tname or poff is None or psize == 0 or psize > 6:
            continue
        party = []
        stride = {0: 8, 1: 16, 2: 8, 3: 16}.get(pflags, 8)
        for i in range(psize):
            mb = poff + i * stride
            if pflags == 0:  # NoItemDefaultMoves: iv(u16), lvl(u16), species(u16), pad(u16)
                iv, lv, sp, _ = struct.unpack_from("<HHHH", rom, mb)
                hi, mvs = 0, default_moves_for(sp, lv)
            elif pflags == 1:  # NoItemCustomMoves: iv, lvl, sp, moves[4], pad
                iv, lv, sp, m1, m2, m3, m4, _ = struct.unpack_from("<HHHHHHHH", rom, mb)
                hi = 0
                mvs = [move_names.get(m, "") for m in (m1, m2, m3, m4) if m != 0]
            elif pflags == 2:  # ItemDefaultMoves: iv, lvl, sp, heldItem
                iv, lv, sp, hi = struct.unpack_from("<HHHH", rom, mb)
                mvs = default_moves_for(sp, lv)
            else:  # ItemCustomMoves: iv, lvl, sp, heldItem, moves[4]
                iv, lv, sp, hi, m1, m2, m3, m4 = struct.unpack_from("<HHHHHHHH", rom, mb)
                mvs = [move_names.get(m, "") for m in (m1, m2, m3, m4) if m != 0]
            sp_info = species.get(sp, {})
            party.append({
                "species": sp_info.get("name", species_names.get(sp, f"Sp_{sp}")),
                "types": sp_info.get("types", []),
                "level": lv,
                "held_item": item_names.get(hi, "") if hi else "",
                "moves": mvs,
            })
        max_lv = max((m["level"] for m in party), default=0)
        trainers.append({
            "id": tid, "name": tname, "class": tclass_names.get(tclass, str(tclass)),
            "double_battle": dbl, "items": t_items, "ai_flags": ai_flags,
            "max_level": max_lv, "party": party,
        })

    # 7. Parse scripts.inc across all 518 maps for:
    #    - pokemart item inventories
    #    - trainerbattle_* symbol names per map
    #    - giveitem / finditem / giveitem_std per map
    marts = {}
    map_trainer_symbols = defaultdict(list)
    map_script_items = defaultdict(list)
    re_mart_call = re.compile(r"\bpokemart\s+(\w+)")
    re_trainer_call = re.compile(r"\btrainerbattle_\w+\s+(TRAINER_\w+)")
    re_item_call = re.compile(r"\b(?:giveitem|finditem|additem)\s+(ITEM_\w+)")
    re_2byte = re.compile(r"\.2byte\s+(ITEM_\w+)")

    item_const_to_price = {}
    for it in items.values():
        key = "ITEM_" + re.sub(r"[^A-Z0-9]+", "_", it["name"].upper()).strip("_")
        item_const_to_price[key] = it["price"]
    item_const_to_price.setdefault("ITEM_POKE_BALL", 200)

    for spath in sorted(MAPS_DIR.glob("*/scripts.inc")):
        mname = spath.parent.name
        txt = spath.read_text(encoding="utf-8", errors="ignore")
        # Trainers
        ts = sorted(set(re_trainer_call.findall(txt)))
        if ts:
            map_trainer_symbols[mname] = ts
        # Scripted items
        its = sorted(set(re_item_call.findall(txt)))
        if its:
            map_script_items[mname] = its
        # Poke Marts
        mart_labels = re_mart_call.findall(txt)
        if mart_labels:
            lines = txt.splitlines()
            for lbl in sorted(set(mart_labels)):
                # Find label definition `lbl:`
                inv = []
                in_lbl = False
                for line in lines:
                    s = line.strip()
                    if s.startswith(f"{lbl}:"):
                        in_lbl = True
                        continue
                    if in_lbl:
                        if s.startswith(".2byte ITEM_NONE") or (s.endswith(":") and not s.startswith(".")):
                            break
                        m2 = re_2byte.search(s)
                        if m2:
                            ic = m2.group(1)
                            inv.append({"item": ic, "price": item_const_to_price.get(ic, 0)})
                if inv:
                    marts[f"{mname}::{lbl}"] = {"map": mname, "label": lbl, "inventory": inv}

    # 8. Curated Boss Roster (Gyms 1-8, Elite Four, Champion, Major Rivals/Admins/Leaders)
    boss_classes = {"LEADER", "ELITE FOUR", "CHAMPION", "MAGMA LEADER", "AQUA LEADER", "MAGMA ADMIN", "AQUA ADMIN", "PKMN TRAINER"}
    boss_roster = [
        t for t in trainers
        if t["class"] in boss_classes or t["name"] in {"ROXANNE", "BRAWLY", "WATTSON", "FLANNERY", "NORMAN", "WINONA", "TATE&LIZA", "JUAN", "SIDNEY", "PHOEBE", "GLACIA", "DRAKE", "WALLACE", "STEVEN", "MAXIE", "ARCHIE", "WALLY", "MAY", "BRENDAN"}
    ]

    p_04 = OUT_DIR / "04_encounters_trainers_marts.json"
    p_04.write_text(json.dumps({
        "counts": {
            "wild_encounter_maps": len(wild_encounters),
            "rom_trainers": len(trainers),
            "boss_trainers": len(boss_roster),
            "maps_with_trainer_scripts": len(map_trainer_symbols),
            "marts": len(marts),
            "maps_with_script_items": len(map_script_items),
        },
        "boss_roster": boss_roster,
        "marts": marts,
        "wild_encounters": wild_encounters,
        "map_trainer_symbols": dict(map_trainer_symbols),
        "map_script_items": dict(map_script_items),
        "all_trainers": trainers,
    }, indent=2), encoding="utf-8")

    print(f"Wrote {p_01.name}: species={len(species)}, moves={len(moves)}, items={len(items)}")
    print(f"Wrote {p_04.name}: wild_maps={len(wild_encounters)}, trainers={len(trainers)}, bosses={len(boss_roster)}, marts={len(marts)}, item_maps={len(map_script_items)}")
    # Print Gym Leaders + E4 + Champion sanity check
    for t in trainers:
        if t["class"] in ("LEADER", "ELITE FOUR", "CHAMPION") and t["id"] < 400:
            pstr = ", ".join(f"{m['species']}(Lv{m['level']})" for m in t["party"])
            print(f"  [{t['id']:3d}] {t['class']:10s} {t['name']:10s} dbl={int(t['double_battle'])} items={t['items']} | {pstr}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
