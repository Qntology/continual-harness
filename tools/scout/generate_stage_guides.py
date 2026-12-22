"""Generate complete sequential Stage 00 -> Stage 09 (Hall of Fame) guides directly from
01_pokedex_moves_items.json, 02_world_atlas_518.json, and 04_encounters_trainers_marts.json.

Outputs:
  - pokemon-emerald-rust/knowledge/05_stages/stages_master.json
  - pokemon-emerald-rust/knowledge/05_stages/stage_00_intro_to_birch.md .. stage_09_victory_road_e4.md
"""
from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KDIR = ROOT / "pokemon-emerald-rust" / "knowledge"
SDIR = KDIR / "05_stages"

STAGES = [
    {
        "id": "stage_00",
        "file": "stage_00_intro_to_birch.md",
        "title": "Stage 00 — Intro, Moving Van, Clock, Starter & Rival (00_init → 04_rival / RECEIVED_POKEDEX)",
        "segment": "Stage 1 (Track 2 Official Splits 00_init → 04_rival)",
        "clear_conditions": [
            "Complete Title Screen, Birch Intro, Gender & Player Name entry (`PLAYER_NAME_SET`, `INTRO_CUTSCENE_COMPLETE`)",
            "Exit Moving Van (`InsideOfTruck` / `Map_11_01`) into Littleroot Town (`LITTLEROOT_TOWN`)",
            "Enter Player House 1F → 2F → set Wall Clock (`5,1`) (`CLOCK_SET`) → Mom cutscene",
            "Visit Rival's House 1F → 2F → interact with Poké Ball / meet Rival (`RIVAL_HOUSE`, `RIVAL_BEDROOM`)",
            "Step North onto Route 101 → trigger Birch Rescue (`ROUTE_101`) → pick Starter from Birch's Bag (`STARTER_CHOSEN`) → defeat Lv 2 Zigzagoon (NOTE: escape disabled!)",
            "Handle post-battle 'Give a nickname?' prompt cleanly (if YES -> Naming Keyboard Grid `Start+A`!)",
            "Leave Birch's Lab (`BIRCH_LAB_VISITED`) → pass Oldale Town (`OLDALE_TOWN`) → defeat Rival on Route 103 (`ROUTE_103`)",
            "Return to Birch's Lab → receive Pokédex & 5 Poké Balls (`RECEIVED_POKEDEX`) + Running Shoes from Mom",
        ],
        "maps": [
            "InsideOfTruck", "LittlerootTown",
            "LittlerootTown_BrendansHouse_1F", "LittlerootTown_BrendansHouse_2F",
            "LittlerootTown_MaysHouse_1F", "LittlerootTown_MaysHouse_2F",
            "LittlerootTown_ProfessorBirchsLab", "Route101",
            "OldaleTown", "OldaleTown_PokemonCenter_1F", "OldaleTown_Mart", "Route103",
        ],
        "boss_names": ["MAY", "BRENDAN"],
        "boss_lv_range": (4, 6),
        "gym_puzzle": "None (Intro tutorial: Wall Clock bg_event at (5,1), Birch's Bag interact, Route 101 girl roadblock until Clock+Rival met, Oldale footprint-man roadblock until Pokédex obtained).",
        "hms_key_items": ["Starter Pokémon (Lv 5)", "Potion (Bedroom PC optional)", "Pokédex", "5× Poké Ball", "Running Shoes"],
        "ui_screens": ["title_screen", "birch_intro_dialog", "naming_keyboard_grid", "moving_van_intro", "bedroom_wall_clock", "dialog_wait_spinner", "dialog_yes_no_prompt", "battle_wild_root", "battle_trainer_root"],
        "failure_traps": [
            "Nickname Naming Keyboard Grid (`birch_stall.png`): pressing B deletes letters forever, pressing A types 'A' forever -> Vision `modal_confirm_yes` dispatches `[Start, A, A]`!",
            "Moving Van (`Map_11_01`): no Porymap grid -> must exit Right cleanly using visual_map fallback / neural `field_path_progress`.",
            "Birch rescue Zigzagoon (`can_escape == false`): never press RUN!",
            "Oldale Town West exit blocked by Old Man (`OldaleTown_EventScript_BlockedPath`) until Rival on Route 103 is defeated and Pokédex is received!",
        ],
    },
    {
        "id": "stage_01",
        "file": "stage_01_gym1_roxanne.md",
        "title": "Stage 01 — Route 102, Petalburg Gym Tutorial, Petalburg Woods & Gym 1 Roxanne (STONE_BADGE)",
        "segment": "Stage 1 (Track 2 Official Finish — Splits 05_petalburg → 06_road → FIRST_GYM_COMPLETE)",
        "clear_conditions": [
            "Traverse Route 102 (`ROUTE_102`) into Petalburg City (`PETALBURG_CITY`)",
            "Enter Petalburg Gym Lobby (`PetalburgCity_Gym`, 9×112 sliced to 9×8 lobby `offset_y=105`!) → meet Norman (`DAD_FIRST_MEETING`) → complete Wally's Ralts catching tutorial (`GYM_EXPLANATION`)",
            "Clear Petalburg City West exit (Gym Guide Boy stops escort-pushback once `GYM_EXPLANATION` is set!) → Route 104 South (`ROUTE_104_SOUTH`)",
            "Traverse Petalburg Woods (`PETALBURG_WOODS`) → defeat Team Aqua Grunt ambush (`TEAM_AQUA_GRUNT_DEFEATED`, receive Great Ball / save Devon Researcher) → exit North to Route 104 North (`ROUTE_104_NORTH`)",
            "Cross Route 104 bridge into Rustboro City (`RUSTBORO_CITY`), heal/restock at Center/Mart, optional Cutter's House (HM01 Cut)",
            "Enter Rustboro Gym (`RUSTBORO_GYM_ENTERED`) → defeat Gym Trainers + Leader Roxanne (`ROXANNE_DEFEATED`, `FLAG_BADGE01_GET` -> `FIRST_GYM_COMPLETE`!)",
        ],
        "maps": [
            "Route102", "PetalburgCity", "PetalburgCity_PokemonCenter_1F", "PetalburgCity_Mart", "PetalburgCity_Gym",
            "Route104", "PetalburgWoods", "Route104_PrettyPetalFlowerShop",
            "RustboroCity", "RustboroCity_PokemonCenter_1F", "RustboroCity_Mart", "RustboroCity_CuttersHouse", "RustboroCity_Gym",
            "Route116", "RusturfTunnel",
        ],
        "boss_names": ["ROXANNE"],
        "boss_lv_range": (12, 16),
        "gym_puzzle": "Rustboro Gym: straight-line rock-type trainer corridor (can walk around side trainers or fight them for XP to hit Lv 16 Combusken Double Kick!).",
        "hms_key_items": ["HM01 Cut (Rustboro Cutter's House)", "Stone Badge (unlocks HM01 Cut)", "TM39 Rock Tomb", "Great Ball (Petalburg Woods)"],
        "ui_screens": ["field_overworld", "dialog_wait_spinner", "dialog_yes_no_prompt", "shop_modal_4depth", "bag_use_potion", "battle_trainer_root", "battle_move_select", "battle_bag_heal", "evolution_cutscene"],
        "failure_traps": [
            "Petalburg City Gym Guide Boy (`coord_event` escort pushback) pushes player back until Norman/Wally tutorial completes -> `escorted_back` detection blocks west edge until `progress_epoch` advances!",
            "Petalburg Gym subgrid mismatch (raw y=111 vs 9×8 lobby `offset_y=105`) -> generic `subgrid_origin` rebasing solves it cleanly!",
            "Evolution B-Cancel at Lv 16 (`Torchic -> Combusken + Double Kick`): NEVER press B when `lvup == 1`!",
            "Rusturf Tunnel Breakable Rocks (Route 116 detour before Roxanne): `HM06_ROCK_SMASH` objects MUST be in A* `solid_obstacles` and NOT in `interactable_objects` until Rock Smash + Dynamo Badge owned!",
            "Roxanne carries 2× Potion and Nosepass holds Oran Berry + `ROCK TOMB` (Rock is super-effective vs Fire Torchic, neutral vs Fighting Combusken! Lv 16 Combusken Double Kick or Lv 14+ Mudkip Water Gun / Treecko Absorb clears reliably).",
        ],
    },
    {
        "id": "stage_02",
        "file": "stage_02_gym2_brawly.md",
        "title": "Stage 02 — Devon Goods, Rusturf Tunnel, Mr. Briney Ferry, Granite Cave & Gym 2 Brawly (KNUCKLE_BADGE)",
        "segment": "Mid-Game Expansion — Gym 2",
        "clear_conditions": [
            "Exit Rustboro Gym → chase Aqua Grunt east onto Route 116 → enter Rusturf Tunnel → defeat Aqua Grunt → rescue Peeko & recover Devon Goods",
            "Return Devon Goods to Researcher in Rustboro → visit Devon Corp 3F President → receive **Letter** (for Steven) & **PokéNav**",
            "Return South through Petalburg Woods to Route 104 South → enter Mr. Briney's Cottage (`Route104_MrBrineysHouse`) → sail to **Dewford Town**",
            "In Dewford Town: visit Fisherman for Old Rod, visit Dewford Hall (optional), enter **Granite Cave 1F** → receive **HM05 Flash** from Hiker",
            "Enter **Dewford Gym** (darkness expands as you defeat trainers!) → defeat Gym 2 Leader **Brawly** (`FLAG_BADGE02_GET`, unlocks HM05 Flash)",
            "Navigate Granite Cave 1F → B1F (dark cave, `requires_flash=true`) → B2F → Steven's Room → deliver **Letter** to Steven (receive TM47 Steel Wing)",
            "Talk to Mr. Briney on Dewford beach → sail to **Slateport City (Route 109)**",
        ],
        "maps": [
            "RustboroCity_DevonCorp_1F", "RustboroCity_DevonCorp_2F", "RustboroCity_DevonCorp_3F",
            "Route116", "RusturfTunnel", "Route104_MrBrineysHouse",
            "DewfordTown", "DewfordTown_PokemonCenter_1F", "DewfordTown_Gym",
            "Route106", "GraniteCave_1F", "GraniteCave_B1F", "GraniteCave_B2F", "GraniteCave_StevensRoom",
        ],
        "boss_names": ["BRAWLY"],
        "boss_lv_range": (16, 20),
        "gym_puzzle": "Dewford Gym: visibility radius starts small and expands as gym trainers are defeated (Porymap walkability grid stays fully visible to A*!). Granite Cave B1F/B2F: `requires_flash=true` + cracked floor / muddy slope on upper optional floor (Mach Bike not needed for Steven's lower path!).",
        "hms_key_items": ["Devon Goods", "Letter", "PokéNav", "HM05 Flash (Granite Cave 1F)", "Knuckle Badge (unlocks HM05 Flash)", "TM08 Bulk Up"],
        "ui_screens": ["dialog_yes_no_prompt", "hm_field_prompt", "battle_trainer_root", "battle_bag_heal", "party_menu"],
        "failure_traps": [
            "Mr. Briney boat dialogue (`DewfordTown` / `Route104_MrBrineysHouse`): requires YES/destination menu selection (`Slateport` unlocks ONLY after delivering Letter to Steven!).",
            "Granite Cave B1F/B2F darkness (`requires_flash=true`): dark vision frames MUST NOT trick vision into thinking it's a black fade or title screen; navigate by map graph or use HM05 Flash.",
            "Brawly's Makuhita (Lv 19, `BULK UP` + `VITAL THROW` + Sitrus Berry + 2× Super Potion): hits very hard physically — bring Lv 20+ or Flying/Psychic/Special attacker (e.g. Taillow/Wingull/Kadabra/Combusken Peck/Ember).",
        ],
    },
    {
        "id": "stage_03",
        "file": "stage_03_gym3_wattson.md",
        "title": "Stage 03 — Slateport Museum, Route 110 Rival, Mauville Bike & Gym 3 Wattson (DYNAMO_BADGE)",
        "segment": "Mid-Game Expansion — Gym 3",
        "clear_conditions": [
            "Arrive at Route 109 beach → walk North into **Slateport City**",
            "Visit **Stern's Shipyard 1F** (talk to Dock) → clears Aqua Grunt line blocking **Oceanic Museum**!",
            "Pay 50 Pokédollars to enter Oceanic Museum 1F → go to 2F → deliver Devon Goods to Capt. Stern → defeat 2 Team Aqua Grunts + Archie cutscene",
            "Head North onto **Route 110** → defeat **Rival ambush** (notorious Marshtomp/Combusken/Grovyle Lv 20 spike!) → arrive in **Mauville City**",
            "In Mauville City: get **HM06 Rock Smash** (House1), get **Mach Bike / Acro Bike** from Rydel's Cycles (free!), defeat **Wally** outside Mauville Gym",
            "Enter **Mauville Gym** → step on electric floor switches to deactivate barriers → defeat Gym 3 Leader **Wattson** (`FLAG_BADGE03_GET`, unlocks HM06 Rock Smash)",
        ],
        "maps": [
            "Route109", "SlateportCity", "SlateportCity_PokemonCenter_1F", "SlateportCity_Mart",
            "SlateportCity_SternsShipyard_1F", "SlateportCity_OceanicMuseum_1F", "SlateportCity_OceanicMuseum_2F",
            "Route110", "MauvilleCity", "MauvilleCity_PokemonCenter_1F", "MauvilleCity_Mart",
            "MauvilleCity_BikeShop", "MauvilleCity_House1", "MauvilleCity_Gym",
        ],
        "boss_names": ["WATTSON", "WALLY", "MAY", "BRENDAN"],
        "boss_lv_range": (16, 25),
        "gym_puzzle": "Mauville Gym: floor switch `coord_events` toggle horizontal/vertical electric barriers on/off — requires tracking switch states / dynamic virtual barrier updates after stepping on switches.",
        "hms_key_items": ["HM06 Rock Smash (Mauville House1)", "Mach Bike / Acro Bike (Rydel's Cycles)", "Dynamo Badge (unlocks HM06 Rock Smash)", "TM34 Shock Wave"],
        "ui_screens": ["dialog_yes_no_prompt", "shop_modal_4depth", "bag_menu", "party_menu", "battle_trainer_root", "gym_puzzle_bike_terrain"],
        "failure_traps": [
            "Slateport Oceanic Museum entrance blocked by Aqua Grunts until you talk to Dock in Stern's Shipyard 1F, and requires 50₽ fee (`SlateportCity_OceanicMuseum_1F_EventScript_PayEntranceFeeLeft`).",
            "Route 110 Rival (Lv 18–20, starter evolved + Wailmer/Numel/Shroomish): biggest early difficulty spike in Emerald — heal before crossing under Cycling Road!",
            "Wattson's Magneton (Lv 22, Steel/Electric — resists Normal/Flying/Grass/Ice/Rock, immune to Poison; 4× weak to Ground, 2× weak to Fire/Fighting!) + Manectric (Lv 24) + 2× Super Potion.",
        ],
    },
    {
        "id": "stage_04",
        "file": "stage_04_gym4_flannery.md",
        "title": "Stage 04 — Fiery Path, Fallarbor, Meteor Falls, Mt. Chimney Maxie & Gym 4 Flannery (HEAT_BADGE)",
        "segment": "Mid-Game Expansion — Gym 4",
        "clear_conditions": [
            "Teach **HM06 Rock Smash** to a party Pokémon → smash rocks blocking Route 111 South (and optional Rusturf Tunnel shortcut for **HM04 Strength**!)",
            "Head North on Route 111 → Route 112 (avoid desert sandstorm without Go-Goggles; cable car blocked by Magma Grunts) → pass through **Fiery Path** → Route 111 North → Route 113 (ash grass) → **Fallarbor Town**",
            "Head West through Route 114 → enter **Meteor Falls 1F 1R** → witness Team Magma stealing Meteorite cutscene (`MeteorFalls_1F_1R_EventScript_MagmaStealsMeteoriteScene`)",
            "Backtrack to Route 112 Cable Car (now unblocked!) → ride to **Mt. Chimney** → defeat Magma Grunts, Admin Tabitha, and **Magma Leader Maxie** → recover **Meteorite**",
            "Descend **Jagged Pass** (96 one-way ledges!) → arrive in **Lavaridge Town**",
            "Enter **Lavaridge Gym** (1F ↔ B1F hot-spring sand warp pit puzzle!) → defeat Gym 4 Leader **Flannery** (`FLAG_BADGE04_GET`, unlocks HM04 Strength) → exit Gym → Rival gives **Go-Goggles**",
        ],
        "maps": [
            "Route111", "Route112", "Route112_CableCarStation", "FieryPath",
            "Route113", "FallarborTown", "FallarborTown_PokemonCenter_1F", "FallarborTown_Mart",
            "Route114", "MeteorFalls_1F_1R", "MtChimney", "MtChimney_CableCarStation", "JaggedPass",
            "LavaridgeTown", "LavaridgeTown_PokemonCenter_1F", "LavaridgeTown_Mart",
            "LavaridgeTown_Gym_1F", "LavaridgeTown_Gym_B1F",
        ],
        "boss_names": ["MAXIE", "TABITHA", "FLANNERY"],
        "boss_lv_range": (24, 30),
        "gym_puzzle": "Lavaridge Gym (1F & B1F): stepping into specific sand-pit warps launches the player between B1F and 1F (with `TRAINER_TYPE_BURIED` trainers hidden in sand!). Both maps are in `ascii_map_loader.MAP_OVERRIDES`.",
        "hms_key_items": ["HM04 Strength (Rusturf Tunnel via Rock Smash)", "Meteorite", "Heat Badge (unlocks HM04 Strength)", "TM50 Overheat", "Go-Goggles (Rival post-Flannery)"],
        "ui_screens": ["hm_field_prompt", "gym_puzzle_bike_terrain", "battle_trainer_root", "battle_bag_heal", "shop_modal_4depth"],
        "failure_traps": [
            "Route 111 Desert pushes player back (`Go-Goggles` required) until AFTER Flannery — must route west via Route 112 -> Fiery Path!",
            "Cable Car blocked by Magma Grunts until Meteor Falls cutscene triggers (`VAR_METEOR_FALLS_STATE`).",
            "Jagged Pass has 96 one-way ledges (`JUMP_SOUTH`) + buried/narrow trainers -> one-way descent to Lavaridge.",
            "Flannery's Torkoal (Lv 29, White Herb + `OVERHEAT` + `ATTRACT` + `BODY SLAM` + 2× Hyper Potion) hits like a truck; heal/switch around Overheat drops.",
        ],
    },
    {
        "id": "stage_05",
        "file": "stage_05_gym5_norman.md",
        "title": "Stage 05 — Return to Petalburg Gym Multi-Room Gauntlet & Gym 5 Norman (BALANCE_BADGE + HM03 Surf)",
        "segment": "Mid-Game Expansion — Gym 5",
        "clear_conditions": [
            "Return to **Petalburg City** (south from Route 111/Mauville → Verdanturf/Rusturf Tunnel → Rustboro → Route 104 → Petalburg)",
            "Enter **Petalburg City Gym** (now with 4 badges -> full 9×112 multi-room gym unlocked instead of 9×8 lobby!)",
            "Choose left/right stat-themed doors (Speed/Accuracy/Confusion/Defense/Recovery/Strength/OHKO) defeating 3 trainers along the chosen path to reach Norman's room",
            "Defeat Gym 5 Leader **Norman** (`FLAG_BADGE05_GET`, unlocks HM03 Surf)",
            "Automatically escorted to **Wally's House** (`PetalburgCity_WallysHouse`) → receive **HM03 Surf**!",
            "Teach **HM03 Surf** to a Water/compatible party Pokémon (unlocks East Hoenn across Route 118!)",
        ],
        "maps": [
            "VerdanturfTown", "VerdanturfTown_PokemonCenter_1F", "VerdanturfTown_Mart", "Route117",
            "PetalburgCity", "PetalburgCity_Gym", "PetalburgCity_WallysHouse",
        ],
        "boss_names": ["NORMAN"],
        "boss_lv_range": (27, 32),
        "gym_puzzle": "Petalburg Gym (`9×112` tall sliced indoor map!): series of stacked rooms connected by left/right doors that unlock ONLY after defeating that room's trainer. Watch `subgrid_origin` vs full 9×112 coordinates!",
        "hms_key_items": ["Balance Badge (unlocks HM03 Surf)", "HM03 Surf (Wally's Dad)", "TM42 Facade"],
        "ui_screens": ["field_overworld", "battle_trainer_root", "battle_bag_heal", "battle_party_switch", "party_menu", "bag_menu"],
        "failure_traps": [
            "Norman's Slaking (Lv 31, `FACADE` + `YAWN` + `FEINT ATTACK` + `COUNTER`, ability Truant attacks every other turn! + 2× Hyper Potion): massive physical damage — abuse Truant turns to heal/attack, watch out for Counter against physical Fighting moves!",
            "Room doors stay locked until current room's trainer is defeated -> gym clearing logic MUST fight room trainer before exiting door.",
            "Must have a Pokémon capable of learning **HM03 Surf** (e.g. Mudkip/Marshtomp, Zigzagoon/Linoone, Pelipper, Tentacool, Marill) before crossing Route 118!",
        ],
    },
    {
        "id": "stage_06",
        "file": "stage_06_gym6_winona.md",
        "title": "Stage 06 — Route 118 Surf, Weather Institute, Route 119 Rival, Devon Scope Kecleon & Gym 6 Winona (FEATHER_BADGE)",
        "segment": "Mid-Game Expansion — Gym 6",
        "clear_conditions": [
            "From Mauville City head East to **Route 118** → Surf across water (`water_surf`) → Steven cutscene (`Route118_EventScript_StevenTrigger0`)",
            "Head North through **Route 119** (898 tall grass tiles + Acro Bike optional paths) → enter **Weather Institute 1F & 2F** → defeat Aqua Grunts & **Aqua Admin Shelly** → receive **Castform** (Lv 25)",
            "Cross Route 119 bridge → defeat **Rival** → receive **HM02 Fly** → arrive in **Fortree City**",
            "Fortree Gym entrance is blocked by an **invisible `OBJ_EVENT_GFX_KECLEON`**! Head East to **Route 120** bridge → meet **Steven** → battle Kecleon → receive **Devon Scope**",
            "Return to Fortree City → face invisible Kecleon in front of Gym + press `A` (use Devon Scope) → enter **Fortree Gym**",
            "Solve **Fortree Gym** rotating turnstile gate puzzle → defeat Gym 6 Leader **Winona** (`FLAG_BADGE06_GET`, unlocks HM02 Fly)",
        ],
        "maps": [
            "Route118", "Route119", "Route119_WeatherInstitute_1F", "Route119_WeatherInstitute_2F",
            "FortreeCity", "FortreeCity_PokemonCenter_1F", "FortreeCity_Mart", "FortreeCity_Gym", "Route120",
        ],
        "boss_names": ["SHELLY", "WINONA", "MAY", "BRENDAN"],
        "boss_lv_range": (28, 34),
        "gym_puzzle": "Fortree Gym: rotating wooden turnstile gates (`ROTATING` / push-direction gates) that swing 90° when walked into from one side — requires directional approach.",
        "hms_key_items": ["Castform (Weather Institute)", "HM02 Fly (Route 119 Rival)", "Devon Scope (Route 120 Steven)", "Feather Badge (unlocks HM02 Fly)", "TM40 Aerial Ace"],
        "ui_screens": ["hm_field_prompt", "dialog_yes_no_prompt", "gym_puzzle_bike_terrain", "battle_trainer_root", "battle_bag_heal"],
        "failure_traps": [
            "Invisible Kecleon blocking Fortree Gym (`DEVON_SCOPE_INVISIBLE`): MUST NOT infinitely bump into it before owning Devon Scope — treat as static obstacle until Devon Scope is obtained (`progress_epoch` advances!), then interact (`A`) to clear!",
            "Route 119 has 898 tall grass tiles + rain weather -> keep Super Repels or high level + potions.",
            "Winona's Altaria (Lv 33, `DRAGON DANCE` + `EARTHQUAKE` + `AERIAL ACE` + `DRAGON BREATH` + 2× Hyper Potion): 4× weak to Ice (`ICE BEAM` / Castform Hail+Powder Snow), watch out if it sets up Dragon Dance!",
        ],
    },
    {
        "id": "stage_07",
        "file": "stage_07_gym7_tate_liza.md",
        "title": "Stage 07 — Mt. Pyre, Magma & Aqua Hideouts, Lilycove, Mossdeep & Gym 7 Tate & Liza 2v2 (MIND_BADGE + HM08 Dive)",
        "segment": "Late-Game Expansion — Gym 7",
        "clear_conditions": [
            "Traverse Route 120 → Route 121 → Surf South to **Route 122 / Mt. Pyre** → climb to **Mt. Pyre Summit** → Aqua steals Blue Orb → receive **Magma Emblem** from Old Lady",
            "Travel to **Jagged Pass** (via Fly/return) → Magma Emblem opens **Magma Hideout** → traverse Strength/Rock Smash boulders → defeat Grunts, Tabitha & **Maxie** (awakens Groudon)",
            "Go to **Slateport Harbor** → witness Aqua stealing Capt. Stern's Submarine!",
            "Head East through Route 121 → **Lilycove City** (defeat Rival outside Dept. Store optional/story; huge **Lilycove Dept. Store** sells Hyper Potions, Full Heals, Revives, Ultra Balls, TMs!)",
            "Surf NE from Lilycove beach into **Aqua Hideout** (warp-pad puzzle! Optional **Master Ball** on B1F!) → defeat **Aqua Admin Matt** → Aqua Grunts & Wailmer blocking Lilycove East sea disappear (`FLAG_HIDE_LILYCOVE_CITY_AQUA_GRUNTS`)!",
            "Surf East across **Route 124** (4,398 water tiles!) → **Mossdeep City**",
            "Enter **Mossdeep Gym** (emerald rotating statue / warp-pad puzzle!) → defeat Gym 7 Leaders **Tate & Liza** (**2v2 DOUBLE BATTLE!** `FLAG_BADGE07_GET`, unlocks HM08 Dive)",
            "Enter **Mossdeep Space Center 1F & 2F** → defeat Magma Grunts → partner with **Steven** in a **2v2 Double Battle** vs Maxie & Tabitha → visit **Steven's House** → receive **HM08 Dive**!",
        ],
        "maps": [
            "Route121", "Route122", "MtPyre_1F", "MtPyre_Exterior", "MtPyre_Summit",
            "MagmaHideout_1F", "MagmaHideout_2F_1R", "MagmaHideout_3F_1R", "MagmaHideout_4F",
            "SlateportCity_Harbor", "LilycoveCity", "LilycoveCity_PokemonCenter_1F",
            "LilycoveCity_DepartmentStore_1F", "LilycoveCity_DepartmentStore_2F",
            "AquaHideout_1F", "AquaHideout_B1F", "AquaHideout_B2F",
            "Route124", "MossdeepCity", "MossdeepCity_PokemonCenter_1F", "MossdeepCity_Mart",
            "MossdeepCity_Gym", "MossdeepCity_SpaceCenter_1F", "MossdeepCity_SpaceCenter_2F", "MossdeepCity_StevensHouse",
        ],
        "boss_names": ["MAXIE", "MATT", "TATE&LIZA", "TATELIZA"],
        "boss_lv_range": (37, 43),
        "gym_puzzle": "Mossdeep Gym (Emerald version): stepping on colored floor switches rotates linked statues redirecting arrow tiles to reach Tate & Liza. Aqua Hideout: directional warp-pad matrix.",
        "hms_key_items": ["Magma Emblem", "Master Ball (Aqua Hideout B1F, missable!)", "Mind Badge (unlocks HM08 Dive)", "TM04 Calm Mind", "HM08 Dive (Steven's House)"],
        "ui_screens": ["battle_2v2_double", "battle_bag_heal", "battle_party_switch", "shop_modal_4depth", "gym_puzzle_bike_terrain", "hm_field_prompt"],
        "failure_traps": [
            "Lilycove East sea blocked by Wailmer/Aqua Grunt (`FLAG_HIDE_LILYCOVE_CITY_AQUA_GRUNTS`) until BOTH Slateport Submarine cutscene AND Aqua Hideout Matt are cleared!",
            "**Tate & Liza 2v2 Double Battle** (Lv 41 Claydol, Lv 41 Xatu, Lv 42 Lunatone, Lv 42 Solrock + 4× Hyper Potion, `EARTHQUAKE`, `CALM MIND`, `SOLARBEAM`, `SUNNY DAY`): hardest gym in Emerald! Requires 2v2 target selection (`battle_2v2_foe_focus`), Water/Dark/Ghost/Ice/Grass attackers, and avoiding Earthquake ally damage.",
            "Mossdeep Space Center 2v2 tag battle with Steven: MUST heal party before entering 2F!",
        ],
    },
    {
        "id": "stage_08",
        "file": "stage_08_gym8_wallace_juan.md",
        "title": "Stage 08 — Seafloor Cavern Dive, Sootopolis, Sky Pillar Rayquaza & Gym 8 Juan Ice Puzzle (RAIN_BADGE + HM07 Waterfall)",
        "segment": "Late-Game Expansion — Gym 8",
        "clear_conditions": [
            "Teach **HM08 Dive** (+ have **HM03 Surf**, **HM04 Strength**, **HM06 Rock Smash** in party!)",
            "Surf South from Mossdeep through **Route 127 → Route 128** → Dive (`deep_dive`) to **Underwater_Route128** → enter submarine cavern → resurface in **Seafloor Cavern**",
            "Solve **Seafloor Cavern** Strength boulder + Ocean Current (`Room 6/7`) puzzles → Room 9 (`27×46` tall sliced!) → defeat **Aqua Leader Archie** → Kyogre awakens!",
            "Surf West to **Route 126** → Dive into crater (`Underwater_Route126` → `Underwater_SootopolisCity`) → resurface inside **Sootopolis City**",
            "Talk to Steven & Wallace → enter **Cave of Origin** → tell Wallace Rayquaza is at **Sky Pillar**",
            "Surf/Fly to **Route 131** → enter **Sky Pillar** (1st visit has NO cracked-floor Mach Bike requirement — floors are intact during story!) → reach **Sky Pillar Top** → awaken **Rayquaza**",
            "Return to **Sootopolis City** → witness Rayquaza calming Kyogre & Groudon → receive **HM07 Waterfall** from Wallace!",
            "Enter **Sootopolis Gym** → solve 3-stage **thin-ice Hamiltonian puzzle** (`SootopolisCity_Gym_1F`, 64 ice tiles — step on every ice tile ONCE without stepping twice!) → defeat Gym 8 Leader **Juan** (`FLAG_BADGE08_GET`, unlocks HM07 Waterfall)",
        ],
        "maps": [
            "Route127", "Route128", "Underwater_Route128", "Underwater_SeafloorCavern",
            "SeafloorCavern_Entrance", "SeafloorCavern_Room1", "SeafloorCavern_Room6", "SeafloorCavern_Room7", "SeafloorCavern_Room9",
            "Route126", "Underwater_Route126", "Underwater_SootopolisCity",
            "SootopolisCity", "SootopolisCity_PokemonCenter_1F", "SootopolisCity_Mart",
            "CaveOfOrigin_Entrance", "CaveOfOrigin_1F", "CaveOfOrigin_B1F",
            "Route131", "SkyPillar_Entrance", "SkyPillar_1F", "SkyPillar_2F", "SkyPillar_3F", "SkyPillar_4F", "SkyPillar_5F", "SkyPillar_Top",
            "SootopolisCity_Gym_1F", "SootopolisCity_Gym_B1F",
        ],
        "boss_names": ["ARCHIE", "JUAN"],
        "boss_lv_range": (41, 47),
        "gym_puzzle": "Sootopolis Gym 1F: 3 thin-ice patches (`THIN_ICE` -> `CRACKED_ICE` -> fall to B1F trainer basement!). Requires single-visit Hamiltonian path solver (`puzzle_ice_slide`) stepping on every ice tile in the patch exactly once before stepping on the north stairs!",
        "hms_key_items": ["HM07 Waterfall (Wallace in Sootopolis)", "Rain Badge (unlocks HM07 Waterfall)", "TM03 Water Pulse"],
        "ui_screens": ["hm_field_prompt", "gym_puzzle_bike_terrain", "battle_trainer_root", "battle_bag_heal", "battle_party_switch"],
        "failure_traps": [
            "Seafloor Cavern requires **4 HMs simultaneously** (Surf, Dive, Strength, Rock Smash) + ocean currents in Rooms 6–7!",
            "Sootopolis Gym thin ice (`64` tiles): stepping on any cracked ice tile a 2nd time drops you into B1F full of trainers -> MUST solve without revisiting tiles (`puzzle_ice_slide`)!",
            "Juan's Kingdra (Lv 46, `DOUBLE TEAM` + `REST` + Chesto Berry + `ICE BEAM` + `WATER PULSE` + 2× Hyper Potion): stall nightmare if allowed to stack Double Team — burst down fast or use guaranteed-hit moves (`AERIAL ACE`, `SHOCK WAVE`, `FAINT ATTACK`)!",
        ],
    },
    {
        "id": "stage_09",
        "file": "stage_09_victory_road_e4.md",
        "title": "Stage 09 — Ever Grande Waterfall, Victory Road Gauntlet & Pokémon League (Elite Four + Champion Wallace -> Hall of Fame)",
        "segment": "Full-Game Finale — Hall of Fame",
        "clear_conditions": [
            "Teach **HM07 Waterfall** (+ carry **Surf, Strength, Rock Smash, Flash**) → Surf East from Route 128 to **Ever Grande City** → climb **96-tile Waterfall** → heal at Ever Grande South Center",
            "Traverse **Victory Road** (`1F` 46×45 tall sliced, `B1F` dark cave `requires_flash=true`, `B2F` dark cave + 18 waterfall tiles) → defeat **Wally ambush** (`VictoryRoad_1F_EventScript_WallyBattleTrigger1`)",
            "Arrive at **Ever Grande Pokémon League 1F**: heal party, stock heavily at League Mart (**Full Restore** ×15+, **Hyper Potion** ×15+, **Revive** ×10+, **Full Heal** ×5+)!",
            "Defeat **5 consecutive bosses WITHOUT Pokémon Center heals** (use Field Bag Potions/Revives/Elixirs BETWEEN every room!):",
            "  1. **Elite Four Sidney** (Dark, Lv 46–49, 2× Full Restore)",
            "  2. **Elite Four Phoebe** (Ghost, Lv 48–51, 2× Full Restore — Normal/Fighting IMMUNE!)",
            "  3. **Elite Four Glacia** (Ice, Lv 50–53, 2× Full Restore)",
            "  4. **Elite Four Drake** (Dragon, Lv 52–55, 2× Full Restore)",
            "  5. **Champion Wallace** (Water, Lv 55–58, 4× Full Restore — Milotic Lv 58 `RECOVER` + `TOXIC` + `ICE BEAM` + `SURF`!)",
            "Enter **Hall of Fame** (`EverGrandeCity_HallOfFame`) → `FLAG_SYS_GAME_CLEAR` (`is_champion == true`)!",
        ],
        "maps": [
            "EverGrandeCity", "EverGrandeCity_PokemonCenter_1F",
            "VictoryRoad_1F", "VictoryRoad_B1F", "VictoryRoad_B2F",
            "EverGrandeCity_PokemonLeague_1F",
            "EverGrandeCity_SidneysRoom", "EverGrandeCity_PhoebesRoom",
            "EverGrandeCity_GlaciasRoom", "EverGrandeCity_DrakesRoom",
            "EverGrandeCity_ChampionsRoom", "EverGrandeCity_HallOfFame",
        ],
        "boss_names": ["WALLY", "SIDNEY", "PHOEBE", "GLACIA", "DRAKE", "WALLACE"],
        "boss_lv_range": (44, 58),
        "gym_puzzle": "Victory Road: combines ALL dungeon hazards (tall sliced 1F, `requires_flash` dark caves B1F/B2F, Strength boulders, Rock Smash rocks, Surf + Waterfall, one-way ledges, Wally forced ambush!). Elite Four: linear 5-room no-exit gauntlet (doors lock behind you!).",
        "hms_key_items": ["All 8 Badges", "HM03 Surf", "HM04 Strength", "HM05 Flash", "HM06 Rock Smash", "HM07 Waterfall", "Full Restores / Hyper Potions / Revives / Elixirs"],
        "ui_screens": ["shop_modal_4depth", "bag_use_potion", "battle_trainer_root", "battle_bag_heal", "battle_party_switch", "dialog_wait_spinner"],
        "failure_traps": [
            "Victory Road requires **5 HMs** (Surf, Waterfall, Strength, Rock Smash, Flash) + Wally ambush right near the entrance (`2,23` / `3,23`).",
            "Elite Four doors lock behind you — ZERO Pokémon Center access for 5 straight battles! Must buy **Full Restores + Revives** at `EverGrandeCity_PokemonLeague_1F` BEFORE stepping past guards, and heal via **Field Bag (`bag_use_potion`)** after EVERY single E4 room!",
            "Phoebe's Ghost team is **100% IMMUNE to Normal & Fighting moves** — a Blaziken spamming Double Kick/Sky Uppercut deals 0 damage; MUST use Fire/Dark/Shadow/Special moves!",
            "Champion Wallace's **Milotic (Lv 58)** has `RECOVER`, `SURF`, `ICE BEAM`, `TOXIC` + 4× Full Restore -> requires strong Electric/Grass STAB or boosted sweep to break Recover loop!",
        ],
    },
]


