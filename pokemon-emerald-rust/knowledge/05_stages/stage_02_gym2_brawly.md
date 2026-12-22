# Stage 02 — Devon Goods, Rusturf Tunnel, Mr. Briney Ferry, Granite Cave & Gym 2 Brawly (KNUCKLE_BADGE)

- **Segment**: Mid-Game Expansion — Gym 2
- **Maps Covered**: 14 | **On-Map Trainers**: 21 | **HM/Static Obstacles**: 18 | **Corridor Wandering NPCs**: 0 | **Scripted Roadblocks/Ambushes**: 1

## 1. Sequential Clear Conditions

1. Exit Rustboro Gym → chase Aqua Grunt east onto Route 116 → enter Rusturf Tunnel → defeat Aqua Grunt → rescue Peeko & recover Devon Goods
2. Return Devon Goods to Researcher in Rustboro → visit Devon Corp 3F President → receive **Letter** (for Steven) & **PokéNav**
3. Return South through Petalburg Woods to Route 104 South → enter Mr. Briney's Cottage (`Route104_MrBrineysHouse`) → sail to **Dewford Town**
4. In Dewford Town: visit Fisherman for Old Rod, visit Dewford Hall (optional), enter **Granite Cave 1F** → receive **HM05 Flash** from Hiker
5. Enter **Dewford Gym** (darkness expands as you defeat trainers!) → defeat Gym 2 Leader **Brawly** (`FLAG_BADGE02_GET`, unlocks HM05 Flash)
6. Navigate Granite Cave 1F → B1F (dark cave, `requires_flash=true`) → B2F → Steven's Room → deliver **Letter** to Steven (receive TM47 Steel Wing)
7. Talk to Mr. Briney on Dewford beach → sail to **Slateport City (Route 109)**

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `RustboroCity_DevonCorp_1F` | 19×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `RustboroCity_DevonCorp_2F` | 19×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `RustboroCity_DevonCorp_3F` | 19×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `Route116` | 100×20 | `outdoor_route` | - | 10 | down->VERDANTURF_TOWN, left->RUSTBORO_CITY |
| `RusturfTunnel` | 36×24 | `indoor_room_or_dungeon` | - | 1 | indoor |
| `Route104_MrBrineysHouse` | 12×9 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `DewfordTown` | 20×20 | `outdoor_town` | override | 0 | up->ROUTE106, right->ROUTE107 |
| `DewfordTown_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `DewfordTown_Gym` | 18×28 | `gym_arena` | - | 6 | indoor |
| `Route106` | 80×20 | `outdoor_route` | - | 4 | up->ROUTE105, down->DEWFORD_TOWN |
| `GraniteCave_1F` | 42×15 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `GraniteCave_B1F` | 32×26 | `dark_cave` | dark | 0 | indoor |
| `GraniteCave_B2F` | 32×26 | `dark_cave` | dark | 0 | indoor |
| `GraniteCave_StevensRoom` | 15×14 | `indoor_room_or_dungeon` | - | 0 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Dewford Gym: visibility radius starts small and expands as gym trainers are defeated (Porymap walkability grid stays fully visible to A*!). Granite Cave B1F/B2F: `requires_flash=true` + cracked floor / muddy slope on upper optional floor (Mach Bike not needed for Steven's lower path!).
- **HMs & Key Items**: Devon Goods, Letter, PokéNav, HM05 Flash (Granite Cave 1F), Knuckle Badge (unlocks HM05 Flash), TM08 Bulk Up
- **Terrain Hazards (metatiles)**: `water_surf` (1081 tiles), `deep_sand_ash` (362 tiles), `tall_grass` (138 tiles), `ledge_oneway` (76 tiles), `cracked_floor_mach` (62 tiles), `indoor_warp_pad` (15 tiles), `pc_or_counter` (7 tiles), `muddy_slope_mach` (2 tiles)

### 3A. Static HM / Field Obstacles (18)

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
- `RusturfTunnel` (24,4): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `GraniteCave_B2F` (5,14): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `GraniteCave_B2F` (3,14): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `GraniteCave_B2F` (2,16): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `GraniteCave_B2F` (7,12): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `GraniteCave_B2F` (4,22): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `GraniteCave_B2F` (6,22): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `GraniteCave_B2F` (3,21): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (18)

- `RustboroCity_DevonCorp_2F` (6,5) `OBJ_EVENT_GFX_SCIENTIST_1` `choke=True` `flag=0` `script=RustboroCity_DevonCorp_2F_EventScript_TalkToPokemonScientist`
- `RustboroCity_DevonCorp_2F` (1,5) `OBJ_EVENT_GFX_SCIENTIST_1` `choke=True` `flag=0` `script=RustboroCity_DevonCorp_2F_EventScript_BallScientist`
- `RustboroCity_DevonCorp_2F` (14,8) `OBJ_EVENT_GFX_SCIENTIST_1` `choke=True` `flag=0` `script=RustboroCity_DevonCorp_2F_EventScript_FossilScientist`
- `RustboroCity_DevonCorp_3F` (3,5) `OBJ_EVENT_GFX_MAN_2` `choke=False` `flag=FLAG_HIDE_RUSTBORO_CITY_DEVON_CORP_3F_EMPLOYEE` `script=RustboroCity_DevonCorp_3F_EventScript_Employee`
- `Route116` (46,9) `OBJ_EVENT_GFX_EXPERT_M` `choke=False` `flag=FLAG_HIDE_ROUTE_116_MR_BRINEY` `script=Route116_EventScript_Briney`
- `Route116` (46,11) `OBJ_EVENT_GFX_MAN_2` `choke=False` `flag=FLAG_HIDE_ROUTE_116_DEVON_EMPLOYEE` `script=Route116_EventScript_DevonEmployee`
- `Route116` (38,9) `OBJ_EVENT_GFX_BLACK_BELT` `choke=False` `flag=FLAG_HIDE_ROUTE_116_WANDAS_BOYFRIEND` `script=Route116_EventScript_WandasBoyfriend`
- `Route116` (74,13) `OBJ_EVENT_GFX_MANIAC` `choke=False` `flag=FLAG_HIDE_ROUTE_116_DROPPED_GLASSES_MAN` `script=Route116_EventScript_GlassesMan`
- `RusturfTunnel` (23,5) `OBJ_EVENT_GFX_BLACK_BELT` `choke=False` `flag=FLAG_HIDE_RUSTURF_TUNNEL_WANDAS_BOYFRIEND` `script=RusturfTunnel_EventScript_WandasBoyfriend`
- `RusturfTunnel` (5,4) `OBJ_EVENT_GFX_EXPERT_M` `choke=False` `flag=FLAG_HIDE_RUSTURF_TUNNEL_BRINEY` `script=0x0`
- `RusturfTunnel` (14,5) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_RUSTURF_TUNNEL_AQUA_GRUNT` `script=RusturfTunnel_EventScript_Grunt`
- `RusturfTunnel` (14,4) `OBJ_EVENT_GFX_WINGULL` `choke=False` `flag=FLAG_HIDE_RUSTURF_TUNNEL_PEEKO` `script=RusturfTunnel_EventScript_Peeko`
- `RusturfTunnel` (25,4) `OBJ_EVENT_GFX_WOMAN_2` `choke=False` `flag=FLAG_HIDE_RUSTURF_TUNNEL_WANDA` `script=RusturfTunnel_EventScript_Wanda`
- `Route104_MrBrineysHouse` (6,3) `OBJ_EVENT_GFX_WINGULL` `choke=False` `flag=FLAG_HIDE_BRINEYS_HOUSE_PEEKO` `script=Route104_MrBrineysHouse_EventScript_Peeko`
- `DewfordTown` (12,9) `OBJ_EVENT_GFX_EXPERT_M` `choke=True` `flag=FLAG_HIDE_MR_BRINEY_DEWFORD_TOWN` `script=DewfordTown_EventScript_Briney`
- `DewfordTown` (12,8) `OBJ_EVENT_GFX_MR_BRINEYS_BOAT` `choke=False` `flag=FLAG_HIDE_MR_BRINEY_BOAT_DEWFORD_TOWN` `script=0x0`
- `DewfordTown_Gym` (4,3) `OBJ_EVENT_GFX_BRAWLY` `choke=True` `flag=0` `script=DewfordTown_Gym_EventScript_Brawly`
- `GraniteCave_StevensRoom` (7,8) `OBJ_EVENT_GFX_STEVEN` `choke=False` `flag=FLAG_HIDE_GRANITE_CAVE_STEVEN` `script=GraniteCave_StevensRoom_EventScript_Steven`

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 1)

