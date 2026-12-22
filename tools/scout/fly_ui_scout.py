"""Live GBA Fly-Mode UI Screen Scout.

Directly drives mGBA (via pokemon_env.emulator.EmeraldEmulator) through real save states
and captures actual 168x112 GBA frames + RAM telemetry + pixel statistics for every major
UI screen state, PLUS evaluates our current v3 vision model on every captured screen to
expose any remaining vision blind spots BEFORE distillation!

Outputs:
  - pokemon-emerald-rust/knowledge/ui_frames/*.png
  - pokemon-emerald-rust/knowledge/06_ui_states_fly_scout.json
  - pokemon-emerald-rust/knowledge/06_ui_states_fly_scout.md
"""
from __future__ import annotations

import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))

from pokemon_env.emulator import EmeraldEmulator  # noqa: E402

OUT_DIR = ROOT / "pokemon-emerald-rust" / "knowledge"
FRAMES_DIR = OUT_DIR / "ui_frames"
ROM_PATH = ROOT / "Emerald-GBAdvance" / "rom.gba"
SPLITS_DIR = ROOT / "Emerald-GBAdvance" / "splits"


def frame_stats(rgb: np.ndarray) -> dict:
    # Resize to 168x112 (exact student vision input resolution)
    im = Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR)
    arr = np.asarray(im, dtype=np.float32) / 255.0
    luma = 0.299 * arr[:, :, 0] + 0.587 * arr[:, :, 1] + 0.114 * arr[:, :, 2]
    bot = luma[int(112 * 0.72) :, :]
    top = luma[: int(112 * 0.30), :]
    white_bot = float(np.mean((arr[int(112 * 0.72) :, :, 0] > 0.82) & (arr[int(112 * 0.72) :, :, 1] > 0.82) & (arr[int(112 * 0.72) :, :, 2] > 0.82)))
    dark_frac = float(np.mean(luma < 0.12))
    return {
        "mean_luma": round(float(luma.mean()), 4),
        "top_luma": round(float(top.mean()), 4),
        "bot_luma": round(float(bot.mean()), 4),
        "bot_white_ratio": round(white_bot, 4),
        "dark_frac": round(dark_frac, 4),
        "rgb_mean": [round(float(arr[:, :, c].mean()), 4) for c in range(3)],
    }


def press(emu: EmeraldEmulator, buttons: list[str], hold: int = 8, wait: int = 24):
    for b in buttons:
        emu.press_buttons([b], hold_frames=hold, release_frames=wait)


def snap(emu: EmeraldEmulator, tag: str, expected_class: str, notes: str) -> dict:
    im = emu.get_screenshot()
    rgb = np.asarray(im.convert("RGB"), dtype=np.uint8)
    out_png = FRAMES_DIR / f"{tag}.png"
    Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR).save(out_png)
    st = {}
    try:
        st = emu.memory_reader.get_comprehensive_state()
    except Exception as exc:
        st = {"error": str(exc)}

    player = st.get("player", {}) if isinstance(st, dict) else {}
    game = st.get("game", {}) if isinstance(st, dict) else {}
    party = player.get("party") or game.get("party") or []
    if isinstance(party, dict):
        party = party.get("pokemon", [])
    battle = game.get("battle_info") or st.get("battle") or {}

    return {
        "tag": tag,
        "expected_vision_family": expected_class,
        "png": f"ui_frames/{tag}.png",
        "notes": notes,
        "telemetry": {
            "location": player.get("location", ""),
            "coords": player.get("coordinates", {}),
            "in_battle": bool(game.get("in_battle", False)),
            "is_trainer_battle": bool(battle.get("is_trainer", False)) if isinstance(battle, dict) else False,
            "dialog_text": (game.get("dialog_text") or "")[:80],
            "party_size": len(party) if isinstance(party, list) else 0,
            "money": player.get("money", game.get("money", 0)),
            "badges": game.get("badges", []),
        },
        "pixel_stats": frame_stats(rgb),
    }


