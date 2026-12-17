# Pokémon Emerald — Complete Obstacles, NPCs, Roadblocks & Terrain Exceptions (All 518 Maps)

> Auto-extracted directly from all 518 `map.json`, `scripts.inc`, `map.bin`, and tileset `metatile_attributes.bin` files.

> **Zero-Hardcoding Design Rule**: Every exception cataloged here MUST be solved at runtime by a **generic physical/structural mechanism** or **distilled neural policy** — NEVER by map-name `if` checks.

## 1. Global Census (518 Hoenn Maps)

| Category | Exact Count | Runtime Generic Solution |
| --- | ---: | --- |
| Total Maps Scanned | 518 | Dynamic graph built live from `/mcp/get_map_data` + `/state` |
| Warps / Border Connections | 1299 / 148 | Bidirectional edge discovery + distinct doorway visit counts |
| Stationary NPCs (total / corridor chokepoint) | 1051 / 230 | Solid tile in A* `obj_set`; if `flag`-gated roadblock, re-check after `progress_epoch` |
| Wandering / Patrol NPCs (total / corridor chokepoint) | 251 / 73 | Soft repulsion + **short-TTL dynamic obstacle** (NEVER permanent!) + 1-step sidestep/wait |
| Trainers (total) | 552 | Solid tile + sightline repulsion when avoiding, direct interact when clearing arena |
| Floor Pickup Item Balls / Hidden Items | 227 / 112 | Solid until collected; interactable pickup when reachable & non-HM-gated |
| `coord_events` (total / pushback roadblock / ambush) | 375 / 40 / 6 | Detect `escorted_back` (same-map displacement ≥ 3 during dialog) & cumulative `goal_attempt_steps` |
| Tall Sliced Indoor Maps (`height >= 40`) | 14 | Generic `subgrid_origin` rebasing when `/state` player coords fall outside server subgrid |
| Dark Caves (`requires_flash=true`) | 7 | Use HM05 Flash when learned; otherwise navigate by Porymap/BFS graph without vision reliance |
| Harness `MAP_OVERRIDES` | 12 | Handle coordinate offsets & ASCII overrides generically via `subgrid_origin` |

## 2. Static HM & Field Obstacles (MUST Block A*, MUST NOT Be NPC-Interact Targets Unless HM Ready)

| Obstacle Class | Total Across 518 Maps | Unlock Requirement | Current Bug Caught in `world_nav.rs` |
| --- | ---: | --- | --- |
| `STATIC_BERRY_TREE` | 88 | See HM/Key-Item table | `real_objects()` filtered it out -> **missing from A* `obj_set`!** Must stay in `solid_obstacle_set`! |
| `HM04_STRENGTH` | 59 | See HM/Key-Item table | Left inside `real_objects()` -> agent tried talking to boulders as NPCs! Separate `solid_obstacles` vs `interactable_objects`. |
| `HM06_ROCK_SMASH` | 44 | See HM/Key-Item table | Left inside `real_objects()` -> Rusturf Tunnel infinite boulder loop! Separate `solid_obstacles` vs `interactable_objects`. |
| `HM01_CUT` | 33 | See HM/Key-Item table | `real_objects()` filtered it out -> **missing from A* `obj_set`!** Must stay in `solid_obstacle_set`! |
| `DEVON_SCOPE_INVISIBLE` | 13 | See HM/Key-Item table | Invisible Kecleon on Route 119/120/Fortree -> blocks path until Devon Scope used (`A` prompt). |
| `WAILMER_PAIL_STATIC` | 1 | See HM/Key-Item table | Optional Battle Frontier Sudowoodo. |

## 3. People (NPC) Obstacles — 3 Distinct Physical Failure Modes

### 3A. Stationary Story-Gated Human Roadblocks (`flag != 0`, Corridor Chokepoints: 49 found)

Examples (showing map, coords, graphics, hide-flag — agent clears them automatically when `progress_epoch` advances):

