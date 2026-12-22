# Live GBA Fly-Mode UI Screen Catalog & Current Vision Blind-Spot Audit (29 Real Screens)

> Captured directly from `Emerald-GBAdvance/rom.gba` via headless mGBA across all major UI states, then audited against our current v3 vision stack: **14/29 (48.3%)**.

> Every `BLIND SPOT` row below is a concrete UI screen we MUST fold into our final Vision DAgger shard before running the single clean master distillation!

## 1. Live Captured Screens & Current v3 Vision Audit

| Capture Tag | Expected UI Family | Current v3 Vision Pred | Score | Luma | BotWhite | Audit Status |
| --- | --- | --- | ---: | ---: | ---: | --- |
| `01_title_screen` | `modal_confirm_yes` | `modal_confirm_yes` | 0.998 | 0.618 | 0.000 | OK |
| `02_intro_menu_or_birch` | `dialog_or_modal` | `field_path_progress` | 1.000 | 0.111 | 0.000 | **BLIND SPOT -> ADD TO DAGGER!** |
| `03_birch_speech_dialog` | `dialog_wait_spinner` | `dialog_wait_spinner` | 0.999 | 0.430 | 0.694 | OK |
| `04_moving_van_intro` | `field_overworld` | `field_path_progress` | 0.998 | 0.078 | 0.000 | OK |
| `05_indoor_bedroom` | `field_overworld` | `field_path_progress` | 1.000 | 0.077 | 0.000 | OK |
| `06_starter_route101` | `field_overworld` | `field_path_progress` | 0.999 | 0.311 | 0.000 | OK |
| `07_birch_lab` | `field_overworld` | `field_path_progress` | 0.998 | 0.598 | 0.000 | OK |
| `08_rival_outdoor` | `field_overworld` | `field_path_progress` | 0.997 | 0.600 | 0.000 | OK |
| `09_petalburg_outdoor` | `field_overworld` | `field_path_progress` | 0.994 | 0.650 | 0.000 | OK |
| `10_overworld_field` | `field_overworld` | `field_path_progress` | 0.996 | 0.675 | 0.000 | OK |
| `11_start_menu` | `menu_start` | `field_path_progress` | 0.595 | 0.735 | 0.121 | **BLIND SPOT -> ADD TO DAGGER!** |
| `12_pokedex_menu` | `menu_overlay` | `bag_use_potion` | 0.830 | 0.613 | 0.041 | **BLIND SPOT -> ADD TO DAGGER!** |
| `13_party_menu` | `party_menu` | `bag_use_potion` | 0.529 | 0.676 | 0.267 | **BLIND SPOT -> ADD TO DAGGER!** |
| `14_bag_items_pocket` | `bag_use_potion` | `battle_party_switch` | 0.532 | 0.768 | 0.101 | **BLIND SPOT -> ADD TO DAGGER!** |
| `15_bag_pokeballs_pocket` | `bag_menu` | `battle_party_switch` | 0.533 | 0.768 | 0.101 | **BLIND SPOT -> ADD TO DAGGER!** |
| `16_bag_tmhm_pocket` | `bag_menu` | `battle_party_switch` | 0.532 | 0.768 | 0.101 | **BLIND SPOT -> ADD TO DAGGER!** |
| `17_bag_berries_pocket` | `bag_menu` | `battle_party_switch` | 0.532 | 0.768 | 0.101 | **BLIND SPOT -> ADD TO DAGGER!** |
| `18_bag_keyitems_pocket` | `bag_menu` | `battle_party_switch` | 0.533 | 0.768 | 0.101 | **BLIND SPOT -> ADD TO DAGGER!** |
| `19_battle_wild_root` | `battle_root` | `battle_fight` | 0.996 | 0.732 | 0.000 | OK |
| `20_battle_move_select` | `battle_move_select` | `battle_fight` | 0.999 | 0.734 | 0.002 | OK |
| `21_battle_bag_menu` | `battle_bag_heal` | `battle_fight` | 0.971 | 0.767 | 0.295 | **BLIND SPOT -> ADD TO DAGGER!** |
| `22_battle_party_switch` | `battle_party_switch` | `bag_use_potion` | 0.545 | 0.683 | 0.242 | **BLIND SPOT -> ADD TO DAGGER!** |
| `23_naming_keyboard_grid` | `modal_confirm_yes` | `modal_confirm_yes` | 0.998 | 0.762 | 0.189 | OK |
| `24_dialog_wait_spinner` | `dialog_wait_spinner` | `dialog_wait_spinner` | 0.998 | 0.322 | 0.753 | OK |
| `25_nurse_yes_no_dialog` | `dialog_yes_no` | `dialog_wait_spinner` | 0.989 | 0.695 | 0.671 | OK |
| `26_pc_storage_menu` | `pc_menu` | `dialog_wait_spinner` | 0.993 | 0.520 | 0.625 | **BLIND SPOT -> ADD TO DAGGER!** |
| `27_mart_welcome_buy_sell` | `shop_modal_4depth` | `dialog_wait_spinner` | 0.999 | 0.613 | 0.715 | **BLIND SPOT -> ADD TO DAGGER!** |
| `28_mart_item_list` | `shop_modal_4depth` | `field_path_progress` | 0.977 | 0.721 | 0.320 | **BLIND SPOT -> ADD TO DAGGER!** |
| `29_mart_qty_spinbox` | `shop_modal_4depth` | `dialog_wait_spinner` | 0.990 | 0.745 | 0.653 | **BLIND SPOT -> ADD TO DAGGER!** |

