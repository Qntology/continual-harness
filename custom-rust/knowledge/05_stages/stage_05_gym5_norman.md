# Stage 05 — Return to Petalburg Gym Multi-Room Gauntlet & Gym 5 Norman (BALANCE_BADGE + HM03 Surf)

- **Segment**: Mid-Game Expansion — Gym 5
- **Maps Covered**: 7 | **On-Map Trainers**: 17 | **HM/Static Obstacles**: 5 | **Corridor Wandering NPCs**: 2 | **Scripted Roadblocks/Ambushes**: 0

## 1. Sequential Clear Conditions

1. Return to **Petalburg City** (south from Route 111/Mauville → Verdanturf/Rusturf Tunnel → Rustboro → Route 104 → Petalburg)
2. Enter **Petalburg City Gym** (now with 4 badges -> full 9×112 multi-room gym unlocked instead of 9×8 lobby!)
3. Choose left/right stat-themed doors (Speed/Accuracy/Confusion/Defense/Recovery/Strength/OHKO) defeating 3 trainers along the chosen path to reach Norman's room
4. Defeat Gym 5 Leader **Norman** (`FLAG_BADGE05_GET`, unlocks HM03 Surf)
5. Automatically escorted to **Wally's House** (`PetalburgCity_WallysHouse`) → receive **HM03 Surf**!
6. Teach **HM03 Surf** to a Water/compatible party Pokémon (unlocks East Hoenn across Route 118!)

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `VerdanturfTown` | 20×20 | `outdoor_town` | - | 0 | up->ROUTE116, right->ROUTE117 |
| `VerdanturfTown_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `VerdanturfTown_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `Route117` | 60×20 | `outdoor_route` | - | 10 | left->VERDANTURF_TOWN, right->MAUVILLE_CITY |
| `PetalburgCity` | 30×30 | `outdoor_town` | override | 0 | left->ROUTE104, right->ROUTE102 |
| `PetalburgCity_Gym` | 9×112 | `gym_arena` | tall_sliced | 7 | indoor |
| `PetalburgCity_WallysHouse` | 11×8 | `indoor_room_or_dungeon` | - | 0 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Petalburg Gym (`9×112` tall sliced indoor map!): series of stacked rooms connected by left/right doors that unlock ONLY after defeating that room's trainer. Watch `subgrid_origin` vs full 9×112 coordinates!
- **HMs & Key Items**: Balance Badge (unlocks HM03 Surf), HM03 Surf (Wally's Dad), TM42 Facade
- **Terrain Hazards (metatiles)**: `water_surf` (238 tiles), `tall_grass` (215 tiles), `pc_or_counter` (5 tiles), `indoor_warp_pad` (1 tiles)

### 3A. Static HM / Field Obstacles (5)

- `Route117` (39,4): **`DEVON_SCOPE_INVISIBLE`** (`OBJ_EVENT_GFX_KECLEON`)
- `Route117` (41,13): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route117` (42,13): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route117` (43,13): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route117` (15,2): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (10)

- `VerdanturfTown` (9,2) `OBJ_EVENT_GFX_TWIN` `choke=True` `flag=0` `script=VerdanturfTown_EventScript_Twin`
- `VerdanturfTown_Mart` (1,3) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=VerdanturfTown_Mart_EventScript_Clerk`
- `VerdanturfTown_Mart` (3,2) `OBJ_EVENT_GFX_LASS` `choke=True` `flag=0` `script=VerdanturfTown_Mart_EventScript_Lass`
- `PetalburgCity` (15,10) `OBJ_EVENT_GFX_WALLY` `choke=False` `flag=FLAG_HIDE_PETALBURG_CITY_WALLY` `script=0x0`
- `PetalburgCity` (15,10) `OBJ_EVENT_GFX_POKEFAN_M` `choke=False` `flag=FLAG_HIDE_PETALBURG_CITY_WALLYS_DAD` `script=0x0`
- `PetalburgCity` (13,12) `OBJ_EVENT_GFX_SCOTT` `choke=False` `flag=FLAG_HIDE_PETALBURG_CITY_SCOTT` `script=0x0`
- `PetalburgCity_Gym` (4,2) `OBJ_EVENT_GFX_NORMAN` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_NORMAN` `script=PetalburgCity_Gym_EventScript_Norman`
- `PetalburgCity_Gym` (3,109) `OBJ_EVENT_GFX_MAN_2` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_GREETER` `script=PetalburgCity_Gym_EventScript_GymGuide`
- `PetalburgCity_Gym` (4,111) `OBJ_EVENT_GFX_WALLY` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_WALLY` `script=0x0`
- `PetalburgCity_Gym` (1,7) `OBJ_EVENT_GFX_POKEFAN_M` `choke=False` `flag=FLAG_HIDE_PETALBURG_GYM_WALLYS_DAD` `script=0x0`

### 3C. Dynamic Wandering People Crossing Narrow Corridors (2)

- `Route117` (25,5) range=[2, 2] `OBJ_EVENT_GFX_LITTLE_BOY` `MOVEMENT_TYPE_WALK_SEQUENCE_DOWN_RIGHT_LEFT_UP` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `Route117` (48,10) range=[1, 1] `OBJ_EVENT_GFX_GIRL_2` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route117` (Lv 5–35): ILLUMISE, MARILL, ODDISH, POOCHYENA, SEEDOT, VOLBEAT
- `PetalburgCity` (Lv 5–35): MARILL

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`LEADER NORMAN`** (ID `269` | Healing Items: `HYPER POTION, HYPER POTION`):
  - Lv 27 **SPINDA** (Normal): `TEETER DANCE, PSYBEAM, FACADE, ENCORE`
  - Lv 27 **VIGOROTH** (Normal): `SLASH, FACADE, ENCORE, FAINT ATTACK`
  - Lv 29 **LINOONE** (Normal): `SLASH, BELLY DRUM, FACADE, HEADBUTT`
  - Lv 31 **SLAKING** (Normal @SITRUS BERRY): `COUNTER, YAWN, FACADE, FAINT ATTACK`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `VerdanturfTown_Mart`** (`VerdanturfTown_Mart_Pokemart`): GREAT_BALL(600₽), NEST_BALL(1000₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽), BURN_HEAL(250₽), ICE_HEAL(250₽), REPEL(350₽), X_SPECIAL(350₽), FLUFFY_TAIL(1000₽)
- **Floor Pickups (4)**: `Route117`(16,18 ItemGreatBall), `Route117`(9,1 ItemRevive), `PetalburgCity`(19,2 ItemMaxRevive), `PetalburgCity`(3,28 ItemEther)
- **Hidden Items (2)**: `Route117`(REPEL), `PetalburgCity`(RARE_CANDY)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `field_overworld`, `battle_trainer_root`, `battle_bag_heal`, `battle_party_switch`, `party_menu`, `bag_menu`
- **Failure Traps to Prevent**:
  - Norman's Slaking (Lv 31, `FACADE` + `YAWN` + `FEINT ATTACK` + `COUNTER`, ability Truant attacks every other turn! + 2× Hyper Potion): massive physical damage — abuse Truant turns to heal/attack, watch out for Counter against physical Fighting moves!
  - Room doors stay locked until current room's trainer is defeated -> gym clearing logic MUST fight room trainer before exiting door.
  - Must have a Pokémon capable of learning **HM03 Surf** (e.g. Mudkip/Marshtomp, Zigzagoon/Linoone, Pelipper, Tentacool, Marill) before crossing Route 118!