- `BattleFrontier_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `DewfordTown` (12,9) `OBJ_EVENT_GFX_EXPERT_M` `flag=FLAG_HIDE_MR_BRINEY_DEWFORD_TOWN` `script=DewfordTown_EventScript_Briney`
- `DewfordTown_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `EverGrandeCity_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `EverGrandeCity_PokemonLeague_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `FallarborTown_BattleTentLobby` (0,7) `OBJ_EVENT_GFX_SCOTT` `flag=FLAG_HIDE_FALLARBOR_TOWN_BATTLE_TENT_SCOTT` `script=FallarborTown_BattleTentLobby_EventScript_Scott`
- `FallarborTown_PokemonCenter_1F` (10,2) `OBJ_EVENT_GFX_WOMAN_2` `flag=FLAG_HIDE_FALLARBOR_POKEMON_CENTER_LANETTE` `script=FallarborTown_PokemonCenter_1F_EventScript_Lanette`
- `FallarborTown_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `FortreeCity_House4` (2,3) `OBJ_EVENT_GFX_WINGULL` `flag=FLAG_HIDE_FORTREE_CITY_HOUSE_4_WINGULL` `script=FortreeCity_House4_EventScript_Wingull`
- `FortreeCity_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `LavaridgeTown_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `LilycoveCity` (73,15) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `flag=FLAG_HIDE_LILYCOVE_CITY_AQUA_GRUNTS` `script=LilycoveCity_EventScript_WailmerTrainerGrunt`
- `LilycoveCity_Harbor` (8,10) `OBJ_EVENT_GFX_BEAUTY` `flag=FLAG_HIDE_LILYCOVE_HARBOR_FERRY_ATTENDANT` `script=LilycoveCity_Harbor_EventScript_FerryAttendant`
- `LilycoveCity_Harbor` (8,10) `OBJ_EVENT_GFX_SAILOR` `flag=FLAG_HIDE_LILYCOVE_HARBOR_FERRY_SAILOR` `script=0x0`
- `LilycoveCity_Harbor` (8,10) `OBJ_EVENT_GFX_EXPERT_M` `flag=FLAG_HIDE_LILYCOVE_HARBOR_EVENT_TICKET_TAKER` `script=0x0`
- `LilycoveCity_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `MauvilleCity_Gym` (5,2) `OBJ_EVENT_GFX_WATTSON` `flag=FLAG_HIDE_MAUVILLE_GYM_WATTSON` `script=MauvilleCity_Gym_EventScript_Wattson`
- `MauvilleCity_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `MossdeepCity` (61,29) `OBJ_EVENT_GFX_SCOTT` `flag=FLAG_HIDE_MOSSDEEP_CITY_SCOTT` `script=MossdeepCity_EventScript_Scott`
- `MossdeepCity_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `OldaleTown_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `PacifidlogTown_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `PetalburgCity_PokemonCenter_2F` (1,2) `OBJ_EVENT_GFX_MYSTERY_GIFT_MAN` `flag=FLAG_HIDE_POKEMON_CENTER_2F_MYSTERY_GIFT_MAN` `script=CableClub_EventScript_MysteryGiftMan`
- `Route104` (12,51) `OBJ_EVENT_GFX_EXPERT_M` `flag=FLAG_HIDE_ROUTE_104_MR_BRINEY` `script=0x0`
- `Route110_TrickHouseEntrance` (6,2) `OBJ_EVENT_GFX_MAN_1` `flag=FLAG_HIDE_TRICK_HOUSE_ENTRANCE_MAN` `script=Route110_TrickHouseEntrance_EventScript_TrickMaster`
- `Route111` (13,114) `OBJ_EVENT_GFX_MAN_1` `flag=FLAG_HIDE_ROUTE_111_VICTOR_WINSTRATE` `script=Route111_EventScript_Victor`
- `Route111` (13,113) `OBJ_EVENT_GFX_POKEFAN_F` `flag=FLAG_HIDE_ROUTE_111_VICTORIA_WINSTRATE` `script=0x0`
- `Route111` (13,113) `OBJ_EVENT_GFX_LASS` `flag=FLAG_HIDE_ROUTE_111_VIVI_WINSTRATE` `script=0x0`
- `Route111` (13,113) `OBJ_EVENT_GFX_EXPERT_F` `flag=FLAG_HIDE_ROUTE_111_VICKY_WINSTRATE` `script=0x0`
- `Route111` (14,86) `OBJ_EVENT_GFX_CAMERAMAN` `flag=FLAG_HIDE_ROUTE_111_GABBY_AND_TY_1` `script=GabbyAndTy_EventScript_TyBattle1`