def main() -> int:
    SDIR.mkdir(parents=True, exist_ok=True)
    atlas = json.loads((KDIR / "02_world_atlas_518.json").read_text(encoding="utf-8"))["maps"]
    enc = json.loads((KDIR / "04_encounters_trainers_marts.json").read_text(encoding="utf-8"))
    wilds = enc["wild_encounters"]
    marts = enc["marts"]
    map_tr_syms = enc["map_trainer_symbols"]
    all_trainers = enc["all_trainers"]

    master_out = []

    for st in STAGES:
        # Gather live extracted stats for all maps in this stage
        stage_maps = []
        stage_hm = []
        stage_choke_stat = []
        stage_choke_wand = []
        stage_coords = []
        stage_hazards = {}
        stage_marts = []
        stage_pickups = []
        stage_hidden = []
        stage_wilds = []
        stage_trainers_total = 0

        for mname in st["maps"]:
            m = atlas.get(mname)
            if not m:
                continue
            stage_maps.append({
                "name": mname, "w": m["dimensions"]["w"], "h": m["dimensions"]["h"],
                "kind": m["facility_kind"], "dark": m["flags"]["requires_flash"],
                "tall_sliced": m["flags"]["is_tall_sliced_indoor"],
                "override": m["flags"]["has_harness_override"],
                "heal": m["flags"]["has_heal_nurse"], "mart": m["flags"]["has_pokemart"],
                "trainers": len(m["trainers"]), "warps": len(m["warps"]),
                "conns": [f"{c['dir']}->{c['dest'].replace('MAP_','')}" for c in m["connections"]],
            })
            stage_trainers_total += len(m["trainers"])
            for h in m["hm_obstacles"]:
                stage_hm.append({"map": mname, **h})
            for n in m["stationary_npcs"]:
                if n["chokepoint"] or n["flag"] != "0":
                    stage_choke_stat.append({"map": mname, **n})
            for n in m["wandering_npcs"]:
                if n["chokepoint"]:
                    stage_choke_wand.append({"map": mname, **n})
            for ce in m["coord_events"]:
                if ce["kind"] in ("escort_or_pushback_roadblock", "forced_battle_or_ambush", "player_movement_cutscene"):
                    stage_coords.append({"map": mname, **ce})
            for k, v in m["terrain_hazards"].items():
                if v > 0:
                    stage_hazards[k] = stage_hazards.get(k, 0) + v
            for pk in m["pickups"]:
                stage_pickups.append({"map": mname, **pk})
            for hi in m["hidden_items"]:
                stage_hidden.append({"map": mname, **hi})
            if mname in wilds:
                w = wilds[mname]
                lr = w.get("level_range", [])
                sp_list = []
                if "land" in w:
                    sp_list = sorted({s["species"] for s in w["land"]["slots"]})
                elif "water" in w:
                    sp_list = sorted({s["species"] for s in w["water"]["slots"]})
                stage_wilds.append({"map": mname, "level_range": lr, "species": sp_list[:8]})
            for mk, mv in marts.items():
                if mv["map"] == mname:
                    stage_marts.append(mv)

        # Match ROM Boss trainers in level range
        lv_lo, lv_hi = st["boss_lv_range"]
        bosses = []
        seen_b = set()
        for t in all_trainers:
            if t["name"] in st["boss_names"] and lv_lo <= t["max_level"] <= lv_hi:
                sig = (t["class"], t["name"], tuple((p["species"], p["level"]) for p in t["party"]))
                if sig not in seen_b and t["id"] < 600:
                    seen_b.add(sig)
                    bosses.append(t)

        # Build Markdown file for this stage
        md = [f"# {st['title']}\n"]
        md.append(f"- **Segment**: {st['segment']}")
        md.append(f"- **Maps Covered**: {len(stage_maps)} | **On-Map Trainers**: {stage_trainers_total} | **HM/Static Obstacles**: {len(stage_hm)} | **Corridor Wandering NPCs**: {len(stage_choke_wand)} | **Scripted Roadblocks/Ambushes**: {len(stage_coords)}\n")

        md.append("## 1. Sequential Clear Conditions\n")
        for idx, c in enumerate(st["clear_conditions"], 1):
            md.append(f"{idx}. {c}")
        md.append("")

        md.append("## 2. Stage Map Topology & Special Flags\n")
        md.append("| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |")
        md.append("| --- | --- | --- | --- | ---: | --- |")
        for m in stage_maps:
            fl = [k for k in ("dark", "tall_sliced", "override", "heal", "mart") if m[k]]
            md.append(f"| `{m['name']}` | {m['w']}×{m['h']} | `{m['kind']}` | {', '.join(fl) or '-'} | {m['trainers']} | {', '.join(m['conns']) or 'indoor'} |")
        md.append("")

        md.append("## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards\n")
        md.append(f"- **Gym / Area Puzzle**: {st['gym_puzzle']}")
        md.append(f"- **HMs & Key Items**: {', '.join(st['hms_key_items'])}")
        if stage_hazards:
            hz_str = ", ".join(f"`{k}` ({v} tiles)" for k, v in sorted(stage_hazards.items(), key=lambda x: -x[1]))
            md.append(f"- **Terrain Hazards (metatiles)**: {hz_str}")
        md.append("")

        if stage_hm:
            md.append(f"### 3A. Static HM / Field Obstacles ({len(stage_hm)})\n")
            for h in stage_hm[:25]:
                md.append(f"- `{h['map']}` ({h['x']},{h['y']}): **`{h['kind']}`** (`{h['graphics_id']}`)")
            if len(stage_hm) > 25:
                md.append(f"- ... (+{len(stage_hm)-25} more in `02_world_atlas_518.json`)")
            md.append("")

        if stage_choke_stat:
            md.append(f"### 3B. Stationary Chokepoint / Story-Gated Human NPCs ({len(stage_choke_stat)})\n")
            for n in stage_choke_stat[:20]:
                md.append(f"- `{n['map']}` ({n['x']},{n['y']}) `{n['graphics_id']}` `choke={n['chokepoint']}` `flag={n['flag']}` `script={n['script']}`")
            if len(stage_choke_stat) > 20:
                md.append(f"- ... (+{len(stage_choke_stat)-20} more)")
            md.append("")

        if stage_choke_wand:
            md.append(f"### 3C. Dynamic Wandering People Crossing Narrow Corridors ({len(stage_choke_wand)})\n")
            for n in stage_choke_wand[:15]:
                md.append(f"- `{n['map']}` ({n['x']},{n['y']}) range={n['range']} `{n['graphics_id']}` `{n['movement_type']}` -> **Short-TTL dynamic obstacle, NEVER permanent!**")
            md.append("")

        if stage_coords:
            md.append(f"### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: {len(stage_coords)})\n")
            seen_sc = set()
            for ce in stage_coords:
                key = (ce["map"], ce["script"])
                if key in seen_sc:
                    continue
                seen_sc.add(key)
                md.append(f"- `{ce['map']}` ({ce['x']},{ce['y']}) **`{ce['kind']}`**: `{ce['script']}` (`{ce['var']} == {ce['var_value']}`)")
            md.append("")

        md.append("## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)\n")
        if stage_wilds:
            md.append("### 4A. Wild Encounter Level Curve\n")
            for w in stage_wilds:
                lr = f"Lv {w['level_range'][0]}–{w['level_range'][1]}" if w["level_range"] else "special"
                md.append(f"- `{w['map']}` ({lr}): {', '.join(w['species'])}")
            md.append("")

        if bosses:
            md.append("### 4B. Boss / Rival / Gym Leader / E4 Roster\n")
            for b in bosses:
                dbl_tag = " **[2v2 DOUBLE BATTLE]**" if b["double_battle"] else ""
                items_str = ", ".join(b["items"]) if b["items"] else "None"
                md.append(f"- **`{b['class']} {b['name']}`** (ID `{b['id']}`{dbl_tag} | Healing Items: `{items_str}`):")
                for mon in b["party"]:
                    tstr = "/".join(mon["types"])
                    hstr = f" @{mon['held_item']}" if mon["held_item"] else ""
                    mstr = ", ".join(mon["moves"])
                    md.append(f"  - Lv {mon['level']} **{mon['species']}** ({tstr}{hstr}): `{mstr}`")
            md.append("")

        md.append("## 5. Poké Marts, Floor Pickups & Hidden Items\n")
        if stage_marts:
            for mt in stage_marts:
                inv = ", ".join(f"{x['item'].replace('ITEM_','')}({x['price']}₽)" for x in mt["inventory"])
                md.append(f"- **Mart `{mt['map']}`** (`{mt['label']}`): {inv}")
        else:
            md.append("- No Poké Mart directly inside this stage's listed maps (stock at previous city Mart).")
        if stage_pickups:
            pstr = ", ".join(f"`{p['map']}`({p['x']},{p['y']} {p['script'].split('_')[-1]})" for p in stage_pickups[:12])
            md.append(f"- **Floor Pickups ({len(stage_pickups)})**: {pstr}")
        if stage_hidden:
            hstr = ", ".join(f"`{h['map']}`({h['item'].replace('ITEM_','')})" for h in stage_hidden[:12])
            md.append(f"- **Hidden Items ({len(stage_hidden)})**: {hstr}")
        md.append("")

        md.append("## 6. UI Screens & Known Failure Traps (Distillation Requirements)\n")
        md.append("- **Active UI Screens**: " + ", ".join(f"`{u}`" for u in st["ui_screens"]))
        md.append("- **Failure Traps to Prevent**:")
        for tr in st["failure_traps"]:
            md.append(f"  - {tr}")
        md.append("")

        (SDIR / st["file"]).write_text("\n".join(md), encoding="utf-8")

        master_out.append({
            "id": st["id"], "file": st["file"], "title": st["title"], "segment": st["segment"],
            "clear_conditions": st["clear_conditions"],
            "maps": stage_maps,
            "counts": {
                "maps": len(stage_maps), "trainers": stage_trainers_total,
                "hm_obstacles": len(stage_hm), "chokepoint_stationary_npcs": len(stage_choke_stat),
                "chokepoint_wandering_npcs": len(stage_choke_wand), "coord_roadblocks": len(stage_coords),
                "pickups": len(stage_pickups), "hidden_items": len(stage_hidden), "marts": len(stage_marts),
            },
            "terrain_hazards": stage_hazards,
            "hms_key_items": st["hms_key_items"],
            "bosses": bosses,
            "wild_encounters": stage_wilds,
            "marts": stage_marts,
            "ui_screens": st["ui_screens"],
            "failure_traps": st["failure_traps"],
        })
        print(f"Wrote {st['file']:32s} maps={len(stage_maps):2d} tr={stage_trainers_total:3d} hm={len(stage_hm):2d} wand_choke={len(stage_choke_wand):2d} bosses={len(bosses):2d}")

    (SDIR / "stages_master.json").write_text(json.dumps(master_out, indent=2), encoding="utf-8")
    print(f"Wrote stages_master.json ({len(master_out)} stages)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
