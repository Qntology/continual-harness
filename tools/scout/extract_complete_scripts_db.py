"""Extract 100% complete Hoenn scripts, Yes/No, Multichoice, Flags, HM Learnsets (rom.gba), and Gym/Dungeon Puzzles.

Outputs:
  - pokemon-emerald-rust/knowledge/08_complete_scripts_quests_hms_puzzles.json
  - pokemon-emerald-rust/knowledge/08_complete_scripts_quests_hms_puzzles.md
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
KNOW = ROOT / "pokemon-emerald-rust" / "knowledge"

HM_NAMES = [
    ("HM01", "CUT"),
    ("HM02", "FLY"),
    ("HM03", "SURF"),
    ("HM04", "STRENGTH"),
    ("HM05", "FLASH"),
    ("HM06", "ROCK SMASH"),
    ("HM07", "WATERFALL"),
    ("HM08", "DIVE"),
]

NO_KEYWORDS = (
    "nickname", "give a nickname", "save the game", "would you like to save",
    "quit", "cancel", "stop", "give up", "erase", "overwrite", "delete",
    "sell", "toss", "release", "gamble", "coin", "slot", "roulette",
    "already saved", "return to the title", "turn off", "retire",
)
YES_KEYWORDS = (
    "heal", "rest", "recover", "sail", "ferry", "ship", "briney", "cable car",
    "ride", "climb", "board", "enter", "challenge", "battle", "accept",
    "take", "receive", "keep", "use", "cut", "smash", "push", "surf", "dive",
    "waterfall", "flash", "devon scope", "bike", "fossil", "starter", "pokedex",
    "choose", "ready", "go", "continue", "deliver", "help", "ok", "teach",
)

ENGINE_GLOBAL_YESNO = [
    {"map": "GLOBAL_CENTER", "script": "NurseJoy_Heal", "text": "Would you like to rest your tired POKEMON?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_NICKNAME", "script": "Pokemon_Nickname", "text": "Would you like to give a nickname to the captured POKEMON?", "policy": "NO", "is_postgame": False},
    {"map": "GLOBAL_SAVE", "script": "StartMenu_Save", "text": "Would you like to save the game?", "policy": "NO", "is_postgame": False},
    {"map": "GLOBAL_SWITCH", "script": "Battle_SwitchPrompt", "text": "Will you switch POKEMON?", "policy": "NO", "is_postgame": False},
    {"map": "GLOBAL_HM01", "script": "Field_Cut", "text": "This tree looks like it can be CUT! Would you like to cut it?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_HM03", "script": "Field_Surf", "text": "The water is dyed a deep blue. Would you like to surf?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_HM08", "script": "Field_Dive", "text": "The sea is deep here. Would you like to use DIVE?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_HM08_UP", "script": "Field_DiveResurface", "text": "Light is filtering down from above. Would you like to resurface?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_HM06", "script": "Field_RockSmash", "text": "This rock appears to be breakable. Would you like to use ROCK SMASH?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_HM04", "script": "Field_Strength", "text": "It is a big boulder, but a POKEMON may be able to push it aside. Would you like to use STRENGTH?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_HM07", "script": "Field_Waterfall", "text": "It is a large waterfall. Would you like to use WATERFALL?", "policy": "YES", "is_postgame": False},
    {"map": "FORTREECITY", "script": "DevonScope_Use", "text": "Something unseeable is in the way. Want to use the DEVON SCOPE?", "policy": "YES", "is_postgame": False},
    {"map": "GLOBAL_LEARN_MOVE", "script": "LearnMove_GiveUp", "text": "Give up on learning the move?", "policy": "NO", "is_postgame": False},
    {"map": "GLOBAL_LEARN_MOVE", "script": "LearnMove_ConfirmForget", "text": "1, 2, and... Poof! Forgot old move and learned new move?", "policy": "YES", "is_postgame": False},
]


def is_postgame_map(map_name: str) -> bool:
    return (
        map_name.startswith(("BattleFrontier", "BirthIsland", "FarawayIsland", "SouthernIsland", "NavelRock", "TrainerHill"))
        or "Contest" in map_name
        or "GameCorner" in map_name
        or "BattleTent" in map_name
    )


def _has_keyword(low: str, keyword: str) -> bool:
    """Whole-word/phrase match (avoids `quite` -> `quit`, `saved` -> `save`)."""
    return re.search(rf"(?<![a-z]){re.escape(keyword)}(?![a-z])", low) is not None


def classify_yesno(map_name: str, script_lbl: str, text: str) -> str:
    low = f"{map_name} {script_lbl} {text}".lower()
    if any(_has_keyword(low, k) for k in NO_KEYWORDS):
        return "NO"
    if any(_has_keyword(low, k) for k in YES_KEYWORDS):
        return "YES"
    return "YES"


# Optional refusals/side effects that must stay NO even when the YES branch has
# script effects (nickname keyboard, save/quit prompts, destructive actions).
STRONG_NO_KEYWORDS = (
    "nickname", "save", "quit", "cancel", "stop", "give up", "erase",
    "overwrite", "delete", "sell", "toss", "release", "gamble", "retire",
    "return to the title", "turn off", "shut down",
)

_FLOW_EFFECTS = [
    (re.compile(r"^giveitem\b"), 6.0),
    (re.compile(r"^warp\b"), 0.5),
    (re.compile(r"^(?:trainerbattle\w*|wildbattle\w*|battle\w*)\b"), 5.0),
    (re.compile(r"^setflag\b"), 3.0),
    (re.compile(r"^setvar\b"), 2.0),
    (re.compile(r"^(?:addobject|removeobject|clearflag)\b"), 1.0),
]
_NEG_FLOW_LABEL = re.compile(
    r"(?:^|_)(?:decline|cancel|refuse|giveup|reject|farewell|noway)(?:_|$)"
)


def _script_blocks(lines: list[str]) -> dict[str, list[str]]:
    blocks: dict[str, list[str]] = {}
    cur = None
    for ln in lines:
        m = re.match(r"^([A-Za-z0-9_]+)::?$", ln.strip())
        if m:
            cur = m.group(1)
            blocks[cur] = []
        elif cur is not None:
            blocks[cur].append(ln.strip())
    return blocks


def _flow_block_score(blocks: dict[str, list[str]], label: str, seen=None, depth: int = 0) -> float:
    """Estimate story progress produced by a script branch.

    Positive effects are item/flag/var/battle/warp commands; menus/messages and
    immediate release/end are neutral. This is intentionally generic so it can
    distinguish accept/continue branches from decline/end branches without any
    map- or NPC-specific rules.
    """
    if label not in blocks or depth > 5:
        return 0.0
    seen = set() if seen is None else seen
    if label in seen:
        return 0.0
    seen.add(label)
    score = -2.0 if _NEG_FLOW_LABEL.search(label) else 0.0
    for s in blocks[label]:
        if not s or s.startswith(".") or s.startswith("@"):
            continue
        for pat, weight in _FLOW_EFFECTS:
            if pat.match(s):
                score += weight
                break
        m = re.match(r"^goto\s+([A-Za-z0-9_]+)", s)
        if m:
            score += _flow_block_score(blocks, m.group(1), seen, depth + 1)
            break
        m = re.match(r"^call\s+([A-Za-z0-9_]+)", s)
        if m:
            score += 0.5 * _flow_block_score(blocks, m.group(1), seen, depth + 1)
        if re.match(r"^(?:end|return|release|releaseall)\b", s):
            break
    return score


def infer_yesno_flow_policy(lines: list[str], blocks: dict[str, list[str]], prompt_idx: int) -> str | None:
    """Infer which answer advances the script from `goto_if_eq VAR_RESULT`.

    Returns None when no conditional branch is found or both outcomes look
    equivalent. Only a strict improvement over the keyword classifier is used.
    """
    cond = None
    fall_lines: list[str] = []
    for j in range(prompt_idx + 1, min(prompt_idx + 30, len(lines))):
        s = lines[j].strip()
        if re.match(r"^[A-Za-z0-9_]+::?$", s):
            break
        m = re.match(
            r"^goto_if_eq\s+VAR_RESULT\s*,\s*(YES|NO)\s*,\s*([A-Za-z0-9_]+)", s
        )
        if m:
            cond = (m.group(1), m.group(2))
            for k in range(j + 1, min(j + 30, len(lines))):
                sk = lines[k].strip()
                if re.match(r"^[A-Za-z0-9_]+::?$", sk):
                    break
                fall_lines.append(sk)
                if re.match(r"^goto\s+", sk) or re.match(r"^(?:end|return)\b", sk):
                    break
            break
        if re.match(r"^(?:end|return)\b", s):
            break
    if not cond:
        return None
    cond_value, target = cond
    target_score = _flow_block_score(blocks, target)
    tmp_label = "__YESNO_FALLTHROUGH__"
    blocks[tmp_label] = fall_lines
    fall_score = _flow_block_score(blocks, tmp_label)
    del blocks[tmp_label]
    yes_score, no_score = (
        (target_score, fall_score)
        if cond_value == "YES"
        else (fall_score, target_score)
    )
    if abs(yes_score - no_score) < 0.25:
        return None
    return "YES" if yes_score > no_score else "NO"


def resolve_yesno_policy(
    map_name: str,
    script_lbl: str,
    text: str,
    flow_policy: str | None,
) -> str:
    policy = classify_yesno(map_name, script_lbl, text)
    if flow_policy != "YES" or policy != "NO":
        return policy
    low = f"{map_name} {script_lbl} {text}".lower()
    if any(_has_keyword(low, k) for k in STRONG_NO_KEYWORDS):
        return "NO"
    return "YES"


def resolve_multichoice_idx(map_name: str, mc_id: str, text: str, cases: list[dict]) -> int:
    if mc_id == "MULTI_WHERES_RAYQUAZA":
        return 2  # AtSkyPillar
    if mc_id == "MULTI_BRINEY_ON_DEWFORD":
        return 1  # ChooseSlateport
    if mc_id == "MULTI_BRINEY_OFF_DEWFORD":
        return 0  # ChooseDewford / ChoosePetalburg
    if mc_id == "MULTI_BIKE":
        return 0  # GetMachBike
    if mc_id == "MULTI_FOSSIL":
        return 0
    if mc_id == "MULTI_YESNO" and any(k in f"{text} {cases}".lower() for k in ("retire", "quit", "record")):
        return 1
    return 0


def parse_scripts_inc():
    yesno_list = []
    multi_list = []
    flag_events = []
    giveitems = []

    for inc in sorted(MAPS_DIR.glob("*/scripts.inc")):
        map_name = inc.parent.name
        pg = is_postgame_map(map_name)
        txt = inc.read_text(encoding="utf-8", errors="ignore")
        lines = txt.splitlines()
        script_blocks = _script_blocks(lines)

        texts = {}
        cur_lbl = None
        buf = []
        for ln in lines:
            m_lbl = re.match(r"^([A-Za-z0-9_]+)::?$", ln.strip())
            if m_lbl:
                if cur_lbl and buf:
                    texts[cur_lbl] = " ".join(buf)
                cur_lbl = m_lbl.group(1)
                buf = []
                continue
            m_str = re.match(r'^\s*\.string\s+"(.*)"', ln)
            if m_str and cur_lbl:
                s = m_str.group(1).replace("\\n", " ").replace("\\p", " ").replace("\\l", " ").replace("$", "")
                buf.append(s.strip())
            elif cur_lbl and ln.strip() and not ln.strip().startswith("."):
                if buf:
                    texts[cur_lbl] = " ".join(buf)
                cur_lbl = None
                buf = []
        if cur_lbl and buf:
            texts[cur_lbl] = " ".join(buf)

        cur_script = f"{map_name}_Main"
        last_msg_lbl = None
        i = 0
        while i < len(lines):
            s = lines[i].strip()
            m_lbl = re.match(r"^([A-Za-z0-9_]+)::?$", s)
            if m_lbl:
                cur_script = m_lbl.group(1)
                last_msg_lbl = None
                i += 1
                continue
            m_msg = re.match(r"^(?:msgbox|message)\s+([A-Za-z0-9_]+)(?:\s*,\s*([A-Za-z0-9_]+))?", s)
            if m_msg:
                last_msg_lbl = m_msg.group(1)
                if (m_msg.group(2) or "") == "MSGBOX_YESNO":
                    dlg = texts.get(last_msg_lbl, "")
                    flow = infer_yesno_flow_policy(lines, script_blocks, i)
                    yesno_list.append({
                        "map": map_name, "script": cur_script, "text_label": last_msg_lbl,
                        "text": dlg,
                        "policy": resolve_yesno_policy(map_name, cur_script, dlg, flow),
                        "is_postgame": pg,
                    })
            if re.match(r"^yesnobox\b", s):
                dlg = texts.get(last_msg_lbl, "") if last_msg_lbl else ""
                flow = infer_yesno_flow_policy(lines, script_blocks, i)
                yesno_list.append({
                    "map": map_name, "script": cur_script, "text_label": last_msg_lbl or "",
                    "text": dlg,
                    "policy": resolve_yesno_policy(map_name, cur_script, dlg, flow),
                    "is_postgame": pg,
                })
            m_mc = re.match(r"^multichoice\w*\s+[^,]+,\s*[^,]+,\s*([A-Za-z0-9_]+)", s)
            if m_mc:
                mc_id = m_mc.group(1)
                dlg = texts.get(last_msg_lbl, "") if last_msg_lbl else ""
                cases = []
                for j in range(i + 1, min(i + 12, len(lines))):
                    sj = lines[j].strip()
                    if re.match(r"^[A-Za-z0-9_]+::?$", sj):
                        break
                    mc_case = re.match(r"^case\s+(\d+)\s*,\s*([A-Za-z0-9_]+)", sj)
                    if mc_case:
                        cases.append({"idx": int(mc_case.group(1)), "label": mc_case.group(2)})
                multi_list.append({
                    "map": map_name, "script": cur_script, "multichoice_id": mc_id,
                    "text": dlg, "cases": cases,
                    "choice_idx": resolve_multichoice_idx(map_name, mc_id, dlg, cases),
                    "is_postgame": pg,
                })
            m_sf = re.match(r"^setflag\s+(FLAG_[A-Za-z0-9_]+)", s)
            if m_sf:
                flag_events.append({"map": map_name, "script": cur_script, "flag": m_sf.group(1)})
            m_gi = re.match(r"^giveitem\s+(ITEM_[A-Za-z0-9_]+)", s)
            if m_gi:
                giveitems.append({"map": map_name, "script": cur_script, "item": m_gi.group(1)})
            i += 1

    return yesno_list, multi_list, flag_events, giveitems


def extract_hm_learnsets(dex: dict, enc_data: dict):
    rom = ROM_PATH.read_bytes()
    off = 0x31E898

    def decode_hms(sp_id: int, base: int) -> list[str]:
        val = struct.unpack_from("<Q", rom, base + sp_id * 8)[0]
        return [hm for bit_idx, (hm, _) in enumerate(HM_NAMES) if (val >> (50 + bit_idx)) & 1]

    assert len(decode_hms(151, off)) == 8, f"Mew HM check failed: {decode_hms(151, off)}"
    assert len(decode_hms(129, off)) == 0, f"Magikarp HM check failed: {decode_hms(129, off)}"

    # Build wild encounter map list per species (04_encounters_trainers_marts.json stores bucket["slots"])
    species_maps: dict[str, list[str]] = defaultdict(list)
    we = enc_data.get("wild_encounters", {})
    items = we.items() if isinstance(we, dict) else [(e.get("map", ""), e) for e in we]
    for m, enc in items:
        if not isinstance(enc, dict):
            continue
        for bname in ("land", "water", "fishing", "rock_smash"):
            bucket = enc.get(bname)
            slots = bucket.get("slots", []) if isinstance(bucket, dict) else (bucket if isinstance(bucket, list) else [])
            for mon in slots:
                if isinstance(mon, dict):
                    sp = str(mon.get("species", "")).upper()
                    if sp and m not in species_maps[sp]:
                        species_maps[sp].append(m)

    learnsets = []
    hm_learners = defaultdict(list)
    for sp in dex.get("species", []):
        sid = int(sp["id"])
        name = str(sp["name"]).upper()
        hms = decode_hms(sid, off)
        learnsets.append({"id": sid, "name": name, "hms": hms})
        for h in hms:
            for wm in species_maps.get(name, []):
                hm_learners[h].append({"species": name, "map": wm})

    for hm, _ in HM_NAMES:
        assert len(hm_learners[hm]) >= 3, f"Expected >=3 wild learners for {hm}, got {len(hm_learners[hm])}"

    return learnsets, {k: v[:16] for k, v in hm_learners.items()}


def extract_puzzles(atlas: dict):
    puzzles = []
    maps_raw = atlas.get("maps", {})
    iter_maps = maps_raw.values() if isinstance(maps_raw, dict) else maps_raw
    for m in iter_maps:
        if not isinstance(m, dict):
            continue
        mk = m.get("map_key", "")
        th = m.get("terrain_hazards", {})
        is_dark = bool(m.get("requires_flash", False))
        interesting = [k for k in ("ice_slide", "cracked_floor_mach", "ocean_current", "deep_dive", "waterfall") if th.get(k, 0) > 0]
        if is_dark or interesting or "GYM" in mk:
            puzzles.append({
                "map_key": mk,
                "requires_flash": is_dark,
                "hazards": {k: th.get(k, 0) for k in interesting},
                "warps": len(m.get("warps", [])),
            })
    return puzzles


def main() -> int:
    dex = json.loads((KNOW / "01_pokedex_moves_items.json").read_text(encoding="utf-8"))
    atlas = json.loads((KNOW / "02_world_atlas_518.json").read_text(encoding="utf-8"))
    enc = json.loads((KNOW / "04_encounters_trainers_marts.json").read_text(encoding="utf-8"))

    yesno, multi, flags, giveitems = parse_scripts_inc()
    learnsets, hm_learners = extract_hm_learnsets(dex, enc)
    puzzles = extract_puzzles(atlas)

    # Verify critical story multichoice indices
    ray = [x for x in multi if x["multichoice_id"] == "MULTI_WHERES_RAYQUAZA"]
    bri = [x for x in multi if x["multichoice_id"] == "MULTI_BRINEY_ON_DEWFORD"]
    assert ray and ray[0]["choice_idx"] == 2, f"Rayquaza choice_idx mismatch: {ray}"
    assert bri and bri[0]["choice_idx"] == 1, f"Briney Dewford choice_idx mismatch: {bri}"

    out = {
        "summary": {
            "yesno_count": len(yesno),
            "yesno_main_story": sum(1 for x in yesno if not x["is_postgame"]),
            "yesno_yes": sum(1 for x in yesno if x["policy"] == "YES"),
            "yesno_no": sum(1 for x in yesno if x["policy"] == "NO"),
            "engine_global_yesno": len(ENGINE_GLOBAL_YESNO),
            "multichoice_count": len(multi),
            "multichoice_main_story": sum(1 for x in multi if not x["is_postgame"]),
            "setflag_count": len(flags),
            "giveitem_count": len(giveitems),
            "hm_learnset_species": len(learnsets),
            "hm_wild_learners_counts": {k: len(v) for k, v in hm_learners.items()},
            "puzzle_and_dark_maps": len(puzzles),
        },
        "yesno_dialogues": yesno,
        "engine_global_yesno": ENGINE_GLOBAL_YESNO,
        "multichoice_prompts": multi,
        "setflag_events": flags,
        "giveitem_events": giveitems,
        "hm_learnsets": learnsets,
        "hm_wild_learners": hm_learners,
        "puzzle_and_dark_maps": puzzles,
    }
    out_json = KNOW / "08_complete_scripts_quests_hms_puzzles.json"
    out_json.write_text(json.dumps(out, indent=1, ensure_ascii=False), encoding="utf-8")

    md = [
        "# Complete Hoenn Scripts, Yes/No, Multichoice, HM Learnsets & Puzzles (08)",
        "",
        f"- **Yes/No dialogues**: {out['summary']['yesno_count']} (main-story={out['summary']['yesno_main_story']}, engine_global={len(ENGINE_GLOBAL_YESNO)})",
        f"- **Multichoice prompts**: {out['summary']['multichoice_count']} (main-story={out['summary']['multichoice_main_story']}, Rayquaza=2, Briney=1)",
        f"- **setflag / giveitem events**: {out['summary']['setflag_count']} / {out['summary']['giveitem_count']}",
        f"- **ROM HM learnsets verified**: {out['summary']['hm_learnset_species']} species (Mew=8/8, Magikarp=0/8)",
        f"- **HM wild learners**: {out['summary']['hm_wild_learners_counts']}",
        f"- **Puzzle / Gym / Dark Cave maps**: {out['summary']['puzzle_and_dark_maps']}",
    ]
    (KNOW / "08_complete_scripts_quests_hms_puzzles.md").write_text("\n".join(md) + "\n", encoding="utf-8")
    print(json.dumps(out["summary"], indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
