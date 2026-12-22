# Stage 08 — Seafloor Cavern Dive, Sootopolis, Sky Pillar Rayquaza & Gym 8 Juan Ice Puzzle (RAIN_BADGE + HM07 Waterfall)

- **Segment**: Late-Game Expansion — Gym 8
- **Maps Covered**: 28 | **On-Map Trainers**: 43 | **HM/Static Obstacles**: 3 | **Corridor Wandering NPCs**: 2 | **Scripted Roadblocks/Ambushes**: 2

## 1. Sequential Clear Conditions

1. Teach **HM08 Dive** (+ have **HM03 Surf**, **HM04 Strength**, **HM06 Rock Smash** in party!)
2. Surf South from Mossdeep through **Route 127 → Route 128** → Dive (`deep_dive`) to **Underwater_Route128** → enter submarine cavern → resurface in **Seafloor Cavern**
3. Solve **Seafloor Cavern** Strength boulder + Ocean Current (`Room 6/7`) puzzles → Room 9 (`27×46` tall sliced!) → defeat **Aqua Leader Archie** → Kyogre awakens!
4. Surf West to **Route 126** → Dive into crater (`Underwater_Route126` → `Underwater_SootopolisCity`) → resurface inside **Sootopolis City**
5. Talk to Steven & Wallace → enter **Cave of Origin** → tell Wallace Rayquaza is at **Sky Pillar**
6. Surf/Fly to **Route 131** → enter **Sky Pillar** (1st visit has NO cracked-floor Mach Bike requirement — floors are intact during story!) → reach **Sky Pillar Top** → awaken **Rayquaza**
7. Return to **Sootopolis City** → witness Rayquaza calming Kyogre & Groudon → receive **HM07 Waterfall** from Wallace!
8. Enter **Sootopolis Gym** → solve 3-stage **thin-ice Hamiltonian puzzle** (`SootopolisCity_Gym_1F`, 64 ice tiles — step on every ice tile ONCE without stepping twice!) → defeat Gym 8 Leader **Juan** (`FLAG_BADGE08_GET`, unlocks HM07 Waterfall)

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `Route127` | 80×80 | `outdoor_route` | - | 8 | up->MOSSDEEP_CITY, down->ROUTE128, left->ROUTE126, dive->UNDERWATER_ROUTE127 |
| `Route128` | 120×40 | `outdoor_route` | - | 7 | up->ROUTE127, down->ROUTE129, right->EVER_GRANDE_CITY, dive->UNDERWATER_ROUTE128 |
| `Underwater_Route128` | 120×40 | `underwater` | - | 0 | up->UNDERWATER_ROUTE127, emerge->ROUTE128 |
| `Underwater_SeafloorCavern` | 14×9 | `underwater` | - | 0 | indoor |
| `SeafloorCavern_Entrance` | 20×20 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SeafloorCavern_Room1` | 20×21 | `indoor_trainer_arena` | - | 2 | indoor |
| `SeafloorCavern_Room6` | 24×23 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SeafloorCavern_Room7` | 23×25 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SeafloorCavern_Room9` | 27×46 | `indoor_room_or_dungeon` | tall_sliced | 0 | indoor |
| `Route126` | 80×80 | `outdoor_route` | - | 8 | up->ROUTE124, right->ROUTE127, dive->UNDERWATER_ROUTE126 |
| `Underwater_Route126` | 80×80 | `underwater` | - | 0 | up->UNDERWATER_ROUTE124, right->UNDERWATER_ROUTE127, emerge->ROUTE126 |
| `Underwater_SootopolisCity` | 20×10 | `underwater` | - | 0 | indoor |
| `SootopolisCity` | 60×60 | `indoor_room_or_dungeon` | tall_sliced, override | 0 | indoor |
| `SootopolisCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `SootopolisCity_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `CaveOfOrigin_Entrance` | 19×26 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `CaveOfOrigin_1F` | 23×23 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `CaveOfOrigin_B1F` | 19×19 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `Route131` | 60×40 | `outdoor_route` | - | 8 | left->PACIFIDLOG_TOWN, right->ROUTE130 |
| `SkyPillar_Entrance` | 18×18 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SkyPillar_1F` | 14×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SkyPillar_2F` | 14×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SkyPillar_3F` | 14×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SkyPillar_4F` | 14×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SkyPillar_5F` | 14×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SkyPillar_Top` | 27×24 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SootopolisCity_Gym_1F` | 17×26 | `gym_arena` | - | 0 | indoor |
| `SootopolisCity_Gym_B1F` | 17×26 | `indoor_trainer_arena` | - | 10 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Sootopolis Gym 1F: 3 thin-ice patches (`THIN_ICE` -> `CRACKED_ICE` -> fall to B1F trainer basement!). Requires single-visit Hamiltonian path solver (`puzzle_ice_slide`) stepping on every ice tile in the patch exactly once before stepping on the north stairs!
- **HMs & Key Items**: HM07 Waterfall (Wallace in Sootopolis), Rain Badge (unlocks HM07 Waterfall), TM03 Water Pulse
- **Terrain Hazards (metatiles)**: `water_surf` (12075 tiles), `deep_dive` (3825 tiles), `ocean_current` (225 tiles), `cracked_floor_mach` (194 tiles), `deep_sand_ash` (116 tiles), `ice_slide` (64 tiles), `pc_or_counter` (5 tiles), `indoor_warp_pad` (5 tiles)

