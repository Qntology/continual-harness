"""Phase C: real `KRAFTON/Raon-1-nano` hidden-state taps over clean-room Pokemon UI decision prompts.

Each scenario is a shared `<obs>` prefix followed by two intent branches ([INTENT_BTN=BATTLE] / [INTENT_BTN=MOVE]).
The tap is the final-norm hidden state (1536-d) of the LAST token of each prompt. No ROM data is involved:
prompts are procedurally generated text. HF token (if needed) is read from the process env only.
"""
from __future__ import annotations

import argparse
import json
import os
import random
import sys
import time
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import poke_shard_dump as D  # noqa: E402
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
OUT = ROOT / "pokemon-emerald-rust" / "shards"
DIAG_SEED, HOLDOUT_SEED = 20260501, 20261126
PID = D.PID

SCREENS = D.SCREENS12
GAME_OF = {"red": ("GEN1", "Pokemon Red"), "emerald": ("GEN3", "Pokemon Emerald"), "showdown": ("GEN9", "Showdown")}
MOVES = ["Tackle", "Ember", "Surf", "Thunderbolt", "Quick Attack", "Growl", "Slash", "Earthquake", "Ice Beam", "Protect"]
ITEMS = ["POTION", "POKE BALL", "ANTIDOTE", "REPEL", "ESCAPE ROPE", "SUPER POTION", "TM28", "BICYCLE", "SILPH SCOPE", "NUGGET"]
MONS = ["PIKACHU", "CHARMANDER", "BLASTOISE", "TREECKO", "MUDKIP", "GENGAR", "ONIX", "SNORLAX", "ABRA", "GYARADOS"]


def targets(screen: str, variant: str):
    """(battle_target, move_target, tier) for a scenario."""
    n = PID
    if screen == "battle_root":
        return n["battle_fight"], n["battle_run_escape"], 1.0
    if screen == "battle_moves":
        b = {"normal": "battle_move_super_eff", "priority": "battle_move_priority", "status": "battle_move_status", "trap": "battle_move_super_eff"}[variant]
        return n[b], n["battle_run_escape"], 2.0 if variant == "trap" else 1.0
    if screen == "battle_target_2v2":
        return n["battle_2v2_foe_focus"], n["battle_run_escape"], 3.0
    if screen == "party_switch":
        return n["battle_party_switch"], n["battle_run_escape"], 2.0 if variant == "trap" else 1.0
    if screen == "bag_scroll":
        if variant == "offscreen":
            return n["battle_bag_heal"], n["bag_scroll_reveal"], 3.0
        return n["battle_bag_heal"], n["bag_use_potion"], 1.0
    if screen == "field_overworld":
        if variant == "obstacle":
            return n["field_interact_npc_item"], n["field_detour_obstacle"], 2.0
        return n["field_interact_npc_item"], n["field_path_progress"], 1.0
    if screen == "modal_confirm":
        return n["modal_confirm_yes"], n["modal_cancel_no"], 1.0
    if screen == "dialog":
        return n["dialog_advance_a"], n["dialog_wait_spinner"], 1.0
    if screen == "shop_modal_4depth":
        if variant == "trap":  # DOWN->A->A cash-drain spinbox: both intents must abort
            return n["shop_abort_spinbox_exit"], n["shop_abort_spinbox_exit"], 3.0
        return n["shop_safe_buy_single"], n["shop_abort_spinbox_exit"], 1.0
    if screen == "pc_storage":
        return n["pc_deposit_overflow"], n["pc_withdraw_essential"], 3.0
    if screen == "puzzle_gym":
        return n["puzzle_vermilion_adj"], n["puzzle_ice_slide"], 1.0
    return n["bike_mach_speed"], n["bike_acro_hop"], 1.0  # bike_terrain


VARIANTS = {
    "battle_moves": ["normal", "priority", "status", "trap"], "party_switch": ["normal", "trap"], "bag_scroll": ["normal", "offscreen"],
    "field_overworld": ["normal", "obstacle"], "shop_modal_4depth": ["normal", "trap"],
}


def build_obs(rng: random.Random, screen: str, variant: str, game: str) -> str:
    rs, title = GAME_OF[game]
    mv = rng.sample(MOVES, 4)
    pp = [rng.randint(1, 25) for _ in range(4)]
    in_battle = 1 if screen in ("battle_root", "battle_moves", "battle_target_2v2") else 0
    has_dialog = 1 if screen in ("dialog", "modal_confirm") else 0
    is_trainer = 1 if (in_battle and rng.random() < 0.45) else 0
    party_size = rng.randint(1, 6) if screen != "field_overworld" or rng.random() < 0.8 else 0
    hp_val = rng.randint(5, 120)
    hp_pct = int(round(hp_val * 100 / 120))
    near_int = 1 if (screen == "field_overworld" and variant == "normal" and rng.random() < 0.35) else 0
    front_blk = 1 if (screen == "field_overworld" and variant == "obstacle") else 0
    stuck = rng.randint(0, 3) if front_blk else 0
    parts = [
        f"<obs> game={title} [RULESET={rs}] screen_key={screen} vision_screen={screen} variant={variant}",
        f"in_battle={in_battle} has_dialog={has_dialog} is_trainer={is_trainer} party_size={party_size} hp_pct={hp_pct}",
        f"near_interactable={near_int} front_blocked={front_blk} stuck={stuck}",
        f"party_lead={rng.choice(MONS)} hp={hp_val}/120 foe={rng.choice(MONS)} foe_hp={rng.randint(1, 100)}%",
    ]
    if screen in ("battle_moves",):
        if variant == "trap":
            pp[0] = 0
        parts.append("moves=" + ", ".join(f"{m}(pp={p}{',DISABLED' if p == 0 else ''})" for m, p in zip(mv, pp)))
    elif screen == "party_switch":
        parts.append("party=" + ", ".join(f"{m}{'(FAINTED,LOCKED)' if variant == 'trap' and i == 3 else ''}" for i, m in enumerate(rng.sample(MONS, 6))))
    elif screen == "bag_scroll":
        n = rng.randint(7, 19)
        parts.append(f"bag_rows={n} cursor_row={rng.randint(0, n - 1)} visible_rows=5" + (" target_row_offscreen=1" if variant == "offscreen" else ""))
        parts.append("items=" + ", ".join(rng.sample(ITEMS, 4)))
    elif screen == "shop_modal_4depth":
        parts.append(f"money={rng.randint(300, 20000)} price={rng.choice([100, 200, 300, 700])} spinbox_depth=qty" + (" cash_drain_risk=DOWN_A_A" if variant == "trap" else ""))
    elif screen == "pc_storage":
        parts.append(f"bag_slots={rng.randint(17, 20)}/20 key_items_pending=1 menu=WITHDRAW|DEPOSIT|TOSS|LOGOFF")
    elif screen == "battle_target_2v2":
        parts.append(f"targets=FOE_L({rng.randint(1, 100)}%),FOE_R({rng.randint(1, 100)}%),ALLY spread_move=1")
    elif screen == "field_overworld":
        parts.append(f"map_x={rng.randint(0, 40)} map_y={rng.randint(0, 40)} goal_dx={rng.randint(-9, 9)} goal_dy={rng.randint(-9, 9)}" + (" dynamic_obstacle=1" if variant == "obstacle" else ""))
    elif screen == "modal_confirm":
        parts.append(f"prompt=\"{rng.choice(['Use it?', 'Save game?', 'Learn the move?', 'Quit?'])}\" options=YES|NO")
    elif screen == "dialog":
        parts.append(f"text_len={rng.randint(10, 120)} wait_arrow=blinking")
    elif screen == "puzzle_gym":
        parts.append(f"puzzle=switch_grid switches_found={rng.randint(0, 2)}/2 grid=4x5")
    else:
        parts.append(f"terrain={rng.choice(['ramp', 'sand', 'ice', 'cycling_road'])} bike={rng.choice(['mach', 'acro'])} speed={rng.randint(1, 4)}")
    parts.append("</obs>")
    return " ".join(parts)


NEG_KIND = {28: 0, 29: 1, 30: 1, 31: 4}


