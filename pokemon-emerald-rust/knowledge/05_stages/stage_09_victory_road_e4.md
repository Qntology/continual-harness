# Stage 09 — Ever Grande Waterfall, Victory Road Gauntlet & Pokémon League (Elite Four + Champion Wallace -> Hall of Fame)

- **Segment**: Full-Game Finale — Hall of Fame
- **Maps Covered**: 12 | **On-Map Trainers**: 16 | **HM/Static Obstacles**: 14 | **Corridor Wandering NPCs**: 0 | **Scripted Roadblocks/Ambushes**: 2

## 1. Sequential Clear Conditions

1. Teach **HM07 Waterfall** (+ carry **Surf, Strength, Rock Smash, Flash**) → Surf East from Route 128 to **Ever Grande City** → climb **96-tile Waterfall** → heal at Ever Grande South Center
2. Traverse **Victory Road** (`1F` 46×45 tall sliced, `B1F` dark cave `requires_flash=true`, `B2F` dark cave + 18 waterfall tiles) → defeat **Wally ambush** (`VictoryRoad_1F_EventScript_WallyBattleTrigger1`)
3. Arrive at **Ever Grande Pokémon League 1F**: heal party, stock heavily at League Mart (**Full Restore** ×15+, **Hyper Potion** ×15+, **Revive** ×10+, **Full Heal** ×5+)!
4. Defeat **5 consecutive bosses WITHOUT Pokémon Center heals** (use Field Bag Potions/Revives/Elixirs BETWEEN every room!):
5.   1. **Elite Four Sidney** (Dark, Lv 46–49, 2× Full Restore)
6.   2. **Elite Four Phoebe** (Ghost, Lv 48–51, 2× Full Restore — Normal/Fighting IMMUNE!)
7.   3. **Elite Four Glacia** (Ice, Lv 50–53, 2× Full Restore)
8.   4. **Elite Four Drake** (Dragon, Lv 52–55, 2× Full Restore)
9.   5. **Champion Wallace** (Water, Lv 55–58, 4× Full Restore — Milotic Lv 58 `RECOVER` + `TOXIC` + `ICE BEAM` + `SURF`!)
10. Enter **Hall of Fame** (`EverGrandeCity_HallOfFame`) → `FLAG_SYS_GAME_CLEAR` (`is_champion == true`)!

## 2. Stage Map Topology & Special Flags

| Map | Size | Facility Kind | Flags (`dark`/`sliced`/`override`/`heal`/`mart`) | Trainers | Connections |
| --- | --- | --- | --- | ---: | --- |
| `EverGrandeCity` | 40×80 | `outdoor_town` | - | 0 | left->ROUTE128 |
| `EverGrandeCity_PokemonCenter_1F` | 14×9 | `heal_center_or_bed` | heal | 0 | indoor |
| `VictoryRoad_1F` | 46×45 | `indoor_trainer_arena` | tall_sliced | 5 | indoor |
| `VictoryRoad_B1F` | 46×31 | `dark_cave` | dark | 5 | indoor |
| `VictoryRoad_B2F` | 46×31 | `dark_cave` | dark | 6 | indoor |
| `EverGrandeCity_PokemonLeague_1F` | 19×12 | `heal_center_or_bed` | heal, mart | 0 | indoor |
| `EverGrandeCity_SidneysRoom` | 13×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `EverGrandeCity_PhoebesRoom` | 13×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `EverGrandeCity_GlaciasRoom` | 13×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `EverGrandeCity_DrakesRoom` | 13×14 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `EverGrandeCity_ChampionsRoom` | 13×13 | `indoor_room_or_dungeon` | - | 0 | indoor |
| `EverGrandeCity_HallOfFame` | 15×17 | `indoor_room_or_dungeon` | - | 0 | indoor |

## 3. Obstacles, Human NPC Blockers, Roadblocks & Terrain Hazards

