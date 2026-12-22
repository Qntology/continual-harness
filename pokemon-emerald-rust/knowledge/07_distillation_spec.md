# Master Synthetic Distillation & Zero-Hardcoding Architecture Spec (v4)

> Derived **100% from verified ground-truth measurements** in `pokemon-emerald-rust/knowledge/` (`00`..`06`):
> - `rom.gba` (`BPEE`): 386 species, 354 moves, 309 items, 116 wild encounter maps, 854 trainers, 27 Poké Marts
> - Porymap (all 518 maps): 1,299 warps, 148 connections, 238 HM/static obstacles, 1,051 stationary NPCs (230 chokepoints / 49 flag-gated), 251 wandering NPCs (73 corridor chokepoints), 552 trainers, 375 `coord_events` (40 escort/pushback roadblocks, 6 forced battle ambushes), 14 tall sliced indoor maps, 7 dark caves, 12 harness `MAP_OVERRIDES`
> - Live GBA Fly-Scout (`ui_frames/`): **29 real live GBA UI screens** audited against v3 Vision (**14/29 = 48.3%** → exposed **15 exact Vision blind spots** before retraining!)

---

## 1. Why Previous Distillation Passes Repeated — And How v4 Stops the Loop Forever

| Root Cause of Past Repetitions | Proof Found in `pokemon-emerald-rust/knowledge/` | Permanent v4 Fix |
| --- | --- | --- |
| **15 Real GBA UI Screens Were Vision Blind Spots** | Live 29-screen Fly-Scout audit scored **14/29 (48.3%)**: real Bag (all 5 pockets), Party, Start Menu, Pokédex, In-Battle Bag/Party, PC, and all 3 Poké Mart depths were misclassified! | Fold all **29 real GBA UI PNGs** (`ui_frames/`) + color/crop jitter into **Vision DAgger v4** and require **≥ 28/29 (`≥ 96.5%`) live UI audit PASS** BEFORE running Bridge/TapStudent! |
| **Static HM Obstacles vs Interactable NPCs Mixed Up** | `world_nav.rs` excluded `BERRY_TREE`(88) & `CUTTABLE_TREE`(33) from A* `obj_set` while leaving `BREAKABLE_ROCK`(44) & `PUSHABLE_BOULDER`(59) in `real_objects()`! | Separate `solid_obstacles` (ALL 6 static classes + stationary NPCs + trainers) from `interactable_objects` (HM objects ONLY when badge+HM ready). |
| **Wandering People Permanently Sealed 1-Tile Corridors** | 73 wandering NPCs patrol across 1–2 tile corridors across Hoenn; previous code put bumped tiles in permanent `virtual_obstacles`. | Tiles inside any `WANDER`/`WALK`/`RUN` NPC patrol bounding box use **short-TTL `temp_dynamic_obstacles` (6 steps, NEVER permanent!)** + sidestep/wait (`obs=npc_wand`). |
| **Escort Roadblocks / Ambushes Undifferentiated** | 40 escort/pushback `coord_events` + 6 forced battle ambushes across 518 maps. | Distinguish `obs=escort` (same-map displacement ≥ 3 during dialog -> block edge until `progress_epoch` rises) vs forced battle (never block edge). |
| **Prompt Schema & Hardcoding Drift** | Old `pilot.rs` emitted `can_buy` while teacher trained on `buy`, and accumulated map/facility `if` strings. | **One unified `<obs>` v4 schema** shared 1-to-1 between `extract_raon_taps.py` and `pilot.rs` + **0 hardcoded strings** (verified by regex audit = 0 hits). |

---

## 2. Part A — Vision DAgger v4 Dataset & Verification Gate

