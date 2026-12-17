# Stage 07 — Mt. Pyre, Magma & Aqua Hideouts, Lilycove, Mossdeep & Gym 7 Tate & Liza 2v2 (MIND_BADGE + HM08 Dive)

- **Segment**: Late-Game Expansion — Gym 7
- **Maps Covered**: 25 | **On-Map Trainers**: 60 | **HM/Static Obstacles**: 14 | **Corridor Wandering NPCs**: 7 | **Scripted Roadblocks/Ambushes**: 1

## 1. Sequential Clear Conditions

1. Traverse Route 120 → Route 121 → Surf South to **Route 122 / Mt. Pyre** → climb to **Mt. Pyre Summit** → Aqua steals Blue Orb → receive **Magma Emblem** from Old Lady
2. Travel to **Jagged Pass** (via Fly/return) → Magma Emblem opens **Magma Hideout** → traverse Strength/Rock Smash boulders → defeat Grunts, Tabitha & **Maxie** (awakens Groudon)
3. Go to **Slateport Harbor** → witness Aqua stealing Capt. Stern's Submarine!
4. Head East through Route 121 → **Lilycove City** (defeat Rival outside Dept. Store optional/story; huge **Lilycove Dept. Store** sells Hyper Potions, Full Heals, Revives, Ultra Balls, TMs!)
5. Surf NE from Lilycove beach into **Aqua Hideout** (warp-pad puzzle! Optional **Master Ball** on B1F!) → defeat **Aqua Admin Matt** → Aqua Grunts & Wailmer blocking Lilycove East sea disappear (`FLAG_HIDE_LILYCOVE_CITY_AQUA_GRUNTS`)!
6. Surf East across **Route 124** (4,398 water tiles!) → **Mossdeep City**
7. Enter **Mossdeep Gym** (emerald rotating statue / warp-pad puzzle!) → defeat Gym 7 Leaders **Tate & Liza** (**2v2 DOUBLE BATTLE!** `FLAG_BADGE07_GET`, unlocks HM08 Dive)
8. Enter **Mossdeep Space Center 1F & 2F** → defeat Magma Grunts → partner with **Steven** in a **2v2 Double Battle** vs Maxie & Tabitha → visit **Steven's House** → receive **HM08 Dive**!

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `Route121` | 80×20 | `outdoor_route` | - | 11 | down->ROUTE122, left->ROUTE120, right->LILYCOVE_CITY |
| `Route122` | 40×40 | `outdoor_route` | - | 0 | up->ROUTE121, down->ROUTE123 |
| `MtPyre_1F` | 22×19 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `MtPyre_Exterior` | 38×51 | `indoor_room_or_dungeon` | tall_sliced | 0 | indoor |
| `MtPyre_Summit` | 50×37 | `indoor_trainer_arena` | - | 4 | indoor |
| `MagmaHideout_1F` | 37×38 | `indoor_trainer_arena` | - | 2 | indoor |
| `MagmaHideout_2F_1R` | 33×39 | `indoor_trainer_arena` | - | 4 | indoor |
| `MagmaHideout_3F_1R` | 28×24 | `indoor_trainer_arena` | - | 2 | indoor |
| `MagmaHideout_4F` | 59×28 | `indoor_trainer_arena` | - | 4 | indoor |
| `SlateportCity_Harbor` | 24×15 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `LilycoveCity` | 80×40 | `outdoor_town` | - | 0 | left->ROUTE121, right->ROUTE124 |
| `LilycoveCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `LilycoveCity_DepartmentStore_1F` | 18×8 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `LilycoveCity_DepartmentStore_2F` | 18×8 | `poke_mart` | mart | 0 | indoor |
| `AquaHideout_1F` | 28×30 | `indoor_room_or_dungeon` | - | 1 | indoor |
| `AquaHideout_B1F` | 51×24 | `indoor_trainer_arena` | - | 4 | indoor |
| `AquaHideout_B2F` | 34×24 | `indoor_trainer_arena` | - | 3 | indoor |
| `Route124` | 80×80 | `outdoor_route` | - | 9 | down->ROUTE126, left->LILYCOVE_CITY, right->ROUTE125, right->MOSSDEEP_CITY, dive->UNDERWATER_ROUTE124 |
| `MossdeepCity` | 80×40 | `outdoor_town` | override | 0 | up->ROUTE125, down->ROUTE127, left->ROUTE124 |
| `MossdeepCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `MossdeepCity_Mart` | 11×8 | `poke_mart` | mart | 0 | indoor |
| `MossdeepCity_Gym` | 26×36 | `gym_arena` | - | 12 | indoor |
| `MossdeepCity_SpaceCenter_1F` | 16×10 | `indoor_trainer_arena` | - | 4 | indoor |
| `MossdeepCity_SpaceCenter_2F` | 16×10 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `MossdeepCity_StevensHouse` | 11×8 | `indoor_room_or_dungeon` | - | 0 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Mossdeep Gym (Emerald version): stepping on colored floor switches rotates linked statues redirecting arrow tiles to reach Tate & Liza. Aqua Hideout: directional warp-pad matrix.
- **HMs & Key Items**: Magma Emblem, Master Ball (Aqua Hideout B1F, missable!), Mind Badge (unlocks HM08 Dive), TM04 Calm Mind, HM08 Dive (Steven's House)
- **Terrain Hazards (metatiles)**: `water_surf` (7495 tiles), `deep_dive` (334 tiles), `tall_grass` (228 tiles), `deep_sand_ash` (193 tiles), `pc_or_counter` (73 tiles), `ledge_oneway` (37 tiles), `indoor_warp_pad` (2 tiles)

### 3A. Static HM / Field Obstacles (14)

- `Route121` (14,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (15,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (16,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (17,2): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (64,14): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (65,14): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (66,14): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (67,14): **`STATIC_BERRY_TREE`** (`OBJ_EVENT_GFX_BERRY_TREE`)
- `Route121` (32,5): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route121` (65,4): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `Route121` (26,12): **`HM01_CUT`** (`OBJ_EVENT_GFX_CUTTABLE_TREE`)
- `MagmaHideout_1F` (5,22): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `MagmaHideout_1F` (7,22): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `MagmaHideout_1F` (6,23): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (53)

- `Route121` (29,14) `OBJ_EVENT_GFX_WOMAN_3` `choke=True` `flag=0` `script=Route121_EventScript_Woman`
- `Route121` (30,8) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_ROUTE_121_TEAM_AQUA_GRUNTS` `script=0x0`
- `Route121` (30,7) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_ROUTE_121_TEAM_AQUA_GRUNTS` `script=0x0`
- `Route121` (31,7) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=False` `flag=FLAG_HIDE_ROUTE_121_TEAM_AQUA_GRUNTS` `script=0x0`
- `MtPyre_1F` (13,10) `OBJ_EVENT_GFX_MAN_4` `choke=True` `flag=0` `script=MtPyre_1F_EventScript_Man`
- `MtPyre_Summit` (23,6) `OBJ_EVENT_GFX_ARCHIE` `choke=False` `flag=FLAG_HIDE_MT_PYRE_SUMMIT_ARCHIE` `script=0x0`
- `MtPyre_Summit` (23,6) `OBJ_EVENT_GFX_MAXIE` `choke=False` `flag=FLAG_HIDE_MT_PYRE_SUMMIT_MAXIE` `script=0x0`
- `MagmaHideout_4F` (16,17) `OBJ_EVENT_GFX_GROUDON_FRONT` `choke=False` `flag=FLAG_HIDE_MAGMA_HIDEOUT_4F_GROUDON` `script=0x0`
- `MagmaHideout_4F` (16,21) `OBJ_EVENT_GFX_MAXIE` `choke=False` `flag=FLAG_HIDE_MAGMA_HIDEOUT_GRUNTS` `script=MagmaHideout_4F_EventScript_Maxie`
- `MagmaHideout_4F` (16,17) `OBJ_EVENT_GFX_GROUDON_ASLEEP` `choke=False` `flag=FLAG_HIDE_MAGMA_HIDEOUT_4F_GROUDON_ASLEEP` `script=0x0`
- `SlateportCity_Harbor` (8,10) `OBJ_EVENT_GFX_BEAUTY` `choke=True` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_PATRONS` `script=SlateportCity_Harbor_EventScript_FerryAttendant`
- `SlateportCity_Harbor` (4,12) `OBJ_EVENT_GFX_SAILOR` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_PATRONS` `script=SlateportCity_Harbor_EventScript_Sailor`
- `SlateportCity_Harbor` (1,12) `OBJ_EVENT_GFX_FAT_MAN` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_PATRONS` `script=SlateportCity_Harbor_EventScript_FatMan`
- `SlateportCity_Harbor` (6,13) `OBJ_EVENT_GFX_SCIENTIST_1` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_CAPTAIN_STERN` `script=SlateportCity_Harbor_EventScript_CaptStern`
- `SlateportCity_Harbor` (8,9) `OBJ_EVENT_GFX_SS_TIDAL` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_SS_TIDAL` `script=0x0`
- `SlateportCity_Harbor` (7,10) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=True` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_AQUA_GRUNT` `script=0x0`
- `SlateportCity_Harbor` (8,10) `OBJ_EVENT_GFX_ARCHIE` `choke=True` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_ARCHIE` `script=0x0`
- `SlateportCity_Harbor` (7,9) `OBJ_EVENT_GFX_SUBMARINE_SHADOW` `choke=False` `flag=FLAG_HIDE_SLATEPORT_CITY_HARBOR_SUBMARINE_SHADOW` `script=0x0`
- `LilycoveCity` (34,37) `OBJ_EVENT_GFX_EXPERT_F` `choke=True` `flag=0` `script=LilycoveCity_EventScript_ExpertF`
- `LilycoveCity` (73,15) `OBJ_EVENT_GFX_AQUA_MEMBER_M` `choke=True` `flag=FLAG_HIDE_LILYCOVE_CITY_AQUA_GRUNTS` `script=LilycoveCity_EventScript_WailmerTrainerGrunt`
- ... (+33 more)

### 3C. Dynamic Wandering People Crossing Narrow Corridors (7)

- `LilycoveCity` (15,18) range=[1, 1] `OBJ_EVENT_GFX_GIRL_1` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `LilycoveCity` (21,15) range=[1, 1] `OBJ_EVENT_GFX_RICH_BOY` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `LilycoveCity` (50,7) range=[1, 1] `OBJ_EVENT_GFX_GENTLEMAN` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `MossdeepCity` (19,25) range=[3, 3] `OBJ_EVENT_GFX_BLACK_BELT` `MOVEMENT_TYPE_WALK_IN_PLACE_DOWN` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `MossdeepCity` (31,29) range=[3, 3] `OBJ_EVENT_GFX_BLACK_BELT` `MOVEMENT_TYPE_WALK_IN_PLACE_DOWN` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `MossdeepCity_SpaceCenter_1F` (14,7) range=[1, 1] `OBJ_EVENT_GFX_WOMAN_4` `MOVEMENT_TYPE_WANDER_UP_AND_DOWN` -> **Short-TTL dynamic obstacle, NEVER permanent!**
- `MossdeepCity_SpaceCenter_2F` (5,6) range=[1, 1] `OBJ_EVENT_GFX_SCIENTIST_1` `MOVEMENT_TYPE_WANDER_AROUND` -> **Short-TTL dynamic obstacle, NEVER permanent!**

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 1)

- `SlateportCity_Harbor` (8,14) **`escort_or_pushback_roadblock`**: `SlateportCity_Harbor_EventScript_AquaEscapeTrigger3` (`VAR_SLATEPORT_HARBOR_STATE == 1`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `Route121` (Lv 5–35): GLOOM, KECLEON, MIGHTYENA, ODDISH, POOCHYENA, SHUPPET, WINGULL
- `Route122` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `MtPyre_1F` (Lv 22–29): SHUPPET
- `MtPyre_Exterior` (Lv 25–29): SHUPPET, VULPIX, WINGULL
- `MtPyre_Summit` (Lv 24–30): CHIMECHO, DUSKULL, SHUPPET
- `MagmaHideout_1F` (Lv 27–33): GEODUDE, GRAVELER, TORKOAL
- `MagmaHideout_2F_1R` (Lv 27–33): GEODUDE, GRAVELER, TORKOAL
- `MagmaHideout_3F_1R` (Lv 27–33): GEODUDE, GRAVELER, TORKOAL
- `MagmaHideout_4F` (Lv 27–33): GEODUDE, GRAVELER, TORKOAL
- `LilycoveCity` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `Route124` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `MossdeepCity` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`LEADER TATELIZA`** (ID `271` **[2v2 DOUBLE BATTLE]** | Healing Items: `HYPER POTION, HYPER POTION, HYPER POTION, HYPER POTION`):
  - Lv 41 **CLAYDOL** (Ground/Psychic): `EARTHQUAKE, ANCIENTPOWER, PSYCHIC, LIGHT SCREEN`
  - Lv 41 **XATU** (Psychic/Flying): `PSYCHIC, SUNNY DAY, CONFUSE RAY, CALM MIND`
  - Lv 42 **LUNATONE** (Rock/Psychic @SITRUS BERRY): `LIGHT SCREEN, PSYCHIC, HYPNOSIS, CALM MIND`
  - Lv 42 **SOLROCK** (Rock/Psychic @SITRUS BERRY): `SUNNY DAY, SOLARBEAM, PSYCHIC, FLAMETHROWER`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `LilycoveCity_DepartmentStore_2F`** (`LilycoveCity_DepartmentStore_2F_Pokemart1`): POKE_BALL(200₽), GREAT_BALL(600₽), ULTRA_BALL(1200₽), ESCAPE_ROPE(550₽), FULL_HEAL(600₽), ANTIDOTE(100₽), PARALYZE_HEAL(0₽), BURN_HEAL(250₽), ICE_HEAL(250₽), AWAKENING(250₽), FLUFFY_TAIL(1000₽)
- **Mart `LilycoveCity_DepartmentStore_2F`** (`LilycoveCity_DepartmentStore_2F_Pokemart2`): POTION(300₽), SUPER_POTION(700₽), HYPER_POTION(1200₽), MAX_POTION(2500₽), REVIVE(1500₽), REPEL(350₽), SUPER_REPEL(500₽), MAX_REPEL(700₽), WAVE_MAIL(50₽), MECH_MAIL(50₽)
- **Mart `MossdeepCity_Mart`** (`MossdeepCity_Mart_Pokemart`): ULTRA_BALL(1200₽), NET_BALL(1000₽), DIVE_BALL(1000₽), HYPER_POTION(1200₽), FULL_HEAL(600₽), REVIVE(1500₽), MAX_REPEL(700₽), X_ATTACK(500₽), X_DEFEND(550₽)
- **Floor Pickups (20)**: `Route121`(55,10 ItemCarbos), `Route121`(60,10 ItemRevive), `Route121`(38,13 ItemZinc), `MtPyre_Exterior`(27,15 ItemMaxPotion), `MtPyre_Exterior`(19,40 ItemTMSkillSwap), `MagmaHideout_1F`(3,20 ItemRareCandy), `MagmaHideout_3F_1R`(9,16 ItemNugget), `MagmaHideout_4F`(3,7 ItemMaxRevive), `LilycoveCity`(61,36 ItemMaxRepel), `AquaHideout_B1F`(29,12 ItemMaxElixir), `AquaHideout_B1F`(15,9 ItemMasterBall), `AquaHideout_B1F`(16,9 Electrode1)
- **Hidden Items (11)**: `Route121`(HP_UP), `Route121`(NUGGET), `Route121`(FULL_HEAL), `Route121`(MAX_REVIVE), `MtPyre_Exterior`(ULTRA_BALL), `MtPyre_Exterior`(MAX_ETHER), `MtPyre_Summit`(ZINC), `MtPyre_Summit`(RARE_CANDY), `LilycoveCity`(HEART_SCALE), `LilycoveCity`(PP_UP), `LilycoveCity`(POKE_BALL)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `battle_2v2_double`, `battle_bag_heal`, `battle_party_switch`, `shop_modal_4depth`, `gym_puzzle_bike_terrain`, `hm_field_prompt`
- **Failure Traps to Prevent**:
  - Lilycove East sea blocked by Wailmer/Aqua Grunt (`FLAG_HIDE_LILYCOVE_CITY_AQUA_GRUNTS`) until BOTH Slateport Submarine cutscene AND Aqua Hideout Matt are cleared!
  - **Tate & Liza 2v2 Double Battle** (Lv 41 Claydol, Lv 41 Xatu, Lv 42 Lunatone, Lv 42 Solrock + 4× Hyper Potion, `EARTHQUAKE`, `CALM MIND`, `SOLARBEAM`, `SUNNY DAY`): hardest gym in Emerald! Requires 2v2 target selection (`battle_2v2_foe_focus`), Water/Dark/Ghost/Ice/Grass attackers, and avoiding Earthquake ally damage.
  - Mossdeep Space Center 2v2 tag battle with Steven: MUST heal party before entering 2F!
