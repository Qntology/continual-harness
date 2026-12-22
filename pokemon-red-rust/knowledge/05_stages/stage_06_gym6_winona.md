# Stage 06 — Route 118 Surf, Weather Institute, Route 119 Rival, Devon Scope Kecleon & Gym 6 Winona (FEATHER_BADGE)

- **Segment**: Mid-Game Expansion — Gym 6
- **Maps Covered**: 9 | **On-Map Trainers**: 49 | **HM/Static Obstacles**: 34 | **Corridor Wandering NPCs**: 2 | **Scripted Roadblocks/Ambushes**: 3

## 1. Sequential Clear Conditions

1. From Mauville City head East to **Route 118** → Surf across water (`water_surf`) → Steven cutscene (`Route118_EventScript_StevenTrigger0`)
2. Head North through **Route 119** (898 tall grass tiles + Acro Bike optional paths) → enter **Weather Institute 1F & 2F** → defeat Aqua Grunts & **Aqua Admin Shelly** → receive **Castform** (Lv 25)
3. Cross Route 119 bridge → defeat **Rival** → receive **HM02 Fly** → arrive in **Fortree City**
4. Fortree Gym entrance is blocked by an **invisible `OBJ_EVENT_GFX_KECLEON`**! Head East to **Route 120** bridge → meet **Steven** → battle Kecleon → receive **Devon Scope**
5. Return to Fortree City → face invisible Kecleon in front of Gym + press `A` (use Devon Scope) → enter **Fortree Gym**
6. Solve **Fortree Gym** rotating turnstile gate puzzle → defeat Gym 6 Leader **Winona** (`FLAG_BADGE06_GET`, unlocks HM02 Fly)

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `Route118` | 80×20 | `outdoor_route` | - | 7 | up->ROUTE119, left->MAUVILLE_CITY, right->ROUTE123 |
| `Route119` | 40×140 | `outdoor_route` | - | 17 | down->ROUTE118, right->FORTREE_CITY |
| `Route119_WeatherInstitute_1F` | 20×13 | `indoor_trainer_arena` | - | 2 | indoor |
| `Route119_WeatherInstitute_2F` | 20×11 | `indoor_trainer_arena` | - | 4 | indoor |
| `FortreeCity` | 40×20 | `outdoor_town` | override | 0 | left->ROUTE119, right->ROUTE120 |
| `FortreeCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `FortreeCity_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `FortreeCity_Gym` | 20×25 | `gym_arena` | - | 6 | indoor |
| `Route120` | 40×100 | `outdoor_route` | - | 13 | left->FORTREE_CITY, right->ROUTE121 |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Fortree Gym: rotating wooden turnstile gates (`ROTATING` / push-direction gates) that swing 90° when walked into from one side — requires directional approach.
- **HMs & Key Items**: Castform (Weather Institute), HM02 Fly (Route 119 Rival), Devon Scope (Route 120 Steven), Feather Badge (unlocks HM02 Fly), TM40 Aerial Ace
- **Terrain Hazards (metatiles)**: `tall_grass` (1598 tiles), `water_surf` (1118 tiles), `ledge_oneway` (130 tiles), `deep_sand_ash` (122 tiles), `acro_bike_rail` (55 tiles), `fortree_gate` (27 tiles), `waterfall` (24 tiles), `pc_or_counter` (6 tiles), `muddy_slope_mach` (2 tiles), `indoor_warp_pad` (1 tiles)

### 3A. Static HM / Field Obstacles (34)