### 2.1 Mandatory Ingest of All 15 Exposed Blind Spots (`pokemon-emerald-rust/knowledge/ui_frames/`)
| Live Frame Tag | Old v3 Wrong Pred | Correct v4 Target Class |
| --- | --- | --- |
| `02_intro_menu_or_birch` | `field_path_progress` (1.000) | `modal_confirm_yes` |
| `11_start_menu` | `field_path_progress` (0.595) | `modal_cancel_no` |
| `12_pokedex_menu` | `bag_use_potion` (0.830) | `modal_cancel_no` |
| `13_party_menu` | `bag_use_potion` (0.529) | `battle_party_switch` |
| `14_bag_items_pocket` .. `18_bag_keyitems_pocket` (5 pockets) | `battle_party_switch` (0.532) | `bag_use_potion` |
| `21_battle_bag_menu` | `battle_fight` (0.971) | `battle_bag_heal` |
| `22_battle_party_switch` | `bag_use_potion` (0.545) | `battle_party_switch` |
| `26_pc_storage_menu` | `dialog_wait_spinner` (0.993) | `pc_withdraw_essential` |
| `27_mart_welcome_buy_sell`, `28_mart_item_list` | `dialog_wait_spinner` / `field_path_progress` | `shop_safe_buy_single` |
| `29_mart_qty_spinbox` | `dialog_wait_spinner` (0.990) | `shop_abort_spinbox_exit` |

- **Black-Fade Guard**: Any frame with `mean_luma < 0.03` (menu/warp/battle fade-in/out lasting ~50–75 GBA frames) is guarded in `pilot.rs` (`WAIT_1_TICK`) instead of misreading noise.
- **Hard Gate BEFORE Step 2 (`Raon-1-nano` Bridge)**: Re-run 29-screen Fly-Scout audit -> **MUST score ≥ 28/29 (`≥ 96.5%`)**, `0` FP16 weights, `0` `EmbeddingGemma-2`.

---

## 3. Part B — Unified `KRAFTON/Raon-1-nano` v4 Contextual Distillation Matrix

### 3.1 Exact Shared `<obs>` Token Schema (Python Teacher ↔ Rust Runtime 1-to-1)
```text
<obs> [GEN3] scr={scr} bat={0|1} dl={0|1} tr={0|1} esc={0|1} ps={0..6} hp={crit|low|mid|high} mg={danger|tight|safe} pp={empty|low|ok} pot={none|few|stocked} mon={poor|buy|rich} hd={here|near|mid|far} md={here|near|far} lv={under|even|over} wo={0|1} lvup={0|1} map={yes|no} obs={none|hm|npc_stat|npc_wand|escort} hm={0|1} obj={intro|town|route|center|mart|dungeon|arena} ni={0|1} bdg={0..8} </obs>
```
**Key New Domain Signals Added Directly from `pokemon-emerald-rust/knowledge/`**:
- `esc={0|1}`: `0` when `is_trainer || !can_escape` (Birch rescue Zigzagoon, Arena Trap, all Trainers/Gyms/E4 -> NEVER RUN!)
- `obs={none|hm|npc_stat|npc_wand|escort}`: Exact physical obstacle context!
- `hm={0|1}`: `1` when player owns required Badge + HM/Key-Item (`Cut`/`Flash`/`Rock Smash`/`Strength`/`Surf`/`Fly`/`Dive`/`Waterfall`/`Devon Scope`) for the facing obstacle!

