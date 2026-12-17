# Pokémon Emerald (Gen 3 / `BPEE`) — Core Game Systems Reference

> Ground-truth mechanical rules extracted from `rom.gba` (`01_pokedex_moves_items.json`) and Porymap (`02_world_atlas_518.json`).
> Used **offline** to design gap-free synthetic distillation scenarios and generic neural/structural capabilities (NEVER hardcoded by map name at runtime).

---

## 1. Gen 3 Battle System (Critical Rules vs Later Generations)

### 1.1 Physical / Special Split Is BY TYPE (Not Per-Move!)
In Pokémon Emerald (Gen 3), every damaging move's stat (`Atk` vs `SpA`) is determined strictly by its **Type**:
- **Physical Types (use `Atk` vs `Def`)**: `Normal`, `Fighting`, `Poison`, `Ground`, `Flying`, `Bug`, `Rock`, `Ghost`, `Steel`
- **Special Types (use `SpA` vs `SpD`)**: `Fire`, `Water`, `Grass`, `Electric`, `Psychic`, `Ice`, `Dragon`, `Dark`
- **STAB**: `1.5×` damage when move type matches user's type.
- **Type Immunities (`0.0×` — NEVER spam immune moves!)**:
  - `Normal` / `Fighting` → `0×` vs `Ghost` (Phoebe E4, Sableye, Duskull, Shuppet!)
  - `Ground` → `0×` vs `Flying` & `Levitate` (Winona, Claydol, Lunatone, Solrock, Flygon, Altaria!)
  - `Electric` → `0×` vs `Ground` (Geodude, Marshtomp, Whiscash, Camerupt, Flygon!)
  - `Psychic` → `0×` vs `Dark` (Sidney E4, Poochyena, Mightyena, Sharpedo, Absol, Sableye!)
  - `Poison` → `0×` vs `Steel` (Magneton, Aron/Lairon/Aggron, Skarmory, Mawile!)
  - `Ghost` → `0×` vs `Normal` (Norman Gym 5!)

### 1.2 Trainer vs Wild Battles
- **Wild Battles** (`is_trainer == false && can_escape == true`):
  - Escaping (`RUN`) succeeds if faster or after repeated attempts (note: `Arena Trap` Trapinch on Route 111 Desert prevents escape -> `can_escape == false`!).
  - **Policy**: Run when `lv_band == over` and healthy (speedrun efficiency); fight/grind when `lv_band == under` or approaching an under-leveled Gym/Boss.
- **Trainer / Boss Battles** (`is_trainer == true || can_escape == false`):
  - `RUN` ALWAYS fails and wastes a full turn taking free enemy damage -> **NEVER pick `RUN`**.
  - Gym Leaders & Elite Four carry **Healing Items** (`Potion` ×2 on Roxanne → `Super Potion` ×2 on Brawly/Wattson → `Hyper Potion` ×2–4 on Flannery/Norman/Winona/Tate&Liza/Juan → `Full Restore` ×2–4 on Elite Four & Champion Wallace!).
  - **2v2 Double Battles** (`battle_target_2v2`): Gym 7 (Tate & Liza) + paired route trainers require selecting a move AND then choosing the target foe (`battle_2v2_foe_focus`). Avoid `Earthquake` / `Surf` friendly-fire unless ally is Flying/Levitate/immune.

### 1.3 Status, PP, Healing & Whiteout Economics
- **Healing Priority (Nearest / Cheapest / Fastest)**:
  1. If `in_battle == true` and `hp == crit/low` in a trainer/boss fight and `potions > 0`: use **In-Battle Bag Potion** (`battle_bag_heal`) — or switch to healthy counter (`battle_party_switch`) if `potions == 0 && party_size >= 2`.
  2. On overworld, if `pp == empty` (attacking moves out of PP) OR (`hp == crit/low` and `heal_dist in {here, near}`): walk to **nearest Healing Center** (`field_portal_warp` → nurse counter).
  3. On overworld deep in a dungeon/route (`heal_dist in {mid, far}`) and `potions > 0` and `pp != empty`: use **Field Bag Potion** (`bag_use_potion`) to push through without backtracking.
  4. When `money == rich` (≥ 600 / ≥ 1500 mid-game) and `potions in {none, few}` and `mart_dist in {here, near}`: visit **Poké Mart** (`shop_safe_buy_single`) to stock Potions/Super/Hyper Potions/Revives/Poké Balls. Exit immediately via `shop_abort_spinbox_exit` (`B`) once stocked or poor!
