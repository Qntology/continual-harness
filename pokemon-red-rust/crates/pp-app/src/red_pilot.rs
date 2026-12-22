//! State-only Pokemon Red harness loop.
//!
//! The Emerald vision/JEV models are trained on 240x160 GBA frames and are not
//! valid on 160x144 Red frames, so this loop never loads `PilotModels`. It only
//! consumes structured state (`/state`), Red map data (`/mcp/get_map_data`) and
//! the server-side milestone tracker (`/milestones`).

#![allow(dead_code)]

use crate::red_data::red_location_key;
use anyhow::Result;
use pp_bridge::ContinualHarnessClient;
use pp_types::Button;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

/// Red ASCII map glyphs the player can stand on / walk through.
/// `N` (NPC) and `O` (pokeball item) are NOT walkable: the sprite blocks the
/// tile. They are interaction targets only (stand adjacent, face, press A).
/// (Live lesson: BFS that walked through `N` looped forever pressing DOWN
/// into Mom at RedsHouse1f (5,3).)
pub const RED_WALKABLE_CHARS: &str = ".~DI*";

/// Red ASCII map glyphs that block movement.
pub const RED_BLOCKED_CHARS: &str = "#tGW!CBU^P=T";

/// Deterministic neighbour order used by BFS and adjacency scans.
pub const DIRS: [(Button, i32, i32); 4] = [
    (Button::Up, 0, -1),
    (Button::Down, 0, 1),
    (Button::Left, -1, 0),
    (Button::Right, 1, 0),
];

/// Red walkability classification for an ASCII map glyph.
/// Only the documented walkable glyphs are passable; everything else
/// (including the explicitly blocked glyphs) is blocked.
pub fn is_red_walkable(ch: char) -> bool {
    RED_WALKABLE_CHARS.contains(ch)
}