### 3A. Static HM / Field Obstacles (3)

- `SeafloorCavern_Room1` (5,11): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `SeafloorCavern_Room1` (12,11): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `SeafloorCavern_Room1` (5,10): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (30)

- `Route128` (40,22) `OBJ_EVENT_GFX_STEVEN` `choke=False` `flag=FLAG_HIDE_ROUTE_128_STEVEN` `script=0x0`
- `Route128` (37,22) `OBJ_EVENT_GFX_ARCHIE` `choke=False` `flag=FLAG_HIDE_ROUTE_128_ARCHIE` `script=0x0`
- `Route128` (38,21) `OBJ_EVENT_GFX_MAXIE` `choke=False` `flag=FLAG_HIDE_ROUTE_128_MAXIE` `script=0x0`
- `Underwater_SeafloorCavern` (5,4) `OBJ_EVENT_GFX_RIVAL_BRENDAN_NORMAL` `choke=False` `flag=FLAG_HIDE_UNDERWATER_SEA_FLOOR_CAVERN_STOLEN_SUBMARINE` `script=Underwater_SeafloorCavern_EventScript_CheckStolenSub`
- `Underwater_SeafloorCavern` (6,4) `OBJ_EVENT_GFX_RIVAL_BRENDAN_NORMAL` `choke=False` `flag=FLAG_HIDE_UNDERWATER_SEA_FLOOR_CAVERN_STOLEN_SUBMARINE` `script=Underwater_SeafloorCavern_EventScript_CheckStolenSub`
- `Underwater_SeafloorCavern` (7,4) `OBJ_EVENT_GFX_RIVAL_BRENDAN_NORMAL` `choke=False` `flag=FLAG_HIDE_UNDERWATER_SEA_FLOOR_CAVERN_STOLEN_SUBMARINE` `script=Underwater_SeafloorCavern_EventScript_CheckStolenSub`
- `Underwater_SeafloorCavern` (8,4) `OBJ_EVENT_GFX_RIVAL_BRENDAN_NORMAL` `choke=False` `flag=FLAG_HIDE_UNDERWATER_SEA_FLOOR_CAVERN_STOLEN_SUBMARINE` `script=Underwater_SeafloorCavern_EventScript_CheckStolenSub`
- `SeafloorCavern_Entrance` (10,2) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SEAFLOOR_CAVERN_ENTRANCE_AQUA_GRUNT` `script=SeafloorCavern_Entrance_EventScript_Grunt`
- `SeafloorCavern_Room9` (17,38) `OBJ_EVENT_GFX_KYOGRE_FRONT` `choke=False` `flag=FLAG_HIDE_SEAFLOOR_CAVERN_ROOM_9_KYOGRE` `script=0x0`
- `SeafloorCavern_Room9` (9,42) `OBJ_EVENT_GFX_ARCHIE` `choke=False` `flag=FLAG_HIDE_SEAFLOOR_CAVERN_ROOM_9_ARCHIE` `script=0x0`
- `SeafloorCavern_Room9` (9,42) `OBJ_EVENT_GFX_MAXIE` `choke=False` `flag=FLAG_HIDE_SEAFLOOR_CAVERN_ROOM_9_MAXIE` `script=0x0`
- `SeafloorCavern_Room9` (8,41) `OBJ_EVENT_GFX_MAGMA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SEAFLOOR_CAVERN_ROOM_9_MAGMA_GRUNTS` `script=0x0`
- `SeafloorCavern_Room9` (8,42) `OBJ_EVENT_GFX_MAGMA_MEMBER_F` `choke=False` `flag=FLAG_HIDE_SEAFLOOR_CAVERN_ROOM_9_MAGMA_GRUNTS` `script=0x0`
- `SeafloorCavern_Room9` (17,38) `OBJ_EVENT_GFX_KYOGRE_ASLEEP` `choke=False` `flag=FLAG_HIDE_SEAFLOOR_CAVERN_ROOM_9_KYOGRE_ASLEEP` `script=0x0`
- `SootopolisCity` (47,33) `OBJ_EVENT_GFX_WOMAN_4` `choke=False` `flag=FLAG_HIDE_SOOTOPOLIS_CITY_RESIDENTS` `script=SootopolisCity_EventScript_Woman2`
- `SootopolisCity` (51,14) `OBJ_EVENT_GFX_NINJA_BOY` `choke=True` `flag=0` `script=SootopolisCity_EventScript_NinjaBoy`
- `SootopolisCity` (43,26) `OBJ_EVENT_GFX_BOY_1` `choke=True` `flag=0` `script=SootopolisCity_EventScript_Boy1`
- `SootopolisCity` (20,36) `OBJ_EVENT_GFX_STEVEN` `choke=False` `flag=FLAG_HIDE_SOOTOPOLIS_CITY_STEVEN` `script=SootopolisCity_EventScript_Steven`
- `SootopolisCity` (31,41) `OBJ_EVENT_GFX_RAYQUAZA` `choke=False` `flag=FLAG_HIDE_SOOTOPOLIS_CITY_RAYQUAZA` `script=0x0`
- `SootopolisCity` (17,44) `OBJ_EVENT_GFX_MANIAC` `choke=False` `flag=FLAG_HIDE_SOOTOPOLIS_CITY_RESIDENTS` `script=SootopolisCity_EventScript_Maniac`
- ... (+10 more)

### 3C. Dynamic Wandering People Crossing Narrow Corridors (2)

- `SootopolisCity` (49,34) range=[1, 1] `OBJ_EVENT_GFX_WOMAN_5` `MOVEMENT_TYPE_WANDER_UP_AND_DOWN` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `SootopolisCity_PokemonCenter_1F` (2,3) range=[1, 1] `OBJ_EVENT_GFX_WOMAN_1` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 2)

- `SeafloorCavern_Room9` (17,42) **`forced_battle_or_ambush`**: `SeafloorCavern_Room9_EventScript_ArchieAwakenKyogre` (`VAR_SEAFLOOR_CAVERN_STATE == 0`)
- `SkyPillar_Top` (14,9) **`escort_or_pushback_roadblock`**: `SkyPillar_Top_EventScript_AwakenRayquaza` (`VAR_SKY_PILLAR_RAYQUAZA_CRY_DONE == 0`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route127` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `Route128` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `SeafloorCavern_Entrance` (Lv 5–35): GOLBAT, TENTACOOL, ZUBAT
- `SeafloorCavern_Room1` (Lv 28–36): GOLBAT, ZUBAT
- `SeafloorCavern_Room6` (Lv 5–36): GOLBAT, ZUBAT
- `SeafloorCavern_Room7` (Lv 5–36): GOLBAT, ZUBAT
- `Route126` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `Underwater_Route126` (Lv 20–35): CHINCHOU, CLAMPERL, RELICANTH
- `SootopolisCity` (Lv 5–35): MAGIKARP
- `CaveOfOrigin_Entrance` (Lv 28–36): GOLBAT, ZUBAT
- `CaveOfOrigin_1F` (Lv 30–36): GOLBAT, SABLEYE, ZUBAT
- `Route131` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `SkyPillar_1F` (Lv 33–38): BANETTE, CLAYDOL, GOLBAT, SABLEYE
- `SkyPillar_3F` (Lv 33–38): BANETTE, CLAYDOL, GOLBAT, SABLEYE
- `SkyPillar_5F` (Lv 33–39): ALTARIA, BANETTE, CLAYDOL, GOLBAT, SABLEYE

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`AQUA LEADER ARCHIE`** (ID `34` | Healing Items: `SUPER POTION, SUPER POTION`):
  - Lv 41 **MIGHTYENA** (Dark): `ROAR, SWAGGER, SCARY FACE, TAKE DOWN`
  - Lv 41 **CROBAT** (Poison/Flying): `BITE, WING ATTACK, CONFUSE RAY, AIR CUTTER`
  - Lv 43 **SHARPEDO** (Water/Dark): `SCREECH, SLASH, TAUNT, SWAGGER`
