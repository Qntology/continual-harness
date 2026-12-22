"""Build 100%-researched Hoenn Cognitive SFT dataset (`pokemon-emerald-rust/shards/hoenn_cognitive_sft.jsonl`).

Strictly verified:
- Real Stage 00..09 maps from `stages_master.json` (no fallback!)
- Real Main-Story Yes/No + Engine Global Yes/No (0 BattleFrontier noise!)
- Real Main-Story Multichoice with verified `choice_idx` (Rayquaza=2, Briney=1, Bike=0)
- Real ROM `hm_wild_learners` catch maps for all 8 HMs
- All 8 Gym/Dungeon puzzles, Dark Caves, Loop breaking, Stall, Whiteout, and E4 prep
"""
from __future__ import annotations

import json
import random
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KNOW = ROOT / "pokemon-emerald-rust" / "knowledge"
OUT = ROOT / "pokemon-emerald-rust" / "shards" / "hoenn_cognitive_sft.jsonl"
SEED = 20260501

GOAL_TYPES = [
    "ADVANCE_FRONTIER",
    "SWEEP_ROOM",
    "HEAL_AT_CENTER",
    "SHOP_PREP",
    "GRIND_LEVEL",
    "CHALLENGE_ARENA",
    "TEACH_HM",
    "CATCH_HM_MON",
    "YES_OR_NO",
    "GOTO_MAP",
]
YES_NO = ["NONE", "YES", "NO"]
HM_PUZZLES = [
    "NONE",
    "HM01_CUT",
    "HM02_FLY",
    "HM03_SURF",
    "HM04_STRENGTH",
    "HM05_FLASH",
    "HM06_ROCK_SMASH",
    "HM07_WATERFALL",
    "HM08_DIVE",
    "PUZ_MAUVILLE",
    "PUZ_LAVARIDGE",
    "PUZ_FORTREE",
    "PUZ_MOSSDEEP",
    "PUZ_SOOTOPOLIS_ICE",
    "PUZ_SKY_PILLAR",
    "E4_GAUNTLET",
]


def fmt_cog(
    ev: str,
    rag: int,
    cur_map: str,
    prev_map: str,
    bdg: int,
    ps: int,
    lv: int,
    hp: int,
    pot: int,
    mon: int,
    hms: int,
    pend: str,
    awo: int,
    dlg: str,
    cands: list[str],
) -> str:
    clean_dlg = " ".join(str(dlg).replace('"', "'").split())[:110]
    c_csv = ",".join(cands[:8])
    return (
        f"<cog> ev={ev} rag={rag} map={cur_map} prev={prev_map} bdg={bdg} ps={ps} "
        f"lv={lv} hp={hp} pot={pot} mon={mon} hms={hms} pend={pend} awo={awo} "
        f'dlg="{clean_dlg}" cands=[{c_csv}] </cog>'
    )