### 3B. Permanent Stationary Corridor NPCs (`flag == 0`, Corridor Chokepoints: 181 found)

Always solid in A* `obj_set`; if standing next to counter (Nurse/Mart), interact across counter.

- `BattleFrontier_BattleArenaLobby` (14,12) `OBJ_EVENT_GFX_CAMPER` `mtype=MOVEMENT_TYPE_FACE_LEFT` `script=BattleFrontier_BattleArenaLobby_EventScript_Camper`
- `BattleFrontier_BattleDomeLobby` (5,10) `OBJ_EVENT_GFX_TEALA` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattleDomeLobby_EventScript_SinglesAttendant`
- `BattleFrontier_BattleDomeLobby` (17,10) `OBJ_EVENT_GFX_TEALA` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattleDomeLobby_EventScript_DoublesAttendant`
- `BattleFrontier_BattleFactoryLobby` (4,7) `OBJ_EVENT_GFX_SCIENTIST_1` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattleFactoryLobby_EventScript_SinglesAttendant`
- `BattleFrontier_BattleFactoryLobby` (14,11) `OBJ_EVENT_GFX_CAMPER` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattleFactoryLobby_EventScript_Camper`
- `BattleFrontier_BattleFactoryLobby` (14,7) `OBJ_EVENT_GFX_SCIENTIST_1` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattleFactoryLobby_EventScript_DoublesAttendant`
- `BattleFrontier_BattlePalaceBattleRoom` (1,4) `OBJ_EVENT_GFX_EXPERT_M` `mtype=MOVEMENT_TYPE_FACE_RIGHT` `script=0x0`
- `BattleFrontier_BattlePalaceBattleRoom` (13,1) `OBJ_EVENT_GFX_DUSCLOPS` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=0x0`
- `BattleFrontier_BattlePalaceBattleRoom` (13,1) `OBJ_EVENT_GFX_AZURILL` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=0x0`
- `BattleFrontier_BattlePalaceLobby` (5,6) `OBJ_EVENT_GFX_EXPERT_M` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattlePalaceLobby_EventScript_SinglesAttendant`
- `BattleFrontier_BattlePalaceLobby` (24,5) `OBJ_EVENT_GFX_MANIAC` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattlePalaceLobby_EventScript_Maniac`
- `BattleFrontier_BattlePalaceLobby` (19,6) `OBJ_EVENT_GFX_EXPERT_M` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattlePalaceLobby_EventScript_DoublesAttendant`
- `BattleFrontier_BattlePikeLobby` (5,5) `OBJ_EVENT_GFX_LINK_RECEPTIONIST` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattlePikeLobby_EventScript_Attendant`
- `BattleFrontier_BattlePikeLobby` (10,9) `OBJ_EVENT_GFX_HIKER` `mtype=MOVEMENT_TYPE_FACE_UP` `script=BattleFrontier_BattlePikeLobby_EventScript_Hiker`
- `BattleFrontier_BattlePikeThreePathRoom` (4,10) `OBJ_EVENT_GFX_LINK_RECEPTIONIST` `mtype=MOVEMENT_TYPE_FACE_RIGHT` `script=BattleFrontier_BattlePikeThreePathRoom_EventScript_Attendant`
- `BattleFrontier_BattlePyramidFloor` (0,0) `OBJ_EVENT_GFX_NINJA_BOY` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=0x0`
- `BattleFrontier_BattlePyramidFloor` (7,0) `OBJ_EVENT_GFX_RIVAL_BRENDAN_NORMAL` `mtype=MOVEMENT_TYPE_LOOK_AROUND` `script=0x0`
- `BattleFrontier_BattlePyramidLobby` (7,12) `OBJ_EVENT_GFX_HIKER` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattlePyramidLobby_EventScript_Attendant`
- `BattleFrontier_BattlePyramidLobby` (14,13) `OBJ_EVENT_GFX_HEX_MANIAC` `mtype=MOVEMENT_TYPE_FACE_LEFT` `script=BattleFrontier_BattlePyramidLobby_EventScript_HintGiver`
- `BattleFrontier_BattleTowerLobby` (6,5) `OBJ_EVENT_GFX_TEALA` `mtype=MOVEMENT_TYPE_FACE_DOWN` `script=BattleFrontier_BattleTowerLobby_EventScript_SinglesAttendant`

### 3C. Dynamic Wandering / Patrol People Blocking Narrow Corridors (73 found)

**CRITICAL BUG FOUND**: Previously, `WANDER`/`WALK` NPCs were omitted from `obj_set` and only given soft repulsion for `d2 > 0`. When a wandering NPC stepped onto the sole tile directly in front (`d2 == 0`), A* walked into them and permanently added that corridor tile to `virtual_obstacles`, sealing the corridor forever!

**Generic Physical Fix**:

1. Never add a tile to permanent `virtual_obstacles` if a `WANDER`/`WALK` NPC's patrol bounding box `[x-rx..x+rx, y-ry..y+ry]` covers that tile!

2. Instead, add it to `temp_dynamic_obstacles` with a **short TTL (e.g. 6 steps)** + neural `field_detour_obstacle` action (sidestep perpendicular or wait 1 beat for NPC to move off the tile).

3. If `/mcp/get_map_data` / live RAM reports updated NPC coordinates, treat their *current* tile as `temp_dynamic_obstacles` directly.

Notable narrow-corridor wandering NPCs:

- `AbandonedShip_Corridors_1F` (17,7) range=[1, 1] `OBJ_EVENT_GFX_YOUNGSTER` `MOVEMENT_TYPE_WANDER_AROUND`
- `AbandonedShip_Corridors_B1F` (2,8) range=[1, 1] `OBJ_EVENT_GFX_TUBER_M` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_BattleDomeLobby` (1,11) range=[1, 1] `OBJ_EVENT_GFX_MAN_3` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_BattleDomeLobby` (18,14) range=[1, 1] `OBJ_EVENT_GFX_FAT_MAN` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_BattlePikeLobby` (8,9) range=[1, 1] `OBJ_EVENT_GFX_BEAUTY` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_ExchangeServiceCorner` (1,9) range=[1, 1] `OBJ_EVENT_GFX_MAN_5` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_ExchangeServiceCorner` (12,10) range=[1, 1] `OBJ_EVENT_GFX_GIRL_1` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_Lounge1` (7,6) range=[1, 2] `OBJ_EVENT_GFX_BOY_3` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_Lounge3` (0,6) range=[0, 3] `OBJ_EVENT_GFX_MAN_3` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_Lounge5` (6,5) range=[1, 1] `OBJ_EVENT_GFX_BLACK_BELT` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_Lounge7` (0,7) range=[1, 1] `OBJ_EVENT_GFX_SAILOR` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_OutsideEast` (20,17) range=[3, 1] `OBJ_EVENT_GFX_NINJA_BOY` `MOVEMENT_TYPE_WALK_LEFT_AND_RIGHT`
- `BattleFrontier_OutsideEast` (54,16) range=[2, 1] `OBJ_EVENT_GFX_HEX_MANIAC` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_OutsideEast` (34,41) range=[3, 1] `OBJ_EVENT_GFX_RUNNING_TRIATHLETE_M` `MOVEMENT_TYPE_WALK_RIGHT_AND_LEFT`
- `BattleFrontier_OutsideEast` (59,35) range=[1, 6] `OBJ_EVENT_GFX_CYCLING_TRIATHLETE_F` `MOVEMENT_TYPE_WALK_DOWN_AND_UP`
- `BattleFrontier_OutsideEast` (51,53) range=[1, 1] `OBJ_EVENT_GFX_GIRL_3` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_OutsideEast` (62,18) range=[2, 6] `OBJ_EVENT_GFX_PSYCHIC_M` `MOVEMENT_TYPE_WALK_SEQUENCE_DOWN_RIGHT_UP_LEFT`
- `BattleFrontier_OutsideWest` (38,27) range=[1, 1] `OBJ_EVENT_GFX_GIRL_1` `MOVEMENT_TYPE_WANDER_AROUND`
- `BattleFrontier_OutsideWest` (45,18) range=[1, 3] `OBJ_EVENT_GFX_WOMAN_3` `MOVEMENT_TYPE_WANDER_UP_AND_DOWN`
- `BattleFrontier_OutsideWest` (38,22) range=[0, 3] `OBJ_EVENT_GFX_FAT_MAN` `MOVEMENT_TYPE_WANDER_UP_AND_DOWN`
- `BattleFrontier_RankingHall` (4,10) range=[1, 1] `OBJ_EVENT_GFX_NINJA_BOY` `MOVEMENT_TYPE_WANDER_AROUND`
- `FallarborTown_BattleTentLobby` (1,5) range=[1, 1] `OBJ_EVENT_GFX_HIKER` `MOVEMENT_TYPE_WANDER_LEFT_AND_RIGHT`
- `FallarborTown_BattleTentLobby` (12,6) range=[1, 1] `OBJ_EVENT_GFX_LITTLE_BOY` `MOVEMENT_TYPE_WANDER_UP_AND_DOWN`
- `FarawayIsland_Interior` (13,17) range=[15, 15] `OBJ_EVENT_GFX_MEW` `MOVEMENT_TYPE_COPY_PLAYER_OPPOSITE_IN_GRASS`
- `FortreeCity` (32,16) range=[1, 1] `OBJ_EVENT_GFX_GIRL_1` `MOVEMENT_TYPE_WANDER_AROUND`

## 4. Scripted Roadblocks, Escort Pushbacks & Forced Ambushes (`coord_events`)

- **Escort / Pushback Roadblocks**: 18 maps (40 triggers)

  - `LilycoveCity_CoveLilyMotel_1F`: (10,2) -> `LilycoveCity_CoveLilyMotel_1F_EventScript_BlockingTV` (`var=VAR_TEMP_1==0`)
  - `LittlerootTown`: (11,1) -> `LittlerootTown_EventScript_GoSaveBirchTrigger` (`var=VAR_LITTLEROOT_TOWN_STATE==1`)
  - `MarineCave_End`: (9,26) -> `MarineCave_End_EventScript_Kyogre` (`var=VAR_TEMP_1==1`)
  - `NewMauville_Entrance`: (4,2) -> `NewMauville_Entrance_EventScript_Door` (`var=VAR_NEW_MAUVILLE_STATE==0`)
  - `OldaleTown`: (0,10), (8,19), (9,19), (10,19) -> `OldaleTown_EventScript_BlockedPath` (`var=VAR_OLDALE_TOWN_STATE==0`)
  - `Route101`: (10,19), (11,19), (10,18), (11,18), (6,16), (6,15) -> `Route101_EventScript_StartBirchRescue` (`var=VAR_ROUTE101_STATE==1`)
  - `Route104`: (17,51) -> `Route104_EventScript_RivalTrigger` (`var=VAR_ROUTE104_STATE==1`)
  - `Route110_TrickHouseEnd`: (2,2) -> `Route110_TrickHouseEnd_EventScript_TrickMasterExitTrigger` (`var=VAR_TEMP_2==0`)
  - `Route114_FossilManiacsTunnel`: (5,4), (6,4) -> `Route114_FossilManiacsTunnel_EventScript_ManiacMentionCaveIn` (`var=VAR_FOSSIL_MANIAC_STATE==1`)
  - `Route116`: (47,9) -> `Route116_EventScript_BrineyTrigger` (`var=VAR_ROUTE116_STATE==1`)
  - `Route118`: (43,11), (44,11), (45,11) -> `Route118_EventScript_StevenTrigger0` (`var=VAR_ROUTE118_STATE==0`)
  - `Route121_SafariZoneEntrance`: (8,4) -> `Route121_SafariZoneEntrance_EventScript_EntranceCounterTrigger` (`var=VAR_TEMP_1==0`)
  - `RustboroCity`: (12,53), (13,53), (14,53), (15,53), (16,53), (17,53) -> `RustboroCity_EventScript_RivalTrigger0` (`var=VAR_RUSTBORO_CITY_STATE==7`)
  - `SkyPillar_Top`: (14,9) -> `SkyPillar_Top_EventScript_AwakenRayquaza` (`var=VAR_SKY_PILLAR_RAYQUAZA_CRY_DONE==0`)
  - `SlateportCity`: (10,13) -> `SlateportCity_EventScript_ScottBattleTentScene` (`var=VAR_SLATEPORT_OUTSIDE_MUSEUM_STATE==2`)
  - `SlateportCity_Harbor`: (8,14) -> `SlateportCity_Harbor_EventScript_AquaEscapeTrigger3` (`var=VAR_SLATEPORT_HARBOR_STATE==1`)
  - `SlateportCity_OceanicMuseum_1F`: (9,7), (10,7) -> `SlateportCity_OceanicMuseum_1F_EventScript_PayEntranceFeeLeft` (`var=VAR_SLATEPORT_MUSEUM_1F_STATE==0`)
  - `TerraCave_End`: (17,26) -> `TerraCave_End_EventScript_Groudon` (`var=VAR_TEMP_1==1`)
- **Forced Battle / Rival / Grunt Ambushes**: 4 maps (6 triggers)

  - `MeteorFalls_1F_1R`: (14,18) -> `MeteorFalls_1F_1R_EventScript_MagmaStealsMeteoriteScene` (`var=VAR_METEOR_FALLS_STATE==0`)
  - `PetalburgWoods`: (26,23), (27,23) -> `PetalburgWoods_EventScript_DevonResearcherLeft` (`var=VAR_PETALBURG_WOODS_STATE==0`)
  - `SeafloorCavern_Room9`: (17,42) -> `SeafloorCavern_Room9_EventScript_ArchieAwakenKyogre` (`var=VAR_SEAFLOOR_CAVERN_STATE==0`)
  - `VictoryRoad_1F`: (2,23), (3,23) -> `VictoryRoad_1F_EventScript_WallyBattleTrigger1` (`var=VAR_VICTORY_ROAD_1F_STATE==0`)

**Generic Physical Detection**:

- Track `(map_key, x, y)` before dialog/cutscene starts. If dialog ends on the SAME map with `manhattan_dist >= 3`, mark `escorted_back = true` and temporarily block the attempted edge/direction until `progress_epoch` advances!

- If a forced battle triggers on a `coord_event`, do NOT mark the edge blocked — battle completion clears the `var` automatically!

## 5. Terrain & Traversal Mechanics Across All 518 Maps (from `map.bin` + `metatile_attributes.bin`)

| Terrain / Hazard | Maps Containing It | Top Examples (tile count) | Generic Requirement |
| --- | ---: | --- | --- |
| `tall_grass` | 31 | `Route119`(898), `Route120`(590), `PetalburgWoods`(325), `Route113`(270), `FarawayIsland_Interior`(228) | Physical metatile behavior rule |
| `water_surf` | 85 | `Route124`(4398), `Route128`(3253), `Route127`(3118), `Route126`(3024), `Route129`(2668) | Physical metatile behavior rule |
| `deep_dive` | 28 | `Route126`(1349), `Route127`(1036), `Underwater_Route126`(635), `Route128`(491), `Underwater_Route124`(406) | Physical metatile behavior rule |
| `waterfall` | 7 | `EverGrandeCity`(96), `BattleFrontier_OutsideEast`(60), `MeteorFalls_1F_1R`(58), `Route119`(24), `VictoryRoad_B2F`(18) | Physical metatile behavior rule |
| `ocean_current` | 5 | `Route133`(1552), `Route132`(1345), `Route134`(1262), `SeafloorCavern_Room7`(117), `SeafloorCavern_Room6`(108) | Physical metatile behavior rule |
| `ledge_oneway` | 42 | `Route118`(99), `JaggedPass`(96), `Route123`(81), `Route113`(72), `Route115`(64) | Physical metatile behavior rule |
| `ice_slide` | 3 | `EverGrandeCity_HallOfFame`(190), `ShoalCave_LowTideIceRoom`(150), `SootopolisCity_Gym_1F`(64) | Physical metatile behavior rule |
| `cracked_floor_mach` | 6 | `SkyPillar_Top`(122), `GraniteCave_B1F`(62), `SkyPillar_2F`(38), `SkyPillar_4F`(34), `MirageTower_2F`(11) | Physical metatile behavior rule |
| `muddy_slope_mach` | 5 | `Route111`(4), `GraniteCave_B1F`(2), `Route115`(2), `Route119`(2), `SafariZone_Southwest`(2) | Physical metatile behavior rule |
| `acro_bike_rail` | 4 | `Route119`(55), `JaggedPass`(14), `SafariZone_South`(13), `SafariZone_North`(3) | Physical metatile behavior rule |
| `deep_sand_ash` | 44 | `Route111`(690), `Route109`(565), `Route113`(270), `DewfordTown`(197), `Route104`(185) | Physical metatile behavior rule |
| `hot_springs` | 1 | `LavaridgeTown`(13) | Physical metatile behavior rule |
| `indoor_warp_pad` | 81 | `GraniteCave_B1F`(7), `VictoryRoad_B1F`(7), `GraniteCave_B2F`(5), `MeteorFalls_B1F_1R`(4), `VictoryRoad_B2F`(4) | Physical metatile behavior rule |
| `fortree_gate` | 1 | `FortreeCity`(27) | Physical metatile behavior rule |
| `mauville_switch` | 0 |  | Physical metatile behavior rule |
| `pc_or_counter` | 116 | `NewMauville_Inside`(803), `AbandonedShip_HiddenFloorRooms`(371), `SSTidalRooms`(309), `SSTidalLowerDeck`(186), `AbandonedShip_Rooms_1F`(159) | Physical metatile behavior rule |

## 6. Tall Sliced Indoor Maps (`height >= 40`: 14) & Dark Caves (`requires_flash`: 7)

- **Tall Sliced Indoors**: `ArtisanCave_B1F`(46x54), `FarawayIsland_Entrance`(34x46), `JaggedPass`(30x46), `MeteorFalls_1F_1R`(30x42), `MtChimney`(40x47), `MtPyre_Exterior`(38x51), `NavelRock_Fork`(27x86), `NewMauville_Inside`(41x41), `PetalburgCity_Gym`(9x112), `PetalburgWoods`(48x44), `SeafloorCavern_Room9`(27x46), `SootopolisCity`(60x60), `Underwater_SealedChamber`(22x48), `VictoryRoad_1F`(46x45)
- **Dark Caves (`requires_flash=true`)**: `CaveOfOrigin_UnusedRubySapphireMap1`, `CaveOfOrigin_UnusedRubySapphireMap2`, `CaveOfOrigin_UnusedRubySapphireMap3`, `GraniteCave_B1F`, `GraniteCave_B2F`, `VictoryRoad_B1F`, `VictoryRoad_B2F`
- **Harness `MAP_OVERRIDES`**: `DewfordTown`, `FortreeCity`, `LavaridgeTown`, `LavaridgeTown_Gym_1F`, `LavaridgeTown_Gym_B1F`, `LittlerootTown_BrendansHouse_2F`, `MauvilleCity`, `MossdeepCity`, `PetalburgCity`, `PetalburgCity_Gym_Lobby`, `RustboroCity`, `SootopolisCity`

## 7. Trainer Sightline Types

- `TRAINER_TYPE_NORMAL`: 542 trainers
- `TRAINER_TYPE_BURIED`: 10 trainers

**Generic Handling**: `TRAINER_TYPE_SEE_ALL_DIRECTIONS` rotates in place (4-way cone); `TRAINER_TYPE_BURIED` springs from sand/ash tiles; paired adjacent trainers trigger **2v2 Double Battles** (`battle_target_2v2` -> `battle_2v2_foe_focus`).
