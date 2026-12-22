# Stage 03 — Slateport Museum, Route 110 Rival, Mauville Bike & Gym 3 Wattson (DYNAMO_BADGE)

- **Segment**: Mid-Game Expansion — Gym 3
- **Maps Covered**: 14 | **On-Map Trainers**: 33 | **HM/Static Obstacles**: 3 | **Corridor Wandering NPCs**: 4 | **Scripted Roadblocks/Ambushes**: 3

## 1. Sequential Clear Conditions

1. Arrive at Route 109 beach → walk North into **Slateport City**
2. Visit **Stern's Shipyard 1F** (talk to Dock) → clears Aqua Grunt line blocking **Oceanic Museum**!
3. Pay 50 Pokédollars to enter Oceanic Museum 1F → go to 2F → deliver Devon Goods to Capt. Stern → defeat 2 Team Aqua Grunts + Archie cutscene
4. Head North onto **Route 110** → defeat **Rival ambush** (notorious Marshtomp/Combusken/Grovyle Lv 20 spike!) → arrive in **Mauville City**
5. In Mauville City: get **HM06 Rock Smash** (House1), get **Mach Bike / Acro Bike** from Rydel's Cycles (free!), defeat **Wally** outside Mauville Gym
6. Enter **Mauville Gym** → step on electric floor switches to deactivate barriers → defeat Gym 3 Leader **Wattson** (`FLAG_BADGE03_GET`, unlocks HM06 Rock Smash)

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `Route109` | 40×63 | `outdoor_route` | - | 14 | up->SLATEPORT_CITY, left->ROUTE108 |
| `SlateportCity` | 40×60 | `outdoor_town` | mart | 0 | up->ROUTE110, down->ROUTE109, right->ROUTE134 |
| `SlateportCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `SlateportCity_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `SlateportCity_SternsShipyard_1F` | 21×15 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SlateportCity_OceanicMuseum_1F` | 20×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `SlateportCity_OceanicMuseum_2F` | 20×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `Route110` | 40×100 | `outdoor_route` | - | 14 | up->MAUVILLE_CITY, down->SLATEPORT_CITY, left->ROUTE103 |
| `MauvilleCity` | 40×20 | `outdoor_town` | override | 0 | up->ROUTE111, down->ROUTE110, left->ROUTE117, right->ROUTE118 |
| `MauvilleCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `MauvilleCity_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `MauvilleCity_BikeShop` | 12×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `MauvilleCity_House1` | 11×8 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `MauvilleCity_Gym` | 10×21 | `gym_arena` | - | 5 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Mauville Gym: floor switch `coord_events` toggle horizontal/vertical electric barriers on/off — requires tracking switch states / dynamic virtual barrier updates after stepping on switches.
- **HMs & Key Items**: HM06 Rock Smash (Mauville House1), Mach Bike / Acro Bike (Rydel's Cycles), Dynamo Badge (unlocks HM06 Rock Smash), TM34 Shock Wave
- **Terrain Hazards (metatiles)**: `water_surf` (3172 tiles), `deep_sand_ash` (641 tiles), `tall_grass` (214 tiles), `pc_or_counter` (100 tiles), `indoor_warp_pad` (2 tiles)

### 3A. Static HM / Field Obstacles (3)

- `Route110` (5,11): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route110` (6,11): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route110` (7,11): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (59)

- `Route109` (21,26) `OBJ_EVENT_GFX_MR_BRINEYS_BOAT` `choke=False` `flag=FLAG_HIDE_ROUTE_109_MR_BRINEY_BOAT` `script=0x0`
- `Route109` (21,24) `OBJ_EVENT_GFX_EXPERT_M` `choke=False` `flag=FLAG_HIDE_ROUTE_109_MR_BRINEY` `script=Route109_EventScript_MrBriney`
- `SlateportCity` (31,27) `OBJ_EVENT_GFX_AQUA_MEMBER_F` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt1`
- `SlateportCity` (5,43) `OBJ_EVENT_GFX_COOK` `choke=True` `flag=0` `script=SlateportCity_EventScript_Cook`
- `SlateportCity` (29,13) `OBJ_EVENT_GFX_CAMERAMAN` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_GABBY_AND_TY` `script=SlateportCity_EventScript_Ty`
- `SlateportCity` (28,14) `OBJ_EVENT_GFX_REPORTER_F` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_GABBY_AND_TY` `script=SlateportCity_EventScript_Gabby`
- `SlateportCity` (28,13) `OBJ_EVENT_GFX_SCIENTIST_1` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_CAPTAIN_STERN` `script=SlateportCity_EventScript_CaptStern`
- `SlateportCity` (37,41) `OBJ_EVENT_GFX_SAILOR` `choke=True` `flag=0` `script=SlateportCity_EventScript_Sailor1`
- `SlateportCity` (30,27) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt2`
- `SlateportCity` (29,27) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt3`
- `SlateportCity` (6,38) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=SlateportCity_EventScript_DecorClerk`
- `SlateportCity` (5,51) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=SlateportCity_EventScript_DollClerk`
- `SlateportCity` (11,47) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TM_SALESMAN` `script=SlateportCity_EventScript_PowerTMClerk`
- `SlateportCity` (22,27) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt4`
- `SlateportCity` (23,27) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt5`
- `SlateportCity` (24,27) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt6`
- `SlateportCity` (21,26) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt7`
- `SlateportCity` (20,26) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt8`
- `SlateportCity` (26,27) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt9`
- `SlateportCity` (28,27) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_TEAM_AQUA` `script=SlateportCity_EventScript_AquaGrunt10`
- ... (+39 more)

### 3C. Dynamic Wandering People Crossing Narrow Corridors (4)

- `SlateportCity` (34,29) range=[1, 0] `OBJ_EVENT_GFX_MAN_1` `MOVEMENT_TYPE_WANDER_LEFT_AND_RIGHT` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `SlateportCity` (8,42) range=[1, 1] `OBJ_EVENT_GFX_GIRL_1` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `SlateportCity` (9,50) range=[0, 1] `OBJ_EVENT_GFX_POKEFAN_F` `MOVEMENT_TYPE_WANDER_UP_AND_DOWN` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `Route110` (9,57) range=[1, 1] `OBJ_EVENT_GFX_CYCLING_TRIATHLETE_M` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 3)

- `SlateportCity` (10,13) **`escort_or_pushback_roadblock`**: `SlateportCity_EventScript_ScottBattleTentScene` (`VAR_SLATEPORT_OUTSIDE_MUSEUM_STATE == 2`)
- `SlateportCity_OceanicMuseum_1F` (9,7) **`escort_or_pushback_roadblock`**: `SlateportCity_OceanicMuseum_1F_EventScript_PayEntranceFeeLeft` (`VAR_SLATEPORT_MUSEUM_1F_STATE == 0`)
- `SlateportCity_OceanicMuseum_1F` (10,7) **`escort_or_pushback_roadblock`**: `SlateportCity_OceanicMuseum_1F_EventScript_PayEntranceFeeRight` (`VAR_SLATEPORT_MUSEUM_1F_STATE == 0`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route109` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `SlateportCity` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `Route110` (Lv 5–35): ELECTRIKE, GULPIN, MINUN, ODDISH, PLUSLE, POOCHYENA, WINGULL

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`LEADER WATTSON`** (ID `267` | Healing Items: `SUPER POTION, SUPER POTION`):
  - Lv 20 **VOLTORB** (Electric): `ROLLOUT, SPARK, SELFDESTRUCT, SHOCK WAVE`
  - Lv 20 **ELECTRIKE** (Electric): `SHOCK WAVE, LEER, QUICK ATTACK, HOWL`
  - Lv 22 **MAGNETON** (Electric/Steel): `SUPERSONIC, SHOCK WAVE, THUNDER WAVE, SONICBOOM`
  - Lv 24 **MANECTRIC** (Electric @SITRUS BERRY): `QUICK ATTACK, THUNDER WAVE, SHOCK WAVE, HOWL`