- **Gym / Area Puzzle**: Victory Road: combines ALL dungeon hazards (tall sliced 1F, `requires_flash` dark caves B1F/B2F, Strength boulders, Rock Smash rocks, Surf + Waterfall, one-way ledges, Wally forced ambush!). Elite Four: linear 5-room no-exit gauntlet (doors lock behind you!).
- **HMs & Key Items**: All 8 Badges, HM03 Surf, HM04 Strength, HM05 Flash, HM06 Rock Smash, HM07 Waterfall, Full Restores / Hyper Potions / Revives / Elixirs
- **Terrain Hazards (metatiles)**: `water_surf` (623 tiles), `ice_slide` (190 tiles), `waterfall` (114 tiles), `tall_grass` (46 tiles), `ledge_oneway` (30 tiles), `indoor_warp_pad` (16 tiles), `pc_or_counter` (5 tiles)

### 3A. Static HM / Field Obstacles (14)

- `VictoryRoad_B1F` (20,5): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (21,4): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (4,7): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (9,10): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (20,26): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (21,25): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (35,6): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (19,5): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `VictoryRoad_B1F` (20,4): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `VictoryRoad_B1F` (18,12): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `VictoryRoad_B1F` (20,25): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `VictoryRoad_B1F` (21,26): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)
- `VictoryRoad_B1F` (34,4): **`HM04_STRENGTH`** (`OBJ_EVENT_GFX_PUSHABLE_BOULDER`)
- `VictoryRoad_B1F` (34,3): **`HM06_ROCK_SMASH`** (`OBJ_EVENT_GFX_BREAKABLE_ROCK`)

### 3B. Stationary Chokepoint / Story-Gated Human NPCs (5)

- `EverGrandeCity_PokemonCenter_1F` (9,4) `OBJ_EVENT_GFX_SCOTT` `choke=False` `flag=FLAG_HIDE_EVER_GRANDE_POKEMON_CENTER_1F_SCOTT` `script=EverGrandeCity_PokemonCenter_1F_EventScript_Scott`
- `VictoryRoad_1F` (12,25) `OBJ_EVENT_GFX_WALLY` `choke=False` `flag=FLAG_HIDE_VICTORY_ROAD_ENTRANCE_WALLY` `script=VictoryRoad_1F_EventScript_EntranceWally`
- `VictoryRoad_1F` (31,9) `OBJ_EVENT_GFX_WALLY` `choke=False` `flag=FLAG_HIDE_VICTORY_ROAD_EXIT_WALLY` `script=VictoryRoad_1F_EventScript_ExitWally`
- `EverGrandeCity_PokemonLeague_1F` (16,2) `OBJ_EVENT_GFX_MART_EMPLOYEE` `choke=True` `flag=0` `script=EverGrandeCity_PokemonLeague_1F_EventScript_Clerk`
- `EverGrandeCity_ChampionsRoom` (6,12) `OBJ_EVENT_GFX_PROF_BIRCH` `choke=False` `flag=FLAG_HIDE_CHAMPIONS_ROOM_BIRCH` `script=0x0`

### 3D. Scripted Roadblocks, Escorts & Forced Ambushes (`coord_events`: 2)

- `VictoryRoad_1F` (2,23) **`forced_battle_or_ambush`**: `VictoryRoad_1F_EventScript_WallyBattleTrigger1` (`VAR_VICTORY_ROAD_1F_STATE == 0`)
- `VictoryRoad_1F` (3,23) **`forced_battle_or_ambush`**: `VictoryRoad_1F_EventScript_WallyBattleTrigger2` (`VAR_VICTORY_ROAD_1F_STATE == 0`)

## 4. Wild Encounters & Boss / Gym Leader Teams (Exact ROM Data)

### 4A. Wild Encounter Level Curve

- `EverGrandeCity` (Lv 5–35): PELIPPER, TENTACOOL, WINGULL
- `VictoryRoad_1F` (Lv 36–40): ARON, GOLBAT, HARIYAMA, LAIRON, LOUDRED, MAKUHITA, WHISMUR, ZUBAT
- `VictoryRoad_B1F` (Lv 38–42): GOLBAT, HARIYAMA, LAIRON, MAWILE
- `VictoryRoad_B2F` (Lv 25–44): GOLBAT, LAIRON, MAWILE, SABLEYE

