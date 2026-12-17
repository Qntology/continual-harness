# Stage 01 — Route 102, Petalburg Gym Tutorial, Petalburg Woods & Gym 1 Roxanne (STONE_BADGE)

- **Segment**: Stage 1 (Track 2 Official Finish — Splits 05_petalburg → 06_road → FIRST_GYM_COMPLETE)
- **Maps Covered**: 15 | **On-Map Trainers**: 35 | **HM/Static Obstacles**: 26 | **Corridor Wandering NPCs**: 3 | **Scripted Roadblocks/Ambushes**: 12

## 1. Sequential Clear Conditions

1. Traverse Route 102 (`ROUTE_102`) into Petalburg City (`PETALBURG_CITY`)
2. Enter Petalburg Gym Lobby (`PetalburgCity_Gym`, 9×112 sliced to 9×8 lobby `offset_y=105`!) → meet Norman (`DAD_FIRST_MEETING`) → complete Wally's Ralts catching tutorial (`GYM_EXPLANATION`)
3. Clear Petalburg City West exit (Gym Guide Boy stops escort-pushback once `GYM_EXPLANATION` is set!) → Route 104 South (`ROUTE_104_SOUTH`)
4. Traverse Petalburg Woods (`PETALBURG_WOODS`) → defeat Team Aqua Grunt ambush (`TEAM_AQUA_GRUNT_DEFEATED`, receive Great Ball / save Devon Researcher) → exit North to Route 104 North (`ROUTE_104_NORTH`)
5. Cross Route 104 bridge into Rustboro City (`RUSTBORO_CITY`), heal/restock at Center/Mart, optional Cutter's House (HM01 Cut)
6. Enter Rustboro Gym (`RUSTBORO_GYM_ENTERED`) → defeat Gym Trainers + Leader Roxanne (`ROXANNE_DEFEATED`, `FLAG_BADGE01_GET` -> `FIRST_GYM_COMPLETE`!)

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `Route102` | 50×20 | `outdoor_route` | - | 4 | left->PETALBURG_CITY, right->OLDALE_TOWN |
| `PetalburgCity` | 30×30 | `outdoor_town` | override | 0 | left->ROUTE104, right->ROUTE102 |
| `PetalburgCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `PetalburgCity_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `PetalburgCity_Gym` | 9×112 | `gym_arena` | tall_sliced | 7 | indoor |
| `Route104` | 40×80 | `outdoor_route` | - | 8 | up->RUSTBORO_CITY, down->ROUTE105, right->PETALBURG_CITY |
| `PetalburgWoods` | 48×44 | `indoor_trainer_arena` | tall_sliced | 2 | indoor |
| `Route104_PrettyPetalFlowerShop` | 15×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `RustboroCity` | 40×60 | `outdoor_town` | override | 0 | up->ROUTE115, down->ROUTE104, right->ROUTE116 |
| `RustboroCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `RustboroCity_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `RustboroCity_CuttersHouse` | 11×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `RustboroCity_Gym` | 11×20 | `gym_arena` | - | 3 | indoor |
| `Route116` | 100×20 | `outdoor_route` | - | 10 | down->VERDANTURF_TOWN, left->RUSTBORO_CITY |
| `RusturfTunnel` | 36×24 | `indoor_room_or_dungeon` | - | 1 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Rustboro Gym: straight-line rock-type trainer corridor (can walk around side trainers or fight them for XP to hit Lv 16 Combusken Double Kick!).
- **HMs & Key Items**: HM01 Cut (Rustboro Cutter's House), Stone Badge (unlocks HM01 Cut), TM39 Rock Tomb, Great Ball (Petalburg Woods)
- **Terrain Hazards (metatiles)**: `water_surf` (1087 tiles), `tall_grass` (732 tiles), `deep_sand_ash` (185 tiles), `ledge_oneway` (122 tiles), `pc_or_counter` (13 tiles), `indoor_warp_pad` (2 tiles)

### 3A. Static HM / Field Obstacles (26)

- `Route102` (24,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route102` (25,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (34,6): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (35,6): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (36,6): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (22,41): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (23,41): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (24,41): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (3,22): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (3,23): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (3,24): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (3,25): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route104` (35,22): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `PetalburgWoods` (19,10): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `PetalburgWoods` (19,11): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route116` (18,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route116` (19,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route116` (21,6): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route116` (32,10): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route116` (20,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route116` (21,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route116` (28,11): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route116` (24,9): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route116` (30,5): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `RusturfTunnel` (24,5): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- ... (+1 more in `02_world_atlas_518.json`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (27)

- `PetalburgCity` (15,10) `OBJ_EVENT_GFX_WALLY` `choke=False` `flag=FLAG_HIDE_PETALBURG_CITY_WALLY` `script=0x0`
- `PetalburgCity` (15,10) `OBJ_EVENT_GFX_POKEFAN_M` `choke=False` `flag=FLAG_HIDE_PETALBURG_CITY_WALLYS_DAD` `script=0x0`
- `PetalburgCity` (13,12) `OBJ_EVENT_GFX_SCOTT` `choke=False` `flag=FLAG_HIDE_PETALBURG_CITY_SCOTT` `script=0x0`
- `PetalburgCity_Mart` (1,3) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=PetalburgCity_Mart_EventScript_Clerk`
- `PetalburgCity_Gym` (4,2) `OBJ_EVENT_GFX_NORMAN` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_NORMAN` `script=PetalburgCity_Gym_EventScript_Norman`
- `PetalburgCity_Gym` (3,109) `OBJ_EVENT_GFX_MAN_2` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_GREETER` `script=PetalburgCity_Gym_EventScript_GymGuide`
- `PetalburgCity_Gym` (4,111) `OBJ_EVENT_GFX_WALLY` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_WALLY` `script=0x0`
- `PetalburgCity_Gym` (1,7) `OBJ_EVENT_GFX_POKEFAN_M` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_WALLYS_DAD` `script=0x0`
- `Route104` (12,54) `OBJ_EVENT_GFX_MR_BRINEYS_BOAT` `choke=False` `flag=FLAG_HIDE_ROUTE_104_MR_BRINEY_BOAT` `script=0x0`
- `Route104` (12,51) `OBJ_EVENT_GFX_EXPERT_M` `choke=True` `flag=FLAG_HIDE_ROUTE_104_MR_BRINEY` `script=0x0`
- `Route104` (37,8) `OBJ_EVENT_GFX_EXPERT_F` `choke=True` `flag=0` `script=Route104_EventScript_ExpertF`
- `PetalburgWoods` (26,17) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_PETALBURG_WOODS_AQUA_GRUNT` `script=0x0`
- `PetalburgWoods` (26,20) `OBJ_EVENT_GFX_MAN_2` `choke=False` `flag=FLAG_HIDE_PETALBURG_WOODS_DEVON_EMPLOYEE` `script=0x0`
- `Route104_PrettyPetalFlowerShop` (0,3) `OBJ_EVENT_GFX_WOMAN_2` `choke=True` `flag=0` `script=Route104_PrettyPetalFlowerShop_EventScript_ShopOwner`
- `RustboroCity` (30,10) `OBJ_EVENT_GFX_MAN_2` `choke=False` `flag=FLAG_HIDE_RUSTBORO_CITY_DEVON_EMPLOYEE_1` `script=RustboroCity_EventScript_DevonEmployee1`
- `RustboroCity` (13,21) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_RUSTBORO_CITY_AQUA_GRUNT` `script=0x0`
- `RustboroCity` (11,15) `OBJ_EVENT_GFX_SCIENTIST_1` `choke=True` `flag=FLAG_HIDE_RUSTBORO_CITY_SCIENTIST` `script=0x0`
- `RustboroCity_Mart` (1,3) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=RustboroCity_Mart_EventScript_Clerk`
- `Route116` (46,9) `OBJ_EVENT_GFX_EXPERT_M` `choke=False` `flag=FLAG_HIDE_ROUTE_116_MR_BRINEY` `script=Route116_EventScript_Briney`
- `Route116` (46,11) `OBJ_EVENT_GFX_MAN_2` `choke=False` `flag=FLAG_HIDE_ROUTE_116_DEVON_EMPLOYEE` `script=Route116_EventScript_DevonEmployee`
- ... (+7 more)

### 3C. Dynamic Wandering People Crossing Narrow Corridors (3)

- `Route104` (8,19) range=[1, 0] `OBJ_EVENT_GFX_WOMAN_5` `MOVEMENT_TYPE_WANDER_LEFT_AND_RIGHT` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `Route104_PrettyPetalFlowerShop` (11,6) range=[2, 2] `OBJ_EVENT_GFX_GIRL_1` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `RustboroCity_CuttersHouse` (9,2) range=[1, 0] `OBJ_EVENT_GFX_LASS` `MOVEMENT_TYPE_WANDER_LEFT_AND_RIGHT` -> **Short-TTL dynamic obstacle, NEVER permanent!**

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 12)

- `Route104` (17,51) **`escort_or_pushback_roadblock`**: `Route104_EventScript_RivalTrigger` (`VAR_ROUTE104_STATE == 1`)
- `PetalburgWoods` (26,23) **`forced_battle_or_ambush`**: `PetalburgWoods_EventScript_DevonResearcherLeft` (`VAR_PETALBURG_WOODS_STATE == 0`)
- `PetalburgWoods` (27,23) **`forced_battle_or_ambush`**: `PetalburgWoods_EventScript_DevonResearcherRight` (`VAR_PETALBURG_WOODS_STATE == 0`)
- `RustboroCity` (12,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger0` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `RustboroCity` (13,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger1` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `RustboroCity` (14,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger2` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `RustboroCity` (15,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger3` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `RustboroCity` (16,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger4` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `RustboroCity` (17,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger5` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `RustboroCity` (18,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger6` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `RustboroCity` (19,53) **`escort_or_pushback_roadblock`**: `RustboroCity_EventScript_RivalTrigger7` (`VAR_RUSTBORO_CITY_STATE == 7`)
- `Route116` (47,9) **`escort_or_pushback_roadblock`**: `Route116_EventScript_BrineyTrigger` (`VAR_ROUTE116_STATE == 1`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route102` (Lv 3–35): LOTAD, POOCHYENA, RALTS, SEEDOT, WURMPLE, ZIGZAGOON
- `PetalburgCity` (Lv 5–35): MARILL
- `Route104` (Lv 3–30): MARILL, POOCHYENA, TAILLOW, WINGULL, WURMPLE
- `PetalburgWoods` (Lv 5–6): CASCOON, POOCHYENA, SHROOMISH, SILCOON, SLAKOTH, TAILLOW, WURMPLE
- `Route116` (Lv 6–8): ABRA, NINCADA, POOCHYENA, SKITTY, TAILLOW, WHISMUR
- `RusturfTunnel` (Lv 5–8): WHISMUR

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`LEADER ROXANNE`** (ID `265` | Healing Items: `POTION, POTION`):
  - Lv 12 **GEODUDE** (Rock/Ground): `TACKLE, DEFENSE CURL, ROCK THROW, ROCK TOMB`
  - Lv 12 **GEODUDE** (Rock/Ground): `TACKLE, DEFENSE CURL, ROCK THROW, ROCK TOMB`
  - Lv 15 **NOSEPASS** (Rock @ORAN BERRY): `BLOCK, HARDEN, TACKLE, ROCK TOMB`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `PetalburgCity_Mart`** (`PetalburgCity_Mart_Pokemart_Basic`): POKE_BALL(200₽), POTION(300₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽), ESCAPE_ROPE(550₽), REPEL(350₽), X_SPEED(350₽), X_ATTACK(500₽), X_DEFEND(550₽), ORANGE_MAIL(50₽)
- **Mart `PetalburgCity_Mart`** (`PetalburgCity_Mart_Pokemart_Expanded`): POKE_BALL(200₽), GREAT_BALL(600₽), POTION(300₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽), ESCAPE_ROPE(550₽), REPEL(350₽), X_SPEED(350₽), X_ATTACK(500₽), X_DEFEND(550₽), ORANGE_MAIL(50₽)
- **Mart `RustboroCity_Mart`** (`RustboroCity_Mart_Pokemart_Basic`): POKE_BALL(200₽), POTION(300₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), ESCAPE_ROPE(550₽), REPEL(350₽), X_SPEED(350₽), X_ATTACK(500₽), X_DEFEND(550₽)
- **Mart `RustboroCity_Mart`** (`RustboroCity_Mart_Pokemart_Expanded`): POKE_BALL(200₽), TIMER_BALL(1000₽), REPEAT_BALL(1000₽), POTION(300₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), ESCAPE_ROPE(550₽), REPEL(350₽), X_SPEED(350₽), X_ATTACK(500₽), X_DEFEND(550₽)
- **Floor Pickups (19)**: `Route102`(11,15 ItemPotion), `PetalburgCity`(19,2 ItemMaxRevive), `PetalburgCity`(3,28 ItemEther), `Route104`(39,15 ItemPPUp), `Route104`(29,53 ItemPokeBall), `Route104`(37,22 ItemXAccuracy), `Route104`(5,8 ItemPotion), `PetalburgWoods`(45,7 ItemGreatBall), `PetalburgWoods`(35,20 ItemXAttack), `PetalburgWoods`(4,8 ItemEther), `PetalburgWoods`(4,26 ItemParalyzeHeal), `RustboroCity`(36,51 ItemXDefend)
- **Hidden Items (12)**: `PetalburgCity`(RARE_CANDY), `Route104`(SUPER_POTION), `Route104`(POKE_BALL), `Route104`(POTION), `Route104`(ANTIDOTE), `Route104`(HEART_SCALE), `PetalburgWoods`(POTION), `PetalburgWoods`(TINY_MUSHROOM), `PetalburgWoods`(TINY_MUSHROOM), `PetalburgWoods`(POKE_BALL), `Route116`(SUPER_POTION), `Route116`(BLACK_GLASSES)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `field_overworld`, `dialog_wait_spinner`, `dialog_yes_no_prompt`, `shop_modal_4depth`, `bag_use_potion`, `battle_trainer_root`, `battle_move_select`, `battle_bag_heal`, `evolution_cutscene`
- **Failure Traps to Prevent**:
  - Petalburg City Gym Guide Boy (`coord_event` escort pushback) pushes player back until Norman/Wally tutorial completes -> `escorted_back` detection blocks west edge until `progress_epoch` advances!
  - Petalburg Gym subgrid mismatch (raw y=111 vs 9×8 lobby `offset_y=105`) -> generic `subgrid_origin` rebasing solves it cleanly!
  - Evolution B-Cancel at Lv 16 (`Torchic -> Combusken + Double Kick`): NEVER press B when `lvup == 1`!
  - Rusturf Tunnel Breakable Rocks (Route 116 detour before Roxanne): `HM06_ROCK_SMASH` objects MUST be in A* `solid_obstacles` and NOT in `interactable_objects` until Rock Smash + Dynamo Badge owned!
  - Roxanne carries 2× Potion and Nosepass holds Oran Berry + `ROCK TOMB` (Rock is super-effective vs Fire Torchic, neutral vs Fighting Combusken! Lv 16 Combusken Double Kick or Lv 14+ Mudkip Water Gun / Treecko Absorb clears reliably).