/// Direction button for a unit delta, or `None` if not orthogonal.
pub fn button_for_delta(dx: i32, dy: i32) -> Option<Button> {
    match (dx, dy) {
        (0, -1) => Some(Button::Up),
        (0, 1) => Some(Button::Down),
        (-1, 0) => Some(Button::Left),
        (1, 0) => Some(Button::Right),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedObject {
    pub x: i32,
    pub y: i32,
    pub sprite_name: String,
}

/// Minimal Red map model built from `POST /mcp/get_map_data`.
#[derive(Debug, Clone, Default)]
pub struct RedMap {
    pub location: String,
    pub grid: Vec<Vec<char>>,
    pub width: i32,
    pub height: i32,
    pub player: (i32, i32),
    pub warps: Vec<(i32, i32)>,
    pub objects: Vec<RedObject>,
}

impl RedMap {
    /// Parse a `/mcp/get_map_data` response defensively (missing fields never panic).
    pub fn from_map_data(v: &Value) -> Option<Self> {
        let grid_arr = v.get("grid")?.as_array()?;
        if grid_arr.is_empty() {
            return None;
        }
        let mut grid: Vec<Vec<char>> = Vec::with_capacity(grid_arr.len());
        for row in grid_arr {
            let Some(s) = row.as_str() else {
                return None;
            };
            grid.push(s.chars().collect());
        }
        let height = grid.len() as i32;
        let width = grid.iter().map(|r| r.len()).max().unwrap_or(0) as i32;
        if width <= 0 || height <= 0 {
            return None;
        }
        for row in &mut grid {
            while (row.len() as i32) < width {
                row.push('#');
            }
        }

        let location = v
            .get("location")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .trim()
            .to_string();

        let px = v
            .pointer("/player/x")
            .or_else(|| v.pointer("/player_position/x"))
            .and_then(|x| x.as_i64());
        let py = v
            .pointer("/player/y")
            .or_else(|| v.pointer("/player_position/y"))
            .and_then(|y| y.as_i64());
        let mut player = match (px, py) {
            (Some(x), Some(y)) => (x as i32, y as i32),
            _ => (0, 0),
        };
        let in_bounds = |x: i32, y: i32| x >= 0 && y >= 0 && x < width && y < height;
        if px.is_none() || py.is_none() || !in_bounds(player.0, player.1) {
            if let Some(p) = find_player_marker(&grid) {
                player = p;
            }
        }

        let warp_arr = v
            .get("warps")
            .and_then(|a| a.as_array())
            .or_else(|| v.get("warp_events").and_then(|a| a.as_array()));
        let warps = warp_arr
            .map(|arr| {
                arr.iter()
                    .filter_map(|w| {
                        let x = w.get("x")?.as_i64()? as i32;
                        let y = w.get("y")?.as_i64()? as i32;
                        Some((x, y))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let objects = v
            .get("objects")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|o| {
                        let x = o.get("x")?.as_i64()? as i32;
                        let y = o.get("y")?.as_i64()? as i32;
                        let sprite_name = o
                            .get("sprite_name")
                            .or_else(|| o.get("sprite"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string();
                        Some(RedObject { x, y, sprite_name })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Some(Self {
            location,
            grid,
            width,
            height,
            player,
            warps,
            objects,
        })
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.width && y < self.height
    }

    pub fn cell(&self, x: i32, y: i32) -> Option<char> {
        if !self.in_bounds(x, y) {
            return None;
        }
        self.grid
            .get(y as usize)
            .and_then(|r| r.get(x as usize))
            .copied()
    }

    pub fn is_walkable(&self, x: i32, y: i32) -> bool {
        self.cell(x, y).map(is_red_walkable).unwrap_or(false)
    }

    pub fn warp_at(&self, pos: (i32, i32)) -> bool {
        self.warps.contains(&pos)
    }
}

fn find_player_marker(grid: &[Vec<char>]) -> Option<(i32, i32)> {
    for (y, row) in grid.iter().enumerate() {
        for (x, &ch) in row.iter().enumerate() {
            if ch == 'I' {
                return Some((x as i32, y as i32));
            }
        }
    }
    None
}

/// BFS result: distance and first direction from the start tile.
#[derive(Debug, Clone, Default)]
pub struct BfsReach {
    pub dist: HashMap<(i32, i32), i32>,
    pub first: HashMap<(i32, i32), Button>,
}

/// BFS over walkable tiles from `start` (start tile itself is always allowed).
pub fn bfs_reachable(map: &RedMap, start: (i32, i32)) -> BfsReach {
    let mut out = BfsReach::default();
    if !map.in_bounds(start.0, start.1) {
        return out;
    }
    let mut q: VecDeque<(i32, i32)> = VecDeque::new();
    out.dist.insert(start, 0);
    q.push_back(start);
    while let Some((x, y)) = q.pop_front() {
        let d = out.dist.get(&(x, y)).copied().unwrap_or(0);
        for (btn, dx, dy) in DIRS {
            let nx = x + dx;
            let ny = y + dy;
            if !map.is_walkable(nx, ny) {
                continue;
            }
            if out.dist.contains_key(&(nx, ny)) {
                continue;
            }
            out.dist.insert((nx, ny), d + 1);
            let first = if (x, y) == start {
                btn
            } else {
                out.first.get(&(x, y)).copied().unwrap_or(btn)
            };
            out.first.insert((nx, ny), first);
            q.push_back((nx, ny));
        }
    }
    out
}

/// First direction button to walk from `start` to `goal`, or `None` when the
/// goal is unreachable (or equals the start tile).
pub fn first_direction_to(map: &RedMap, start: (i32, i32), goal: (i32, i32)) -> Option<Button> {
    if start == goal {
        return None;
    }
    let reach = bfs_reachable(map, start);
    reach.first.get(&goal).copied()
}

fn nearest_reachable(
    map: &RedMap,
    reach: &BfsReach,
    candidates: impl Iterator<Item = (i32, i32)>,
    exclude: &HashSet<(i32, i32)>,
) -> Option<((i32, i32), Button)> {
    // (dist, y, x) tie-break keeps goal selection deterministic.
    let mut best: Option<(i32, i32, i32, (i32, i32), Button)> = None;
    for pos in candidates {
        if pos == map.player || exclude.contains(&pos) {
            continue;
        }
        let Some(&dist) = reach.dist.get(&pos) else {
            continue;
        };
        if dist <= 0 {
            continue;
        }
        let Some(&btn) = reach.first.get(&pos) else {
            continue;
        };
        let key = (dist, pos.1, pos.0);
        let better = match best {
            None => true,
            Some((bd, by, bx, _, _)) => key < (bd, by, bx),
        };
        if better {
            best = Some((dist, pos.1, pos.0, pos, btn));
        }
    }
    best.map(|(_, _, _, pos, btn)| (pos, btn))
}

/// Choose the next movement goal:
/// 1. nearest unvisited reachable walkable tile (frontier),
/// 2. nearest reachable unused warp tile,
/// 3. nearest reachable warp tile,
/// 4. (when `force_warp`) frontier fallback if no warp is reachable.
///
/// `blacklist` holds recently failed goal tiles; `force_warp` is used when the
/// pilot is stuck. Returns `(goal_tile, first_direction_button)`.
pub fn pick_goal(
    map: &RedMap,
    reach: &BfsReach,
    visited: &HashSet<(i32, i32)>,
    blacklist: &HashSet<(i32, i32)>,
    used_warps: &HashSet<(i32, i32)>,
    force_warp: bool,
) -> Option<((i32, i32), Button)> {
    let frontier = || {
        (0..map.height).flat_map(|y| (0..map.width).map(move |x| (x, y))).filter(|&(x, y)| {
            map.is_walkable(x, y) && !visited.contains(&(x, y))
        })
    };
    if !force_warp {
        if let Some(g) = nearest_reachable(map, reach, frontier(), blacklist) {
            return Some(g);
        }
    }
    let unused_warps: Vec<(i32, i32)> = map
        .warps
        .iter()
        .copied()
        .filter(|w| !used_warps.contains(w))
        .collect();
    if let Some(g) = nearest_reachable(map, reach, unused_warps.into_iter(), blacklist) {
        return Some(g);
    }
    if let Some(g) = nearest_reachable(map, reach, map.warps.iter().copied(), blacklist) {
        return Some(g);
    }
    if force_warp {
        return nearest_reachable(map, reach, frontier(), blacklist);
    }
    None
}

/// Gen1 door warps need a collision with the outward-facing direction while
/// standing on the warp tile (ExtraWarpCheck function 1). Returns that
/// outward direction when `pos` is on a map border, otherwise `None`.
pub fn outward_direction(map: &RedMap, pos: (i32, i32)) -> Option<Button> {
    if pos.1 >= map.height - 1 {
        Some(Button::Down)
    } else if pos.1 <= 0 {
        Some(Button::Up)
    } else if pos.0 <= 0 {
        Some(Button::Left)
    } else if pos.0 >= map.width - 1 {
        Some(Button::Right)
    } else {
        None
    }
}

/// Candidate buttons to press while standing on a warp tile: the outward
/// direction first (Gen1 ExtraWarpCheck function 1), then every blocked
/// direction (collision -> CheckWarpsCollision for door mats such as
/// PalletTown (5,5)).
pub fn warp_retry_directions(map: &RedMap, pos: (i32, i32)) -> Vec<Button> {
    let mut out: Vec<Button> = Vec::new();
    if let Some(d) = outward_direction(map, pos) {
        out.push(d);
    }
    for (btn, dx, dy) in DIRS {
        let nx = pos.0 + dx;
        let ny = pos.1 + dy;
        let blocked = !map.in_bounds(nx, ny) || !map.is_walkable(nx, ny);
        if blocked && !out.contains(&btn) {
            out.push(btn);
        }
    }
    out
}

/// Battle signature: (player current_hp, opponent current_hp, sum of player move_pp).
pub fn battle_signature_from_state(st: &Value) -> (i64, i64, i64) {
    let bi = &st["game"]["battle_info"];
    let battle_player = bi.get("player_pokemon").filter(|v| !v.is_null());
    let party_lead = st["game"]["party"]
        .as_array()
        .or_else(|| st["player"]["party"].as_array())
        .and_then(|a| a.first());
    let player = battle_player.or(party_lead);
    let player_hp = player
        .and_then(|p| p.get("current_hp"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let pp_sum: i64 = player
        .and_then(|p| p.get("move_pp"))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).sum())
        .unwrap_or(0);
    let opp_hp = bi
        .get("opponent_pokemon")
        .and_then(|p| p.get("current_hp"))
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    (player_hp, opp_hp, pp_sum)
}

/// True when any party member still has HP > 0 (used for switch decisions when
/// the active Pokemon has fainted).
pub fn party_has_alive_member(st: &Value) -> bool {
    st["game"]["party"]
        .as_array()
        .or_else(|| st["player"]["party"].as_array())
        .map(|arr| {
            arr.iter()
                .any(|p| p["current_hp"].as_i64().unwrap_or(0) > 0)
        })
        .unwrap_or(false)
}

/// Deterministic state-only battle button policy.
///
/// * default: press A
/// * signature unchanged >= 3 steps: Down then A
/// * signature unchanged >= 6 steps: Right then A
/// * active Pokemon fainted with a live bench member: A (or Down+A on odd
///   unchanged counts) to pick a switch
pub fn battle_decision(unchanged: u32, player_hp: i64, bench_alive: bool) -> Vec<Button> {
    if player_hp == 0 && bench_alive {
        if unchanged % 2 == 1 {
            return vec![Button::Down, Button::A];
        }
        return vec![Button::A];
    }
    if unchanged >= 6 {
        vec![Button::Right, Button::A]
    } else if unchanged >= 3 {
        vec![Button::Down, Button::A]
    } else {
        vec![Button::A]
    }
}

/// Parse `GET /milestones` (`milestones[]` with `completed` bool and `name`/`id`)
/// into the set of completed milestone names (same shape as `RustPilot::completed_set`).
pub fn parse_completed_milestones(v: &Value) -> HashSet<String> {
    let mut out = HashSet::new();
    if let Some(arr) = v["milestones"].as_array() {
        for item in arr {
            if item["completed"].as_bool().unwrap_or(false) {
                if let Some(name) = item["name"].as_str().or_else(|| item["id"].as_str()) {
                    out.insert(name.to_string());
                }
            }
        }
    }
    out
}

fn is_champion_from_state(st: &Value) -> bool {
    if st["game"]["progress_context"]["is_champion"]
        .as_bool()
        .unwrap_or(false)
    {
        return true;
    }
    let flags = &st["game"]["progress_context"]["flags"];
    if flags["is_champion"].as_bool().unwrap_or(false) {
        return true;
    }
    if let Some(arr) = flags.as_array() {
        if arr.iter().any(|v| v.as_str() == Some("is_champion")) {
            return true;
        }
    }
    false
}

#[derive(Debug, Default)]
struct MapExploration {
    visited: HashSet<(i32, i32)>,
    interacted: HashSet<(i32, i32)>,
    blacklist: HashSet<(i32, i32)>,
    used_warps: HashSet<(i32, i32)>,
}

const MOVE_HOLD: u32 = 16;
const MOVE_RELEASE: u32 = 12;
const BTN_HOLD: u32 = 8;
const BTN_RELEASE: u32 = 12;
const QUEUE_WAIT_MS: u64 = 45_000;

pub struct RedPilot<'a> {
    pub client: &'a ContinualHarnessClient,
    pub steps: u64,
    pub battles_seen: u64,
    pub total_frames: u64,
    pub last_location: String,
    pub last_badges: Vec<String>,
    pub last_is_champion: bool,

    maps: HashMap<String, MapExploration>,
    current_map_key: String,
    last_pos: Option<(i32, i32)>,
    stuck_steps: u32,
    last_goal: Option<(i32, i32)>,
    was_in_battle: bool,
    last_battle_sig: Option<(i64, i64, i64)>,
    battle_unchanged: u32,
    last_epoch: usize,
    warp_retry_pos: Option<(i32, i32)>,
    warp_retry_count: u32,
    just_entered: bool,
}

impl<'a> RedPilot<'a> {
    pub fn new(client: &'a ContinualHarnessClient) -> Self {
        Self {
            client,
            steps: 0,
            battles_seen: 0,
            total_frames: 0,
            last_location: String::new(),
            last_badges: Vec::new(),
            last_is_champion: false,
            maps: HashMap::new(),
            current_map_key: String::new(),
            last_pos: None,
            stuck_steps: 0,
            last_goal: None,
            was_in_battle: false,
            last_battle_sig: None,
            battle_unchanged: 0,
            last_epoch: 0,
            warp_retry_pos: None,
            warp_retry_count: 0,
            just_entered: false,
        }
    }

    pub fn completed_set(&self) -> Result<HashSet<String>> {
        let m = self.client.get_milestones()?;
        Ok(parse_completed_milestones(&m))
    }

    fn send_and_wait(
        &mut self,
        buttons: &[Button],
        source: &str,
        hold: u32,
        release: u32,
    ) -> Result<()> {
        if buttons.is_empty() {
            return Ok(());
        }
        self.client
            .post_action_timed(buttons, source, Some("fast"), Some(hold), Some(release))?;
        let expected_frames = buttons.len() as u64 * (hold as u64 + release as u64);
        self.client
            .wait_queue_empty_hint(QUEUE_WAIT_MS, expected_frames)?;
        self.total_frames += expected_frames;
        Ok(())
    }

    fn reset_stuck(&mut self) {
        self.last_pos = None;
        self.stuck_steps = 0;
    }

    /// Execute one state-only control step.
    pub fn step_once(&mut self, stage: &str, milestone_epoch: usize) -> Result<()> {
        let _ = stage;
        self.steps += 1;

        if milestone_epoch > self.last_epoch {
            self.last_epoch = milestone_epoch;
            self.stuck_steps = 0;
            if let Some(m) = self.maps.get_mut(&self.current_map_key) {
                m.blacklist.clear();
            }
        }

        let st = self.client.get_state()?;

        if let Some(loc) = st["player"]["location"].as_str() {
            let loc = loc.trim();
            if !loc.is_empty() {
                self.last_location = loc.to_string();
            }
        }
        let badges_val = st
            .pointer("/game/badges")
            .or_else(|| st.pointer("/game/progress_context/badge_names"));
        if let Some(arr) = badges_val.and_then(|v| v.as_array()) {
            self.last_badges = arr
                .iter()
                .filter_map(|b| b.as_str().map(|s| s.to_string()))
                .collect();
        }
        self.last_is_champion = is_champion_from_state(&st);

        let in_battle = st["game"]["is_in_battle"].as_bool().unwrap_or(false);

        // ---- Battle: deterministic state-only button policy ----
        if in_battle {
            if !self.was_in_battle {
                self.battles_seen += 1;
                self.last_battle_sig = None;
                self.battle_unchanged = 0;
            }
            self.was_in_battle = true;
            self.reset_stuck();

            let sig = battle_signature_from_state(&st);
            if self.last_battle_sig == Some(sig) {
                self.battle_unchanged = self.battle_unchanged.saturating_add(1);
            } else {
                self.last_battle_sig = Some(sig);
                self.battle_unchanged = 0;
            }
            let bench_alive = party_has_alive_member(&st);
            let buttons = battle_decision(self.battle_unchanged, sig.0, bench_alive);
            self.send_and_wait(&buttons, "red_pilot_battle", BTN_HOLD, BTN_RELEASE)?;
            return Ok(());
        }
        if self.was_in_battle {
            self.was_in_battle = false;
            self.last_battle_sig = None;
            self.battle_unchanged = 0;
        }

        // ---- Dialog: advance text / confirm YES ----
        let dlg = st["game"]["dialog_text"].as_str().unwrap_or("").trim();
        // `dialogue_detected` is forced false by --no-ocr; `game.game_state`
        // is always computed from RAM (is_in_dialog) and is "dialog" for the
        // Mom/NPC text boxes. (Live lesson: with only dialogue_detected the
        // pilot sat in Mom's dialog pressing movement buttons forever.)
        let has_dialogue = st["game"]["dialogue_detected"]["has_dialogue"]
            .as_bool()
            .unwrap_or(false)
            || st["game"]["game_state"].as_str() == Some("dialog");
        if has_dialogue || !dlg.is_empty() {
            self.reset_stuck();
            self.send_and_wait(&[Button::A], "red_pilot_dialog", BTN_HOLD, BTN_RELEASE)?;
            return Ok(());
        }

        // ---- Overworld: state + map-data exploration ----
        let md = self.client.mcp_get_map_data()?;
        let Some(mut map) = RedMap::from_map_data(&md) else {
            self.reset_stuck();
            self.send_and_wait(&[Button::A], "red_pilot_no_map", BTN_HOLD, BTN_RELEASE)?;
            return Ok(());
        };
        if map.location.is_empty() {
            map.location = self.last_location.clone();
        }
        let loc_key = {
            let k = red_location_key(&map.location);
            if k.is_empty() {
                red_location_key(&self.last_location)
            } else {
                k
            }
        };
        if loc_key != self.current_map_key {
            self.current_map_key = loc_key.clone();
            self.last_pos = None;
            self.stuck_steps = 0;
            self.last_goal = None;
            self.warp_retry_pos = None;
            self.warp_retry_count = 0;
            self.just_entered = true;
        }
        let player = if map.in_bounds(map.player.0, map.player.1) {
            map.player
        } else {
            find_player_marker(&map.grid).unwrap_or(map.player)
        };
        map.player = player;

        // Record exploration state before the exit-try block can return early:
        // a warp tile the pilot has stood on must count as used, otherwise
        // pick_goal keeps choosing the same door and the pilot loops between
        // PalletTown and RedsHouse1f.
        {
            let exp = self.maps.entry(loc_key.clone()).or_default();
            exp.visited.insert(player);
            if map.warp_at(player) {
                exp.used_warps.insert(player);
            }
        }

        // Gen1 warps and map connections need an extra push: a walk onto a
        // door tile finishes with the button released, so ExtraWarpCheck is
        // skipped and the player just stands on the warp. Pressing a blocked
        // direction while on the warp collides -> CheckWarpsCollision -> warp.
        // Border tiles (map connections) are left by pressing outward.
        // (Verified live: RedsHouse1f (2,7) + DOWN -> PalletTown; the same
        // push is how PalletTown's (5,5) door mat enters the house.)
        // Skip this for the one step right after a map change: the player is
        // still in the door-exit animation on the arrival warp tile and a
        // push there would immediately re-enter the map we just left.
        let allow_exit_try = !self.just_entered;
        self.just_entered = false;
        if allow_exit_try {
            let on_warp = map.warp_at(player);
            let outward = outward_direction(&map, player);
            if on_warp || outward.is_some() {
                let dirs: Vec<Button> = if on_warp {
                    warp_retry_directions(&map, player)
                } else {
                    outward.into_iter().collect()
                };
                if !dirs.is_empty() {
                    if self.warp_retry_pos != Some(player) {
                        self.warp_retry_pos = Some(player);
                        self.warp_retry_count = 0;
                    }
                    let limit = if on_warp { (dirs.len() * 2).min(8) as u32 } else { 1 };
                    if self.warp_retry_count < limit {
                        let dir = dirs[(self.warp_retry_count as usize) % dirs.len()];
                        self.warp_retry_count += 1;
                        self.send_and_wait(&[dir], "red_pilot_warp_exit", BTN_HOLD, BTN_RELEASE)?;
                        return Ok(());
                    }
                }
            }
        }

        if self.last_pos == Some(player) {
            self.stuck_steps = self.stuck_steps.saturating_add(1);
        } else {
            self.stuck_steps = 0;
            self.last_pos = Some(player);
        }

        // Update per-map exploration memory and look for an adjacent interactable.
        let interact_target = {
            let exp = self.maps.entry(loc_key.clone()).or_default();
            let object_tiles: HashSet<(i32, i32)> =
                map.objects.iter().map(|o| (o.x, o.y)).collect();
            DIRS.iter().find_map(|&(btn, dx, dy)| {
                let nx = player.0 + dx;
                let ny = player.1 + dy;
                let grid_interactable = matches!(map.cell(nx, ny), Some('N' | 'O' | '!'));
                if (grid_interactable || object_tiles.contains(&(nx, ny)))
                    && !exp.interacted.contains(&(nx, ny))
                {
                    Some(((nx, ny), btn))
                } else {
                    None
                }
            })
        };
        if let Some((target, face)) = interact_target {
            if let Some(exp) = self.maps.get_mut(&loc_key) {
                exp.interacted.insert(target);
            }
            self.reset_stuck();
            self.send_and_wait(&[face], "red_pilot_face", BTN_HOLD, BTN_RELEASE)?;
            self.send_and_wait(&[Button::A], "red_pilot_interact", BTN_HOLD, BTN_RELEASE)?;
            return Ok(());
        }

        let reach = bfs_reachable(&map, player);
        let picked = {
            let exp = self.maps.entry(loc_key.clone()).or_default();
            if self.stuck_steps >= 3 {
                if let Some(g) = self.last_goal.take() {
                    exp.blacklist.insert(g);
                }
            }
            let force_warp = self.stuck_steps >= 5;
            let mut picked =
                pick_goal(&map, &reach, &exp.visited, &exp.blacklist, &exp.used_warps, force_warp);
            if picked.is_none() && self.stuck_steps >= 6 {
                picked = pick_goal(
                    &map,
                    &reach,
                    &exp.visited,
                    &HashSet::new(),
                    &exp.used_warps,
                    true,
                );
            }
            if picked.is_none() && self.stuck_steps >= 8 {
                // Escape hatch: forget exploration memory for this map and re-explore.
                exp.blacklist.clear();
                exp.visited.clear();
                exp.visited.insert(player);
                exp.used_warps.clear();
                picked =
                    pick_goal(&map, &reach, &exp.visited, &exp.blacklist, &exp.used_warps, false);
            }
            picked
        };

        if let Some((goal, dir)) = picked {
            self.last_goal = Some(goal);
            self.send_and_wait(&[dir], "red_pilot_move", MOVE_HOLD, MOVE_RELEASE)?;
        } else {
            // Nothing reachable to explore: wait a beat; the next state read re-evaluates.
            self.last_goal = None;
            self.send_and_wait(&[Button::Wait], "red_pilot_wait", 4, 12)?;
        }
        Ok(())
    }

    /// Run `step_once` until all `targets` are completed (verified through
    /// `completed_set`) or `max_iters` is reached.
    pub fn run_until(&mut self, stage: &str, targets: &[&str], max_iters: usize) -> Result<bool> {
        if targets.is_empty() {
            return Ok(true);
        }
        let mut done = self.completed_set()?;
        for i in 0..max_iters {
            if targets.iter().all(|t| done.contains(*t)) {
                let confirmed = self.completed_set()?;
                if targets.iter().all(|t| confirmed.contains(*t)) {
                    return Ok(true);
                }
                done = confirmed;
            }
            self.step_once(stage, done.len())?;
            if i % 16 == 15 {
                done = self.completed_set()?;
            }
        }
        let done = self.completed_set()?;
        Ok(targets.iter().all(|t| done.contains(*t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn grid_map(rows: &[&str], player: (i32, i32)) -> RedMap {
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let height = grid.len() as i32;
        let width = grid.first().map(|r| r.len()).unwrap_or(0) as i32;
        RedMap {
            location: "TestTown".into(),
            grid,
            width,
            height,
            player,
            warps: vec![],
            objects: vec![],
        }
    }

    #[test]
    fn red_pilot_walkability_classifies_red_glyphs() {
        for ch in ['.', '~', 'D', 'I', '*'] {
            assert!(is_red_walkable(ch), "expected walkable: {ch:?}");
        }
        for ch in [
            '#', 't', 'G', 'W', '!', 'C', 'B', 'U', '^', 'P', '=', 'T', 'N', 'O',
        ] {
            assert!(!is_red_walkable(ch), "expected blocked: {ch:?}");
        }
        assert!(!is_red_walkable('?'));
        assert!(!is_red_walkable('X'));
        assert_eq!(button_for_delta(0, -1), Some(Button::Up));
        assert_eq!(button_for_delta(0, 1), Some(Button::Down));
        assert_eq!(button_for_delta(-1, 0), Some(Button::Left));
        assert_eq!(button_for_delta(1, 0), Some(Button::Right));
        assert_eq!(button_for_delta(1, 1), None);
    }

    #[test]
    fn red_pilot_bfs_and_goal_selection_handles_unreachable_goal() {
        // Player at (1,0); (1,1) is blocked, so reaching (3,2) starts Right.
        let map = grid_map(
            &[
                ".I..",
                ".#..",
                "....",
            ],
            (1, 0),
        );
        assert_eq!(first_direction_to(&map, (1, 0), (3, 2)), Some(Button::Right));
        assert_eq!(first_direction_to(&map, (1, 0), (0, 0)), Some(Button::Left));
        assert_eq!(first_direction_to(&map, (1, 0), (1, 0)), None);
        // Build an explicitly isolated pocket behind a full wall column.
        let isolated = grid_map(
            &[
                ".I.#.",
                "...#.",
                "#####",
            ],
            (1, 0),
        );
        assert_eq!(first_direction_to(&isolated, (1, 0), (4, 0)), None);
        let reach = bfs_reachable(&isolated, (1, 0));
        assert!(!reach.dist.contains_key(&(4, 0)));
        assert!(reach.dist.contains_key(&(2, 0)));

        // Frontier selection picks the nearest unvisited reachable tile.
        let mut visited = HashSet::new();
        visited.insert((1, 0));
        let picked = pick_goal(
            &isolated,
            &reach,
            &visited,
            &HashSet::new(),
            &HashSet::new(),
            false,
        )
        .expect("frontier goal");
        // Nearest tiles are (0,0), (2,0), (1,1): deterministic tie-break picks (0,0) (lowest x at y=0).
        assert_eq!(picked.0, (0, 0));
        assert_eq!(picked.1, Button::Left);

        // All reachable tiles visited -> falls back to a reachable warp.
        let mut warp_map = isolated.clone();
        warp_map.warps = vec![(2, 0), (4, 0)];
        let reach_w = bfs_reachable(&warp_map, (1, 0));
        let all_visited: HashSet<(i32, i32)> = reach_w.dist.keys().copied().collect();
        let warp_goal = pick_goal(
            &warp_map,
            &reach_w,
            &all_visited,
            &HashSet::new(),
            &HashSet::new(),
            false,
        )
        .expect("warp goal");
        assert_eq!(warp_goal.0, (2, 0));
        assert_eq!(warp_goal.1, Button::Right);

        // Blacklisted goal is skipped in favour of the next candidate.
        let mut blacklist = HashSet::new();
        blacklist.insert((0, 0));
        let alt = pick_goal(
            &isolated,
            &reach,
            &visited,
            &blacklist,
            &HashSet::new(),
            false,
        )
        .expect("alternate frontier goal");
        assert_ne!(alt.0, (0, 0));
        assert!(reach.dist.contains_key(&alt.0));
    }

    #[test]
    fn red_pilot_battle_decision_tracks_unchanged_signature() {
        assert_eq!(battle_decision(0, 20, false), vec![Button::A]);
        assert_eq!(battle_decision(2, 20, false), vec![Button::A]);
        assert_eq!(battle_decision(3, 20, false), vec![Button::Down, Button::A]);
        assert_eq!(battle_decision(5, 20, false), vec![Button::Down, Button::A]);
        assert_eq!(battle_decision(6, 20, false), vec![Button::Right, Button::A]);
        assert_eq!(battle_decision(9, 20, false), vec![Button::Right, Button::A]);

        // Fainted active Pokemon with a live bench member -> switch attempt.
        assert_eq!(battle_decision(0, 0, true), vec![Button::A]);
        assert_eq!(battle_decision(1, 0, true), vec![Button::Down, Button::A]);
        // Fainted with no bench -> falls through to the normal stall policy.
        assert_eq!(battle_decision(6, 0, false), vec![Button::Right, Button::A]);

        let st = json!({
            "game": {
                "battle_info": {
                    "player_pokemon": {"current_hp": 12, "move_pp": [5, 10, 0, 0]},
                    "opponent_pokemon": {"current_hp": 30}
                },
                "party": [
                    {"current_hp": 12},
                    {"current_hp": 0}
                ]
            }
        });
        assert_eq!(battle_signature_from_state(&st), (12, 30, 15));
        assert!(party_has_alive_member(&st));

        let st_changed = json!({
            "game": {
                "battle_info": {
                    "player_pokemon": {"current_hp": 12, "move_pp": [5, 9, 0, 0]},
                    "opponent_pokemon": {"current_hp": 30}
                }
            }
        });
        assert_ne!(
            battle_signature_from_state(&st),
            battle_signature_from_state(&st_changed)
        );
        let st_fainted = json!({
            "game": {
                "battle_info": {
                    "player_pokemon": {"current_hp": 0, "move_pp": [5, 9, 0, 0]},
                    "opponent_pokemon": {"current_hp": 30}
                },
                "party": [{"current_hp": 0}, {"current_hp": 14}]
            }
        });
        assert_eq!(battle_signature_from_state(&st_fainted).0, 0);
        assert!(party_has_alive_member(&st_fainted));
    }

    #[test]
    fn red_pilot_parses_completed_milestones() {
        let sample = json!({
            "success": true,
            "milestones": [
                {"name": "GAME_RUNNING", "completed": true},
                {"id": "PALLET_TOWN", "completed": true},
                {"name": "OAKS_LAB", "completed": false},
                {"id": "STARTER_OBTAINED", "completed": false},
                {"name": "ROUTE_1"}
            ]
        });
        let done = parse_completed_milestones(&sample);
        assert_eq!(done.len(), 2);
        assert!(done.contains("GAME_RUNNING"));
        assert!(done.contains("PALLET_TOWN"));
        assert!(!done.contains("OAKS_LAB"));
        assert!(!done.contains("ROUTE_1"));

        // Missing / malformed payloads are empty, never a panic.
        assert!(parse_completed_milestones(&json!({})).is_empty());
        assert!(parse_completed_milestones(&json!({"milestones": null})).is_empty());
        assert!(parse_completed_milestones(&json!({"milestones": [{}]})).is_empty());
    }

    #[test]
    fn red_pilot_parses_map_data_and_ignores_missing_fields() {
        let md = json!({
            "success": true,
            "location": "PalletTown",
            "player": {"x": 1, "y": 1},
            "grid": [
                "#####",
                "#I.O#",
                "#N~.#",
                "##D##"
            ],
            "warps": [{"x": 2, "y": 3, "dest_map": "RedsHouse1f"}],
            "objects": [
                {"x": 2, "y": 2, "sprite_name": "SPRITE_NPC"},
                {"x": 3, "y": 1, "sprite_name": "SPRITE_POKE_BALL"}
            ]
        });
        let map = RedMap::from_map_data(&md).expect("valid map");
        assert_eq!(map.location, "PalletTown");
        assert_eq!((map.width, map.height), (5, 4));
        assert_eq!(map.player, (1, 1));
        assert_eq!(map.warps, vec![(2, 3)]);
        assert_eq!(map.objects.len(), 2);
        assert_eq!(map.objects[0].sprite_name, "SPRITE_NPC");
        assert_eq!(map.cell(1, 1), Some('I'));
        assert!(map.is_walkable(1, 1));
        assert!(map.is_walkable(2, 1));
        assert!(!map.is_walkable(3, 1)); // 'O' pokeball tile is an interaction target, not passable
        assert!(map.is_walkable(2, 3));
        assert!(!map.is_walkable(0, 0));
        assert!(!map.is_walkable(1, 2)); // 'N' NPC tile blocks movement (face + A instead)
        assert!(map.is_walkable(2, 2)); // '~' grass is walkable
        assert!(!map.is_walkable(0, 2)); // '#' wall is blocked
        assert!(map.warp_at((2, 3)));
        assert!(!map.warp_at((1, 1)));

        // Missing grid -> None, never panic.
        assert!(RedMap::from_map_data(&json!({"success": false})).is_none());
        assert!(RedMap::from_map_data(&json!({"grid": []})).is_none());
    }

    #[test]
    fn red_pilot_door_warp_outward_direction() {
        let map = grid_map(
            &[
                "#####",
                "#...#",
                "#...#",
                "##D##",
            ],
            (2, 3),
        );
        assert_eq!(outward_direction(&map, (2, 3)), Some(Button::Down));
        assert_eq!(outward_direction(&map, (2, 0)), Some(Button::Up));
        assert_eq!(outward_direction(&map, (0, 2)), Some(Button::Left));
        assert_eq!(outward_direction(&map, (4, 2)), Some(Button::Right));
        assert_eq!(outward_direction(&map, (2, 2)), None);
        // outward first, then the remaining blocked directions
        assert_eq!(
            warp_retry_directions(&map, (2, 3)),
            vec![Button::Down, Button::Left, Button::Right]
        );
    }
}