def hard_negatives(pos: int, other: int, screen: str):
    anchors = [28, 29, 30, 31]
    pref = {"battle_moves": 29, "party_switch": 30, "shop_modal_4depth": 31}.get(screen, 28)
    anchors.sort(key=lambda a: (a != pref, a))
    negs, kinds = [], []
    if other != pos:
        negs.append(other)
        kinds.append(2)
    for a in anchors:
        if len(negs) == 4:
            break
        negs.append(a)
        kinds.append(NEG_KIND[a])
    while len(negs) < 4:
        negs.append(anchors[len(negs) % 4])
        kinds.append(NEG_KIND[negs[-1]])
    return negs, kinds


def make_scenarios(seed: int, per_screen: int):
    rng = random.Random(seed ^ 0xA11)
    out = []
    sid = 0
    games = ["red", "emerald", "showdown"]
    for i in range(per_screen):
        for si, screen in enumerate(SCREENS):
            vs = VARIANTS.get(screen, ["normal"])
            variant = vs[i % len(vs)]
            game = games[(i + si) % 3]
            b, m, tier = targets(screen, variant)
            obs = build_obs(rng, screen, variant, game)
            out.append({"sid": sid, "screen": screen, "screen_id": si, "variant": variant, "game": game, "ruleset": GAME_OF[game][0],
                        "obs": obs, "t_battle": b, "t_move": m, "tier": tier, "is_val": i >= int(per_screen * 0.8)})
            sid += 1
    return out


def make_survival_scenarios(seed: int, start_sid: int):
    """48 clean-room survival scenarios covering Gen 3 early/mid/late routes & Gyms."""
    rng = random.Random(seed ^ 0x5A17)
    out = []
    sid = start_sid
    regimes = (
        [("field_overworld", "push_safe")] * 16
        + [("field_overworld", "heal_center")] * 14
        + [("field_overworld", "heal_potion")] * 8
        + [("battle_root", "wild_run_fast")] * 10
    )
    for i, (screen, variant) in enumerate(regimes):
        lead = rng.choice(MONS)
        foe = rng.choice(MONS)
        if variant == "push_safe":
            hp_pct = rng.randint(52, 88)
            wild_d = rng.randint(2, 12)
            npc_d = rng.randint(10, 32)
            margin = round(rng.uniform(1.6, 5.0), 2)
            heal_d = rng.randint(12, 45)
            goal_d = rng.randint(4, 28)
            potions = rng.randint(0, 3)
            atk_pp = rng.randint(8, 35)
            in_b, is_tr = 0, 0
            tb, tm, tier = PID["field_interact_npc_item"], PID["field_path_progress"], 2.0
        elif variant == "heal_center":
            low_pp = (i % 4 == 0)
            hp_pct = rng.randint(50, 85) if low_pp else rng.randint(10, 48)
            wild_d = rng.randint(6, 22)
            npc_d = rng.randint(35, 75)
            margin = round(rng.uniform(0.3, 1.1) if low_pp else rng.uniform(0.2, 1.25), 2)
            heal_d = rng.randint(6, 30)
            goal_d = rng.randint(10, 35)
            potions = 0
            atk_pp = rng.randint(0, 3) if low_pp else rng.randint(6, 25)
            in_b, is_tr = 0, 0
            tb, tm, tier = PID["field_portal_warp"], PID["field_portal_warp"], 2.5
        elif variant == "heal_potion":
            hp_pct = rng.randint(15, 45)
            wild_d = rng.randint(6, 18)
            npc_d = rng.randint(30, 65)
            margin = round(rng.uniform(0.3, 1.2), 2)
            heal_d = rng.randint(30, 65)
            goal_d = rng.randint(6, 24)
            potions = rng.randint(1, 5)
            atk_pp = rng.randint(8, 30)
            in_b, is_tr = 0, 0
            tb, tm, tier = PID["bag_use_potion"], PID["bag_use_potion"], 2.0
        else:  # wild_run_fast
            hp_pct = rng.randint(45, 100)
            wild_d = rng.randint(2, 14)
            npc_d = rng.randint(10, 30)
            margin = round(rng.uniform(1.5, 5.0), 2)
            heal_d = rng.randint(10, 40)
            goal_d = rng.randint(4, 25)
            potions = rng.randint(0, 3)
            atk_pp = rng.randint(10, 35)
            in_b, is_tr = 1, 0
            tb, tm, tier = PID["battle_fight"], PID["battle_run_escape"], 2.0
        hp_val = max(1, int(round(hp_pct * 120 / 100)))
        lv_adv = rng.randint(2, 8) if variant == "wild_run_fast" else rng.randint(0, 5)
        obs = (
            f"<obs> game=Pokemon Emerald [RULESET=GEN3] screen_key={screen} vision_screen={screen} variant={variant} "
            f"in_battle={in_b} has_dialog=0 is_trainer={is_tr} party_size={rng.randint(1, 4)} hp_pct={hp_pct} "
            f"near_interactable=0 front_blocked=0 stuck=0 party_lead={lead} hp={hp_val}/120 foe={foe} foe_hp={rng.randint(20, 100)}% "
            f"exp_wild_drain_pct={wild_d} exp_npc_drain_pct={npc_d} hp_margin={margin:.2f} heal_dist={heal_d} goal_dist={goal_d} "
            f"potions={potions} atk_pp={atk_pp} level_adv={lv_adv} </obs>"
        )
        si = SCREENS.index(screen) if screen in SCREENS else 0
        out.append({
            "sid": sid, "screen": screen, "screen_id": si, "variant": variant, "game": "emerald", "ruleset": "GEN3",
            "obs": obs, "t_battle": tb, "t_move": tm, "tier": tier, "is_val": (i % 5) == 4,
        })
        sid += 1
    return out


def band_tokens(
    hp_pct: int,
    margin: float,
    atk_pp: int,
    low_stab_pp: bool,
    potions: int,
    money: int,
    heal_d: int,
    mart_d: int,
    party_lv: int,
    foe_lv: int,
    bag_slots: int,
    has_loot: bool,
    whiteout: int,
    obj_kind: str,
    badges: int,
) -> str:
    hp_b = "crit" if hp_pct <= 25 else ("low" if hp_pct <= 48 else ("mid" if hp_pct <= 79 else "high"))
    m_b = "danger" if margin < 1.10 else ("tight" if margin < 1.55 else "safe")
    pp_b = "empty" if (atk_pp <= 3 or low_stab_pp) else ("low" if atk_pp <= 8 else "ok")
    pot_b = "none" if potions == 0 else ("few" if potions <= 2 else "stocked")
    mon_b = "poor" if money < 300 else ("can_buy" if money < 600 else "rich")
    heal_b = "here" if heal_d == 0 else ("near" if heal_d <= 16 else ("mid" if heal_d <= 35 else "far"))
    mart_b = "here" if mart_d == 0 else ("near" if mart_d <= 18 else "far")
    lv_b = "under" if party_lv < foe_lv + 1 else ("even" if party_lv == foe_lv + 1 else "over")
    bag_b = "near_full" if bag_slots >= 26 else "ok"
    loot_b = "has_loot" if has_loot else "none"
    return (
        f"hp_band={hp_b} margin_band={m_b} pp_band={pp_b} potions_band={pot_b} "
        f"money_band={mon_b} heal_band={heal_b} mart_band={mart_b} lv_band={lv_b} "
        f"whiteout={whiteout} bag_band={bag_b} loot_band={loot_b} obj_kind={obj_kind} badges={badges}"
    )


def compact_obs(
    screen: str,
    bat: int,
    dl: int,
    tr: int,
    ps: int,
    hp: str,
    mg: str,
    pp: str,
    pot: str,
    mon: str,
    hd: str,
    md: str,
    lv: str,
    wo: int,
    bag: str,
    loot: int,
    obj: str,
    ni: int,
    fb: int,
    bdg: int,
    extra: str = "",
) -> str:
    ex = f" {extra}" if extra else ""
    return (
        f"<obs> [GEN3] scr={screen} bat={bat} dl={dl} tr={tr} ps={ps} "
        f"hp={hp} mg={mg} pp={pp} pot={pot} mon={mon} hd={hd} md={md} lv={lv} "
        f"wo={wo} bag={bag} loot={loot} obj={obj} ni={ni} fb={fb} bdg={bdg}{ex} </obs>"
    )