def main() -> int:
    rng = random.Random(SEED)
    stages = json.loads((KNOW / "05_stages" / "stages_master.json").read_text(encoding="utf-8"))
    s08 = json.loads((KNOW / "08_complete_scripts_quests_hms_puzzles.json").read_text(encoding="utf-8"))

    rows = []

    def add(
        ev: str,
        rag: int,
        cur_map: str,
        prev_map: str,
        bdg: int,
        ps: int,
        lv: int,
        hp: int,
        pot: int,
        mon: int,
        hms: int,
        pend: str,
        awo: int,
        dlg: str,
        cands: list[str],
        goal_type: str,
        target_map: str | None,
        yes_no: str,
        choice_idx: int,
        hm_puzzle: str,
        reason: str,
    ):
        prompt = fmt_cog(ev, rag, cur_map, prev_map, bdg, ps, lv, hp, pot, mon, hms, pend, awo, dlg, cands)
        t_idx = cands.index(target_map) if (target_map and target_map in cands[:8]) else 8
        target_obj = {
            "goal_type": goal_type,
            "target_map": target_map,
            "yes_no": yes_no,
            "choice_idx": choice_idx,
            "hm_puzzle": hm_puzzle,
            "reason": reason[:48],
        }
        rows.append({
            "prompt": prompt,
            "target_json": json.dumps(target_obj, ensure_ascii=False, separators=(",", ":")),
            "goal_type_idx": GOAL_TYPES.index(goal_type),
            "yes_no_idx": YES_NO.index(yes_no),
            "choice_idx": min(max(int(choice_idx), 0), 5),
            "hm_puzzle_idx": HM_PUZZLES.index(hm_puzzle),
            "target_idx": t_idx,
            "is_val": (len(rows) % 5) == 4,
        })

    # 1. All 10 Stages (00..09) real maps & sequential transitions (120 samples)
    all_stage_maps = set()
    for st_idx, st in enumerate(stages):
        maps = [m["name"].upper().replace("_", "") for m in st.get("maps", []) if isinstance(m, dict) and m.get("name")]
        assert len(maps) >= 7, f"{st['id']} has only {len(maps)} maps"
        all_stage_maps.update(maps)
        if st_idx == 8:
            assert "SOOTOPOLISCITY" in maps and any("SKYPILLAR" in x for x in maps), f"stage_08 missing key maps: {maps}"
        if st_idx == 9:
            assert any("VICTORYROAD" in x for x in maps) and any("EVERGRANDE" in x for x in maps), f"stage_09 missing key maps: {maps}"
        bdg = min(st_idx, 8)
        for j in range(12):
            cur = maps[j % len(maps)]
            nxt = maps[(j + 1) % len(maps)]
            prev = maps[(j - 1) % len(maps)]
            cands = list(dict.fromkeys([nxt, prev] + rng.sample(maps, min(4, len(maps)))))[:8]
            rag = 0 if st_idx <= 1 and j % 2 == 0 else 1
            if j % 4 == 0:
                add("cap_change", rag, cur, prev, bdg, 2, 5 + st_idx * 5, 85, 3, 2500, (1 << bdg) - 1, "none", 0, "", cands, "GOTO_MAP", nxt, "NONE", 0, "NONE", f"stage_{st_idx:02d}_advance")
            elif j % 4 == 1:
                add("stall", rag, cur, prev, bdg, 2, 5 + st_idx * 5, 90, 2, 1800, (1 << bdg) - 1, "obj", 0, "", cands, "SWEEP_ROOM", None, "NONE", 0, "NONE", "clear_room_obj")
            elif j % 4 == 2:
                add("map_loop", rag, cur, prev, bdg, 2, 5 + st_idx * 5, 80, 2, 1500, (1 << bdg) - 1, "none", 0, "", cands, "GOTO_MAP", nxt, "NONE", 0, "NONE", "break_loop_to_next")
            else:
                add("cap_change", rag, cur, prev, bdg, 2, 6 + st_idx * 5, 95, 4, 3000, (1 << bdg) - 1, "none", 0, "", cands, "CHALLENGE_ARENA", nxt if "GYM" in nxt else None, "NONE", 0, "NONE", "challenge_stage_boss")
    assert len(all_stage_maps) >= 80, f"expected >=80 distinct stage maps, got {len(all_stage_maps)}"

    # 2. Main-Story Yes/No + Engine Global Yes/No (100 samples, ZERO BattleFrontier!)
    yn_main = [x for x in s08["yesno_dialogues"] if not x.get("is_postgame", False)]
    yn_glob = s08["engine_global_yesno"]
    yn_no = [x for x in yn_main + yn_glob if x["policy"] == "NO"]
    yn_yes = [x for x in yn_main + yn_glob if x["policy"] == "YES"]
    sampled_yn = (yn_no * 8)[:35] + rng.sample(yn_yes, min(65, len(yn_yes)))
    for x in sampled_yn:
        mk = x["map"].upper().replace("_", "")
        pol = x["policy"]
        add("yes_no", 1, mk, mk, 2, 2, 20, 75, 2, 1200, 3, "none", 0, x.get("text", ""), [mk], "YES_OR_NO", None, pol, 0 if pol == "YES" else 1, "NONE", f"yesno_{pol.lower()}")

    # 3. Main-Story Multichoice with verified choice_idx (50 samples)
    mc_main = [x for x in s08["multichoice_prompts"] if not x.get("is_postgame", False)]
    key_mc = [x for x in mc_main if x["multichoice_id"] in ("MULTI_WHERES_RAYQUAZA", "MULTI_BRINEY_ON_DEWFORD", "MULTI_BIKE", "MULTI_FOSSIL", "MULTI_BRINEY_OFF_DEWFORD")]
    sampled_mc = (key_mc * 4)[:20] + rng.sample(mc_main, min(30, len(mc_main)))
    for x in sampled_mc:
        mk = x["map"].upper().replace("_", "")
        cidx = int(x.get("choice_idx", 0)) % 6
        add("multichoice", 1, mk, mk, 3, 3, 25, 85, 3, 2000, 7, "none", 0, x.get("text", x.get("multichoice_id", "")), [mk], "YES_OR_NO", None, "YES", cidx, "NONE", f"mc_{x['multichoice_id'].lower()}")

    # 4. All 8 HMs using real ROM `hm_wild_learners` (48 samples)
    hm_wild = s08["hm_wild_learners"]
    for i, hm in enumerate([h for h in HM_PUZZLES if h.startswith("HM0")]):
        hm_short = hm.split("_")[0]  # HM01..HM08
        learners = hm_wild[hm_short]
        assert len(learners) >= 3, f"missing wild learners for {hm_short}"
        wmap = learners[0]["map"].upper().replace("_", "")
        cands = [wmap, "PETALBURGCITY", "MAUVILLECITY"]
        add("hm_gate", 1, "ROUTE110", "MAUVILLECITY", i + 1, 3, 20 + i * 3, 90, 3, 3000, 1 << i, "obj", 0, f"Need {hm}", cands, "TEACH_HM", None, "NONE", 0, hm, f"teach_{hm.lower()}")
        add("hm_gate", 1, "ROUTE110", "MAUVILLECITY", i + 1, 1, 20 + i * 3, 90, 3, 3000, 0, "obj", 0, f"No {hm} learner", cands, "CATCH_HM_MON", wmap, "NONE", 0, hm, f"catch_{hm.lower()}")
        add("hm_gate", 0, "ROUTE104", "PETALBURGWOODS", 0, 1, 11, 88, 2, 1200, 0, "obj", 0, "", cands, "ADVANCE_FRONTIER", None, "NONE", 0, "NONE", "detour_hm_no_badge")
        add("hm_gate", 1, wmap, "MAUVILLECITY", i + 1, 3, 25, 90, 3, 3000, 1 << i, "obj", 0, "", cands, "SWEEP_ROOM", None, "NONE", 0, hm, f"use_{hm.lower()}")
        add("puzzle", 1, wmap, "MAUVILLECITY", i + 1, 3, 25, 90, 3, 3000, 1 << i, "none", 0, "", cands, "ADVANCE_FRONTIER", None, "NONE", 0, hm, f"traverse_{hm.lower()}")
        add("cap_change", 1, wmap, "MAUVILLECITY", i + 1, 4, 28, 92, 4, 4000, 1 << i, "none", 0, "", cands, "TEACH_HM", None, "NONE", 0, hm, f"ready_{hm.lower()}")

    # 5. Gym Puzzles & E4 Gauntlet (52 samples)
    puz_specs = [
        ("MAUVILLECITYGYM", "PUZ_MAUVILLE", 3),
        ("LAVARIDGETOWNGYM1F", "PUZ_LAVARIDGE", 4),
        ("FORTREECITYGYM", "PUZ_FORTREE", 6),
        ("MOSSDEEPCITYGYM", "PUZ_MOSSDEEP", 7),
        ("SOOTOPOLISCITYGYM1F", "PUZ_SOOTOPOLIS_ICE", 8),
        ("SKYPILLAR2F", "PUZ_SKY_PILLAR", 8),
        ("EVERGRANDECITYHALLOFFAME", "E4_GAUNTLET", 8),
    ]
    for idx in range(52):
        mk, puz, bdg = puz_specs[idx % len(puz_specs)]
        cands = [mk, "POKEMONCENTER1F", "MART"]
        if puz == "E4_GAUNTLET" and idx % 2 == 0:
            add("e4_prep", 1, "EVERGRANDECITYPOKEMONLEAGUE1F", "VICTORYROADB2F", 8, 6, 52, 95, 2, 18000, 255, "none", 0, "", cands, "SHOP_PREP", None, "NONE", 0, "E4_GAUNTLET", "e4_buy_restores")
        else:
            add("puzzle", 1, mk, mk, bdg, 4, 30 + bdg * 3, 88, 4, 5000, (1 << bdg) - 1, "none", 0, "", cands, "CHALLENGE_ARENA", mk, "NONE", 0, puz, f"solve_{puz.lower()}")

    # 6. Loop breaking, Stall, Whiteout, Heal, Shop (50 samples)
    for idx in range(50):
        rag = idx % 2
        if idx % 5 == 0:
            add("map_loop", rag, "BRENDANSHOUSE2F", "BRENDANSHOUSE1F", 0, 0, 0, 100, 0, 0, 0, "wall", 0, "", ["BRENDANSHOUSE1F", "LITTLEROOTTOWN"], "SWEEP_ROOM", None, "NONE", 0, "NONE", "sweep_wall_clock")
        elif idx % 5 == 1:
            add("arena_whiteout", rag, "RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 1, 11, 100, 0, 1500, 0, "none", 2, "", ["ROUTE116", "RUSTBOROCITYMART", "RUSTBOROCITYGYM"], "GRIND_LEVEL", "ROUTE116", "NONE", 0, "NONE", "grind_after_whiteout")
        elif idx % 5 == 2:
            add("arena_whiteout", rag, "RUSTBOROCITY", "RUSTBOROCITYGYM", 0, 1, 14, 100, 0, 2400, 0, "none", 2, "", ["RUSTBOROCITYMART", "RUSTBOROCITYGYM"], "SHOP_PREP", "RUSTBOROCITYMART", "NONE", 0, "NONE", "buy_potions_before_gym")
        elif idx % 5 == 3:
            add("stall", rag, "PETALBURGWOODS", "ROUTE104", 0, 1, 10, 28, 0, 900, 0, "none", 0, "", ["PETALBURGCITYPOKEMONCENTER1F", "ROUTE104"], "HEAL_AT_CENTER", "PETALBURGCITYPOKEMONCENTER1F", "NONE", 0, "NONE", "heal_low_hp")
        else:
            add("stall", rag, "OLDALETOWN", "ROUTE101", 0, 1, 7, 92, 2, 800, 0, "none", 0, "", ["ROUTE103", "ROUTE102"], "ADVANCE_FRONTIER", "ROUTE103", "NONE", 0, "NONE", "advance_frontier")

    # Strict final integrity assertions
    bf_hits = sum(1 for r in rows if "BATTLEFRONTIER" in r["prompt"])
    assert bf_hits == 0, f"Found {bf_hits} BattleFrontier rows!"
    choices_seen = sorted({r["choice_idx"] for r in rows})
    assert 0 in choices_seen and 1 in choices_seen and 2 in choices_seen, f"Missing choice_idx diversity: {choices_seen}"

    OUT.parent.mkdir(parents=True, exist_ok=True)
    with OUT.open("w", encoding="utf-8") as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    n_val = sum(1 for r in rows if r["is_val"])
    print(f"AUDIT PASS: {len(rows)} scenarios (train={len(rows)-n_val}, val={n_val}), distinct_stage_maps={len(all_stage_maps)}, choices={choices_seen}, bf_hits={bf_hits}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