### 4B. Boss / Rival / Gym Leader / E4 Roster

- **`ELITE FOUR SIDNEY`** (ID `261` | Healing Items: `FULL RESTORE, FULL RESTORE`):
  - Lv 46 **MIGHTYENA** (Dark): `ROAR, DOUBLE-EDGE, SAND-ATTACK, CRUNCH`
  - Lv 48 **SHIFTRY** (Grass/Dark): `TORMENT, DOUBLE TEAM, SWAGGER, EXTRASENSORY`
  - Lv 46 **CACTURNE** (Grass/Dark): `LEECH SEED, FAINT ATTACK, NEEDLE ARM, COTTON SPORE`
  - Lv 48 **CRAWDAUNT** (Water/Dark): `SURF, SWORDS DANCE, STRENGTH, FACADE`
  - Lv 49 **ABSOL** (Dark @SITRUS BERRY): `AERIAL ACE, ROCK SLIDE, SWORDS DANCE, SLASH`
- **`ELITE FOUR PHOEBE`** (ID `262` | Healing Items: `FULL RESTORE, FULL RESTORE`):
  - Lv 48 **DUSCLOPS** (Ghost): `SHADOW PUNCH, CONFUSE RAY, CURSE, PROTECT`
  - Lv 49 **BANETTE** (Ghost): `SHADOW BALL, GRUDGE, WILL-O-WISP, FAINT ATTACK`
  - Lv 50 **SABLEYE** (Dark/Ghost): `SHADOW BALL, DOUBLE TEAM, NIGHT SHADE, FAINT ATTACK`
  - Lv 49 **BANETTE** (Ghost): `SHADOW BALL, PSYCHIC, THUNDERBOLT, FACADE`
  - Lv 51 **DUSCLOPS** (Ghost @SITRUS BERRY): `SHADOW BALL, ICE BEAM, ROCK SLIDE, EARTHQUAKE`
- **`ELITE FOUR GLACIA`** (ID `263` | Healing Items: `FULL RESTORE, FULL RESTORE`):
  - Lv 50 **SEALEO** (Ice/Water): `ENCORE, BODY SLAM, HAIL, ICE BALL`
  - Lv 50 **GLALIE** (Ice): `LIGHT SCREEN, CRUNCH, ICY WIND, ICE BEAM`
  - Lv 52 **SEALEO** (Ice/Water): `ATTRACT, DOUBLE-EDGE, HAIL, BLIZZARD`
  - Lv 52 **GLALIE** (Ice): `SHADOW BALL, EXPLOSION, HAIL, ICE BEAM`
  - Lv 53 **WALREIN** (Ice/Water @SITRUS BERRY): `SURF, BODY SLAM, ICE BEAM, SHEER COLD`
- **`ELITE FOUR DRAKE`** (ID `264` | Healing Items: `FULL RESTORE, FULL RESTORE`):
  - Lv 52 **SHELGON** (Dragon): `ROCK TOMB, DRAGON CLAW, PROTECT, DOUBLE-EDGE`
  - Lv 54 **ALTARIA** (Dragon/Flying): `DOUBLE-EDGE, DRAGONBREATH, DRAGON DANCE, AERIAL ACE`
  - Lv 53 **KINGDRA** (Water/Dragon): `SMOKESCREEN, DRAGON DANCE, SURF, BODY SLAM`
  - Lv 53 **FLYGON** (Ground/Dragon): `FLAMETHROWER, CRUNCH, DRAGONBREATH, EARTHQUAKE`
  - Lv 55 **SALAMENCE** (Dragon/Flying @SITRUS BERRY): `FLAMETHROWER, DRAGON CLAW, ROCK SLIDE, CRUNCH`