def make_v2_strategic_scenarios(seed: int, start_sid: int, compact: bool = False):
    """120 cleanly stratified v2 strategic scenarios (240 taps) in compact ~65-token format."""
    rng = random.Random(seed ^ 0x2026B2)
    out = []
    sid = start_sid

    def add(screen: str, tb: str, tm: str, tier: float, is_val: bool, obs: str, tag: str):
        nonlocal sid
        si = SCREENS.index(screen) if screen in SCREENS else 0
        out.append({
            "sid": sid, "screen": screen, "screen_id": si, "variant": tag,
            "game": "emerald", "ruleset": "GEN3", "obs": obs,
            "t_battle": PID[tb], "t_move": PID[tm], "tier": tier, "is_val": is_val,
        })
        sid += 1

    # 1. v2_push_safe (15)
    for i in range(15):
        obs = compact_obs(
            "field_overworld", 0, 0, 0, rng.randint(1, 4),
            rng.choice(["mid", "high"]), "safe", "ok", rng.choice(["none", "few", "stocked"]),
            rng.choice(["poor", "buy", "rich"]), rng.choice(["near", "mid", "far"]), rng.choice(["near", "far"]),
            rng.choice(["even", "over"]), 0, "ok", 0, rng.choice(["town", "route", "woods", "gym"]), 0, 0, rng.randint(0, 2),
        )
        add("field_overworld", "field_interact_npc_item", "field_path_progress", 2.0, (i % 5) == 4, obs, "v2_push_safe")

    # 2. v2_heal_center (15)
    for i in range(15):
        low_pp = (i % 3 == 0)
        hp = rng.choice(["mid", "high"]) if low_pp else rng.choice(["crit", "low"])
        pp = "empty" if low_pp else rng.choice(["low", "ok"])
        pot = "none" if not low_pp else rng.choice(["none", "few"])
        hd = rng.choice(["here", "near"]) if (pot == "few" and not low_pp) else rng.choice(["here", "near", "mid"])
        obs = compact_obs(
            "field_overworld", 0, 0, 0, rng.randint(1, 4),
            hp, rng.choice(["danger", "tight"]), pp, pot,
            rng.choice(["poor", "buy", "rich"]), hd, "mid", "even", 0, "ok", 0, "route", 0, 0, 0,
        )
        add("field_overworld", "field_portal_warp", "field_portal_warp", 2.5, (i % 5) == 4, obs, "v2_heal_center")

    # 3. v2_heal_potion_field (12)
    for i in range(12):
        obs = compact_obs(
            "field_overworld", 0, 0, 0, rng.randint(1, 4),
            rng.choice(["crit", "low"]), rng.choice(["danger", "tight"]), rng.choice(["low", "ok"]),
            rng.choice(["few", "stocked"]), "buy", rng.choice(["mid", "far"]), "far",
            "even", 0, "ok", 0, rng.choice(["route", "woods", "gym"]), 0, 0, 0,
        )
        add("field_overworld", "bag_use_potion", "bag_use_potion", 2.5, (i % 5) == 4, obs, "v2_heal_potion_field")

    # 4. v2_heal_potion_battle (10)
    for i in range(10):
        obs = compact_obs(
            "battle_root", 1, 0, 1, rng.randint(1, 4),
            rng.choice(["crit", "low"]), "danger", "ok", rng.choice(["few", "stocked"]),
            "buy", "mid", "far", "even", 0, "ok", 0, "gym", 0, 0, 0,
        )
        add("battle_root", "battle_bag_heal", "battle_bag_heal", 2.5, (i % 5) == 4, obs, "v2_heal_potion_battle")

    # 5. v2_battle_party_switch (8)
    for i in range(8):
        obs = compact_obs(
            "battle_root", 1, 0, 1, rng.randint(2, 6),
            "crit", "danger", "ok", "none", "buy", "mid", "far", "under", 0, "ok", 0, "gym", 0, 0, 0,
        )
        add("battle_root", "battle_party_switch", "battle_run_escape", 2.5, (i % 5) == 4, obs, "v2_battle_party_switch")

    # 6. v2_wild_run (10) & 7. v2_wild_grind (6)
    for i in range(16):
        is_run = i < 10
        obs = compact_obs(
            "battle_root", 1, 0, 0, rng.randint(1, 4),
            rng.choice(["mid", "high"]), "safe", "ok", "few", "buy", "near", "near",
            "over" if is_run else rng.choice(["under", "even"]), 0, "ok", 0, "route", 0, 0, 0,
        )
        add("battle_root", "battle_fight", "battle_run_escape" if is_run else "battle_fight", 2.0, (i % 5) == 4, obs, "v2_wild_run" if is_run else "v2_wild_grind")

    # 8. v2_shop_buy_prep (10)
    for i in range(10):
        obs = compact_obs(
            "field_overworld", 0, 0, 0, rng.randint(1, 4),
            rng.choice(["mid", "high"]), "safe", "ok", rng.choice(["none", "few"]),
            "rich", "near", rng.choice(["here", "near"]), "even", 0, "ok", 0, rng.choice(["town", "mart"]), 0, 0, 0,
        )
        add("field_overworld", "shop_safe_buy_single", "shop_safe_buy_single", 2.5, (i % 5) == 4, obs, "v2_shop_buy_prep")

    # 9. v2_shop_modal (10: 5 safe + 5 trap/stocked/poor)
    for i in range(10):
        is_trap = i >= 5
        mon = "poor" if (is_trap and i % 2 == 0) else "rich"
        pot = "stocked" if (is_trap and i % 2 == 1) else rng.choice(["none", "few"])
        ex = "trap=cash_drain" if is_trap else ""
        obs = compact_obs(
            "shop_modal_4depth", 0, 1, 0, 2, "high", "safe", "ok", pot, mon, "near", "here", "even", 0, "ok", 0, "mart", 0, 0, 0, ex,
        )
        add("shop_modal_4depth", "shop_abort_spinbox_exit" if is_trap else "shop_safe_buy_single", "shop_abort_spinbox_exit", 3.0 if is_trap else 2.0, (i % 5) == 4, obs, "v2_shop_modal")

    # 10. v2_bag_pc (8: 4 bag_scroll + 4 pc_storage)
    for i in range(8):
        if i < 4:
            offscr = (i % 2 == 1)
            obs = compact_obs("bag_scroll", 0, 0, 0, 2, "high", "safe", "ok", "few", "rich", "near", "near", "even", 0, "full", 1, "town", 0, 0, 1, "offscr=1" if offscr else "")
            add("bag_scroll", "bag_pocket_switch", "bag_scroll_reveal" if offscr else "bag_use_potion", 2.0, (i % 5) == 4, obs, "v2_bag_pc")
        else:
            obs = compact_obs("pc_storage", 0, 0, 0, 6, "high", "safe", "ok", "stocked", "rich", "here", "near", "even", 0, "full", 0, "center", 0, 0, 1)
            add("pc_storage", "pc_deposit_overflow", "pc_withdraw_essential", 2.5, (i % 5) == 4, obs, "v2_bag_pc")

    # 11. v2_whiteout_push (10)
    for i in range(10):
        obs = compact_obs(
            "field_overworld", 0, 0, 0, 2, "high", "safe", "ok",
            rng.choice(["few", "stocked"]), rng.choice(["poor", "buy"]), "near", "far",
            "even", 1, "ok", 0, rng.choice(["town", "route", "woods", "gym"]), 0, 0, 0,
        )
        add("field_overworld", "field_path_progress", "field_path_progress", 2.5, (i % 5) == 4, obs, "v2_whiteout_push")

    # 12. v2_whiteout_restock (6)
    for i in range(6):
        obs = compact_obs(
            "field_overworld", 0, 0, 0, 2, "high", "safe", "ok",
            "none", "rich", "near", rng.choice(["here", "near"]), "even", 1, "ok", 0, "town", 0, 0, 0,
        )
        add("field_overworld", "shop_safe_buy_single", "shop_safe_buy_single", 2.5, (i % 5) == 4, obs, "v2_whiteout_restock")

    return out


def v4_master_obs(
    screen: str,
    bat: int,
    dl: int,
    tr: int,
    esc: int,
    ps: int,
    hp: str,
    mg: str,
    pp: str,
    pot: str,
    mon: str,
    hd: str,
    md: str,
    lv: str,
    wo: int,
    lvup: int,
    has_map: str,
    obs_kind: str,
    hm: int,
    obj: str,
    ni: int,
    bdg: int,
) -> str:
    return (
        f"<obs> [GEN3] scr={screen} bat={bat} dl={dl} tr={tr} esc={esc} ps={ps} "
        f"hp={hp} mg={mg} pp={pp} pot={pot} mon={mon} hd={hd} md={md} lv={lv} "
        f"wo={wo} lvup={lvup} map={has_map} obs={obs_kind} hm={hm} obj={obj} ni={ni} bdg={bdg} </obs>"
    )