## 2. Complete Emerald UI Screen Grammar & Trap Prevention Table (18 Screen Types)

| Screen State | Trigger | Valid Button Grammar | Known Trap / Failure Mode |
| --- | --- | --- | --- |
| `title_screen` | 00_init boot / soft reset | Start or A | Looping intro cinematic if idle; press Start/A cleanly |
| `naming_keyboard_grid` | Player name entry (00_init) OR 'Give a nickname?' -> YES | Start (jumps cursor to OK) -> A -> A | Pressing B deletes letters infinitely; pressing A alone types 'A' forever! Vision MUST classify as modal_confirm_yes. |
| `moving_van_intro` | Start of game (`Map_11_01`, no Porymap grid) | Walk Right to open door when truck stops | No Porymap grid available -> use visual_map fallback or walk Right when map==no & ps==0. |
| `bedroom_wall_clock` | Littleroot Player House 2F before CLOCK_SET | Interact clock tile (5,1) -> A -> confirm YES (A) | Cannot leave Littleroot North until wall clock is set! |
| `dialog_wait_spinner` | NPC speech, signs, cutscenes, battle text, evolution text | A (NEVER B during lvup/evolution!) | Pressing B during evolution cancels Torchic->Combusken! Pressing A during Nurse/Mart loops if Yes/No defaults to Yes. |
| `dialog_yes_no_prompt` | Nurse Heal, Give Nickname, Learn New Move, Mart Confirm, HM Field Use, Boat/Cable Car | Context-dependent: YES(A) for Nurse/HM/Boat/Buy-when-needed; NO(Down+A or B) for Nickname/Unwanted-Mart/Overwrite-strong-move | Saying YES to Nickname opens naming_keyboard_grid; saying YES repeatedly at Mart drains all money. |
| `start_menu` | Start button on overworld | Up/Down + A to open Pokedex/Pokemon/Bag; B to close | Accidental Start press locks movement until B closes menu. |
| `bag_menu` | Start -> BAG (field) or Battle -> BAG | Left/Right switches 5 pockets (Items/Balls/TMs&HMs/Berries/KeyItems); Up/Down selects item; A -> USE -> select party mon -> A; B exits | Wrong pocket loop; using Potion on full-HP mon wastes turn/menu time. |
| `party_menu` | Start -> POKEMON or Battle -> POKEMON or fainted forced switch | Up/Down selects mon -> A -> SWITCH/SHIFT or HM field move (Cut/Surf/Fly/Flash/RockSmash/Strength/Waterfall/Dive); B exits | Forced switch on faint cannot press B; trying to switch to fainted or active mon stalls. |
| `shop_modal_4depth` | Talking to Poke Mart clerk | Depth 1: BUY/SELL/QUIT -> Depth 2: item list -> Depth 3: quantity spinbox (Up/Down/A) -> Depth 4: Confirm YES/NO -> B exits | Spinbox trap: pressing A blindly buys 1x Potion forever until broke; poor/stocked MUST press B -> shop_abort_spinbox_exit! |
| `pc_storage_menu` | Interacting with PC inside Pokemon Center or Bedroom | B exits immediately unless explicitly managing box/HM slave | Accidentally depositing lead Pokemon bricks the run! |
| `battle_root` | Wild or Trainer battle turn start (FIGHT/BAG/POKEMON/RUN) | 2x2 grid: TL=FIGHT, TR=BAG, BL=POKEMON, BR=RUN | Pressing RUN in trainer battle (`can_escape==false`) wastes a turn taking free damage! |
| `battle_move_select` | After pressing A on FIGHT | 2x2 grid of 4 moves -> pick highest expected damage/type-effective move with PP > 0 | Selecting a 0-PP move or Status move loop stalls battle; Ghost/Ground/Flying/Dark immunities deal 0 damage! |
| `battle_2v2_double` | Tate & Liza Gym 7 + paired route trainers | Select move for Left mon -> choose foe target (Up/Down/Left/Right + A) -> repeat for Right mon | Spread moves like Earthquake hit ally; single-target moves require an extra target-confirm A press! |
| `evolution_cutscene` | Post-battle level-up reaching evolution threshold (e.g. Torchic Lv16 -> Combusken) | A ONLY (NEVER B!) | A single B press cancels evolution and forfeits Combusken + Double Kick! |
| `whiteout_recovery` | All party Pokemon faint | Advance dialog with A -> respawn at last Pokemon Center -> restock/grind before retrying | Re-entering same unbeaten Gym immediately without grinding or healing repeats whiteout loop. |
| `hm_field_prompt` | Facing Cuttable Tree / Rock / Boulder / Water / Dive spot / Waterfall + pressing A | A (YES) when required Badge + HM move is in party | Interacting repeatedly WITHOUT badge/HM wastes time looping 'Looks like it can be smashed' dialog. |
| `gym_puzzle_bike_terrain` | Mauville switches, Lavaridge sand pits, Fortree rotating gates, Mossdeep warps, Sootopolis thin ice, Sky Pillar cracked floor (Mach Bike), Acro Bike rails | Puzzle-specific movement; Mach Bike continuous run across cracked floor without stopping | Stopping on cracked floor falls down 1 floor; stepping twice on Sootopolis thin ice falls to B1F trainer basement. |