- **`LEADER JUAN`** (ID `272` | Healing Items: `HYPER POTION, HYPER POTION`):
  - Lv 41 **LUVDISC** (Water): `WATER PULSE, ATTRACT, SWEET KISS, FLAIL`
  - Lv 41 **WHISCASH** (Water/Ground): `RAIN DANCE, WATER PULSE, AMNESIA, EARTHQUAKE`
  - Lv 43 **SEALEO** (Ice/Water): `ENCORE, BODY SLAM, AURORA BEAM, WATER PULSE`
  - Lv 43 **CRAWDAUNT** (Water/Dark): `WATER PULSE, CRABHAMMER, TAUNT, LEER`
  - Lv 46 **KINGDRA** (Water/Dragon @CHESTO BERRY): `WATER PULSE, DOUBLE TEAM, ICE BEAM, REST`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `SootopolisCity_Mart`** (`SootopolisCity_Mart_Pokemart`): ULTRA_BALL(1200₽), HYPER_POTION(1200₽), MAX_POTION(2500₽), FULL_HEAL(600₽), REVIVE(1500₽), MAX_REPEL(700₽), X_ATTACK(500₽), X_DEFEND(550₽), SHADOW_MAIL(50₽)
- **Floor Pickups (5)**: `Route127`(14,6 ItemZinc), `Route127`(64,39 ItemCarbos), `Route127`(13,20 ItemRareCandy), `SeafloorCavern_Room9`(14,5 ItemTMEarthquake), `Route126`(14,1 ItemGreenShard)
- **Hidden Items (13)**: `Route128`(HEART_SCALE), `Route128`(HEART_SCALE), `Route128`(HEART_SCALE), `Underwater_Route128`(PROTEIN), `Underwater_Route128`(PEARL), `Underwater_Route126`(HEART_SCALE), `Underwater_Route126`(ULTRA_BALL), `Underwater_Route126`(STARDUST), `Underwater_Route126`(PEARL), `Underwater_Route126`(IRON), `Underwater_Route126`(YELLOW_SHARD), `Underwater_Route126`(BIG_PEARL)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `hm_field_prompt`, `gym_puzzle_bike_terrain`, `battle_trainer_root`, `battle_bag_heal`, `battle_party_switch`
- **Failure Traps to Prevent**:
  - Seafloor Cavern requires **4 HMs simultaneously** (Surf, Dive, Strength, Rock Smash) + ocean currents in Rooms 6–7!
  - Sootopolis Gym thin ice (`64` tiles): stepping on any cracked ice tile a 2nd time drops you into B1F full of trainers -> MUST solve without revisiting tiles (`puzzle_ice_slide`)!
  - Juan's Kingdra (Lv 46, `DOUBLE TEAM` + `REST` + Chesto Berry + `ICE BEAM` + `WATER PULSE` + 2× Hyper Potion): stall nightmare if allowed to stack Double Team — burst down fast or use guaranteed-hit moves (`AERIAL ACE`, `SHOCK WAVE`, `FAINT ATTACK`)!