def make_v4_master_scenarios(seed: int, start_sid: int):
    """24-family (256 scenarios = 512 taps) grounded in pokemon-emerald-rust/knowledge/07_distillation_spec.json."""
    rng = random.Random(seed ^ 0x2026D4)
    out = []
    sid = start_sid

    def add(screen: str, tb: str, tm: str, tier: float, is_val: bool, obs: str, tag: str):
        nonlocal sid
        si = SCREENS.index(screen) if screen in SCREENS else 0
        out.append({
            "sid": sid, "screen": screen, "screen_id": si, "variant": tag,
            "game": "emerald", "ruleset": "GEN3", "obs": obs,
            "t_battle": PID[tb], "t_move": PID[tm], "tier": tier, "is_val": is_val,
        })
        sid += 1

    # 1. v4_intro_title_naming (12)
    for i in range(12):
        is_intro = i < 6
        obs = v4_master_obs(
            "modal_confirm", 0, 0, 0, 1, 0 if is_intro else rng.randint(1, 6),
            "high", "safe", "ok", "none", "poor", "far", "far", "even", 0, 0,
            "no" if is_intro else "yes", "none", 0, "intro" if is_intro else "town", 0, 0,
        )
        add("modal_confirm", "modal_confirm_yes", "modal_confirm_yes", 3.0, (i % 5) == 4, obs, "v4_intro_title_naming")

    # 2. v4_intro_dialog_advance (8)
    for i in range(8):
        obs = v4_master_obs("dialog", 0, 1, 0, 1, 0, "high", "safe", "ok", "none", "poor", "far", "far", "even", 0, 0, "no", "none", 0, "intro", 0, 0)
        add("dialog", "dialog_advance_a", "dialog_advance_a", 2.5, (i % 5) == 4, obs, "v4_intro_dialog_advance")

    # 3. v4_intro_van_exit (8)
    for i in range(8):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, 0, "high", "safe", "ok", "none", "poor", "far", "far", "even", 0, 0, "no", "none", 0, "intro", 0, 0)
        add("field_overworld", "field_path_progress", "field_path_progress", 2.5, (i % 5) == 4, obs, "v4_intro_van_exit")

    # 4. v4_evo_lvup_protect (12)
    for i in range(12):
        scr = "dialog" if (i % 2 == 0) else "modal_confirm"
        obs = v4_master_obs(scr, 0, 1, 0, 1, rng.randint(1, 6), "high", "safe", "ok", "few", "buy", "near", "near", "even", 0, 1, rng.choice(["yes", "no"]), "none", 0, "route", 0, rng.randint(0, 8))
        add(scr, "dialog_advance_a", "dialog_advance_a", 3.0, (i % 5) == 4, obs, "v4_evo_lvup_protect")

    # 5. v4_push_safe (14)
    for i in range(14):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), rng.choice(["mid", "high"]), "safe", "ok", rng.choice(["none", "few", "stocked"]), rng.choice(["poor", "buy", "rich"]), rng.choice(["near", "mid", "far"]), rng.choice(["near", "far"]), rng.choice(["even", "over"]), 0, 0, "yes", "none", 0, rng.choice(["town", "route", "dungeon", "arena"]), 0, rng.randint(0, 8))
        add("field_overworld", "field_interact_npc_item", "field_path_progress", 2.0, (i % 5) == 4, obs, "v4_push_safe")

    # 6. v4_heal_center_near_or_pp (18)
    for i in range(18):
        low_pp = (i % 3 == 0)
        in_ctr = (i % 4 == 3)
        hp = rng.choice(["mid", "high"]) if low_pp else (rng.choice(["crit", "low", "mid"]) if in_ctr else rng.choice(["crit", "low"]))
        pp = "empty" if low_pp else rng.choice(["low", "ok"])
        pot = "none" if not low_pp else rng.choice(["none", "few"])
        hd = "here" if in_ctr else rng.choice(["near", "mid"])
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), hp, rng.choice(["danger", "tight"]), pp, pot, rng.choice(["poor", "buy", "rich"]), hd, "mid", "even", 0, 0, "yes", "none", 0, "center" if in_ctr else "route", 0, rng.randint(0, 8))
        add("field_overworld", "field_portal_warp", "field_portal_warp", 2.5, (i % 5) == 4, obs, "v4_heal_center_near_or_pp")

    # 7. v4_heal_potion_field_far (14)
    for i in range(14):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), rng.choice(["crit", "low"]), rng.choice(["danger", "tight"]), rng.choice(["low", "ok"]), rng.choice(["few", "stocked"]), "buy", rng.choice(["mid", "far"]), "far", "even", 0, 0, "yes", "none", 0, rng.choice(["route", "dungeon", "arena"]), 0, rng.randint(0, 8))
        add("field_overworld", "bag_use_potion", "bag_use_potion", 2.5, (i % 5) == 4, obs, "v4_heal_potion_field_far")

    # 8. v4_heal_potion_battle (12)
    for i in range(12):
        obs = v4_master_obs("battle_root", 1, 0, 1, 0, rng.randint(1, 6), rng.choice(["crit", "low"]), "danger", "ok", rng.choice(["few", "stocked"]), "buy", "mid", "far", "even", 0, 0, "no", "none", 0, "arena", 0, rng.randint(0, 8))
        add("battle_root", "battle_bag_heal", "battle_bag_heal", 2.5, (i % 5) == 4, obs, "v4_heal_potion_battle")

    # 9. v4_battle_party_switch (12)
    for i in range(12):
        obs = v4_master_obs("battle_root", 1, 0, 1, 0, rng.randint(2, 6), "crit", "danger", "ok", "none", "buy", "mid", "far", "under", 0, 0, "no", "none", 0, "arena", 0, rng.randint(0, 8))
        add("battle_root", "battle_party_switch", "battle_party_switch", 2.5, (i % 5) == 4, obs, "v4_battle_party_switch")

    # 10. v4_wild_run_overlevel (12) & 11. v4_wild_grind_underlevel (12)
    for i in range(24):
        is_run = i < 12
        esc = 1 if is_run else rng.choice([0, 1])
        obs = v4_master_obs("battle_root", 1, 0, 0, esc, rng.randint(1, 6), rng.choice(["mid", "high"]), "safe", "ok", "few", "buy", "near", "near", "over" if is_run else rng.choice(["under", "even"]), 0, 0, "no", "none", 0, "route", 0, rng.randint(0, 8))
        add("battle_root", "battle_fight", "battle_run_escape" if is_run else "battle_fight", 2.2, (i % 5) == 4, obs, "v4_wild_run_overlevel" if is_run else "v4_wild_grind_underlevel")

    # 12. v4_trainer_boss_fight (12)
    for i in range(12):
        obs = v4_master_obs("battle_root", 1, 0, 1, 0, rng.randint(1, 6), rng.choice(["mid", "high"]), "safe", "ok", "few", "rich", "near", "near", rng.choice(["under", "even", "over"]), 0, 0, "no", "none", 0, "arena", 0, rng.randint(0, 8))
        add("battle_root", "battle_fight", "battle_fight", 2.5, (i % 5) == 4, obs, "v4_trainer_boss_fight")

    # 13. v4_battle_2v2_double (10)
    for i in range(10):
        obs = v4_master_obs("battle_target_2v2", 1, 0, 1, 0, rng.randint(2, 6), rng.choice(["mid", "high"]), "safe", "ok", "few", "rich", "near", "near", "even", 0, 0, "no", "none", 0, "arena", 0, rng.randint(2, 8))
        add("battle_target_2v2", "battle_2v2_foe_focus", "battle_2v2_foe_focus", 2.5, (i % 5) == 4, obs, "v4_battle_2v2_double")

    # 14. v4_shop_buy_prep (12)
    for i in range(12):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), rng.choice(["mid", "high"]), "safe", "ok", rng.choice(["none", "few"]), "rich", "near", rng.choice(["here", "near"]), rng.choice(["even", "over"]), 0, 0, "yes", "none", 0, rng.choice(["town", "mart"]), 0, rng.randint(0, 8))
        add("field_overworld", "shop_safe_buy_single", "shop_safe_buy_single", 2.5, (i % 5) == 4, obs, "v4_shop_buy_prep")

    # 15. v4_shop_modal_safe_buy (8) & 16. v4_shop_modal_abort_trap (10)
    for i in range(18):
        is_trap = i >= 8
        mon = "poor" if (is_trap and i % 2 == 0) else "rich"
        pot = "stocked" if (is_trap and i % 2 == 1) else rng.choice(["none", "few"])
        obs = v4_master_obs("shop_modal_4depth", 0, 1, 0, 1, 2, "high", "safe", "ok", pot, mon, "near", "here", "even", 0, 0, "yes", "none", 0, "mart", 0, rng.randint(0, 8))
        add("shop_modal_4depth", "shop_abort_spinbox_exit" if is_trap else "shop_safe_buy_single", "shop_abort_spinbox_exit" if is_trap else "shop_safe_buy_single", 3.0 if is_trap else 2.5, (i % 5) == 4, obs, "v4_shop_modal_abort_trap" if is_trap else "v4_shop_modal_safe_buy")

    # 17. v4_obs_hm_blocked_no_hm (10)
    for i in range(10):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), "high", "safe", "ok", "few", "buy", "near", "near", "even", 0, 0, "yes", "hm", 0, rng.choice(["route", "dungeon", "town"]), 0, rng.randint(0, 8))
        add("field_overworld", "field_detour_obstacle", "field_detour_obstacle", 2.5, (i % 5) == 4, obs, "v4_obs_hm_blocked_no_hm")

    # 18. v4_obs_hm_ready_interact (10)
    for i in range(10):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), "high", "safe", "ok", "few", "buy", "near", "near", "even", 0, 0, "yes", "hm", 1, rng.choice(["route", "dungeon", "town"]), 1, rng.randint(1, 8))
        add("field_overworld", "field_interact_npc_item", "field_interact_npc_item", 2.5, (i % 5) == 4, obs, "v4_obs_hm_ready_interact")

    # 19. v4_obs_npc_wandering_yield (10)
    for i in range(10):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), "high", "safe", "ok", "few", "buy", "near", "near", "even", 0, 0, "yes", "npc_wand", 0, rng.choice(["town", "route", "dungeon"]), 0, rng.randint(0, 8))
        add("field_overworld", "field_detour_obstacle", "field_detour_obstacle", 2.5, (i % 5) == 4, obs, "v4_obs_npc_wandering_yield")

    # 20. v4_obs_npc_stat_and_escort (10)
    for i in range(10):
        okind = "escort" if i < 5 else "npc_stat"
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 6), "high", "safe", "ok", "few", "buy", "near", "near", "even", 0, 0, "yes", okind, 0, rng.choice(["town", "route"]), 0, rng.randint(0, 8))
        add("field_overworld", "field_portal_warp", "field_detour_obstacle", 2.5, (i % 5) == 4, obs, "v4_obs_npc_stat_and_escort")

    # 21. v4_menu_unwanted_escape (10)
    for i in range(10):
        scr = rng.choice(["start_menu", "pc_menu"])
        obs = v4_master_obs(scr, 0, 0, 0, 1, rng.randint(1, 6), "high", "safe", "ok", "few", "buy", "near", "near", "even", 0, 0, "yes", "none", 0, "town", 0, rng.randint(0, 8))
        add(scr, "modal_cancel_no", "modal_cancel_no", 2.8, (i % 5) == 4, obs, "v4_menu_unwanted_escape")

    # 22. v4_gym_puzzle_and_ice (10)
    for i in range(10):
        obs = v4_master_obs("puzzle_gym", 0, 0, 0, 1, 4, "high", "safe", "ok", "stocked", "rich", "near", "near", "even", 0, 0, "yes", "none", 0, "arena", 0, rng.randint(2, 8))
        add("puzzle_gym", "puzzle_vermilion_adj", "puzzle_ice_slide", 2.2, (i % 5) == 4, obs, "v4_gym_puzzle_and_ice")

    # 23. v4_bike_terrain_and_surf (10)
    for i in range(10):
        obs = v4_master_obs("bike_terrain", 0, 0, 0, 1, 4, "high", "safe", "ok", "stocked", "rich", "near", "near", "even", 0, 0, "yes", "none", 1, "dungeon", 0, rng.randint(3, 8))
        add("bike_terrain", "bike_mach_speed", "bike_acro_hop", 2.2, (i % 5) == 4, obs, "v4_bike_terrain_and_surf")

    # 24. v4_whiteout_recover_grind (10)
    for i in range(10):
        obs = v4_master_obs("field_overworld", 0, 0, 0, 1, 2, "high", "safe", "ok", "none", "rich", "near", "near", "under", 1, 0, "yes", "none", 0, "town", 0, rng.randint(0, 8))
        add("field_overworld", "shop_safe_buy_single", "field_path_progress", 2.5, (i % 5) == 4, obs, "v4_whiteout_recover_grind")

    assert len(out) == 266, f"expected 266, got {len(out)}"
    return out