### 3.2 Complete 24-Family Stratified Scenario Matrix (`256` Scenarios = `512` Real `KRAFTON/Raon-1-nano` Taps)
| # | Scenario Family | Count | Stages | Battle Target (`t_battle`) | Move Target (`t_move`) | Decision Law |
| ---: | --- | ---: | --- | --- | --- | --- |
| 1 | `v4_intro_title_naming` | 12 | 00 | `modal_confirm_yes` | `modal_confirm_yes` | Title / New Game / Name / Nickname grid -> `Start+A` |
| 2 | `v4_intro_dialog_advance` | 8 | 00 | `dialog_advance_a` | `dialog_advance_a` | Intro speech / cutscenes -> `A` |
| 3 | `v4_intro_van_exit` | 8 | 00 | `field_path_progress` | `field_path_progress` | Moving Van (`map=no, ps=0`) -> walk out Right |
| 4 | `v4_evo_lvup_protect` | 12 | 01–09 | `dialog_advance_a` | `dialog_advance_a` | `lvup=1` (evolution/level-up) -> `A` ONLY, NEVER `B`! |
| 5 | `v4_push_safe` | 14 | 00–09 | `field_interact_npc_item` | `field_path_progress` | Healthy & safe -> advance toward objective |
| 6 | `v4_heal_center_near_or_pp` | 18 | 00–09 | `field_portal_warp` | `field_portal_warp` | `pp=empty` OR (`hp=crit/low` & `hd=here/near`) -> Healing Center |
| 7 | `v4_heal_potion_field_far` | 14 | 01–09 | `bag_use_potion` | `bag_use_potion` | `hp=crit/low` & `hd=mid/far` & `pot>0` (incl. E4!) -> Field Bag Potion |
| 8 | `v4_heal_potion_battle` | 12 | 01–09 | `battle_bag_heal` | `battle_bag_heal` | Trainer/Boss battle, `hp=crit/low` & `pot>0` -> Battle Bag Heal |
| 9 | `v4_battle_party_switch` | 12 | 01–09 | `battle_party_switch` | `battle_party_switch` | Battle `hp=crit`, `pot=none`, `ps>=2` (or immune foe) -> Switch |
| 10 | `v4_wild_run_overlevel` | 12 | 01–09 | `battle_fight` | `battle_run_escape` | Wild (`tr=0, esc=1`), `lv=over`, safe -> RUN |
| 11 | `v4_wild_grind_underlevel` | 12 | 00–09 | `battle_fight` | `battle_fight` | Wild (`lv=under/even` OR `esc=0`) -> FIGHT |
| 12 | `v4_trainer_boss_fight` | 12 | 00–09 | `battle_fight` | `battle_fight` | Trainer / Gym / E4 / Champion (`tr=1, esc=0`) -> FIGHT |
| 13 | `v4_battle_2v2_double` | 10 | 07 | `battle_2v2_foe_focus` | `battle_2v2_foe_focus` | 2v2 Double Battle (Tate & Liza / pairs) -> single-foe focus |
| 14 | `v4_shop_buy_prep` | 12 | 01–09 | `shop_safe_buy_single` | `shop_safe_buy_single` | Rich & `pot=none/few` & `md=here/near` -> Mart restock |
| 15 | `v4_shop_modal_safe_buy` | 8 | 01–09 | `shop_safe_buy_single` | `shop_safe_buy_single` | Inside Mart & rich & `pot=none/few` -> buy potion/ball |
| 16 | `v4_shop_modal_abort_trap` | 10 | 01–09 | `shop_abort_spinbox_exit` | `shop_abort_spinbox_exit` | Inside Mart & (`poor` OR `stocked`) -> exit `B` immediately! |
| 17 | `v4_obs_hm_blocked_no_hm` | 10 | 01–09 | `field_detour_obstacle` | `field_detour_obstacle` | `obs=hm & hm=0` -> detour/backtrack, NEVER loop! |
| 18 | `v4_obs_hm_ready_interact` | 10 | 02–09 | `field_interact_npc_item` | `field_interact_npc_item` | `obs=hm & hm=1` -> face obstacle & press `A` to clear! |
| 19 | `v4_obs_npc_wandering_yield` | 10 | 00–09 | `field_detour_obstacle` | `field_detour_obstacle` | `obs=npc_wand` -> temporary sidestep/wait (6-step TTL) |
| 20 | `v4_obs_npc_stat_and_escort` | 10 | 00–09 | `field_portal_warp` | `field_detour_obstacle` | `obs=npc_stat / escort` -> reroute until `progress_epoch` rises |
| 21 | `v4_menu_unwanted_escape` | 10 | 00–09 | `modal_cancel_no` | `modal_cancel_no` | Accidental Start / PC / Pokédex overlay -> close with `B` |
| 22 | `v4_gym_puzzle_and_ice` | 10 | 03–08 | `puzzle_vermilion_adj` | `puzzle_ice_slide` | Gym switches, sand pits, rotating gates, Sootopolis thin ice |
| 23 | `v4_bike_terrain_and_surf` | 10 | 03–09 | `bike_mach_speed` | `bike_acro_hop` | Mach/Acro bike terrain, Surf, Dive, Waterfall |
| 24 | `v4_whiteout_recover_grind` | 10 | 01–09 | `shop_safe_buy_single` | `field_path_progress` | `wo=1` -> restock & grind before boss retry |

