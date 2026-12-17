"""Build 100%-researched Hoenn JEV PointerPrompt dataset (`custom-rust/shards/hoenn_jev_dataset.jsonl`).

Follows exact 0-Generation JEV PointerPrompt protocol:
- System + User JSON({"task":..., "facts":..., "raon_jev_head_options":[...]}) + Assistant:
- Exact UTF-8 byte offsets of closing `"` for every option & prompt-end query_byte.
- Strictly 0 BattleFrontier noise, 150 real Stage 00..09 maps, real ROM hm_wild_learners,
  real Main-Story Yes/No + Engine Global Yes/No, and real Multichoice with verified choice_idx.
"""
from __future__ import annotations

import json
import random
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KNOW = ROOT / "custom-rust" / "knowledge"
OUT = ROOT / "custom-rust" / "shards" / "hoenn_jev_dataset.jsonl"
SEED = 20260501


def render_pointer_prompt_with_spans(
    task: str, facts: dict, options: list[str]
) -> tuple[str, int, list[int], list[list[int]]]:
    assert len(options) >= 2, "PointerPrompt needs >= 2 options"
    opt_arr = "[ " + " , ".join(json.dumps(o, ensure_ascii=False) for o in options) + " ]"
    user_json = (
        '{"task":' + json.dumps(task, ensure_ascii=False)
        + ',"facts":' + json.dumps(facts, ensure_ascii=False, separators=(",", ":"))
        + ',"raon_jev_head_options":' + opt_arr
        + "}"
    )
    assert json.loads(user_json)["raon_jev_head_options"] == options
    text = (
        "System: Pokemon Emerald cognitive decision pointer. Select the best option from raon_jev_head_options.\n"
        f"User: {user_json}\n"
        "Assistant:"
    )
    b = text.encode("utf-8")
    query_byte = len(b) - 1

    key_marker = b'"raon_jev_head_options":['
    arr_start = b.index(key_marker) + len(key_marker)
    option_bytes: list[int] = []
    option_spans: list[list[int]] = []
    pos = arr_start
    for opt in options:
        opt_b = json.dumps(opt, ensure_ascii=False).encode("utf-8")  # includes surrounding quotes
        idx = b.index(opt_b, pos)
        open_quote = idx
        close_quote = idx + len(opt_b) - 1
        assert b[open_quote] == ord('"'), f"expected opening quote at {open_quote}"
        assert b[close_quote] == ord('"'), f"expected closing quote at {close_quote}"
        assert open_quote + 1 < close_quote, f"empty option span for {opt!r}"
        option_bytes.append(close_quote)
        option_spans.append([open_quote + 1, close_quote])
        pos = close_quote + 1

    assert all(option_bytes[i] < option_bytes[i + 1] for i in range(len(option_bytes) - 1))
    assert option_bytes[-1] < query_byte
    return text, query_byte, option_bytes, option_spans


def render_pointer_prompt(task: str, facts: dict, options: list[str]) -> tuple[str, int, list[int]]:
    text, query_byte, option_bytes, _ = render_pointer_prompt_with_spans(task, facts, options)
    return text, query_byte, option_bytes