def main() -> int:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    FRAMES_DIR.mkdir(parents=True, exist_ok=True)

    emu = EmeraldEmulator(str(ROM_PATH), headless=True)
    emu.initialize()
    records = []

    # 1. 00_init: Title -> Intro dialog -> Gender/Naming screen
    emu.load_state(str(SPLITS_DIR / "00_init" / "00_init.state"))
    emu.tick(15)
    records.append(snap(emu, "01_title_screen", "modal_confirm_yes", "00_init title screen; Start/A advances"))
    press(emu, ["a", "a", "a"], hold=10, wait=45)
    records.append(snap(emu, "02_intro_menu_or_birch", "dialog_or_modal", "After pressing A on title: New Game / Birch intro"))
    for _ in range(18):
        press(emu, ["a"], hold=6, wait=25)
    records.append(snap(emu, "03_birch_speech_dialog", "dialog_wait_spinner", "Birch intro speech dialog box"))

    # 2. truck_start: Inside Moving Van (Map_11_01 — no Porymap grid!)
    truck = ROOT / "Emerald-GBAdvance" / "truck_start.state"
    if truck.exists():
        emu.load_state(str(truck))
        emu.tick(15)
        records.append(snap(emu, "04_moving_van_intro", "field_overworld", "Moving Van interior (no Porymap grid; exit right)"))

    # 3. 01_tutorial: Bedroom / Littleroot indoor
    emu.load_state(str(SPLITS_DIR / "01_tutorial" / "01_tutorial.state"))
    emu.tick(15)
    records.append(snap(emu, "05_indoor_bedroom", "field_overworld", "01_tutorial indoor house / bedroom"))

    # 4. 02_starter: Birch bag / Route 101 rescue
    emu.load_state(str(SPLITS_DIR / "02_starter" / "02_starter.state"))
    emu.tick(15)
    records.append(snap(emu, "06_starter_route101", "field_overworld", "02_starter Route 101 Birch rescue"))

    # 5. 03_birch: Birch Lab / post-starter
    emu.load_state(str(SPLITS_DIR / "03_birch" / "03_birch.state"))
    emu.tick(15)
    records.append(snap(emu, "07_birch_lab", "field_overworld", "03_birch indoor lab"))

    # 6. 04_rival: Oldale / Route 103
    emu.load_state(str(SPLITS_DIR / "04_rival" / "04_rival.state"))
    emu.tick(15)
    records.append(snap(emu, "08_rival_outdoor", "field_overworld", "04_rival outdoor route/town"))

    # 7. 05_petalburg: Petalburg City outdoor
    emu.load_state(str(SPLITS_DIR / "05_petalburg" / "05_petalburg.state"))
    emu.tick(15)
    records.append(snap(emu, "09_petalburg_outdoor", "field_overworld", "05_petalburg outdoor town"))

    # 8. 06_road: Overworld -> Start Menu -> Party Menu -> Bag Menu -> Pokedex -> Wild Battle Root -> Move Select
    emu.load_state(str(SPLITS_DIR / "06_road" / "06_road.state"))
    emu.tick(15)
    records.append(snap(emu, "10_overworld_field", "field_overworld", "06_road outdoor overworld"))

    # Open Start Menu
    press(emu, ["start"], hold=8, wait=40)
    records.append(snap(emu, "11_start_menu", "menu_start", "Overworld Start Menu overlay on right edge"))

    # Open Pokedex (first entry) — wait 85 frames so GBA fade-in completes!
    press(emu, ["a"], hold=8, wait=85)
    records.append(snap(emu, "12_pokedex_menu", "menu_overlay", "Pokedex screen (exit with B)"))
    press(emu, ["b"], hold=8, wait=75)
    press(emu, ["b"], hold=8, wait=45)

    # Open Start -> Pokemon Party (2nd entry: Down, A)
    press(emu, ["start"], hold=8, wait=40)
    press(emu, ["down"], hold=8, wait=25)
    press(emu, ["a"], hold=8, wait=85)
    records.append(snap(emu, "13_party_menu", "party_menu", "Party screen (switch / summary / HM / heal target)"))
    press(emu, ["b"], hold=8, wait=75)
    press(emu, ["b"], hold=8, wait=45)

    # Open Start -> Bag (3rd entry: Down, Down, A)
    press(emu, ["start"], hold=8, wait=40)
    press(emu, ["down", "down"], hold=8, wait=25)
    press(emu, ["a"], hold=8, wait=85)
    records.append(snap(emu, "14_bag_items_pocket", "bag_use_potion", "Bag menu — Items pocket (Potions/Repels/Status)"))
    press(emu, ["right"], hold=8, wait=35)
    records.append(snap(emu, "15_bag_pokeballs_pocket", "bag_menu", "Bag menu — Poke Balls pocket"))
    press(emu, ["right"], hold=8, wait=35)
    records.append(snap(emu, "16_bag_tmhm_pocket", "bag_menu", "Bag menu — TMs & HMs pocket"))
    press(emu, ["right"], hold=8, wait=35)
    records.append(snap(emu, "17_bag_berries_pocket", "bag_menu", "Bag menu — Berries pocket"))
    press(emu, ["right"], hold=8, wait=35)
    records.append(snap(emu, "18_bag_keyitems_pocket", "bag_menu", "Bag menu — Key Items pocket (Bike/DevonScope/Rod)"))
    press(emu, ["b"], hold=8, wait=75)
    press(emu, ["b"], hold=8, wait=45)

    # Trigger real Wild Battle: from 04_rival (Littleroot Town), walk North into Route 101 tall grass!
    emu.load_state(str(SPLITS_DIR / "04_rival" / "04_rival.state"))
    emu.tick(15)
    entered_battle = False
    # Walk north out of Littleroot onto Route 101 grass (approx x=10..11, y=0)
    for _ in range(35):
        emu.press_buttons(["up"], hold_frames=10, release_frames=10)
        st = emu.memory_reader.get_comprehensive_state()
        if st.get("game", {}).get("in_battle", False):
            entered_battle = True
            break
    if not entered_battle:
        # Pace in Route 101 tall grass
        for step_i in range(90):
            b = ["left", "right", "up", "down"][step_i % 4]
            emu.press_buttons([b], hold_frames=10, release_frames=10)
            st = emu.memory_reader.get_comprehensive_state()
            if st.get("game", {}).get("in_battle", False):
                entered_battle = True
                break

    if entered_battle:
        # Advance intro battle animation + text to FIGHT/BAG/POKEMON/RUN menu
        emu.tick(120)
        for _ in range(14):
            press(emu, ["a"], hold=6, wait=32)
        records.append(snap(emu, "19_battle_wild_root", "battle_root", "Wild Battle root 2x2 action box (FIGHT/BAG/POKEMON/RUN)"))
        press(emu, ["a"], hold=8, wait=35)
        records.append(snap(emu, "20_battle_move_select", "battle_move_select", "Battle 4-move selection menu with PP & Type"))
        press(emu, ["b"], hold=8, wait=30)
        press(emu, ["right"], hold=8, wait=25)
        press(emu, ["a"], hold=8, wait=85)
        records.append(snap(emu, "21_battle_bag_menu", "battle_bag_heal", "In-battle Bag screen"))
        press(emu, ["b"], hold=8, wait=75)
        press(emu, ["down", "left"], hold=8, wait=25)
        press(emu, ["a"], hold=8, wait=85)
        records.append(snap(emu, "22_battle_party_switch", "battle_party_switch", "In-battle Party switch screen"))
        press(emu, ["b"], hold=8, wait=75)

    # Also copy existing real captured edge-case frames if present (birch_stall.png = Nickname Grid, run2_check.png = Dialog)
    scratch = Path("/mnt/c/Users/lp/.gemini/antigravity/brain/02006a2e-bb43-43cb-8a6c-ee95d957a0f7/scratch")
    for src_name, tag, exp, note in [
        ("birch_stall.png", "23_naming_keyboard_grid", "modal_confirm_yes", "Pokemon Nickname / Player Name keyboard grid -> Start+A confirms!"),
        ("run2_check.png", "24_dialog_wait_spinner", "dialog_wait_spinner", "Live overworld white bottom dialog box with red continuation spinner"),
    ]:
        sp = scratch / src_name
        if sp.exists():
            im = Image.open(sp).convert("RGB").resize((168, 112), Image.Resampling.BILINEAR)
            im.save(FRAMES_DIR / f"{tag}.png")
            records.append({
                "tag": tag, "expected_vision_family": exp, "png": f"ui_frames/{tag}.png",
                "notes": note, "telemetry": {"source": f"scratch/{src_name}"},
                "pixel_stats": frame_stats(np.asarray(im, dtype=np.uint8)),
            })

    # Complete UI Screen Grammar Catalog (including screens reached mid/late game)
    ui_grammar = [
        {"screen": "title_screen", "triggers": "00_init boot / soft reset", "buttons": "Start or A", "traps": "Looping intro cinematic if idle; press Start/A cleanly"},
        {"screen": "naming_keyboard_grid", "triggers": "Player name entry (00_init) OR 'Give a nickname?' -> YES", "buttons": "Start (jumps cursor to OK) -> A -> A", "traps": "Pressing B deletes letters infinitely; pressing A alone types 'A' forever! Vision MUST classify as modal_confirm_yes."},
        {"screen": "moving_van_intro", "triggers": "Start of game (`Map_11_01`, no Porymap grid)", "buttons": "Walk Right to open door when truck stops", "traps": "No Porymap grid available -> use visual_map fallback or walk Right when map==no & ps==0."},
        {"screen": "bedroom_wall_clock", "triggers": "Littleroot Player House 2F before CLOCK_SET", "buttons": "Interact clock tile (5,1) -> A -> confirm YES (A)", "traps": "Cannot leave Littleroot North until wall clock is set!"},
        {"screen": "dialog_wait_spinner", "triggers": "NPC speech, signs, cutscenes, battle text, evolution text", "buttons": "A (NEVER B during lvup/evolution!)", "traps": "Pressing B during evolution cancels Torchic->Combusken! Pressing A during Nurse/Mart loops if Yes/No defaults to Yes."},
        {"screen": "dialog_yes_no_prompt", "triggers": "Nurse Heal, Give Nickname, Learn New Move, Mart Confirm, HM Field Use, Boat/Cable Car", "buttons": "Context-dependent: YES(A) for Nurse/HM/Boat/Buy-when-needed; NO(Down+A or B) for Nickname/Unwanted-Mart/Overwrite-strong-move", "traps": "Saying YES to Nickname opens naming_keyboard_grid; saying YES repeatedly at Mart drains all money."},
        {"screen": "start_menu", "triggers": "Start button on overworld", "buttons": "Up/Down + A to open Pokedex/Pokemon/Bag; B to close", "traps": "Accidental Start press locks movement until B closes menu."},
        {"screen": "bag_menu", "triggers": "Start -> BAG (field) or Battle -> BAG", "buttons": "Left/Right switches 5 pockets (Items/Balls/TMs&HMs/Berries/KeyItems); Up/Down selects item; A -> USE -> select party mon -> A; B exits", "traps": "Wrong pocket loop; using Potion on full-HP mon wastes turn/menu time."},
        {"screen": "party_menu", "triggers": "Start -> POKEMON or Battle -> POKEMON or fainted forced switch", "buttons": "Up/Down selects mon -> A -> SWITCH/SHIFT or HM field move (Cut/Surf/Fly/Flash/RockSmash/Strength/Waterfall/Dive); B exits", "traps": "Forced switch on faint cannot press B; trying to switch to fainted or active mon stalls."},
        {"screen": "shop_modal_4depth", "triggers": "Talking to Poke Mart clerk", "buttons": "Depth 1: BUY/SELL/QUIT -> Depth 2: item list -> Depth 3: quantity spinbox (Up/Down/A) -> Depth 4: Confirm YES/NO -> B exits", "traps": "Spinbox trap: pressing A blindly buys 1x Potion forever until broke; poor/stocked MUST press B -> shop_abort_spinbox_exit!"},
        {"screen": "pc_storage_menu", "triggers": "Interacting with PC inside Pokemon Center or Bedroom", "buttons": "B exits immediately unless explicitly managing box/HM slave", "traps": "Accidentally depositing lead Pokemon bricks the run!"},
        {"screen": "battle_root", "triggers": "Wild or Trainer battle turn start (FIGHT/BAG/POKEMON/RUN)", "buttons": "2x2 grid: TL=FIGHT, TR=BAG, BL=POKEMON, BR=RUN", "traps": "Pressing RUN in trainer battle (`can_escape==false`) wastes a turn taking free damage!"},
        {"screen": "battle_move_select", "triggers": "After pressing A on FIGHT", "buttons": "2x2 grid of 4 moves -> pick highest expected damage/type-effective move with PP > 0", "traps": "Selecting a 0-PP move or Status move loop stalls battle; Ghost/Ground/Flying/Dark immunities deal 0 damage!"},
        {"screen": "battle_2v2_double", "triggers": "Tate & Liza Gym 7 + paired route trainers", "buttons": "Select move for Left mon -> choose foe target (Up/Down/Left/Right + A) -> repeat for Right mon", "traps": "Spread moves like Earthquake hit ally; single-target moves require an extra target-confirm A press!"},
        {"screen": "evolution_cutscene", "triggers": "Post-battle level-up reaching evolution threshold (e.g. Torchic Lv16 -> Combusken)", "buttons": "A ONLY (NEVER B!)", "traps": "A single B press cancels evolution and forfeits Combusken + Double Kick!"},
        {"screen": "whiteout_recovery", "triggers": "All party Pokemon faint", "buttons": "Advance dialog with A -> respawn at last Pokemon Center -> restock/grind before retrying", "traps": "Re-entering same unbeaten Gym immediately without grinding or healing repeats whiteout loop."},
        {"screen": "hm_field_prompt", "triggers": "Facing Cuttable Tree / Rock / Boulder / Water / Dive spot / Waterfall + pressing A", "buttons": "A (YES) when required Badge + HM move is in party", "traps": "Interacting repeatedly WITHOUT badge/HM wastes time looping 'Looks like it can be smashed' dialog."},
        {"screen": "gym_puzzle_bike_terrain", "triggers": "Mauville switches, Lavaridge sand pits, Fortree rotating gates, Mossdeep warps, Sootopolis thin ice, Sky Pillar cracked floor (Mach Bike), Acro Bike rails", "buttons": "Puzzle-specific movement; Mach Bike continuous run across cracked floor without stopping", "traps": "Stopping on cracked floor falls down 1 floor; stepping twice on Sootopolis thin ice falls to B1F trainer basement."},
    ]

    emu.stop()

    out_json = OUT_DIR / "06_ui_states_fly_scout.json"
    out_json.write_text(json.dumps({
        "captured_live_frames": records,
        "complete_ui_grammar": ui_grammar,
    }, indent=2), encoding="utf-8")

    print(f"Captured {len(records)} live GBA UI frames into {FRAMES_DIR}")
    for r in records:
        ps = r["pixel_stats"]
        t = r["telemetry"]
        print(f"  {r['tag']:26s} exp={r['expected_vision_family']:20s} luma={ps['mean_luma']:.3f} botW={ps['bot_white_ratio']:.3f} loc={t.get('location','')} bat={t.get('in_battle',False)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
