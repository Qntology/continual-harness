# Stage 04 — Fiery Path, Fallarbor, Meteor Falls, Mt. Chimney Maxie & Gym 4 Flannery (HEAT_BADGE)

- **Segment**: Mid-Game Expansion — Gym 4
- **Maps Covered**: 18 | **On-Map Trainers**: 68 | **HM/Static Obstacles**: 25 | **Corridor Wandering NPCs**: 2 | **Scripted Roadblocks/Ambushes**: 1

## 1. Sequential Clear Conditions

1. Teach **HM06 Rock Smash** to a party Pokémon → smash rocks blocking Route 111 South (and optional Rusturf Tunnel shortcut for **HM04 Strength**!)
2. Head North on Route 111 → Route 112 (avoid desert sandstorm without Go-Goggles; cable car blocked by Magma Grunts) → pass through **Fiery Path** → Route 111 North → Route 113 (ash grass) → **Fallarbor Town**
3. Head West through Route 114 → enter **Meteor Falls 1F 1R** → witness Team Magma stealing Meteorite cutscene (`MeteorFalls_1F_1R_EventScript_MagmaStealsMeteoriteScene`)
4. Backtrack to Route 112 Cable Car (now unblocked!) → ride to **Mt. Chimney** → defeat Magma Grunts, Admin Tabitha, and **Magma Leader Maxie** → recover **Meteorite**
5. Descend **Jagged Pass** (96 one-way ledges!) → arrive in **Lavaridge Town**
6. Enter **Lavaridge Gym** (1F ↔ B1F hot-spring sand warp pit puzzle!) → defeat Gym 4 Leader **Flannery** (`FLAG_BADGE04_GET`, unlocks HM04 Strength) → exit Gym → Rival gives **Go-Goggles**

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `Route111` | 40×140 | `outdoor_route` | - | 17 | down->MAUVILLE_CITY, left->ROUTE113, left->ROUTE112 |
| `Route112` | 40×60 | `outdoor_route` | - | 6 | up->ROUTE113, left->LAVARIDGE_TOWN, right->ROUTE111 |
| `Route112_CableCarStation` | 13×12 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `FieryPath` | 35×38 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `Route113` | 100×20 | `outdoor_route` | - | 11 | down->ROUTE112, left->FALLARBOR_TOWN, right->ROUTE111 |
| `FallarborTown` | 20×20 | `outdoor_town` | - | 0 | left->ROUTE114, right->ROUTE113 |
| `FallarborTown_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `FallarborTown_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `Route114` | 40×80 | `outdoor_route` | - | 13 | left->ROUTE115, right->FALLARBOR_TOWN |
| `MeteorFalls_1F_1R` | 30×42 | `indoor_room_or_dungeon` | tall_sliced | 0 | indoor |
| `MtChimney` | 40×47 | `indoor_trainer_arena` | tall_sliced | 8 | indoor |
| `MtChimney_CableCarStation` | 13×12 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `JaggedPass` | 30×46 | `indoor_trainer_arena` | tall_sliced | 5 | indoor |
| `LavaridgeTown` | 20×20 | `outdoor_town` | override | 0 | right->ROUTE112 |
| `LavaridgeTown_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `LavaridgeTown_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `LavaridgeTown_Gym_1F` | 17×19 | `gym_arena` | override | 4 | indoor |
| `LavaridgeTown_Gym_B1F` | 17×19 | `indoor_trainer_arena` | override | 4 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Lavaridge Gym (1F & B1F): stepping into specific sand-pit warps launches the player between B1F and 1F (with `TRAINER_TYPE_BURIED` trainers hidden in sand!). Both maps are in `ascii_map_loader.MAP_OVERRIDES`.
- **HMs & Key Items**: HM04 Strength (Rusturf Tunnel via Rock Smash), Meteorite, Heat Badge (unlocks HM04 Strength), TM50 Overheat, Go-Goggles (Rival post-Flannery)
- **Terrain Hazards (metatiles)**: `deep_sand_ash` (988 tiles), `water_surf` (643 tiles), `tall_grass` (452 tiles), `ledge_oneway` (347 tiles), `waterfall` (70 tiles), `pc_or_counter` (22 tiles), `acro_bike_rail` (14 tiles), `hot_springs` (13 tiles), `muddy_slope_mach` (4 tiles), `indoor_warp_pad` (3 tiles)

### 3A. Static HM / Field Obstacles (25)