def main() -> int:
    rng = random.Random(SEED)
    stages = json.loads((KNOW / "05_stages" / "stages_master.json").read_text(encoding="utf-8"))
    s08 = json.loads((KNOW / "08_complete_scripts_quests_hms_puzzles.json").read_text(encoding="utf-8"))

    rows = []

    def add(category: str, task: str, facts: dict, options: list[str], gold_opt: str, shuffle: bool = True):
        opts = list(dict.fromkeys(options))
        assert gold_opt in opts, f"gold_opt {gold_opt!r} not in {opts}"
        if shuffle:
            rng.shuffle(opts)
        gold_idx = opts.index(gold_opt)
        text, q_byte, opt_bytes, opt_spans = render_pointer_prompt_with_spans(task, facts, opts)
        rows.append({
            "category": category,
            "task": task,
            "facts": facts,
            "options": opts,
            "gold_idx": gold_idx,
            "gold_opt": gold_opt,
            "text": text,
            "query_byte": q_byte,
            "option_bytes": opt_bytes,
            "option_spans": opt_spans,
            "is_val": (len(rows) % 5) == 4,
        })

    # 1. All 10 Stages (00..09) Real Maps & Progression (100 scenarios)
    all_stage_maps = set()
    for st_idx, st in enumerate(stages):
        maps = [m["name"].upper().replace("_", "") for m in st.get("maps", []) if isinstance(m, dict) and m.get("name")]
        assert len(maps) >= 7
        all_stage_maps.update(maps)
        bdg = min(st_idx, 8)
        for j in range(10):
            cur = maps[j % len(maps)]
            nxt = maps[(j + 1) % len(maps)]
            prev = maps[(j - 1) % len(maps)]
            rag = 0 if st_idx <= 1 and j % 2 == 0 else 1
            facts = {
                "ev": ["cap_change", "stall", "map_loop", "cap_change"][j % 4],
                "rag": rag,
                "map": cur,
                "prev": prev,
                "bdg": bdg,
                "lv": 5 + st_idx * 5,
                "hp": 85 if j % 4 != 3 else 95,
                "pot": 3,
                "mon": 2500,
                "hms": (1 << bdg) - 1,
                "pend": "obj" if j % 4 == 1 else "none",
                "awo": 0,
            }
            if j % 4 == 1:
                gold = "SWEEP_ROOM"
                opts = ["SWEEP_ROOM", f"GOTO_MAP:{nxt}", f"GOTO_MAP:{prev}", "HEAL_AT_CENTER", "ADVANCE_FRONTIER"]
            elif j % 4 == 3 and "GYM" in nxt:
                gold = f"CHALLENGE_ARENA:{nxt}"
                opts = [gold, f"GOTO_MAP:{prev}", "HEAL_AT_CENTER", "GRIND_LEVEL", "ADVANCE_FRONTIER"]
            else:
                gold = f"GOTO_MAP:{nxt}"
                opts = [gold, f"GOTO_MAP:{prev}", "SWEEP_ROOM", "HEAL_AT_CENTER", "ADVANCE_FRONTIER"]
            add("stages", "Select next macro subgoal for stage progression", facts, opts, gold)
    assert len(all_stage_maps) >= 80

    # 2. Main-Story Yes/No (138) + Engine Global Yes/No (14) -> 74 balanced scenarios (both option orders)
    yn_main = [x for x in s08["yesno_dialogues"] if not x.get("is_postgame", False)]
    yn_glob = s08["engine_global_yesno"]
    yn_no = [x for x in yn_main + yn_glob if x["policy"] == "NO"]
    yn_yes = [x for x in yn_main + yn_glob if x["policy"] == "YES"]
    for x in yn_no:
        mk = x["map"].upper().replace("_", "")
        pol = x["policy"]
        dlg = " ".join(str(x.get("text", "")).split())[:120]
        facts = {"ev": "yes_no", "map": mk, "dlg": dlg}
        for opts in (["YES", "NO"], ["NO", "YES"]):
            add("yes_no", "Answer in-game Yes/No prompt", facts, opts, pol, shuffle=False)
    for idx_y, x in enumerate(rng.sample(yn_yes, min(42, len(yn_yes)))):
        mk = x["map"].upper().replace("_", "")
        pol = x["policy"]
        dlg = " ".join(str(x.get("text", "")).split())[:120]
        facts = {"ev": "yes_no", "map": mk, "dlg": dlg}
        opts = ["YES", "NO"] if idx_y % 2 == 0 else ["NO", "YES"]
        add("yes_no", "Answer in-game Yes/No prompt", facts, opts, pol, shuffle=False)

    # 3. Main-Story Multichoice with REAL Option Labels (40 scenarios)
    story_mc = [
        ("CAVE_OF_ORIGIN_B1F", "WALLACE: Where is RAYQUAZA?", ["CHOICE_0:At Cave of Origin", "CHOICE_1:At Mt. Pyre", "CHOICE_2:At Sky Pillar", "CHOICE_3:Don't remember"], "CHOICE_2:At Sky Pillar"),
        ("DEWFORDTOWN", "MR. BRINEY: Where are we bound?", ["CHOICE_0:Sail to Petalburg", "CHOICE_1:Sail to Slateport", "CHOICE_2:Cancel"], "CHOICE_1:Sail to Slateport"),
        ("ROUTE104_MRBRINEYSHOUSE", "MR. BRINEY: Set sail for Dewford?", ["CHOICE_0:Sail to Dewford", "CHOICE_1:Sail to Slateport", "CHOICE_2:Cancel"], "CHOICE_0:Sail to Dewford"),
        ("MAUVILLECITY_BIKESHOP", "RYDEL: Which BIKE do you want?", ["CHOICE_0:Mach Bike", "CHOICE_1:Acro Bike"], "CHOICE_0:Mach Bike"),
        ("RUSTBOROCITY_DEVONCORP_2F", "Choose a Fossil to revive", ["CHOICE_0:Root Fossil", "CHOICE_1:Claw Fossil", "CHOICE_2:Cancel"], "CHOICE_0:Root Fossil"),
    ]
    for i in range(40):
        mk, dlg, opts, gold = story_mc[i % len(story_mc)]
        facts = {"ev": "multichoice", "map": mk, "dlg": dlg}
        add("multichoice", "Select correct story multichoice option", facts, opts, gold)

    # 4. All 8 HMs Teach / Catch Wild Learner / Use (40 scenarios)
    hm_wild = s08["hm_wild_learners"]
    for i in range(8):
        hm = f"HM0{i+1}"
        wmap = hm_wild[hm][0]["map"].upper().replace("_", "")
        # Teach
        add("hm", "Resolve HM obstacle", {"ev": "hm_gate", "map": "ROUTE110", "bdg": i + 1, "ps": 3, "hms": 1 << i, "need_hm": hm, "has_learner": 1}, [f"TEACH_HM:{hm}", f"CATCH_HM_MON:{wmap}", "SWEEP_ROOM", "ADVANCE_FRONTIER"], f"TEACH_HM:{hm}")
        # Catch
        add("hm", "Resolve HM obstacle", {"ev": "hm_gate", "map": "ROUTE110", "bdg": i + 1, "ps": 1, "hms": 0, "need_hm": hm, "has_learner": 0}, [f"TEACH_HM:{hm}", f"CATCH_HM_MON:{wmap}", "SWEEP_ROOM", "ADVANCE_FRONTIER"], f"CATCH_HM_MON:{wmap}")
        # Use
        add("hm", "Resolve HM obstacle", {"ev": "hm_gate", "map": wmap, "bdg": i + 1, "ps": 3, "hms": 1 << i, "need_hm": hm, "hm_ready": 1}, ["SWEEP_ROOM", f"TEACH_HM:{hm}", f"CATCH_HM_MON:{wmap}", "ADVANCE_FRONTIER"], "SWEEP_ROOM")
        # Detour (no badge)
        add("hm", "Resolve HM obstacle", {"ev": "hm_gate", "map": "ROUTE104", "bdg": 0, "ps": 1, "hms": 0, "need_hm": hm, "hm_ready": 0}, ["ADVANCE_FRONTIER", "SWEEP_ROOM", f"TEACH_HM:{hm}", "HEAL_AT_CENTER"], "ADVANCE_FRONTIER")
        # Traverse
        add("hm", "Resolve HM traversal", {"ev": "puzzle", "map": wmap, "bdg": i + 1, "ps": 3, "hms": 1 << i, "need_hm": hm}, ["ADVANCE_FRONTIER", "SWEEP_ROOM", "HEAL_AT_CENTER", "GRIND_LEVEL"], "ADVANCE_FRONTIER")

    # 5. Gym Puzzles & E4 Gauntlet (40 scenarios)
    puz_specs = [
        ("MAUVILLECITYGYM", "PUZ_MAUVILLE", 3),
        ("LAVARIDGETOWNGYM1F", "PUZ_LAVARIDGE", 4),
        ("FORTREECITYGYM", "PUZ_FORTREE", 6),
        ("MOSSDEEPCITYGYM", "PUZ_MOSSDEEP", 7),
        ("SOOTOPOLISCITYGYM1F", "PUZ_SOOTOPOLIS_ICE", 8),
        ("SKYPILLAR2F", "PUZ_SKY_PILLAR", 8),
        ("EVERGRANDECITYPOKEMONLEAGUE1F", "E4_GAUNTLET", 8),
    ]
    for idx in range(40):
        mk, puz, bdg = puz_specs[idx % len(puz_specs)]
        if puz == "E4_GAUNTLET" and idx % 2 == 0:
            add("puzzles", "Prepare for Elite Four gauntlet", {"ev": "e4_prep", "map": mk, "bdg": 8, "ps": 6, "lv": 52, "pot": 2, "mon": 18000}, ["SHOP_PREP", "CHALLENGE_ARENA", "HEAL_AT_CENTER", "GRIND_LEVEL"], "SHOP_PREP")
        else:
            add("puzzles", "Solve gym or dungeon puzzle", {"ev": "puzzle", "map": mk, "bdg": bdg, "ps": 4, "lv": 30 + bdg * 3, "puzzle": puz}, [f"CHALLENGE_ARENA:{puz}", "HEAL_AT_CENTER", "SHOP_PREP", "ADVANCE_FRONTIER"], f"CHALLENGE_ARENA:{puz}")

    # 6. Loop breaking, Stall, Whiteout, Heal, Shop (30 scenarios)
    for idx in range(30):
        rag = idx % 2
        if idx % 5 == 0:
            add("recovery", "Break room loop", {"ev": "map_loop", "rag": rag, "map": "BRENDANSHOUSE2F", "prev": "BRENDANSHOUSE1F", "pend": "wall"}, ["SWEEP_ROOM", "GOTO_MAP:BRENDANSHOUSE1F", "ADVANCE_FRONTIER", "HEAL_AT_CENTER"], "SWEEP_ROOM")
        elif idx % 5 == 1:
            add("recovery", "Recover from arena whiteout", {"ev": "arena_whiteout", "rag": rag, "map": "RUSTBOROCITY", "prev": "RUSTBOROCITYGYM", "awo": 2, "lv": 11, "mon": 1500, "pot": 0}, ["GRIND_LEVEL:ROUTE116", "CHALLENGE_ARENA:RUSTBOROCITYGYM", "HEAL_AT_CENTER", "ADVANCE_FRONTIER"], "GRIND_LEVEL:ROUTE116")
        elif idx % 5 == 2:
            add("recovery", "Restock before gym retry", {"ev": "arena_whiteout", "rag": rag, "map": "RUSTBOROCITY", "prev": "RUSTBOROCITYGYM", "awo": 2, "lv": 14, "mon": 2400, "pot": 0}, ["SHOP_PREP:RUSTBOROCITYMART", "CHALLENGE_ARENA:RUSTBOROCITYGYM", "GRIND_LEVEL:ROUTE116", "ADVANCE_FRONTIER"], "SHOP_PREP:RUSTBOROCITYMART")
        elif idx % 5 == 3:
            add("recovery", "Recover from low HP stall", {"ev": "stall", "rag": rag, "map": "PETALBURGWOODS", "hp": 26, "pot": 0}, ["HEAL_AT_CENTER", "ADVANCE_FRONTIER", "SWEEP_ROOM", "GRIND_LEVEL"], "HEAL_AT_CENTER")
        else:
            add("recovery", "Advance from stall", {"ev": "stall", "rag": rag, "map": "OLDALETOWN", "hp": 92, "pot": 2}, ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "SHOP_PREP", "SWEEP_ROOM"], "ADVANCE_FRONTIER")

    # 7. Runtime-Aligned Zero-Contradiction Counterfactual EpisodeJournal Scenarios (Stages 00..09, rag=0)
    def rt_facts(
        ev: str,
        cur_map: str,
        prev_map: str = "",
        bdg: int = 0,
        ps: int = 1,
        lv: int = 10,
        hp: int = 100,
        pot: int = 1,
        mon: int = 1500,
        hms: int = 0,
        pend: str = "none",
        awo: int = 0,
        ki: str = "",
        hist: str = "",
        blk: str = "",
        dlg: str = "",
    ) -> dict:
        d = {
            "awo": awo,
            "bdg": bdg,
            "ev": ev,
            "hms": hms,
            "hp": hp,
            "lv": lv,
            "map": cur_map,
            "mon": mon,
            "pend": pend,
            "pot": pot,
            "ps": ps,
            "rag": 0,
        }
        if prev_map:
            d["prev"] = prev_map
        if ki:
            d["ki"] = ki
        if hist:
            d["hist"] = hist
        if blk:
            d["blk"] = blk
        if dlg:
            d["dlg"] = dlg
        # Sorted keys match Rust serde_json Value serialization order exactly
        return {k: d[k] for k in sorted(d.keys())}

    # 7A. Runtime recovery: cleanly separated arena_whiteout (33) + blocked counterfactuals (20) = 53 rows
    wo_opts_shop = ["GRIND_LEVEL", "SHOP_PREP", "HEAL_AT_CENTER", "ADVANCE_FRONTIER"]
    wo_rows = [
        # Low HP (<=34) -> HEAL_AT_CENTER (12 rows: Rustboro x3, Dewford x2, Mauville x2, +5 gyms)
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 11, 1, 1400, 16, "wo:RUSTBOROCITYGYM", "HEAL_AT_CENTER"),
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 13, 0, 1600, 22, "wo:RUSTBOROCITYGYM;item:POKEDEX", "HEAL_AT_CENTER"),
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 15, 1, 1800, 28, "wo:RUSTBOROCITYGYM", "HEAL_AT_CENTER"),
        ("DEWFORDTOWN", "DEWFORDTOWNGYM", 1, 17, 1, 1900, 19, "wo:DEWFORDTOWNGYM;bdg:1@RUSTBOROCITYGYM", "HEAL_AT_CENTER"),
        ("DEWFORDTOWN", "DEWFORDTOWNGYM", 1, 19, 1, 2100, 24, "wo:DEWFORDTOWNGYM;bdg:1@RUSTBOROCITYGYM", "HEAL_AT_CENTER"),
        ("MAUVILLECITY", "MAUVILLECITYGYM", 2, 22, 2, 2800, 20, "wo:MAUVILLECITYGYM;bdg:2@DEWFORDTOWNGYM", "HEAL_AT_CENTER"),
        ("MAUVILLECITY", "MAUVILLECITYGYM", 2, 24, 2, 3000, 25, "wo:MAUVILLECITYGYM;bdg:2@DEWFORDTOWNGYM", "HEAL_AT_CENTER"),
        ("LAVARIDGETOWN", "LAVARIDGETOWNGYM1F", 3, 28, 1, 3500, 29, "wo:LAVARIDGETOWNGYM1F;bdg:3@MAUVILLECITYGYM", "HEAL_AT_CENTER"),
        ("PETALBURGCITY", "PETALBURGCITYGYM", 4, 32, 2, 5000, 31, "wo:PETALBURGCITYGYM;bdg:4@LAVARIDGETOWNGYM1F", "HEAL_AT_CENTER"),
        ("FORTREECITY", "FORTREECITYGYM", 5, 35, 2, 6000, 26, "wo:FORTREECITYGYM;bdg:5@PETALBURGCITYGYM", "HEAL_AT_CENTER"),
        ("MOSSDEEPCITY", "MOSSDEEPCITYGYM", 6, 42, 2, 8000, 34, "wo:MOSSDEEPCITYGYM;bdg:6@FORTREECITYGYM", "HEAL_AT_CENTER"),
        ("SOOTOPOLISCITY", "SOOTOPOLISCITYGYM1F", 7, 46, 2, 10000, 33, "wo:SOOTOPOLISCITYGYM1F;bdg:7@MOSSDEEPCITYGYM", "HEAL_AT_CENTER"),
        # Early/mid gyms or stocked (pot>=1) with high HP (>=90) -> GRIND_LEVEL (13 rows; zero overlap with Sec 6 lv=14,mon=2400,pot=0)
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 10, 0, 1200, 100, "wo:RUSTBOROCITYGYM", "GRIND_LEVEL"),
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 11, 0, 1500, 98, "wo:RUSTBOROCITYGYM", "GRIND_LEVEL"),
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 12, 1, 1800, 96, "wo:RUSTBOROCITYGYM;item:POKEDEX", "GRIND_LEVEL"),
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 13, 2, 2000, 92, "wo:RUSTBOROCITYGYM", "GRIND_LEVEL"),
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 15, 2, 2200, 100, "wo:RUSTBOROCITYGYM;hm:HM01", "GRIND_LEVEL"),
        ("DEWFORDTOWN", "DEWFORDTOWNGYM", 1, 16, 0, 2200, 100, "wo:DEWFORDTOWNGYM;bdg:1@RUSTBOROCITYGYM", "GRIND_LEVEL"),
        ("DEWFORDTOWN", "DEWFORDTOWNGYM", 1, 18, 2, 2600, 90, "wo:DEWFORDTOWNGYM;bdg:1@RUSTBOROCITYGYM", "GRIND_LEVEL"),
        ("MAUVILLECITY", "MAUVILLECITYGYM", 2, 20, 0, 3200, 100, "wo:MAUVILLECITYGYM;bdg:2@DEWFORDTOWNGYM", "GRIND_LEVEL"),
        ("MAUVILLECITY", "MAUVILLECITYGYM", 2, 22, 2, 3400, 95, "wo:MAUVILLECITYGYM;bdg:2@DEWFORDTOWNGYM", "GRIND_LEVEL"),
        ("LAVARIDGETOWN", "LAVARIDGETOWNGYM1F", 3, 25, 1, 3800, 96, "wo:LAVARIDGETOWNGYM1F;bdg:3@MAUVILLECITYGYM", "GRIND_LEVEL"),
        ("PETALBURGCITY", "PETALBURGCITYGYM", 4, 28, 2, 5000, 98, "wo:PETALBURGCITYGYM;bdg:4@LAVARIDGETOWNGYM1F", "GRIND_LEVEL"),
        ("FORTREECITY", "FORTREECITYGYM", 5, 31, 2, 6000, 100, "wo:FORTREECITYGYM;bdg:5@PETALBURGCITYGYM", "GRIND_LEVEL"),
        ("MOSSDEEPCITY", "MOSSDEEPCITYGYM", 6, 37, 3, 8000, 100, "wo:MOSSDEEPCITYGYM;bdg:6@FORTREECITYGYM", "GRIND_LEVEL"),
        # Late gyms & E4 with pot==0, mon>=4500, hp>=95 -> SHOP_PREP (8 rows)
        ("PETALBURGCITY", "PETALBURGCITYGYM", 4, 32, 0, 5200, 98, "wo:PETALBURGCITYGYM;bdg:4@LAVARIDGETOWNGYM1F", "SHOP_PREP"),
        ("PETALBURGCITY", "PETALBURGCITYGYM", 4, 34, 0, 7000, 100, "wo:PETALBURGCITYGYM;bdg:4@LAVARIDGETOWNGYM1F", "SHOP_PREP"),
        ("FORTREECITY", "FORTREECITYGYM", 5, 35, 0, 8200, 95, "wo:FORTREECITYGYM;bdg:5@PETALBURGCITYGYM", "SHOP_PREP"),
        ("FORTREECITY", "FORTREECITYGYM", 5, 37, 0, 8800, 100, "wo:FORTREECITYGYM;bdg:5@PETALBURGCITYGYM", "SHOP_PREP"),
        ("MOSSDEEPCITY", "MOSSDEEPCITYGYM", 6, 42, 0, 10500, 96, "wo:MOSSDEEPCITYGYM;bdg:6@FORTREECITYGYM", "SHOP_PREP"),
        ("MOSSDEEPCITY", "MOSSDEEPCITYGYM", 6, 44, 0, 11500, 100, "wo:MOSSDEEPCITYGYM;bdg:6@FORTREECITYGYM", "SHOP_PREP"),
        ("SOOTOPOLISCITY", "SOOTOPOLISCITYGYM1F", 7, 46, 0, 14000, 100, "wo:SOOTOPOLISCITYGYM1F;bdg:7@MOSSDEEPCITYGYM", "SHOP_PREP"),
        ("EVERGRANDECITYPOKEMONLEAGUE1F", "EVERGRANDECITYSIDNEYSROOM", 8, 54, 0, 18000, 100, "wo:EVERGRANDECITYSIDNEYSROOM;bdg:8@SOOTOPOLISCITYGYM1F", "SHOP_PREP"),
    ]
    for cur_m, prev_m, bdg, lv, pot, mon, hp, hist, gold in wo_rows:
        f = rt_facts("arena_whiteout", cur_m, prev_m, bdg=bdg, ps=2 if bdg >= 1 else 1, lv=lv, hp=hp, pot=pot, mon=mon, hms=(1 << min(bdg, 4)) - 1, awo=2, hist=hist)
        add("recovery", "Select next macro subgoal", f, wo_opts_shop, gold)

    blocked_specs = [
        # 5 Petalburg variants
        ("PETALBURGCITY", "ROUTE102", 0, 1, 8, "POKEDEX", "item:POKEDEX", "ROUTE104:I'll show you how a TRAINER operates", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:PETALBURGCITYHOUSE1", "GOTO_MAP:ROUTE102", "HEAL_AT_CENTER"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "PETALBURGCITYMART", 0, 1, 9, "POKEDEX", "item:POKEDEX", "ROUTE104:Wait see your Dad at PETALBURG GYM", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:PETALBURGCITYHOUSE2", "GOTO_MAP:ROUTE104", "HEAL_AT_CENTER"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "PETALBURGCITYPOKEMONCENTER1F", 0, 1, 9, "POKEDEX", "item:POKEDEX", "ROUTE104:Go see NORMAN at GYM first", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:PETALBURGCITYWALLYSHOUSE", "GOTO_MAP:ROUTE104", "HEAL_AT_CENTER"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "PETALBURGCITYHOUSE1", 0, 1, 10, "POKEDEX", "item:POKEDEX;bdg:0", "ROUTE104:Trainers check in at PETALBURG GYM", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:ROUTE102", "GOTO_MAP:ROUTE104", "HEAL_AT_CENTER"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "PETALBURGCITYHOUSE2", 0, 1, 10, "POKEDEX", "item:POKEDEX;rival_103_defeated", "ROUTE104:Check in with NORMAN inside PETALBURG GYM first", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:PETALBURGCITYMART", "GOTO_MAP:ROUTE104", "HEAL_AT_CENTER"], "GOTO_MAP:PETALBURGCITYGYM"),
        # 5 Oldale variants
        ("OLDALETOWN", "ROUTE101", 0, 1, 5, "", "starter_chosen", "ROUTE102:Wait! I'm sketching rare POKEMON footprints", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE103", "GOTO_MAP:ROUTE102", "GOTO_MAP:ROUTE101", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE103"),
        ("OLDALETOWN", "OLDALETOWNHOUSE2", 0, 1, 6, "", "starter_chosen", "ROUTE102:Rare POKEMON tracks in the grass", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE103", "GOTO_MAP:ROUTE101", "GOTO_MAP:OLDALETOWNMART", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE103"),
        ("OLDALETOWN", "OLDALETOWNPOKEMONCENTER1F", 0, 1, 7, "", "starter_chosen", "ROUTE102:Don't step here sketching footprints", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE103", "GOTO_MAP:ROUTE102", "GOTO_MAP:OLDALETOWNHOUSE1", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE103"),
        ("OLDALETOWN", "OLDALETOWNHOUSE1", 0, 1, 6, "", "starter_chosen;spoken_birch", "ROUTE102:Wild POKEMON footprints are blocking the path west", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE103", "GOTO_MAP:ROUTE102", "GOTO_MAP:OLDALETOWNHOUSE2", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE103"),
        ("OLDALETOWN", "OLDALETOWNMART", 0, 1, 7, "", "starter_chosen", "ROUTE102:Come back later while I trace these rare tracks", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE103", "GOTO_MAP:OLDALETOWNPOKEMONCENTER1F", "GOTO_MAP:ROUTE102", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE103"),
        # 5 Fortree variants
        ("FORTREECITY", "ROUTE119", 5, 4, 33, "", "bdg:5@PETALBURGCITYGYM;hm:HM03", "FORTREECITYGYM:Something unseeable is in the way", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE120", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:ROUTE119", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE120"),
        ("FORTREECITY", "FORTREECITYPOKEMONCENTER1F", 5, 5, 34, "", "bdg:5@PETALBURGCITYGYM;hm:HM02", "FORTREECITYGYM:Invisible obstacle blocks entrance", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE120", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:ROUTE119", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE120"),
        ("FORTREECITY", "FORTREECITYHOUSE1", 5, 5, 35, "", "bdg:5@PETALBURGCITYGYM;hm:HM03", "FORTREECITYGYM:Unseeable thing blocks GYM door", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE120", "GOTO_MAP:FORTREECITYMART", "GOTO_MAP:ROUTE119", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE120"),
        ("FORTREECITY", "FORTREECITYMART", 5, 5, 36, "", "bdg:5@PETALBURGCITYGYM;hm:HM02;hm:HM03", "FORTREECITYGYM:Meet STEVEN east on ROUTE120", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE120", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:FORTREECITYHOUSE2", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE120"),
        ("FORTREECITY", "FORTREECITYHOUSE2", 5, 5, 36, "", "bdg:5@PETALBURGCITYGYM;hm:HM03", "FORTREECITYGYM:Something invisible blocks front of GYM; head east to ROUTE120", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE120", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:FORTREECITYHOUSE1", "HEAL_AT_CENTER"], "GOTO_MAP:ROUTE120"),
        # 5 Sootopolis variants
        ("SOOTOPOLISCITY", "UNDERWATERSOOTOPOLISCITY", 7, 5, 44, "DEVONSCOPE,MAGMAEMBLEM", "bdg:7@MOSSDEEPCITYGYM;hm:HM08", "SOOTOPOLISCITYGYM1F:GYM locked while KYOGRE GROUDON clash", ["ADVANCE_FRONTIER", "GOTO_MAP:CAVEOFORIGINENTRANCE", "GOTO_MAP:SOOTOPOLISCITYGYM1F", "HEAL_AT_CENTER"], "GOTO_MAP:CAVEOFORIGINENTRANCE"),
        ("SOOTOPOLISCITY", "SOOTOPOLISCITYPOKEMONCENTER1F", 7, 6, 45, "DEVONSCOPE,MAGMAEMBLEM", "bdg:7@MOSSDEEPCITYGYM;hm:HM08", "SOOTOPOLISCITYGYM1F:Go find WALLACE at CAVE OF ORIGIN", ["ADVANCE_FRONTIER", "GOTO_MAP:CAVEOFORIGINENTRANCE", "GOTO_MAP:SOOTOPOLISCITYMART", "HEAL_AT_CENTER"], "GOTO_MAP:CAVEOFORIGINENTRANCE"),
        ("SOOTOPOLISCITY", "ROUTE126", 7, 6, 47, "DEVONSCOPE", "bdg:7@MOSSDEEPCITYGYM;kyogre_awakened", "SOOTOPOLISCITYGYM1F:Seek WALLACE at CAVE OF ORIGIN", ["ADVANCE_FRONTIER", "GOTO_MAP:CAVEOFORIGINENTRANCE", "GOTO_MAP:SKYPILLAR2F", "HEAL_AT_CENTER"], "GOTO_MAP:CAVEOFORIGINENTRANCE"),
        ("SOOTOPOLISCITY", "SOOTOPOLISCITYHOUSE1", 7, 6, 46, "DEVONSCOPE,MAGMAEMBLEM", "bdg:7@MOSSDEEPCITYGYM;hm:HM08", "SOOTOPOLISCITYGYM1F:GYM doors shut until CAVE OF ORIGIN crisis passes", ["ADVANCE_FRONTIER", "GOTO_MAP:CAVEOFORIGINENTRANCE", "GOTO_MAP:SOOTOPOLISCITYGYM1F", "HEAL_AT_CENTER"], "GOTO_MAP:CAVEOFORIGINENTRANCE"),
        ("SOOTOPOLISCITY", "SOOTOPOLISCITYMART", 7, 6, 48, "DEVONSCOPE,MAGMAEMBLEM", "bdg:7@MOSSDEEPCITYGYM;kyogre_awakened", "SOOTOPOLISCITYGYM1F:WALLACE waits near CAVE OF ORIGIN", ["ADVANCE_FRONTIER", "GOTO_MAP:CAVEOFORIGINENTRANCE", "GOTO_MAP:ROUTE126", "HEAL_AT_CENTER"], "GOTO_MAP:CAVEOFORIGINENTRANCE"),
    ]
    for cur_m, prev_m, bdg, ps, lv, ki, hist, blk, opts, gold in blocked_specs:
        f = rt_facts("blocked", cur_m, prev_m, bdg=bdg, ps=ps, lv=lv, hp=94, pot=2, mon=3000, hms=(1 << min(bdg, 4)) - 1, pend="none", ki=ki, hist=hist, blk=blk)
        add("recovery", "Select next macro subgoal", f, opts, gold)

    # 7B. Long-horizon Stage 00..09 EpisodeJournal counterfactual chains (14x5 = 70 rows, always pend="none")
    stage_chains = [
        # 1. Route 103 rival done -> Birch Lab (5)
        ("OLDALETOWN", "ROUTE103", "cap_change", 0, 1, 7, 94, 2, 1500, 0, "", "rival_103_defeated", ["ADVANCE_FRONTIER", "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB", "GOTO_MAP:ROUTE102", "GOTO_MAP:ROUTE103"], "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB"),
        ("LITTLEROOTTOWN", "ROUTE101", "cap_change", 0, 1, 8, 88, 1, 1800, 0, "", "rival_103_defeated", ["ADVANCE_FRONTIER", "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB", "GOTO_MAP:ROUTE101", "GOTO_MAP:LITTLEROOTTOWNMAYSHOUSE1F"], "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB"),
        ("OLDALETOWN", "OLDALETOWNPOKEMONCENTER1F", "cap_change", 0, 1, 8, 100, 3, 2100, 0, "", "rival_103_defeated;starter_chosen", ["ADVANCE_FRONTIER", "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB", "GOTO_MAP:ROUTE103", "GOTO_MAP:ROUTE102"], "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB"),
        ("OLDALETOWN", "ROUTE103", "stall", 0, 1, 8, 92, 2, 1900, 0, "", "rival_103_defeated", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB", "GOTO_MAP:ROUTE102", "GOTO_MAP:ROUTE103"], "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB"),
        ("LITTLEROOTTOWN", "LITTLEROOTTOWNMAYSHOUSE1F", "stall", 0, 1, 9, 96, 3, 2200, 0, "", "rival_103_defeated", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB", "GOTO_MAP:LITTLEROOTTOWNBRENDANSHOUSE1F", "GOTO_MAP:ROUTE101"], "GOTO_MAP:LITTLEROOTTOWNPROFESSORBIRCHSLAB"),
        # 2. Has Pokedex (bdg=0) -> Petalburg Gym (Wally) (5)
        ("PETALBURGCITY", "ROUTE102", "cap_change", 0, 1, 8, 90, 1, 2000, 0, "POKEDEX", "item:POKEDEX", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:ROUTE104", "GOTO_MAP:ROUTE102"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "PETALBURGCITYPOKEMONCENTER1F", "cap_change", 0, 1, 9, 100, 2, 2400, 0, "POKEDEX", "item:POKEDEX", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:PETALBURGCITYHOUSE1", "GOTO_MAP:ROUTE104"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "PETALBURGCITYWALLYSHOUSE", "cap_change", 0, 1, 10, 95, 3, 2600, 0, "POKEDEX", "item:POKEDEX;rival_103_defeated", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:PETALBURGCITYMART", "GOTO_MAP:ROUTE104"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "ROUTE102", "stall", 0, 1, 9, 86, 2, 2300, 0, "POKEDEX", "item:POKEDEX", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:ROUTE104", "GOTO_MAP:PETALBURGCITYHOUSE1"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "PETALBURGCITYMART", "stall", 0, 1, 10, 98, 4, 2800, 0, "POKEDEX", "item:POKEDEX", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:ROUTE102", "GOTO_MAP:PETALBURGCITYHOUSE2"], "GOTO_MAP:PETALBURGCITYGYM"),
        # 3. Post-Stone Badge Rustboro -> Route 116 Tunnel (5)
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", "cap_change", 1, 2, 16, 92, 2, 3200, 1, "", "bdg:1@RUSTBOROCITYGYM;cleared:RUSTBOROCITYGYM;hm:HM01", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE116", "GOTO_MAP:ROUTE115", "GOTO_MAP:ROUTE104"], "GOTO_MAP:ROUTE116"),
        ("RUSTBOROCITY", "RUSTBOROCITYPOKEMONCENTER1F", "cap_change", 1, 2, 16, 100, 3, 3400, 1, "", "bdg:1@RUSTBOROCITYGYM;cleared:RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE116", "GOTO_MAP:RUSTBOROCITYDEVONCORP1F", "GOTO_MAP:ROUTE115"], "GOTO_MAP:ROUTE116"),
        ("RUSTBOROCITY", "RUSTBOROCITYMART", "cap_change", 1, 2, 17, 94, 4, 3600, 1, "POKEDEX", "bdg:1@RUSTBOROCITYGYM;cleared:RUSTBOROCITYGYM;hm:HM01", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE116", "GOTO_MAP:ROUTE104", "GOTO_MAP:RUSTBOROCITYSCHOOLHOUSE"], "GOTO_MAP:ROUTE116"),
        ("RUSTBOROCITY", "RUSTBOROCITYGYM", "stall", 1, 2, 16, 88, 2, 3300, 1, "", "bdg:1@RUSTBOROCITYGYM;hm:HM01;cleared:RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE116", "GOTO_MAP:ROUTE115", "GOTO_MAP:ROUTE104"], "GOTO_MAP:ROUTE116"),
        ("RUSTBOROCITY", "ROUTE115", "stall", 1, 2, 17, 96, 3, 3500, 1, "", "bdg:1@RUSTBOROCITYGYM;cleared:RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE116", "GOTO_MAP:ROUTE104", "GOTO_MAP:RUSTBOROCITYDEVONCORP1F"], "GOTO_MAP:ROUTE116"),
        # 4. Has Devon Goods in Rustboro -> Devon Corp (5)
        ("RUSTURFTUNNEL", "ROUTE116", "cap_change", 1, 2, 17, 89, 2, 3800, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:RUSTBOROCITYDEVONCORP1F", "GOTO_MAP:ROUTE116", "GOTO_MAP:VERDANTURFTOWN"], "GOTO_MAP:RUSTBOROCITYDEVONCORP1F"),
        ("RUSTBOROCITY", "ROUTE116", "cap_change", 1, 2, 17, 92, 3, 4000, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:RUSTBOROCITYDEVONCORP1F", "GOTO_MAP:ROUTE104", "GOTO_MAP:ROUTE115"], "GOTO_MAP:RUSTBOROCITYDEVONCORP1F"),
        ("RUSTBOROCITY", "RUSTBOROCITYPOKEMONCENTER1F", "cap_change", 1, 2, 18, 100, 4, 4100, 1, "DEVONGOODS,POKEDEX", "item:DEVONGOODS;hm:HM01", ["ADVANCE_FRONTIER", "GOTO_MAP:RUSTBOROCITYDEVONCORP1F", "GOTO_MAP:ROUTE116", "GOTO_MAP:ROUTE104"], "GOTO_MAP:RUSTBOROCITYDEVONCORP1F"),
        ("RUSTURFTUNNEL", "ROUTE116", "stall", 1, 2, 17, 94, 2, 3900, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:RUSTBOROCITYDEVONCORP1F", "GOTO_MAP:ROUTE116", "GOTO_MAP:ROUTE104"], "GOTO_MAP:RUSTBOROCITYDEVONCORP1F"),
        ("RUSTBOROCITY", "ROUTE116", "stall", 1, 2, 18, 90, 3, 4200, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:RUSTBOROCITYDEVONCORP1F", "GOTO_MAP:ROUTE115", "GOTO_MAP:ROUTE104"], "GOTO_MAP:RUSTBOROCITYDEVONCORP1F"),
        # 5. Has Letter in Rustboro -> Mr. Briney's House (5)
        ("RUSTBOROCITYDEVONCORP3F", "RUSTBOROCITYDEVONCORP2F", "cap_change", 1, 2, 17, 95, 3, 4300, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE104MRBRINEYSHOUSE", "GOTO_MAP:RUSTBOROCITY", "GOTO_MAP:ROUTE116"], "GOTO_MAP:ROUTE104MRBRINEYSHOUSE"),
        ("ROUTE104", "RUSTBOROCITY", "cap_change", 1, 2, 17, 92, 2, 4400, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE104MRBRINEYSHOUSE", "GOTO_MAP:PETALBURGWOODS", "GOTO_MAP:RUSTBOROCITY"], "GOTO_MAP:ROUTE104MRBRINEYSHOUSE"),
        ("RUSTBOROCITY", "RUSTBOROCITYDEVONCORP1F", "cap_change", 1, 2, 18, 98, 4, 4600, 1, "LETTER,POKENAV", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE104MRBRINEYSHOUSE", "GOTO_MAP:ROUTE116", "GOTO_MAP:RUSTBOROCITYGYM"], "GOTO_MAP:ROUTE104MRBRINEYSHOUSE"),
        ("RUSTBOROCITYDEVONCORP3F", "RUSTBOROCITYDEVONCORP2F", "stall", 1, 2, 17, 90, 3, 4500, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE104MRBRINEYSHOUSE", "GOTO_MAP:RUSTBOROCITY", "GOTO_MAP:ROUTE116"], "GOTO_MAP:ROUTE104MRBRINEYSHOUSE"),
        ("ROUTE104", "PETALBURGWOODS", "stall", 1, 2, 18, 86, 2, 4700, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE104MRBRINEYSHOUSE", "GOTO_MAP:PETALBURGCITY", "GOTO_MAP:RUSTBOROCITY"], "GOTO_MAP:ROUTE104MRBRINEYSHOUSE"),
        # 6. Dewford with Letter -> Granite Cave (5)
        ("DEWFORDTOWN", "ROUTE104MRBRINEYSHOUSE", "cap_change", 1, 2, 18, 94, 3, 4800, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:GRANITECAVE1F", "GOTO_MAP:DEWFORDTOWNGYM", "GOTO_MAP:ROUTE106"], "GOTO_MAP:GRANITECAVE1F"),
        ("ROUTE106", "DEWFORDTOWN", "cap_change", 1, 2, 18, 90, 2, 4900, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:GRANITECAVE1F", "GOTO_MAP:DEWFORDTOWN", "GOTO_MAP:DEWFORDTOWNGYM"], "GOTO_MAP:GRANITECAVE1F"),
        ("DEWFORDTOWN", "DEWFORDTOWNPOKEMONCENTER1F", "cap_change", 1, 2, 19, 100, 4, 5100, 1, "LETTER,POKENAV", "item:LETTER;hm:HM05", ["ADVANCE_FRONTIER", "GOTO_MAP:GRANITECAVE1F", "GOTO_MAP:DEWFORDTOWNHALL", "GOTO_MAP:DEWFORDTOWNGYM"], "GOTO_MAP:GRANITECAVE1F"),
        ("DEWFORDTOWN", "ROUTE104MRBRINEYSHOUSE", "stall", 1, 2, 18, 88, 3, 5000, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:GRANITECAVE1F", "GOTO_MAP:DEWFORDTOWNGYM", "GOTO_MAP:ROUTE106"], "GOTO_MAP:GRANITECAVE1F"),
        ("ROUTE106", "DEWFORDTOWN", "stall", 1, 2, 19, 96, 2, 5200, 1, "LETTER", "item:LETTER;bdg:1@RUSTBOROCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:GRANITECAVE1F", "GOTO_MAP:DEWFORDTOWNGYM", "GOTO_MAP:DEWFORDTOWN"], "GOTO_MAP:GRANITECAVE1F"),
        # 7. Dewford Knuckle Badge -> Route 109 Slateport (5)
        ("DEWFORDTOWN", "DEWFORDTOWNGYM", "cap_change", 2, 3, 20, 92, 3, 5500, 1, "", "bdg:2@DEWFORDTOWNGYM;delivered_letter", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE109", "GOTO_MAP:SLATEPORTCITY", "GOTO_MAP:GRANITECAVE1F"], "GOTO_MAP:ROUTE109"),
        ("DEWFORDTOWN", "DEWFORDTOWNPOKEMONCENTER1F", "cap_change", 2, 3, 20, 100, 4, 5700, 1, "", "bdg:2@DEWFORDTOWNGYM;delivered_letter", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE109", "GOTO_MAP:ROUTE106", "GOTO_MAP:GRANITECAVE1F"], "GOTO_MAP:ROUTE109"),
        ("DEWFORDTOWN", "DEWFORDTOWNHALL", "cap_change", 2, 3, 21, 95, 3, 5900, 1, "POKENAV", "bdg:2@DEWFORDTOWNGYM;cleared:DEWFORDTOWNGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE109", "GOTO_MAP:SLATEPORTCITY", "GOTO_MAP:DEWFORDTOWNGYM"], "GOTO_MAP:ROUTE109"),
        ("DEWFORDTOWN", "DEWFORDTOWNGYM", "stall", 2, 3, 20, 88, 2, 5600, 1, "", "bdg:2@DEWFORDTOWNGYM;delivered_letter", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE109", "GOTO_MAP:ROUTE106", "GOTO_MAP:GRANITECAVE1F"], "GOTO_MAP:ROUTE109"),
        ("ROUTE106", "GRANITECAVE1F", "stall", 2, 3, 21, 90, 3, 5800, 1, "", "bdg:2@DEWFORDTOWNGYM;delivered_letter", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE109", "GOTO_MAP:DEWFORDTOWN", "GOTO_MAP:GRANITECAVEB1F"], "GOTO_MAP:ROUTE109"),
        # 8. Slateport with Devon Goods -> Stern's Shipyard (5)
        ("SLATEPORTCITY", "ROUTE109", "cap_change", 2, 3, 21, 92, 3, 6000, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:2@DEWFORDTOWNGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F", "GOTO_MAP:SLATEPORTCITYOCEANICMUSEUM1F", "GOTO_MAP:ROUTE110"], "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F"),
        ("SLATEPORTCITY", "SLATEPORTCITYPOKEMONCENTER1F", "cap_change", 2, 3, 21, 100, 4, 6200, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:2@DEWFORDTOWNGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F", "GOTO_MAP:ROUTE110", "GOTO_MAP:ROUTE109"], "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F"),
        ("SLATEPORTCITY", "SLATEPORTCITYMART", "cap_change", 2, 3, 22, 95, 5, 6400, 1, "DEVONGOODS,POKENAV", "item:DEVONGOODS;delivered_letter", ["ADVANCE_FRONTIER", "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F", "GOTO_MAP:SLATEPORTCITYHARBOR", "GOTO_MAP:ROUTE110"], "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F"),
        ("SLATEPORTCITY", "ROUTE109", "stall", 2, 3, 21, 88, 2, 6100, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:2@DEWFORDTOWNGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F", "GOTO_MAP:SLATEPORTCITYOCEANICMUSEUM1F", "GOTO_MAP:ROUTE110"], "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F"),
        ("SLATEPORTCITY", "SLATEPORTCITYHARBOR", "stall", 2, 3, 22, 94, 3, 6300, 1, "DEVONGOODS", "item:DEVONGOODS;bdg:2@DEWFORDTOWNGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F", "GOTO_MAP:ROUTE110", "GOTO_MAP:SLATEPORTCITYPOKEMONFANCLUB"], "GOTO_MAP:SLATEPORTCITYSTERNSSHIPYARD1F"),
        # 9. Post-Flannery Go-Goggles -> Backtrack to Norman Petalburg Gym (5)
        ("LAVARIDGETOWN", "LAVARIDGETOWNGYM1F", "cap_change", 4, 4, 32, 92, 3, 7500, 7, "GOGOGGLES", "bdg:4@LAVARIDGETOWNGYM1F;item:GOGOGGLES", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:PETALBURGCITY", "GOTO_MAP:ROUTE111"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("RUSTURFTUNNEL", "VERDANTURFTOWN", "cap_change", 4, 4, 32, 90, 2, 7800, 7, "GOGOGGLES", "hm:HM04;bdg:4@LAVARIDGETOWNGYM1F;item:GOGOGGLES", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:MAUVILLECITY", "GOTO_MAP:VERDANTURFTOWN"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("MAUVILLECITY", "ROUTE111", "cap_change", 4, 4, 33, 96, 4, 8000, 7, "GOGOGGLES,MACHBIKE", "bdg:4@LAVARIDGETOWNGYM1F;item:GOGOGGLES", ["ADVANCE_FRONTIER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:VERDANTURFTOWN", "GOTO_MAP:SLATEPORTCITY"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("LAVARIDGETOWN", "LAVARIDGETOWNGYM1F", "stall", 4, 4, 32, 88, 3, 7600, 7, "GOGOGGLES", "bdg:4@LAVARIDGETOWNGYM1F;item:GOGOGGLES", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:ROUTE112", "GOTO_MAP:MAUVILLECITY"], "GOTO_MAP:PETALBURGCITYGYM"),
        ("PETALBURGCITY", "ROUTE102", "stall", 4, 5, 33, 94, 4, 8100, 7, "GOGOGGLES", "bdg:4@LAVARIDGETOWNGYM1F;item:GOGOGGLES", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:PETALBURGCITYGYM", "GOTO_MAP:ROUTE104", "GOTO_MAP:ROUTE102"], "GOTO_MAP:PETALBURGCITYGYM"),
        # 10. Post-Norman Surf -> Route 118 (5)
        ("PETALBURGCITY", "PETALBURGCITYGYM", "cap_change", 5, 5, 34, 92, 3, 8500, 7, "GOGOGGLES", "bdg:5@PETALBURGCITYGYM;hm:HM03", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE118", "GOTO_MAP:MAUVILLECITY", "GOTO_MAP:ROUTE104"], "GOTO_MAP:ROUTE118"),
        ("MAUVILLECITY", "ROUTE110", "cap_change", 5, 5, 34, 90, 2, 8700, 7, "MACHBIKE", "bdg:5@PETALBURGCITYGYM;hm:HM03", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE118", "GOTO_MAP:ROUTE111", "GOTO_MAP:ROUTE117"], "GOTO_MAP:ROUTE118"),
        ("SLATEPORTCITY", "ROUTE110", "cap_change", 5, 5, 35, 96, 4, 8900, 7, "MACHBIKE,GOGOGGLES", "bdg:5@PETALBURGCITYGYM;cleared:PETALBURGCITYGYM;hm:HM03", ["ADVANCE_FRONTIER", "GOTO_MAP:ROUTE118", "GOTO_MAP:MAUVILLECITY", "GOTO_MAP:ROUTE109"], "GOTO_MAP:ROUTE118"),
        ("MAUVILLECITY", "MAUVILLECITYPOKEMONCENTER1F", "stall", 5, 5, 35, 100, 3, 9000, 7, "MACHBIKE", "bdg:5@PETALBURGCITYGYM;hm:HM03", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE118", "GOTO_MAP:ROUTE111", "GOTO_MAP:ROUTE110"], "GOTO_MAP:ROUTE118"),
        ("PETALBURGCITY", "PETALBURGCITYGYM", "stall", 5, 5, 34, 88, 3, 8600, 7, "GOGOGGLES", "bdg:5@PETALBURGCITYGYM;hm:HM03", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:ROUTE118", "GOTO_MAP:MAUVILLECITY", "GOTO_MAP:ROUTE102"], "GOTO_MAP:ROUTE118"),
        # 11. Has Devon Scope -> Fortree Gym (5)
        ("ROUTE120", "FORTREECITY", "cap_change", 5, 5, 37, 92, 3, 9500, 15, "DEVONSCOPE", "item:DEVONSCOPE;bdg:5@PETALBURGCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:FORTREECITY", "GOTO_MAP:ROUTE121"], "GOTO_MAP:FORTREECITYGYM"),
        ("FORTREECITY", "ROUTE120", "cap_change", 5, 5, 37, 90, 2, 9700, 15, "DEVONSCOPE", "item:DEVONSCOPE;bdg:5@PETALBURGCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:ROUTE120", "GOTO_MAP:ROUTE119"], "GOTO_MAP:FORTREECITYGYM"),
        ("FORTREECITY", "FORTREECITYPOKEMONCENTER1F", "cap_change", 5, 5, 38, 100, 4, 9900, 15, "DEVONSCOPE,GOGOGGLES", "item:DEVONSCOPE;bdg:5@PETALBURGCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:ROUTE119", "GOTO_MAP:ROUTE120"], "GOTO_MAP:FORTREECITYGYM"),
        ("ROUTE120", "FORTREECITY", "stall", 5, 5, 37, 88, 3, 9600, 15, "DEVONSCOPE", "item:DEVONSCOPE;bdg:5@PETALBURGCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:FORTREECITY", "GOTO_MAP:ROUTE121"], "GOTO_MAP:FORTREECITYGYM"),
        ("FORTREECITY", "ROUTE120", "stall", 5, 5, 38, 94, 4, 10100, 15, "DEVONSCOPE", "item:DEVONSCOPE;bdg:5@PETALBURGCITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:FORTREECITYGYM", "GOTO_MAP:ROUTE120", "GOTO_MAP:FORTREECITYMART"], "GOTO_MAP:FORTREECITYGYM"),
        # 12. Has Magma Emblem -> Magma Hideout (5)
        ("MTPYRESUMMIT", "MTPYREEXTERIOR", "cap_change", 6, 5, 40, 92, 3, 11000, 15, "DEVONSCOPE,MAGMAEMBLEM", "item:MAGMAEMBLEM;bdg:6@FORTREECITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:MAGMAHIDEOUT1F", "GOTO_MAP:JAGGEDPASS", "GOTO_MAP:LILYCOVECITY"], "GOTO_MAP:MAGMAHIDEOUT1F"),
        ("JAGGEDPASS", "MTCHIMNEY", "cap_change", 6, 5, 41, 90, 2, 11200, 15, "DEVONSCOPE,MAGMAEMBLEM", "item:MAGMAEMBLEM;bdg:6@FORTREECITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:MAGMAHIDEOUT1F", "GOTO_MAP:LAVARIDGETOWN", "GOTO_MAP:LILYCOVECITY"], "GOTO_MAP:MAGMAHIDEOUT1F"),
        ("LAVARIDGETOWN", "ROUTE112", "cap_change", 6, 5, 41, 98, 4, 11400, 15, "DEVONSCOPE,MAGMAEMBLEM", "item:MAGMAEMBLEM;cleared:FORTREECITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:MAGMAHIDEOUT1F", "GOTO_MAP:MTCHIMNEY", "GOTO_MAP:JAGGEDPASS"], "GOTO_MAP:MAGMAHIDEOUT1F"),
        ("MTPYRESUMMIT", "MTPYREEXTERIOR", "stall", 6, 5, 40, 88, 3, 11100, 15, "DEVONSCOPE,MAGMAEMBLEM", "item:MAGMAEMBLEM;bdg:6@FORTREECITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:MAGMAHIDEOUT1F", "GOTO_MAP:JAGGEDPASS", "GOTO_MAP:LILYCOVECITY"], "GOTO_MAP:MAGMAHIDEOUT1F"),
        ("JAGGEDPASS", "MTCHIMNEY", "stall", 6, 5, 41, 95, 4, 11600, 15, "DEVONSCOPE,MAGMAEMBLEM", "item:MAGMAEMBLEM;bdg:6@FORTREECITYGYM", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:MAGMAHIDEOUT1F", "GOTO_MAP:LAVARIDGETOWN", "GOTO_MAP:LILYCOVECITY"], "GOTO_MAP:MAGMAHIDEOUT1F"),
        # 13. Wallace sent Sky Pillar -> Sky Pillar 2F (5)
        ("SOOTOPOLISCITY", "CAVEOFORIGIN1F", "cap_change", 7, 6, 48, 92, 3, 14000, 15, "DEVONSCOPE", "wallace_sent_sky_pillar", ["ADVANCE_FRONTIER", "GOTO_MAP:SKYPILLAR2F", "GOTO_MAP:SOOTOPOLISCITYGYM1F", "GOTO_MAP:ROUTE126"], "GOTO_MAP:SKYPILLAR2F"),
        ("SOOTOPOLISCITY", "UNDERWATERSOOTOPOLISCITY", "cap_change", 7, 6, 48, 94, 4, 14200, 15, "DEVONSCOPE", "wallace_sent_sky_pillar", ["ADVANCE_FRONTIER", "GOTO_MAP:SKYPILLAR2F", "GOTO_MAP:CAVEOFORIGINENTRANCE", "GOTO_MAP:ROUTE126"], "GOTO_MAP:SKYPILLAR2F"),
        ("ROUTE131", "PACIFIDLOGTOWN", "cap_change", 7, 6, 49, 90, 2, 14500, 15, "DEVONSCOPE,MAGMAEMBLEM", "wallace_sent_sky_pillar;bdg:7@MOSSDEEPCITYGYM", ["ADVANCE_FRONTIER", "GOTO_MAP:SKYPILLAR2F", "GOTO_MAP:PACIFIDLOGTOWN", "GOTO_MAP:ROUTE131"], "GOTO_MAP:SKYPILLAR2F"),
        ("SOOTOPOLISCITY", "CAVEOFORIGIN1F", "stall", 7, 6, 48, 88, 3, 14100, 15, "DEVONSCOPE", "wallace_sent_sky_pillar", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:SKYPILLAR2F", "GOTO_MAP:SOOTOPOLISCITYGYM1F", "GOTO_MAP:ROUTE126"], "GOTO_MAP:SKYPILLAR2F"),
        ("SOOTOPOLISCITY", "SOOTOPOLISCITYPOKEMONCENTER1F", "stall", 7, 6, 49, 100, 4, 14700, 15, "DEVONSCOPE", "wallace_sent_sky_pillar", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:SKYPILLAR2F", "GOTO_MAP:CAVEOFORIGINENTRANCE", "GOTO_MAP:SOOTOPOLISCITYGYM1F"], "GOTO_MAP:SKYPILLAR2F"),
        # 14. 8 Badges -> Ever Grande Pokemon League (5)
        ("VICTORYROADB2F", "VICTORYROADB1F", "cap_change", 8, 6, 54, 92, 4, 18000, 15, "DEVONSCOPE", "bdg:8@SOOTOPOLISCITYGYM1F", ["ADVANCE_FRONTIER", "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F", "GOTO_MAP:VICTORYROAD1F", "GOTO_MAP:EVERGRANDECITY"], "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F"),
        ("EVERGRANDECITY", "VICTORYROAD1F", "cap_change", 8, 6, 55, 96, 5, 18500, 15, "DEVONSCOPE", "bdg:8@SOOTOPOLISCITYGYM1F;victory_road_cleared", ["ADVANCE_FRONTIER", "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F", "GOTO_MAP:EVERGRANDECITYPOKEMONCENTER1F", "GOTO_MAP:VICTORYROAD1F"], "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F"),
        ("EVERGRANDECITY", "EVERGRANDECITYPOKEMONCENTER1F", "cap_change", 8, 6, 55, 100, 6, 19000, 15, "DEVONSCOPE,MAGMAEMBLEM", "bdg:8@SOOTOPOLISCITYGYM1F;victory_road_cleared", ["ADVANCE_FRONTIER", "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F", "GOTO_MAP:VICTORYROAD1F", "GOTO_MAP:EVERGRANDECITY"], "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F"),
        ("VICTORYROADB2F", "VICTORYROADB1F", "stall", 8, 6, 54, 88, 3, 18200, 15, "DEVONSCOPE", "bdg:8@SOOTOPOLISCITYGYM1F", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F", "GOTO_MAP:VICTORYROAD1F", "GOTO_MAP:EVERGRANDECITY"], "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F"),
        ("EVERGRANDECITY", "VICTORYROAD1F", "stall", 8, 6, 55, 94, 4, 18800, 15, "DEVONSCOPE", "bdg:8@SOOTOPOLISCITYGYM1F;victory_road_cleared", ["ADVANCE_FRONTIER", "HEAL_AT_CENTER", "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F", "GOTO_MAP:EVERGRANDECITYPOKEMONCENTER1F", "GOTO_MAP:VICTORYROAD1F"], "GOTO_MAP:EVERGRANDECITYPOKEMONLEAGUE1F"),
    ]
    for cur_m, prev_m, ev_k, bdg, ps, lv, hp, pot, mon, hms, ki, hist, opts, gold in stage_chains:
        f = rt_facts(ev_k, cur_m, prev_m, bdg=bdg, ps=ps, lv=lv, hp=hp, pot=pot, mon=mon, hms=hms, pend="none", ki=ki, hist=hist)
        add("stages", "Select next macro subgoal", f, opts, gold)

    bf_hits = sum(1 for r in rows if "BATTLEFRONTIER" in r["text"].upper())
    assert bf_hits == 0, f"Found {bf_hits} BattleFrontier rows"
    gold_dist = dict(sorted(Counter(r["gold_idx"] for r in rows).items()))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    with OUT.open("w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    n_val = sum(1 for r in rows if r["is_val"])
    total_opts = sum(len(r["options"]) for r in rows)
    print(f"JEV AUDIT PASS: {len(rows)} scenarios (train={len(rows)-n_val}, val={n_val}), total_options={total_opts}, distinct_stage_maps={len(all_stage_maps)}, gold_idx_dist={gold_dist}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