- **Whiteout (`whiteout == 1`)**:
  - Teleports player back to last visited Pokémon Center (or Mom's house early game) with full heal and loses half money.
  - **Policy**: After a whiteout, do NOT blindly rush back into the same boss at the same level — buy potions if rich + grind wild/trainer XP until `lv_band >= even`.

---

## 2. HM & Badge Progression Matrix (All 8 HMs)

Every field HM requires **BOTH** owning/teaching the HM move to a party Pokémon **AND** holding its unlocking Gym Badge:

| HM | Move | Field Obstacle Cleared | Unlocking Badge (Gym #) | Where HM Is Obtained |
| --- | --- | --- | --- | --- |
| **HM01** | `CUT` | `OBJ_EVENT_GFX_CUTTABLE_TREE` (33 tiles) | **Badge 1 — Stone Badge** (Roxanne, Rustboro) | Rustboro City — Cutter's House |
| **HM05** | `FLASH` | Dark caves (`requires_flash=true`, 4 playable maps) | **Badge 2 — Knuckle Badge** (Brawly, Dewford) | Granite Cave 1F — Hiker near entrance |
| **HM06** | `ROCK SMASH` | `OBJ_EVENT_GFX_BREAKABLE_ROCK` (44 tiles) | **Badge 3 — Dynamo Badge** (Wattson, Mauville) | Mauville City — Rock Smash Guy's House |
| **HM04** | `STRENGTH` | `OBJ_EVENT_GFX_PUSHABLE_BOULDER` (59 tiles) | **Badge 4 — Heat Badge** (Flannery, Lavaridge) | Rusturf Tunnel (after smashing rock separating lovers) |
| **HM03** | `SURF` | Water metatiles (`water_surf`, 85 maps) | **Badge 5 — Balance Badge** (Norman, Petalburg) | Petalburg City — Wally's Dad (post-Norman) |
| **HM02** | `FLY` | Fast-travel to visited outdoor towns | **Badge 6 — Feather Badge** (Winona, Fortree) | Route 119 — Rival battle reward |
| **HM08** | `DIVE` | Deep dark water (`deep_dive`, 28 maps) | **Badge 7 — Mind Badge** (Tate & Liza, Mossdeep) | Mossdeep City — Steven's House (post-Space Center) |
| **HM07** | `WATERFALL` | Waterfall metatiles (`waterfall`, 7 maps) | **Badge 8 — Rain Badge** (Juan, Sootopolis) | Cave of Origin / Sootopolis (Wallace, post-Rayquaza) |

### Key Story Items Required to Clear Non-HM Roadblocks
| Key Item | Where Obtained | Obstacle / Roadblock Cleared |
| --- | --- | --- |
| **Devon Goods** | Petalburg Woods (defeat Aqua Grunt) | Rustboro Devon Corp President -> triggers Letter + Mr. Briney ferry |
| **Letter** | Rustboro Devon Corp President | Deliver to Steven in Granite Cave B2F -> unlocks Slateport ferry |
| **PokéNav** | Rustboro Devon Corp President | Story progression flag |
| **Mach Bike / Acro Bike** | Mauville Rydel's Cycles (free swap anytime!) | **Mach Bike**: Muddy Slopes (Route 111/Granite Cave) & Sky Pillar Cracked Floors; **Acro Bike**: Bumpy Slopes & White Rails (Route 119 / Jagged Pass / Safari Zone) |
| **Meteorite** | Mt. Chimney (defeat Maxie) | Unlocks Lavaridge Town & Prof. Cozmo (Fallarbor) |
| **Go-Goggles** | Route 111 (Rival, right after Badge 4 Flannery) | Enter Route 111 Desert sandstorm |
| **Devon Scope** | Route 120 (Steven) | Reveals & removes all 13 invisible `OBJ_EVENT_GFX_KECLEON` blockers (Fortree Gym entrance & Route 119/120!) |
| **Magma Emblem** | Mt. Pyre Summit (Old Lady) | Opens secret Magma Hideout entrance on Jagged Pass |
| **Master Ball** | Aqua Hideout B1F (optional floor item — **missable** once hideout closes!) | Guaranteed capture (Rayquaza/emergency) |

---

## 3. Evolution, Level-Up & Move-Learning Mechanics
- **Starter Evolution Curve (Torchic — default speedrun starter)**:
  - `Torchic` (Fire): Lv 1 Scratch, Lv 10 **Ember** → **Lv 16 evolves to `Combusken` (Fire/Fighting) and immediately learns `DOUBLE KICK`** (super-effective 2×/4× against Roxanne's Geodude/Nosepass, Norman's Normal types, Sidney's Dark types, Glacia's Ice types!) → **Lv 36 evolves to `Blaziken` (`BLAZE KICK`)**.
  - `Mudkip` (Water): Lv 10 **Water Gun** → **Lv 16 evolves to `Marshtomp` (Water/Ground, `MUD SHOT`)** (destroys Roxanne, Wattson, Flannery!) → **Lv 36 `Swampert`**.
  - `Treecko` (Grass): Lv 6 **Absorb** → **Lv 16 `Grovyle` (`LEAF BLADE` Lv 29)** → **Lv 36 `Sceptile`**.
- **Evolution Protection Rule**: Whenever `lvup == 1` (post-battle level-up / evolution sequence), **NEVER press `B`** — always advance with `A` (`dialog_advance_a`) so evolution is NEVER canceled!
- **Move Learning**: When learning a 5th move (`Wants to learn X`), keep high-power STAB + coverage + mandatory HMs; do not overwrite the sole STAB attack with a status move (`Growl`, `Sand-Attack`, `Tail Whip`).

---

## 4. Navigation & World Physics Rules (Zero-Hardcoding Principles)
1. **Dynamic World Graph**: Built purely from live `/mcp/get_map_data` + `/state` (warps, border connections, distinct doorway visit counts, structural facility classification — zero map-name strings!).
2. **Coordinate Rebasing (`subgrid_origin`)**: Whenever a tall sliced interior (`height >= 40` or harness override like `PetalburgCity_Gym_Lobby` `offset_y=105`) reports raw player coordinates outside the returned subgrid, compute `subgrid_origin` generically from grid bounds & exit warps.
3. **Obstacle Separation**:
   - `solid_obstacles` (blocks A*): Walls `#`, HM static obstacles (`CUTTABLE_TREE`, `BREAKABLE_ROCK`, `PUSHABLE_BOULDER`, `BERRY_TREE`, `KECLEON`, `SUDOWOODO`), uncollected item balls, stationary NPCs, trainers.
   - `interactable_objects` (valid walk-up + `A` goals): NPCs, Trainers, Floor Pickups (`ITEM_BALL`, `BIRCHS_BAG`), `KECLEON` (only if Devon Scope owned) — **NEVER** `BERRY_TREE`/`CUTTABLE_TREE`/`BREAKABLE_ROCK`/`PUSHABLE_BOULDER` unless HM-ready!
   - `temp_dynamic_obstacles` (TTL ~6 steps, NEVER permanent!): Any tile inside a `WANDER`/`WALK`/`RUN` NPC's patrol bounding box where movement blocked — sidestep or wait 1 beat so moving people never permanently seal narrow corridors!
4. **Scripted Roadblock / Escort Pushback (`coord_events`)**:
   - Record `(map, x, y)` before any dialog begins. If dialog ends on the SAME map with `manhattan_dist >= 3`, flag `escorted_back = true`, mark that edge/border temporarily blocked until `progress_epoch` increases!
5. **Generic RPG Progress Epoch**:
   - `progress_epoch = badges*100 + party_size*10 + key_items*4 + has_poke_balls*2 + trainer_wins + hm_count*5`
   - Whenever `progress_epoch` increases, automatically clear temporary roadblock edge blocks (`blocked_edges`) and re-evaluate newly unlocked paths!