- `Route118` (35,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route118` (36,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route118` (37,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route118` (38,8): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route119` (24,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route119` (25,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route119` (26,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route119` (8,23): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route119` (9,23): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route119` (29,90): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route119` (30,90): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route119` (31,6): **`DEVON_SCOPE_INVISIBLE`** (`OBJ_EVENT_GFX_KECLEON`)
- `Route119` (25,15): **`DEVON_SCOPE_INVISIBLE`** (`OBJ_EVENT_GFX_KECLEON`)
- `FortreeCity` (25,8): **`DEVON_SCOPE_INVISIBLE`** (`OBJ_EVENT_GFX_KECLEON`)
- `Route120` (4,79): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (5,79): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (6,79): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (7,79): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (34,24): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (35,24): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (36,24): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (9,92): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (10,92): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (11,92): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route120` (35,32): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- ... (+9 more in `02_world_atlas_518.json`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (24)

- `Route118` (33,8) `OBJ_EVENT_GFX_REPORTER_F` `choke=False` `flag=FLAG_HIDE_ROUTE_118_GABBY_AND_TY_1` `script=GabbyAndTy_EventScript_GabbyBattle2`
- `Route118` (34,8) `OBJ_EVENT_GFX_CAMERAMAN` `choke=False` `flag=FLAG_HIDE_ROUTE_118_GABBY_AND_TY_1` `script=GabbyAndTy_EventScript_TyBattle2`
- `Route118` (33,8) `OBJ_EVENT_GFX_REPORTER_F` `choke=False` `flag=FLAG_HIDE_ROUTE_118_GABBY_AND_TY_2` `script=GabbyAndTy_EventScript_GabbyBattle5`
- `Route118` (34,8) `OBJ_EVENT_GFX_CAMERAMAN` `choke=False` `flag=FLAG_HIDE_ROUTE_118_GABBY_AND_TY_2` `script=GabbyAndTy_EventScript_TyBattle5`
- `Route118` (33,8) `OBJ_EVENT_GFX_REPORTER_F` `choke=False` `flag=FLAG_HIDE_ROUTE_118_GABBY_AND_TY_3` `script=GabbyAndTy_EventScript_GabbyBattle6`
- `Route118` (34,8) `OBJ_EVENT_GFX_CAMERAMAN` `choke=False` `flag=FLAG_HIDE_ROUTE_118_GABBY_AND_TY_3` `script=GabbyAndTy_EventScript_TyBattle6`
- `Route118` (28,8) `OBJ_EVENT_GFX_FISHERMAN` `choke=True` `flag=0` `script=Route118_EventScript_GoodRodFisherman`
- `Route118` (44,7) `OBJ_EVENT_GFX_STEVEN` `choke=False` `flag=FLAG_HIDE_ROUTE_118_STEVEN` `script=0x0`
- `Route119` (13,33) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_ROUTE_119_TEAM_AQUA` `script=Route119_EventScript_BridgeAquaGrunt1`
- `Route119` (13,34) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_ROUTE_119_TEAM_AQUA` `script=Route119_EventScript_BridgeAquaGrunt2`
- `Route119` (28,25) `OBJ_EVENT_GFX_SCOTT` `choke=False` `flag=FLAG_HIDE_ROUTE_119_SCOTT` `script=0x0`
- `Route119_WeatherInstitute_1F` (5,4) `OBJ_EVENT_GFX_MAN_4` `choke=False` `flag=FLAG_HIDE_WEATHER_INSTITUTE_1F_WORKERS` `script=Route119_WeatherInstitute_1F_EventScript_InstituteWorker2`
- `Route119_WeatherInstitute_1F` (2,11) `OBJ_EVENT_GFX_MAN_4` `choke=False` `flag=FLAG_HIDE_WEATHER_INSTITUTE_1F_WORKERS` `script=Route119_WeatherInstitute_1F_EventScript_InstituteWorker1`
- `Route119_WeatherInstitute_2F` (0,6) `OBJ_EVENT_GFX_MAN_4` `choke=False` `flag=FLAG_HIDE_WEATHER_INSTITUTE_2F_WORKERS` `script=0x0`
- `Route119_WeatherInstitute_2F` (1,7) `OBJ_EVENT_GFX_MAN_4` `choke=False` `flag=FLAG_HIDE_WEATHER_INSTITUTE_2F_WORKERS` `script=0x0`
- `Route119_WeatherInstitute_2F` (16,6) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_WEATHER_INSTITUTE_2F_AQUA_GRUNT_M` `script=0x0`
- `FortreeCity` (31,3) `OBJ_EVENT_GFX_MAN_2` `choke=True` `flag=0` `script=FortreeCity_EventScript_Man`
- `FortreeCity` (9,16) `OBJ_EVENT_GFX_GAMEBOY_KID` `choke=True` `flag=0` `script=FortreeCity_EventScript_GameboyKid`
- `FortreeCity_Mart` (1,3) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=FortreeCity_Mart_EventScript_Clerk`
- `Route120` (37,5) `OBJ_EVENT_GFX_CAMERAMAN` `choke=True` `flag=FLAG_HIDE_ROUTE_120_GABBY_AND_TY_1` `script=GabbyAndTy_EventScript_TyBattle3`
- ... (+4 more)

### 3C. Dynamic Wandering People Crossing Narrow Corridors (2)

- `Route119` (19,133) range=[2, 1] `OBJ_EVENT_GFX_CYCLING_TRIATHLETE_M` `MOVEMENT_TYPE_WANDER_LEFT_AND_RIGHT` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `FortreeCity` (32,16) range=[1, 1] `OBJ_EVENT_GFX_GIRL_1` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 3)

- `Route118` (43,11) **`escort_or_pushback_roadblock`**: `Route118_EventScript_StevenTrigger0` (`VAR_ROUTE118_STATE == 0`)
- `Route118` (44,11) **`escort_or_pushback_roadblock`**: `Route118_EventScript_StevenTrigger1` (`VAR_ROUTE118_STATE == 0`)
- `Route118` (45,11) **`escort_or_pushback_roadblock`**: `Route118_EventScript_StevenTrigger2` (`VAR_ROUTE118_STATE == 0`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route118` (Lv 5–35): ELECTRIKE, KECLEON, LINOONE, MANECTRIC, WINGULL, ZIGZAGOON
- `Route119` (Lv 5–35): KECLEON, LINOONE, ODDISH, TROPIUS, ZIGZAGOON
- `Route120` (Lv 5–35): ABSOL, KECLEON, MARILL, MIGHTYENA, ODDISH, POOCHYENA, SEEDOT

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`AQUA ADMIN SHELLY`** (ID `32` | Healing Items: `None`):
  - Lv 28 **CARVANHA** (Water/Dark): `FOCUS ENERGY, SCARY FACE, CRUNCH, SCREECH`
  - Lv 28 **MIGHTYENA** (Dark): `BITE, ODOR SLEUTH, ROAR, SWAGGER`
- **`LEADER WINONA`** (ID `270` | Healing Items: `HYPER POTION, HYPER POTION`):
  - Lv 29 **SWABLU** (Normal/Flying): `PERISH SONG, MIRROR MOVE, SAFEGUARD, AERIAL ACE`
  - Lv 29 **TROPIUS** (Grass/Flying): `SUNNY DAY, AERIAL ACE, SOLARBEAM, SYNTHESIS`
  - Lv 30 **PELIPPER** (Water/Flying): `WATER GUN, SUPERSONIC, PROTECT, AERIAL ACE`
  - Lv 31 **SKARMORY** (Steel/Flying): `SAND-ATTACK, FURY ATTACK, STEEL WING, AERIAL ACE`
  - Lv 33 **ALTARIA** (Dragon/Flying @ORAN BERRY): `EARTHQUAKE, DRAGONBREATH, DRAGON DANCE, AERIAL ACE`
- **`PKMN TRAINER BRENDAN`** (ID `522` | Healing Items: `None`):
  - Lv 29 **SLUGMA** (Fire): `EMBER, ROCK THROW, HARDEN, AMNESIA`
  - Lv 29 **PELIPPER** (Water/Flying): `SUPERSONIC, WING ATTACK, MIST, PROTECT`
  - Lv 31 **GROVYLE** (Grass): `FURY CUTTER, PURSUIT, SCREECH, LEAF BLADE`
- **`PKMN TRAINER BRENDAN`** (ID `525` | Healing Items: `None`):
  - Lv 29 **PELIPPER** (Water/Flying): `SUPERSONIC, WING ATTACK, MIST, PROTECT`
  - Lv 29 **LOMBRE** (Water/Grass): `ABSORB, NATURE POWER, FAKE OUT, FURY SWIPES`
  - Lv 31 **COMBUSKEN** (Fire/Fighting): `DOUBLE KICK, PECK, SAND-ATTACK, BULK UP`
- **`PKMN TRAINER BRENDAN`** (ID `528` | Healing Items: `None`):
  - Lv 29 **LOMBRE** (Water/Grass): `ABSORB, NATURE POWER, FAKE OUT, FURY SWIPES`
  - Lv 29 **SLUGMA** (Fire): `EMBER, ROCK THROW, HARDEN, AMNESIA`
  - Lv 31 **MARSHTOMP** (Water/Ground): `MUD SHOT, FORESIGHT, MUD SPORT, TAKE DOWN`
- **`PKMN TRAINER MAY`** (ID `531` | Healing Items: `None`):
  - Lv 29 **SLUGMA** (Fire): `EMBER, ROCK THROW, HARDEN, AMNESIA`
  - Lv 29 **LOMBRE** (Water/Grass): `ABSORB, NATURE POWER, FAKE OUT, FURY SWIPES`
  - Lv 31 **GROVYLE** (Grass): `FURY CUTTER, PURSUIT, SCREECH, LEAF BLADE`
- **`PKMN TRAINER MAY`** (ID `534` | Healing Items: `None`):
  - Lv 29 **PELIPPER** (Water/Flying): `SUPERSONIC, WING ATTACK, MIST, PROTECT`
  - Lv 29 **LOMBRE** (Water/Grass): `ABSORB, NATURE POWER, FAKE OUT, FURY SWIPES`
  - Lv 31 **COMBUSKEN** (Fire/Fighting): `DOUBLE KICK, PECK, SAND-ATTACK, BULK UP`
- **`PKMN TRAINER MAY`** (ID `537` | Healing Items: `None`):
  - Lv 29 **LOMBRE** (Water/Grass): `ABSORB, NATURE POWER, FAKE OUT, FURY SWIPES`
  - Lv 29 **SLUGMA** (Fire): `EMBER, ROCK THROW, HARDEN, AMNESIA`
  - Lv 31 **MARSHTOMP** (Water/Ground): `MUD SHOT, FORESIGHT, MUD SPORT, TAKE DOWN`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `FortreeCity_Mart`** (`FortreeCity_Mart_Pokemart`): GREAT_BALL(600₽), ULTRA_BALL(1200₽), SUPER_POTION(700₽), HYPER_POTION(1200₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽), REVIVE(1500₽), SUPER_REPEL(500₽), WOOD_MAIL(50₽)
- **Floor Pickups (15)**: `Route118`(69,7 ItemHyperPotion), `Route119`(12,121 ItemSuperRepel), `Route119`(4,96 ItemZinc), `Route119`(29,53 ItemElixir), `Route119`(25,76 ItemLeafStone), `Route119`(8,18 ItemRareCandy), `Route119`(33,117 ItemHyperPotion), `Route119`(3,56 ItemHyperPotion2), `Route119`(19,5 ItemNugget), `Route119`(24,42 ItemElixir2), `Route120`(20,55 ItemNugget), `Route120`(7,89 ItemFullHeal)
- **Hidden Items (10)**: `Route118`(IRON), `Route118`(HEART_SCALE), `Route119`(CALCIUM), `Route119`(ULTRA_BALL), `Route119`(FULL_HEAL), `Route119`(MAX_ETHER), `Route120`(RARE_CANDY), `Route120`(REVIVE), `Route120`(RARE_CANDY), `Route120`(ZINC)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `hm_field_prompt`, `dialog_yes_no_prompt`, `gym_puzzle_bike_terrain`, `battle_trainer_root`, `battle_bag_heal`
- **Failure Traps to Prevent**:
  - Invisible Kecleon blocking Fortree Gym (`DEVON_SCOPE_INVISIBLE`): MUST NOT infinitely bump into it before owning Devon Scope — treat as static obstacle until Devon Scope is obtained (`progress_epoch` advances!), then interact (`A`) to clear!
  - Route 119 has 898 tall grass tiles + rain weather -> keep Super Repels or high level + potions.
  - Winona's Altaria (Lv 33, `DRAGON DANCE` + `EARTHQUAKE` + `AERIAL ACE` + `DRAGON BREATH` + 2× Hyper Potion): 4× weak to Ice (`ICE BEAM` / Castform Hail+Powder Snow), watch out if it sets up Dragon Dance!