- `Route111` (22,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route111` (23,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route111` (18,101): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `Route111` (19,100): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `Route111` (18,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route111` (19,5): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route111` (22,21): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route112` (27,6): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route112` (28,6): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route112` (29,6): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route112` (30,6): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `FieryPath` (10,15): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `FieryPath` (17,15): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `FieryPath` (8,11): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `FieryPath` (3,12): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `FieryPath` (6,23): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `FieryPath` (5,24): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `Route114` (31,43): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route114` (31,44): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route114` (31,45): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route114` (12,43): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `Route114` (29,53): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `Route114` (30,54): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `Route114` (22,69): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `Route114` (11,64): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (43)

- `Route111` (13,114) `OBJ_EVENT_GFX_MAN_1` `choke=True` `flag=FLAG_HIDE_ROUTE_111_VICTOR_WINSTRATE` `script=Route111_EventScript_Victor`
- `Route111` (13,113) `OBJ_EVENT_GFX_POKEFAN_F` `choke=True` `flag=FLAG_HIDE_ROUTE_111_VICTORIA_WINSTRATE` `script=0x0`
- `Route111` (13,113) `OBJ_EVENT_GFX_LASS` `choke=True` `flag=FLAG_HIDE_ROUTE_111_VIVI_WINSTRATE` `script=0x0`
- `Route111` (13,113) `OBJ_EVENT_GFX_EXPERT_F` `choke=True` `flag=FLAG_HIDE_ROUTE_111_VICKY_WINSTRATE` `script=0x0`
- `Route111` (14,86) `OBJ_EVENT_GFX_CAMERAMAN` `choke=True` `flag=FLAG_HIDE_ROUTE_111_GABBY_AND_TY_1` `script=GabbyAndTy_EventScript_TyBattle1`
- `Route111` (13,86) `OBJ_EVENT_GFX_REPORTER_F` `choke=False` `flag=FLAG_HIDE_ROUTE_111_GABBY_AND_TY_1` `script=GabbyAndTy_EventScript_GabbyBattle1`
- `Route111` (13,86) `OBJ_EVENT_GFX_REPORTER_F` `choke=False` `flag=FLAG_HIDE_ROUTE_111_GABBY_AND_TY_2` `script=GabbyAndTy_EventScript_GabbyBattle4`
- `Route111` (14,86) `OBJ_EVENT_GFX_CAMERAMAN` `choke=True` `flag=FLAG_HIDE_ROUTE_111_GABBY_AND_TY_2` `script=GabbyAndTy_EventScript_TyBattle4`
- `Route111` (13,86) `OBJ_EVENT_GFX_REPORTER_F` `choke=False` `flag=FLAG_HIDE_ROUTE_111_GABBY_AND_TY_3` `script=GabbyAndTy_EventScript_GabbyBattle6`
- `Route111` (14,86) `OBJ_EVENT_GFX_CAMERAMAN` `choke=True` `flag=FLAG_HIDE_ROUTE_111_GABBY_AND_TY_3` `script=GabbyAndTy_EventScript_TyBattle6`
- `Route111` (13,20) `OBJ_EVENT_GFX_BOY_1` `choke=False` `flag=FLAG_HIDE_ROUTE_111_SECRET_POWER_MAN` `script=Route111_EventScript_SecretPowerMan`
- `Route111` (19,101) `OBJ_EVENT_GFX_FAT_MAN` `choke=False` `flag=FLAG_HIDE_ROUTE_111_ROCK_SMASH_TIP_GUY` `script=Route111_EventScript_RockSmashTipFatMan`
- `Route112` (26,30) `OBJ_EVENT_GFX_MAGMA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_ROUTE_112_TEAM_MAGMA` `script=Route112_EventScript_MagmaGrunts`
- `Route112` (27,30) `OBJ_EVENT_GFX_MAGMA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_ROUTE_112_TEAM_MAGMA` `script=Route112_EventScript_MagmaGrunts`
- `Route112_CableCarStation` (6,6) `OBJ_EVENT_GFX_BEAUTY` `choke=True` `flag=0` `script=Route112_CableCarStation_EventScript_Attendant`
- `Route112_CableCarStation` (6,3) `OBJ_EVENT_GFX_CABLE_CAR` `choke=True` `flag=0` `script=0x0`
- `FallarborTown` (8,12) `OBJ_EVENT_GFX_AZURILL` `choke=False` `flag=FLAG_HIDE_FALLARBOR_AZURILL` `script=FallarborTown_EventScript_Azurill`
- `FallarborTown_PokemonCenter_1F` (10,2) `OBJ_EVENT_GFX_WOMAN_2` `choke=True` `flag=FLAG_HIDE_FALLARBOR_POKEMON_CENTER_LANETTE` `script=FallarborTown_PokemonCenter_1F_EventScript_Lanette`
- `FallarborTown_Mart` (1,3) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=FallarborTown_Mart_EventScript_Clerk`
- `Route114` (19,12) `OBJ_EVENT_GFX_POOCHYENA` `choke=True` `flag=0` `script=Route114_EventScript_Poochyena`
- ... (+23 more)

### 3C. Dynamic Wandering People Crossing Narrow Corridors (2)

- `Route111` (20,114) range=[1, 1] `OBJ_EVENT_GFX_MAN_4` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `Route112` (8,50) range=[0, 3] `OBJ_EVENT_GFX_HIKER` `MOVEMENT_TYPE_WALK_DOWN_AND_UP` -> **Short-TTL dynamic obstacle, NEVER permanent!**

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 1)

- `MeteorFalls_1F_1R` (14,18) **`forced_battle_or_ambush`**: `MeteorFalls_1F_1R_EventScript_MagmaStealsMeteoriteScene` (`VAR_METEOR_FALLS_STATE == 0`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route111` (Lv 5–35): BALTOY, CACNEA, SANDSHREW, TRAPINCH
- `Route112` (Lv 14–16): MARILL, NUMEL
- `FieryPath` (Lv 14–16): GRIMER, KOFFING, MACHOP, NUMEL, SLUGMA, TORKOAL
- `Route113` (Lv 14–16): SKARMORY, SLUGMA, SPINDA
- `Route114` (Lv 5–35): LOMBRE, LOTAD, NUZLEAF, SEVIPER, SWABLU
- `MeteorFalls_1F_1R` (Lv 5–35): SOLROCK, ZUBAT
- `JaggedPass` (Lv 20–22): MACHOP, NUMEL, SPOINK

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`LEADER FLANNERY`** (ID `268` | Healing Items: `HYPER POTION, HYPER POTION`):
  - Lv 24 **NUMEL** (Fire/Ground): `OVERHEAT, TAKE DOWN, MAGNITUDE, SUNNY DAY`
  - Lv 24 **SLUGMA** (Fire): `OVERHEAT, SMOG, LIGHT SCREEN, SUNNY DAY`
  - Lv 26 **CAMERUPT** (Fire/Ground): `OVERHEAT, TACKLE, SUNNY DAY, ATTRACT`
  - Lv 29 **TORKOAL** (Fire @WHITE HERB): `OVERHEAT, SUNNY DAY, BODY SLAM, ATTRACT`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `FallarborTown_Mart`** (`FallarborTown_Mart_Pokemart`): GREAT_BALL(600₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), ESCAPE_ROPE(550₽), SUPER_REPEL(500₽), X_SPECIAL(350₽), X_SPEED(350₽), X_ATTACK(500₽), X_DEFEND(550₽), DIRE_HIT(650₽), GUARD_SPEC(700₽)
- **Mart `LavaridgeTown_Mart`** (`LavaridgeTown_Mart_Pokemart`): GREAT_BALL(600₽), SUPER_POTION(700₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), AWAKENING(250₽), BURN_HEAL(250₽), REVIVE(1500₽), SUPER_REPEL(500₽), X_SPEED(350₽)
- **Floor Pickups (19)**: `Route111`(33,104 ItemTMSandstorm), `Route111`(12,54 ItemStardust), `Route111`(3,114 ItemHPUp), `Route111`(19,118 ItemElixir), `Route111`(20,53 0x0), `Route112`(14,43 ItemNugget), `FieryPath`(8,3 ItemTMToxic), `FieryPath`(7,32 ItemFireStone), `Route113`(53,7 ItemMaxEther), `Route113`(79,5 ItemSuperRepel), `Route113`(15,15 ItemHyperPotion), `Route114`(7,6 ItemRareCandy)
- **Hidden Items (12)**: `Route111`(STARDUST), `Route111`(PROTEIN), `Route111`(RARE_CANDY), `Route113`(ETHER), `Route113`(TM_DOUBLE_TEAM), `Route113`(NUGGET), `FallarborTown`(NUGGET), `Route114`(CARBOS), `Route114`(REVIVE), `JaggedPass`(FULL_HEAL), `JaggedPass`(GREAT_BALL), `LavaridgeTown`(ICE_HEAL)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `hm_field_prompt`, `gym_puzzle_bike_terrain`, `battle_trainer_root`, `battle_bag_heal`, `shop_modal_4depth`
- **Failure Traps to Prevent**:
  - Route 111 Desert pushes player back (`Go-Goggles` required) until AFTER Flannery — must route west via Route 112 -> Fiery Path!
  - Cable Car blocked by Magma Grunts until Meteor Falls cutscene triggers (`VAR_METEOR_FALLS_STATE`).
  - Jagged Pass has 96 one-way ledges (`JUMP_SOUTH`) + buried/narrow trainers -> one-way descent to Lavaridge.
  - Flannery's Torkoal (Lv 29, White Herb + `OVERHEAT` + `ATTRACT` + `BODY SLAM` + 2× Hyper Potion) hits like a truck; heal/switch around Overheat drops.
