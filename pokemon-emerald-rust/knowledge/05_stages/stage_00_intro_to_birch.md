# Stage 00 — Intro, Moving Van, Clock, Starter & Rival (00_init → 04_rival / RECEIVED_POKEDEX)

- **Segment**: Stage 1 (Track 2 Official Splits 00_init → 04_rival)
- **Maps Covered**: 12 | **On-Map Trainers**: 9 | **HM/Static Obstacles**: 5 | **Corridor Wandering NPCs**: 6 | **Scripted Roadblocks/Ambushes**: 14

## 1. Sequential Clear Conditions

1. Complete Title Screen, Birch Intro, Gender & Player Name entry (`PLAYER_NAME_SET`, `INTRO_CUTSCENE_COMPLETE`)
2. Exit Moving Van (`InsideOfTruck` / `Map_11_01`) into Littleroot Town (`LITTLEROOT_TOWN`)
3. Enter Player House 1F → 2F → set Wall Clock (`5,1`) (`CLOCK_SET`) → Mom cutscene
4. Visit Rival's House 1F → 2F → interact with Poké Ball / meet Rival (`RIVAL_HOUSE`, `RIVAL_BEDROOM`)
5. Step North onto Route 101 → trigger Birch Rescue (`ROUTE_101`) → pick Starter from Birch's Bag (`STARTER_CHOSEN`) → defeat Lv 2 Zigzagoon (NOTE: escape disabled!)
6. Handle post-battle 'Give a nickname?' prompt cleanly (if YES -> Naming Keyboard Grid `Start+A`!)
7. Leave Birch's Lab (`BIRCH_LAB_VISITED`) → pass Oldale Town (`OLDALE_TOWN`) → defeat Rival on Route 103 (`ROUTE_103`)
8. Return to Birch's Lab → receive Pokédex & 5 Poké Balls (`RECEIVED_POKEDEX`) + Running Shoes from Mom

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `InsideOfTruck` | 5×5 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `LittlerootTown` | 20×20 | `outdoor_town` | - | 0 | up->ROUTE101 |
| `LittlerootTown_BrendansHouse_1F` | 11×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `LittlerootTown_BrendansHouse_2F` | 9×8 | `indoor_room_or_dungeon` | override | 0 | indoor |
| `LittlerootTown_MaysHouse_1F` | 11×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `LittlerootTown_MaysHouse_2F` | 9×8 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `LittlerootTown_ProfessorBirchsLab` | 13×13 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `Route101` | 20×20 | `outdoor_route` | heal | 0 | up->OLDALE_TOWN, down->LITTLEROOT_TOWN |
| `OldaleTown` | 20×20 | `outdoor_town` | - | 0 | up->ROUTE103, down->ROUTE101, left->ROUTE102 |
| `OldaleTown_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `OldaleTown_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `Route103` | 80×22 | `outdoor_route` | - | 9 | down->OLDALE_TOWN, right->ROUTE110 |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: None (Intro tutorial: Wall Clock bg_event at (5,1), Birch's Bag interact, Route 101 girl roadblock until Clock+Rival met, Oldale footprint-man roadblock until Pokédex obtained).
- **HMs & Key Items**: Starter Pokémon (Lv 5), Potion (Bedroom PC optional), Pokédex, 5× Poké Ball, Running Shoes
- **Terrain Hazards (metatiles)**: `water_surf` (343 tiles), `tall_grass` (183 tiles), `ledge_oneway` (37 tiles), `pc_or_counter` (5 tiles), `indoor_warp_pad` (1 tiles)

### 3A. Static HM / Field Obstacles (5)

- `Route103` (58,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route103` (59,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route103` (60,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route103` (67,7): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route103` (72,8): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (21)

- `LittlerootTown` (5,8) `OBJ_EVENT_GFX_MOM` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_MOM_OUTSIDE` `script=LittlerootTown_EventScript_Mom`
- `LittlerootTown` (2,10) `OBJ_EVENT_GFX_TRUCK` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BRENDANS_HOUSE_TRUCK` `script=0x0`
- `LittlerootTown` (11,10) `OBJ_EVENT_GFX_TRUCK` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_MAYS_HOUSE_TRUCK` `script=0x0`
- `LittlerootTown` (14,10) `OBJ_EVENT_GFX_PROF_BIRCH` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BIRCH` `script=0x0`
- `LittlerootTown_BrendansHouse_1F` (2,6) `OBJ_EVENT_GFX_MOM` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BRENDANS_HOUSE_MOM` `script=PlayersHouse_1F_EventScript_Mom`
- `LittlerootTown_BrendansHouse_1F` (2,7) `OBJ_EVENT_GFX_WOMAN_4` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BRENDANS_HOUSE_RIVAL_MOM` `script=RivalsHouse_1F_EventScript_RivalMom`
- `LittlerootTown_BrendansHouse_1F` (5,6) `OBJ_EVENT_GFX_NORMAN` `choke=False` `flag=FLAG_HIDE_PLAYERS_HOUSE_DAD` `script=0x0`
- `LittlerootTown_BrendansHouse_1F` (8,8) `OBJ_EVENT_GFX_RIVAL_BRENDAN_NORMAL` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BRENDANS_HOUSE_BRENDAN` `script=0x0`
- `LittlerootTown_BrendansHouse_2F` (7,1) `OBJ_EVENT_GFX_RIVAL_BRENDAN_NORMAL` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BRENDANS_HOUSE_RIVAL_BEDROOM` `script=RivalsHouse_2F_EventScript_Rival`
- `LittlerootTown_BrendansHouse_2F` (7,1) `OBJ_EVENT_GFX_MOM` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_PLAYERS_BEDROOM_MOM` `script=0x0`
- `LittlerootTown_BrendansHouse_2F` (5,5) `OBJ_EVENT_GFX_SWABLU_DOLL` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BRENDANS_HOUSE_2F_SWABLU_DOLL` `script=0x0`
- `LittlerootTown_MaysHouse_1F` (8,6) `OBJ_EVENT_GFX_MOM` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_MAYS_HOUSE_MOM` `script=PlayersHouse_1F_EventScript_Mom`
- `LittlerootTown_MaysHouse_1F` (8,7) `OBJ_EVENT_GFX_WOMAN_4` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_MAYS_HOUSE_RIVAL_MOM` `script=RivalsHouse_1F_EventScript_RivalMom`
- `LittlerootTown_MaysHouse_1F` (5,6) `OBJ_EVENT_GFX_NORMAN` `choke=False` `flag=FLAG_HIDE_PLAYERS_HOUSE_DAD` `script=0x0`
- `LittlerootTown_MaysHouse_1F` (2,8) `OBJ_EVENT_GFX_RIVAL_MAY_NORMAL` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_MAYS_HOUSE_MAY` `script=0x0`
- `LittlerootTown_MaysHouse_2F` (1,1) `OBJ_EVENT_GFX_RIVAL_MAY_NORMAL` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_MAYS_HOUSE_RIVAL_BEDROOM` `script=RivalsHouse_2F_EventScript_Rival`
- `LittlerootTown_MaysHouse_2F` (1,1) `OBJ_EVENT_GFX_MOM` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_PLAYERS_BEDROOM_MOM` `script=0x0`
- `LittlerootTown_MaysHouse_2F` (3,4) `OBJ_EVENT_GFX_PICHU_DOLL` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_MAYS_HOUSE_2F_PICHU_DOLL` `script=0x0`
- `LittlerootTown_ProfessorBirchsLab` (6,4) `OBJ_EVENT_GFX_PROF_BIRCH` `choke=False` `flag=FLAG_HIDE_LITTLEROOT_TOWN_BIRCHS_LAB_BIRCH` `script=LittlerootTown_ProfessorBirchsLab_EventScript_Birch`
- `Route101` (5,11) `OBJ_EVENT_GFX_PROF_BIRCH` `choke=False` `flag=FLAG_HIDE_ROUTE_101_BIRCH` `script=ProfBirch_EventScript_RatePokedexOrRegister`
- ... (+1 more)

### 3C. Dynamic Wandering People Crossing Narrow Corridors (6)

- `LittlerootTown_BrendansHouse_1F` (1,3) range=[3, 0] `OBJ_EVENT_GFX_VIGOROTH_CARRYING_BOX` `MOVEMENT_TYPE_WALK_RIGHT_AND_LEFT` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `LittlerootTown_BrendansHouse_1F` (4,5) range=[0, 0] `OBJ_EVENT_GFX_VIGOROTH_FACING_AWAY` `MOVEMENT_TYPE_WALK_IN_PLACE_UP` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `LittlerootTown_MaysHouse_1F` (6,5) range=[0, 0] `OBJ_EVENT_GFX_VIGOROTH_FACING_AWAY` `MOVEMENT_TYPE_WALK_IN_PLACE_UP` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `LittlerootTown_MaysHouse_1F` (9,3) range=[3, 0] `OBJ_EVENT_GFX_VIGOROTH_CARRYING_BOX` `MOVEMENT_TYPE_WALK_LEFT_AND_RIGHT` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `Route101` (2,13) range=[1, 1] `OBJ_EVENT_GFX_BOY_2` `MOVEMENT_TYPE_WANDER_LEFT_AND_RIGHT` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `Route103` (20,10) range=[1, 2] `OBJ_EVENT_GFX_BOY_1` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 14)

- `LittlerootTown` (11,1) **`escort_or_pushback_roadblock`**: `LittlerootTown_EventScript_GoSaveBirchTrigger` (`VAR_LITTLEROOT_TOWN_STATE == 1`)
- `Route101` (10,19) **`escort_or_pushback_roadblock`**: `Route101_EventScript_StartBirchRescue` (`VAR_ROUTE101_STATE == 1`)
- `Route101` (10,18) **`escort_or_pushback_roadblock`**: `Route101_EventScript_PreventExitSouth` (`VAR_ROUTE101_STATE == 2`)
- `Route101` (6,16) **`escort_or_pushback_roadblock`**: `Route101_EventScript_PreventExitWest` (`VAR_ROUTE101_STATE == 2`)
- `Route101` (7,13) **`escort_or_pushback_roadblock`**: `Route101_EventScript_PreventExitNorth` (`VAR_ROUTE101_STATE == 2`)
- `OldaleTown` (0,10) **`escort_or_pushback_roadblock`**: `OldaleTown_EventScript_BlockedPath` (`VAR_OLDALE_TOWN_STATE == 0`)
- `OldaleTown` (8,19) **`escort_or_pushback_roadblock`**: `OldaleTown_EventScript_RivalTrigger1` (`VAR_OLDALE_RIVAL_STATE == 1`)
- `OldaleTown` (9,19) **`escort_or_pushback_roadblock`**: `OldaleTown_EventScript_RivalTrigger2` (`VAR_OLDALE_RIVAL_STATE == 1`)
- `OldaleTown` (10,19) **`escort_or_pushback_roadblock`**: `OldaleTown_EventScript_RivalTrigger3` (`VAR_OLDALE_RIVAL_STATE == 1`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route101` (Lv 2–3): POOCHYENA, WURMPLE, ZIGZAGOON
- `Route103` (Lv 2–35): POOCHYENA, WINGULL, ZIGZAGOON

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`PKMN TRAINER BRENDAN`** (ID `520` | Healing Items: `None`):
  - Lv 5 **TREECKO** (Grass): `POUND, LEER`
- **`PKMN TRAINER BRENDAN`** (ID `523` | Healing Items: `None`):
  - Lv 5 **TORCHIC** (Fire): `SCRATCH, GROWL`
- **`PKMN TRAINER BRENDAN`** (ID `526` | Healing Items: `None`):
  - Lv 5 **MUDKIP** (Water): `TACKLE, GROWL`
- **`PKMN TRAINER MAY`** (ID `529` | Healing Items: `None`):
  - Lv 5 **TREECKO** (Grass): `POUND, LEER`
- **`PKMN TRAINER MAY`** (ID `532` | Healing Items: `None`):
  - Lv 5 **TORCHIC** (Fire): `SCRATCH, GROWL`
- **`PKMN TRAINER MAY`** (ID `535` | Healing Items: `None`):
  - Lv 5 **MUDKIP** (Water): `TACKLE, GROWL`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `OldaleTown_Mart`** (`OldaleTown_Mart_Pokemart_Basic`): POTION(300₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽)
- **Mart `OldaleTown_Mart`** (`OldaleTown_Mart_Pokemart_Expanded`): POKE_BALL(200₽), POTION(300₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽)
- **Floor Pickups (8)**: `LittlerootTown_BrendansHouse_2F`(3,4 RivalsPokeBall), `LittlerootTown_MaysHouse_2F`(5,4 RivalsPokeBall), `LittlerootTown_ProfessorBirchsLab`(6,8 Cyndaquil), `LittlerootTown_ProfessorBirchsLab`(6,8 Totodile), `LittlerootTown_ProfessorBirchsLab`(6,8 Chikorita), `Route101`(7,14 BirchsBag), `Route103`(50,5 ItemGuardSpec), `Route103`(64,7 ItemPPUp)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `title_screen`, `birch_intro_dialog`, `naming_keyboard_grid`, `moving_van_intro`, `bedroom_wall_clock`, `dialog_wait_spinner`, `dialog_yes_no_prompt`, `battle_wild_root`, `battle_trainer_root`
- **Failure Traps to Prevent**:
  - Nickname Naming Keyboard Grid (`birch_stall.png`): pressing B deletes letters forever, pressing A types 'A' forever -> Vision `modal_confirm_yes` dispatches `[Start, A, A]`!
  - Moving Van (`Map_11_01`): no Porymap grid -> must exit Right cleanly using visual_map fallback / neural `field_path_progress`.
  - Birch rescue Zigzagoon (`can_escape == false`): never press RUN!
  - Oldale Town West exit blocked by Old Man (`OldaleTown_EventScript_BlockedPath`) until Rival on Route 103 is defeated and Pokédex is received!