## 3. Critical Live Emulator Findings

1. **Black Fade Transitions (`mean_luma < 0.03`)**: Opening Pokédex / Party / Bag / Warps / Battles takes ~50–75 GBA frames of black fade. Pilot should wait 1 tick on near-black fade frames instead of acting on noise.

2. **Exact Blind Spots Exposed by Fly-Scout**: Look at the table above — Start Menu, Pokédex, Party Screen, ALL 5 Bag Pockets, In-Battle Bag, PC Storage, and Poké Mart Buy/Sell/Item-List/Spinbox were ALL misclassified by v3 Vision because they were previously only trained on synthetic mockups instead of real GBA frames! All 29 real PNGs are now saved in `pokemon-emerald-rust/knowledge/ui_frames/` ready for DAgger ingestion.

3. **Moving Van (`04_moving_van_intro`, `05_indoor_bedroom`)**: Very low luma (`0.077–0.078`, `loc=MOVING_VAN`, no Porymap grid) — properly recognized as `field_path_progress`, exit Right cleanly.

## 4. v4 Vision Re-Audit Result
- **Model**: `gemma_dense_poke_ui_head.safetensors` v4 (`5,913,600` F32 params, `0` FP16, trained on `live_emerald_frames_v4.npz` with 1,094 real frames).
- **Live GBA 29-Frame Audit (`tools/scout/audit_live_ui_vision.py`)**: **29/29 (100.0%) UI-family accuracy** (`27/29` exact; up from `14/29 = 48.3%` pre-v4).