- `Route116` (47,9) **`escort_or_pushback_roadblock`**: `Route116_EventScript_BrineyTrigger` (`VAR_ROUTE116_STATE == 1`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route116` (Lv 6–8): ABRA, NINCADA, POOCHYENA, SKITTY, TAILLOW, WHISMUR
- `RusturfTunnel` (Lv 5–8): WHISMUR
- `DewfordTown` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `Route106` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `GraniteCave_1F` (Lv 6–10): ABRA, GEODUDE, MAKUHITA, ZUBAT
- `GraniteCave_B1F` (Lv 9–11): ABRA, ARON, MAKUHITA, SABLEYE, ZUBAT
- `GraniteCave_B2F` (Lv 10–12): ABRA, ARON, SABLEYE, ZUBAT
- `GraniteCave_StevensRoom` (Lv 6–10): ABRA, ARON, MAKUHITA, ZUBAT

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`LEADER BRAWLY`** (ID `266` | Healing Items: `SUPER POTION, SUPER POTION`):
  - Lv 16 **MACHOP** (Fighting): `KARATE CHOP, LOW KICK, SEISMIC TOSS, BULK UP`
  - Lv 16 **MEDITITE** (Fighting/Psychic): `FOCUS PUNCH, LIGHT SCREEN, REFLECT, BULK UP`
  - Lv 19 **MAKUHITA** (Fighting @SITRUS BERRY): `ARM THRUST, VITAL THROW, REVERSAL, BULK UP`

## 5. Poké Marts, Floor Pickups & Hidden Items

- No Poké Mart directly inside this stage's listed maps (stock at previous city Mart).
- **Floor Pickups (12)**: `Route116`(19,6 ItemEther), `Route116`(10,17 ItemRepel), `Route116`(80,8 ItemHPUp), `Route116`(55,12 ItemXSpecial), `Route116`(34,7 ItemPotion), `RusturfTunnel`(3,1 ItemPokeBall), `RusturfTunnel`(30,2 ItemMaxEther), `Route106`(29,14 ItemProtein), `GraniteCave_1F`(17,7 ItemEscapeRope), `GraniteCave_B1F`(15,21 ItemPokeBall), `GraniteCave_B2F`(4,4 ItemRepel), `GraniteCave_B2F`(29,4 ItemRareCandy)
- **Hidden Items (7)**: `Route116`(SUPER_POTION), `Route116`(BLACK_GLASSES), `Route106`(POKE_BALL), `Route106`(STARDUST), `Route106`(HEART_SCALE), `GraniteCave_B2F`(EVERSTONE), `GraniteCave_B2F`(EVERSTONE)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `dialog_yes_no_prompt`, `hm_field_prompt`, `battle_trainer_root`, `battle_bag_heal`, `party_menu`
- **Failure Traps to Prevent**:
  - Mr. Briney boat dialogue (`DewfordTown` / `Route104_MrBrineysHouse`): requires YES/destination menu selection (`Slateport` unlocks ONLY after delivering Letter to Steven!).
  - Granite Cave B1F/B2F darkness (`requires_flash=true`): dark vision frames MUST NOT trick vision into thinking it's a black fade or title screen; navigate by map graph or use HM05 Flash.
  - Brawly's Makuhita (Lv 19, `BULK UP` + `VITAL THROW` + Sitrus Berry + 2× Super Potion): hits very hard physically — bring Lv 20+ or Flying/Psychic/Special attacker (e.g. Taillow/Wingull/Kadabra/Combusken Peck/Ember).