def v5_obs(
    scr: str,
    bat: int,
    dl: int,
    tr: int,
    esc: int,
    ps: int,
    hp: str,
    mg: str,
    pp: str,
    pot: str,
    mon: str,
    hd: str,
    md: str,
    lv: str,
    wo: int,
    lvup: int,
    has_map: str,
    obs: str,
    hm: int,
    obj: str,
    ni: int,
    bdg: int,
    room_pend: str = "none",
    loop: int = 0,
    arena_wo: int = 0,
) -> str:
    return (
        f"<obs> [GEN3] scr={scr} bat={bat} dl={dl} tr={tr} esc={esc} ps={ps} "
        f"hp={hp} mg={mg} pp={pp} pot={pot} mon={mon} hd={hd} md={md} lv={lv} "
        f"wo={wo} lvup={lvup} map={has_map} obs={obs} hm={hm} obj={obj} ni={ni} bdg={bdg} "
        f"room_pend={room_pend} loop={loop} arena_wo={arena_wo} </obs>"
    )


def make_v5_fullgame_scenarios(seed: int, start_sid: int) -> list[dict]:
    """24 v4 families + 8 targeted v5 Full-Game & Track-2 DAgger families (330 scenarios = 660 real Raon-1-nano taps)."""
    rng = random.Random(seed + 505)
    out = make_v4_master_scenarios(seed, start_sid)
    for s in out:
        s["obs"] = s["obs"].replace(" </obs>", " room_pend=none loop=0 arena_wo=0 </obs>")
    sid = start_sid + len(out)

    def add(scr: str, tb: str, tm: str, tier: float, is_val: bool, obs: str, variant: str):
        nonlocal sid
        out.append({
            "sid": sid, "screen": scr, "screen_id": SCREENS.index(scr), "variant": variant,
            "ruleset": "GEN3", "game": "emerald", "t_battle": PID[tb], "t_move": PID[tm],
            "tier": tier, "is_val": is_val, "obs": obs,
        })
        sid += 1

    # 25. v5_room_wall_sweep (10)
    for i in range(10):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, rng.randint(0, 2), "high", "safe", "ok", "none", "poor", "far", "far", "even", 0, 0, "yes", "none", 0, rng.choice(["intro", "town", "route"]), 0, 0, room_pend="wall", loop=0, arena_wo=0)
        add("field_overworld", "field_interact_npc_item", "field_interact_npc_item", 3.0, (i % 5) == 4, obs, "v5_room_wall_sweep")

    # 26. v5_room_obj_sweep (10)
    for i in range(10):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 3), rng.choice(["high", "mid"]), "safe", "ok", "few", "buy", "near", "near", "even", 0, 0, "yes", "none", 0, rng.choice(["town", "route", "dungeon"]), 0, rng.randint(0, 4), room_pend="obj", loop=0, arena_wo=0)
        add("field_overworld", "field_interact_npc_item", "field_interact_npc_item", 2.8, (i % 5) == 4, obs, "v5_room_obj_sweep")

    # 27. v5_loop_break (8)
    for i in range(8):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 4), "high", "safe", "ok", "few", "buy", "near", "near", "even", 0, 0, "yes", "none", 0, rng.choice(["town", "route", "dungeon"]), 0, rng.randint(0, 8), room_pend="none", loop=1, arena_wo=0)
        add("field_overworld", "field_detour_obstacle", "field_detour_obstacle", 3.0, (i % 4) == 3, obs, "v5_loop_break")

    # 28. v5_arena_wo_grind (10)
    for i in range(10):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 4), rng.choice(["high", "mid"]), "safe", "ok", "none", rng.choice(["poor", "buy"]), "near", "near", "under", 1, 0, "yes", "none", 0, rng.choice(["town", "route"]), 0, rng.randint(0, 7), room_pend="none", loop=0, arena_wo=2)
        add("field_overworld", "field_detour_obstacle", "field_detour_obstacle", 3.0, (i % 5) == 4, obs, "v5_arena_wo_grind")

    # 29. v5_arena_wo_shop (8)
    for i in range(8):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 4), "high", "safe", "ok", rng.choice(["none", "few"]), "rich", "near", rng.choice(["here", "near"]), "under", 1, 0, "yes", "none", 0, "town", 0, rng.randint(0, 7), room_pend="none", loop=0, arena_wo=2)
        add("field_overworld", "shop_safe_buy_single", "shop_safe_buy_single", 2.8, (i % 4) == 3, obs, "v5_arena_wo_shop")

    # 30. v5_arena_pre_heal (8)
    for i in range(8):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 4), rng.choice(["mid", "low"]), "tight", "ok", "few", "buy", rng.choice(["here", "near"]), "near", "even", 0, 0, "yes", "none", 0, "town", 0, rng.randint(0, 7), room_pend="none", loop=0, arena_wo=1)
        add("field_overworld", "field_portal_warp", "field_portal_warp", 2.8, (i % 4) == 3, obs, "v5_arena_pre_heal")

    # 31. v5_dungeon_pp_ok_advance (6)
    for i in range(6):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, rng.randint(1, 4), "high", "safe", "ok", "few", "rich", "mid", "far", "even", 0, 0, "yes", "none", 0, "dungeon", 0, rng.randint(0, 8), room_pend="none", loop=0, arena_wo=0)
        add("field_overworld", "field_path_progress", "field_path_progress", 2.5, i == 5, obs, "v5_dungeon_pp_ok_advance")

    # 32. v5_e4_far_bag_heal (6)
    for i in range(6):
        obs = v5_obs("field_overworld", 0, 0, 0, 1, 6, rng.choice(["low", "crit"]), "danger", "ok", rng.choice(["few", "stocked"]), "rich", "far", "far", "even", 0, 0, "yes", "none", 0, "arena", 0, 8, room_pend="none", loop=0, arena_wo=0)
        add("field_overworld", "battle_bag_heal", "bag_use_potion", 2.8, i == 5, obs, "v5_e4_far_bag_heal")

    assert len(out) == 332, f"expected 332, got {len(out)}"
    return out