- **`PKMN TRAINER BRENDAN`** (ID `521` | Healing Items: `None`):
  - Lv 18 **SLUGMA** (Fire): `YAWN, SMOG, EMBER, ROCK THROW`
  - Lv 18 **WINGULL** (Water/Flying): `GROWL, WATER GUN, SUPERSONIC, WING ATTACK`
  - Lv 20 **GROVYLE** (Grass): `ABSORB, QUICK ATTACK, FURY CUTTER, PURSUIT`
- **`PKMN TRAINER BRENDAN`** (ID `524` | Healing Items: `None`):
  - Lv 18 **WINGULL** (Water/Flying): `GROWL, WATER GUN, SUPERSONIC, WING ATTACK`
  - Lv 18 **LOMBRE** (Water/Grass): `ASTONISH, GROWL, ABSORB, NATURE POWER`
  - Lv 20 **COMBUSKEN** (Fire/Fighting): `FOCUS ENERGY, EMBER, DOUBLE KICK, PECK`
- **`PKMN TRAINER BRENDAN`** (ID `527` | Healing Items: `None`):
  - Lv 18 **LOMBRE** (Water/Grass): `ASTONISH, GROWL, ABSORB, NATURE POWER`
  - Lv 18 **SLUGMA** (Fire): `YAWN, SMOG, EMBER, ROCK THROW`
  - Lv 20 **MARSHTOMP** (Water/Ground): `WATER GUN, BIDE, MUD SHOT, FORESIGHT`