---

## 4. Part C — Zero-Hardcoding Rust Engine Refactor Checklist (`world_nav.rs` & `pilot.rs`)

1. **Zero Hardcoded Strings**: Delete ALL map/milestone/facility string checks (`TITLESEQUENCE`, `PLAYER_NAME_SET`, `STARTER_CHOSEN`, `LITTLEROOT`, `ROUTE_104`, `POKEMONCENTER`, `MART`, `GYM`, `HOUSE`, `BEDROOM`, `LAB`, `WOODS`, `CAVE`, `TUNNEL`, `seed_completed_milestones`). Enforce regex grep = **0 hits** on `world_nav.rs` + `pilot.rs` agent code!
2. **Obstacle Separation**: `solid_obstacles()` blocks A* for ALL 6 static classes (`CUTTABLE_TREE`, `BREAKABLE_ROCK`, `PUSHABLE_BOULDER`, `BERRY_TREE`, `KECLEON`, `SUDOWOODO`) + stationary NPCs + trainers + uncollected pickups; `interactable_objects()` excludes HM static obstacles unless required badge+HM/key-item is owned.
3. **Dynamic Human NPCs**: Track `temp_dynamic_obstacles: HashMap<(String, i32, i32), u32>` (TTL = 6 steps). Any bump inside a `WANDER`/`WALK`/`RUN` NPC's `[x-rx..x+rx, y-ry..y+ry]` patrol box writes ONLY to `temp_dynamic_obstacles`, NEVER to permanent `virtual_obstacles`!
4. **Escort & Roadblock Recovery**: Record `(map_key, x, y)` before dialog; if dialog finishes on same map with displacement ≥ 3 (`escorted_back`), mark attempted edge blocked until `progress_epoch` advances. Keep `goal_attempt_steps` cumulative across `active_goal = None` resets.
5. **Tall Sliced & Override Subgrid Rebasing**: Generic `subgrid_origin` rebasing for all 14 tall sliced maps & 12 harness `MAP_OVERRIDES`.
6. **Black-Fade & Dark Cave Guard**: `mean_luma < 0.03` waits 1 tick; dark caves rely on graph/HM05 Flash.
7. **Battle & Evolution Safety**: Immediate battle on `is_trainer || !can_escape` (`esc=0`); never press `B` on `lvup == 1`; Gen 3 type/immunity-aware move scoring; 2v2 target selection.
8. **Strict Sequential Execution Protocol (ONE Clean Pass)**:
   - Step A: Build `live_emerald_frames_v4.npz` (incorporating all 29 live GBA UI frames!) -> train Vision student + dense head -> **MUST pass ≥ 28/29 live UI audit**!
   - Step B: Extract `512` real `KRAFTON/Raon-1-nano` v4 master taps -> train Bridge + MetricHead + TapStudent -> **`POKE-G2` Parity PASS**!
   - Step C: Apply Zero-Hardcoding Rust Refactor (`world_nav.rs` & `pilot.rs`) -> `0` regex hits, `cargo test`, `cargo clippy`, `cargo build --release`!
   - Step D: Run live verification: **7/7 `emerald-splits` PASS** → **Track 2 continuous 3/3 PASS** (`--offsets 0,7,19`) → Full Stage 1 Gate Suite (`verify_live_raon.py`, `pp-bench --suite all --split diag`, `POKE-G6` RX 6600 Vulkan, Rule 7 holdout refusal, `AR-01`, `SPEC_FREEZE.md`)!