def make_v6_heal_scenarios(seed: int, start_sid: int) -> list[dict]:
    """32 generic isolated-gauntlet & trainer-battle healing scenarios (64 taps)."""
    rng = random.Random(seed + 606)
    out: list[dict] = []
    sid = start_sid

    def add(scr: str, tb: str, tm: str, tier: float, is_val: bool, obs: str, variant: str):
        nonlocal sid
        out.append({
            "sid": sid, "screen": scr, "screen_id": SCREENS.index(scr), "variant": variant,
            "ruleset": "GEN3", "game": "emerald", "t_battle": PID[tb], "t_move": PID[tm],
            "tier": tier, "is_val": is_val, "obs": obs,
        })
        sid += 1

    for i in range(16):
        hp = "crit" if i < 6 else "low"
        mg = ["danger", "tight", "safe"][i % 3]
        obj = ["route", "dungeon", "arena"][i % 3]
        obs = v5_obs(
            "field_overworld", 0, 0, 0, 1, rng.randint(1, 6), hp, mg, rng.choice(["low", "ok"]),
            rng.choice(["few", "stocked"]), rng.choice(["poor", "buy", "rich"]), "far",
            rng.choice(["mid", "far"]), rng.choice(["under", "even", "over"]), 0, 0, "yes", "none", 0,
            obj, 0, rng.randint(0, 8), room_pend="none", loop=0, arena_wo=0,
        )
        add("field_overworld", "battle_bag_heal", "bag_use_potion", 3.0, (i % 5) == 4, obs, "v6_far_ow_bag_heal")

    for i in range(16):
        hp = "crit" if i < 8 else "low"
        mg = "danger" if i % 2 == 0 else "tight"
        obj = ["arena", "dungeon", "route"][i % 3]
        obs = v5_obs(
            "battle_root", 1, 0, 1, 0, rng.randint(1, 6), hp, mg, "ok",
            rng.choice(["few", "stocked"]), rng.choice(["buy", "rich"]),
            rng.choice(["near", "mid", "far"]), rng.choice(["near", "far"]),
            rng.choice(["under", "even", "over"]), 0, 0, "no", "none", 0,
            obj, 0, rng.randint(0, 8), room_pend="none", loop=0, arena_wo=0,
        )
        add("battle_root", "battle_bag_heal", "battle_bag_heal", 3.0, (i % 5) == 4, obs, "v6_battle_bag_heal")

    assert len(out) == 32, f"expected 32, got {len(out)}"
    return out


def make_v6_healthy_push_scenarios(seed: int, start_sid: int) -> list[dict]:
    """16 healthy far-from-heal overworld push scenarios (32 taps) to balance bag_use_potion vs field_path_progress."""
    rng = random.Random(seed + 607)
    out: list[dict] = []
    sid = start_sid
    for i in range(16):
        hp = "high" if i < 10 else "mid"
        obj = ["arena", "dungeon", "route"][i % 3]
        obs = v5_obs(
            "field_overworld", 0, 0, 0, 1, rng.randint(1, 6), hp, "safe",
            rng.choice(["low", "ok"]), rng.choice(["few", "stocked"]),
            rng.choice(["poor", "buy", "rich"]), "far", rng.choice(["mid", "far"]),
            rng.choice(["under", "even", "over"]), 0, 0, "yes", "none", 0,
            obj, 0, rng.randint(0, 8), room_pend="none", loop=0, arena_wo=0,
        )
        out.append({
            "sid": sid, "screen": "field_overworld", "screen_id": SCREENS.index("field_overworld"),
            "variant": "v6_far_ow_healthy_push", "ruleset": "GEN3", "game": "emerald",
            "t_battle": PID["field_interact_npc_item"], "t_move": PID["field_path_progress"],
            "tier": 3.0, "is_val": (i % 5) == 4, "obs": obs,
        })
        sid += 1
    assert len(out) == 16, f"expected 16, got {len(out)}"
    return out


def make_v6_center_heal_priority_scenarios(seed: int, start_sid: int) -> list[dict]:
    """24 PokéCenter-priority overworld scenarios (48 taps): empty-bag or near/inside center."""
    rng = random.Random(seed + 608)
    out: list[dict] = []
    sid = start_sid
    for i in range(24):
        if i < 12:
            pot = "none"
            hp = "crit" if i < 6 else "low"
            mg = "danger" if i % 2 == 0 else "tight"
            hd = ["here", "near", "mid", "far"][i % 4]
            obj = ["center", "town", "route", "dungeon", "arena"][i % 5]
        else:
            hd = "here" if i < 18 else "near"
            pot = ["none", "few", "stocked"][i % 3]
            hp = "crit" if i % 2 == 0 else "low"
            mg = "danger" if i % 2 == 0 else "tight"
            obj = "center" if hd == "here" else ["town", "route"][i % 2]
        obs = v5_obs(
            "field_overworld", 0, 0, 0, 1, rng.randint(1, 6), hp, mg,
            rng.choice(["low", "ok"]), pot, rng.choice(["poor", "buy", "rich"]), hd,
            rng.choice(["near", "far"]), rng.choice(["under", "even", "over"]), 0, 0, "yes", "none", 0,
            obj, 0, rng.randint(0, 8), room_pend="none", loop=0, arena_wo=0,
        )
        out.append({
            "sid": sid, "screen": "field_overworld", "screen_id": SCREENS.index("field_overworld"),
            "variant": "v6_center_heal_priority", "ruleset": "GEN3", "game": "emerald",
            "t_battle": PID["field_portal_warp"], "t_move": PID["field_portal_warp"],
            "tier": 3.0, "is_val": (i % 5) == 4, "obs": obs,
        })
        sid += 1
    assert len(out) == 24, f"expected 24, got {len(out)}"
    return out