- **`CHAMPION WALLACE`** (ID `335` | Healing Items: `FULL RESTORE, FULL RESTORE, FULL RESTORE, FULL RESTORE`):
  - Lv 57 **WAILORD** (Water): `RAIN DANCE, WATER SPOUT, DOUBLE-EDGE, BLIZZARD`
  - Lv 55 **TENTACRUEL** (Water/Poison): `TOXIC, HYDRO PUMP, SLUDGE BOMB, ICE BEAM`
  - Lv 56 **LUDICOLO** (Water/Grass): `GIGA DRAIN, SURF, LEECH SEED, DOUBLE TEAM`
  - Lv 56 **WHISCASH** (Water/Ground): `EARTHQUAKE, SURF, AMNESIA, HYPER BEAM`
  - Lv 56 **GYARADOS** (Water/Flying): `DRAGON DANCE, EARTHQUAKE, HYPER BEAM, SURF`
  - Lv 58 **MILOTIC** (Water @SITRUS BERRY): `RECOVER, SURF, ICE BEAM, TOXIC`
- **`PKMN TRAINER WALLY`** (ID `519` | Healing Items: `FULL RESTORE, FULL RESTORE`):
  - Lv 44 **ALTARIA** (Dragon/Flying): `AERIAL ACE, SAFEGUARD, DRAGONBREATH, DRAGON DANCE`
  - Lv 43 **DELCATTY** (Normal): `SING, ASSIST, CHARM, FAINT ATTACK`
  - Lv 44 **ROSELIA** (Grass/Poison): `MAGICAL LEAF, LEECH SEED, GIGA DRAIN, TOXIC`
  - Lv 41 **MAGNETON** (Electric/Steel): `SUPERSONIC, THUNDERBOLT, TRI ATTACK, SCREECH`
  - Lv 45 **GARDEVOIR** (Psychic): `DOUBLE TEAM, CALM MIND, PSYCHIC, FUTURE SIGHT`

## 5. Poké Marts, Floor Pickups & Hidden Items

- **Mart `EverGrandeCity_PokemonLeague_1F`** (`EverGrandeCity_PokemonLeague_1F_Pokemart`): ULTRA_BALL(1200₽), HYPER_POTION(1200₽), MAX_POTION(2500₽), FULL_RESTORE(3000₽), FULL_HEAL(600₽), REVIVE(1500₽), MAX_REPEL(700₽)
- **Floor Pickups (5)**: `VictoryRoad_1F`(40,26 ItemMaxElixir), `VictoryRoad_1F`(37,39 ItemPPUp), `VictoryRoad_B1F`(42,8 ItemTMPsychic), `VictoryRoad_B1F`(32,3 ItemFullRestore), `VictoryRoad_B2F`(13,8 ItemFullHeal)
- **Hidden Items (3)**: `VictoryRoad_1F`(ULTRA_BALL), `VictoryRoad_B2F`(ELIXIR), `VictoryRoad_B2F`(MAX_REPEL)

## 6. UI Screens & Known Failure Traps (Distillation Requirements)

- **Active UI Screens**: `shop_modal_4depth`, `bag_use_potion`, `battle_trainer_root`, `battle_bag_heal`, `battle_party_switch`, `dialog_wait_spinner`
- **Failure Traps to Prevent**:
  - Victory Road requires **5 HMs** (Surf, Waterfall, Strength, Rock Smash, Flash) + Wally ambush right near the entrance (`2,23` / `3,23`).
  - Elite Four doors lock behind you — ZERO Pokémon Center access for 5 straight battles! Must buy **Full Restores + Revives** at `EverGrandeCity_PokemonLeague_1F` BEFORE stepping past guards, and heal via **Field Bag (`bag_use_potion`)** after EVERY single E4 room!
  - Phoebe's Ghost team is **100% IMMUNE to Normal & Fighting moves** — a Blaziken spamming Double Kick/Sky Uppercut deals 0 damage; MUST use Fire/Dark/Shadow/Special moves!
  - Champion Wallace's **Milotic (Lv 58)** has `RECOVER`, `SURF`, `ICE BEAM`, `TOXIC` + 4× Full Restore -> requires strong Electric/Grass STAB or boosted sweep to break Recover loop!