- **`PKMN TRAINER MAY`** (ID `530` | Healing Items: `None`):
  - Lv 18 **WINGULL** (Water/Flying): `GROWL, WATER GUN, SUPERSONIC, WING ATTACK`
  - Lv 18 **SLUGMA** (Fire): `YAWN, SMOG, EMBER, ROCK THROW`
  - Lv 20 **GROVYLE** (Grass): `ABSORB, QUICK ATTACK, FURY CUTTER, PURSUIT`
- **`PKMN TRAINER MAY`** (ID `533` | Healing Items: `None`):
  - Lv 18 **WINGULL** (Water/Flying): `GROWL, WATER GUN, SUPERSONIC, WING ATTACK`
  - Lv 18 **LOMBRE** (Water/Grass): `ASTONISH, GROWL, ABSORB, NATURE POWER`
  - Lv 20 **COMBUSKEN** (Fire/Fighting): `FOCUS ENERGY, EMBER, DOUBLE KICK, PECK`
- **`PKMN TRAINER MAY`** (ID `536` | Healing Items: `None`):
  - Lv 18 **LOMBRE** (Water/Grass): `ASTONISH, GROWL, ABSORB, NATURE POWER`
  - Lv 18 **SLUGMA** (Fire): `YAWN, SMOG, EMBER, ROCK THROW`
  - Lv 20 **MARSHTOMP** (Water/Ground): `WATER GUN, BIDE, MUD SHOT, FORESIGHT`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `SlateportCity`** (`SlateportCity_Pokemart_EnergyGuru`): PROTEIN(9800₽), IRON(9800₽), CARBOS(9800₽), ZINC(9800₽), CALCIUM(9800₽), HP_UP(9800₽)
- **Mart `SlateportCity`** (`SlateportCity_Pokemart_PowerTMs`): TM_HIDDEN_POWER(0₽), TM_SECRET_POWER(0₽)
- **Mart `SlateportCity_Mart`** (`SlateportCity_Mart_Pokemart`): POKE_BALL(200₽), GREAT_BALL(600₽), POTION(300₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), ESCAPE_ROPE(550₽), REPEL(350₽), HARBOR_MAIL(50₽)
- **Mart `MauvilleCity_Mart`** (`MauvilleCity_Mart_Pokemart`): POKE_BALL(200₽), GREAT_BALL(600₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽), X_SPEED(350₽), X_ATTACK(500₽), X_DEFEND(550₽), GUARD_SPEC(700₽), DIRE_HIT(650₽), X_ACCURACY(950₽)
- **Floor Pickups (6)**: `Route109`(27,46 ItemPPUp), `Route109`(25,6 ItemPotion), `Route110`(30,69 ItemDireHit), `Route110`(26,47 ItemRareCandy), `Route110`(6,38 ItemElixir), `MauvilleCity`(28,19 ItemXSpeed)
- **Hidden Items (10)**: `Route109`(REVIVE), `Route109`(HEART_SCALE), `Route109`(GREAT_BALL), `Route109`(ETHER), `Route109`(HEART_SCALE), `Route109`(HEART_SCALE), `Route110`(REVIVE), `Route110`(GREAT_BALL), `Route110`(POKE_BALL), `Route110`(FULL_HEAL)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `dialog_yes_no_prompt`, `shop_modal_4depth`, `bag_menu`, `party_menu`, `battle_trainer_root`, `gym_puzzle_bike_terrain`
- **Failure Traps to Prevent**:
  - Slateport Oceanic Museum entrance blocked by Aqua Grunts until you talk to Dock in Stern's Shipyard 1F, and requires 50₽ fee (`SlateportCity_OceanicMuseum_1F_EventScript_PayEntranceFeeLeft`).
  - Route 110 Rival (Lv 18–20, starter evolved + Wailmer/Numel/Shroomish): biggest early difficulty spike in Emerald — heal before crossing under Cycling Road!
  - Wattson's Magneton (Lv 22, Steel/Electric — resists Normal/Flying/Grass/Ice/Rock, immune to Poison; 4× weak to Ground, 2× weak to Fire/Fighting!) + Manectric (Lv 24) + 2× Super Potion.