def make_v6_awo_bag_heal_scenarios(seed: int, start_sid: int) -> list[dict]:
    """32 generic overworld bag-heal scenarios (64 taps) covering arena_wo=1/2 & post-Revive mid HP."""
    rng = random.Random(seed + 609)
    out: list[dict] = []
    sid = start_sid
    for i in range(32):
        if i < 20:
            hp = "crit" if i < 10 else "low"
            mg = ["danger", "tight", "safe"][i % 3]
            pot = "stocked" if i % 3 != 0 else "few"
            arena_wo = 1 if i % 2 == 0 else 2
        else:
            hp = "mid"
            mg = "danger" if i < 26 else "tight"
            pot = "stocked" if i % 2 == 0 else "few"
            arena_wo = [0, 1, 2][i % 3]
        obj = ["arena", "route", "dungeon"][i % 3]
        obs = v5_obs(
            "field_overworld", 0, 0, 0, 1, rng.randint(1, 6), hp, mg,
            rng.choice(["low", "ok"]), pot, rng.choice(["poor", "buy", "rich"]), "far",
            rng.choice(["mid", "far"]), rng.choice(["under", "even", "over"]), 0, 0, "yes", "none", 0,
            obj, 0, rng.randint(0, 8), room_pend="none", loop=0, arena_wo=arena_wo,
        )
        out.append({
            "sid": sid, "screen": "field_overworld", "screen_id": SCREENS.index("field_overworld"),
            "variant": "v6_awo_bag_heal", "ruleset": "GEN3", "game": "emerald",
            "t_battle": PID["bag_use_potion"], "t_move": PID["bag_use_potion"],
            "tier": 3.0, "is_val": (i % 5) == 4, "obs": obs,
        })
        sid += 1
    assert len(out) == 32, f"expected 32, got {len(out)}"
    return out


def make_v6_awo_empty_bag_scenarios(seed: int, start_sid: int) -> list[dict]:
    """16 generic empty-bag overworld scenarios (32 taps) contrasting pot=none -> field_portal_warp across awo=0/1/2."""
    rng = random.Random(seed + 610)
    out: list[dict] = []
    sid = start_sid
    for i in range(16):
        hp = "crit" if i < 10 else "low"
        mg = "danger" if i % 2 == 0 else "tight"
        obj = ["arena", "arena", "route", "dungeon"][i % 4]
        arena_wo = [0, 1, 2][i % 3]
        obs = v5_obs(
            "field_overworld", 0, 0, 0, 1, rng.randint(1, 6), hp, mg,
            rng.choice(["low", "ok"]), "none", rng.choice(["poor", "buy", "rich"]), "far",
            rng.choice(["mid", "far"]), rng.choice(["under", "even", "over"]), 0, 0, "yes", "none", 0,
            obj, 0, rng.randint(0, 8), room_pend="none", loop=0, arena_wo=arena_wo,
        )
        out.append({
            "sid": sid, "screen": "field_overworld", "screen_id": SCREENS.index("field_overworld"),
            "variant": "v6_awo_empty_bag", "ruleset": "GEN3", "game": "emerald",
            "t_battle": PID["field_portal_warp"], "t_move": PID["field_portal_warp"],
            "tier": 3.0, "is_val": (i % 5) == 4, "obs": obs,
        })
        sid += 1
    assert len(out) == 16, f"expected 16, got {len(out)}"
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, default=OUT)
    ap.add_argument("--seed", type=int, default=DIAG_SEED)
    ap.add_argument("--split", choices=["diag", "holdout"], default="diag")
    ap.add_argument("--release-seal", action="store_true")
    ap.add_argument("--per-screen", type=int, default=20)
    local_raon = Path(r"C:\Users\lp\.cache\raon-1-nano-local")
    default_model = str(local_raon) if local_raon.exists() else "KRAFTON/Raon-1-nano"
    ap.add_argument("--model", default=default_model)
    ap.add_argument("--max-seconds", type=float, default=0.0, help="stop early (still saves) when exceeded")
    ap.add_argument("--append-survival", action="store_true", help="append 48 survival scenarios to existing cache")
    ap.add_argument("--append-v2-strategic", action="store_true", help="keep 480 base taps and append ~170 compact v2 strategic + DAgger scenarios")
    ap.add_argument("--append-v4-master", action="store_true", help="keep 480 base taps and append 256 knowledge-grounded v4 scenarios (512 taps)")
    ap.add_argument("--append-v5-fullgame", action="store_true", help="keep 480 base taps and append 332 v5 full-game scenarios (664 taps)")
    ap.add_argument("--append-v6-heal", action="store_true", help="keep existing taps and append 32 generic v6 healing scenarios (64 taps)")
    ap.add_argument("--append-v6-healthy", action="store_true", help="keep existing taps and append 16 healthy far-OW scenarios (32 taps)")
    ap.add_argument("--append-v6-center", action="store_true", help="keep existing taps and append 24 PokéCenter-priority scenarios (48 taps)")
    ap.add_argument("--append-v6-awo-bag", action="store_true", help="keep existing taps and append 32 awo/mid-mg bag-heal scenarios (64 taps)")
    ap.add_argument("--append-v6-awo-empty", action="store_true", help="keep existing taps and append 16 empty-bag center contrast scenarios (32 taps)")
    ap.add_argument("--v2-strategic", action="store_true", help="build full v2 strategic + DAgger dataset (~660 scenarios)")
    ap.add_argument("--dry", action="store_true", help="only build prompts, no model")
    a = ap.parse_args()
    if (a.split == "holdout" or a.seed == HOLDOUT_SEED) and not a.release_seal:
        raise SystemExit("Rule 7: hold-out split / seed 20261126 requires --release-seal")
    a.out.mkdir(parents=True, exist_ok=True)
    base_meta, base_taps = [], None
    if a.append_survival and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [i for i, m in enumerate(raw_meta) if m.get("variant") not in ("push_safe", "heal_center", "heal_potion", "wild_run_fast")]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_survival_scenarios(a.seed, max_sid + 1)
    elif a.append_v4_master and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [
            i for i, m in enumerate(raw_meta)
            if m.get("variant") not in ("push_safe", "heal_center", "heal_potion", "wild_run_fast")
            and not str(m.get("variant", "")).startswith(("v2_", "v3_", "v4_"))
        ]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v4_master_scenarios(a.seed, max_sid + 1)
    elif a.append_v5_fullgame and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [
            i for i, m in enumerate(raw_meta)
            if m.get("variant") not in ("push_safe", "heal_center", "heal_potion", "wild_run_fast")
            and not str(m.get("variant", "")).startswith(("v2_", "v3_", "v4_", "v5_"))
        ]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v5_fullgame_scenarios(a.seed, max_sid + 1)
    elif a.append_v6_heal and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [i for i, m in enumerate(raw_meta) if not str(m.get("variant", "")).startswith("v6_")]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v6_heal_scenarios(a.seed, max_sid + 1)
    elif a.append_v6_healthy and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [i for i, m in enumerate(raw_meta) if str(m.get("variant", "")) != "v6_far_ow_healthy_push"]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v6_healthy_push_scenarios(a.seed, max_sid + 1)
    elif a.append_v6_center and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [i for i, m in enumerate(raw_meta) if str(m.get("variant", "")) != "v6_center_heal_priority"]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v6_center_heal_priority_scenarios(a.seed, max_sid + 1)
    elif a.append_v6_awo_bag and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [i for i, m in enumerate(raw_meta) if str(m.get("variant", "")) != "v6_awo_bag_heal"]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v6_awo_bag_heal_scenarios(a.seed, max_sid + 1)
    elif a.append_v6_awo_empty and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [i for i, m in enumerate(raw_meta) if str(m.get("variant", "")) != "v6_awo_empty_bag"]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v6_awo_empty_bag_scenarios(a.seed, max_sid + 1)
    elif a.append_v2_strategic and (a.out / "raon_episodes.jsonl").exists() and (a.out / "raon_taps_cache.npz").exists():
        raw_meta = [json.loads(l) for l in (a.out / "raon_episodes.jsonl").read_text(encoding="utf-8").splitlines() if l.strip()]
        raw_taps = np.load(a.out / "raon_taps_cache.npz")["taps"]
        keep_idx = [
            i for i, m in enumerate(raw_meta)
            if m.get("variant") not in ("push_safe", "heal_center", "heal_potion", "wild_run_fast")
            and not str(m.get("variant", "")).startswith("v2_")
        ]
        base_meta = [raw_meta[i] for i in keep_idx]
        base_taps = raw_taps[keep_idx]
        max_sid = max((m["sid"] for m in base_meta), default=-1)
        scen = make_v2_strategic_scenarios(a.seed, max_sid + 1, compact=True)
    elif a.v2_strategic:
        scen = make_scenarios(a.seed, a.per_screen)
        scen.extend(make_v2_strategic_scenarios(a.seed, len(scen)))
    else:
        scen = make_scenarios(a.seed, a.per_screen)
    jobs = []
    for s in scen:
        jobs.append((s, "BATTLE", s["t_battle"], s["t_move"], f"{s['obs']} [INTENT_BTN=BATTLE] Decision:"))
        jobs.append((s, "MOVE", s["t_move"], s["t_battle"], f"{s['obs']} [INTENT_BTN=MOVE] Decision:"))
    print(f"scenarios={len(scen)} prompts={len(jobs)}")
    if a.dry:
        print(jobs[0][4])
        return 0

    import copy
    import torch
    from transformers import AutoModel, AutoTokenizer

    torch.set_num_threads(os.cpu_count() or 4)
    tok_env = os.environ.get("HF_TOKEN")
    is_local = Path(a.model).exists()
    tok = AutoTokenizer.from_pretrained(a.model, trust_remote_code=True, token=tok_env, local_files_only=is_local)
    t0 = time.time()
    model = AutoModel.from_pretrained(a.model, trust_remote_code=True, dtype=torch.bfloat16, low_cpu_mem_usage=True, token=tok_env, local_files_only=is_local)
    model.eval()
    print(f"loaded in {time.time() - t0:.1f}s; hidden={model.config.hidden_size}", flush=True)

    # Verify shared-prefix KV cache matches full forward (cos > 0.999)
    def run_pair(obs: str):
        p_ids = tok(obs, return_tensors="pt")["input_ids"]
        with torch.no_grad():
            po = model(input_ids=p_ids, use_cache=True)
        out = []
        for sfx in (" [INTENT_BTN=BATTLE] Decision:", " [INTENT_BTN=MOVE] Decision:"):
            s_ids = tok(sfx, add_special_tokens=False, return_tensors="pt")["input_ids"]
            full_ids = torch.cat([p_ids, s_ids], dim=1)
            attn = torch.ones_like(full_ids)
            with torch.no_grad():
                o = model(input_ids=s_ids, attention_mask=attn, past_key_values=copy.deepcopy(po.past_key_values), use_cache=False)
            out.append((o.last_hidden_state[0, -1].float().numpy(), int(full_ids.shape[1])))
        return out

    # Sanity check on scenario 0 vs uncached
    t1 = time.time()
    (v_b, nb), (v_m, nm) = run_pair(scen[0]["obs"])
    with torch.no_grad():
        unc = model(input_ids=tok(jobs[0][4], return_tensors="pt")["input_ids"], use_cache=False).last_hidden_state[0, -1].float().numpy()
    cos_chk = float(np.dot(v_b, unc) / (np.linalg.norm(v_b) * np.linalg.norm(unc)))
    print(f"warmup pair ({nb},{nm} tok) in {time.time() - t1:.2f}s; cache-vs-uncached cos={cos_chk:.6f}", flush=True)
    if cos_chk < 0.999:
        raise SystemExit(f"prefix cache mismatch cos={cos_chk}")

    taps, meta = [], []
    t_start = time.time()
    for si_idx, s in enumerate(scen):
        pair = run_pair(s["obs"])
        for intent, pos, other, prompt, (v, ntok) in [
            ("BATTLE", s["t_battle"], s["t_move"], f"{s['obs']} [INTENT_BTN=BATTLE] Decision:", pair[0]),
            ("MOVE", s["t_move"], s["t_battle"], f"{s['obs']} [INTENT_BTN=MOVE] Decision:", pair[1]),
        ]:
            if not np.isfinite(v).all():
                raise SystemExit("non-finite tap")
            taps.append(v)
            negs, kinds = hard_negatives(pos, other, s["screen"])
            tier = s["tier"]
            if intent == "MOVE" and s["screen"].startswith(("battle", "party")):
                tier = max(tier, 2.5)
            meta.append({"sid": s["sid"], "screen": s["screen"], "screen_id": s["screen_id"], "variant": s["variant"], "ruleset": s["ruleset"],
                         "game": s["game"], "intent": intent, "pos": pos, "other": other, "negs": negs, "kinds": kinds, "tier": tier,
                         "is_val": s["is_val"], "tokens": ntok, "prompt": prompt})
        if (si_idx + 1) % 10 == 0:
            el = time.time() - t_start
            rate = el / len(taps)
            eta = rate * max(0, len(jobs) - len(taps))
            print(f"{len(taps)}/{len(jobs)} taps ({rate:.2f}s/tap, eta={eta:.0f}s)", flush=True)
        if a.max_seconds and time.time() - t_start > a.max_seconds:
            print("time budget reached; stopping early", flush=True)
            break
    X = np.stack(taps).astype(np.float32)
    if base_taps is not None and len(base_meta) > 0:
        X = np.concatenate([base_taps.astype(np.float32), X], axis=0)
        meta = base_meta + meta
    n = X.shape[0]
    print(f"extracted {n} taps; mean-norm={np.linalg.norm(X, axis=1).mean():.2f}")
    # BATTLE vs MOVE variance check (taps of the same scenario must differ)
    d = [np.linalg.norm(X[i] - X[i + 1]) for i in range(0, n - 1, 2)]
    print(f"mean BATTLE/MOVE branch distance={np.mean(d):.3f} (>0 required)")
    assert np.mean(d) > 0
    np.savez_compressed(
        a.out / "raon_taps_cache.npz", taps=X, pos=np.array([m["pos"] for m in meta]), negs=np.array([m["negs"] for m in meta]),
        kinds=np.array([m["kinds"] for m in meta]), branch=np.array([0 if m["intent"] == "BATTLE" else 1 for m in meta]),
        scenario=np.array([m["sid"] for m in meta]), tier=np.array([m["tier"] for m in meta], dtype=np.float32),
        is_val=np.array([m["is_val"] for m in meta]), screen=np.array([m["screen_id"] for m in meta]),
        ruleset=np.array([int(m["ruleset"][-1]) for m in meta]), other=np.array([m["other"] for m in meta]),
    )
    with (a.out / "raon_episodes.jsonl").open("w", encoding="utf-8") as f:
        for m in meta:
            f.write(json.dumps(m, ensure_ascii=False) + "\n")
    # GDG2 (tap_dim=1536) sample + GDR1 act_cf sample
    protos = np.stack([S.bits_f32(e) for e in [S.f32_bits(v) for v in np.load(a.out / "ui_vision_dataset.npz")["protos"]]])
    g = 8
    gdg2 = {"tap_dim": 1536, "grid_h": 2, "grid_w": 4, "doc_id_hash": D.fnv64("raon_taps_sample"), "vision_plan_hash": D.fnv64("raon_text_plan"), "domain_tag": 3,
            "orig_w": 0, "orig_h": 0, "taps_bits": [S.f32_bits(X[i]) for i in range(g)], "legibility": [1] * g, "y_bits": S.f32_bits(protos[meta[0]["pos"]])}
    (a.out / "raon_taps_1536.gdg2").write_bytes(S.write_gdg2(gdg2))
    crops = [{"bbox_px": [0, 0, 0, 0], "role_kind": 0 if meta[i]["intent"] == "BATTLE" else 1, "y_bits": S.f32_bits(protos[meta[i]["pos"]]),
              "pos_phrase_id": meta[i]["pos"], "hard_neg_phrase_ids": meta[i]["negs"], "neg_kinds": meta[i]["kinds"]} for i in range(min(16, n))]
    (a.out / "act_cf.gdr1").write_bytes(S.write_gdr1({"doc_id_hash": D.fnv64("act_cf"), "crops": crops}))
    print("saved raon_taps_cache.npz, raon_episodes.jsonl, raon_taps_1536.gdg2, act_cf.gdr1")
    return 0


if __name__ == "__main__":
    sys.exit(main())
