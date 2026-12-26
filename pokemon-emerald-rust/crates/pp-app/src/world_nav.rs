//! Generalized Dynamic Porymap A* + Online Discovered World Graph (`DynamicWorldGraph`).
//! ZERO hardcoded map graphs, ZERO hardcoded coordinates, ZERO hardcoded NPC/item names.

use pp_types::Button;
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

#[derive(Debug, Clone)]
pub struct WarpInfo {
    pub x: i32,
    pub y: i32,
    pub dest_map: String,
}

#[derive(Debug, Clone)]
pub struct ObjInfo {
    pub x: i32,
    pub y: i32,
    pub graphics_id: String,
    pub movement_type: String,
    pub trainer_type: String,
    pub range_x: i32,
    pub range_y: i32,
}

#[derive(Debug, Clone)]
pub struct ConnInfo {
    pub direction: String,
    pub map: String,
    /// Porymap connection offset in metatiles (x for north/south,
    /// y for east/west). Zero when unknown (e.g. visual/SLAM fallback).
    pub offset: i32,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct LiveMapData {
    pub location: String,
    pub map_key: String,
    pub player: (i32, i32),
    pub grid: Vec<Vec<char>>,
    pub width: i32,
    pub height: i32,
    pub warps: Vec<WarpInfo>,
    pub objects: Vec<ObjInfo>,
    pub connections: Vec<ConnInfo>,
    pub has_puzzle_tiles: bool,
}

impl LiveMapData {
    /// Canonicalize any map/location string (`"LITTLEROOT TOWN BRENDANS HOUSE 2F"` or
    /// `"MAP_LITTLEROOT_TOWN_BRENDANS_HOUSE_2F"`) into a uniform uppercase alphanumeric key.
    pub fn canonical_key(raw: &str) -> String {
        let up = raw.trim().to_ascii_uppercase();
        if up.starts_with("__UNEXPLORED_") || up == "__EXIT__" {
            return up;
        }
        let trimmed = up.strip_prefix("MAP_").unwrap_or(&up);
        let mut key: String = trimmed
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        if let Some(stripped) = key.strip_suffix("ALT") {
            key = stripped.to_string();
        }
        key
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        if !v.get("success").and_then(|s| s.as_bool()).unwrap_or(false) {
            return None;
        }
        let location = v.get("location")?.as_str()?.to_string();
        let map_key = Self::canonical_key(&location);
        let px = v.get("player")?.get("x")?.as_i64()? as i32;
        let py = v.get("player")?.get("y")?.as_i64()? as i32;
        let grid_arr = v.get("grid")?.as_array()?;
        let grid: Vec<Vec<char>> = grid_arr
            .iter()
            .filter_map(|r| r.as_str().map(|s| s.chars().collect()))
            .collect();
        let height = grid.len() as i32;
        let width = grid.first().map(|r| r.len() as i32).unwrap_or(0);
        if width <= 0 || height <= 0 {
            return None;
        }
        let warps = v
            .get("warps")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    // A warp event on a non-warp metatile behavior never triggers
                    // in the game (Lavaridge Gym has 4 such decoys per floor).
                    // Keep them out of the warp candidates / warp_set entirely.
                    .filter(|w| w.get("triggerable").and_then(|v| v.as_bool()) != Some(false))
                    .filter_map(|w| {
                        Some(WarpInfo {
                            x: w.get("x")?.as_i64()? as i32,
                            y: w.get("y")?.as_i64()? as i32,
                            dest_map: w.get("dest_map")?.as_str()?.to_string(),
                        })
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
                        Some(ObjInfo {
                            x: o.get("x")?.as_i64()? as i32,
                            y: o.get("y")?.as_i64()? as i32,
                            graphics_id: o
                                .get("graphics_id")
                                .and_then(|g| g.as_str())
                                .unwrap_or("")
                                .to_string(),
                            movement_type: movement_type_name(o.get("movement_type")),
                            trainer_type: o
                                .get("trainer_type")
                                .and_then(|t| t.as_str())
                                .unwrap_or("")
                                .to_string(),
                            range_x: o
                                .get("movement_range_x")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0) as i32,
                            range_y: o
                                .get("movement_range_y")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0) as i32,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let connections = v
            .get("connections")
            .and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|c| {
                        Some(ConnInfo {
                            direction: c.get("direction")?.as_str()?.to_string(),
                            map: c.get("map")?.as_str()?.to_string(),
                            offset: c.get("offset").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let has_puzzle_tiles = grid.iter().flatten().any(|&c| c == '*');
        Some(Self {
            location,
            map_key,
            player: (px, py),
            grid,
            width,
            height,
            warps,
            objects,
            connections,
            has_puzzle_tiles,
        })
    }

    /// Fallback parser for `st["map"]["visual_map"]` when `/mcp/get_map_data` lacks a Porymap grid (e.g. `Map_11_01`).
    pub fn from_visual_map(state: &Value) -> Option<Self> {
        let location = state
            .get("player")?
            .get("location")?
            .as_str()?
            .trim()
            .to_string();
        if location.is_empty() {
            return None;
        }
        let map_key = Self::canonical_key(&location);
        let vm = state.get("map")?.get("visual_map")?.as_str()?;
        let mut grid: Vec<Vec<char>> = Vec::new();
        let mut player: Option<(i32, i32)> = None;
        let mut warps: Vec<WarpInfo> = Vec::new();
        for (y, line) in vm.lines().enumerate() {
            let row: Vec<char> = line
                .split_whitespace()
                .filter_map(|tok| tok.chars().next())
                .collect();
            if row.is_empty() {
                continue;
            }
            for (x, &ch) in row.iter().enumerate() {
                if ch == 'P' {
                    player = Some((x as i32, y as i32));
                } else if matches!(ch, 'S' | 'D') {
                    warps.push(WarpInfo {
                        x: x as i32,
                        y: y as i32,
                        dest_map: "__EXIT__".to_string(),
                    });
                }
            }
            grid.push(row);
        }
        let height = grid.len() as i32;
        let width = grid.first().map(|r| r.len() as i32).unwrap_or(0);
        let player = player?;
        if width <= 0 || height <= 0 {
            return None;
        }
        let has_walkable_nbr = [(0, 1), (0, -1), (1, 0), (-1, 0)]
            .into_iter()
            .any(|(dx, dy)| {
                let (nx, ny) = (player.0 + dx, player.1 + dy);
                nx >= 0
                    && ny >= 0
                    && nx < width
                    && ny < height
                    && Self::is_walkable_tile(grid[ny as usize][nx as usize])
            });
        if !has_walkable_nbr {
            return None;
        }
        let has_puzzle_tiles = grid.iter().flatten().any(|&c| c == '*');
        let mut out = Self {
            location,
            map_key,
            player,
            grid,
            width,
            height,
            warps,
            objects: Vec::new(),
            connections: Vec::new(),
            has_puzzle_tiles,
        };
        if out.warps.is_empty() {
            let empty = HashSet::new();
            let mut best: Option<(i32, i32, i32)> = None;
            for y in 0..out.height {
                for x in 0..out.width {
                    if (x, y) != out.player
                        && out.cell(x, y).is_some_and(Self::is_walkable_tile)
                        && astar_exact(&out, (x, y), &empty, false).is_some()
                    {
                        let dx = (x - out.player.0).abs();
                        if best.is_none_or(|(by, bdx, _)| (y, -dx) > (by, -bdx)) {
                            best = Some((y, dx, x));
                        }
                    }
                }
            }
            if let Some((by, _, bx)) = best {
                out.warps.push(WarpInfo {
                    x: bx,
                    y: by,
                    dest_map: "__EXIT__".to_string(),
                });
            }
        }
        Some(out)
    }

    pub fn cell(&self, x: i32, y: i32) -> Option<char> {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        self.grid.get(y as usize)?.get(x as usize).copied()
    }

    pub fn is_walkable_tile(ch: char) -> bool {
        matches!(
            ch,
            '.' | '~' | 'D' | 'S' | '&' | 'P' | 'I' | 'N' | '^' | '*'
        )
    }

    pub fn max_walkable_y(&self) -> i32 {
        let mut best = None;
        for y in 0..self.height {
            if (0..self.width).any(|x| self.cell(x, y).is_some_and(Self::is_walkable_tile)) {
                best = Some(y);
            }
        }
        best.unwrap_or(self.height - 2)
    }

    #[allow(dead_code)]
    pub fn is_walkable_with_surf(ch: char, can_surf: bool) -> bool {
        Self::is_walkable_tile(ch) || (can_surf && ch == 'W')
    }

    /// True if this indoor map is a trainer arena (Gym/Hideout/Puzzle room with >= 2 trainers or puzzle tiles and zero tall grass).
    pub fn is_trainer_arena(&self) -> bool {
        self.connections.is_empty()
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && (self
                .objects
                .iter()
                .filter(|o| !o.trainer_type.is_empty() && o.trainer_type != "TRAINER_TYPE_NONE")
                .count()
                >= 2
                || (self.has_puzzle_tiles && !self.has_service_counter()))
    }

    /// True if `o` is a static HM or field blocker (Cuttable Tree, Breakable Rock, Strength Boulder, Berry Tree, Kecleon, Sudowoodo).
    pub fn is_hm_or_static_blocker(o: &ObjInfo) -> bool {
        o.graphics_id.contains("CUTTABLE_TREE")
            || o.graphics_id.contains("BREAKABLE_ROCK")
            || o.graphics_id.contains("PUSHABLE_BOULDER")
            || o.graphics_id.contains("BERRY_TREE")
            || o.graphics_id.contains("KECLEON")
            || o.graphics_id.contains("SUDOWOODO")
    }

    /// Bitmask of unlockable HM/KeyItem field gates (`0` for berry trees / non-HM static blockers).
    /// bit 0 = Cut, bit 1 = Rock Smash, bit 2 = Strength, bit 3 = Devon Scope (Kecleon).
    pub fn hm_gate_mask(o: &ObjInfo) -> u8 {
        if o.graphics_id.contains("CUTTABLE_TREE") {
            1 << 0
        } else if o.graphics_id.contains("BREAKABLE_ROCK") {
            1 << 1
        } else if o.graphics_id.contains("PUSHABLE_BOULDER") {
            1 << 2
        } else if o.graphics_id.contains("KECLEON") {
            1 << 3
        } else {
            0
        }
    }

    /// True if `o` is a moving/wandering/patrolling NPC.
    pub fn is_wandering_npc(o: &ObjInfo) -> bool {
        o.movement_type.contains("WANDER")
            || o.movement_type.contains("WALK")
            || o.movement_type.contains("RUN")
            || o.movement_type.contains("COPY_PLAYER")
            || o.movement_type.contains("JOG")
    }

    /// The character behind `key` walks a fixed loop, so whoever stands at its
    /// template tile right now may be someone else.
    pub fn is_patrolling_key(&self, key: &str) -> bool {
        self.objects.iter().any(|o| {
            o.movement_type.contains("WALK_SEQUENCE")
                && DynamicWorldGraph::obj_key(&self.map_key, o) == key
        })
    }

    /// True if `(x, y)` lies inside any wandering/patrolling NPC's patrol bounding box.
    pub fn is_inside_wandering_npc_box(&self, x: i32, y: i32) -> bool {
        self.objects.iter().any(|o| {
            !o.graphics_id.contains("VAR_")
                && Self::is_wandering_npc(o)
                && (x - o.x).abs() <= o.range_x.max(1)
                && (y - o.y).abs() <= o.range_y.max(1)
        })
    }

    /// ALL solid static/stationary obstacles for A* (`obj_set`): includes ALL 6 HM/static blockers + stationary NPCs + trainers + pickups.
    pub fn solid_obstacles(&self) -> Vec<&ObjInfo> {
        let var_count = self
            .objects
            .iter()
            .filter(|o| o.graphics_id.contains("VAR_"))
            .count();
        self.objects
            .iter()
            // Runtime save-block scans can leave ghost objects with numeric
            // (non-Porymap) movement types. They are not reliable collision
            // geometry; treating them as solid can seal a whole corridor.
            // A rock, tree or boulder is identified by its graphics, so it is
            // solid even when its movement type arrives as a number.
            .filter(|o| {
                !o.movement_type.trim().is_empty() || Self::is_hm_or_static_blocker(o)
            })
            .filter(|o| !(var_count >= 4 && o.graphics_id.contains("VAR_")))
            .filter(|o| Self::is_hm_or_static_blocker(o) || !Self::is_wandering_npc(o))
            .collect()
    }

    /// Interactable targets ONLY: excludes `VAR_*` decoration templates AND static HM/field blockers (unless HM-ready).
    pub fn real_objects(&self) -> Vec<&ObjInfo> {
        let var_count = self
            .objects
            .iter()
            .filter(|o| o.graphics_id.contains("VAR_"))
            .count();
        self.objects
            .iter()
            .filter(|o| {
                !(var_count >= 4 && o.graphics_id.contains("VAR_"))
                    && !Self::is_hm_or_static_blocker(o)
            })
            .collect()
    }

    /// True if `o` is a stationary attendant standing directly behind a horizontal `'#'` service counter.
    pub fn is_north_counter_attendant(&self, o: &ObjInfo) -> bool {
        let is_visual = matches!(o.movement_type.as_str(), "VISUAL_OBJ" | "VISUAL_LIVE_NPC");
        // Trainers can stand behind counter-like wall geometry (gym trainers
        // are a common case). They are never healing/shop attendants. Visual
        // runtime objects keep the historical fallback because their
        // trainer_type is not authoritative.
        let is_real_trainer =
            o.trainer_type.starts_with("TRAINER_TYPE_") && o.trainer_type != "TRAINER_TYPE_NONE";
        if (is_real_trainer && !is_visual)
            || o.movement_type.contains("WANDER")
            || o.graphics_id.contains("ITEM_BALL")
            || o.graphics_id.contains("BAG")
            || Self::is_shop_employee(o)
        {
            return false;
        }
        let role_ok = o.movement_type == "MOVEMENT_TYPE_FACE_DOWN"
            || (is_visual && !self.is_shop_counter_attendant(o));
        if !role_ok || o.y < 1 || o.y > self.max_walkable_y() / 2 {
            return false;
        }
        if is_visual && (o.y > 4 || self.cell(o.x, o.y - 1).is_some_and(Self::is_walkable_tile)) {
            return false;
        }
        let counter_ok = [-1, 0, 1].into_iter().all(|dx| {
            if is_visual {
                self.cell(o.x + dx, o.y + 1) == Some('#')
            } else {
                self.cell(o.x + dx, o.y + 1)
                    .is_some_and(|c| !Self::is_walkable_tile(c))
            }
        });
        counter_ok
            && self
                .cell(o.x, o.y + 2)
                .is_some_and(|c| Self::is_walkable_tile(c) || c == 'N')
    }

    /// Shop staff wear their own sprite class. Some stand behind a horizontal
    /// counter exactly like a nurse, so geometry alone cannot tell them apart.
    fn is_shop_employee(o: &ObjInfo) -> bool {
        o.graphics_id.contains("MART_EMPLOYEE")
    }

    /// True if `o` is a stationary shop clerk standing behind a corner/vertical service counter (e.g. Poke Mart).
    pub fn is_shop_counter_attendant(&self, o: &ObjInfo) -> bool {
        let is_visual = matches!(o.movement_type.as_str(), "VISUAL_OBJ" | "VISUAL_LIVE_NPC");
        let is_real_trainer =
            o.trainer_type.starts_with("TRAINER_TYPE_") && o.trainer_type != "TRAINER_TYPE_NONE";
        if (is_real_trainer && !is_visual) || o.movement_type.contains("WANDER") {
            return false;
        }
        // Runtime object scans can occasionally place a false object on a
        // wall/counter tile. A real clerk must stand on a walkable (or NPC-
        // marked) tile; otherwise wall geometry alone can mint a fake shop.
        if !self
            .cell(o.x, o.y)
            .is_some_and(|c| Self::is_walkable_tile(c) || c == 'N')
        {
            return false;
        }
        if Self::is_shop_employee(o) && o.movement_type == "MOVEMENT_TYPE_FACE_DOWN" {
            return self
                .cell(o.x, o.y + 1)
                .is_some_and(|c| !Self::is_walkable_tile(c))
                && self
                    .cell(o.x, o.y + 2)
                    .is_some_and(|c| Self::is_walkable_tile(c) || c == 'N');
        }
        let role_ok = o.movement_type == "MOVEMENT_TYPE_FACE_RIGHT" || is_visual;
        if !role_ok {
            return false;
        }
        if is_visual {
            self.cell(o.x + 1, o.y) == Some('#')
                && self.cell(o.x, o.y + 1) == Some('#')
                && !self.cell(o.x - 1, o.y).is_some_and(Self::is_walkable_tile)
                && !self.cell(o.x, o.y - 1).is_some_and(Self::is_walkable_tile)
                && self.cell(o.x + 2, o.y).is_some_and(Self::is_walkable_tile)
        } else {
            self.cell(o.x + 1, o.y)
                .is_some_and(|c| !Self::is_walkable_tile(c))
                && self
                    .cell(o.x, o.y + 1)
                    .is_some_and(|c| !Self::is_walkable_tile(c))
        }
    }

    /// True if this indoor map is a ground-floor shop counter facility (e.g. Poke Mart).
    pub fn has_shop_counter(&self) -> bool {
        let exit_y = self.max_walkable_y() - 1;
        self.connections.is_empty()
            && (self.width * self.height) <= 300
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && self
                .objects
                .iter()
                .any(|o| self.is_shop_counter_attendant(o))
            && self.warps.iter().any(|w| w.y >= exit_y)
    }

    /// True if this indoor map contains a service counter (healing center or shop).
    pub fn has_service_counter(&self) -> bool {
        self.connections.is_empty()
            && (self.width * self.height) <= 300
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && (self
                .objects
                .iter()
                .any(|o| self.is_north_counter_attendant(o))
                || self.has_shop_counter())
    }

    /// True if this is a ground-floor healing service facility (e.g. Pokemon Center 1F) with a bottom-border exit.
    pub fn is_ground_service_facility(&self) -> bool {
        let exit_y = self.max_walkable_y() - 1;
        self.connections.is_empty()
            && (self.width * self.height) <= 300
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && self
                .objects
                .iter()
                .any(|o| self.is_north_counter_attendant(o))
            && self.warps.iter().any(|w| w.y >= exit_y)
    }

    /// Set of all warp/door coordinates on this map (warp origins and `'D'`/`'S'` cells).
    pub fn warp_tile_set(&self) -> HashSet<(i32, i32)> {
        let mut set: HashSet<(i32, i32)> = self.warps.iter().map(|w| (w.x, w.y)).collect();
        for y in 0..self.height {
            for x in 0..self.width {
                if matches!(self.cell(x, y), Some('D' | 'S')) {
                    set.insert((x, y));
                }
            }
        }
        set
    }
}

#[derive(Copy, Clone, PartialEq)]
struct Node {
    f: f32,
    g: f32,
    x: i32,
    y: i32,
    /// Elevation of the walker; 0 on maps with a single level.
    e: u8,
}

impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f.partial_cmp(&self.f).unwrap_or(Ordering::Equal)
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn passable(sym: char, dx: i32, dy: i32, is_goal: bool) -> bool {
    if is_goal && LiveMapData::is_walkable_tile(sym) {
        return true;
    }
    if LiveMapData::is_walkable_tile(sym) {
        return true;
    }
    (sym == '↓' && dy == 1)
        || (sym == '←' && dx == -1)
        || (sym == '→' && dx == 1)
        || (sym == '↑' && dy == -1)
}

/// Ego-Corridor + Local A* returning sequence of `Button`s from `map.player` to `goal` (or closest reachable).
#[allow(dead_code)]
pub fn astar_path(
    map: &LiveMapData,
    goal: (i32, i32),
    blocked: &HashSet<(String, i32, i32)>,
    avoid_grass: bool,
) -> Vec<Button> {
    astar_path_field(map, goal, blocked, avoid_grass, None, None)
}

/// 5-Group Pull/Push Potential-Field A*: includes Group 3 radial NPC/trainer/grass repulsion + Group 5 visit_heat repulsion
/// and unconditional directed `blocked_moves` (e.g. one-sided escalator railings).
/// A floor switch rebuilds the walls, so a path that crosses one is not the planned path
/// any more a step later: the pilot walked over two of them forty times in one gym. High,
/// not forbidden, because a switch can be the only way through.
const SWITCH_CROSS_COST: f32 = 40.0;

/// Step between two elevations, which the game refuses. Any real way round is cheaper; a
/// goal that seems reachable only like this stays a candidate, as before.
const LEVEL_CROSS_COST: f32 = 400.0;

/// The search without tables by tile. It allows a start outside the drawn map, as when the
/// player steps over a border, and is what the faster one is tested against.
fn astar_path_reference(
    map: &LiveMapData,
    goal: (i32, i32),
    blocked: &HashSet<(String, i32, i32)>,
    avoid_grass: bool,
    visit_heat: Option<&HashMap<(String, i32, i32), f32>>,
    blocked_moves: Option<&HashSet<(String, i32, i32, i32, i32)>>,
) -> Vec<Button> {
    let (sx, sy) = map.player;
    let gx = goal.0.clamp(0, map.width - 1);
    let gy = goal.1.clamp(0, map.height - 1);
    if (sx, sy) == (gx, gy) {
        return vec![];
    }

    let mut warp_set: HashSet<(i32, i32)> = map
        .warps
        .iter()
        .flat_map(|w| [(w.x, w.y), resolve_warp_tile(map, w.x, w.y).0])
        .filter(|&p| p != (sx, sy) && p != (gx, gy))
        .collect();
    // Border warps shifted onto extended edges leave 'D'/'S' tiles inside map.grid; penalize stepping onto them unintentionally,
    // except a doorway 'D' mat directly adjacent to a 'D' goal (which is the entry tile for that door).
    let goal_is_door = map.cell(gx, gy) == Some('D');
    for y in 0..map.height {
        for x in 0..map.width {
            if matches!(map.cell(x, y), Some('D' | 'S'))
                && (x, y) != (sx, sy)
                && (x, y) != (gx, gy)
                && !(goal_is_door
                    && map.cell(x, y) == Some('D')
                    && (x - gx).abs() + (y - gy).abs() == 1)
            {
                warp_set.insert((x, y));
            }
        }
    }
    let real_objs = map.real_objects();
    let solid_objs = map.solid_obstacles();
    let obj_set: HashSet<(i32, i32)> = solid_objs
        .iter()
        .map(|o| (o.x, o.y))
        .filter(|&p| {
            p != (sx, sy)
                && p != (gx, gy)
                && visit_heat.is_none_or(|vh| {
                    vh.get(&(map.map_key.clone(), p.0, p.1))
                        .copied()
                        .unwrap_or(0.0)
                        <= 0.0
                })
        })
        .collect();

    // A tile below a bridge can be reached on either level, and the way on differs, so the
    // elevation of the walker is part of the place.
    type Place = (i32, i32, u8);
    let levels = crate::elevation::current_for(&map.map_key, map.width, map.height);
    let start: Place = (
        sx,
        sy,
        levels.as_ref().map_or(0, |l| {
            crate::elevation::walker_level(&map.map_key, l.at(sx, sy))
        }),
    );
    let mut dist: HashMap<Place, f32> = HashMap::new();
    let mut prev: HashMap<Place, (Place, Button)> = HashMap::new();
    let mut pq = BinaryHeap::new();
    let h0 = ((gx - sx).abs() + (gy - sy).abs()) as f32;
    dist.insert(start, 0.0);
    pq.push(Node {
        f: h0,
        g: 0.0,
        x: sx,
        y: sy,
        e: start.2,
    });

    let mut best = start;
    let mut best_h = (gx - sx).abs() + (gy - sy).abs();

    while let Some(Node { g, x, y, e, .. }) = pq.pop() {
        if g > *dist.get(&(x, y, e)).unwrap_or(&f32::INFINITY) {
            continue;
        }
        let hd = (gx - x).abs() + (gy - y).abs();
        if hd < best_h {
            best_h = hd;
            best = (x, y, e);
        }
        if (x, y) == (gx, gy) {
            best = (x, y, e);
            break;
        }
        for (dx, dy, btn) in [
            (0, -1, Button::Up),
            (0, 1, Button::Down),
            (-1, 0, Button::Left),
            (1, 0, Button::Right),
        ] {
            let mut nx = x + dx;
            let mut ny = y + dy;
            let Some(sym) = map.cell(nx, ny) else {
                continue;
            };
            let is_g = (nx, ny) == (gx, gy);
            if !passable(sym, dx, dy, is_g) {
                continue;
            }
            if blocked_moves.is_some_and(|bm| bm.contains(&(map.map_key.clone(), x, y, nx, ny))) {
                continue;
            }
            if !is_g
                && (blocked.contains(&(map.map_key.clone(), nx, ny)) || obj_set.contains(&(nx, ny)))
            {
                continue;
            }
            if !is_g && warp_set.contains(&(nx, ny)) {
                // A warp tile triggers on entry. Crossing one on the way to a
                // different goal teleports the player away (stage_04: the path
                // to B1F warp17 at (8,6) crossed warp2 at (8,9) -> 1F (9,9)).
                // Block intermediate warps; the goal tile itself is allowed.
                continue;
            }
            let mut cost = 1.0f32;
            if sym == '*' && !is_g {
                cost += SWITCH_CROSS_COST;
            }
            if let Some(l) = &levels {
                // Doors, stairs and ledges move the player by their own rules.
                if !matches!(sym, 'D' | 'S' | '↓' | '←' | '→' | '↑')
                    && crate::elevation::refuses(e, l.at(nx, ny))
                {
                    cost += LEVEL_CROSS_COST;
                }
            }
            if avoid_grass && sym == '~' {
                cost += 6.0;
            }
            // Group 3: Radial soft repulsion from wandering NPCs & optional trainers
            for o in &real_objs {
                let d2 = (nx - o.x).pow(2) + (ny - o.y).pow(2);
                if d2 > 0 {
                    if o.movement_type.contains("WANDER") && d2 <= 4 {
                        cost += 2.5 / (d2 as f32);
                    }
                    if avoid_grass
                        && !o.trainer_type.is_empty()
                        && o.trainer_type != "TRAINER_TYPE_NONE"
                        && d2 <= 9
                    {
                        cost += 5.0 / (d2 as f32);
                    }
                }
            }
            // Group 5: Exploration & Stall Avoidance (anti-oscillation visit_heat Push)
            if let Some(heat_map) = visit_heat {
                if let Some(&h) = heat_map.get(&(map.map_key.clone(), nx, ny)) {
                    cost += 0.5 * h;
                }
            }
            if matches!(sym, '↓' | '←' | '→' | '↑') {
                nx += dx;
                ny += dy;
                if map.cell(nx, ny).is_none() {
                    continue;
                }
                if (nx, ny) != (gx, gy) && warp_set.contains(&(nx, ny)) {
                    continue;
                }
                cost += 0.5;
            }
            let ng = g + cost;
            let ne = levels
                .as_ref()
                .map_or(0, |l| crate::elevation::after_step(e, l.at(nx, ny)));
            if ng < *dist.get(&(nx, ny, ne)).unwrap_or(&f32::INFINITY) {
                dist.insert((nx, ny, ne), ng);
                prev.insert((nx, ny, ne), ((x, y, e), btn));
                let f = ng + ((gx - nx).abs() + (gy - ny).abs()) as f32;
                pq.push(Node {
                    f,
                    g: ng,
                    x: nx,
                    y: ny,
                    e: ne,
                });
            }
        }
    }

    let mut path = Vec::new();
    let mut cur = best;
    while let Some(&(p, b)) = prev.get(&cur) {
        path.push(b);
        if p == start {
            break;
        }
        cur = p;
    }
    path.reverse();
    path
}

pub fn astar_path_field(
    map: &LiveMapData,
    goal: (i32, i32),
    blocked: &HashSet<(String, i32, i32)>,
    avoid_grass: bool,
    visit_heat: Option<&HashMap<(String, i32, i32), f32>>,
    blocked_moves: Option<&HashSet<(String, i32, i32, i32, i32)>>,
) -> Vec<Button> {
    let (sx, sy) = map.player;
    if !(0..map.width).contains(&sx) || !(0..map.height).contains(&sy) {
        return astar_path_reference(map, goal, blocked, avoid_grass, visit_heat, blocked_moves);
    }
    let gx = goal.0.clamp(0, map.width - 1);
    let gy = goal.1.clamp(0, map.height - 1);
    if (sx, sy) == (gx, gy) {
        return vec![];
    }

    // The tables are asked for every neighbour of every tile, dozens of times per decision.
    // With the map's name in their keys that meant three string copies per question, and
    // half a second of planning in a city. So this map's part is laid out by tile first.
    let tiles = (map.width * map.height) as usize;
    let at = |x: i32, y: i32| (y * map.width + x) as usize;
    let inside = |x: i32, y: i32| (0..map.width).contains(&x) && (0..map.height).contains(&y);
    let mut heat = vec![0.0f32; if visit_heat.is_some() { tiles } else { 0 }];
    for ((key, x, y), h) in visit_heat.into_iter().flatten() {
        if *key == map.map_key && inside(*x, *y) {
            heat[at(*x, *y)] = *h;
        }
    }
    let mut shut = vec![false; tiles];
    for (key, x, y) in blocked {
        if *key == map.map_key && inside(*x, *y) {
            shut[at(*x, *y)] = true;
        }
    }
    let refused: HashSet<(i32, i32, i32, i32)> = blocked_moves
        .into_iter()
        .flatten()
        .filter(|m| m.0 == map.map_key)
        .map(|m| (m.1, m.2, m.3, m.4))
        .collect();

    let mut warp_set: HashSet<(i32, i32)> = map
        .warps
        .iter()
        .flat_map(|w| [(w.x, w.y), resolve_warp_tile(map, w.x, w.y).0])
        .filter(|&p| p != (sx, sy) && p != (gx, gy))
        .collect();
    // Border warps shifted onto extended edges leave 'D'/'S' tiles inside map.grid; penalize stepping onto them unintentionally,
    // except a doorway 'D' mat directly adjacent to a 'D' goal (which is the entry tile for that door).
    let goal_is_door = map.cell(gx, gy) == Some('D');
    for y in 0..map.height {
        for x in 0..map.width {
            if matches!(map.cell(x, y), Some('D' | 'S'))
                && (x, y) != (sx, sy)
                && (x, y) != (gx, gy)
                && !(goal_is_door
                    && map.cell(x, y) == Some('D')
                    && (x - gx).abs() + (y - gy).abs() == 1)
            {
                warp_set.insert((x, y));
            }
        }
    }
    let real_objs = map.real_objects();
    for o in map.solid_obstacles() {
        let p = (o.x, o.y);
        if p != (sx, sy)
            && p != (gx, gy)
            && inside(p.0, p.1)
            && heat.get(at(p.0, p.1)).is_none_or(|h| *h <= 0.0)
        {
            shut[at(p.0, p.1)] = true;
        }
    }
    let mut warp_at = vec![false; tiles];
    for (x, y) in warp_set {
        if inside(x, y) {
            warp_at[at(x, y)] = true;
        }
    }
    // People push the path away within three tiles; elsewhere there is nobody to ask.
    let mut near_someone = vec![false; tiles];
    for o in &real_objs {
        for (dx, dy) in (-3..=3).flat_map(|dx| (-3..=3).map(move |dy| (dx, dy))) {
            if inside(o.x + dx, o.y + dy) {
                near_someone[at(o.x + dx, o.y + dy)] = true;
            }
        }
    }

    // A tile below a bridge can be reached on either level, and the way on differs, so the
    // elevation of the walker is part of the place.
    type Place = (i32, i32, u8);
    let levels = crate::elevation::current_for(&map.map_key, map.width, map.height);
    let start: Place = (
        sx,
        sy,
        levels.as_ref().map_or(0, |l| {
            crate::elevation::walker_level(&map.map_key, l.at(sx, sy))
        }),
    );
    let depth = if levels.is_some() { 16 } else { 1 };
    let slot = |p: Place| p.2 as usize * tiles + at(p.0, p.1);
    let mut dist = vec![f32::INFINITY; tiles * depth];
    let mut prev: Vec<Option<(Place, Button)>> = vec![None; tiles * depth];
    let mut pq = BinaryHeap::new();
    let h0 = ((gx - sx).abs() + (gy - sy).abs()) as f32;
    dist[slot(start)] = 0.0;
    pq.push(Node {
        f: h0,
        g: 0.0,
        x: sx,
        y: sy,
        e: start.2,
    });

    let mut best = start;
    let mut best_h = (gx - sx).abs() + (gy - sy).abs();

    while let Some(Node { g, x, y, e, .. }) = pq.pop() {
        if g > dist[slot((x, y, e))] {
            continue;
        }
        let hd = (gx - x).abs() + (gy - y).abs();
        if hd < best_h {
            best_h = hd;
            best = (x, y, e);
        }
        if (x, y) == (gx, gy) {
            best = (x, y, e);
            break;
        }
        for (dx, dy, btn) in [
            (0, -1, Button::Up),
            (0, 1, Button::Down),
            (-1, 0, Button::Left),
            (1, 0, Button::Right),
        ] {
            let mut nx = x + dx;
            let mut ny = y + dy;
            let Some(sym) = map.cell(nx, ny) else {
                continue;
            };
            let is_g = (nx, ny) == (gx, gy);
            if !passable(sym, dx, dy, is_g) {
                continue;
            }
            if !refused.is_empty() && refused.contains(&(x, y, nx, ny)) {
                continue;
            }
            if !is_g && shut[at(nx, ny)] {
                continue;
            }
            if !is_g && warp_at[at(nx, ny)] {
                // A warp tile triggers on entry. Crossing one on the way to a
                // different goal teleports the player away (stage_04: the path
                // to B1F warp17 at (8,6) crossed warp2 at (8,9) -> 1F (9,9)).
                // Block intermediate warps; the goal tile itself is allowed.
                continue;
            }
            let mut cost = 1.0f32;
            if sym == '*' && !is_g {
                cost += SWITCH_CROSS_COST;
            }
            if let Some(l) = &levels {
                // Doors, stairs and ledges move the player by their own rules.
                if !matches!(sym, 'D' | 'S' | '↓' | '←' | '→' | '↑')
                    && crate::elevation::refuses(e, l.at(nx, ny))
                {
                    cost += LEVEL_CROSS_COST;
                }
            }
            if avoid_grass && sym == '~' {
                cost += 6.0;
            }
            // Group 3: Radial soft repulsion from wandering NPCs & optional trainers
            for o in real_objs.iter().filter(|_| near_someone[at(nx, ny)]) {
                let d2 = (nx - o.x).pow(2) + (ny - o.y).pow(2);
                if d2 > 0 {
                    if o.movement_type.contains("WANDER") && d2 <= 4 {
                        cost += 2.5 / (d2 as f32);
                    }
                    if avoid_grass
                        && !o.trainer_type.is_empty()
                        && o.trainer_type != "TRAINER_TYPE_NONE"
                        && d2 <= 9
                    {
                        cost += 5.0 / (d2 as f32);
                    }
                }
            }
            // Group 5: Exploration & Stall Avoidance (anti-oscillation visit_heat Push)
            if let Some(&h) = heat.get(at(nx, ny)) {
                cost += 0.5 * h;
            }
            if matches!(sym, '↓' | '←' | '→' | '↑') {
                nx += dx;
                ny += dy;
                if map.cell(nx, ny).is_none() {
                    continue;
                }
                if (nx, ny) != (gx, gy) && warp_at[at(nx, ny)] {
                    continue;
                }
                cost += 0.5;
            }
            let ng = g + cost;
            let ne = levels
                .as_ref()
                .map_or(0, |l| crate::elevation::after_step(e, l.at(nx, ny)));
            let next = slot((nx, ny, ne));
            if ng < dist[next] {
                dist[next] = ng;
                prev[next] = Some(((x, y, e), btn));
                let f = ng + ((gx - nx).abs() + (gy - ny).abs()) as f32;
                pq.push(Node {
                    f,
                    g: ng,
                    x: nx,
                    y: ny,
                    e: ne,
                });
            }
        }
    }

    let mut path = Vec::new();
    let mut cur = best;
    while let Some((p, b)) = prev[slot(cur)] {
        path.push(b);
        if p == start {
            break;
        }
        cur = p;
    }
    path.reverse();
    path
}

/// Exact-goal A* returning `Some(path)` ONLY if `(gx, gy)` is actually reachable from `map.player`.
pub fn astar_exact(
    map: &LiveMapData,
    goal: (i32, i32),
    blocked: &HashSet<(String, i32, i32)>,
    avoid_grass: bool,
) -> Option<Vec<Button>> {
    astar_exact_field(map, goal, blocked, avoid_grass, None, None)
}

/// Exact-goal Pull/Push Potential-Field A*.
pub fn astar_exact_field(
    map: &LiveMapData,
    goal: (i32, i32),
    blocked: &HashSet<(String, i32, i32)>,
    avoid_grass: bool,
    visit_heat: Option<&HashMap<(String, i32, i32), f32>>,
    blocked_moves: Option<&HashSet<(String, i32, i32, i32, i32)>>,
) -> Option<Vec<Button>> {
    let gx = goal.0.clamp(0, map.width - 1);
    let gy = goal.1.clamp(0, map.height - 1);
    if map.player == (gx, gy) {
        return Some(vec![]);
    }
    let path = astar_path_field(
        map,
        (gx, gy),
        blocked,
        avoid_grass,
        visit_heat,
        blocked_moves,
    );
    if path.is_empty() {
        return None;
    }
    // Verify that `path` actually arrives at `(gx, gy)` by replaying displacements (with ledge jumps)
    let (mut cx, mut cy) = map.player;
    for btn in &path {
        let (dx, dy) = match btn {
            Button::Up => (0, -1),
            Button::Down => (0, 1),
            Button::Left => (-1, 0),
            Button::Right => (1, 0),
            _ => (0, 0),
        };
        cx += dx;
        cy += dy;
        if let Some(sym) = map.cell(cx, cy) {
            if matches!(sym, '↓' | '←' | '→' | '↑') {
                cx += dx;
                cy += dy;
            }
        }
    }
    if (cx, cy) == (gx, gy) {
        Some(path)
    } else {
        None
    }
}

/// Movement types reach us as names or, for objects rebuilt from RAM, as raw
/// numbers. Only the fixed walking loops (0x1D..=0x34) are named here: their
/// owner is never where the template says, which matters for talking to them.
fn movement_type_name(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(n) if n.as_u64().is_some_and(|n| (0x1D..=0x34).contains(&n)) => {
            "MOVEMENT_TYPE_WALK_SEQUENCE".into()
        }
        _ => String::new(),
    }
}

/// General Porymap warp geometry: if `(wx, wy)` is walkable, walk there; else walk to adjacent walkable tile + step toward warp.
pub fn resolve_warp_tile(map: &LiveMapData, wx: i32, wy: i32) -> ((i32, i32), Option<Button>) {
    if map.cell(wx, wy + 1) == Some('S') {
        return ((wx, wy + 1), Some(Button::Up));
    }
    if map
        .cell(wx, wy)
        .is_some_and(|c| !LiveMapData::is_walkable_tile(c))
        || map.cell(wx, wy) == Some('D')
    {
        if map.cell(wx - 1, wy) == Some('S') {
            return ((wx - 1, wy), Some(Button::Right));
        }
        if map.cell(wx + 1, wy) == Some('S') {
            return ((wx + 1, wy), Some(Button::Left));
        }
    }
    if map.cell(wx, wy - 1) == Some('S')
        && map
            .cell(wx, wy + 1)
            .is_none_or(|c| !LiveMapData::is_walkable_tile(c))
    {
        return ((wx, wy - 1), Some(Button::Down));
    }
    let has_walkable_nbr = [(0, 1), (0, -1), (1, 0), (-1, 0)]
        .into_iter()
        .any(|(dx, dy)| {
            map.cell(wx + dx, wy + dy)
                .is_some_and(LiveMapData::is_walkable_tile)
        });
    if map.cell(wx, wy).is_some_and(LiveMapData::is_walkable_tile)
        && (has_walkable_nbr || map.player == (wx, wy))
    {
        let push = if wy == map.height - 1
            || (matches!(map.cell(wx, wy + 1), None | Some('#') | Some('?'))
                && (map
                    .cell(wx, wy - 1)
                    .is_some_and(LiveMapData::is_walkable_tile)
                    || (wy >= map.height - 2
                        && map.height >= 4
                        && !map
                            .cell(wx - 1, wy)
                            .is_some_and(LiveMapData::is_walkable_tile)
                        && !map
                            .cell(wx + 1, wy)
                            .is_some_and(LiveMapData::is_walkable_tile))))
        {
            Some(Button::Down)
        } else if wy == 0
            || (matches!(map.cell(wx, wy - 1), None | Some('#') | Some('?'))
                && map
                    .cell(wx, wy + 1)
                    .is_some_and(LiveMapData::is_walkable_tile))
        {
            Some(Button::Up)
        } else if wx == map.width - 1
            || (matches!(map.cell(wx + 1, wy), None | Some('#') | Some('?'))
                && map
                    .cell(wx - 1, wy)
                    .is_some_and(LiveMapData::is_walkable_tile))
        {
            Some(Button::Right)
        } else if wx == 0
            || (matches!(map.cell(wx - 1, wy), None | Some('#') | Some('?'))
                && map
                    .cell(wx + 1, wy)
                    .is_some_and(LiveMapData::is_walkable_tile))
        {
            Some(Button::Left)
        } else if wx >= map.width / 2
            && (map.cell(wx + 1, wy) == Some('#') || map.cell(wx + 1, wy).is_none())
        {
            Some(Button::Right)
        } else if wx < map.width / 2
            && (map.cell(wx - 1, wy) == Some('#') || map.cell(wx - 1, wy).is_none())
        {
            Some(Button::Left)
        } else {
            Some(Button::Down)
        };
        return ((wx, wy), push);
    }
    let push_toward = |sx: i32, sy: i32| -> Option<Button> {
        if sy > wy {
            Some(Button::Up)
        } else if sy < wy {
            Some(Button::Down)
        } else if sx > wx {
            Some(Button::Left)
        } else {
            Some(Button::Right)
        }
    };
    for want in ['S', 'D'] {
        for (dx, dy) in [
            (0, 1),
            (0, -1),
            (-1, 0),
            (1, 0),
            (1, 1),
            (-1, 1),
            (1, -1),
            (-1, -1),
        ] {
            let (sx, sy) = (wx + dx, wy + dy);
            let has_nbr = want == 'S'
                || [(0, 1), (0, -1), (-1, 0), (1, 0)]
                    .into_iter()
                    .any(|(cx, cy)| {
                        map.cell(sx + cx, sy + cy)
                            .is_some_and(LiveMapData::is_walkable_tile)
                    });
            if map.cell(sx, sy) == Some(want) && has_nbr {
                return ((sx, sy), push_toward(sx, sy));
            }
        }
    }
    for (dx, dy, push) in [
        (0, 1, Button::Up),
        (0, -1, Button::Down),
        (-1, 0, Button::Right),
        (1, 0, Button::Left),
    ] {
        if map
            .cell(wx + dx, wy + dy)
            .is_some_and(LiveMapData::is_walkable_tile)
        {
            return ((wx + dx, wy + dy), Some(push));
        }
    }
    ((wx, wy), None)
}

/// Find walkable border tile along `dir` ("up"/"down"/"left"/"right") closest to midpoint of `cands` (tie-break: player).
pub fn find_border_to_filtered(
    map: &LiveMapData,
    dir: &str,
    blocked: &HashSet<(String, i32, i32)>,
    blocked_border: &HashSet<(String, i32, i32)>,
) -> Option<((i32, i32), Button)> {
    find_border_to_impl(map, dir, None, blocked, blocked_border)
}

/// Connection-aware border search. `offset` is the Porymap connection offset:
/// x for north/south, y for east/west. The connected map starts at this
/// coordinate, so border tiles near it are the ones that actually transition.
pub fn find_border_to_offset_filtered(
    map: &LiveMapData,
    dir: &str,
    offset: i32,
    blocked: &HashSet<(String, i32, i32)>,
    blocked_border: &HashSet<(String, i32, i32)>,
) -> Option<((i32, i32), Button)> {
    find_border_to_impl(map, dir, Some(offset), blocked, blocked_border)
}

fn find_border_to_impl(
    map: &LiveMapData,
    dir: &str,
    connection_offset: Option<i32>,
    blocked: &HashSet<(String, i32, i32)>,
    blocked_border: &HashSet<(String, i32, i32)>,
) -> Option<((i32, i32), Button)> {
    let mut cands: Vec<(i32, i32)> = Vec::new();
    let btn = match dir.to_ascii_lowercase().as_str() {
        "up" | "north" => {
            for x in 0..map.width {
                if map.cell(x, 0).is_some_and(LiveMapData::is_walkable_tile) {
                    cands.push((x, 0));
                }
            }
            Button::Up
        }
        "down" | "south" => {
            let y = map.height - 1;
            for x in 0..map.width {
                if map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile) {
                    cands.push((x, y));
                }
            }
            Button::Down
        }
        "left" | "west" => {
            for y in 0..map.height {
                if map.cell(0, y).is_some_and(LiveMapData::is_walkable_tile) {
                    cands.push((0, y));
                }
            }
            Button::Left
        }
        "right" | "east" => {
            let x = map.width - 1;
            for y in 0..map.height {
                if map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile) {
                    cands.push((x, y));
                }
            }
            Button::Right
        }
        _ => return None,
    };
    let (anchor_x, anchor_y) = if let Some(off) = connection_offset {
        match dir.to_ascii_lowercase().as_str() {
            "up" | "north" => (off.clamp(0, map.width - 1), 0),
            "down" | "south" => (off.clamp(0, map.width - 1), map.height - 1),
            "left" | "west" => (0, off.clamp(0, map.height - 1)),
            "right" | "east" => (map.width - 1, off.clamp(0, map.height - 1)),
            _ => return None,
        }
    } else {
        (
            cands.iter().map(|c| c.0).sum::<i32>() / (cands.len().max(1) as i32),
            cands.iter().map(|c| c.1).sum::<i32>() / (cands.len().max(1) as i32),
        )
    };
    let mut filtered: Vec<(i32, i32)> = cands
        .into_iter()
        .filter(|&(x, y)| {
            !blocked.contains(&(map.map_key.clone(), x, y))
                && !blocked_border.contains(&(map.map_key.clone(), x, y))
        })
        .collect();
    filtered.sort_by_key(|&(x, y)| {
        ((x - anchor_x).abs() + (y - anchor_y).abs()) * 4
            + (x - map.player.0).abs()
            + (y - map.player.1).abs()
    });
    for &(x, y) in &filtered {
        if astar_exact_field(map, (x, y), blocked, false, None, None).is_some() {
            return Some(((x, y), btn));
        }
    }
    if !blocked.is_empty() {
        let empty = HashSet::new();
        for &(x, y) in &filtered {
            if astar_exact_field(map, (x, y), &empty, false, None, None).is_some() {
                return Some(((x, y), btn));
            }
        }
    }
    None
}

pub fn find_border_to(
    map: &LiveMapData,
    dir: &str,
    blocked: &HashSet<(String, i32, i32)>,
) -> Option<((i32, i32), Button)> {
    let empty = HashSet::new();
    find_border_to_filtered(map, dir, blocked, &empty)
}

#[derive(Debug, Clone)]
pub enum DynamicEdgeKind {
    Warp { x: i32, y: i32 },
    Border { dir: String },
}

#[derive(Debug, Clone)]
pub struct DynamicEdge {
    pub edge_id: String,
    pub dest_key: String,
    pub kind: DynamicEdgeKind,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum ExploreGoal {
    Interact {
        target: (i32, i32),
        face: Button,
        key: String,
    },
    TraverseEdge {
        dest_key: String,
        edge_id: String,
        tile: (i32, i32),
        push: Option<Button>,
    },
    WalkTile {
        target: (i32, i32),
    },
}

/// After a map transition, suppress the arrival/entry edge briefly so a
/// two-map house or stair pair cannot be ping-ponged every step. If the new
/// room has no other exit, the edge becomes available again after this many
/// steps.
pub const ENTRY_WARP_COOLDOWN_STEPS: u64 = 12;

/// On a first visit the entry border stays held back this long while reachable
/// characters are unmet. A wild battle drops the active goal, so the 12-step
/// arrival cooldown alone let the agent turn around right after the battle.
pub const FIRST_VISIT_BORDER_HOLD_STEPS: u64 = 400;

/// A return trip after healing is dropped after this many steps.
pub const RESUME_MAX_STEPS: u64 = 1500;

/// Planner ticks spent on one character, battles included, before giving up.
/// A tile takes about four ticks, so this covers a walk of 150 tiles.
pub const INTERACT_TOTAL_STEP_CAP: u32 = 600;

/// Online-discovered Hoenn world graph (starts empty; builds purely from Visual SLAM).
pub struct DynamicWorldGraph {
    pub edges: HashMap<String, Vec<DynamicEdge>>,
    pub visit_counts: HashMap<String, u32>,
    pub visit_heat: HashMap<(String, i32, i32), f32>,
    pub epoch_visited: HashSet<String>,
    pub open_frontier_maps: HashSet<String>,
    pub pending_object_maps: HashSet<String>,
    pub heal_hubs: HashSet<String>,
    pub non_heal_hubs: HashSet<String>,
    pub confirmed_heal_hubs: HashSet<String>,
    pub mart_hubs: HashSet<String>,
    /// Counters that turned out not to sell healing items.
    pub barren_shops: HashSet<String>,
    pub arena_maps: HashSet<String>,
    pub key_aliases: HashMap<String, String>,
    pub service_maps: HashSet<String>,
    pub cleared_minor_rooms: HashSet<String>,
    /// Previously visited, non-service indoor rooms large enough to hold a
    /// story/capability objective. A milestone epoch may re-open these as
    /// low-priority cognitive candidates once; tiny houses are never reopened.
    pub reopenable_rooms: HashSet<String>,
    pub empty_exit_counts: HashMap<String, u8>,
    pub epoch_exhausted_rooms: HashSet<String>,
    pub wall_swept_maps: HashSet<String>,
    pub completed_map_keys: HashSet<String>,
    pub entry_tile: HashMap<String, (i32, i32)>,
    pub interacted_keys: HashSet<String>,
    pub blocked_edges: HashSet<String>,
    /// How often a door refused to open. Unlike `blocked_edges` this survives the
    /// stall resets; a won trainer battle, a whiteout or a new epoch clears it.
    pub door_refusals: HashMap<String, u32>,
    /// Until this step a lost battle makes the trip to a shop worth it again.
    pub resupply_until: u64,
    pub blocked_border_tiles: HashSet<(String, i32, i32)>,
    pub virtual_obstacles: HashSet<(String, i32, i32)>,
    /// Tiles learned as permanent scripted barriers (e.g. Route111's vicious
    /// sandstorm push-back): re-applied after virtual_obstacles are cleared
    /// by the unbox / empty-path recovery paths.
    pub script_barriers: HashSet<(String, i32, i32)>,
    pub temp_dynamic_obstacles: HashMap<(String, i32, i32), u32>,
    pub blocked_obj_tiles: HashSet<(String, i32, i32)>,
    pub blocked_moves: HashSet<(String, i32, i32, i32, i32)>,
    pub current_map: String,
    pub prev_map: String,
    pub current_step: u64,
    /// Decisions on the field since the last milestone, badge or key item.
    pub no_progress_ticks: u32,
    pub cur_badges: u32,
    /// Gym -> badge count at which it was left with nobody to fight. It opens with the
    /// next badge; milestones of other places used to put it back on the planner's list.
    pub fightless_arenas: HashMap<String, u32>,
    pub entry_warp_cooldown_until: u64,
    pub entry_border_hold_until: u64,
    /// Place to get back to after a detour, as (map, component), with the step
    /// at which the attempt is dropped. A map key alone is not enough: a forest
    /// can cut one route into halves that share the key.
    pub resume_comp: Option<((String, u32), u64)>,
    /// Set once on arrival; the pilot then drops advice given during the detour.
    pub resume_arrived: bool,
    /// Like `goal_attempt_steps`, but not cleared by battles.
    pub goal_total_steps: HashMap<String, u32>,
    /// Exact warp-event tile we arrived on for the current map entry (not a
    /// proximity guess). The entry cooldown must suppress only this warp; a
    /// different warp 3 tiles away (Lavaridge B1F warp17 at (8,6) vs entry
    /// (8,9)) was wrongly skipped for 12 steps and the maze route never formed.
    pub entry_warp_tile: Option<(i32, i32)>,
    pub grass_maps: HashSet<String>,
    pub arena_whiteouts: HashMap<String, (u32, u32)>,
    pub arena_retreat_maps: HashSet<String>,
    pub epoch: usize,
    pub active_goal: Option<(String, ExploreGoal, u32)>,
    pub recent_maps: VecDeque<String>,
    pub used_warp_entries: HashMap<(String, String), Vec<(i32, i32)>>,
    pub goal_timeouts: HashMap<String, u8>,
    pub goal_attempt_steps: HashMap<String, u32>,
    pub transitions_since_new_map: u32,
    pub last_need_heal: bool,
    pub sds: crate::sds_nav::SdsNavState,
    pub visited_components: HashSet<(String, u32)>,
    pub portal_dest_comp: HashMap<(String, u32, String), (String, u32)>,
    pub edge_comp_uses: HashMap<(String, u32, String), u32>,
    pub trigger_comp_uses: HashMap<(String, u32, i32, i32), u32>,
    pub last_comp: Option<(String, u32)>,
    pub prev_comp: Option<(String, u32)>,
    pub last_comp_id: HashMap<String, u32>,
    pub last_selected_edge: HashMap<String, (String, String)>,
    pub last_portal_edge: Option<(String, u32, String)>,
    /// Edge the player really came through to the current room, if known.
    pub arrived_by: Option<String>,
    pub last_player_tile: Option<(String, i32, i32)>,
    pub edge_last_dest_comp: HashMap<(String, String), (String, u32)>,
    pub edge_last_dest_tile: HashMap<(String, String), (String, i32, i32)>,
    /// Rotating-tile puzzle model (Mossdeep Gym): simulated statue positions,
    /// the switch sequence found by the solver, and the pending plan index.
    pub rotating_puzzle: Option<crate::rotating_puzzle::RotatingPuzzle>,
    /// Sootopolis Gym ice puzzle (THIN_ICE cracking / stair unlock schedule).
    pub ice_puzzle: Option<crate::ice_puzzle::IcePuzzle>,
}

impl Default for DynamicWorldGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicWorldGraph {
    /// True if `map` is a known Trainer Arena (from Porymap trainers, puzzle tiles, or live non-escapable trainer battle experience).
    pub fn is_arena_map(&self, map: &LiveMapData) -> bool {
        map.is_trainer_arena() || self.arena_maps.contains(&map.map_key)
    }

    /// True when any transient navigation blocker is set. These are safe to
    /// clear during unbox recovery; omitting `blocked_obj_tiles` here can leave
    /// SDS with zero candidates and no recovery path.
    pub fn has_clearable_blockers(&self) -> bool {
        !self.virtual_obstacles.is_empty()
            || !self.temp_dynamic_obstacles.is_empty()
            || !self.blocked_obj_tiles.is_empty()
            || !self.blocked_moves.is_empty()
            || !self.blocked_edges.is_empty()
            || !self.blocked_border_tiles.is_empty()
    }

    /// Do not keep offering SWEEP_ROOM for a room already revisited 3+ times
    /// unless it is an arena or has a genuinely fresh frontier. This prevents
    /// stale pending objects in houses from trapping JEV recovery in a loop.
    pub fn room_sweep_allowed(&self, map_key: &str) -> bool {
        let visits = self.visit_counts.get(map_key).copied().unwrap_or(0);
        visits <= 2
            || self.arena_maps.contains(map_key)
            || self.open_frontier_maps.contains(map_key)
    }

    pub fn new() -> Self {
        Self {
            edges: HashMap::new(),
            visit_counts: HashMap::new(),
            visit_heat: HashMap::new(),
            epoch_visited: HashSet::new(),
            open_frontier_maps: HashSet::new(),
            pending_object_maps: HashSet::new(),
            heal_hubs: HashSet::new(),
            non_heal_hubs: HashSet::new(),
            confirmed_heal_hubs: HashSet::new(),
            mart_hubs: HashSet::new(),
            barren_shops: HashSet::new(),
            arena_maps: HashSet::new(),
            key_aliases: HashMap::new(),
            service_maps: HashSet::new(),
            cleared_minor_rooms: HashSet::new(),
            reopenable_rooms: HashSet::new(),
            empty_exit_counts: HashMap::new(),
            epoch_exhausted_rooms: HashSet::new(),
            wall_swept_maps: HashSet::new(),
            completed_map_keys: HashSet::new(),
            entry_tile: HashMap::new(),
            interacted_keys: HashSet::new(),
            blocked_edges: HashSet::new(),
            door_refusals: HashMap::new(),
            resupply_until: 0,
            blocked_border_tiles: HashSet::new(),
            virtual_obstacles: HashSet::new(),
            script_barriers: HashSet::new(),
            temp_dynamic_obstacles: HashMap::new(),
            blocked_obj_tiles: HashSet::new(),
            blocked_moves: HashSet::new(),
            current_map: String::new(),
            prev_map: String::new(),
            current_step: 0,
            no_progress_ticks: 0,
            cur_badges: 0,
            fightless_arenas: HashMap::new(),
            entry_warp_cooldown_until: 0,
            entry_border_hold_until: 0,
            resume_comp: None,
            resume_arrived: false,
            goal_total_steps: HashMap::new(),
            entry_warp_tile: None,
            grass_maps: HashSet::new(),
            arena_whiteouts: HashMap::new(),
            arena_retreat_maps: HashSet::new(),
            epoch: 0,
            active_goal: None,
            recent_maps: VecDeque::new(),
            used_warp_entries: HashMap::new(),
            goal_timeouts: HashMap::new(),
            goal_attempt_steps: HashMap::new(),
            transitions_since_new_map: 0,
            last_need_heal: false,
            sds: crate::sds_nav::SdsNavState::new(),
            visited_components: HashSet::new(),
            portal_dest_comp: HashMap::new(),
            edge_comp_uses: HashMap::new(),
            trigger_comp_uses: HashMap::new(),
            last_comp: None,
            prev_comp: None,
            last_comp_id: HashMap::new(),
            last_selected_edge: HashMap::new(),
            last_portal_edge: None,
            arrived_by: None,
            last_player_tile: None,
            edge_last_dest_comp: HashMap::new(),
            edge_last_dest_tile: HashMap::new(),
        rotating_puzzle: None,
        ice_puzzle: None,
        }
    }

    #[inline]
    pub fn is_unexplored_dest(k: &str) -> bool {
        k.starts_with("__UNEXPLORED_")
    }

    /// Record walkable sub-component transitions (switch-opened corridors, teleport pads, intra-map doors).
    /// Go back to `place` once the detour is over (bounded in time).
    pub fn set_resume(&mut self, place: Option<(String, u32)>) {
        self.resume_comp = place.map(|p| (p, self.current_step + RESUME_MAX_STEPS));
    }

    /// Exit to take now to get back to `resume_comp`, following only passages
    /// that were really walked. `None` when already there or no way is known.
    pub fn resume_first_hop(&self, map_key: &str, comp: u32) -> Option<String> {
        let (target, until) = self.resume_comp.as_ref()?;
        let start = (map_key.to_string(), comp);
        if self.current_step >= *until || *target == start {
            return None;
        }
        let mut first: HashMap<(String, u32), String> = HashMap::new();
        let mut q = VecDeque::from([start.clone()]);
        while let Some(cur) = q.pop_front() {
            let mut out: Vec<_> = self
                .portal_dest_comp
                .iter()
                .filter(|((m, c, e), _)| {
                    *m == cur.0 && *c == cur.1 && !self.blocked_edges.contains(e)
                })
                .collect();
            out.sort_by(|a, b| a.0 .2.cmp(&b.0 .2));
            for ((_, _, edge), dest) in out {
                if *dest == start || first.contains_key(dest) {
                    continue;
                }
                let hop = first.get(&cur).unwrap_or(edge).clone();
                if dest == target {
                    return Some(hop);
                }
                first.insert(dest.clone(), hop);
                q.push_back(dest.clone());
            }
        }
        None
    }

    /// True if `map` still has an exit that was never used.
    /// Asked per exit, not per destination: a route cut in two by a forest is
    /// one destination key, so "destination already visited" hides the far half.
    pub fn has_untried_exit(&self, map: &LiveMapData) -> bool {
        self.edges.get(&map.map_key).is_some_and(|es| {
            es.iter().any(|e| match e.kind {
                _ if self.service_maps.contains(&e.dest_key) => false,
                DynamicEdgeKind::Warp { x, y } => {
                    self.warp_doorway_visits(&map.map_key, &e.dest_key, x, y) == 0
                }
                DynamicEdgeKind::Border { .. } => {
                    self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) == 0
                }
            })
        })
    }

    /// Returns `(component_id, is_newly_visited_component)`.
    pub fn observe_component(&mut self, map: &LiveMapData) -> (u32, bool) {
        let (comp_id, comp_mask) = crate::sds_nav::compute_component_id_and_mask(map);
        let comp = (map.map_key.clone(), comp_id);
        let is_new_comp = self.visited_components.insert(comp.clone());
        if self.resume_comp.as_ref().is_some_and(|(t, _)| *t == comp) {
            // Back where the detour started. Left armed, the return pulled
            // against any later goal and the agent bounced between two maps.
            self.resume_comp = None;
            self.resume_arrived = true;
        }
        let comp_before = self.last_comp.clone();
        if let Some(last) = self.last_comp.clone() {
            if last != comp {
                if last.0 != comp.0 {
                    self.prev_comp = Some(last.clone());
                }
                self.arrived_by = None;
                // The door the player last stood in moved it, whatever was planned since:
                // a new goal picked while the door was still closing took the credit.
                let planned = self.last_portal_edge.take();
                let stood_in = self
                    .last_player_tile
                    .as_ref()
                    // The tile the player landed on can be a passage as well, but it is not
                    // the one it left by: a whole room is often crossed in one burst.
                    .filter(|(m, px, py)| {
                        *m == last.0 && self.entry_tile.get(m) != Some(&(*px, *py))
                    })
                    .and_then(|(m, px, py)| {
                        self.edges
                            .get(m)?
                            .iter()
                            .find(|e| {
                                matches!(e.kind, DynamicEdgeKind::Warp { x, y } if (x, y) == (*px, *py))
                            })
                            .map(|e| (last.0.clone(), last.1, e.edge_id.clone()))
                    });
                if let Some(edge) = stood_in.or(planned) {
                    let cross_map = last.0 != comp.0;
                    if edge.0 == last.0 && (edge.1 == last.1 || cross_map) {
                        // We came through it, so it is open. A door that first
                        // shows a text box looks like a failed push and is
                        // marked blocked before the player is moved.
                        self.blocked_edges.remove(&edge.2);
                        self.door_refusals.remove(&edge.2);
                        self.arrived_by = Some(edge.2.clone());
                        if edge.1 == last.1 {
                            self.portal_dest_comp.insert(edge.clone(), comp.clone());
                            *self.edge_comp_uses.entry(edge.clone()).or_insert(0) += 1;
                        }
                        self.edge_last_dest_comp
                            .insert((edge.0.clone(), edge.2.clone()), comp.clone());
                        self.edge_last_dest_tile.insert(
                            (edge.0, edge.2),
                            (map.map_key.clone(), map.player.0, map.player.1),
                        );
                    }
                }
            }
        }
        if !comp_mask.is_empty() && map.width > 0 && map.height > 0 {
            for ((fm, eid), (dm, lx, ly)) in &self.edge_last_dest_tile {
                if dm == &map.map_key && (0..map.width).contains(lx) && (0..map.height).contains(ly)
                {
                    let idx = (*ly * map.width + *lx) as usize;
                    if comp_mask.get(idx).copied().unwrap_or(false) {
                        self.edge_last_dest_comp
                            .insert((fm.clone(), eid.clone()), comp.clone());
                    }
                }
            }
        }
        let tile = (map.map_key.clone(), map.player.0, map.player.1);
        if self.last_player_tile.as_ref() != Some(&tile) {
            // The server overlays the player marker 'P' on the player's own
            // grid cell, hiding the '*' gym-trigger symbol there.  Count the
            // trigger use for 'P' too: without this the trigger_comp_uses
            // counter never increments (stage_03 Mauville Gym: the two switch
            // tiles stayed at uses=0 and the pilot re-picked them forever).
            if matches!(
                map.cell(map.player.0, map.player.1),
                Some('*') | Some('P')
            ) {
                *self
                    .trigger_comp_uses
                    .entry((map.map_key.clone(), comp_id, map.player.0, map.player.1))
                    .or_insert(0) += 1;
                // A switch rebuilds the walls, so the component id read here is
                // the one AFTER the press, while the candidate was scored under
                // the id BEFORE it. Counting only the new id left the score of
                // the pressed switch untouched (stage_03: two switches pressed
                // 280 times each at uses=0 for the scorer).
                if let Some((m, before)) = &comp_before {
                    if m == &map.map_key && *before != comp_id {
                        *self
                            .trigger_comp_uses
                            .entry((m.clone(), *before, map.player.0, map.player.1))
                            .or_insert(0) += 1;
                    }
                }
                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                    eprintln!(
                        "[TRIG_USE map={} pos={:?} cell={:?} comp={} uses={}]",
                        map.map_key,
                        map.player,
                        map.cell(map.player.0, map.player.1),
                        comp_id,
                        self.trigger_comp_uses
                            .get(&(map.map_key.clone(), comp_id, map.player.0, map.player.1))
                            .copied()
                            .unwrap_or(0)
                    );
                }
            }
            self.last_player_tile = Some(tile);
        }
        self.last_comp = Some(comp);
        (comp_id, is_new_comp)
    }

    pub fn note_portal_attempt(&mut self, map_key: &str, comp_id: u32, edge_id: &str) {
        self.last_portal_edge = Some((map_key.to_string(), comp_id, edge_id.to_string()));
    }

    /// Group 5 Push: record tile visit heat (capped at 8.0) to discourage oscillation.
    pub fn record_visit(&mut self, map_key: &str, x: i32, y: i32) {
        let e = self
            .visit_heat
            .entry((map_key.to_string(), x, y))
            .or_insert(0.0);
        *e = (*e + 0.8).min(8.0);
    }

    pub fn has_valid_heal_hub(&self) -> bool {
        self.heal_hubs
            .iter()
            .any(|k| !self.non_heal_hubs.contains(k))
    }

    fn cur_map_has_frontier(&self, map: &LiveMapData) -> bool {
        if map.width <= 0 || map.height <= 0 {
            return false;
        }
        let (sx, sy) = map.player;
        if sx < 0 || sy < 0 || sx >= map.width || sy >= map.height {
            return false;
        }
        let w = map.width as usize;
        let h = map.height as usize;
        let mut vis = vec![false; w * h];
        let mut q = VecDeque::new();
        let solid_objs = map.solid_obstacles();
        let solid_set: HashSet<(i32, i32)> = solid_objs.iter().map(|o| (o.x, o.y)).collect();
        let warp_tiles = map.warp_tile_set();
        vis[sy as usize * w + sx as usize] = true;
        q.push_back((sx, sy));
        while let Some((cx, cy)) = q.pop_front() {
            let mut touches_unknown = false;
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (cx + dx, cy + dy);
                if map.cell(nx, ny) == Some('?') {
                    touches_unknown = true;
                    continue;
                }
                if nx < 0 || ny < 0 || nx >= map.width || ny >= map.height {
                    continue;
                }
                let ni = ny as usize * w + nx as usize;
                if vis[ni] || !map.cell(nx, ny).is_some_and(LiveMapData::is_walkable_tile) {
                    continue;
                }
                if warp_tiles.contains(&(nx, ny)) {
                    continue;
                }
                if self
                    .virtual_obstacles
                    .contains(&(map.map_key.clone(), nx, ny))
                    || self
                        .temp_dynamic_obstacles
                        .contains_key(&(map.map_key.clone(), nx, ny))
                    || solid_set.contains(&(nx, ny))
                    || self
                        .blocked_moves
                        .contains(&(map.map_key.clone(), cx, cy, nx, ny))
                {
                    continue;
                }
                vis[ni] = true;
                q.push_back((nx, ny));
            }
            if touches_unknown
                && (cx, cy) != map.player
                && !self
                    .blocked_border_tiles
                    .contains(&(map.map_key.clone(), cx, cy))
            {
                let vh = self
                    .visit_heat
                    .get(&(map.map_key.clone(), cx, cy))
                    .copied()
                    .unwrap_or(0.0);
                if vh < 2.4 {
                    return true;
                }
            }
        }
        false
    }

    pub fn mark_blocked_obj(&mut self, map_key: &str, x: i32, y: i32) {
        self.blocked_obj_tiles.insert((map_key.to_string(), x, y));
    }

    /// Drop learned walls of `map_key` after a battle. With `near`, only marks
    /// within one tile of it (the interrupted step) are dropped.
    pub fn forget_blocks_after_battle(&mut self, map_key: &str, near: Option<(i32, i32)>) {
        let far = |x: i32, y: i32| near.is_some_and(|(bx, by)| (x - bx).abs() + (y - by).abs() > 1);
        self.virtual_obstacles
            .retain(|(m, x, y)| m != map_key || far(*x, *y));
        self.blocked_moves
            .retain(|(m, x, y, _, _)| m != map_key || far(*x, *y));
    }

    /// `train_to`: a level that is known to change the odds. It asks for training at
    /// once, instead of after a second loss at the same strength, and until that level.
    pub fn record_arena_whiteout(
        &mut self,
        arena_key: &str,
        party_lv: u32,
        train_to: Option<u32>,
    ) -> u32 {
        let has_training_ground = self
            .grass_maps
            .iter()
            .any(|m| !self.arena_maps.contains(m));
        let entry = self
            .arena_whiteouts
            .entry(arena_key.to_string())
            .or_insert((0, 0));
        entry.0 += 1;
        entry.1 = entry.1.max(party_lv);
        if !has_training_ground {
            // Nowhere to train is known, so the next attempt is the training. Looking for
            // a place led into a cave for a third of a failed run.
            entry.0 = entry.0.min(1);
            return entry.0;
        }
        if let Some(goal) = train_to.filter(|g| *g > party_lv) {
            entry.0 = entry.0.max(2);
            entry.1 = entry.1.max(goal - 1);
        }
        entry.0
    }

    pub fn on_party_level_up(&mut self, new_party_lv: u32) -> Vec<String> {
        let unlocked: Vec<String> = self
            .arena_whiteouts
            .iter()
            .filter_map(|(k, &(_, lv))| (lv < new_party_lv).then_some(k.clone()))
            .collect();
        for k in &unlocked {
            self.visit_counts.remove(k);
            self.epoch_visited.remove(k);
            self.used_warp_entries.retain(|(_, dst), _| dst != k);
            self.goal_attempt_steps.retain(|gk, _| !gk.contains(k));
            // Training demanded by a repeated loss is done: go back and retry.
            // The second loss marked the place exhausted for the epoch, and
            // nothing else lifts that mark, so the agent trained and then
            // wandered instead of retrying. Dropping the count to 1 makes this
            // fire once per training and asks for training again on a new loss.
            if let Some(entry) = self.arena_whiteouts.get_mut(k) {
                if entry.0 >= 2 {
                    entry.0 = 1;
                    self.epoch_exhausted_rooms.remove(k);
                    self.arena_retreat_maps.insert(k.clone());
                    let obj_prefix = format!("obj:{k}:");
                    let wander_prefix = format!("obj:wander:{k}:");
                    self.interacted_keys.retain(|key| {
                        !key.starts_with(&obj_prefix) && !key.starts_with(&wander_prefix)
                    });
                }
            }
        }
        unlocked
    }

    /// A match lost more than once asked for training, and the level is there now.
    pub fn arena_training_done(&self, party_lv: u32) -> bool {
        self.arena_whiteouts
            .values()
            .any(|&(cnt, lv)| cnt >= 2 && lv > 0 && party_lv > lv)
    }

    pub fn arena_needs_grind(&self, map_key: &str, party_lv: u32) -> bool {
        self.arena_whiteouts
            .get(map_key)
            .is_some_and(|&(cnt, lv)| cnt >= 2 && party_lv <= lv)
    }

    pub fn any_arena_needs_grind(&self, party_lv: u32) -> bool {
        self.arena_whiteouts
            .values()
            .any(|&(cnt, lv)| cnt >= 2 && party_lv <= lv)
    }

    #[allow(dead_code)]
    pub fn has_town_with_unvisited_warps(&self) -> bool {
        self.edges.values().any(|es| {
            es.iter().any(|e| {
                !self.blocked_edges.contains(&e.edge_id)
                    && matches!(e.kind, DynamicEdgeKind::Warp { .. })
                    && self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) == 0
            })
        })
    }

    /// Decrement TTL on temporary dynamic NPC obstacles; remove expired ones so corridors reopen.
    pub fn tick_temp_obstacles(&mut self) {
        self.temp_dynamic_obstacles.retain(|_, ttl| {
            if *ttl <= 1 {
                false
            } else {
                *ttl -= 1;
                true
            }
        });
    }

    pub fn mark_temp_dynamic_obstacle(&mut self, map_key: &str, x: i32, y: i32, ttl: u32) {
        self.temp_dynamic_obstacles
            .insert((map_key.to_string(), x, y), ttl.max(1));
    }

    /// Combined static virtual obstacles + active temporary dynamic NPC obstacles.
    pub fn effective_blocked_tiles(&self) -> HashSet<(String, i32, i32)> {
        let mut out = self.virtual_obstacles.clone();
        for k in self.temp_dynamic_obstacles.keys() {
            out.insert(k.clone());
        }
        out
    }

    #[allow(dead_code)]
    pub fn resolve_key(&self, raw: &str) -> String {
        let k = LiveMapData::canonical_key(raw);
        self.key_aliases.get(&k).cloned().unwrap_or(k)
    }

    pub(crate) fn has_unvisited_neighbor(&self, map_key: &str) -> bool {
        self.edges.get(map_key).is_some_and(|es| {
            es.iter().any(|e| {
                !self.blocked_edges.contains(&e.edge_id)
                    && self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) == 0
            })
        })
    }

    pub fn obj_key(map_key: &str, o: &ObjInfo) -> String {
        if o.movement_type.contains("WANDER") {
            format!("obj:wander:{map_key}:{}", o.graphics_id)
        } else {
            format!("obj:{map_key}:{},{}", o.x, o.y)
        }
    }

    pub fn observe_map(&mut self, map: &LiveMapData, milestone_epoch: usize) {
        // Rotating-tile puzzle: a move onto a switch tile shifts the statues;
        // advance the simulated state / switch plan (Mossdeep Gym).
        // Standing at a door to another map tells a real entry from a map name
        // that was misread for a moment in the middle of the puzzle.
        let entered_from_outside = self.current_map != map.map_key
            && map.warps.iter().any(|w| {
                LiveMapData::canonical_key(&w.dest_map) != map.map_key
                    && (w.x - map.player.0).abs() + (w.y - map.player.1).abs() <= 2
            });
        if let Some(rp) = self.rotating_puzzle.as_mut() {
            if rp.map_key == map.map_key && entered_from_outside {
                rp.on_enter();
                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                    eprintln!("[ROT_PUZZLE reset on entry statues={:?}]", rp.statues);
                }
            }
            if rp.map_key == map.map_key {
                // Passable must match what A* actually walks: solid objects
                // (trainers + the simulated statues) block. Treating 'N' as
                // passable made the solver plan through trainer Blake (5,20)
                // and the player stalled at (6,20) with goal (1,23).
                // Statue objects are excluded from `solids`: map.objects still
                // holds the PRE-press statue positions when observe() runs the
                // press (the press updates self.statues inside observe), and the
                // solver BFS blocks the CURRENT statues via `st.contains` itself.
                let blockers: Vec<(i32, i32)> = rp.blockers.clone();
                let mut solids: HashSet<(i32, i32)> = map
                    .solid_obstacles()
                    .iter()
                    .filter(|o| !o.graphics_id.contains("STATUE"))
                    .map(|o| (o.x, o.y))
                    .filter(|p| {
                        p.0 >= 0 && p.1 >= 0 && p.0 < map.width && p.1 < map.height
                    })
                    .filter(|p| *p != map.player)
                    .collect();
                solids.extend(blockers.iter().copied());
                let passable = |x: i32, y: i32| {
                    map.cell(x, y)
                        .map(|c| c != '#' && c != 'D' && !solids.contains(&(x, y)))
                        .unwrap_or(false)
                };
                let changed = rp.last_player != Some(map.player);
                let statues_before = rp.statues.clone();
                rp.observe(map.player, &passable);
                if rp.statues != statues_before {
                    // A switch press moved the statues: bump-derived walk
                    // obstacles from the previous configuration are stale (the
                    // tile a statue vacated is free now, and the tile it moved
                    // to is blocked by `rp.statues` instead).  Without this the
                    // A* kept avoiding the old statue tile (stage_07 replay:
                    // (7,6) stayed blocked after the statue left -> the plan
                    // target was unreachable and the pilot looped WalkTile).
                    let mk = map.map_key.clone();
                    self.virtual_obstacles.retain(|(m, x, y)| {
                        m != &mk || self.script_barriers.contains(&(m.clone(), *x, *y))
                    });
                    self.blocked_moves.retain(|(m, _, _, _, _)| m != &mk);
                    self.blocked_obj_tiles.retain(|(m, _, _)| m != &mk);
                    self.temp_dynamic_obstacles.retain(|(m, _, _), _| m != &mk);
                    self.reapply_script_barriers();
                }
                if changed && std::env::var_os("PP_NAV_DEBUG").is_some() {
                    let mut ss: Vec<(i32, i32)> = solids.iter().copied().collect();
                    ss.sort();
                    eprintln!(
                        "[ROT_PUZZLE solids={} objs={} sample={:?}]",
                        solids.len(),
                        map.objects.len(),
                        &ss[..ss.len().min(40)]
                    );
                }
            }
        }
        // Sootopolis ice puzzle: stepping on THIN_ICE cracks it (count++),
        // stepping on CRACKED_ICE resets the count; stairs unlock at 8/28/67.
        if let Some(ice) = self.ice_puzzle.as_mut() {
            if ice.map_key == map.map_key {
                if self.current_map != map.map_key {
                    ice.on_enter(map.player);
                } else {
                    ice.observe(map.player);
                }
            }
        }
        if milestone_epoch > self.epoch {
            self.epoch = milestone_epoch;
            self.epoch_visited.clear();
            for sm in &self.service_maps {
                self.epoch_visited.insert(sm.clone());
            }
            self.pending_object_maps.clear();
            self.interacted_keys.clear();
            self.blocked_edges.clear();
            self.door_refusals.clear();
            self.blocked_border_tiles.clear();
            self.virtual_obstacles.clear();
            self.reapply_script_barriers();
            self.temp_dynamic_obstacles.clear();
            self.blocked_obj_tiles.clear();
            self.blocked_moves.clear();
            self.active_goal = None;
            self.goal_timeouts.clear();
            self.goal_attempt_steps.clear();
            self.goal_total_steps.clear();
            self.transitions_since_new_map = 0;
            if !crate::macro_planner::MacroPlanner::is_map_looping(self) {
                self.sds.reset_on_epoch();
            }
            self.visited_components.clear();
            self.portal_dest_comp.clear();
            self.resume_comp = None;
            self.edge_comp_uses.clear();
            self.trigger_comp_uses.clear();
            self.last_comp = None;
            self.prev_comp = None;
            self.last_comp_id.clear();
            self.last_selected_edge.clear();
            self.last_portal_edge = None;
            self.last_player_tile = None;
            self.cleared_minor_rooms.clear();
            self.empty_exit_counts.clear();
            self.epoch_exhausted_rooms.clear();
            // An arena-retreat intent belongs to the epoch it was created in.
            // A milestone/capability advance re-opens planning: keeping the
            // stale retreat keeps SDS row 2 (arena/recovery) active on every
            // map and beats story interactions (stage_02 replay #4: after the
            // Rusturf Tunnel battles the retreat to the tunnel survived the
            // epoch 32->33 advance; at the Briney house the exit warp 0.899
            // beat Briney Interact 0.800).
            // Exception: an arena that actually beat us still has to be won.
            // Training for the rematch often advances the story, and clearing
            // the intent there made the agent forget the arena.
            let lost = &self.arena_whiteouts;
            let done = &self.completed_map_keys;
            self.arena_retreat_maps
                .retain(|k| lost.contains_key(k) && !done.contains(k));
            self.edge_last_dest_comp.clear();
        }
        self.epoch_visited.insert(map.map_key.clone());
        let cur_comp_id = crate::sds_nav::compute_component_id(map);
        self.last_comp_id.insert(map.map_key.clone(), cur_comp_id);
        if map.has_service_counter() {
            self.service_maps.insert(map.map_key.clone());
            self.open_frontier_maps.remove(&map.map_key);
        }
        if map.has_shop_counter() && !self.barren_shops.contains(&map.map_key) {
            self.mart_hubs.insert(map.map_key.clone());
        }
        if map.is_trainer_arena() {
            self.arena_maps.insert(map.map_key.clone());
        }
        if map.grid.iter().flatten().any(|&c| c == '~') {
            self.grass_maps.insert(map.map_key.clone());
        }
        let is_ground_service = map.is_ground_service_facility()
            || (self.heal_hubs.contains(&map.map_key)
                && !self.non_heal_hubs.contains(&map.map_key));
        if is_ground_service {
            self.heal_hubs.insert(map.map_key.clone());
            if let Some(stem) = map.map_key.strip_suffix("1F") {
                if !stem.is_empty() {
                    self.key_aliases
                        .insert(stem.to_string(), map.map_key.clone());
                }
            }
        }
        let empty_blk = HashSet::new();
        let reachable_borders = map
            .connections
            .iter()
            .filter(|c| find_border_to(map, &c.direction, &empty_blk).is_some())
            .count();
        let reachable_warps = map
            .warps
            .iter()
            .filter(|w| {
                let (wt, _) = resolve_warp_tile(map, w.x, w.y);
                astar_exact(map, wt, &empty_blk, false).is_some()
            })
            .count();
        let distinct_reachable_warp_dests = map
            .warps
            .iter()
            .filter_map(|w| {
                let dk = LiveMapData::canonical_key(&w.dest_map);
                if dk.is_empty() || dk == map.map_key || Self::is_unexplored_dest(&dk) {
                    return None;
                }
                let (wt, _) = resolve_warp_tile(map, w.x, w.y);
                astar_exact(map, wt, &empty_blk, false)
                    .is_some()
                    .then_some(dk)
            })
            .collect::<HashSet<_>>()
            .len();
        let is_open_passthrough = map.connections.is_empty()
            && (map.width * map.height) > 200
            && distinct_reachable_warp_dests >= 2
            && !self.is_arena_map(map)
            && !map.has_service_counter();
        if !map.has_service_counter()
            && !is_open_passthrough
            && (map.connections.is_empty() || (reachable_borders <= 1 && reachable_warps == 0))
        {
            let walkable_area = map
                .grid
                .iter()
                .flatten()
                .filter(|&&c| LiveMapData::is_walkable_tile(c))
                .count();
            // A milestone advance may make a previously visited public room
            // (lab, hall, multi-floor facility) relevant again. Do not reopen
            // tiny dead-end houses: they caused a reopened-house macro loop in
            // a full replay. This is structural (room area + connections),
            // never a map-name check.
            if map.connections.is_empty()
                && !map.has_service_counter()
                && !self.is_arena_map(map)
                && walkable_area > 110
            {
                self.reopenable_rooms.insert(map.map_key.clone());
            }
            let has_pending = map.real_objects().iter().any(|o| {
                let key = Self::obj_key(&map.map_key, o);
                if self.interacted_keys.contains(&key)
                    || (o.trainer_type != "TRAINER_TYPE_NONE" && !o.trainer_type.is_empty())
                {
                    return false;
                }
                [(0, 1), (0, -1), (-1, 0), (1, 0)]
                    .into_iter()
                    .any(|(dx, dy)| {
                        let (ax, ay) = (o.x + dx, o.y + dy);
                        map.cell(ax, ay).is_some_and(LiveMapData::is_walkable_tile)
                            && astar_exact(map, (ax, ay), &self.virtual_obstacles, false).is_some()
                    })
            });
            if has_pending && !self.epoch_exhausted_rooms.contains(&map.map_key) {
                self.pending_object_maps.insert(map.map_key.clone());
            } else {
                self.pending_object_maps.remove(&map.map_key);
                let distinct_warp_dests: HashSet<String> = map
                    .warps
                    .iter()
                    .map(|w| LiveMapData::canonical_key(&w.dest_map))
                    .filter(|k| !k.is_empty() && k != &map.map_key && !Self::is_unexplored_dest(k))
                    .collect();
                let has_unexplored_warp = map
                    .warps
                    .iter()
                    .any(|w| Self::is_unexplored_dest(&LiveMapData::canonical_key(&w.dest_map)));
                let has_frontier = self.cur_map_has_frontier(map);
                if map.connections.is_empty()
                    && !map.has_service_counter()
                    && !self.is_arena_map(map)
                    && !has_frontier
                    && !has_unexplored_warp
                    && walkable_area <= 110
                    && (map.width * map.height) <= 320
                    && distinct_warp_dests.len() <= 1
                    && map.real_objects().len() <= 4
                {
                    self.cleared_minor_rooms.insert(map.map_key.clone());
                    self.open_frontier_maps.remove(&map.map_key);
                }
            }
        } else {
            self.pending_object_maps.remove(&map.map_key);
        }
        if self.current_map != map.map_key {
            self.entry_warp_tile = None;
            if !self.current_map.is_empty() {
                let prev_map = self.current_map.clone();
                if let Some((wx, wy)) = map
                    .warps
                    .iter()
                    .filter(|w| LiveMapData::canonical_key(&w.dest_map) == prev_map)
                    .filter_map(|w| {
                        let d = (w.x - map.player.0).abs() + (w.y - map.player.1).abs();
                        (d <= 4).then_some((d, (w.x, w.y)))
                    })
                    .min_by_key(|(d, _)| *d)
                    .map(|(_, xy)| xy)
                {
                    self.entry_warp_tile = Some((wx, wy));
                    self.used_warp_entries
                        .entry((map.map_key.clone(), prev_map))
                        .or_default()
                        .push((wx, wy));
                    // The arrival tile is often one step below/above the return
                    // warp. Edge suppression alone is insufficient because A*
                    // can still route *through* that warp tile toward a macro
                    // target and immediately trigger the return warp. Block the
                    // return tile for the same cooldown so the agent first moves
                    // into the room; the tile reopens if it is the only exit.
                    self.mark_temp_dynamic_obstacle(
                        &map.map_key,
                        wx,
                        wy,
                        ENTRY_WARP_COOLDOWN_STEPS as u32,
                    );
                }
            }
            self.prev_map = self.current_map.clone();
            self.current_map = map.map_key.clone();
            self.entry_warp_cooldown_until = if self.current_step > 0 {
                self.current_step.saturating_add(ENTRY_WARP_COOLDOWN_STEPS)
            } else {
                0
            };
            self.entry_border_hold_until = if self.current_step > 0 {
                self.current_step
                    .saturating_add(FIRST_VISIT_BORDER_HOLD_STEPS)
            } else {
                0
            };
            let cur_mk = map.map_key.clone();
            self.goal_attempt_steps.retain(|k, _| !k.contains(&cur_mk));
            let vc_now = {
                let c = self.visit_counts.entry(map.map_key.clone()).or_insert(0);
                *c += 1;
                *c
            };
            if vc_now == 1 {
                self.transitions_since_new_map = 0;
            } else if !self.blocked_edges.is_empty() {
                self.transitions_since_new_map += 1;
            }
            if self.transitions_since_new_map >= 12 && !self.blocked_edges.is_empty() {
                self.blocked_edges.clear();
                self.blocked_border_tiles.clear();
                self.virtual_obstacles.clear();
                self.reapply_script_barriers();
                self.temp_dynamic_obstacles.clear();
                self.blocked_obj_tiles.clear();
                self.blocked_moves.clear();
                self.transitions_since_new_map = 0;
            }
            // Fresh-visit reset: bump-derived virtual obstacles are guesses;
            // re-entering the same map is a new attempt. stage_06 Fortree Gym:
            // the first bump at (4,19)→(4,18) marked a normal floor tile and
            // every later visit kept the same blocked graph → objs=0 → exit
            // loop (SDS_EMPTY virtual=3 at re-entry, 11 later).
            if vc_now >= 2 {
                let mk = map.map_key.as_str();
                self.virtual_obstacles.retain(|(m, _, _)| m != mk);
                self.blocked_moves.retain(|(m, _, _, _, _)| m != mk);
                self.reapply_script_barriers();
            }
            self.entry_tile.insert(map.map_key.clone(), map.player);
            self.active_goal = None;
            self.recent_maps.push_back(map.map_key.clone());
            if self.recent_maps.len() > 6 {
                self.recent_maps.pop_front();
            }
            if self.recent_maps.len() == 6
                && self.recent_maps[0] == self.recent_maps[2]
                && self.recent_maps[2] == self.recent_maps[4]
                && self.recent_maps[1] == self.recent_maps[3]
                && self.recent_maps[3] == self.recent_maps[5]
                && self.recent_maps[0] != self.recent_maps[1]
            {
                let m0 = self.recent_maps[0].clone();
                let m1 = self.recent_maps[1].clone();
                let comp_scope = format!("{}#c{}", map.map_key, cur_comp_id);
                let is_arena_pair = self.arena_maps.contains(&m0) || self.arena_maps.contains(&m1);
                if is_arena_pair {
                    if let Some((ref pm, pcid, ref peid)) = self.last_portal_edge {
                        self.sds
                            .record_oscillation_reject(&format!("{pm}#c{pcid}"), peid);
                    }
                }
                let osc_edges: Vec<String> = self
                    .edges
                    .get(&map.map_key)
                    .into_iter()
                    .flatten()
                    .filter(|e| {
                        (e.dest_key == m0 || e.dest_key == m1)
                            && (!is_arena_pair
                                || match e.kind {
                                    DynamicEdgeKind::Warp { x, y } => {
                                        (x - map.player.0).abs() + (y - map.player.1).abs() <= 2
                                    }
                                    DynamicEdgeKind::Border { .. } => true,
                                })
                    })
                    .map(|e| e.edge_id.clone())
                    .collect();
                for eid in osc_edges {
                    self.sds.record_oscillation_reject(&comp_scope, &eid);
                }
                let other_map = if map.map_key == m1 { &m0 } else { &m1 };
                let other_cid = self.last_comp_id.get(other_map).copied().unwrap_or(0);
                let other_scope = format!("{other_map}#c{other_cid}");
                let other_osc_edges: Vec<String> = self
                    .edges
                    .get(other_map)
                    .into_iter()
                    .flatten()
                    .filter(|e| {
                        e.dest_key == map.map_key
                            && (!is_arena_pair || matches!(e.kind, DynamicEdgeKind::Border { .. }))
                    })
                    .map(|e| e.edge_id.clone())
                    .collect();
                for eid in other_osc_edges {
                    self.sds.record_oscillation_reject(&other_scope, &eid);
                }
                let mut ghost_osc_block: Option<String> = None;
                if let Some((osc_sc, osc_eid)) = self.last_selected_edge.get(other_map).cloned() {
                    if !is_arena_pair || osc_eid.contains("__UNEXPLORED_") {
                        self.sds.record_oscillation_reject(&osc_sc, &osc_eid);
                        if osc_eid.contains("__UNEXPLORED_") {
                            ghost_osc_block = Some(osc_eid);
                        }
                    }
                }
                for k in [&m0, &m1] {
                    if !self.arena_maps.contains(k)
                        && !self.service_maps.contains(k)
                        && self.edges.get(k).is_some_and(|es| {
                            es.len() == 1 && matches!(es[0].kind, DynamicEdgeKind::Warp { .. })
                        })
                    {
                        self.cleared_minor_rooms.insert(k.clone());
                    }
                }
                self.sds.observe_outcome(false, &m0, &m1);
                self.blocked_edges.clear();
                if let Some(geid) = ghost_osc_block {
                    self.blocked_edges.insert(geid);
                }
                self.blocked_border_tiles.clear();
                self.virtual_obstacles.clear();
                self.reapply_script_barriers();
                self.temp_dynamic_obstacles.clear();
                self.blocked_moves.clear();
                self.recent_maps.clear();
                if !self.arena_maps.contains(&m0) {
                    self.pending_object_maps.remove(&m0);
                }
                if !self.arena_maps.contains(&m1) {
                    self.pending_object_maps.remove(&m1);
                }
                self.epoch_visited.insert(m0);
                self.epoch_visited.insert(m1);
            }
        }
        let mut list = Vec::new();
        let svc_exit_floor_y = map.max_walkable_y() - 1;
        for (i, w) in map.warps.iter().enumerate() {
            let dest_key = LiveMapData::canonical_key(&w.dest_map);
            if dest_key.is_empty() || (dest_key == map.map_key && is_ground_service) {
                continue;
            }
            if is_ground_service
                && w.y < svc_exit_floor_y
                && (w.y >= 2 || w.x <= 1 || w.x >= map.width - 2)
            {
                continue;
            }
            let (wt, _) = resolve_warp_tile(map, w.x, w.y);
            if astar_exact(map, wt, &empty_blk, false).is_none() {
                continue;
            }
            list.push(DynamicEdge {
                edge_id: format!("{}->warp:{i}:{dest_key}@{},{}", map.map_key, w.x, w.y),
                dest_key,
                kind: DynamicEdgeKind::Warp { x: w.x, y: w.y },
            });
        }
        for c in &map.connections {
            let dest_key = LiveMapData::canonical_key(&c.map);
            if dest_key.is_empty() || dest_key == map.map_key {
                continue;
            }
            if find_border_to_offset_filtered(map, &c.direction, c.offset, &empty_blk, &empty_blk)
                .is_none()
            {
                continue;
            }
            list.push(DynamicEdge {
                edge_id: format!("{}->border:{}:{dest_key}", map.map_key, c.direction),
                dest_key,
                kind: DynamicEdgeKind::Border {
                    dir: c.direction.clone(),
                },
            });
        }
        let is_visual_exit_only = map.connections.is_empty()
            && !map.warps.is_empty()
            && map.warps.iter().all(|w| w.dest_map == "__EXIT__");
        if is_ground_service || is_visual_exit_only {
            self.edges.insert(map.map_key.clone(), list);
        } else {
            let new_ids: HashSet<String> = list.iter().map(|e| e.edge_id.clone()).collect();
            let real_warp_pts: Vec<(i32, i32)> = list
                .iter()
                .filter_map(|e| match e.kind {
                    DynamicEdgeKind::Warp { x, y } if !Self::is_unexplored_dest(&e.dest_key) => {
                        Some((x, y))
                    }
                    _ => None,
                })
                .collect();
            let real_border_dirs: HashSet<String> = list
                .iter()
                .filter_map(|e| match &e.kind {
                    DynamicEdgeKind::Border { dir } if !Self::is_unexplored_dest(&e.dest_key) => {
                        Some(dir.clone())
                    }
                    _ => None,
                })
                .collect();
            let entry = self.edges.entry(map.map_key.clone()).or_default();
            entry.retain(|e| {
                if !Self::is_unexplored_dest(&e.dest_key) {
                    return true;
                }
                if !new_ids.contains(&e.edge_id) {
                    return false;
                }
                match &e.kind {
                    DynamicEdgeKind::Warp { x, y } => !real_warp_pts
                        .iter()
                        .any(|&(rx, ry)| (rx - x).abs() + (ry - y).abs() <= 1),
                    DynamicEdgeKind::Border { dir } => !real_border_dirs.contains(dir),
                }
            });
            for e in list {
                let exists = entry.iter().any(|existing| {
                    existing.edge_id == e.edge_id
                        || match (&existing.kind, &e.kind) {
                            (
                                DynamicEdgeKind::Warp { x: ex, y: ey },
                                DynamicEdgeKind::Warp { x, y },
                            ) => existing.dest_key == e.dest_key && *ex == *x && *ey == *y,
                            (
                                DynamicEdgeKind::Border { dir: ed },
                                DynamicEdgeKind::Border { dir },
                            ) => existing.dest_key == e.dest_key && ed == dir,
                            _ => false,
                        }
                });
                if !exists {
                    entry.push(e);
                }
            }
        }
    }

    pub fn mark_interacted(&mut self, key: String, is_indoor: bool) {
        if is_indoor && (key.starts_with("wall:") || key.starts_with("obj:")) {
            // Only unblock edges on the current indoor map when all exits are blocked (genuine locked room)
            let all_cur_blocked = self.edges.get(&self.current_map).is_some_and(|es| {
                !es.is_empty() && es.iter().all(|e| self.blocked_edges.contains(&e.edge_id))
            });
            if all_cur_blocked {
                let prefix = format!("{}->", self.current_map);
                self.blocked_edges.retain(|e| !e.starts_with(&prefix));
            }
        }
        self.interacted_keys.insert(key);
    }

    /// True if `edge_id` joins two rooms of the same map and was walked through
    /// this epoch. Such a door may show a text box each time, which every
    /// "blocked exit" rule mistakes for a refusal.
    pub fn is_proven_room_door(&self, edge_id: &str) -> bool {
        self.portal_dest_comp
            .iter()
            .any(|((from, _, e), (to, _))| e == edge_id && from == to)
    }

    pub fn mark_edge_blocked(&mut self, edge_id: String) {
        if self.is_proven_room_door(&edge_id) {
            return;
        }
        if std::env::var_os("PP_NAV_DEBUG").is_some() {
            eprintln!("[EDGE_BLOCKED {edge_id}]");
        }
        *self.door_refusals.entry(edge_id.clone()).or_insert(0) += 1;
        self.blocked_edges.insert(edge_id);
    }

    /// Record whether leaving an indoor non-service room yielded zero progress (no battles, no new
    /// components, no heals, no whiteout, no badge/epoch change). After 2 empty exits in the same
    /// milestone epoch, suppress the room in `epoch_exhausted_rooms` until the next milestone/capability epoch.
    pub fn record_indoor_exit_outcome(
        &mut self,
        prev_map: &str,
        progressed: bool,
        heal_committed: bool,
        battled_inside: bool,
    ) {
        if prev_map.is_empty() || self.service_maps.contains(prev_map) {
            return;
        }
        let is_outdoor = self.edges.get(prev_map).is_some_and(|es| {
            es.iter()
                .any(|e| matches!(e.kind, DynamicEdgeKind::Border { .. }))
        });
        if is_outdoor {
            return;
        }
        // Story-locked arena: entered and left with zero battles and zero
        // progress. A heal trip is not a failed attempt to retry the arena:
        // there was nothing to retry. Treat the arena as exhausted for this
        // epoch immediately instead of waiting for a second identical exit.
        // (stage_02 postmortem 20261220_1636: Petalburg Gym 1688-1751 had 0
        // battles; replay 20:03: Petalburg Gym 1558-1621 had 0 battles, then
        // the run went to the Pokemon Center (heal_committed=true), the gym
        // stayed an arena_retreat tier-0 target -> rw[2]=0.98 at Briney's
        // house, exit warp 0.872 beat Briney Interact 0.870.)
        if self.arena_maps.contains(prev_map)
            && !progressed
            && !battled_inside
            && !self.arena_whiteouts.contains_key(prev_map)
        {
            self.empty_exit_counts.remove(prev_map);
            self.epoch_exhausted_rooms.insert(prev_map.to_string());
            self.pending_object_maps.remove(prev_map);
            self.open_frontier_maps.remove(prev_map);
            self.arena_retreat_maps.remove(prev_map);
            // The next floor of the same place is no way out of it, and a trip to a nurse
            // says nothing about who is left inside.
            if !heal_committed && !self.arena_maps.contains(&self.current_map) {
                self.fightless_arenas
                    .insert(prev_map.to_string(), self.cur_badges);
            }
            return;
        }
        if progressed
            || heal_committed
            || battled_inside
            || self.arena_whiteouts.contains_key(prev_map)
        {
            self.empty_exit_counts.remove(prev_map);
            self.epoch_exhausted_rooms.remove(prev_map);
            if battled_inside {
                // Somebody was there to fight after all.
                self.fightless_arenas.remove(prev_map);
            }
            return;
        }
        let vc = self.visit_counts.get(prev_map).copied().unwrap_or(0);
        if vc == 0 {
            return;
        }
        let cnt = self
            .empty_exit_counts
            .entry(prev_map.to_string())
            .or_insert(0);
        *cnt = cnt.saturating_add(1);
        if *cnt >= 2 {
            self.epoch_exhausted_rooms.insert(prev_map.to_string());
            self.pending_object_maps.remove(prev_map);
            self.open_frontier_maps.remove(prev_map);
            self.arena_retreat_maps.remove(prev_map);
        }
    }

    pub fn record_edge_alias(&mut self, from_map: &str, edge_id: &str, actual_dest: &str) {
        let alias_info: Option<(String, Option<(i32, i32)>)> =
            self.edges.get(from_map).and_then(|es| {
                if es.iter().any(|x| x.dest_key == actual_dest) {
                    return None;
                }
                es.iter().find(|x| x.edge_id == edge_id).and_then(|e| {
                    (e.dest_key != actual_dest).then(|| {
                        let coords = match e.kind {
                            DynamicEdgeKind::Warp { x, y } => Some((x, y)),
                            DynamicEdgeKind::Border { .. } => None,
                        };
                        (e.dest_key.clone(), coords)
                    })
                })
            });
        if let Some((nom, coords)) = alias_info {
            let vc = self.visit_counts.entry(nom.clone()).or_insert(0);
            *vc += 1;
            self.epoch_visited.insert(nom.clone());
            if *vc >= 2 && !self.arena_maps.contains(&nom) && !self.service_maps.contains(&nom) {
                self.cleared_minor_rooms.insert(nom.clone());
            }
            if let Some(xy) = coords {
                self.used_warp_entries
                    .entry((from_map.to_string(), nom))
                    .or_default()
                    .push(xy);
            }
        }
    }

    pub fn record_warp_departure(
        &mut self,
        from_map: &str,
        dest_key: &str,
        edge_id: Option<&str>,
        last_xy: Option<(i32, i32)>,
    ) {
        let mut coords: Option<(i32, i32)> = None;
        if let Some(es) = self.edges.get(from_map) {
            if let Some(eid) = edge_id {
                if let Some(e) = es.iter().find(|x| x.edge_id == eid) {
                    if let DynamicEdgeKind::Warp { x, y } = e.kind {
                        coords = Some((x, y));
                    }
                }
            }
            if coords.is_none() {
                if let Some((lx, ly)) = last_xy {
                    coords = es
                        .iter()
                        .filter(|e| e.dest_key == dest_key)
                        .filter_map(|e| match e.kind {
                            DynamicEdgeKind::Warp { x, y } => {
                                Some(((x - lx).abs() + (y - ly).abs(), (x, y)))
                            }
                            _ => None,
                        })
                        .min_by_key(|(d, _)| *d)
                        .map(|(_, xy)| xy);
                }
            }
        }
        if let Some(xy) = coords {
            self.used_warp_entries
                .entry((from_map.to_string(), dest_key.to_string()))
                .or_default()
                .push(xy);
        }
    }

    pub fn warp_doorway_visits(&self, from_map: &str, dest_key: &str, x: i32, y: i32) -> u32 {
        self.used_warp_entries
            .get(&(from_map.to_string(), dest_key.to_string()))
            .map(|pts| {
                pts.iter()
                    .filter(|&&(px, py)| (px - x).abs() + (py - y).abs() <= 3)
                    .count() as u32
            })
            .unwrap_or(0)
    }

    pub fn mark_virtual_obstacle(&mut self, map_key: &str, x: i32, y: i32) {
        self.virtual_obstacles.insert((map_key.to_string(), x, y));
    }

    /// A tile a script pushed the player back from (dialog push-back): it is
    /// a permanent barrier for this session, so keep it even when the
    /// soft virtual_obstacles are cleared by unbox / empty-path recovery.
    pub fn mark_script_barrier(&mut self, map_key: &str, x: i32, y: i32) {
        self.script_barriers.insert((map_key.to_string(), x, y));
        self.virtual_obstacles.insert((map_key.to_string(), x, y));
    }

    pub fn reapply_script_barriers(&mut self) {
        for k in &self.script_barriers {
            self.virtual_obstacles.insert(k.clone());
        }
    }

    pub fn mark_blocked_move(&mut self, map_key: &str, fx: i32, fy: i32, tx: i32, ty: i32) {
        self.blocked_moves
            .insert((map_key.to_string(), fx, fy, tx, ty));
    }

    pub fn bfs_first_hop_to_pred<F>(&self, from: &str, pred: F) -> Option<String>
    where
        F: Fn(&str) -> bool,
    {
        let mut q = VecDeque::new();
        let mut first: HashMap<String, String> = HashMap::new();
        let mut seen = HashSet::new();
        seen.insert(from.to_string());
        if let Some(es) = self.edges.get(from) {
            for e in es {
                if self.blocked_edges.contains(&e.edge_id) {
                    continue;
                }
                if seen.insert(e.dest_key.clone()) {
                    first.insert(e.dest_key.clone(), e.edge_id.clone());
                    if !Self::is_unexplored_dest(&e.dest_key) {
                        q.push_back(e.dest_key.clone());
                    } else if pred(&e.dest_key) {
                        return Some(e.edge_id.clone());
                    }
                }
            }
        }
        while let Some(cur) = q.pop_front() {
            if pred(&cur) {
                return first.get(&cur).cloned();
            }
            let f_edge = first[&cur].clone();
            if let Some(es) = self.edges.get(&cur) {
                for e in es {
                    if self.blocked_edges.contains(&e.edge_id) {
                        continue;
                    }
                    if seen.insert(e.dest_key.clone()) {
                        first.insert(e.dest_key.clone(), f_edge.clone());
                        if !Self::is_unexplored_dest(&e.dest_key) {
                            q.push_back(e.dest_key.clone());
                        }
                    }
                }
            }
        }
        None
    }

    pub fn bfs_hops_to_pred<F>(&self, from: &str, pred: F) -> usize
    where
        F: Fn(&str) -> bool,
    {
        if pred(from) {
            return 0;
        }
        let mut q = VecDeque::new();
        let mut seen = HashSet::new();
        seen.insert(from.to_string());
        q.push_back((from.to_string(), 0usize));
        while let Some((cur, d)) = q.pop_front() {
            if let Some(es) = self.edges.get(&cur) {
                for e in es {
                    if self.blocked_edges.contains(&e.edge_id) {
                        continue;
                    }
                    if pred(&e.dest_key) {
                        return d + 1;
                    }
                    if !Self::is_unexplored_dest(&e.dest_key) && seen.insert(e.dest_key.clone()) {
                        q.push_back((e.dest_key.clone(), d + 1));
                    }
                }
            }
        }
        99
    }

    pub fn hops_to_heal_hub(&self, from: &str) -> usize {
        if self.heal_hubs.contains(from) && !self.non_heal_hubs.contains(from) {
            return 0;
        }
        let mut q = VecDeque::new();
        let mut seen = HashSet::new();
        seen.insert(from.to_string());
        q.push_back((from.to_string(), 0usize));
        while let Some((cur, d)) = q.pop_front() {
            if let Some(es) = self.edges.get(&cur) {
                for e in es {
                    if self.blocked_edges.contains(&e.edge_id) {
                        continue;
                    }
                    let is_known_heal = self.heal_hubs.contains(&e.dest_key)
                        && !self.non_heal_hubs.contains(&e.dest_key);
                    if is_known_heal {
                        return d + 1;
                    }
                    if seen.insert(e.dest_key.clone()) {
                        q.push_back((e.dest_key.clone(), d + 1));
                    }
                }
            }
        }
        99
    }

    pub fn hops_to_mart_hub(&self, from: &str) -> usize {
        if self.mart_hubs.contains(from) {
            return 0;
        }
        let mut q = VecDeque::new();
        let mut seen = HashSet::new();
        seen.insert(from.to_string());
        q.push_back((from.to_string(), 0usize));
        while let Some((cur, d)) = q.pop_front() {
            if let Some(es) = self.edges.get(&cur) {
                for e in es {
                    if self.blocked_edges.contains(&e.edge_id) {
                        continue;
                    }
                    let is_known_mart = self.mart_hubs.contains(&e.dest_key);
                    if is_known_mart {
                        return d + 1;
                    }
                    if seen.insert(e.dest_key.clone()) {
                        q.push_back((e.dest_key.clone(), d + 1));
                    }
                }
            }
        }
        99
    }

    pub fn resolve_edge_goal(&self, map: &LiveMapData, e: &DynamicEdge) -> Option<ExploreGoal> {
        match &e.kind {
            DynamicEdgeKind::Warp { x, y } => {
                let (tile, push) = resolve_warp_tile(map, *x, *y);
                Some(ExploreGoal::TraverseEdge {
                    dest_key: e.dest_key.clone(),
                    edge_id: e.edge_id.clone(),
                    tile,
                    push,
                })
            }
            DynamicEdgeKind::Border { dir } => {
                let eff_blk = self.effective_blocked_tiles();
                let conn = map.connections.iter().find(|c| {
                    c.direction.eq_ignore_ascii_case(dir)
                        && LiveMapData::canonical_key(&c.map) == e.dest_key
                });
                let (tile, btn) = if let Some(c) = conn {
                    find_border_to_offset_filtered(
                        map,
                        dir,
                        c.offset,
                        &eff_blk,
                        &self.blocked_border_tiles,
                    )?
                } else {
                    find_border_to_filtered(map, dir, &eff_blk, &self.blocked_border_tiles)?
                };
                Some(ExploreGoal::TraverseEdge {
                    dest_key: e.dest_key.clone(),
                    edge_id: e.edge_id.clone(),
                    tile,
                    push: Some(btn),
                })
            }
        }
    }

    #[allow(dead_code)]
    /// Select the next general exploration / interaction goal with ZERO hardcoded coordinates or quests.
    pub fn plan_next_goal(
        &mut self,
        map: &LiveMapData,
        avoid_grass: bool,
        need_heal: bool,
        want_shop: bool,
        recovery_target: Option<&str>,
        room_exit_blocked: bool,
        allow_wall_sweep: bool,
        party_lv: u32,
    ) -> Option<ExploreGoal> {
        self.plan_next_goal_sds(
            map,
            avoid_grass,
            if need_heal { 0.95 } else { 0.0 },
            if want_shop { 0.85 } else { 0.0 },
            [0.0; 6],
            if need_heal { 0.35 } else { 1.0 },
            recovery_target,
            None,
            room_exit_blocked,
            allow_wall_sweep,
            party_lv,
            None,
        )
    }

    /// SDS-enabled planner entrypoint receiving continuous urgencies, L1/L3 row boosts, and capabilities.
    #[allow(clippy::too_many_arguments)]
    pub fn plan_next_goal_sds(
        &mut self,
        map: &LiveMapData,
        avoid_grass: bool,
        heal_urgency: f32,
        shop_urgency: f32,
        row_boost: [f32; 6],
        hp_ratio: f32,
        recovery_target: Option<&str>,
        macro_target: Option<&str>,
        room_exit_blocked: bool,
        allow_wall_sweep: bool,
        party_lv: u32,
        caps: Option<&crate::macro_planner::PlayerCapabilities>,
    ) -> Option<ExploreGoal> {
        let high_heal = heal_urgency >= 0.50;
        if high_heal != self.last_need_heal {
            self.active_goal = None;
            self.last_need_heal = high_heal;
        }
        // Goal Hysteresis: continue pursuing active_goal on current map until done, unreachable, or timeout
        let max_goal_steps = ((map.width + map.height) * 2).clamp(45, 220) as u32;
        if let Some((gmap, goal, steps)) = self.active_goal.take() {
            if gmap == map.map_key {
                let valid = match &goal {
                    ExploreGoal::Interact { target, face, key } => {
                        let obj_still_present = if key.starts_with("obj:") {
                            let (dx, dy) = match face {
                                Button::Up => (0, -1),
                                Button::Down => (0, 1),
                                Button::Left => (-1, 0),
                                Button::Right => (1, 0),
                                _ => (0, 0),
                            };
                            let (ox, oy) = (target.0 + dx, target.1 + dy);
                            map.objects.iter().any(|o| (o.x, o.y) == (ox, oy))
                        } else {
                            true
                        };
                        obj_still_present
                            && !self.interacted_keys.contains(key)
                            && !self.virtual_obstacles.contains(&(
                                map.map_key.clone(),
                                target.0,
                                target.1,
                            ))
                            && astar_exact_field(
                                map,
                                *target,
                                &self.virtual_obstacles,
                                avoid_grass,
                                Some(&self.visit_heat),
                                Some(&self.blocked_moves),
                            )
                            .is_some()
                    }
                    ExploreGoal::TraverseEdge {
                        dest_key,
                        edge_id,
                        tile,
                        ..
                    } => {
                        let yield_to_arena_frontier = !high_heal
                            && !self.any_arena_needs_grind(party_lv)
                            && self.is_arena_map(map)
                            && !self.completed_map_keys.contains(&map.map_key)
                            && dest_key != &map.map_key
                            && !self.arena_maps.contains(dest_key)
                            && self.cur_map_has_frontier(map);
                        !yield_to_arena_frontier
                            && !self.blocked_edges.contains(edge_id)
                            && astar_exact_field(
                                map,
                                *tile,
                                &self.virtual_obstacles,
                                avoid_grass,
                                Some(&self.visit_heat),
                                Some(&self.blocked_moves),
                            )
                            .is_some()
                    }
                    ExploreGoal::WalkTile { target } => {
                        let live_npc_pending = !high_heal
                            && map.connections.is_empty()
                            && !map.has_service_counter()
                            && map.objects.iter().any(|o| {
                                o.movement_type == "VISUAL_LIVE_NPC"
                                    && !self
                                        .interacted_keys
                                        .contains(&Self::obj_key(&map.map_key, o))
                            });
                        let vh = self
                            .visit_heat
                            .get(&(map.map_key.clone(), target.0, target.1))
                            .copied()
                            .unwrap_or(0.0);
                        let stale_frontier = map.cell(target.0, target.1) == Some('.')
                            && (vh >= 2.4
                                || (steps >= 2
                                    && ![(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().any(
                                        |(dx, dy)| {
                                            map.cell(target.0 + dx, target.1 + dy) == Some('?')
                                        },
                                    )));
                        !live_npc_pending
                            && !stale_frontier
                            && map.player != *target
                            && astar_exact_field(
                                map,
                                *target,
                                &self.virtual_obstacles,
                                avoid_grass,
                                Some(&self.visit_heat),
                                Some(&self.blocked_moves),
                            )
                            .is_some()
                    }
                };
                if valid && steps < max_goal_steps {
                    let cap_hit = match &goal {
                        ExploreGoal::TraverseEdge { edge_id, .. } => {
                            let c = self.goal_attempt_steps.entry(edge_id.clone()).or_insert(0);
                            *c += 1;
                            if *c >= 95 {
                                self.blocked_edges.insert(edge_id.clone());
                                self.sds.observe_outcome(false, &map.map_key, &map.map_key);
                                true
                            } else {
                                false
                            }
                        }
                        ExploreGoal::Interact { key, .. }
                            if !key.starts_with("heal:") && !key.starts_with("shop:") =>
                        {
                            let c = self.goal_attempt_steps.entry(key.clone()).or_insert(0);
                            *c += 1;
                            let short_cap = *c >= 140;
                            // Every battle clears the counter above, so in a cave
                            // an unreachable character was chased forever. This
                            // total survives battles and restarts once used up.
                            let total = self.goal_total_steps.entry(key.clone()).or_insert(0);
                            *total += 1;
                            if short_cap || *total >= INTERACT_TOTAL_STEP_CAP {
                                *total = 0;
                                self.interacted_keys.insert(key.clone());
                                self.sds.observe_outcome(false, &map.map_key, &map.map_key);
                                true
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    if !cap_hit {
                        self.active_goal = Some((gmap, goal.clone(), steps + 1));
                        return Some(goal);
                    }
                }
                if steps >= max_goal_steps {
                    self.sds.observe_outcome(false, &map.map_key, &map.map_key);
                    match &goal {
                        ExploreGoal::Interact { target, key, .. } => {
                            let cnt = self.goal_timeouts.entry(key.clone()).or_insert(0);
                            *cnt = cnt.saturating_add(1);
                            if (map.player.0 - target.0).abs() + (map.player.1 - target.1).abs()
                                <= 2
                                || *cnt >= 2
                            {
                                self.interacted_keys.insert(key.clone());
                            }
                        }
                        ExploreGoal::TraverseEdge { edge_id, tile, .. } => {
                            let cnt = self.goal_timeouts.entry(edge_id.clone()).or_insert(0);
                            *cnt = cnt.saturating_add(1);
                            let has_virtual_blockers = self
                                .virtual_obstacles
                                .iter()
                                .any(|(m, _, _)| m == &map.map_key);
                            if (map.width * map.height) <= 200
                                || (map.player.0 - tile.0).abs() + (map.player.1 - tile.1).abs()
                                    <= 4
                                || has_virtual_blockers
                                || *cnt >= 2
                            {
                                self.blocked_edges.insert(edge_id.clone());
                            }
                        }
                        ExploreGoal::WalkTile { .. } => {}
                    }
                }
            }
        }
        let cur_has_frontier = self.cur_map_has_frontier(map);
        let has_non_service_reopen = self.edges.keys().any(|k| {
            k != &map.map_key
                && !Self::is_unexplored_dest(k)
                && !self.service_maps.contains(k)
                && !self.cleared_minor_rooms.contains(k)
                && !self.epoch_exhausted_rooms.contains(k)
        });
        if self.edges.len() >= 3
            && !cur_has_frontier
            && has_non_service_reopen
            && self
                .bfs_first_hop_to_pred(&map.map_key, |k| {
                    !self.epoch_visited.contains(k)
                        && !self.cleared_minor_rooms.contains(k)
                        && !self.epoch_exhausted_rooms.contains(k)
                })
                .is_none()
            && self
                .bfs_first_hop_to_pred(&map.map_key, |k| self.pending_object_maps.contains(k))
                .is_none()
            && self
                .bfs_first_hop_to_pred(&map.map_key, |k| {
                    self.visit_counts.get(k).copied().unwrap_or(0) == 0
                })
                .is_none()
            && self
                .bfs_first_hop_to_pred(&map.map_key, |k| {
                    self.open_frontier_maps.contains(k)
                        && !self.completed_map_keys.contains(k)
                        && !self.cleared_minor_rooms.contains(k)
                        && !self.epoch_exhausted_rooms.contains(k)
                        && !self.service_maps.contains(k)
                })
                .is_none()
        {
            self.epoch_visited.clear();
            self.epoch_visited.insert(map.map_key.clone());
            for sm in &self.service_maps {
                self.epoch_visited.insert(sm.clone());
            }
            self.wall_swept_maps.clear();
            let obj_prefix = format!("obj:{}:", map.map_key);
            let wander_prefix = format!("obj:wander:{}:", map.map_key);
            let wall_prefix = format!("wall:{}:", map.map_key);
            self.interacted_keys.retain(|k| {
                k.starts_with(&obj_prefix)
                    || k.starts_with(&wander_prefix)
                    || k.starts_with(&wall_prefix)
            });
            self.blocked_edges.clear();
            self.blocked_border_tiles.clear();
            self.virtual_obstacles.clear();
            self.reapply_script_barriers();
            self.temp_dynamic_obstacles.clear();
            self.blocked_obj_tiles.clear();
            self.blocked_moves.clear();
            self.goal_timeouts.clear();
            self.goal_attempt_steps.clear();
            self.transitions_since_new_map = 0;
            if !crate::macro_planner::MacroPlanner::is_map_looping(self) {
                self.sds.reset_on_epoch();
            }
        }
        if allow_wall_sweep
            && map.connections.is_empty()
            && !map.has_service_counter()
            && !self.is_arena_map(map)
            && (map.width * map.height) <= 120
            && !self.wall_swept_maps.contains(&map.map_key)
        {
            let any_wall_left = (1..map.height).any(|y| {
                (0..map.width).any(|x| {
                    let is_warp_tile = matches!(map.cell(x, y), Some('D' | 'S'))
                        || map.warps.iter().any(|w| (w.x, w.y) == (x, y));
                    let is_north_wall = map.cell(x, y - 1) == Some('#')
                        || self
                            .virtual_obstacles
                            .contains(&(map.map_key.clone(), x, y - 1));
                    !is_warp_tile
                        && is_north_wall
                        && map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                        && !self
                            .virtual_obstacles
                            .contains(&(map.map_key.clone(), x, y))
                        && !self
                            .interacted_keys
                            .contains(&format!("wall:{}:{x},{y}", map.map_key))
                        && astar_exact_field(
                            map,
                            (x, y),
                            &self.virtual_obstacles,
                            avoid_grass,
                            Some(&self.visit_heat),
                            Some(&self.blocked_moves),
                        )
                        .is_some()
                })
            });
            if !any_wall_left {
                self.wall_swept_maps.insert(map.map_key.clone());
            }
        }
        let mut chosen = self.select_new_goal(
            map,
            avoid_grass,
            heal_urgency,
            shop_urgency,
            row_boost,
            hp_ratio,
            recovery_target,
            macro_target,
            room_exit_blocked,
            allow_wall_sweep,
            party_lv,
            caps,
        );
        if chosen.is_none()
            && (!self.cleared_minor_rooms.is_empty() || !self.epoch_exhausted_rooms.is_empty())
        {
            self.cleared_minor_rooms.clear();
            self.epoch_exhausted_rooms.clear();
            self.empty_exit_counts.clear();
            chosen = self.select_new_goal(
                map,
                avoid_grass,
                heal_urgency,
                shop_urgency,
                row_boost,
                hp_ratio,
                recovery_target,
                macro_target,
                room_exit_blocked,
                allow_wall_sweep,
                party_lv,
                caps,
            );
        }
        if let Some(ref g) = chosen {
            let cap_hit = match g {
                ExploreGoal::TraverseEdge { edge_id, .. } => {
                    let c = self.goal_attempt_steps.entry(edge_id.clone()).or_insert(0);
                    *c += 1;
                    if *c >= 95 {
                        self.blocked_edges.insert(edge_id.clone());
                        true
                    } else {
                        false
                    }
                }
                ExploreGoal::Interact { key, .. }
                    if !key.starts_with("heal:") && !key.starts_with("shop:") =>
                {
                    let c = self.goal_attempt_steps.entry(key.clone()).or_insert(0);
                    *c += 1;
                    if *c >= 140 {
                        self.interacted_keys.insert(key.clone());
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if cap_hit {
                chosen = self.select_new_goal(
                    map,
                    avoid_grass,
                    heal_urgency,
                    shop_urgency,
                    row_boost,
                    hp_ratio,
                    recovery_target,
                    macro_target,
                    room_exit_blocked,
                    allow_wall_sweep,
                    party_lv,
                    caps,
                );
            }
        }
        if let Some(ref g) = chosen {
            self.active_goal = Some((map.map_key.clone(), g.clone(), 0));
        }
        chosen
    }

    #[allow(clippy::too_many_arguments)]
    fn select_new_goal(
        &mut self,
        map: &LiveMapData,
        avoid_grass: bool,
        heal_urgency: f32,
        shop_urgency: f32,
        row_boost: [f32; 6],
        hp_ratio: f32,
        recovery_target: Option<&str>,
        macro_target: Option<&str>,
        room_exit_blocked: bool,
        allow_wall_sweep: bool,
        party_lv: u32,
        caps: Option<&crate::macro_planner::PlayerCapabilities>,
    ) -> Option<ExploreGoal> {
        // Once the rotating-tile puzzle is solved, stepping on a switch would
        // undo it (the state is no longer the solver's win state -> solve None
        // -> purple loop).  Block the switch tiles in the walk graph so SDS
        // paths cannot cross them.
        let solved_sw: Vec<(i32, i32)> = match self.rotating_puzzle.as_ref() {
            Some(rp) if rp.map_key == map.map_key && rp.solved => {
                rp.switches.iter().map(|(t, _)| *t).collect()
            }
            _ => Vec::new(),
        };
        for (x, y) in solved_sw {
            self.virtual_obstacles.insert((map.map_key.clone(), x, y));
        }
        // Sootopolis ice puzzle: follow the Hamiltonian ice plan (each tile
        // once -> unlock the next stair pair).
        if let Some(ice) = self.ice_puzzle.as_mut() {
            if ice.map_key == map.map_key {
                if let Some(target) = ice.next_target(map.player) {
                    return Some(ExploreGoal::WalkTile { target });
                }
            }
        }
        // Rotating-tile puzzle plan: walk to the next switch tile in the
        // solver's sequence until the puzzle is solved (then normal SDS).
        let plan_vobs = &self.virtual_obstacles;
        let plan_mk = map.map_key.clone();
        if let Some(rp) = self.rotating_puzzle.as_mut() {
            if rp.map_key == map.map_key {
                if let Some(target) = rp.next_target() {
                    // Passable must match what A* actually walks: solid
                    // objects (trainers + the simulated statues) block.
                    // Treating 'N' as passable made the solver plan through
                    // trainer Blake (5,20); the player stalled at (6,20) with
                    // goal (1,23).
                    let blockers: Vec<(i32, i32)> = rp.blockers.clone();
                    // Statue objects are excluded from solids (map.objects may
                    // still hold the pre-press positions); use rp.statues, which
                    // the press has already updated.
                    let cur_statues: Vec<(i32, i32)> = rp.statues.clone();
                    let mut solids: std::collections::HashSet<(i32, i32)> = map
                        .solid_obstacles()
                        .iter()
                        .filter(|o| !o.graphics_id.contains("STATUE"))
                        .map(|o| (o.x, o.y))
                        .filter(|p| {
                            p.0 >= 0 && p.1 >= 0 && p.0 < map.width && p.1 < map.height
                        })
                        .filter(|p| *p != map.player)
                        .collect();
                    solids.extend(blockers.iter().copied());
                    // Switch tiles are actions, not corridor: stepping on any
                    // switch shifts the statues.  Only the current plan target
                    // may be stepped on; everything else must be avoided.
                    let sw_set: std::collections::HashSet<(i32, i32)> =
                        rp.switches.iter().map(|(t, _)| *t).collect();
                    let walkable = |x: i32, y: i32| {
                        map.cell(x, y)
                            .map(|c| {
                                c != '#' && c != 'D' && !solids.contains(&(x, y))
                                    && !cur_statues.contains(&(x, y))
                                    && !plan_vobs.contains(&(plan_mk.clone(), x, y))
                                    && (!sw_set.contains(&(x, y)) || (x, y) == target)
                            })
                            .unwrap_or(false)
                    };
                    let mut seen = std::collections::HashSet::new();
                    let mut q = std::collections::VecDeque::new();
                    seen.insert(map.player);
                    q.push_back(map.player);
                    while let Some((x, y)) = q.pop_front() {
                        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                            let n = (x + dx, y + dy);
                            if !seen.contains(&n) && walkable(n.0, n.1) {
                                seen.insert(n);
                                q.push_back(n);
                            }
                        }
                    }
                    // Sticky hop: recomputing every step flipped the hop
                    // ((9,18)->(1,23) but (8,18)->(9,18)) and walked the player
                    // back onto the warp -> endless bounce. Keep the chosen hop
                    // until it is reached or no longer in the reachable set.
                    let goal_tile = if seen.contains(&target) {
                        rp.hop = None;
                        Some(target)
                    } else if let Some(h) = rp.hop.filter(|h| *h != map.player && seen.contains(h)) {
                        Some(h)
                    } else {
                        let nh = rp.warp_hop_toward(&walkable, map.player, target);
                        rp.hop = nh;
                        nh
                    };
                    if let Some(goal_tile) = goal_tile {
                        if goal_tile == map.player {
                            // Standing on the switch/warp tile: coord-events and
                            // warps trigger on ENTER only, so step to a plain
                            // neighbour and come back (the plan often presses the
                            // same switch twice; a teleport also lands you ON the
                            // next warp tile).  The neighbour must be in the
                            // same walkable closure as the plan: a raw '.' cell
                            // may still hold a statue, blocker or stale virtual
                            // obstacle (stage_07: (7,6) held a statue -> the
                            // pilot bumped there forever).
                            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                                let n = (goal_tile.0 + dx, goal_tile.1 + dy);
                                if n != map.player && seen.contains(&n) {
                                    return Some(ExploreGoal::WalkTile { target: n });
                                }
                            }
                        } else {
                            return Some(ExploreGoal::WalkTile { target: goal_tile });
                        }
                    }
                    // No walkable route to the plan target: fall through to SDS
                    // (e.g. fight the trainer that blocks the corridor).
                }
            }
        }
        let mut sds = std::mem::take(&mut self.sds);
        let ctx = crate::sds_nav::SdsDecisionCtx {
            avoid_grass,
            heal_urgency,
            shop_urgency,
            row_boost,
            hp_ratio,
            recovery_target,
            macro_target,
            room_exit_blocked,
            allow_wall_sweep,
            party_lv,
            caps,
        };
        let res = crate::sds_nav::select_goal_sds(self, &mut sds, map, &ctx).map(|(g, _, _, _)| g);
        self.sds = sds;
        if let Some((mk, has_ff)) = self.sds.last_map_has_fresh_frontier.take() {
            if has_ff {
                self.open_frontier_maps.insert(mk);
            } else {
                self.open_frontier_maps.remove(&mk);
            }
        }
        if let Some(ExploreGoal::TraverseEdge { ref edge_id, .. }) = res {
            let cid = crate::sds_nav::compute_component_id(map);
            self.last_selected_edge.insert(
                map.map_key.clone(),
                (format!("{}#c{cid}", map.map_key), edge_id.clone()),
            );
        }
        res
    }

    /// All discovered map keys (visited maps + confirmed unblocked outgoing edge destinations).
    pub fn discovered_map_keys(&self) -> HashSet<String> {
        let mut out: HashSet<String> = self
            .edges
            .keys()
            .filter(|k| !Self::is_unexplored_dest(k))
            .cloned()
            .collect();
        for es in self.edges.values() {
            for e in es {
                if !self.blocked_edges.contains(&e.edge_id)
                    && !e.dest_key.is_empty()
                    && !Self::is_unexplored_dest(&e.dest_key)
                {
                    out.insert(e.dest_key.clone());
                }
            }
        }
        out
    }

    /// Rank BFS-reachable discovered maps for Tier 3 Cognitive `GOTO_MAP:*` options
    /// (unfinished ready arenas -> nearest frontier/unvisited maps -> topological hubs -> rest by hop distance).
    pub fn rank_cognitive_candidates(
        &self,
        cur_map: &str,
        is_map_loop: bool,
        party_lv: u32,
        max_n: usize,
    ) -> Vec<String> {
        let mut dist: HashMap<String, usize> = HashMap::new();
        let mut q = VecDeque::new();
        dist.insert(cur_map.to_string(), 0);
        q.push_back(cur_map.to_string());
        while let Some(u) = q.pop_front() {
            let d = dist[&u];
            if let Some(es) = self.edges.get(&u) {
                for e in es {
                    if self.blocked_edges.contains(&e.edge_id)
                        || e.dest_key.is_empty()
                        || Self::is_unexplored_dest(&e.dest_key)
                    {
                        continue;
                    }
                    if !dist.contains_key(&e.dest_key) {
                        dist.insert(e.dest_key.clone(), d + 1);
                        q.push_back(e.dest_key.clone());
                    }
                }
            }
        }
        let mut border_dests: HashSet<&str> = HashSet::new();
        for es in self.edges.values() {
            for e in es {
                if !self.blocked_edges.contains(&e.edge_id)
                    && matches!(e.kind, DynamicEdgeKind::Border { .. })
                    && !e.dest_key.is_empty()
                    && !Self::is_unexplored_dest(&e.dest_key)
                {
                    border_dests.insert(e.dest_key.as_str());
                }
            }
        }
        let mut cands: Vec<(u8, usize, String)> = Vec::new();
        for (k, d) in &dist {
            if *d == 0 || k == cur_map {
                continue;
            }
            if self.cleared_minor_rooms.contains(k)
                || self.epoch_exhausted_rooms.contains(k)
                || self.service_maps.contains(k)
            {
                continue;
            }
            // Left without a fight at this badge count and never lost there: nothing in
            // it has changed.
            if self.fightless_arenas.get(k) == Some(&self.cur_badges)
                && !self.arena_whiteouts.contains_key(k)
            {
                continue;
            }
            let vc = self.visit_counts.get(k).copied().unwrap_or(0);
            // Pending-object flags can stay stale in repeatedly visited
            // dead-end rooms (e.g. houses with unreachable/decoration objects).
            // Do not let JEV recovery keep selecting those rooms as GOTO_MAP
            // macro targets; fresh frontier/arena maps remain eligible.
            if self.pending_object_maps.contains(k)
                && vc >= 3
                && !self.open_frontier_maps.contains(k)
                && !self.arena_retreat_maps.contains(k)
            {
                continue;
            }
            // A visited room with no remaining reason to revisit (no unvisited
            // neighbor, no fresh pending objects, no unfinished arena, no open
            // frontier) is a dead-end house/shop room. Keep it out of JEV
            // GOTO_MAP options so recovery cannot keep sending SDS back there.
            let has_unvisited = self.has_unvisited_neighbor(k);
            let is_fresh_pending = self.pending_object_maps.contains(k) && vc <= 2;
            let is_open_frontier = self.open_frontier_maps.contains(k);
            // A milestone epoch is a capability/story advance. Maps visited
            // before this epoch may now contain the new objective (for example
            // a previously visited lab/town that was not worth revisiting
            // before the advance). Re-open them as low-priority cognitive
            // candidates once per epoch; visiting them marks epoch_visited and
            // they drop out again. This is domain-neutral: no map name or
            // stage id is consulted.
            let reopened_this_epoch = self.epoch > 0
                && !self.epoch_visited.contains(k)
                && self.reopenable_rooms.contains(k);
            let is_unfinished_arena = (self.arena_maps.contains(k)
                || self.arena_retreat_maps.contains(k))
                && !self.completed_map_keys.contains(k);
            if vc > 0
                && !reopened_this_epoch
                && !has_unvisited
                && !is_fresh_pending
                && !is_open_frontier
                && !is_unfinished_arena
            {
                continue;
            }
            let deg = self.edges.get(k).map_or(0, |e| e.len());
            let mut tier = if self.arena_retreat_maps.contains(k)
                && !self.completed_map_keys.contains(k)
                && !self.arena_needs_grind(k, party_lv)
            {
                0
            } else if (vc == 0 && !self.arena_needs_grind(k, party_lv))
                || self.has_unvisited_neighbor(k)
                || self.pending_object_maps.contains(k)
                || (self.open_frontier_maps.contains(k)
                    && !self.completed_map_keys.contains(k)
                    && !self.arena_needs_grind(k, party_lv))
            {
                1
            } else if deg >= 4
                || (*d <= 3
                    && !self.cleared_minor_rooms.contains(k)
                    && !self.epoch_exhausted_rooms.contains(k)
                    && !self.service_maps.contains(k)
                    && deg >= 2)
            {
                2
            } else {
                3
            };
            // During a detected A<->B loop, keep the return map available as
            // a fallback but do not let it outrank a fresh frontier merely
            // because its visit count is stale/zero.
            if is_map_loop && k == &self.prev_map && tier != 0 {
                tier = 3;
            }
            cands.push((tier, *d, k.clone()));
        }
        cands.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut out: Vec<String> = cands.iter().take(max_n).map(|x| x.2.clone()).collect();
        if max_n >= 4 {
            let extra_borders: Vec<String> = cands
                .iter()
                .skip(max_n)
                .filter(|(tier, _, k)| {
                    *tier > 0
                        && border_dests.contains(k.as_str())
                        && self.visit_counts.get(k).copied().unwrap_or(0) == 0
                        && !self.arena_needs_grind(k, party_lv)
                })
                .take(3)
                .map(|(_, _, k)| k.clone())
                .collect();
            if !extra_borders.is_empty() {
                let tier0_set: HashSet<&str> = cands
                    .iter()
                    .filter(|(t, _, _)| *t == 0)
                    .map(|(_, _, k)| k.as_str())
                    .collect();
                for bm in extra_borders {
                    if let Some(pos) = (1..out.len()).rev().find(|&idx| {
                        let k = out[idx].as_str();
                        let already_unvis_border = border_dests.contains(k)
                            && self.visit_counts.get(k).copied().unwrap_or(0) == 0;
                        !tier0_set.contains(k) && !already_unvis_border
                    }) {
                        out[pos] = bm;
                    }
                }
            }
        }
        out
    }
}

/// Pure-vision 15x9 tile grid + ego-memory prompt for the distilled indoor policy (`GpuTileVisionNet`).
pub fn build_indoor_policy_prompt_from_vision(
    tv: &pp_model::TileVisionGrid,
    map_key: &str,
    pos: (i32, i32),
    prev: char,
    vc: u8,
    h3: &str,
) -> String {
    let vcc = vc.min(3);
    let mut out = format!(
        "map={map_key} pos={},{} prev={prev} vc={vcc} h3={h3}",
        pos.0, pos.1
    );
    for dy in -4i32..=4 {
        for dx in -7i32..=7 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let tag = if dx.abs().max(dy.abs()) <= 3 {
                't'
            } else {
                'o'
            };
            let ch = if tv.luma_at(dx, dy) < 0.025 {
                'u'
            } else {
                match tv.char_at(dx, dy).unwrap_or('#') {
                    '.' | '~' => 'f',
                    '#' => 'x',
                    'W' => 'w',
                    'D' => 'd',
                    'N' => 'n',
                    '*' => 's',
                    '↓' | '←' | '→' => 'l',
                    _ => 'x',
                }
            };
            out.push_str(&format!(" {tag}{dx}_{dy}={ch}"));
        }
    }
    out
}

/// Phase-2 Pure Visual SLAM cell (EMA-smoothed 10-class posteriors + proprioceptive walk/bump memory).
#[derive(Debug, Clone)]
pub struct SlamCell {
    pub ema: [f32; pp_model::TILE_CLASSES],
    pub obs_count: u32,
    pub walked: bool,
    pub bumped: bool,
    pub false_warp: bool,
    pub false_warp_bumps: u8,
    pub ever_seen_floor: bool,
    pub false_npc: bool,
}

impl Default for SlamCell {
    fn default() -> Self {
        Self {
            ema: [0.0; pp_model::TILE_CLASSES],
            obs_count: 0,
            walked: false,
            bumped: false,
            false_warp: false,
            false_warp_bumps: 0,
            ever_seen_floor: false,
            false_npc: false,
        }
    }
}

impl SlamCell {
    pub fn best_char(&self) -> char {
        if self.bumped && !self.walked {
            return '#';
        }
        let mut best_i = 0usize;
        let mut best_v = f32::NEG_INFINITY;
        for (i, &p) in self.ema.iter().enumerate() {
            if self.walked && (i == 1 || i == 5) {
                continue;
            }
            if self.false_warp && i == 4 {
                continue;
            }
            if p > best_v {
                best_v = p;
                best_i = i;
            }
        }
        let ch = pp_model::TILE_CHARS.get(best_i).copied().unwrap_or('.');
        if self.walked && !LiveMapData::is_walkable_tile(ch) {
            '.'
        } else {
            ch
        }
    }
}

/// Online SLAM map anchored strictly at native map origin `(0, 0)` so `(px, py)` coordinates never shift.
#[derive(Debug, Clone)]
pub struct SlamMap {
    pub map_key: String,
    pub location: String,
    pub cells: HashMap<(i32, i32), SlamCell>,
    pub oob_walkable_north: HashSet<i32>,
    pub oob_walkable_west: HashSet<i32>,
    pub oob_blocked_north: HashSet<i32>,
    pub oob_blocked_west: HashSet<i32>,
    pub border_max_x: Option<i32>,
    pub border_max_y: Option<i32>,
    pub confirmed_conns: HashMap<String, String>,
    pub discovered_warps: HashMap<(i32, i32), String>,
    /// Transient dynamic-entity layer for moving NPCs observed on otherwise walkable floor.
    pub live_npcs: HashMap<(i32, i32), u8>,
    pub max_x: i32,
    pub max_y: i32,
}

impl SlamMap {
    pub fn new(map_key: &str, location: &str) -> Self {
        Self {
            map_key: map_key.to_string(),
            location: location.to_string(),
            cells: HashMap::new(),
            oob_walkable_north: HashSet::new(),
            oob_walkable_west: HashSet::new(),
            oob_blocked_north: HashSet::new(),
            oob_blocked_west: HashSet::new(),
            border_max_x: None,
            border_max_y: None,
            confirmed_conns: HashMap::new(),
            discovered_warps: HashMap::new(),
            live_npcs: HashMap::new(),
            max_x: 0,
            max_y: 0,
        }
    }

    pub fn clear_bumps(&mut self) {
        for c in self.cells.values_mut() {
            c.bumped = false;
        }
    }
}

/// Online multi-map Visual SLAM state replacing all Porymap preloads and RAM `metatile_info` / `visual_map`.
#[derive(Debug, Default, Clone)]
pub struct VisualSlamState {
    pub maps: HashMap<String, SlamMap>,
    pub last_loc: Option<String>,
    pub last_pos: Option<(i32, i32)>,
    pub pre_obs_ring: VecDeque<(u64, String, (i32, i32), SlamMap)>,
}

impl VisualSlamState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshots an existing SLAM map at `(obs_seq, map_key, pos)` before `observe_frame` mutates it.
    pub fn snapshot_before_observe(&mut self, obs_seq: u64, map_key: &str, pos: (i32, i32)) {
        if let Some(existing) = self.maps.get(map_key) {
            self.pre_obs_ring
                .push_back((obs_seq, map_key.to_string(), pos, existing.clone()));
            while self.pre_obs_ring.len() > 4 {
                self.pre_obs_ring.pop_front();
            }
        }
    }

    /// Restores the earliest recent snapshot matching `(map_key, pos)` within `max_age` steps,
    /// erasing transient non-overworld (e.g. battle-wipe) stamps while keeping `pos` walked.
    pub fn rollback_recent_at(
        &mut self,
        cur_obs_seq: u64,
        max_age: u64,
        map_key: &str,
        pos: (i32, i32),
    ) -> bool {
        let Some(idx) = self.pre_obs_ring.iter().position(|(seq, mk, p, _)| {
            mk == map_key && *p == pos && cur_obs_seq.saturating_sub(*seq) <= max_age
        }) else {
            return false;
        };
        let was_walked = self
            .maps
            .get(map_key)
            .and_then(|m| m.cells.get(&pos))
            .is_some_and(|c| c.walked);
        let mut restored = self.pre_obs_ring[idx].3.clone();
        if was_walked {
            let c = restored.cells.entry(pos).or_default();
            c.walked = true;
            c.bumped = false;
            c.ema[1] = 0.0;
            c.ema[5] = 0.0;
            if c.obs_count == 0 {
                c.ema[0] = 1.0;
                c.obs_count = 1;
            }
        }
        self.maps.insert(map_key.to_string(), restored);
        self.pre_obs_ring.clear();
        true
    }

    /// Clears buffered pre-observation SLAM snapshots across map transitions or whiteouts.
    pub fn clear_pre_obs_ring(&mut self) {
        self.pre_obs_ring.clear();
    }

    pub fn observe_frame(
        &mut self,
        location: &str,
        pos: (i32, i32),
        tv: &pp_model::TileVisionGrid,
    ) {
        let map_key = LiveMapData::canonical_key(location);
        if map_key.is_empty() || pos.0 < 0 || pos.1 < 0 {
            return;
        }
        let batch_prev = self
            .last_loc
            .as_deref()
            .filter(|&loc| loc == map_key.as_str())
            .and(self.last_pos);
        let m = self
            .maps
            .entry(map_key.clone())
            .or_insert_with(|| SlamMap::new(&map_key, location));
        if !location.is_empty() {
            m.location = location.to_string();
        }
        m.max_x = m.max_x.max(pos.0);
        m.max_y = m.max_y.max(pos.1);

        if let Some(prev) = batch_prev {
            let md = (pos.0 - prev.0).abs() + (pos.1 - prev.1).abs();
            if (prev.0 == pos.0 || prev.1 == pos.1) && (2..=10).contains(&md) {
                let sx = (pos.0 - prev.0).signum();
                let sy = (pos.1 - prev.1).signum();
                for s in 1..md {
                    let ix = prev.0 + sx * s;
                    let iy = prev.1 + sy * s;
                    if ix >= 0 && iy >= 0 {
                        m.max_x = m.max_x.max(ix);
                        m.max_y = m.max_y.max(iy);
                        let ic = m.cells.entry((ix, iy)).or_default();
                        ic.walked = true;
                        ic.bumped = false;
                        ic.ema[1] = 0.0;
                        ic.ema[5] = 0.0;
                        if ic.obs_count == 0 || ic.best_char() != 'D' {
                            ic.ema[0] = ic.ema[0].max(1.0);
                        }
                        ic.obs_count = ic.obs_count.max(1);
                    }
                }
            }
        }

        let cur_cell = m.cells.entry(pos).or_default();
        cur_cell.walked = true;
        cur_cell.bumped = false;
        cur_cell.ema[1] = 0.0;
        cur_cell.ema[5] = 0.0;
        if cur_cell.obs_count == 0 {
            cur_cell.ema[0] = 1.0;
            cur_cell.obs_count = 1;
        }
        let cur_best = cur_cell.best_char();
        if cur_best == '*' {
            m.clear_bumps();
        }
        let lit_cells = tv.lumas.iter().filter(|&&l| l >= 0.025).count();
        let is_lit_room = lit_cells * 100 >= pp_model::TILE_CELLS * 25;

        m.live_npcs.retain(|&pt, ttl| {
            if *ttl == 0 || pt == pos {
                false
            } else {
                *ttl -= 1;
                *ttl > 0
            }
        });

        for dy in -4i32..=4 {
            for dx in -7i32..=7 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let wx = pos.0 + dx;
                let wy = pos.1 + dy;
                let luma = tv.luma_at(dx, dy);
                if wy == -1 && wx >= 0 {
                    if !m.oob_blocked_north.contains(&wx) {
                        if dx.abs() <= 2
                            && dy.abs() <= 2
                            && matches!(tv.char_at(dx, dy), Some('#' | 'W'))
                        {
                            m.oob_walkable_north.remove(&wx);
                        } else if luma >= 0.035
                            && dx.abs() <= 4
                            && dy.abs() <= 3
                            && matches!(tv.char_at(dx, dy), Some('.' | '~'))
                        {
                            m.oob_walkable_north.insert(wx);
                        }
                    }
                    continue;
                }
                if wx == -1 && wy >= 0 {
                    if !m.oob_blocked_west.contains(&wy) {
                        if dx.abs() <= 2
                            && dy.abs() <= 2
                            && matches!(tv.char_at(dx, dy), Some('#' | 'W'))
                        {
                            m.oob_walkable_west.remove(&wy);
                        } else if luma >= 0.035
                            && dx.abs() <= 4
                            && dy.abs() <= 3
                            && matches!(tv.char_at(dx, dy), Some('.' | '~'))
                        {
                            m.oob_walkable_west.insert(wy);
                        }
                    }
                    continue;
                }
                if wx < 0 || wy < 0 {
                    continue;
                }
                if m.border_max_x.is_some_and(|bx| wx > bx)
                    || m.border_max_y.is_some_and(|by| wy > by)
                {
                    continue;
                }
                if luma < 0.025 {
                    // In lit rooms, pitch-black 8-neighborhood void around an indoor wall/border seals cleanly;
                    // in dark spotlight rooms, preserve unobserved '?' (`obs_count == 0`) while clearing transient ghosts (`obs_count <= 2`).
                    let cardinal_void = dx.abs() + dy.abs() == 1 && luma < 0.015;
                    let lit_diag_void =
                        is_lit_room && dx.abs() <= 1 && dy.abs() <= 1 && luma < 0.018;
                    if lit_diag_void {
                        let c = m.cells.entry((wx, wy)).or_default();
                        if !c.walked
                            && c.best_char() != 'D'
                            && (c.obs_count == 0 || (cardinal_void && c.obs_count <= 2))
                        {
                            c.ema = [0.0; pp_model::TILE_CLASSES];
                            c.ema[1] = 1.0;
                            c.obs_count = c.obs_count.max(1);
                            m.max_x = m.max_x.max(wx);
                            m.max_y = m.max_y.max(wy);
                        }
                    } else if cardinal_void {
                        if let Some(c) = m.cells.get_mut(&(wx, wy)) {
                            if !c.walked
                                && c.best_char() != 'D'
                                && c.obs_count >= 1
                                && c.obs_count <= 2
                            {
                                c.ema = [0.0; pp_model::TILE_CLASSES];
                                c.ema[1] = 1.0;
                                m.max_x = m.max_x.max(wx);
                                m.max_y = m.max_y.max(wy);
                            }
                        }
                    }
                    continue;
                }
                let d_inf = dx.abs().max(dy.abs());
                let d_l1 = dx.abs() + dy.abs();
                let low_lit_spotlight = lit_cells * 100 < pp_model::TILE_CELLS * 55;
                let touches_pitch_dark = d_inf >= 2
                    && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .into_iter()
                        .any(|(ox, oy)| {
                            let (nx, ny) = (dx + ox, dy + oy);
                            (-7..=7).contains(&nx)
                                && (-4..=4).contains(&ny)
                                && tv.luma_at(nx, ny) < 0.015
                        });
                if touches_pitch_dark && low_lit_spotlight && luma < 0.28 {
                    continue;
                }
                let Some(probs) = tv.probs_at(dx, dy) else {
                    continue;
                };
                m.max_x = m.max_x.max(wx);
                m.max_y = m.max_y.max(wy);
                let cell = m.cells.entry((wx, wy)).or_default();
                let had_seen_floor = cell.ever_seen_floor
                    && !cell.false_npc
                    && !m.discovered_warps.contains_key(&(wx, wy))
                    && cell.best_char() != 'D';
                let mut alpha = match (d_inf, d_l1) {
                    (_, 1) => 0.72,
                    (1, _) => 0.50,
                    (2, _) => 0.30,
                    _ => 0.22,
                };
                if low_lit_spotlight && d_inf >= 2 && touches_pitch_dark {
                    alpha *= 0.45;
                }
                if cell.obs_count == 0 {
                    cell.ema.copy_from_slice(probs);
                } else {
                    for (e, &p) in cell.ema.iter_mut().zip(probs.iter()) {
                        *e = (1.0 - alpha) * *e + alpha * p;
                    }
                }
                if cell.walked {
                    cell.ema[1] = 0.0;
                    cell.ema[5] = 0.0;
                }
                if cell.false_warp {
                    cell.ema[4] = 0.0;
                }
                cell.obs_count = cell.obs_count.saturating_add(1);
                if probs[0] >= 0.65 && probs[5] < 0.15 {
                    cell.ever_seen_floor = true;
                }
                if (!cell.false_npc
                    && probs[5] >= 0.44
                    && (tv.char_at(dx, dy) == Some('N') || probs[5] >= 0.48))
                    || (had_seen_floor && d_l1 == 1 && probs[1] >= 0.55 && probs[0] < 0.25)
                {
                    m.live_npcs.insert((wx, wy), 5);
                } else if probs[5] < 0.12 && probs[0] >= 0.55 {
                    m.live_npcs.remove(&(wx, wy));
                }
            }
        }
    }

    pub fn record_bump(&mut self, map_key: &str, target: (i32, i32)) {
        let Some(m) = self.maps.get_mut(map_key) else {
            return;
        };
        if target.0 < 0 || target.1 < 0 {
            return;
        }
        let is_confirmed_warp = m.discovered_warps.contains_key(&target);
        let c = m.cells.entry(target).or_default();
        if !c.walked && !matches!(c.best_char(), 'D' | '*' | 'N') {
            c.bumped = true;
            c.ema[1] = c.ema[1].max(0.95);
            if c.obs_count == 0 {
                c.obs_count = 1;
            }
        } else if !c.walked && c.best_char() == 'D' && !is_confirmed_warp {
            c.false_warp_bumps = c.false_warp_bumps.saturating_add(1);
            if c.false_warp_bumps >= 2 {
                c.false_warp = true;
                c.ema[4] = 0.0;
                c.bumped = true;
                c.ema[1] = c.ema[1].max(0.95);
                if c.obs_count == 0 {
                    c.obs_count = 1;
                }
            }
        }
    }

    /// Clears temporary bump-induced wall locks on the 4 cardinal neighbors of `center`,
    /// preserving true visual walls (`bumped == false`) so `observe_frame` can re-classify open tiles.
    pub fn clear_bumps_near(&mut self, map_key: &str, center: (i32, i32)) -> bool {
        let Some(m) = self.maps.get_mut(map_key) else {
            return false;
        };
        let mut cleared = false;
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let pt = (center.0 + dx, center.1 + dy);
            if let Some(c) = m.cells.get_mut(&pt) {
                if c.bumped {
                    c.bumped = false;
                    c.ema[1] = 0.0;
                    if c.ema[0] <= 0.0 {
                        c.ema[0] = 0.5;
                    }
                    c.obs_count = c.obs_count.min(1);
                    cleared = true;
                }
            }
        }
        cleared
    }

    pub fn mark_false_live_npc(&mut self, map_key: &str, pt: (i32, i32)) {
        if let Some(m) = self.maps.get_mut(map_key) {
            m.live_npcs.remove(&pt);
            if let Some(c) = m.cells.get_mut(&pt) {
                c.false_npc = true;
                c.ema[5] = 0.0;
            }
        }
    }

    pub fn clear_live_npcs(&mut self, map_key: &str) {
        if let Some(m) = self.maps.get_mut(map_key) {
            m.live_npcs.clear();
        }
    }

    pub fn mark_false_warp(&mut self, map_key: &str, tile: (i32, i32)) {
        let Some(m) = self.maps.get_mut(map_key) else {
            return;
        };
        for dx in -1i32..=1 {
            for dy in -1i32..=1 {
                if dx.abs() + dy.abs() <= 1 {
                    let pt = (tile.0 + dx, tile.1 + dy);
                    if let Some(c) = m.cells.get_mut(&pt) {
                        if dx == 0 && dy == 0 {
                            c.false_warp = true;
                            c.ema[4] = 0.0;
                        }
                    }
                    m.discovered_warps.remove(&pt);
                }
            }
        }
    }

    pub fn mark_false_oob(&mut self, map_key: &str, dir: Button, tile: (i32, i32)) {
        let Some(m) = self.maps.get_mut(map_key) else {
            return;
        };
        match dir {
            Button::Up if tile.1 == 0 => {
                m.oob_walkable_north.remove(&tile.0);
                m.oob_blocked_north.insert(tile.0);
            }
            Button::Left if tile.0 == 0 => {
                m.oob_walkable_west.remove(&tile.1);
                m.oob_blocked_west.insert(tile.1);
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_transition(
        &mut self,
        prev_loc: &str,
        prev_pos: (i32, i32),
        last_dir: Button,
        cur_loc: &str,
        cur_pos: (i32, i32),
        saw_dark: bool,
        was_move: bool,
        was_battle: bool,
        tv_cur: &pp_model::TileVisionGrid,
    ) {
        let pk = LiveMapData::canonical_key(prev_loc);
        let ck = LiveMapData::canonical_key(cur_loc);
        if was_battle || pk.is_empty() || ck.is_empty() || pk == ck {
            return;
        }
        let step_ahead = match last_dir {
            Button::Up => (prev_pos.0, prev_pos.1 - 1),
            Button::Down => (prev_pos.0, prev_pos.1 + 1),
            Button::Left => (prev_pos.0 - 1, prev_pos.1),
            Button::Right => (prev_pos.0 + 1, prev_pos.1),
            _ => prev_pos,
        };
        let departing_door = self.maps.get(&pk).is_some_and(|pm| {
            pm.discovered_warps.contains_key(&step_ahead)
                || pm.discovered_warps.contains_key(&prev_pos)
                || pm
                    .cells
                    .get(&step_ahead)
                    .is_some_and(|c| c.best_char() == 'D')
                || pm
                    .cells
                    .get(&prev_pos)
                    .is_some_and(|c| c.best_char() == 'D')
        });
        let seamless_dir = if !saw_dark && was_move && !departing_door {
            match last_dir {
                Button::Up if prev_pos.1 <= 4 && cur_pos.1 >= prev_pos.1 + 4 => {
                    Some(("north", "south"))
                }
                Button::Down if cur_pos.1 <= 4 && prev_pos.1 >= cur_pos.1 + 4 => {
                    Some(("south", "north"))
                }
                Button::Left if prev_pos.0 <= 4 && cur_pos.0 >= prev_pos.0 + 4 => {
                    Some(("west", "east"))
                }
                Button::Right if cur_pos.0 <= 4 && prev_pos.0 >= cur_pos.0 + 4 => {
                    Some(("east", "west"))
                }
                _ => None,
            }
        } else {
            None
        };

        if let Some((out_d, in_d)) = seamless_dir {
            {
                let pm = self
                    .maps
                    .entry(pk.clone())
                    .or_insert_with(|| SlamMap::new(&pk, prev_loc));
                pm.confirmed_conns.insert(out_d.to_string(), ck.clone());
                if out_d == "south" && cur_pos.1 == 0 {
                    pm.border_max_y = Some(prev_pos.1);
                    pm.max_y = prev_pos.1;
                    pm.cells.retain(|&(_, y), _| y <= prev_pos.1);
                } else if out_d == "east" && cur_pos.0 == 0 {
                    pm.border_max_x = Some(prev_pos.0);
                    pm.max_x = prev_pos.0;
                    pm.cells.retain(|&(x, _), _| x <= prev_pos.0);
                }
            }
            {
                let cm = self
                    .maps
                    .entry(ck.clone())
                    .or_insert_with(|| SlamMap::new(&ck, cur_loc));
                cm.confirmed_conns.insert(in_d.to_string(), pk.clone());
                if in_d == "south" && prev_pos.1 == 0 {
                    cm.border_max_y = Some(cm.border_max_y.map_or(cur_pos.1, |v| v.max(cur_pos.1)));
                    cm.max_y = cm.max_y.max(cur_pos.1);
                } else if in_d == "east" && prev_pos.0 == 0 {
                    cm.border_max_x = Some(cm.border_max_x.map_or(cur_pos.0, |v| v.max(cur_pos.0)));
                    cm.max_x = cm.max_x.max(cur_pos.0);
                }
                let mark_walked = |cells: &mut HashMap<(i32, i32), SlamCell>, pt: (i32, i32)| {
                    let c = cells.entry(pt).or_default();
                    c.walked = true;
                    c.bumped = false;
                    c.ema[0] = c.ema[0].max(1.0);
                    c.ema[1] = 0.0;
                    c.obs_count = c.obs_count.max(1);
                };
                if in_d == "north" && cur_pos.1 > 0 {
                    for y in 0..=cur_pos.1 {
                        mark_walked(&mut cm.cells, (cur_pos.0, y));
                    }
                } else if in_d == "west" && cur_pos.0 > 0 {
                    for x in 0..=cur_pos.0 {
                        mark_walked(&mut cm.cells, (x, cur_pos.1));
                    }
                }
            }
            return;
        }

        // Warp / door / stairs / exit mat transition
        if prev_pos.0 >= 0 && prev_pos.1 >= 0 {
            let pm = self
                .maps
                .entry(pk.clone())
                .or_insert_with(|| SlamMap::new(&pk, prev_loc));
            let step_ahead = match last_dir {
                Button::Up => (prev_pos.0, prev_pos.1 - 1),
                Button::Down => (prev_pos.0, prev_pos.1 + 1),
                Button::Left => (prev_pos.0 - 1, prev_pos.1),
                Button::Right => (prev_pos.0 + 1, prev_pos.1),
                _ => prev_pos,
            };
            let ahead_is_door = pm
                .cells
                .get(&step_ahead)
                .is_some_and(|c| c.best_char() == 'D');
            let prev_has_horiz_door = [(-1, 0), (1, 0)].into_iter().any(|(dx, dy)| {
                pm.cells
                    .get(&(prev_pos.0 + dx, prev_pos.1 + dy))
                    .is_some_and(|c| c.best_char() == 'D')
            });
            let prev_is_door = pm
                .cells
                .get(&prev_pos)
                .is_some_and(|c| c.best_char() == 'D')
                || (last_dir == Button::Down
                    && pm.discovered_warps.contains_key(&prev_pos)
                    && (ahead_is_door || prev_has_horiz_door));
            // Scripted NPC/cutscene teleports (e.g., boat rides) occur with was_move == false on non-door tiles:
            // never mint synthetic walk-on warp edges on open ground from those transitions.
            if was_move || ahead_is_door || prev_is_door {
                let departure_pt = if prev_is_door && last_dir == Button::Down {
                    prev_pos
                } else if ahead_is_door {
                    step_ahead
                } else {
                    prev_pos
                };
                pm.discovered_warps.insert(departure_pt, ck.clone());
                // Snap any adjacent partner mat ('D' within 8-neighborhood, horizontal-only when stepping Down off a doormat)
                let mut partners = Vec::new();
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        if prev_is_door && last_dir == Button::Down && dy != 0 {
                            continue;
                        }
                        let pt = (departure_pt.0 + dx, departure_pt.1 + dy);
                        if pm.cells.get(&pt).is_some_and(|c| c.best_char() == 'D') {
                            partners.push(pt);
                        }
                    }
                }
                for pt in partners {
                    pm.discovered_warps.entry(pt).or_insert_with(|| ck.clone());
                }
                if prev_is_door
                    && step_ahead != prev_pos
                    && step_ahead.0 >= 0
                    && step_ahead.1 >= 0
                    && (last_dir == Button::Down || !ahead_is_door)
                {
                    let should_seal = pm.cells.get(&step_ahead).is_none_or(|c| !c.walked);
                    if should_seal {
                        pm.discovered_warps.remove(&step_ahead);
                        let c = pm.cells.entry(step_ahead).or_default();
                        c.ema = [0.0; pp_model::TILE_CLASSES];
                        c.ema[1] = 1.0;
                        c.obs_count = c.obs_count.max(1);
                    }
                }
            }
        }
        if cur_pos.0 >= 0 && cur_pos.1 >= 0 {
            let cm = self
                .maps
                .entry(ck.clone())
                .or_insert_with(|| SlamMap::new(&ck, cur_loc));
            let on_door = tv_cur.char_at(0, 0) == Some('D')
                || cm.cells.get(&cur_pos).is_some_and(|c| c.best_char() == 'D');
            let north_is_door = cm
                .cells
                .get(&(cur_pos.0, cur_pos.1 - 1))
                .is_some_and(|c| c.best_char() == 'D')
                || tv_cur.char_at(0, -1) == Some('D');
            if was_move || on_door || north_is_door {
                let arrival_pt = if !on_door && north_is_door {
                    (cur_pos.0, cur_pos.1 - 1)
                } else {
                    cur_pos
                };
                cm.discovered_warps.insert(arrival_pt, pk);
            }
        }
    }

    pub fn synthesize_live_map(&self, location: &str, player: (i32, i32)) -> LiveMapData {
        let map_key = LiveMapData::canonical_key(location);
        let Some(m) = self.maps.get(&map_key) else {
            let w = (player.0 + 3).max(15);
            let h = (player.1 + 3).max(9);
            let mut grid = vec![vec!['?'; w as usize]; h as usize];
            if (0..w).contains(&player.0) && (0..h).contains(&player.1) {
                grid[player.1 as usize][player.0 as usize] = '.';
            }
            return LiveMapData {
                location: location.to_string(),
                map_key,
                player,
                grid,
                width: w,
                height: h,
                warps: Vec::new(),
                objects: Vec::new(),
                connections: Vec::new(),
                has_puzzle_tiles: false,
            };
        };

        let width = m
            .border_max_x
            .map_or(m.max_x.max(player.0) + 2, |bx| bx + 1)
            .max(player.0 + 1)
            .max(1);
        let height = m
            .border_max_y
            .map_or(m.max_y.max(player.1) + 2, |by| by + 1)
            .max(player.1 + 1)
            .max(1);
        let mut grid = vec![vec!['?'; width as usize]; height as usize];
        let mut objects = Vec::new();
        let mut raw_doors = Vec::new();
        let mut has_puzzle_tiles = false;

        for (&(x, y), cell) in &m.cells {
            if x < 0 || y < 0 || x >= width || y >= height {
                continue;
            }
            let ch = cell.best_char();
            grid[y as usize][x as usize] = ch;
            if ch == '*' {
                has_puzzle_tiles = true;
            } else if ch == 'N' && (x, y) != player {
                objects.push(ObjInfo {
                    x,
                    y,
                    graphics_id: "VISUAL_OBJ".to_string(),
                    movement_type: "VISUAL_OBJ".to_string(),
                    trainer_type: String::new(),
                    range_x: 0,
                    range_y: 0,
                });
            } else if ch == 'D' && !cell.false_warp {
                raw_doors.push((x, y));
            }
        }
        for &npc_xy in m.live_npcs.keys() {
            let (nx, ny) = npc_xy;
            if (0..width).contains(&nx)
                && (0..height).contains(&ny)
                && npc_xy != player
                && !m.discovered_warps.contains_key(&npc_xy)
                && grid[ny as usize][nx as usize] != 'D'
            {
                grid[ny as usize][nx as usize] = 'N';
                if let Some(existing) = objects.iter_mut().find(|o| (o.x, o.y) == npc_xy) {
                    existing.graphics_id = "VISUAL_LIVE_NPC".to_string();
                    existing.movement_type = "VISUAL_LIVE_NPC".to_string();
                } else {
                    objects.push(ObjInfo {
                        x: nx,
                        y: ny,
                        graphics_id: "VISUAL_LIVE_NPC".to_string(),
                        movement_type: "VISUAL_LIVE_NPC".to_string(),
                        trainer_type: String::new(),
                        range_x: 0,
                        range_y: 0,
                    });
                }
            }
        }
        if (0..width).contains(&player.0) && (0..height).contains(&player.1) {
            let cur = grid[player.1 as usize][player.0 as usize];
            if !LiveMapData::is_walkable_tile(cur) {
                grid[player.1 as usize][player.0 as usize] = '.';
            }
        }

        let mut warps: Vec<WarpInfo> = Vec::new();
        for (&(wx, wy), dest) in &m.discovered_warps {
            if (0..width).contains(&wx) && (0..height).contains(&wy) {
                if matches!(grid[wy as usize][wx as usize], '?' | '.') {
                    grid[wy as usize][wx as usize] = 'D';
                }
                warps.push(WarpInfo {
                    x: wx,
                    y: wy,
                    dest_map: dest.clone(),
                });
            }
        }
        let has_floor_nbr = |x: i32, y: i32| -> bool {
            [(0, 1), (0, -1), (1, 0), (-1, 0)]
                .into_iter()
                .any(|(ox, oy)| {
                    let (nx, ny) = (x + ox, y + oy);
                    (0..width).contains(&nx)
                        && (0..height).contains(&ny)
                        && matches!(
                            grid[ny as usize][nx as usize],
                            '.' | '~' | 'S' | '↓' | '←' | '→' | '↑'
                        )
                })
        };
        raw_doors.sort_by_key(|&(x, y)| (!has_floor_nbr(x, y), std::cmp::Reverse(y), x));
        for (dx, dy) in raw_doors {
            if m.discovered_warps.contains_key(&(dx, dy)) {
                continue;
            }
            // Skip duplicate half of a 2-tile exit mat if already covered (either discovered or earlier raw_door)
            let partner_covered = warps.iter().any(|w| {
                let dx_a = (w.x - dx).abs();
                let dy_a = (w.y - dy).abs();
                if !DynamicWorldGraph::is_unexplored_dest(&w.dest_map) {
                    dx_a <= 1 && dy_a <= 1
                } else {
                    dx_a + dy_a <= 1
                }
            });
            if partner_covered {
                continue;
            }
            warps.push(WarpInfo {
                x: dx,
                y: dy,
                dest_map: format!("__UNEXPLORED_WARP_{}_{}_{}", m.map_key, dx, dy),
            });
        }
        warps.sort_by_key(|w| (w.y, w.x));
        objects.sort_by_key(|o| (o.y, o.x));

        let mut connections: Vec<ConnInfo> = m
            .confirmed_conns
            .iter()
            .map(|(d, dest)| ConnInfo {
                direction: d.clone(),
                map: dest.clone(),
                offset: 0,
            })
            .collect();
        if !m.confirmed_conns.contains_key("north")
            && m.oob_walkable_north.iter().any(|&x| {
                !m.oob_blocked_north.contains(&x)
                    && (0..width).contains(&x)
                    && LiveMapData::is_walkable_tile(grid[0][x as usize])
            })
        {
            connections.push(ConnInfo {
                direction: "north".to_string(),
                map: format!("__UNEXPLORED_BORDER_NORTH_{}", m.map_key),
                offset: 0,
            });
        }
        if !m.confirmed_conns.contains_key("west")
            && m.oob_walkable_west.iter().any(|&y| {
                !m.oob_blocked_west.contains(&y)
                    && (0..height).contains(&y)
                    && LiveMapData::is_walkable_tile(grid[y as usize][0])
            })
        {
            connections.push(ConnInfo {
                direction: "west".to_string(),
                map: format!("__UNEXPLORED_BORDER_WEST_{}", m.map_key),
                offset: 0,
            });
        }
        connections.sort_by(|a, b| a.direction.cmp(&b.direction));

        LiveMapData {
            location: if m.location.is_empty() {
                location.to_string()
            } else {
                m.location.clone()
            },
            map_key: m.map_key.clone(),
            player,
            grid,
            width,
            height,
            warps,
            objects,
            connections,
            has_puzzle_tiles,
        }
    }
}

#[cfg(test)]
mod warp_tests_2 {
    use super::*;

    fn mk_map(rows: &[&str]) -> LiveMapData {
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let height = grid.len() as i32;
        let width = grid[0].len() as i32;
        LiveMapData {
            location: "TEST".to_string(),
            map_key: "TEST".to_string(),
            player: (1, 1),
            grid,
            width,
            height,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        }
    }

    #[test]
    fn resolve_warp_tile_bottom_exit_never_pushes_sideways() {
        // Mirrors PetalburgWoods bottom exit (16,39)/(17,39) where '#' is to the left/right
        let m = mk_map(&["######", "#....#", "#..DD#", "#..DD#"]);
        assert_eq!(resolve_warp_tile(&m, 3, 3), ((3, 3), Some(Button::Down)));
        assert_eq!(resolve_warp_tile(&m, 4, 3), ((4, 3), Some(Button::Down)));
    }

    #[test]
    fn resolve_warp_tile_north_s_pad_pushes_down() {
        // Mirrors Route104 (10,31)/(11,31) where 'S' is directly north at y=0
        let m = mk_map(&["#SS#", "#DD#", "####"]);
        assert_eq!(resolve_warp_tile(&m, 1, 1), ((1, 0), Some(Button::Down)));
        assert_eq!(resolve_warp_tile(&m, 2, 1), ((2, 0), Some(Button::Down)));
    }

    #[test]
    fn resolve_warp_tile_south_s_pad_pushes_up() {
        // Mirrors PetalburgWoods north exit (14,4)/(15,4)
        let m = mk_map(&["#DD#", "#SS#", "#..#"]);
        assert_eq!(resolve_warp_tile(&m, 1, 0), ((1, 1), Some(Button::Up)));
        assert_eq!(resolve_warp_tile(&m, 2, 0), ((2, 1), Some(Button::Up)));
    }

    #[test]
    fn rank_cognitive_candidates_prefers_frontier_over_distant_alphabetical() {
        let mut g = DynamicWorldGraph::new();
        let edge = |dest: &str| DynamicEdge {
            edge_id: format!("e->{dest}"),
            kind: DynamicEdgeKind::Border {
                dir: "north".into(),
            },
            dest_key: dest.to_string(),
        };
        // Unreachable one-way intro map
        g.edges
            .insert("INTRO_ONEWAY".into(), vec![edge("AAA_START_HOUSE")]);
        // Distant alphabetical house 3 hops away
        g.edges
            .insert("AAA_START_HOUSE".into(), vec![edge("TOWN_A")]);
        g.edges.insert(
            "TOWN_A".into(),
            vec![edge("ROUTE_X"), edge("AAA_START_HOUSE")],
        );
        // Current map ROUTE_X <-> PREV_TUNNEL (looping), with TOWN_A having an unvisited neighbor
        g.edges
            .insert("ROUTE_X".into(), vec![edge("PREV_TUNNEL"), edge("TOWN_A")]);
        g.edges.insert("PREV_TUNNEL".into(), vec![edge("ROUTE_X")]);
        g.edges.insert(
            "TOWN_A".into(),
            vec![
                edge("ROUTE_X"),
                edge("AAA_START_HOUSE"),
                edge("UNVISITED_GYM"),
            ],
        );
        g.visit_counts.insert("ROUTE_X".into(), 2);
        g.visit_counts.insert("TOWN_A".into(), 1);
        g.visit_counts.insert("AAA_START_HOUSE".into(), 2);
        g.prev_map = "PREV_TUNNEL".into();

        let ranked = g.rank_cognitive_candidates("ROUTE_X", true, 20, 4);
        assert!(!ranked.contains(&"INTRO_ONEWAY".to_string()));
        // Loop context must not hard-hide the previous map: it can still hold
        // the frontier needed for progress. It must only lose priority to a
        // genuinely better frontier candidate.
        assert_ne!(ranked.first().map(|s| s.as_str()), Some("PREV_TUNNEL"));
        assert_eq!(ranked.first().map(|s| s.as_str()), Some("TOWN_A"));
    }

    #[test]
    fn rank_cognitive_candidates_excludes_stale_repeated_pending_rooms() {
        let edge = |dest: &str| DynamicEdge {
            edge_id: format!("e->{dest}"),
            dest_key: dest.to_string(),
            kind: DynamicEdgeKind::Warp { x: 1, y: 1 },
        };
        let mut g = DynamicWorldGraph::new();
        g.edges
            .insert("TOWN".into(), vec![edge("HOUSE"), edge("ROUTE")]);
        g.edges.insert("HOUSE".into(), vec![edge("TOWN")]);
        g.edges
            .insert("ROUTE".into(), vec![edge("TOWN"), edge("NEWAREA")]);
        g.edges.insert("NEWAREA".into(), vec![edge("ROUTE")]);
        g.visit_counts.insert("TOWN".into(), 2);
        g.visit_counts.insert("HOUSE".into(), 3);
        g.visit_counts.insert("ROUTE".into(), 1);
        g.pending_object_maps.insert("HOUSE".into());

        let ranked = g.rank_cognitive_candidates("TOWN", false, 20, 8);
        assert!(
            !ranked.contains(&"HOUSE".to_string()),
            "stale pending room visited 3+ times must not remain a JEV macro target: {ranked:?}"
        );
        assert!(ranked.contains(&"NEWAREA".to_string()) || ranked.contains(&"ROUTE".to_string()));
        assert!(!g.room_sweep_allowed("HOUSE"));
        g.arena_maps.insert("HOUSE".into());
        assert!(g.room_sweep_allowed("HOUSE"));
        g.arena_maps.remove("HOUSE");
        g.open_frontier_maps.insert("HOUSE".into());
        assert!(g.room_sweep_allowed("HOUSE"));

        // A freshly visited pending room (visit_count < 3) stays eligible.
        let mut fresh = DynamicWorldGraph::new();
        fresh.edges.insert("TOWN".into(), vec![edge("HOUSE")]);
        fresh.edges.insert("HOUSE".into(), vec![edge("TOWN")]);
        fresh.visit_counts.insert("TOWN".into(), 1);
        fresh.visit_counts.insert("HOUSE".into(), 1);
        fresh.pending_object_maps.insert("HOUSE".into());
        assert!(fresh
            .rank_cognitive_candidates("TOWN", false, 20, 8)
            .contains(&"HOUSE".to_string()));
    }

    #[test]
    fn rank_cognitive_candidates_excludes_visited_dead_end_rooms() {
        let warp = |to: &str| DynamicEdge {
            edge_id: format!("w->{to}"),
            dest_key: to.to_string(),
            kind: DynamicEdgeKind::Warp { x: 1, y: 1 },
        };
        let mut g = DynamicWorldGraph::new();
        g.edges.insert(
            "TOWN".into(),
            vec![warp("HOUSE"), warp("ROUTE"), warp("ARENA"), warp("FRESH")],
        );
        g.edges.insert("HOUSE".into(), vec![warp("TOWN")]);
        g.edges
            .insert("ROUTE".into(), vec![warp("TOWN"), warp("NEWAREA")]);
        g.edges.insert("ARENA".into(), vec![warp("TOWN")]);
        g.edges.insert("FRESH".into(), vec![warp("TOWN")]);
        g.visit_counts.insert("TOWN".into(), 3);
        g.visit_counts.insert("HOUSE".into(), 2);
        g.visit_counts.insert("ROUTE".into(), 2);
        g.visit_counts.insert("ARENA".into(), 2);
        g.visit_counts.insert("FRESH".into(), 1);
        g.arena_maps.insert("ARENA".into());
        g.pending_object_maps.insert("FRESH".into());

        let ranked = g.rank_cognitive_candidates("TOWN", false, 20, 8);
        assert!(
            !ranked.contains(&"HOUSE".to_string()),
            "visited dead-end house with no frontier/pending/arena must be excluded: {ranked:?}"
        );
        assert!(ranked.contains(&"NEWAREA".to_string()));
        assert!(ranked.contains(&"ROUTE".to_string()));
        assert!(ranked.contains(&"ARENA".to_string()));
        assert!(ranked.contains(&"FRESH".to_string()));
    }

    #[test]
    fn untried_exit_is_judged_per_door_even_when_both_lead_to_the_same_route() {
        let mut m = mk_map(&["#D###", "#...#", "#...#", "#...#", "#...#", "#...#", "###D#"]);
        m.map_key = "FOREST".into();
        m.player = (3, 5);
        m.warps = vec![
            WarpInfo { x: 1, y: 0, dest_map: "ROUTE".into() },
            WarpInfo { x: 3, y: 6, dest_map: "ROUTE".into() },
        ];
        let mut g = DynamicWorldGraph::new();
        g.current_map = "ROUTE".into();
        g.visit_counts.insert("ROUTE".into(), 3);
        g.observe_map(&m, 1);
        assert!(g.has_untried_exit(&m), "the far door was never used");
        g.record_warp_departure("FOREST", "ROUTE", None, Some((1, 1)));
        assert!(!g.has_untried_exit(&m));
    }

    #[test]
    fn unreachable_character_is_given_up_even_when_battles_reset_the_attempt_count() {
        let mut m = mk_map(&["#######", "#.....#", "#.....#", "#######"]);
        m.map_key = "CAVE".into();
        m.player = (1, 1);
        m.objects = vec![ObjInfo {
            x: 5,
            y: 1,
            graphics_id: "GFX_WOMAN".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        }];
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        let mut ticks = 0;
        while !g.interacted_keys.contains("obj:CAVE:5,1") {
            g.plan_next_goal(&m, false, false, false, None, false, false, 20);
            ticks += 1;
            if ticks % 20 == 0 {
                // What a battle exit does to the planner.
                g.active_goal = None;
                g.goal_attempt_steps.clear();
            }
            assert!(ticks < 2 * INTERACT_TOTAL_STEP_CAP, "never gave up");
        }
        assert!(ticks > 140, "a normal walk with battles must not be cut short");
    }

    #[test]
    fn numeric_walking_loop_is_recognised_as_a_patrol() {
        // Mr. Briney (50) chasing Peeko (51) around the table.
        let v = serde_json::json!({
            "success": true, "location": "HOUSE", "player": {"x": 1, "y": 1},
            "grid": ["#####", "#P..#", "#...#", "#####"], "warps": [], "connections": [],
            "objects": [
                {"x": 2, "y": 2, "graphics_id": 21, "movement_type": 50},
                {"x": 3, "y": 2, "graphics_id": 9, "movement_type": 8}
            ]
        });
        let m = LiveMapData::from_json(&v).unwrap();
        assert!(m.is_patrolling_key("obj:HOUSE:2,2"));
        assert!(!m.is_patrolling_key("obj:HOUSE:3,2"));
        assert!(m.solid_obstacles().is_empty(), "a patrol is not a wall");
    }

    #[test]
    fn rock_with_numeric_movement_type_still_closes_the_corridor() {
        // Rusturf Tunnel as sent by the server: one of the two rocks carries
        // movement_type 8 instead of a name.
        let v = serde_json::json!({
            "success": true, "location": "CAVE", "player": {"x": 1, "y": 1},
            "grid": ["#######", "#P....#", "#.....#", "#######"],
            "warps": [], "connections": [],
            "objects": [
                {"x": 3, "y": 1, "graphics_id": "OBJ_EVENT_GFX_BREAKABLE_ROCK", "movement_type": 8, "trainer_type": "TRAINER_TYPE_NONE"},
                {"x": 3, "y": 2, "graphics_id": "OBJ_EVENT_GFX_BREAKABLE_ROCK", "movement_type": "MOVEMENT_TYPE_LOOK_AROUND", "trainer_type": "TRAINER_TYPE_NONE"},
                {"x": 2, "y": 2, "graphics_id": 77, "movement_type": 8}
            ]
        });
        let m = LiveMapData::from_json(&v).unwrap();
        assert_eq!(m.solid_obstacles().len(), 2, "both rocks, not the ghost");
        assert!(astar_exact(&m, (5, 1), &HashSet::new(), false).is_none());
        assert!(astar_exact(&m, (2, 2), &HashSet::new(), false).is_some());
    }

    #[test]
    fn arriving_through_a_door_clears_its_blocked_mark() {
        let mut g = DynamicWorldGraph::new();
        let rows = ["#######", "#..#..#", "#######"];
        let mut m = mk_map(&rows);
        m.player = (1, 1);
        let (room_a, _) = g.observe_component(&m);
        g.note_portal_attempt(&m.map_key, room_a, "door");
        g.mark_edge_blocked("door".into());
        g.mark_edge_blocked("other".into());
        // The text box closes late and the player appears in the next room.
        m.player = (4, 1);
        g.observe_component(&m);
        assert!(!g.blocked_edges.contains("door"));
        assert!(g.blocked_edges.contains("other"));
        // From now on no rule may block it; doors to other maps still can be.
        g.mark_edge_blocked("door".into());
        assert!(!g.blocked_edges.contains("door"));
        g.portal_dest_comp
            .insert((m.map_key.clone(), room_a, "exit".into()), ("TOWN".into(), 1));
        g.mark_edge_blocked("exit".into());
        assert!(g.blocked_edges.contains("exit"));
    }

    #[test]
    fn resume_goes_to_the_right_half_of_a_route_cut_by_a_forest() {
        let mut g = DynamicWorldGraph::new();
        let mut walked = |m: &str, c: u32, e: &str, dm: &str, dc: u32| {
            g.portal_dest_comp
                .insert((m.into(), c, e.into()), (dm.into(), dc));
        };
        walked("TOWN", 1, "west", "ROUTE", 20);
        walked("ROUTE", 20, "south_door", "FOREST", 5);
        walked("ROUTE", 20, "east", "TOWN", 1);
        walked("FOREST", 5, "side_door", "ROUTE", 20);
        walked("FOREST", 5, "north_door", "ROUTE", 10);
        g.current_step = 100;
        g.set_resume(Some(("ROUTE".into(), 10)));
        assert_eq!(g.resume_first_hop("TOWN", 1).as_deref(), Some("west"));
        // Same map key as the target, but the wrong half: keep going.
        assert_eq!(g.resume_first_hop("ROUTE", 20).as_deref(), Some("south_door"));
        assert_eq!(g.resume_first_hop("FOREST", 5).as_deref(), Some("north_door"));
        assert_eq!(g.resume_first_hop("ROUTE", 10), None);
        // Arriving disarms the return trip.
        let m = mk_map(&["#####", "#...#", "#####"]);
        let here = (m.map_key.clone(), crate::sds_nav::compute_component_id(&m));
        g.set_resume(Some(here));
        g.observe_component(&m);
        assert!(g.resume_comp.is_none() && g.resume_arrived);
        g.set_resume(Some(("ROUTE".into(), 10)));
        g.current_step = 100 + RESUME_MAX_STEPS;
        assert_eq!(g.resume_first_hop("TOWN", 1), None);
    }

    #[test]
    fn wild_battle_forgets_only_the_step_it_interrupted() {
        let mut g = DynamicWorldGraph::new();
        for (m, x, y) in [("CAVE", 24, 5), ("CAVE", 11, 5), ("ROUTE", 1, 1)] {
            g.virtual_obstacles.insert((m.into(), x, y));
        }
        g.forget_blocks_after_battle("CAVE", Some((10, 5)));
        assert!(g.virtual_obstacles.contains(&("CAVE".into(), 24, 5)));
        assert!(!g.virtual_obstacles.contains(&("CAVE".into(), 11, 5)));
        // Trainer battle or whiteout: the whole map is learned again.
        g.forget_blocks_after_battle("CAVE", None);
        assert!(!g.virtual_obstacles.contains(&("CAVE".into(), 24, 5)));
        assert!(g.virtual_obstacles.contains(&("ROUTE".into(), 1, 1)));
    }

    #[test]
    fn the_faster_search_finds_the_same_paths() {
        // Pseudo-random maps with walls, water, grass, ledges, doors, people, blocked tiles
        // and levels: every path must match the old search step for step.
        let mut seed = 20_261_226u64;
        let mut roll = move |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let mut found = 0;
        for round in 0..400 {
            let (w, h) = (6 + roll(20) as i32, 6 + roll(16) as i32);
            let key = format!("MAZE{round}");
            let glyphs: Vec<char> = "..........~~###W↓←→*D".chars().collect();
            let grid: Vec<Vec<char>> = (0..h)
                .map(|_| (0..w).map(|_| glyphs[roll(glyphs.len() as u64) as usize]).collect())
                .collect();
            let mut spot = || (roll(w as u64) as i32, roll(h as u64) as i32);
            let (player, goal) = (spot(), spot());
            let objects = (0..4)
                .map(|i| {
                    let (x, y) = spot();
                    ObjInfo {
                        x,
                        y,
                        graphics_id: "OBJ_EVENT_GFX_MAN_1".into(),
                        movement_type: if i % 2 == 0 { "MOVEMENT_TYPE_WANDER_AROUND".into() } else { "MOVEMENT_TYPE_FACE_DOWN".into() },
                        trainer_type: if i == 3 { "TRAINER_TYPE_NORMAL".into() } else { "TRAINER_TYPE_NONE".into() },
                        range_x: 0,
                        range_y: 0,
                    }
                })
                .collect();
            let blocked: HashSet<_> = (0..5).map(|i| { let (x, y) = spot(); (if i == 0 { "ELSEWHERE".to_string() } else { key.clone() }, x, y) }).collect();
            let moves: HashSet<_> = (0..12).map(|_| { let (x, y) = spot(); (key.clone(), x, y, x + 1, y) }).collect();
            let heat: HashMap<_, _> = (0..15).map(|i| { let (x, y) = spot(); ((key.clone(), x, y), i as f32 * 0.7) }).collect();
            let map = LiveMapData {
                location: key.clone(),
                map_key: key.clone(),
                player,
                width: w,
                height: h,
                grid,
                warps: vec![],
                objects,
                connections: vec![],
                has_puzzle_tiles: false,
            };
            if round % 2 == 0 {
                let raw: Vec<Vec<Vec<u8>>> = (0..h)
                    .map(|_| (0..w).map(|_| vec![1, 0, 0, [3, 3, 3, 4, 0, 15][roll(6) as usize]]).collect())
                    .collect();
                crate::elevation::refresh(&serde_json::json!({"map": {"porymap": {"raw_tiles": raw}}}), &key);
            }
            let avoid = round % 3 == 0;
            let (h_opt, m_opt) = ((round % 4 != 0).then_some(&heat), (round % 5 != 0).then_some(&moves));
            let fast = astar_path_field(&map, goal, &blocked, avoid, h_opt, m_opt);
            assert_eq!(fast, astar_path_reference(&map, goal, &blocked, avoid, h_opt, m_opt), "round {round}");
            found += usize::from(!fast.is_empty());
        }
        assert!(found > 200, "most mazes lead somewhere: {found}");
    }

    #[test]
    fn a_path_goes_round_a_change_of_elevation() {
        let map = LiveMapData {
            location: "BRIDGETOWN".into(),
            map_key: "BRIDGETOWN".into(),
            player: (0, 0),
            width: 3,
            height: 4,
            grid: vec![vec!['.'; 3]; 4],
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let path = |m: &LiveMapData| {
            astar_path_field(m, (0, 1), &HashSet::new(), false, None, None).len()
        };
        assert_eq!(path(&map), 1);
        // The top row is a bridge (4), the yard below lies at 3; the stairs are at (2, 1).
        let rows = [[4, 4, 4], [3, 3, 0], [3, 3, 3], [3, 3, 3]];
        let raw: Vec<Vec<Vec<u8>>> = rows
            .iter()
            .map(|r| r.iter().map(|e| vec![1, 0, 0, *e]).collect())
            .collect();
        crate::elevation::refresh(
            &serde_json::json!({"map": {"porymap": {"raw_tiles": raw}}}),
            "BRIDGETOWN",
        );
        assert_eq!(path(&map), 5, "over the stairs");
    }

    #[test]
    fn a_path_can_lead_down_and_under_the_bridge() {
        // A bridge (4) crosses the way (3) in the middle column; the ladder (0) at the
        // right end leads down. From the bridge to the yard north of it.
        let rows = [[3, 3, 3, 3], [4, 15, 4, 0], [3, 3, 3, 3]];
        let map = LiveMapData {
            location: "TREETOWN".into(),
            map_key: "TREETOWN".into(),
            player: (0, 1),
            width: 4,
            height: 3,
            grid: ["#.##", "....", "#..."].iter().map(|r| r.chars().collect()).collect(),
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let raw: Vec<Vec<Vec<u8>>> = rows
            .iter()
            .map(|r| r.iter().map(|e| vec![1, 0, 0, *e]).collect())
            .collect();
        crate::elevation::refresh(
            &serde_json::json!({"map": {"porymap": {"raw_tiles": raw}}}),
            "TREETOWN",
        );
        let path = |m: &LiveMapData| {
            astar_path_field(m, (1, 0), &HashSet::new(), false, None, None)
        };
        use Button::{Down, Left, Right, Up};
        // Straight up from the crossing is refused: along, down the ladder, back below.
        assert_eq!(path(&map), vec![Right, Right, Right, Down, Left, Left, Up, Up]);
        // Standing on the crossing itself, the level decides.
        let mut below = map.clone();
        below.player = (1, 1);
        crate::elevation::note_walker("TREETOWN", 1, 2);
        crate::elevation::note_walker("TREETOWN", 1, 1);
        assert_eq!(path(&below), vec![Up]);
        crate::elevation::note_walker("TREETOWN", 0, 1);
        crate::elevation::note_walker("TREETOWN", 1, 1);
        assert_eq!(path(&below).len(), 7);
    }

    #[test]
    fn training_starts_at_once_when_a_level_is_known_to_help() {
        let mut g = DynamicWorldGraph::new();
        g.arena_maps.insert("GYM".into());
        g.grass_maps.insert("ROUTE".into());
        assert_eq!(g.record_arena_whiteout("GYM", 14, Some(16)), 2);
        assert!(g.any_arena_needs_grind(14));
        assert!(g.any_arena_needs_grind(15), "one level is not enough");
        assert!(!g.any_arena_needs_grind(16));
        assert!(!g.arena_training_done(15));
        assert!(g.arena_training_done(16));
        g.on_party_level_up(16);
        assert!(!g.arena_training_done(16), "announced once");
    }

    #[test]
    fn no_training_is_asked_for_when_there_is_no_place_for_it() {
        let mut g = DynamicWorldGraph::new();
        g.arena_maps.insert("LEAGUE".into());
        for lv in [66, 66, 67] {
            assert_eq!(g.record_arena_whiteout("LEAGUE", lv, None), 1);
        }
        assert!(!g.any_arena_needs_grind(66));
    }

    #[test]
    fn a_gym_left_without_a_fight_waits_for_the_next_badge() {
        let mut g = DynamicWorldGraph::new();
        let edge = |from: &str, to: &str| DynamicEdge {
            edge_id: format!("{from}->warp:0:{to}@1,1"),
            dest_key: to.into(),
            kind: DynamicEdgeKind::Warp { x: 1, y: 1 },
        };
        g.edges.insert("TOWN".into(), vec![edge("TOWN", "GYM")]);
        g.edges.insert("GYM".into(), vec![edge("GYM", "TOWN")]);
        g.arena_maps.insert("GYM".into());
        g.open_frontier_maps.insert("GYM".into());
        g.cur_badges = 1;
        let offered = |g: &DynamicWorldGraph| {
            g.rank_cognitive_candidates("TOWN", false, 20, 6)
                .iter()
                .any(|k| k.contains("GYM"))
        };
        assert!(offered(&g));
        g.record_indoor_exit_outcome("GYM", false, false, false);
        // A milestone somewhere else re-opens rooms, but not this one.
        g.epoch_exhausted_rooms.clear();
        g.open_frontier_maps.insert("GYM".into());
        assert!(!offered(&g));
        g.cur_badges = 2;
        assert!(offered(&g));
    }

    #[test]
    fn finished_training_reopens_the_arena_that_was_lost_twice() {
        let mut g = DynamicWorldGraph::new();
        g.arena_maps.insert("GYM".into());
        g.grass_maps.insert("ROUTE".into());
        g.interacted_keys.insert("obj:GYM:5,2".into());
        g.interacted_keys.insert("obj:TOWN:1,1".into());
        g.record_arena_whiteout("GYM", 15, None);
        // One loss: retry is handled by the retreat logic, no training needed.
        g.epoch_exhausted_rooms.insert("GYM".into());
        g.on_party_level_up(16);
        assert!(g.epoch_exhausted_rooms.contains("GYM"));
        // Second loss: training is required, then the arena must come back.
        g.record_arena_whiteout("GYM", 16, None);
        assert!(g.arena_needs_grind("GYM", 16));
        g.on_party_level_up(17);
        assert!(!g.arena_needs_grind("GYM", 17));
        assert!(g.arena_retreat_maps.contains("GYM"));
        assert!(!g.epoch_exhausted_rooms.contains("GYM"));
        assert!(!g.interacted_keys.contains("obj:GYM:5,2"));
        assert!(g.interacted_keys.contains("obj:TOWN:1,1"));
        // A story advance during training keeps the rematch, but still drops a
        // retreat to a place that never beat us.
        g.arena_retreat_maps.insert("CAVE".into());
        g.observe_map(&mk_map(&["#####", "#...#", "#####"]), 5);
        assert!(g.arena_retreat_maps.contains("GYM"));
        assert!(!g.arena_retreat_maps.contains("CAVE"));
        // Fires once per training: a later level-up does not pull back again.
        g.arena_retreat_maps.clear();
        g.on_party_level_up(18);
        assert!(!g.arena_retreat_maps.contains("GYM"));
    }

    #[test]
    fn milestone_epoch_reopens_previously_visited_story_room_for_cognitive_planning() {
        let warp = |to: &str| DynamicEdge {
            edge_id: format!("w->{to}"),
            dest_key: to.to_string(),
            kind: DynamicEdgeKind::Warp { x: 1, y: 1 },
        };
        let mut g = DynamicWorldGraph::new();
        g.edges
            .insert(
                "TOWN".into(),
                vec![warp("OLD_HOUSE"), warp("TINY_HOUSE"), warp("ROUTE")],
            );
        g.edges
            .insert("OLD_HOUSE".into(), vec![warp("TOWN")]);
        g.edges
            .insert("TINY_HOUSE".into(), vec![warp("TOWN")]);
        g.edges
            .insert("ROUTE".into(), vec![warp("TOWN"), warp("NEWAREA")]);
        g.edges.insert("NEWAREA".into(), vec![warp("ROUTE")]);
        g.visit_counts.insert("TOWN".into(), 3);
        g.visit_counts.insert("OLD_HOUSE".into(), 3);
        g.visit_counts.insert("TINY_HOUSE".into(), 3);
        g.visit_counts.insert("ROUTE".into(), 1);

        // Before any milestone epoch, a visited dead-end room stays hidden
        // (existing anti-loop behavior).
        let before = g.rank_cognitive_candidates("TOWN", false, 20, 8);
        assert!(!before.contains(&"OLD_HOUSE".to_string()), "{before:?}");

        // A milestone/capability advance reopens maps not yet visited in the
        // new epoch so JEV can choose a previously visited story location.
        g.epoch = 4;
        g.epoch_visited.insert("TOWN".into());
        g.reopenable_rooms.insert("OLD_HOUSE".into());
        let reopened = g.rank_cognitive_candidates("TOWN", false, 20, 8);
        assert!(
            reopened.contains(&"OLD_HOUSE".to_string()),
            "epoch advance must re-open previously visited rooms: {reopened:?}"
        );
        assert!(
            !reopened.contains(&"TINY_HOUSE".to_string()),
            "a tiny dead-end house must never be reopened: {reopened:?}"
        );

        // Once revisited in this epoch, it drops out again.
        g.epoch_visited.insert("OLD_HOUSE".into());
        let after_visit = g.rank_cognitive_candidates("TOWN", false, 20, 8);
        assert!(!after_visit.contains(&"OLD_HOUSE".to_string()), "{after_visit:?}");
    }

    #[test]
    fn multi_map_cycle_clears_blocked_edges_after_12_transitions() {
        let mut g = DynamicWorldGraph::new();
        let mk_named = |nm: &str| LiveMapData {
            location: nm.to_string(),
            map_key: nm.to_string(),
            player: (2, 2),
            grid: vec![vec!['.'; 5]; 5],
            width: 5,
            height: 5,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let maps = ["A", "B", "C"];
        for nm in maps {
            g.observe_map(&mk_named(nm), 0);
        }
        g.mark_edge_blocked("A->warp:0:GYM@1,1".to_string());
        for i in 0..12 {
            g.observe_map(&mk_named(maps[i % 3]), 0);
        }
        assert!(g.blocked_edges.is_empty());
    }

    #[test]
    fn map_transition_blocks_arrival_return_warp_tile_during_entry_cooldown() {
        let mut g = DynamicWorldGraph::new();
        let mut a = mk_map(&["#####", "#####", "#####", "#####", "#####"]);
        a.map_key = "ROOMA".into();
        a.location = "ROOM A".into();
        a.player = (2, 2);
        let mut b = mk_map(&["#####", "#####", "#####", "#####", "#####"]);
        b.map_key = "ROOMB".into();
        b.location = "ROOM B".into();
        b.player = (2, 2);
        b.warps = vec![WarpInfo {
            x: 2,
            y: 1,
            dest_map: "ROOM_A".into(),
        }];

        g.observe_map(&a, 0);
        g.current_step = 100;
        g.observe_map(&b, 0);

        assert_eq!(g.entry_warp_cooldown_until, 112);
        assert_eq!(
            g.temp_dynamic_obstacles.get(&("ROOMB".to_string(), 2, 1)),
            Some(&(ENTRY_WARP_COOLDOWN_STEPS as u32))
        );
        assert!(g
            .effective_blocked_tiles()
            .contains(&("ROOMB".to_string(), 2, 1)));

        for _ in 0..11 {
            g.tick_temp_obstacles();
        }
        assert!(g
            .temp_dynamic_obstacles
            .contains_key(&("ROOMB".to_string(), 2, 1)));
        g.tick_temp_obstacles();
        assert!(!g
            .temp_dynamic_obstacles
            .contains_key(&("ROOMB".to_string(), 2, 1)));
    }

    #[test]
    fn trainer_behind_counter_geometry_is_not_a_service_attendant() {
        let mut m = LiveMapData {
            location: "GYM".into(),
            map_key: "GYM".into(),
            player: (8, 10),
            grid: vec![vec!['.'; 10]; 22],
            width: 10,
            height: 22,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        // Counter-like geometry below a FACE_DOWN object at (7,10).
        m.grid[11][6] = '#';
        m.grid[11][7] = '#';
        m.grid[11][8] = '#';
        let mut trainer = ObjInfo {
            x: 7,
            y: 10,
            graphics_id: "OBJ_EVENT_GFX_MAN_5".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NORMAL".into(),
            range_x: 0,
            range_y: 0,
        };
        m.objects.push(trainer.clone());
        assert!(
            !m.has_service_counter(),
            "a gym trainer must not be classified as a nurse/shop counter"
        );

        // The same geometry is a valid counter for a non-trainer attendant.
        trainer.trainer_type = "TRAINER_TYPE_NONE".into();
        m.objects[0] = trainer;
        assert!(m.has_service_counter());
    }

    #[test]
    fn discovered_map_keys_and_rank_include_unvisited_warp_destinations_in_tier1() {
        let mut g = DynamicWorldGraph::new();
        let edge = |id: &str, dest: &str| DynamicEdge {
            edge_id: id.to_string(),
            kind: DynamicEdgeKind::Warp { x: 2, y: 2 },
            dest_key: dest.to_string(),
        };
        g.edges.insert(
            "RUSTBOROCITY".into(),
            vec![edge("e1", "VISITEDHOUSE"), edge("e2", "DEVONCORP1F")],
        );
        g.edges.insert(
            "VISITEDHOUSE".into(),
            vec![edge("h1", "RUSTBOROCITY"), edge("h2", "RUSTBOROCITY2")],
        );
        g.visit_counts.insert("RUSTBOROCITY".into(), 3);
        g.visit_counts.insert("VISITEDHOUSE".into(), 2);

        let disc = g.discovered_map_keys();
        assert!(disc.contains("DEVONCORP1F"));
        let ranked = g.rank_cognitive_candidates("RUSTBOROCITY", false, 23, 8);
        assert_eq!(ranked.first().map(|s| s.as_str()), Some("DEVONCORP1F"));
    }

    #[test]
    fn slam_discovers_door_and_border_while_leaving_rank_clean() {
        let mut g = DynamicWorldGraph::new();
        let mut m = LiveMapData {
            location: "RUSTBORO CITY".into(),
            map_key: "RUSTBOROCITY".into(),
            player: (4, 4),
            grid: vec!["..........".chars().collect(); 6],
            width: 10,
            height: 6,
            warps: vec![
                WarpInfo {
                    x: 2,
                    y: 2,
                    dest_map: "__UNEXPLORED_WARP_RUSTBOROCITY_2_2".into(),
                },
                WarpInfo {
                    x: 5,
                    y: 2,
                    dest_map: "DEVONCORP1F".into(),
                },
            ],
            objects: vec![],
            connections: vec![ConnInfo {
                direction: "north".into(),
                map: "__UNEXPLORED_BORDER_NORTH_RUSTBOROCITY".into(),
                offset: 0,
            }],
            has_puzzle_tiles: false,
        };
        m.grid[2][2] = 'D';
        m.grid[2][5] = 'D';
        g.observe_map(&m, 5);
        let disc = g.discovered_map_keys();
        assert!(disc.contains("DEVONCORP1F"));
        assert!(!disc
            .iter()
            .any(|k| DynamicWorldGraph::is_unexplored_dest(k)));
        let ranked = g.rank_cognitive_candidates("RUSTBOROCITY", false, 23, 8);
        assert_eq!(ranked, vec!["DEVONCORP1F".to_string()]);
    }

    #[test]
    fn mark_interacted_preserves_blocked_edge_when_other_exits_remain_open() {
        let mut g = DynamicWorldGraph::new();
        g.current_map = "RUSTURFTUNNEL".into();
        g.edges.insert(
            "RUSTURFTUNNEL".into(),
            vec![
                DynamicEdge {
                    edge_id: "RUSTURFTUNNEL->warp:0:ROUTE116@4,10".into(),
                    dest_key: "ROUTE116".into(),
                    kind: DynamicEdgeKind::Warp { x: 4, y: 10 },
                },
                DynamicEdge {
                    edge_id: "RUSTURFTUNNEL->warp:1:VERDANTURFTOWN@29,16".into(),
                    dest_key: "VERDANTURFTOWN".into(),
                    kind: DynamicEdgeKind::Warp { x: 29, y: 16 },
                },
            ],
        );
        g.mark_edge_blocked("RUSTURFTUNNEL->warp:1:VERDANTURFTOWN@29,16".into());
        g.mark_interacted("obj:RUSTURFTUNNEL:14,5".into(), true);
        assert!(
            g.blocked_edges
                .contains("RUSTURFTUNNEL->warp:1:VERDANTURFTOWN@29,16"),
            "other exit is still open so blocked warp must remain blocked"
        );

        // Once ALL exits on current indoor map are blocked (locked room), mark_interacted clears them
        g.mark_edge_blocked("RUSTURFTUNNEL->warp:0:ROUTE116@4,10".into());
        g.mark_interacted("obj:RUSTURFTUNNEL:5,4".into(), true);
        assert!(g.blocked_edges.is_empty());
    }

    #[test]
    fn split_map_observe_merges_edges_across_components() {
        let mut g = DynamicWorldGraph::new();
        let rows = [
            "##.##", "#...#", "#...#", "#####", "#...#", "#...#", "##.##",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let north = LiveMapData {
            location: "ROUTE 104".into(),
            map_key: "ROUTE104".into(),
            player: (2, 1),
            grid: grid.clone(),
            width: 5,
            height: 7,
            warps: vec![WarpInfo {
                x: 2,
                y: 2,
                dest_map: "PETALBURG_WOODS".into(),
            }],
            objects: vec![],
            connections: vec![
                ConnInfo {
                    direction: "up".into(),
                    map: "RUSTBORO_CITY".into(),
                    offset: 0,
                },
                ConnInfo {
                    direction: "down".into(),
                    map: "PETALBURG_CITY".into(),
                    offset: 0,
                },
            ],
            has_puzzle_tiles: false,
        };
        let south = LiveMapData {
            player: (2, 5),
            warps: vec![WarpInfo {
                x: 2,
                y: 4,
                dest_map: "PETALBURG_WOODS".into(),
            }],
            ..north.clone()
        };
        g.observe_map(&north, 29);
        g.observe_map(&south, 29);
        let es = g.edges.get("ROUTE104").expect("ROUTE104 edges");
        assert!(
            es.iter().any(|e| e.dest_key == "RUSTBOROCITY"),
            "must keep north RUSTBOROCITY edge: {es:?}"
        );
        assert!(
            es.iter().any(|e| e.dest_key == "PETALBURGCITY"),
            "must add south PETALBURGCITY edge: {es:?}"
        );
        assert!(
            es.iter().any(|e| e.dest_key == "PETALBURGWOODS"),
            "must have warp to PETALBURGWOODS: {es:?}"
        );
    }

    #[test]
    fn oscillation_clears_non_arena_pending_object_maps() {
        let mut g = DynamicWorldGraph::new();
        let grid: Vec<Vec<char>> = vec![
            "#####".chars().collect(),
            "#...#".chars().collect(),
            "#####".chars().collect(),
        ];
        let npc = ObjInfo {
            x: 3,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_WOMAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        };
        let h1 = LiveMapData {
            location: "HOUSE1F".into(),
            map_key: "HOUSE1F".into(),
            player: (1, 1),
            grid: grid.clone(),
            width: 5,
            height: 3,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let h2 = LiveMapData {
            location: "HOUSE2F".into(),
            map_key: "HOUSE2F".into(),
            player: (1, 1),
            grid,
            width: 5,
            height: 3,
            warps: vec![],
            objects: vec![npc],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        g.epoch = 29;
        g.arena_maps.insert("GYM".into());
        g.pending_object_maps.insert("GYM".into());
        g.pending_object_maps.insert("HOUSE2F".into());
        for _ in 0..3 {
            g.observe_map(&h1, 29);
            g.observe_map(&h2, 29);
        }
        assert!(
            !g.pending_object_maps.contains("HOUSE2F"),
            "oscillating dead-end HOUSE2F must drop pending flag"
        );
        assert!(
            g.pending_object_maps.contains("GYM"),
            "unfinished arena GYM must keep pending flag"
        );
    }

    #[test]
    fn rank_cognitive_candidates_reserves_distant_unvisited_border() {
        let mut g = DynamicWorldGraph::new();
        let warp = |to: &str| DynamicEdge {
            edge_id: format!("w->{to}"),
            dest_key: to.to_string(),
            kind: DynamicEdgeKind::Warp { x: 2, y: 2 },
        };
        let border = |to: &str| DynamicEdge {
            edge_id: format!("b->{to}"),
            dest_key: to.to_string(),
            kind: DynamicEdgeKind::Border {
                dir: "right".into(),
            },
        };
        let mut cur_edges = vec![warp("HOP1")];
        for i in 0..10 {
            let nm = format!("HOUSE_{i:02}");
            cur_edges.push(warp(&nm));
            g.visit_counts.insert(nm.clone(), 1);
            g.pending_object_maps.insert(nm);
        }
        g.edges.insert("CUR".into(), cur_edges);
        g.visit_counts.insert("CUR".into(), 2);
        let chain = ["HOP1", "HOP2", "HOP3", "HOP4", "HOP5", "HOP6", "HOP7"];
        for w in chain.windows(2) {
            g.edges.insert(w[0].into(), vec![warp(w[1])]);
            g.visit_counts.insert(w[0].into(), 2);
        }
        g.edges.insert("HOP7".into(), vec![border("ROUTE116")]);
        g.visit_counts.insert("HOP7".into(), 2);
        // ROUTE116 has visit_count=0 and is an unvisited Border target 9 hops away
        let ranked = g.rank_cognitive_candidates("CUR", false, 22, 8);
        assert_eq!(ranked.len(), 8);
        assert!(
            ranked.contains(&"ROUTE116".to_string()),
            "distant unvisited border ROUTE116 must be reserved in top 8: {ranked:?}"
        );
    }
}

#[cfg(test)]
mod axis1_live_ram_tests {
    use super::*;

    fn mk(rows: &[&str], player: (i32, i32)) -> LiveMapData {
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        LiveMapData {
            location: "TEST".into(),
            map_key: "TEST".into(),
            player,
            width: grid[0].len() as i32,
            height: grid.len() as i32,
            grid,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        }
    }

    #[test]
    fn resolve_warp_tile_handles_horizontal_staircase() {
        let m = mk(&["####", "#SD#", "####"], (1, 1));
        assert_eq!(resolve_warp_tile(&m, 2, 1), ((1, 1), Some(Button::Right)));
        let m2 = mk(&["####", "#DS#", "####"], (2, 1));
        assert_eq!(resolve_warp_tile(&m2, 1, 1), ((2, 1), Some(Button::Left)));
    }

    #[test]
    fn observe_map_keeps_intra_map_warps_in_non_service_rooms() {
        let mut m = mk(&["#####", "#...#", "#...#", "#####"], (1, 1));
        m.warps = vec![WarpInfo {
            x: 3,
            y: 2,
            dest_map: "TEST".into(),
        }];
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        let es = g.edges.get("TEST").expect("edges");
        assert!(
            es.iter().any(|e| e.dest_key == "TEST"),
            "intra-map warp must be retained: {es:?}"
        );
    }

    #[test]
    fn observe_map_service_facility_keeps_north_door_hides_mid_room_warp() {
        let mut m = mk(
            &[
                "#######", "#.....#", "#.###.#", "#.....#", "#.....#", "#.....#", "#.....#",
                "###D###",
            ],
            (3, 5),
        );
        m.objects = vec![ObjInfo {
            x: 3,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_WOMAN_1".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        }];
        m.warps = vec![
            WarpInfo {
                x: 3,
                y: 7,
                dest_map: "OUTSIDE".into(),
            },
            WarpInfo {
                x: 3,
                y: 1,
                dest_map: "NORTHHALL".into(),
            },
            WarpInfo {
                x: 1,
                y: 1,
                dest_map: "STAIRS2F".into(),
            },
            WarpInfo {
                x: 3,
                y: 3,
                dest_map: "MIDROOM".into(),
            },
        ];
        assert!(m.is_ground_service_facility());
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        let es = g.edges.get("TEST").expect("edges");
        assert!(es.iter().any(|e| e.dest_key == "OUTSIDE"), "{es:?}");
        assert!(
            es.iter().any(|e| e.dest_key == "NORTHHALL"),
            "centered y==1 north door preserved: {es:?}"
        );
        assert!(
            !es.iter().any(|e| e.dest_key == "STAIRS2F"),
            "side-wall 2F stairs hidden: {es:?}"
        );
        assert!(
            !es.iter().any(|e| e.dest_key == "MIDROOM"),
            "mid-room warp hidden: {es:?}"
        );
    }

    #[test]
    fn astar_path_field_blocks_intermediate_warp_tiles() {
        // Direct route to the goal crosses a warp tile at (3,3); entering a warp
        // triggers it, so A* must take the 8-step detour via column 1.
        let mut m = mk(
            &[
                "#######",
                "#.....#",
                "#.....#",
                "#.#S#.#",
                "#.#.#.#",
                "#.....#",
                "#######",
            ],
            (3, 5),
        );
        m.warps = vec![WarpInfo {
            x: 3,
            y: 3,
            dest_map: "ELSEWHERE".into(),
        }];
        let path = astar_path_field(&m, (3, 1), &HashSet::new(), false, None, None);
        assert!(!path.is_empty(), "detour around the warp must exist");
        let (mut x, mut y) = (3i32, 5i32);
        for b in &path {
            match b {
                Button::Up => y -= 1,
                Button::Down => y += 1,
                Button::Left => x -= 1,
                Button::Right => x += 1,
                _ => {}
            }
            assert_ne!((x, y), (3, 3), "A* must not cross an intermediate warp tile");
        }
        assert_eq!((x, y), (3, 1));

        // The warp tile is allowed when it is the goal itself.
        let to_warp = astar_path_field(&m, (3, 3), &HashSet::new(), false, None, None);
        assert_eq!(to_warp, vec![Button::Up, Button::Up]);
    }

    #[test]
    fn astar_path_field_avoids_unlisted_door_tiles_from_shifted_border_warps() {
        let mut m = mk(&["#####", "#...#", "#.D.#", "#####"], (1, 2));
        m.warps = vec![WarpInfo {
            x: 2,
            y: 3,
            dest_map: "OUT".into(),
        }];
        let path = astar_path_field(&m, (3, 2), &HashSet::new(), false, None, None);
        assert_eq!(
            path,
            vec![Button::Up, Button::Right, Button::Right, Button::Down]
        );
    }

    #[test]
    fn lab_runtime_ghost_does_not_seal_exit_but_stationary_npc_still_blocks() {
        // Birch Lab corridor from the saved stage-01 stuck state. Runtime
        // save-block scans can report numeric movement types, which from_json
        // stores as an empty string; those ghosts must not become collision
        // geometry. Porymap's named movement types remain solid.
        let mut m = mk(
            &[
                "#############",
                "#############",
                "#.#........##",
                "#...........#",
                ".........##..",
                ".............",
                "####......##.",
                "####......###",
                ".PN..........",
                ".#.........##",
                "##.........#^",
                "##.........##",
                "...#..DD.....",
                "######DD#####",
            ],
            (1, 8),
        );
        m.warps = vec![WarpInfo {
            x: 6,
            y: 13,
            dest_map: "MAP_LITTLEROOT_TOWN".into(),
        }];
        m.objects = vec![ObjInfo {
            x: 2,
            y: 8,
            graphics_id: String::new(),
            movement_type: String::new(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        }];

        assert!(m.solid_obstacles().is_empty());
        assert!(
            astar_exact(&m, (6, 13), &HashSet::new(), false).is_some(),
            "runtime ghost on an N tile must not seal the lab exit"
        );

        m.objects[0].graphics_id = "OBJ_EVENT_GFX_NINJA_BOY".into();
        m.objects[0].movement_type = "MOVEMENT_TYPE_FACE_DOWN".into();
        assert_eq!(m.solid_obstacles().len(), 1);
        assert!(
            astar_exact(&m, (6, 13), &HashSet::new(), false).is_none(),
            "a real stationary Porymap NPC must remain solid"
        );
    }

    #[test]
    fn observe_component_tracks_portal_dest_and_special_triggers() {
        let mut g = DynamicWorldGraph::new();
        let a = mk(&["#####", "#.#*#", "#####"], (1, 1));
        let b = LiveMapData {
            player: (3, 1),
            ..a.clone()
        };
        let (ca, new_a) = g.observe_component(&a);
        assert!(new_a);
        g.note_portal_attempt("TEST", ca, "e1");
        let (cb, new_b) = g.observe_component(&b);
        assert!(new_b);
        assert_ne!(ca, cb);
        assert_eq!(
            g.portal_dest_comp
                .get(&("TEST".to_string(), ca, "e1".to_string())),
            Some(&("TEST".to_string(), cb))
        );
        assert_eq!(
            g.edge_comp_uses
                .get(&("TEST".to_string(), ca, "e1".to_string())),
            Some(&1)
        );
        assert_eq!(
            g.trigger_comp_uses.get(&("TEST".to_string(), cb, 3, 1)),
            Some(&1)
        );
        // The scorer looks the switch up under the component it was chosen in.
        assert_eq!(
            g.trigger_comp_uses.get(&("TEST".to_string(), ca, 3, 1)),
            Some(&1)
        );
    }

    #[test]
    fn build_indoor_policy_prompt_from_vision_emits_15x9_tokens() {
        let mut classes = [0u8; pp_model::TILE_CELLS];
        let mut chars = ['.'; pp_model::TILE_CELLS];
        let mut lumas = [0.5f32; pp_model::TILE_CELLS];
        let probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
        let i_wall = pp_model::TileVisionGrid::cell_idx(1, 0).unwrap();
        classes[i_wall] = 1;
        chars[i_wall] = '#';
        let i_water = pp_model::TileVisionGrid::cell_idx(4, 0).unwrap();
        classes[i_water] = 3;
        chars[i_water] = 'W';
        let i_spec = pp_model::TileVisionGrid::cell_idx(0, -1).unwrap();
        classes[i_spec] = 9;
        chars[i_spec] = '*';
        let i_dark = pp_model::TileVisionGrid::cell_idx(-3, -2).unwrap();
        lumas[i_dark] = 0.01;
        let tv = pp_model::TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        };
        let p = build_indoor_policy_prompt_from_vision(&tv, "K", (3, 4), 'u', 1, "llu");
        assert!(p.starts_with("map=K pos=3,4 prev=u vc=1 h3=llu"), "{p}");
        assert!(p.contains(" t1_0=x"), "{p}");
        assert!(p.contains(" o4_0=w"), "{p}");
        assert!(p.contains(" t0_-1=s"), "{p}");
        assert!(p.contains(" t-3_-2=u"), "{p}");
        assert!(!p.contains(" t0_0="), "{p}");
    }

    #[test]
    fn visual_slam_grows_grid_at_native_origin_and_discovers_warp_and_border() {
        let mk_tv = |overrides: &[((i32, i32), char, f32)]| -> pp_model::TileVisionGrid {
            let mut classes = [0u8; pp_model::TILE_CELLS];
            let mut chars = ['.'; pp_model::TILE_CELLS];
            let mut lumas = [0.5f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES] = 1.0;
            }
            for &(pt, ch, luma) in overrides {
                let idx = pp_model::TileVisionGrid::cell_idx(pt.0, pt.1).unwrap();
                let cls = pp_model::TILE_CHARS
                    .iter()
                    .position(|&c| c == ch)
                    .unwrap_or(0);
                classes[idx] = cls as u8;
                chars[idx] = ch;
                lumas[idx] = luma;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = if c == cls { 1.0 } else { 0.0 };
                }
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let mut slam = VisualSlamState::new();
        let tv1 = mk_tv(&[
            ((1, -1), 'D', 0.5),
            ((0, -2), '#', 0.5),
            ((-2, -2), 'N', 0.5),
        ]);
        slam.observe_frame("OLDALE TOWN", (5, 2), &tv1);
        let m1 = slam.synthesize_live_map("OLDALE TOWN", (5, 2));
        assert_eq!(m1.cell(6, 1), Some('D'));
        assert_eq!(m1.cell(5, 0), Some('#'));
        assert_eq!(m1.cell(3, 0), Some('N'));
        assert!(m1
            .warps
            .iter()
            .any(|w| (w.x, w.y) == (6, 1) && DynamicWorldGraph::is_unexplored_dest(&w.dest_map)));

        // Transition through door (6,1) into OLDALEMART, then transition north across map border
        let tv_door = mk_tv(&[]);
        slam.record_transition(
            "OLDALE TOWN",
            (6, 1),
            Button::Up,
            "OLDALE MART",
            (3, 7),
            true,
            true,
            false,
            &tv_door,
        );
        let m2 = slam.synthesize_live_map("OLDALE TOWN", (5, 2));
        assert!(m2
            .warps
            .iter()
            .any(|w| (w.x, w.y) == (6, 1) && w.dest_map == "OLDALEMART"));

        slam.record_transition(
            "OLDALE TOWN",
            (5, 0),
            Button::Up,
            "ROUTE 103",
            (5, 19),
            false,
            true,
            false,
            &tv_door,
        );
        let m3 = slam.synthesize_live_map("OLDALE TOWN", (5, 2));
        assert!(m3
            .connections
            .iter()
            .any(|c| c.direction == "north" && c.map == "ROUTE103"));
    }

    #[test]
    fn visual_slam_detects_pokecenter_and_pokemart_from_visual_geometry() {
        let mut center = mk(
            &[
                "#######", "#..#..#", "#..N..#", "#.###.#", "#.....#", "#..D..#", "###?###",
            ],
            (3, 4),
        );
        center.objects = vec![ObjInfo {
            x: 3,
            y: 2,
            graphics_id: "VISUAL_OBJ".into(),
            movement_type: "VISUAL_OBJ".into(),
            trainer_type: String::new(),
            range_x: 0,
            range_y: 0,
        }];
        center.warps = vec![WarpInfo {
            x: 3,
            y: 5,
            dest_map: "OUT".into(),
        }];
        assert!(center.is_ground_service_facility());
        assert!(center.has_service_counter());

        let mut mart = mk(
            &["#######", "#N#...#", "###...#", "#..D..#", "###?###"],
            (3, 2),
        );
        mart.objects = vec![ObjInfo {
            x: 1,
            y: 1,
            graphics_id: "VISUAL_OBJ".into(),
            movement_type: "VISUAL_OBJ".into(),
            trainer_type: String::new(),
            range_x: 0,
            range_y: 0,
        }];
        mart.warps = vec![WarpInfo {
            x: 3,
            y: 3,
            dest_map: "OUT".into(),
        }];
        assert!(mart.has_shop_counter());
        assert!(!mart.is_ground_service_facility());
    }

    #[test]
    fn astar_path_field_allows_doorway_mat_adjacent_to_border_door_goal() {
        // When routing to shifted border door (2,3), the adjacent doorway mat (2,2) must not be penalized.
        let mut m = mk(&["#####", "#...#", "#.D.#", "##D##"], (1, 2));
        m.warps = vec![WarpInfo {
            x: 2,
            y: 3,
            dest_map: "OUT".into(),
        }];
        let path = astar_path_field(&m, (2, 3), &HashSet::new(), false, None, None);
        assert_eq!(path, vec![Button::Right, Button::Down]);
    }

    #[test]
    fn resolve_warp_tile_snaps_boxed_door_to_adjacent_door_mat() {
        // Mirrors DewfordTown_Gym exit warps (4,28)/(7,28) boxed in by '#' next to doorway mats (5,27)/(6,27)
        let m = mk(&["#####..#####", "#####DD#####", "####D##D####"], (5, 0));
        assert_eq!(resolve_warp_tile(&m, 4, 2), ((5, 1), Some(Button::Down)));
        assert_eq!(resolve_warp_tile(&m, 9, 2), ((9, 2), None));
    }

    #[test]
    fn visual_slam_preserves_unknown_frontier_in_dark_spotlight_room() {
        let mk_tv = |lit_count: usize| -> pp_model::TileVisionGrid {
            let classes = [0u8; pp_model::TILE_CELLS];
            let chars = ['.'; pp_model::TILE_CELLS];
            let mut lumas = [0.005f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES] = 1.0;
                if i < lit_count {
                    lumas[i] = 0.50;
                }
            }
            // Guarantee center & south neighbor (0, +1) are dark to test void sealing
            if let Some(c0) = pp_model::TileVisionGrid::cell_idx(0, 1) {
                lumas[c0] = 0.005;
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let mut dark_slam = VisualSlamState::new();
        dark_slam.observe_frame("DEWFORD TOWN GYM", (5, 5), &mk_tv(6));
        let dm = dark_slam.synthesize_live_map("DEWFORD TOWN GYM", (5, 5));
        assert_eq!(dm.cell(5, 6), Some('?'));

        let mut dark_walk_slam = VisualSlamState::new();
        dark_walk_slam.observe_frame("DEWFORD TOWN GYM", (5, 5), &mk_tv(9));
        let dm2 = dark_walk_slam.synthesize_live_map("DEWFORD TOWN GYM", (5, 5));
        assert_eq!(dm2.cell(5, 6), Some('?'));

        let mut corner_slam = VisualSlamState::new();
        corner_slam.observe_frame("RUSTBORO CORNER", (5, 5), &mk_tv(40));
        let cm = corner_slam.synthesize_live_map("RUSTBORO CORNER", (5, 5));
        assert_eq!(cm.cell(5, 6), Some('#'));

        let mut lit_slam = VisualSlamState::new();
        lit_slam.observe_frame("RUSTBORO HOUSE", (5, 5), &mk_tv(100));
        let lm = lit_slam.synthesize_live_map("RUSTBORO HOUSE", (5, 5));
        assert_eq!(lm.cell(5, 6), Some('#'));
    }

    #[test]
    fn visual_slam_clear_bumps_near_unboxes_bumped_neighbors_preserving_visual_walls() {
        let mut slam = VisualSlamState::new();
        let mut m = SlamMap::new("RUSTBOROCITY", "RUSTBORO CITY");
        let mut walked_center = SlamCell::default();
        walked_center.walked = true;
        walked_center.ema[0] = 1.0;
        walked_center.obs_count = 1;
        m.cells.insert((5, 5), walked_center);
        let mut true_wall = SlamCell::default();
        true_wall.ema[1] = 0.95;
        true_wall.bumped = false;
        true_wall.obs_count = 2;
        m.cells.insert((5, 4), true_wall);
        m.max_x = 6;
        m.max_y = 6;
        slam.maps.insert("RUSTBOROCITY".into(), m);

        slam.record_bump("RUSTBOROCITY", (5, 6));
        slam.record_bump("RUSTBOROCITY", (4, 5));
        slam.record_bump("RUSTBOROCITY", (6, 5));

        let caged = slam.synthesize_live_map("RUSTBORO CITY", (5, 5));
        assert_eq!(caged.cell(5, 4), Some('#'));
        assert_eq!(caged.cell(5, 6), Some('#'));
        assert_eq!(caged.cell(4, 5), Some('#'));
        assert_eq!(caged.cell(6, 5), Some('#'));

        assert!(slam.clear_bumps_near("RUSTBOROCITY", (5, 5)));
        let unboxed = slam.synthesize_live_map("RUSTBORO CITY", (5, 5));
        assert_eq!(
            unboxed.cell(5, 4),
            Some('#'),
            "true visual wall must remain solid"
        );
        assert!(unboxed
            .cell(5, 6)
            .is_some_and(LiveMapData::is_walkable_tile));
        assert!(unboxed
            .cell(4, 5)
            .is_some_and(LiveMapData::is_walkable_tile));
        assert!(unboxed
            .cell(6, 5)
            .is_some_and(LiveMapData::is_walkable_tile));
    }

    #[test]
    fn resolve_warp_tile_pushes_down_when_player_stands_on_boxed_exit_mat() {
        let mut m = mk(&["#####", "#####", "#.#D#", "#####"], (3, 2));
        m.warps = vec![
            WarpInfo {
                x: 3,
                y: 2,
                dest_map: "OUT".into(),
            },
            WarpInfo {
                x: 1,
                y: 1,
                dest_map: "OTHER".into(),
            },
        ];
        assert_eq!(resolve_warp_tile(&m, 3, 2), ((3, 2), Some(Button::Down)));
        // Player not standing on boxed warp (1, 1): keeps existing boxed-warp behavior.
        assert_eq!(resolve_warp_tile(&m, 1, 1), ((1, 2), Some(Button::Up)));
    }

    #[test]
    fn visual_slam_record_transition_handles_multi_step_border_overshoot() {
        let classes = [0u8; pp_model::TILE_CELLS];
        let chars = ['.'; pp_model::TILE_CELLS];
        let lumas = [0.5f32; pp_model::TILE_CELLS];
        let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
        for i in 0..pp_model::TILE_CELLS {
            probs[i * pp_model::TILE_CLASSES] = 1.0;
        }
        let tv = pp_model::TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        };

        let mut slam = VisualSlamState::new();
        slam.record_transition(
            "PETALBURG CITY",
            (29, 8),
            Button::Right,
            "ROUTE 102",
            (3, 8),
            false,
            true,
            false,
            &tv,
        );
        let r102 = slam.synthesize_live_map("ROUTE 102", (3, 8));
        assert_eq!(
            r102.connections
                .iter()
                .find(|c| c.direction == "west")
                .map(|c| c.map.as_str()),
            Some("PETALBURGCITY")
        );
        assert!(slam.maps["ROUTE102"].discovered_warps.is_empty());
        assert_eq!(
            find_border_to(&r102, "west", &HashSet::new()),
            Some(((0, 8), Button::Left))
        );

        slam.record_transition(
            "RUSTBORO CITY",
            (19, 59),
            Button::Down,
            "ROUTE 104",
            (19, 2),
            false,
            true,
            false,
            &tv,
        );
        let r104 = slam.synthesize_live_map("ROUTE 104", (19, 2));
        assert_eq!(
            r104.connections
                .iter()
                .find(|c| c.direction == "north")
                .map(|c| c.map.as_str()),
            Some("RUSTBOROCITY")
        );
        assert!(slam.maps["ROUTE104"].discovered_warps.is_empty());
        assert_eq!(
            find_border_to(&r104, "north", &HashSet::new()),
            Some(((19, 0), Button::Up))
        );
    }

    #[test]
    fn symmetric_oscillation_reject_penalizes_both_directions_and_clears_leaf_room() {
        let mut g = DynamicWorldGraph::new();
        let mut town = mk(&["#######", "#..D...", "#......", "#######"], (3, 2));
        town.map_key = "TOWN".into();
        town.location = "TOWN".into();
        town.warps = vec![WarpInfo {
            x: 3,
            y: 1,
            dest_map: "LEAFHOUSE".into(),
        }];
        town.connections = vec![ConnInfo {
            direction: "east".into(),
            map: "ROUTE1".into(),
            offset: 0,
        }];

        let mut leaf = mk(&["#####", "#...#", "#.D.#", "#####"], (2, 2));
        leaf.map_key = "LEAFHOUSE".into();
        leaf.location = "LEAFHOUSE".into();
        leaf.warps = vec![WarpInfo {
            x: 2,
            y: 2,
            dest_map: "TOWN".into(),
        }];

        g.observe_map(&town, 0);
        g.observe_map(&leaf, 0);
        g.observe_map(&town, 0);
        g.observe_map(&leaf, 0);
        g.observe_map(&town, 0);
        g.observe_map(&leaf, 0);

        let town_scope = format!("TOWN#c{}", g.last_comp_id["TOWN"]);
        let (mult, friction) = g
            .sds
            .candidate_sds_adjustment(&town_scope, "TOWN->warp:0:LEAFHOUSE@3,1");
        assert!(
            mult < 0.5,
            "outgoing edge from TOWN to LEAFHOUSE must be penalized symmetrically: mult={mult}"
        );
        assert!(
            friction > 0.0,
            "friction must increase after oscillation: friction={friction}"
        );
        assert!(g.cleared_minor_rooms.contains("LEAFHOUSE"));
        assert!(!g.cleared_minor_rooms.contains("TOWN"));
    }

    #[test]
    fn diagonal_ghost_warp_suppressed_and_unexplored_oscillation_blocked() {
        let mut slam = VisualSlamState::new();
        let mut m = SlamMap::new("ROUTE104", "ROUTE 104");
        let mut door_known = SlamCell::default();
        door_known.ema[4] = 0.9;
        door_known.obs_count = 2;
        m.cells.insert((10, 38), door_known);
        let mut door_diag = SlamCell::default();
        door_diag.ema[4] = 0.9;
        door_diag.obs_count = 2;
        m.cells.insert((9, 37), door_diag);
        m.discovered_warps.insert((10, 38), "PETALBURGWOODS".into());
        m.max_x = 12;
        m.max_y = 40;
        slam.maps.insert("ROUTE104".into(), m);
        let synth = slam.synthesize_live_map("ROUTE 104", (10, 39));
        assert!(
            synth.warps.iter().all(|w| (w.x, w.y) != (9, 37)),
            "diagonal ghost 'D' at (9,37) near discovered warp (10,38) must be suppressed: {:?}",
            synth.warps
        );

        let mut g = DynamicWorldGraph::new();
        let mut r104 = mk(&["#######", "#D....#", "#.....#", "#######"], (2, 2));
        r104.map_key = "ROUTE104".into();
        r104.location = "ROUTE 104".into();
        let ghost_eid = "ROUTE104->warp:0:__UNEXPLORED_WARP_ROUTE104_9_37@9,37".to_string();
        g.last_selected_edge
            .insert("ROUTE104".into(), ("ROUTE104#c0".into(), ghost_eid.clone()));

        let mut woods = mk(&["#####", "#...#", "#.D.#", "#####"], (2, 2));
        woods.map_key = "PETALBURGWOODS".into();
        woods.location = "PETALBURG WOODS".into();
        woods.warps = vec![WarpInfo {
            x: 2,
            y: 2,
            dest_map: "ROUTE104".into(),
        }];

        for _ in 0..3 {
            g.observe_map(&r104, 0);
            g.observe_map(&woods, 0);
        }
        let (mult, _) = g.sds.candidate_sds_adjustment("ROUTE104#c0", &ghost_eid);
        assert!(
            mult < 0.5,
            "ghost edge must receive SDS oscillation reject: mult={mult}"
        );
        assert!(
            g.blocked_edges.contains(&ghost_eid),
            "ghost __UNEXPLORED_WARP must stay in blocked_edges after oscillation"
        );
    }

    #[test]
    fn epoch_reset_skipped_when_current_map_has_frontier_and_preserves_current_interacted_keys() {
        let mut g = DynamicWorldGraph::new();
        g.edges.insert(
            "DEWFORDGYM".into(),
            vec![DynamicEdge {
                edge_id: "DEWFORDGYM->warp:0:DEWFORDTOWN@2,4".into(),
                dest_key: "DEWFORDTOWN".into(),
                kind: DynamicEdgeKind::Warp { x: 2, y: 4 },
            }],
        );
        g.edges.insert(
            "DEWFORDTOWN".into(),
            vec![
                DynamicEdge {
                    edge_id: "DEWFORDTOWN->warp:0:DEWFORDGYM@2,2".into(),
                    dest_key: "DEWFORDGYM".into(),
                    kind: DynamicEdgeKind::Warp { x: 2, y: 2 },
                },
                DynamicEdge {
                    edge_id: "DEWFORDTOWN->border:East:ROUTE107@4,1".into(),
                    dest_key: "ROUTE107".into(),
                    kind: DynamicEdgeKind::Border { dir: "East".into() },
                },
            ],
        );
        g.edges.insert(
            "ROUTE107".into(),
            vec![DynamicEdge {
                edge_id: "ROUTE107->border:West:DEWFORDTOWN@0,1".into(),
                dest_key: "DEWFORDTOWN".into(),
                kind: DynamicEdgeKind::Border { dir: "West".into() },
            }],
        );
        for k in ["DEWFORDGYM", "DEWFORDTOWN", "ROUTE107"] {
            g.visit_counts.insert(k.into(), 1);
            g.epoch_visited.insert(k.into());
        }
        g.interacted_keys.insert("obj:DEWFORDGYM:1,1".into());
        g.interacted_keys
            .insert("obj:wander:DEWFORDGYM:NPC_TRAINER".into());
        g.interacted_keys.insert("wall:DEWFORDGYM:2,1".into());
        g.interacted_keys.insert("obj:DEWFORDTOWN:3,3".into());

        // Case 1: current map still has reachable frontier '?' -> epoch reset MUST NOT fire
        let mut m_frontier = mk(&["#####", "#..?#", "#####"], (1, 1));
        m_frontier.map_key = "DEWFORDGYM".into();
        m_frontier.location = "DEWFORDGYM".into();
        let _ = g.plan_next_goal_sds(
            &m_frontier,
            false,
            0.0,
            0.0,
            [0.0; 6],
            1.0,
            None,
            None,
            false,
            false,
            15,
            None,
        );
        assert!(
            g.epoch_visited.contains("DEWFORDTOWN"),
            "frontier present must skip epoch reset"
        );
        assert!(g.interacted_keys.contains("obj:DEWFORDTOWN:3,3"));

        // Case 2: current map cleared of '?' -> epoch reset fires when other non-service/non-cleared map exists,
        // and retains current map's obj / obj:wander / wall interacted_keys while clearing other maps' keys.
        g.active_goal = None;
        let mut m_done = mk(&["#####", "#...#", "#####"], (1, 1));
        m_done.map_key = "DEWFORDGYM".into();
        m_done.location = "DEWFORDGYM".into();
        let _ = g.plan_next_goal_sds(
            &m_done, false, 0.0, 0.0, [0.0; 6], 1.0, None, None, false, false, 15, None,
        );
        assert!(
            !g.epoch_visited.contains("DEWFORDTOWN"),
            "epoch reset should clear non-service visited maps"
        );
        assert!(g.interacted_keys.contains("obj:DEWFORDGYM:1,1"));
        assert!(g
            .interacted_keys
            .contains("obj:wander:DEWFORDGYM:NPC_TRAINER"));
        assert!(g.interacted_keys.contains("wall:DEWFORDGYM:2,1"));
        assert!(!g.interacted_keys.contains("obj:DEWFORDTOWN:3,3"));

        // Case 3: if all other maps are only service_maps or cleared_minor_rooms, epoch reset MUST NOT fire
        g.active_goal = None;
        g.epoch_visited.insert("DEWFORDGYM".into());
        g.epoch_visited.insert("DEWFORDTOWN".into());
        g.epoch_visited.insert("ROUTE107".into());
        g.service_maps.insert("DEWFORDTOWN".into());
        g.cleared_minor_rooms.insert("ROUTE107".into());
        g.interacted_keys.insert("obj:DEWFORDTOWN:4,4".into());
        let _ = g.plan_next_goal_sds(
            &m_done, false, 0.0, 0.0, [0.0; 6], 1.0, None, None, false, false, 15, None,
        );
        assert!(
            g.epoch_visited.contains("ROUTE107"),
            "no non-service non-cleared reopen must skip epoch reset"
        );
        assert!(g.interacted_keys.contains("obj:DEWFORDTOWN:4,4"));
    }

    #[test]
    fn mark_false_oob_permanently_suppresses_phantom_border_edge() {
        let mk_tv = |pts: &[((i32, i32), char, f32)]| -> pp_model::TileVisionGrid {
            let mut classes = [1u8; pp_model::TILE_CELLS];
            let mut chars = ['#'; pp_model::TILE_CELLS];
            let mut lumas = [0.5f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES + 1] = 1.0;
            }
            for &((dx, dy), ch, luma) in pts.iter().chain([((0, 0), '.', 0.5)].iter()) {
                let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
                let cls = pp_model::TILE_CHARS
                    .iter()
                    .position(|&c| c == ch)
                    .unwrap_or(0);
                classes[idx] = cls as u8;
                chars[idx] = ch;
                lumas[idx] = luma;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = if c == cls { 1.0 } else { 0.0 };
                }
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let mut slam = VisualSlamState::new();
        let tv_west = mk_tv(&[((-1, 0), '.', 0.5)]);
        slam.observe_frame("DEWFORD TOWN", (0, 10), &tv_west);
        let m0 = slam.synthesize_live_map("DEWFORD TOWN", (0, 10));
        assert!(
            m0.connections
                .iter()
                .any(|c| c.map == "__UNEXPLORED_BORDER_WEST_DEWFORDTOWN"),
            "expected initial phantom west border: {:?}",
            m0.connections
        );

        slam.mark_false_oob("DEWFORDTOWN", Button::Left, (0, 10));
        let m1 = slam.synthesize_live_map("DEWFORD TOWN", (0, 10));
        assert!(
            !m1.connections
                .iter()
                .any(|c| c.map == "__UNEXPLORED_BORDER_WEST_DEWFORDTOWN"),
            "mark_false_oob must clear phantom west border"
        );

        slam.observe_frame("DEWFORD TOWN", (0, 10), &tv_west);
        let m2 = slam.synthesize_live_map("DEWFORD TOWN", (0, 10));
        assert!(
            !m2.connections
                .iter()
                .any(|c| c.map == "__UNEXPLORED_BORDER_WEST_DEWFORDTOWN"),
            "subsequent observe_frame must not re-add blocked west border"
        );

        let tv_north = mk_tv(&[((0, -1), '.', 0.5)]);
        slam.observe_frame("DEWFORD TOWN", (4, 0), &tv_north);
        assert!(slam
            .synthesize_live_map("DEWFORD TOWN", (4, 0))
            .connections
            .iter()
            .any(|c| c.map == "__UNEXPLORED_BORDER_NORTH_DEWFORDTOWN"));
        slam.mark_false_oob("DEWFORDTOWN", Button::Up, (4, 0));
        slam.observe_frame("DEWFORD TOWN", (4, 0), &tv_north);
        assert!(!slam
            .synthesize_live_map("DEWFORD TOWN", (4, 0))
            .connections
            .iter()
            .any(|c| c.map == "__UNEXPLORED_BORDER_NORTH_DEWFORDTOWN"));
    }

    #[test]
    fn record_transition_door_warp_at_y4_never_misclassified_as_seamless_border() {
        let mk_tv = |pts: &[((i32, i32), char, f32)]| -> pp_model::TileVisionGrid {
            let mut classes = [0u8; pp_model::TILE_CELLS];
            let mut chars = ['.'; pp_model::TILE_CELLS];
            let mut lumas = [0.5f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES] = 1.0;
            }
            for &((dx, dy), ch, luma) in pts {
                let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
                let cls = pp_model::TILE_CHARS
                    .iter()
                    .position(|&c| c == ch)
                    .unwrap_or(0);
                classes[idx] = cls as u8;
                chars[idx] = ch;
                lumas[idx] = luma;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = if c == cls { 1.0 } else { 0.0 };
                }
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        // Case 1: Departing visual 'D' door (3,3) from (3,4) Up -> DewfordTownHall (5,8), even with saw_dark=false
        let mut slam = VisualSlamState::new();
        let tv_town = mk_tv(&[((0, -1), 'D', 0.5)]);
        let tv_hall = mk_tv(&[]);
        slam.observe_frame("DEWFORD TOWN", (3, 4), &tv_town);
        slam.record_transition(
            "DEWFORD TOWN",
            (3, 4),
            Button::Up,
            "DEWFORD TOWN HALL",
            (5, 8),
            false,
            true,
            false,
            &tv_hall,
        );
        let hall = slam.synthesize_live_map("DEWFORD TOWN HALL", (5, 8));
        assert!(
            hall.connections.is_empty(),
            "door warp must not create south border: {:?}",
            hall.connections
        );
        assert!(
            hall.warps
                .iter()
                .any(|w| (w.x, w.y) == (5, 8) && w.dest_map == "DEWFORDTOWN"),
            "arrival doormat (5,8) must record return warp to DEWFORDTOWN: {:?}",
            hall.warps
        );

        // Case 2: Departing previously discovered_warps tile (without visible 'D') also blocks seamless border
        let mut slam2 = VisualSlamState::new();
        let tv_lit = mk_tv(&[]);
        slam2.observe_frame("DEWFORD TOWN", (3, 4), &tv_lit);
        slam2
            .maps
            .get_mut("DEWFORDTOWN")
            .unwrap()
            .discovered_warps
            .insert((3, 3), "DEWFORDTOWNHALL".to_string());
        slam2.record_transition(
            "DEWFORD TOWN",
            (3, 4),
            Button::Up,
            "DEWFORD TOWN HALL",
            (5, 8),
            false,
            true,
            false,
            &tv_lit,
        );
        let hall2 = slam2.synthesize_live_map("DEWFORD TOWN HALL", (5, 8));
        assert!(hall2.connections.is_empty());
        assert!(hall2
            .warps
            .iter()
            .any(|w| (w.x, w.y) == (5, 8) && w.dest_map == "DEWFORDTOWN"));
    }

    #[test]
    fn cur_map_has_frontier_ignores_warp_tiles_and_tiles_behind_warps() {
        let g = DynamicWorldGraph::new();
        let rows_blocked = [
            "#########",
            "#.......#",
            "###DD####",
            "###?.?###",
            "#########",
        ];
        let mut m_blocked = mk(&rows_blocked, (3, 1));
        m_blocked.map_key = "DARK_GYM".into();
        m_blocked.location = "DARK GYM".into();
        m_blocked.warps = vec![WarpInfo {
            x: 3,
            y: 2,
            dest_map: "TOWN".into(),
        }];
        // Inject a phantom '.' behind the doormat at (4, 3) adjacent to '?' at (3, 3) and (5, 3)
        m_blocked.grid[3][4] = '.';
        assert!(
            !g.cur_map_has_frontier(&m_blocked),
            "doormat (3,2)/(4,2) and phantom behind-doormat (4,3) must not count as reachable frontier"
        );

        // Once an inward non-warp frontier exists (e.g. '?' at (7, 1) next to '.'), it returns true
        m_blocked.grid[1][7] = '?';
        assert!(g.cur_map_has_frontier(&m_blocked));
    }

    #[test]
    fn observe_frame_dark_room_seals_cardinal_void_and_clears_transient_ghost() {
        let mut classes = [0u8; pp_model::TILE_CELLS];
        let mut chars = ['.'; pp_model::TILE_CELLS];
        let mut lumas = [0.0f32; pp_model::TILE_CELLS];
        let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
        // Center player (0,0), north (0,-1) lit floor, south/west/diag unlit -> total lit < 15% (dark spotlight)
        for (dx, dy, ch, luma) in [
            (0, 0, '.', 0.45f32),
            (0, -1, '.', 0.45f32),
            (0, 1, '.', 0.0f32),
            (-2, 0, '.', 0.0f32),
            (1, 1, '.', 0.0f32),
        ] {
            if let Some(idx) = pp_model::TileVisionGrid::cell_idx(dx, dy) {
                let cls = if ch == '#' { 1 } else { 0 };
                classes[idx] = cls as u8;
                chars[idx] = ch;
                lumas[idx] = luma;
                probs[idx * pp_model::TILE_CLASSES + cls] = 1.0;
            }
        }
        let tv = pp_model::TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        };
        let mut slam = VisualSlamState::new();
        {
            let m = slam
                .maps
                .entry("DARKGYM".into())
                .or_insert_with(|| SlamMap::new("DARKGYM", "DARK GYM"));
            // Inject transient unwalked walkable ghost at south cardinal neighbor (6, 28)
            let mut ghost = SlamCell::default();
            ghost.ema[0] = 1.0;
            ghost.obs_count = 1;
            m.cells.insert((6, 28), ghost);
        }
        slam.observe_frame("DARK GYM", (6, 27), &tv);
        let live = slam.synthesize_live_map("DARK GYM", (6, 27));
        assert_eq!(
            live.cell(6, 28),
            Some('#'),
            "pitch-black cardinal neighbor must seal transient ghost to '#'"
        );
        assert_eq!(
            live.cell(4, 27),
            Some('?'),
            "radius >= 2 dark cell must stay '?' in spotlight room"
        );
        assert_eq!(
            live.cell(7, 28),
            Some('?'),
            "diagonal dark cell must stay '?' in spotlight room"
        );
    }

    #[test]
    fn record_transition_doormat_exit_seals_unwalked_ahead_cell() {
        let mut slam = VisualSlamState::new();
        let classes = [0u8; pp_model::TILE_CELLS];
        let chars = ['.'; pp_model::TILE_CELLS];
        let lumas = [0.5f32; pp_model::TILE_CELLS];
        let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
        for i in 0..pp_model::TILE_CELLS {
            probs[i * pp_model::TILE_CLASSES] = 1.0;
        }
        let tv = pp_model::TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        };

        {
            let m = slam
                .maps
                .entry("DEWFORDTOWNGYM".into())
                .or_insert_with(|| SlamMap::new("DEWFORDTOWNGYM", "DEWFORD TOWN GYM"));
            let mut door = SlamCell::default();
            door.walked = true;
            door.ema[4] = 1.0;
            door.obs_count = 2;
            m.cells.insert((6, 27), door);
            let mut phantom = SlamCell::default();
            phantom.ema[0] = 1.0;
            phantom.obs_count = 1;
            m.cells.insert((6, 28), phantom);
        }
        slam.record_transition(
            "DEWFORDTOWNGYM",
            (6, 27),
            Button::Down,
            "DEWFORDTOWN",
            (8, 18),
            true,
            true,
            false,
            &tv,
        );
        assert_eq!(
            slam.maps["DEWFORDTOWNGYM"]
                .cells
                .get(&(6, 28))
                .map(|c| c.best_char()),
            Some('#')
        );

        // Stepping Up off normal floor (8, 18) into a town wall door (8, 17) must NOT seal (8, 17)
        {
            let m = slam
                .maps
                .entry("DEWFORDTOWN".into())
                .or_insert_with(|| SlamMap::new("DEWFORDTOWN", "DEWFORD TOWN"));
            let mut floor = SlamCell::default();
            floor.walked = true;
            floor.ema[0] = 1.0;
            floor.obs_count = 2;
            m.cells.insert((8, 18), floor);
            let mut ahead = SlamCell::default();
            ahead.ema[0] = 1.0;
            ahead.obs_count = 1;
            m.cells.insert((8, 17), ahead);
        }
        slam.record_transition(
            "DEWFORDTOWN",
            (8, 18),
            Button::Up,
            "DEWFORDTOWNGYM",
            (5, 27),
            true,
            true,
            false,
            &tv,
        );
        assert_eq!(
            slam.maps["DEWFORDTOWN"]
                .cells
                .get(&(8, 17))
                .map(|c| c.best_char()),
            Some('.')
        );
    }

    #[test]
    fn visual_slam_skips_dark_spotlight_penumbra_rim_hallucinations() {
        let mut classes = [1u8; pp_model::TILE_CELLS]; // '#'
        let mut chars = ['#'; pp_model::TILE_CELLS];
        let mut lumas = [0.002f32; pp_model::TILE_CELLS];
        let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
        for i in 0..pp_model::TILE_CELLS {
            probs[i * pp_model::TILE_CLASSES + 1] = 1.0;
        }
        let mut set_cell = |dx: i32, dy: i32, cls: usize, ch: char, luma: f32| {
            let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
            classes[idx] = cls as u8;
            chars[idx] = ch;
            lumas[idx] = luma;
            for c in 0..pp_model::TILE_CLASSES {
                probs[idx * pp_model::TILE_CLASSES + c] = 0.0;
            }
            probs[idx * pp_model::TILE_CLASSES + cls] = 0.95;
        };
        // Dark spotlight (Flash level 6 style: <= 18 lit cells, ~13%)
        for dy in -1..=1 {
            for dx in -1..=1 {
                set_cell(dx, dy, 0, '.', 0.45);
            }
        }
        // Penumbra rim tiles at distance 2 touching pitch-black (luma < 0.015)
        set_cell(-1, -2, 4, 'D', 0.096); // false door warp hallucination
        set_cell(-1, 2, 1, '#', 0.114); // false wall hallucination on floor
        set_cell(0, 2, 1, '#', 0.249); // false dark-cut wall on south corridor floor
                                       // Bright non-penumbra tile at (0, -2) must still be observed
        set_cell(0, -2, 0, '.', 0.44);

        let tv = pp_model::TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        };
        let mut slam = VisualSlamState::new();
        slam.observe_frame("DARK GYM", (10, 10), &tv);
        let lm = slam.synthesize_live_map("DARK GYM", (10, 10));
        assert_eq!(
            lm.cell(9, 8),
            Some('?'),
            "dim rim (-1,-2) 'D' must remain '?'"
        );
        assert_eq!(
            lm.cell(9, 12),
            Some('?'),
            "dim rim (-1,+2) '#' must remain '?'"
        );
        assert_eq!(
            lm.cell(10, 12),
            Some('?'),
            "dim rim (0,+2) '#' must remain '?'"
        );
        assert_eq!(
            lm.cell(10, 8),
            Some('.'),
            "bright non-penumbra (0,-2) must be observed as '.'"
        );
        assert!(
            lm.warps.is_empty(),
            "penumbra rim must emit 0 phantom warps"
        );
    }

    #[test]
    fn visual_slam_marks_batched_straight_line_intermediate_tiles_walked() {
        let mut classes = [1u8; pp_model::TILE_CELLS]; // '#'
        let mut chars = ['#'; pp_model::TILE_CELLS];
        let mut lumas = [0.002f32; pp_model::TILE_CELLS];
        let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
        for i in 0..pp_model::TILE_CELLS {
            probs[i * pp_model::TILE_CLASSES + 1] = 1.0;
        }
        let idx0 = pp_model::TileVisionGrid::cell_idx(0, 0).unwrap();
        classes[idx0] = 0;
        chars[idx0] = '.';
        lumas[idx0] = 0.45;
        probs[idx0 * pp_model::TILE_CLASSES + 1] = 0.0;
        probs[idx0 * pp_model::TILE_CLASSES] = 1.0;
        let tv = pp_model::TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        };

        let mut slam = VisualSlamState::new();
        slam.observe_frame("DARK GYM", (11, 18), &tv);
        slam.last_loc = Some("DARKGYM".into());
        slam.last_pos = Some((11, 18));
        // Batch jump over (11, 17), which previously got noisy '#' prediction
        {
            let sm = slam.maps.get_mut("DARKGYM").unwrap();
            let mut wall_noise = SlamCell::default();
            wall_noise.ema[1] = 0.90;
            wall_noise.obs_count = 1;
            sm.cells.insert((11, 17), wall_noise);
        }
        slam.observe_frame("DARK GYM", (11, 16), &tv);
        let lm = slam.synthesize_live_map("DARK GYM", (11, 16));
        assert_eq!(
            lm.cell(11, 17),
            Some('.'),
            "skipped bottleneck (11,17) must be walked '.'"
        );
        assert!(slam.maps["DARKGYM"].cells[&(11, 17)].walked);
    }

    #[test]
    fn visual_slam_fl6_21_lit_cells_skips_dim_rim_floors() {
        let mut classes = [1u8; pp_model::TILE_CELLS];
        let mut chars = ['#'; pp_model::TILE_CELLS];
        let mut lumas = [0.002f32; pp_model::TILE_CELLS];
        let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
        for i in 0..pp_model::TILE_CELLS {
            probs[i * pp_model::TILE_CLASSES + 1] = 1.0;
        }
        let mut set_cell = |dx: i32, dy: i32, cls: usize, ch: char, luma: f32| {
            let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
            classes[idx] = cls as u8;
            chars[idx] = ch;
            lumas[idx] = luma;
            for c in 0..pp_model::TILE_CLASSES {
                probs[idx * pp_model::TILE_CLASSES + c] = 0.0;
            }
            probs[idx * pp_model::TILE_CLASSES + cls] = 0.93;
        };
        // Exact fl=6 light budget: 21 lit cells (~15.5% of 135)
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                if dx.abs() + dy.abs() <= 2 {
                    set_cell(dx, dy, 0, '.', 0.44);
                }
            }
        }
        // Fill remaining 8 lit cells on rim (21 total: 13 inside diamond + 8 rim) predicting noisy '#'
        for (dx, dy, lum) in [
            (-2, -1, 0.104),
            (-2, 0, 0.239),
            (-2, 1, 0.048),
            (2, -1, 0.100),
            (2, 0, 0.216),
            (2, 1, 0.120),
            (-1, -2, 0.082),
            (1, 2, 0.065),
        ] {
            set_cell(dx, dy, 1, '#', lum);
        }
        let tv = pp_model::TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        };
        let mut slam = VisualSlamState::new();
        slam.observe_frame("DARK GYM", (9, 14), &tv);
        let lm = slam.synthesize_live_map("DARK GYM", (9, 14));
        assert_eq!(
            lm.cell(7, 14),
            Some('?'),
            "fl=6 dim rim (-2,0) luma=0.239 must stay '?'"
        );
        assert_eq!(
            lm.cell(11, 14),
            Some('?'),
            "fl=6 dim rim (+2,0) luma=0.216 must stay '?'"
        );
        assert_eq!(
            lm.cell(9, 12),
            Some('.'),
            "bright diamond (0,-2) luma=0.44 must stay '.'"
        );
    }

    #[test]
    fn visual_slam_cardinal_observation_resists_oblique_spotlight_rim_overwrite() {
        let mk_grid = |specs: &[(i32, i32, usize, char, f32)]| -> pp_model::TileVisionGrid {
            let mut classes = [1u8; pp_model::TILE_CELLS];
            let mut chars = ['#'; pp_model::TILE_CELLS];
            let mut lumas = [0.002f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES + 1] = 1.0;
            }
            for &(dx, dy, cls, ch, luma) in specs {
                let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
                classes[idx] = cls as u8;
                chars[idx] = ch;
                lumas[idx] = luma;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = 0.0;
                }
                probs[idx * pp_model::TILE_CLASSES + cls] = 0.92;
                let other = if cls == 0 { 1 } else { 0 };
                probs[idx * pp_model::TILE_CLASSES + other] = 0.08;
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        // Frame 1 at (16, 18): fl=5 spotlight (~20 lit cells), crisp cardinal (0, -1) -> (16, 17) = '.'
        let mut f1 = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                f1.push((dx, dy, 0, '.', 0.45));
            }
        }
        for (dx, dy) in [
            (0, -2),
            (0, 2),
            (-2, 0),
            (2, 0),
            (-1, -2),
            (1, -2),
            (-2, -1),
            (2, -1),
            (-2, 1),
            (2, 1),
            (-1, 2),
        ] {
            f1.push((dx, dy, 0, '.', 0.36));
        }
        let tv1 = mk_grid(&f1);
        let mut slam = VisualSlamState::new();
        slam.observe_frame("DARK GYM", (16, 18), &tv1);
        assert_eq!(
            slam.synthesize_live_map("DARK GYM", (16, 18)).cell(16, 17),
            Some('.')
        );

        // Frame 2 at (15, 18): oblique rim (1, -1) / (1, -2) sees noisy '#' on (16, 17)/(16, 16) while touching pitch-dark
        let mut f2 = Vec::new();
        for dy in -1..=1 {
            for dx in -1..=1 {
                let is_noisy = (dx, dy) == (1, -1);
                f2.push((
                    dx,
                    dy,
                    if is_noisy { 1 } else { 0 },
                    if is_noisy { '#' } else { '.' },
                    0.44,
                ));
            }
        }
        // Oblique touches pitch-dark rim at (1, -2) with luma=0.35 (bright enough to avoid full skip, dim-rim penalized alpha)
        for (dx, dy, cls, ch, luma) in [
            (0, -2, 0, '.', 0.38),
            (0, 2, 0, '.', 0.38),
            (-2, 0, 0, '.', 0.38),
            (2, 0, 0, '.', 0.38),
            (-1, -2, 0, '.', 0.36),
            (1, -2, 1, '#', 0.35),
            (-2, -1, 0, '.', 0.36),
            (-2, 1, 0, '.', 0.36),
            (-1, 2, 0, '.', 0.36),
            (1, 2, 0, '.', 0.36),
        ] {
            f2.push((dx, dy, cls, ch, luma));
        }
        let tv2 = mk_grid(&f2);
        slam.observe_frame("DARK GYM", (15, 18), &tv2);
        let lm = slam.synthesize_live_map("DARK GYM", (15, 18));
        assert_eq!(
            lm.cell(16, 16),
            Some('.'),
            "low-lit oblique rim overwrite must preserve crisp prior '.' at (16,16)"
        );
        assert_eq!(
            lm.cell(16, 17),
            Some('.'),
            "cardinal 0.72 obs must resist single oblique 0.50 flicker at (16,17)"
        );
    }

    #[test]
    fn visual_slam_live_npcs_detects_moving_npc_on_walked_floor_and_clears_when_gone() {
        let mk_tile = |specs: &[(i32, i32, usize, char, f32)]| -> pp_model::TileVisionGrid {
            let mut classes = [0u8; pp_model::TILE_CELLS];
            let mut chars = ['.'; pp_model::TILE_CELLS];
            let lumas = [0.6f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES] = 0.94;
            }
            for &(dx, dy, cls, ch, p_cls) in specs {
                let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
                classes[idx] = cls as u8;
                chars[idx] = ch;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = 0.0;
                }
                probs[idx * pp_model::TILE_CLASSES + cls] = p_cls;
                probs[idx * pp_model::TILE_CLASSES] = 1.0 - p_cls;
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let mut slam = VisualSlamState::new();
        // Walk across (5,4) so static terrain EMA permanently locks walked => ema[5]=0.0 and ema['.']~0.94.
        slam.observe_frame("COTTAGE", (5, 4), &mk_tile(&[]));
        // Step back to (5,5); observe empty walked floor at (5,4) several times.
        for _ in 0..4 {
            slam.observe_frame("COTTAGE", (5, 5), &mk_tile(&[]));
        }
        // Moving NPC walks onto walked tile (5,4) -> TileVisionNet predicts 'N' with probs[5]=0.52.
        slam.observe_frame("COTTAGE", (5, 5), &mk_tile(&[(0, -1, 5, 'N', 0.52)]));
        let lm1 = slam.synthesize_live_map("COTTAGE", (5, 5));
        assert_eq!(
            lm1.cell(5, 4),
            Some('N'),
            "live_npcs must surface moving NPC on walked floor"
        );
        assert!(
            lm1.objects.iter().any(|o| (o.x, o.y) == (5, 4)),
            "live_npcs must add VISUAL_OBJ at (5,4)"
        );

        // NPC steps off (5,4) -> clear floor probs[0]=0.94, probs[5]=0.00 -> live_npcs clears immediately.
        slam.observe_frame("COTTAGE", (5, 5), &mk_tile(&[]));
        let lm2 = slam.synthesize_live_map("COTTAGE", (5, 5));
        assert_eq!(
            lm2.cell(5, 4),
            Some('.'),
            "live_npcs must clear immediately when floor is clear"
        );
        assert!(!lm2.objects.iter().any(|o| (o.x, o.y) == (5, 4)));
    }

    #[test]
    fn active_interact_goal_drops_when_moving_npc_vacates_tile() {
        let mut g = DynamicWorldGraph::new();
        g.active_goal = Some((
            "COTTAGE".into(),
            ExploreGoal::Interact {
                target: (5, 5),
                face: Button::Up,
                key: "obj:COTTAGE:5,4".into(),
            },
            1,
        ));
        let map = LiveMapData {
            location: "COTTAGE".into(),
            map_key: "COTTAGE".into(),
            player: (4, 5),
            grid: vec![
                "#######".chars().collect(),
                "#.....#".chars().collect(),
                "#.....#".chars().collect(),
                "#.....#".chars().collect(),
                "#.....#".chars().collect(),
                "#.....#".chars().collect(),
                "#######".chars().collect(),
            ],
            width: 7,
            height: 7,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let planned = g.plan_next_goal_sds(
            &map, false, 0.0, 0.0, [0.0; 6], 1.0, None, None, false, false, 5, None,
        );
        assert!(
            !matches!(planned, Some(ExploreGoal::Interact { key, .. }) if key == "obj:COTTAGE:5,4"),
            "stale Interact goal on vacated tile must be dropped"
        );
    }

    #[test]
    fn visual_slam_raw_doors_prefers_floor_adjacent_entrance_over_upper_awning() {
        let mut slam = VisualSlamState::new();
        let m = slam
            .maps
            .entry("ROUTE104".into())
            .or_insert_with(|| SlamMap::new("ROUTE104", "ROUTE 104"));
        for y in 47..=52 {
            for x in 15..=19 {
                let mut cell = SlamCell::default();
                cell.obs_count = 1;
                if (x, y) == (17, 49) || (x, y) == (17, 50) {
                    cell.ema[4] = 0.99; // 'D'
                } else if y <= 50 {
                    cell.ema[1] = 0.95; // '#'
                } else {
                    cell.ema[0] = 0.95; // '.'
                }
                m.cells.insert((x, y), cell);
            }
        }
        m.max_x = 19;
        m.max_y = 52;
        let lm = slam.synthesize_live_map("ROUTE 104", (17, 51));
        assert!(
            lm.warps.iter().any(|w| (w.x, w.y) == (17, 50)),
            "floor-adjacent doorway (17,50) must be kept: {:?}",
            lm.warps
        );
        assert!(
            !lm.warps.iter().any(|w| (w.x, w.y) == (17, 49)),
            "upper roof/awning (17,49) must be deduplicated: {:?}",
            lm.warps
        );
    }

    #[test]
    fn visual_slam_live_npcs_detects_adjacent_north_occlusion_on_known_floor() {
        let mk_tile = |specs: &[(i32, i32, usize, char, f32, f32)]| -> pp_model::TileVisionGrid {
            let mut classes = [0u8; pp_model::TILE_CELLS];
            let mut chars = ['.'; pp_model::TILE_CELLS];
            let lumas = [0.6f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES] = 0.94;
            }
            for &(dx, dy, cls, ch, p_cls, p_floor) in specs {
                let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
                classes[idx] = cls as u8;
                chars[idx] = ch;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = 0.0;
                }
                probs[idx * pp_model::TILE_CLASSES + cls] = p_cls;
                probs[idx * pp_model::TILE_CLASSES] = p_floor;
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let mut slam = VisualSlamState::new();
        // Walk onto (5, 5) while visually observing empty floor (probs[0]=0.94), then move to (5, 6)
        slam.observe_frame("COTTAGE", (5, 5), &mk_tile(&[]));
        slam.observe_frame("COTTAGE", (5, 6), &mk_tile(&[]));
        // NPC steps onto (5, 5) directly North of player -> TileVisionNet predicts '#' (0.78), '.' (0.06), 'N' (0.02)
        slam.observe_frame("COTTAGE", (5, 6), &mk_tile(&[(0, -1, 1, '#', 0.78, 0.06)]));
        let lm1 = slam.synthesize_live_map("COTTAGE", (5, 6));
        assert_eq!(
            lm1.cell(5, 5),
            Some('N'),
            "adjacent occlusion on previously seen floor must surface as live NPC"
        );
        assert!(lm1
            .objects
            .iter()
            .any(|o| (o.x, o.y) == (5, 5) && o.movement_type == "VISUAL_LIVE_NPC"));

        // Clear empty floor returns -> live_npcs clears immediately
        slam.observe_frame("COTTAGE", (5, 6), &mk_tile(&[]));
        let lm2 = slam.synthesize_live_map("COTTAGE", (5, 6));
        assert_eq!(lm2.cell(5, 5), Some('.'));
        assert!(!lm2.objects.iter().any(|o| (o.x, o.y) == (5, 5)));

        // Static carpet/seam at (4, 110) walked over that ALWAYS predicts '#' (never seen with probs[0]>=0.65) must NOT trigger live_npcs
        let mut slam_gym = VisualSlamState::new();
        slam_gym.observe_frame("GYM", (4, 110), &mk_tile(&[(0, -1, 1, '#', 0.90, 0.05)]));
        slam_gym.observe_frame("GYM", (4, 109), &mk_tile(&[(0, 1, 1, '#', 0.90, 0.05)]));
        let lm_gym = slam_gym.synthesize_live_map("GYM", (4, 109));
        assert!(
            !lm_gym.objects.iter().any(|o| (o.x, o.y) == (4, 110)),
            "carpet seam never seen as '.' must not hallucinate NPC"
        );

        // mark_false_live_npc prevents re-insertion even on 'N' prediction
        slam.observe_frame("COTTAGE", (5, 6), &mk_tile(&[(0, -1, 5, 'N', 0.92, 0.05)]));
        slam.mark_false_live_npc("COTTAGE", (5, 5));
        slam.observe_frame("COTTAGE", (5, 6), &mk_tile(&[(0, -1, 5, 'N', 0.92, 0.05)]));
        let lm3 = slam.synthesize_live_map("COTTAGE", (5, 6));
        assert!(
            !lm3.objects.iter().any(|o| (o.x, o.y) == (5, 5)),
            "marked false_npc must stay evicted"
        );
    }

    #[test]
    fn record_transition_scripted_non_move_teleport_skips_phantom_warp() {
        let mk_tv = |pts: &[((i32, i32), char)]| -> pp_model::TileVisionGrid {
            let mut classes = [0u8; pp_model::TILE_CELLS];
            let mut chars = ['.'; pp_model::TILE_CELLS];
            let lumas = [0.6f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES] = 1.0;
            }
            for &((dx, dy), ch) in pts {
                let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
                let cls = pp_model::TILE_CHARS
                    .iter()
                    .position(|&c| c == ch)
                    .unwrap_or(0);
                classes[idx] = cls as u8;
                chars[idx] = ch;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = if c == cls { 1.0 } else { 0.0 };
                }
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let mut slam = VisualSlamState::new();
        let tv_floor = mk_tv(&[]);
        slam.observe_frame("COTTAGE", (3, 3), &tv_floor);
        // Scripted cutscene/NPC boat teleport (was_move=false) between non-door open floor tiles
        slam.record_transition(
            "COTTAGE",
            (3, 3),
            Button::Left,
            "ISLANDTOWN",
            (11, 9),
            true,
            false,
            false,
            &tv_floor,
        );
        assert!(
            !slam.maps["COTTAGE"].discovered_warps.contains_key(&(3, 3)),
            "cutscene teleport must not mint departure warp on floor tile"
        );
        assert!(
            !slam.maps["ISLANDTOWN"]
                .discovered_warps
                .contains_key(&(11, 9)),
            "cutscene teleport must not mint arrival return warp on jetty tile"
        );

        // Actual directional movement (was_move=true) OR door tiles still record warps normally
        let mut slam_move = VisualSlamState::new();
        slam_move.observe_frame("COTTAGE", (3, 3), &tv_floor);
        slam_move.record_transition(
            "COTTAGE",
            (3, 3),
            Button::Up,
            "UPPERFLOOR",
            (4, 4),
            true,
            true,
            false,
            &tv_floor,
        );
        assert_eq!(
            slam_move.maps["COTTAGE"]
                .discovered_warps
                .get(&(3, 3))
                .map(String::as_str),
            Some("UPPERFLOOR")
        );
        assert_eq!(
            slam_move.maps["UPPERFLOOR"]
                .discovered_warps
                .get(&(4, 4))
                .map(String::as_str),
            Some("COTTAGE")
        );

        let mut slam_door = VisualSlamState::new();
        let tv_door = mk_tv(&[((0, 0), 'D')]);
        let tv_door_up = mk_tv(&[((0, -1), 'D')]);
        slam_door.observe_frame("TOWN", (8, 18), &tv_door_up);
        slam_door.record_transition(
            "TOWN",
            (8, 18),
            Button::Up,
            "GYM",
            (5, 27),
            true,
            false,
            false,
            &tv_door,
        );
        assert_eq!(
            slam_door.maps["TOWN"]
                .discovered_warps
                .get(&(8, 17))
                .map(String::as_str),
            Some("GYM")
        );
        assert_eq!(
            slam_door.maps["GYM"]
                .discovered_warps
                .get(&(5, 27))
                .map(String::as_str),
            Some("TOWN")
        );
    }

    #[test]
    fn record_transition_doormat_down_never_snaps_south_void_warp() {
        let mk_tv = || -> pp_model::TileVisionGrid {
            let classes = [0u8; pp_model::TILE_CELLS];
            let chars = ['.'; pp_model::TILE_CELLS];
            let lumas = [0.6f32; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES] = 1.0;
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let mut slam = VisualSlamState::new();
        {
            let m = slam
                .maps
                .entry("ARENAGYM".into())
                .or_insert_with(|| SlamMap::new("ARENAGYM", "ARENA GYM"));
            for y in 25..=28 {
                for x in 0..=17 {
                    let mut c = SlamCell::default();
                    c.obs_count = 1;
                    if y == 25 && (4..=7).contains(&x) {
                        c.ema[0] = 1.0;
                    } else if y == 26 && (5..=6).contains(&x) {
                        c.ema[0] = 1.0;
                    } else if (x, y) == (5, 27) || (x, y) == (6, 27) {
                        c.ema[4] = 1.0; // exit mat
                        if x == 5 {
                            c.walked = true;
                        }
                    } else if (x, y) == (5, 28) {
                        c.ema[4] = 0.9; // noisy below-border void 'D'
                    } else {
                        c.ema[1] = 1.0; // '#'
                    }
                    m.cells.insert((x, y), c);
                }
            }
            m.discovered_warps.insert((5, 27), "OUTTOWN".into());
            m.discovered_warps.insert((5, 28), "OUTTOWN".into());
            m.max_x = 17;
            m.max_y = 28;
        }
        let tv = mk_tv();
        slam.record_transition(
            "ARENAGYM",
            (5, 27),
            Button::Down,
            "OUTTOWN",
            (8, 18),
            true,
            true,
            false,
            &tv,
        );

        let gmap = &slam.maps["ARENAGYM"];
        assert_eq!(
            gmap.discovered_warps.get(&(5, 27)).map(String::as_str),
            Some("OUTTOWN")
        );
        assert_eq!(
            gmap.discovered_warps.get(&(6, 27)).map(String::as_str),
            Some("OUTTOWN")
        );
        assert!(
            !gmap.discovered_warps.contains_key(&(5, 28)),
            "south void cell (5,28) must be removed from discovered_warps"
        );
        assert_eq!(gmap.cells.get(&(5, 28)).map(|c| c.best_char()), Some('#'));

        let lm = slam.synthesize_live_map("ARENA GYM", (5, 27));
        assert_eq!(resolve_warp_tile(&lm, 5, 27), ((5, 27), Some(Button::Down)));
    }

    #[test]
    fn plan_next_goal_sds_unfinished_arena_exit_yields_to_new_frontier() {
        let mut g = DynamicWorldGraph::new();
        g.arena_maps.insert("DARKGYM".into());
        let rows = [
            "#########",
            "##?????##",
            "#.......#",
            "#.......#",
            "#...D...#",
            "#########",
        ];
        let mut map = mk(&rows, (4, 3));
        map.map_key = "DARKGYM".into();
        map.location = "DARK GYM".into();
        map.warps = vec![WarpInfo {
            x: 4,
            y: 4,
            dest_map: "OUTTOWN".into(),
        }];
        g.observe_map(&map, 0);
        g.active_goal = Some((
            "DARKGYM".into(),
            ExploreGoal::TraverseEdge {
                dest_key: "OUTTOWN".into(),
                edge_id: "DARKGYM->warp:0:OUTTOWN@4,4".into(),
                tile: (4, 4),
                push: Some(Button::Down),
            },
            3,
        ));

        // Healthy inside unfinished arena with newly revealed '?' frontier -> yields TraverseEdge to WalkTile
        let g_healthy = g.plan_next_goal_sds(
            &map, false, 0.0, 0.0, [0.0; 6], 1.0, None, None, false, false, 15, None,
        );
        assert!(
            matches!(g_healthy, Some(ExploreGoal::WalkTile { .. })),
            "expected arena exit goal to yield to new frontier, got {g_healthy:?}"
        );

        // When high heal urgency >= 0.50 -> keeps TraverseEdge(OUTTOWN)
        g.active_goal = Some((
            "DARKGYM".into(),
            ExploreGoal::TraverseEdge {
                dest_key: "OUTTOWN".into(),
                edge_id: "DARKGYM->warp:0:OUTTOWN@4,4".into(),
                tile: (4, 4),
                push: Some(Button::Down),
            },
            3,
        ));
        let g_heal = g.plan_next_goal_sds(
            &map, false, 0.85, 0.0, [0.0; 6], 0.25, None, None, false, false, 15, None,
        );
        assert!(
            matches!(g_heal, Some(ExploreGoal::TraverseEdge { ref dest_key, .. }) if dest_key == "OUTTOWN"),
            "low HP must preserve exit goal, got {g_heal:?}"
        );

        // When arena is completed (while remaining in healthy state) -> keeps TraverseEdge(OUTTOWN)
        g.completed_map_keys.insert("DARKGYM".into());
        g.last_need_heal = false;
        g.active_goal = Some((
            "DARKGYM".into(),
            ExploreGoal::TraverseEdge {
                dest_key: "OUTTOWN".into(),
                edge_id: "DARKGYM->warp:0:OUTTOWN@4,4".into(),
                tile: (4, 4),
                push: Some(Button::Down),
            },
            3,
        ));
        let g_done = g.plan_next_goal_sds(
            &map, false, 0.0, 0.0, [0.0; 6], 1.0, None, None, false, false, 15, None,
        );
        assert!(
            matches!(g_done, Some(ExploreGoal::TraverseEdge { ref dest_key, .. }) if dest_key == "OUTTOWN"),
            "completed arena must preserve exit goal, got {g_done:?}"
        );
    }

    #[test]
    fn visual_slam_rollback_recent_at_erases_battle_transition_stamp() {
        let make_grid = |full_wall: bool| {
            let mut classes = [if full_wall { 1u8 } else { 1u8 }; pp_model::TILE_CELLS];
            let mut chars = [if full_wall { '#' } else { '#' }; pp_model::TILE_CELLS];
            let mut lumas = [if full_wall { 0.35f32 } else { 0.002f32 }; pp_model::TILE_CELLS];
            let mut probs = vec![0.0f32; pp_model::TILE_CELLS * pp_model::TILE_CLASSES];
            for i in 0..pp_model::TILE_CELLS {
                probs[i * pp_model::TILE_CLASSES + 1] = 1.0;
            }
            let mut set_cell = |dx: i32, dy: i32, cls: usize, ch: char, luma: f32| {
                let idx = pp_model::TileVisionGrid::cell_idx(dx, dy).unwrap();
                classes[idx] = cls as u8;
                chars[idx] = ch;
                lumas[idx] = luma;
                for c in 0..pp_model::TILE_CLASSES {
                    probs[idx * pp_model::TILE_CLASSES + c] = 0.0;
                }
                probs[idx * pp_model::TILE_CLASSES + cls] = 0.95;
            };
            if full_wall {
                set_cell(0, 0, 0, '.', 0.45);
                // Phantom 'D' at (6, 11) relative to (10, 8) -> (-4, +3)
                set_cell(-4, 3, 4, 'D', 0.38);
            } else {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        set_cell(dx, dy, 0, '.', 0.45);
                    }
                }
            }
            pp_model::TileVisionGrid {
                classes,
                chars,
                lumas,
                probs,
            }
        };

        let clean_tv = make_grid(false);
        let bogus_tv = make_grid(true);

        let mut slam = VisualSlamState::new();
        slam.observe_frame("DEWFORD TOWN GYM", (10, 8), &clean_tv);
        let lm_clean = slam.synthesize_live_map("DEWFORD TOWN GYM", (10, 8));
        assert!(
            matches!(lm_clean.cell(12, 5), None | Some('?')),
            "(12,5) must start unobserved, got {:?}",
            lm_clean.cell(12, 5)
        );
        assert!(slam.maps["DEWFORDTOWNGYM"].cells.get(&(12, 5)).is_none());

        slam.snapshot_before_observe(10, "DEWFORDTOWNGYM", (10, 8));
        slam.observe_frame("DEWFORD TOWN GYM", (10, 8), &bogus_tv);
        let lm_bogus = slam.synthesize_live_map("DEWFORD TOWN GYM", (10, 8));
        assert_eq!(
            lm_bogus.cell(12, 5),
            Some('#'),
            "bogus wipe stamps '#' onto (12,5)"
        );
        assert!(
            lm_bogus.warps.iter().any(|w| (w.x, w.y) == (6, 11)),
            "bogus wipe stamps phantom 'D' at (6,11)"
        );

        assert!(slam.rollback_recent_at(11, 3, "DEWFORDTOWNGYM", (10, 8)));
        let lm_restored = slam.synthesize_live_map("DEWFORD TOWN GYM", (10, 8));
        assert!(
            slam.maps["DEWFORDTOWNGYM"].cells.get(&(12, 5)).is_none(),
            "(12,5) must be erased back to '?'"
        );
        assert!(
            !lm_restored.warps.iter().any(|w| (w.x, w.y) == (6, 11)),
            "phantom 'D' at (6,11) must be removed"
        );
        assert!(
            slam.maps["DEWFORDTOWNGYM"]
                .cells
                .get(&(10, 8))
                .is_some_and(|c| c.walked),
            "(10,8) walked flag must be preserved"
        );
    }

    #[test]
    fn service_counter_detected_even_when_attendant_marked_visual_live_npc() {
        let pc_grid: Vec<Vec<char>> = [
            "###############",
            "###############",
            "#######N#######",
            "###############",
            "#.............#",
            "#.............#",
            "######D########",
        ]
        .into_iter()
        .map(|s| s.chars().collect())
        .collect();
        let center = LiveMapData {
            location: "TEST TOWN POKEMON CENTER 1F".into(),
            map_key: "TESTTOWNPOKEMONCENTER1F".into(),
            player: (7, 4),
            grid: pc_grid,
            width: 15,
            height: 7,
            warps: vec![WarpInfo {
                x: 6,
                y: 6,
                dest_map: "TESTTOWN".into(),
            }],
            objects: vec![ObjInfo {
                x: 7,
                y: 2,
                graphics_id: "VISUAL_LIVE_NPC".into(),
                movement_type: "VISUAL_LIVE_NPC".into(),
                trainer_type: String::new(),
                range_x: 0,
                range_y: 0,
            }],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        assert!(
            center.is_ground_service_facility(),
            "Pokemon Center Nurse marked VISUAL_LIVE_NPC behind counter must be detected as service facility"
        );
        assert!(center.has_service_counter());

        let mart_grid: Vec<Vec<char>> = [
            "############",
            "#..........#",
            "#..........#",
            "###........#",
            "#N#........#",
            "###........#",
            "#..........#",
            "###D########",
        ]
        .into_iter()
        .map(|s| s.chars().collect())
        .collect();
        let mart = LiveMapData {
            location: "TEST TOWN MART".into(),
            map_key: "TESTTOWNMART".into(),
            player: (4, 4),
            grid: mart_grid,
            width: 12,
            height: 8,
            warps: vec![WarpInfo {
                x: 3,
                y: 7,
                dest_map: "TESTTOWN".into(),
            }],
            objects: vec![ObjInfo {
                x: 1,
                y: 4,
                graphics_id: "VISUAL_LIVE_NPC".into(),
                movement_type: "VISUAL_LIVE_NPC".into(),
                trainer_type: String::new(),
                range_x: 0,
                range_y: 0,
            }],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        assert!(
            mart.has_shop_counter(),
            "Mart clerk marked VISUAL_LIVE_NPC behind L-counter must be detected as shop facility"
        );
        assert!(mart.has_service_counter());
    }

    #[test]
    fn slam_padded_minor_cottage_clears_and_reopens_on_milestone_epoch() {
        let mut g = DynamicWorldGraph::new();
        let padded_rows = [
            "????????????????",
            "???#########????",
            "???#.......#????",
            "???#.......#????",
            "???#.......#????",
            "???#.......#????",
            "???#.......#????",
            "???###D#####????",
            "????????????????",
            "????????????????",
            "????????????????",
            "????????????????",
        ];
        let mut cottage = mk(&padded_rows, (6, 5));
        cottage.location = "SLAM SMALL COTTAGE".into();
        cottage.map_key = "SLAMSMALLCOTTAGE".into();
        cottage.warps = vec![WarpInfo {
            x: 6,
            y: 7,
            dest_map: "TOWN".into(),
        }];
        g.open_frontier_maps.insert("SLAMSMALLCOTTAGE".into());
        g.observe_map(&cottage, 10);
        assert!(
            g.cleared_minor_rooms.contains("SLAMSMALLCOTTAGE"),
            "Visual-SLAM padded 16x12 single-exit cottage (35 walkable tiles) must clear into cleared_minor_rooms"
        );
        assert!(
            !g.open_frontier_maps.contains("SLAMSMALLCOTTAGE"),
            "cleared minor room must be removed from open_frontier_maps"
        );

        let town_rows = [
            "##########",
            "#........#",
            "#..D.....#",
            "#........#",
            "##########",
        ];
        let mut town = mk(&town_rows, (4, 2));
        town.location = "TOWN".into();
        town.map_key = "TOWN".into();
        town.warps = vec![WarpInfo {
            x: 3,
            y: 2,
            dest_map: "SLAMSMALLCOTTAGE".into(),
        }];
        town.connections = vec![crate::world_nav::ConnInfo {
            direction: "down".into(),
            map: "ROUTE1".into(),
            offset: 0,
        }];
        g.observe_map(&town, 11);
        assert!(
            !g.cleared_minor_rooms.contains("SLAMSMALLCOTTAGE"),
            "milestone epoch advance on another map must reopen cleared_minor_rooms for newly spawned story NPCs"
        );
    }

    #[test]
    fn record_bump_rejects_unconfirmed_false_warp_after_two_bumps_and_preserves_confirmed_warp() {
        let mut slam = VisualSlamState::new();
        let m = slam
            .maps
            .entry("SCHOOL".into())
            .or_insert_with(|| SlamMap::new("SCHOOL", "SCHOOL"));
        // Unconfirmed false warp desk at (4, 4): high warp EMA posterior ('D')
        let mut false_cell = SlamCell::default();
        false_cell.ema[4] = 0.85;
        false_cell.obs_count = 2;
        m.cells.insert((4, 4), false_cell);

        // Confirmed warp at (5, 8) registered in `discovered_warps`
        let mut real_cell = SlamCell::default();
        real_cell.ema[4] = 0.85;
        real_cell.obs_count = 2;
        m.cells.insert((5, 8), real_cell);
        m.discovered_warps.insert((5, 8), "TOWN".into());

        slam.record_bump("SCHOOL", (4, 4));
        let c1 = &slam.maps["SCHOOL"].cells[&(4, 4)];
        assert_eq!(c1.false_warp_bumps, 1);
        assert!(
            !c1.false_warp,
            "single bump must not immediately reject an unconfirmed warp"
        );
        assert_eq!(c1.best_char(), 'D');

        slam.record_bump("SCHOOL", (4, 4));
        let c2 = &slam.maps["SCHOOL"].cells[&(4, 4)];
        assert_eq!(c2.false_warp_bumps, 2);
        assert!(
            c2.false_warp,
            "second bump on unconfirmed 'D' must set false_warp=true"
        );
        assert!(
            c2.bumped,
            "second bump on unconfirmed 'D' must mark bumped=true"
        );
        assert_eq!(
            c2.best_char(),
            '#',
            "rejected false warp desk must become '#' wall"
        );

        slam.record_bump("SCHOOL", (5, 8));
        slam.record_bump("SCHOOL", (5, 8));
        let cw = &slam.maps["SCHOOL"].cells[&(5, 8)];
        assert!(
            !cw.false_warp,
            "confirmed warp in discovered_warps must never be rejected"
        );
        assert!(!cw.bumped);
        assert_eq!(cw.best_char(), 'D');
    }

    #[test]
    fn indoor_zero_progress_exits_suppress_locked_room_until_epoch_while_battle_preserves_gym(
    ) {
        let mut g = DynamicWorldGraph::new();
        let town_rows = [
            "##########",
            "#........#",
            "#..D...D.#",
            "#........#",
            "##########",
        ];
        let mut town = mk(&town_rows, (4, 2));
        town.location = "HUBTOWN".into();
        town.map_key = "HUBTOWN".into();
        town.warps = vec![
            WarpInfo {
                x: 3,
                y: 2,
                dest_map: "LOCKEDGYM".into(),
            },
            WarpInfo {
                x: 7,
                y: 2,
                dest_map: "ACTIVEGYM".into(),
            },
        ];
        town.connections = vec![crate::world_nav::ConnInfo {
            direction: "up".into(),
            map: "NORTHROUTE".into(),
            offset: 0,
        }];
        g.observe_map(&town, 10);

        let gym_rows = [
            "#########",
            "#...N...#",
            "#.......#",
            "#...D...#",
            "#########",
        ];
        let mut locked = mk(&gym_rows, (4, 2));
        locked.location = "LOCKED GYM".into();
        locked.map_key = "LOCKEDGYM".into();
        locked.warps = vec![WarpInfo {
            x: 4,
            y: 3,
            dest_map: "HUBTOWN".into(),
        }];
        locked.objects = vec![ObjInfo {
            x: 4,
            y: 1,
            graphics_id: "OBJ_EVENT_GFX_MAN".into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        }];
        g.observe_map(&locked, 10);
        g.pending_object_maps.insert("LOCKEDGYM".into());
        g.open_frontier_maps.insert("LOCKEDGYM".into());
        g.arena_retreat_maps.insert("LOCKEDGYM".into());
        g.arena_maps.insert("LOCKEDGYM".into());

        // A gym exit after an actual battle attempt must NOT get exhausted.
        let mut active = locked.clone();
        active.location = "ACTIVE GYM".into();
        active.map_key = "ACTIVEGYM".into();
        g.observe_map(&active, 10);
        g.pending_object_maps.insert("ACTIVEGYM".into());
        g.arena_maps.insert("ACTIVEGYM".into());
        g.record_indoor_exit_outcome("ACTIVEGYM", false, false, true);
        assert!(
            !g.epoch_exhausted_rooms.contains("ACTIVEGYM"),
            "a battle attempt must keep the gym open for a retreat"
        );
        // A heal trip without a single battle is not a failed attempt: it must
        // not turn the gym into a persistent arena_retreat target.
        g.record_indoor_exit_outcome("ACTIVEGYM", false, true, false);
        assert!(
            g.epoch_exhausted_rooms.contains("ACTIVEGYM"),
            "heal-only arena exit with zero battles exhausts the arena"
        );

        // A story-locked arena is suppressed after the first zero-battle exit
        // (no failed attempt to retry) and leaves Tier-0/1 cognitive opts.
        g.record_indoor_exit_outcome("LOCKEDGYM", false, false, false);
        assert!(
            g.epoch_exhausted_rooms.contains("LOCKEDGYM"),
            "a zero-battle arena exit must suppress LOCKEDGYM immediately"
        );
        assert!(!g.pending_object_maps.contains("LOCKEDGYM"));
        assert!(!g.open_frontier_maps.contains("LOCKEDGYM"));
        assert!(!g.arena_retreat_maps.contains("LOCKEDGYM"));
        g.record_indoor_exit_outcome("LOCKEDGYM", false, false, false);
        assert!(
            g.epoch_exhausted_rooms.contains("LOCKEDGYM"),
            "repeated zero-progress exits keep LOCKEDGYM suppressed"
        );
        assert!(!g.pending_object_maps.contains("LOCKEDGYM"));
        assert!(!g.open_frontier_maps.contains("LOCKEDGYM"));
        assert!(!g.arena_retreat_maps.contains("LOCKEDGYM"));

        g.observe_map(&town, 10);
        let ranked = g.rank_cognitive_candidates("HUBTOWN", false, 22, 6);
        assert!(
            !ranked.iter().any(|k| k == "LOCKEDGYM"),
            "exhausted LOCKEDGYM must disappear from rank_cognitive_candidates: {ranked:?}"
        );

        // Advancing milestone epoch reopens LOCKEDGYM automatically
        g.arena_retreat_maps.insert("STALERETREAT".into());
        g.observe_map(&town, 11);
        assert!(!g.epoch_exhausted_rooms.contains("LOCKEDGYM"));
        assert!(
            !g.arena_retreat_maps.contains("STALERETREAT"),
            "a milestone epoch advance must clear a stale arena-retreat intent"
        );
        assert!(g.empty_exit_counts.is_empty());
    }

    #[test]
    fn live_map_from_json_and_visual_map_parse_grid_warps_objects_and_puzzles() {
        let j = serde_json::json!({
            "success": true,
            "location": "MAP_MAUVILLE_CITY_GYM",
            "player": { "x": 4, "y": 5 },
            "grid": [
                "#######",
                "#..*..#",
                "#.....#",
                "#..D..#",
                "#######"
            ],
            "warps": [
                { "x": 3, "y": 3, "dest_map": "MAP_MAUVILLE_CITY" }
            ],
            "objects": [
                {
                    "x": 2,
                    "y": 2,
                    "graphics_id": "OBJ_EVENT_GFX_MAN",
                    "movement_type": "MOVEMENT_TYPE_FACE_DOWN",
                    "trainer_type": "TRAINER_TYPE_NORMAL",
                    "movement_range_x": 0,
                    "movement_range_y": 0
                }
            ],
            "connections": []
        });
        let m = LiveMapData::from_json(&j).expect("from_json");
        assert_eq!(m.map_key, "MAUVILLECITYGYM");
        assert_eq!(m.player, (4, 5));
        assert_eq!(m.width, 7);
        assert_eq!(m.height, 5);
        assert_eq!(m.warps.len(), 1);
        assert_eq!(m.objects.len(), 1);
        assert!(
            m.has_puzzle_tiles,
            "from_json must set has_puzzle_tiles for '*' cells"
        );

        let st_vm = serde_json::json!({
            "player": { "location": "MAP_ISLAND_ROOM" },
            "map": {
                "visual_map": "# # # # #\n# . . . #\n# . P . #\n# . D . #\n# # # # #"
            }
        });
        let vm = LiveMapData::from_visual_map(&st_vm).expect("from_visual_map");
        assert_eq!(vm.map_key, "ISLANDROOM");
        assert_eq!(vm.player, (2, 2));
        assert_eq!(vm.warps.len(), 1);
        assert_eq!((vm.warps[0].x, vm.warps[0].y), (2, 3));
        assert!(!vm.has_puzzle_tiles);
    }

    #[test]
    fn from_json_drops_non_triggerable_warp_events() {
        // Lavaridge Gym has warp events on plain (behavior 0) tiles that never
        // trigger in the game (B1F (8,6) etc). The builder marks them
        // triggerable=false and the runtime must not treat them as warps.
        let j = serde_json::json!({
            "success": true,
            "location": "MAP_LAVARIDGE_TOWN_GYM_B1F",
            "player": { "x": 4, "y": 4 },
            "grid": [
                "#######",
                "#.....#",
                "#.....#",
                "#.....#",
                "#.....#",
                "#######"
            ],
            "warps": [
                { "x": 3, "y": 1, "dest_map": "MAP_LAVARIDGE_TOWN_GYM_1F", "dest_warp_id": "2", "triggerable": true },
                { "x": 3, "y": 2, "dest_map": "MAP_LAVARIDGE_TOWN_GYM_1F", "dest_warp_id": "19", "triggerable": false }
            ],
            "objects": [],
            "connections": []
        });
        let m = LiveMapData::from_json(&j).expect("from_json");
        assert_eq!(
            m.warps.len(),
            1,
            "non-triggerable warp events must be dropped"
        );
        assert_eq!((m.warps[0].x, m.warps[0].y), (3, 1));
    }

    #[test]
    fn shop_counter_rejects_false_runtime_object_on_wall_tile() {
        let mut m = mk(
            &[
                "##########",
                "#.##....#",
                "###......#",
                "#........#",
                "##########",
            ],
            (1, 1),
        );
        m.warps = vec![WarpInfo {
            x: 5,
            y: 4,
            dest_map: "MAP_TEST".into(),
        }];
        let clerk = |x, y| ObjInfo {
            x,
            y,
            graphics_id: "OBJ_EVENT_GFX_WOMAN_2".into(),
            movement_type: "MOVEMENT_TYPE_FACE_RIGHT".into(),
            trainer_type: "TRAINER_TYPE_NONE".into(),
            range_x: 0,
            range_y: 0,
        };

        // A real clerk stands on a walkable tile with counter walls to the
        // right and below.
        m.objects = vec![clerk(1, 1)];
        assert_eq!(m.cell(1, 1), Some('.'));
        assert_eq!(m.cell(2, 1), Some('#'));
        assert_eq!(m.cell(1, 2), Some('#'));
        assert!(m.is_shop_counter_attendant(&m.objects[0]));
        assert!(m.has_shop_counter());

        // A false runtime object on a wall tile must not mint a shop counter
        // even if the surrounding wall geometry matches.
        m.objects = vec![clerk(2, 1)];
        assert!(!m.is_shop_counter_attendant(&m.objects[0]));
        assert!(!m.has_shop_counter());
    }

    #[test]
    fn clearable_blockers_include_stale_object_tiles() {
        let mut g = DynamicWorldGraph::new();
        assert!(!g.has_clearable_blockers());
        g.blocked_obj_tiles.insert(("TEST".into(), 1, 2));
        assert!(
            g.has_clearable_blockers(),
            "stale runtime object tiles must trigger unbox recovery"
        );
    }

    #[test]
    fn script_barriers_survive_map_scoped_retain_when_reapplied() {
        // Regression for stage_04 barrier6: after a battle exit the UI-streak
        // recovery retained only the current map's virtual obstacles, dropping
        // the dialog push-back barriers (vobs 4 -> 0 while sbar stayed 4).
        let mut g = DynamicWorldGraph::new();
        g.mark_script_barrier("ROUTE111", 11, 61);
        g.mark_script_barrier("ROUTE111", 12, 61);
        g.virtual_obstacles.insert(("OTHER".into(), 3, 4));
        g.virtual_obstacles.retain(|(m, _, _)| m != "ROUTE111");
        assert!(!g.virtual_obstacles.contains(&("ROUTE111".into(), 11, 61)));
        assert!(g.virtual_obstacles.contains(&("OTHER".into(), 3, 4)));
        g.reapply_script_barriers();
        assert_eq!(g.script_barriers.len(), 2);
        assert!(
            g.virtual_obstacles.contains(&("ROUTE111".into(), 11, 61)),
            "script push-back barriers must be restored after a map-scoped clear"
        );
        assert!(
            g.virtual_obstacles.contains(&("ROUTE111".into(), 12, 61)),
            "every script barrier must be restored"
        );
        assert!(g.virtual_obstacles.contains(&("OTHER".into(), 3, 4)));
    }

    fn tiny_rotating_puzzle() -> crate::rotating_puzzle::RotatingPuzzle {
        crate::rotating_puzzle::RotatingPuzzle {
            map_key: "TEST".into(),
            tiles: HashMap::from([((2, 1), (0u8, 0u8))]),
            switches: vec![((1, 1), 0)],
            warps: HashMap::new(),
            initial: vec![(2, 1)],
            statues: vec![(2, 1)],
            plan: Vec::new(),
            plan_idx: 0,
            last_player: None,
            solved: false,
            hop: None,
            leaders: vec![(4, 2)],
            blockers: Vec::new(),
        }
    }

    #[test]
    fn rotating_puzzle_press_clears_stale_bump_obstacles() {
        let mut m = mk(&["#####", "#...#", "#...#", "#...#", "#####"], (1, 2));
        let mut g = DynamicWorldGraph::new();
        g.rotating_puzzle = Some(tiny_rotating_puzzle());
        g.observe_map(&m, 0); // first observation: last_player initialised
        g.virtual_obstacles.insert(("TEST".into(), 2, 1)); // bump-derived
        g.virtual_obstacles.insert(("TEST".into(), 4, 4)); // script barrier below
        g.virtual_obstacles.insert(("OTHER".into(), 9, 9));
        g.blocked_moves.insert(("TEST".into(), 1, 1, 2, 1));
        g.blocked_moves.insert(("OTHER".into(), 1, 1, 2, 1));
        g.script_barriers.insert(("TEST".into(), 4, 4));
        m.player = (1, 1); // step onto the color-0 switch -> press
        g.observe_map(&m, 0);
        let rp = g.rotating_puzzle.as_ref().unwrap();
        assert_eq!(rp.statues, vec![(3, 1)], "press moves the statue right");
        assert!(
            !g.virtual_obstacles.contains(&("TEST".into(), 2, 1)),
            "stale bump obstacle on the vacated statue tile must be cleared"
        );
        assert!(
            g.virtual_obstacles.contains(&("TEST".into(), 4, 4)),
            "persistent script barriers survive the invalidation"
        );
        assert!(
            g.virtual_obstacles.contains(&("OTHER".into(), 9, 9)),
            "other maps are untouched"
        );
        assert!(g.blocked_moves.iter().all(|(mk, ..)| mk != "TEST"));
        assert!(g.blocked_moves.contains(&("OTHER".into(), 1, 1, 2, 1)));
    }

    #[test]
    fn rotating_puzzle_starts_over_when_the_map_is_entered_again() {
        let mut m = mk(&["#####", "#...#", "#...#", "#...#", "#####"], (1, 2));
        m.warps = vec![WarpInfo {
            x: 1,
            y: 4,
            dest_map: "TOWN".into(),
        }];
        let mut g = DynamicWorldGraph::new();
        g.rotating_puzzle = Some(tiny_rotating_puzzle());
        g.observe_map(&m, 0);
        m.player = (1, 1); // press
        g.observe_map(&m, 0);
        let statues = |g: &DynamicWorldGraph| g.rotating_puzzle.as_ref().unwrap().statues.clone();
        assert_eq!(statues(&g), vec![(3, 1)]);

        // A map name misread for one frame, far from any door, changes nothing.
        g.current_map = "MISREAD".into();
        m.player = (3, 2);
        g.observe_map(&m, 0);
        assert_eq!(statues(&g), vec![(3, 1)]);

        // Lost, back in town, in through the door: the game reset the statues.
        g.current_map = "TOWN".into();
        g.rotating_puzzle.as_mut().unwrap().solved = true;
        m.player = (1, 3);
        g.observe_map(&m, 0);
        assert_eq!(statues(&g), vec![(2, 1)]);
    }

    #[test]
    fn rotating_plan_detour_uses_walkable_closure_not_raw_cell() {
        let m = mk(&["#####", "#...#", "#...#", "#...#", "#####"], (1, 1));
        let mut g = DynamicWorldGraph::new();
        let mut rp = tiny_rotating_puzzle();
        rp.statues = vec![(2, 1)];
        rp.plan = vec![((1, 1), 0)];
        rp.plan_idx = 0;
        rp.last_player = Some((1, 1));
        g.rotating_puzzle = Some(rp);
        // (2,1) is a raw '.' cell but holds the statue; (1,2) is the free neighbour.
        let goal = g.select_new_goal(
            &m,
            false,
            0.0,
            0.0,
            [0.0; 6],
            1.0,
            None,
            None,
            false,
            false,
            10,
            None,
        );
        match goal {
            Some(ExploreGoal::WalkTile { target }) => assert_eq!(target, (1, 2)),
            other => panic!("expected WalkTile detour to the free neighbour, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod connection_offset_tests {
    use super::*;

    fn open_map(width: i32, height: i32, player: (i32, i32)) -> LiveMapData {
        LiveMapData {
            location: "OFFSET TEST".into(),
            map_key: "OFFSETTEST".into(),
            player,
            grid: vec![vec!['.'; width as usize]; height as usize],
            width,
            height,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        }
    }

    #[test]
    fn offset_border_targets_connected_overlap_not_map_midpoint() {
        let map = open_map(100, 20, (10, 10));
        let empty = HashSet::new();
        let (tile, btn) = find_border_to_offset_filtered(&map, "down", 80, &empty, &empty)
            .expect("offset border");
        assert_eq!(tile, (80, 19));
        assert_eq!(btn, Button::Down);

        // Negative offsets clamp into the current map's overlapping edge.
        let (tile, btn) = find_border_to_offset_filtered(&map, "right", -50, &empty, &empty)
            .expect("negative offset border");
        assert_eq!(tile, (99, 0));
        assert_eq!(btn, Button::Right);
    }
}

/// POKE-G7 `sds_top1` axis: the navigation decision on real captured maps must
/// not flip unless the golden file is updated on purpose.
#[cfg(test)]
mod decision_canary_tests {
    use super::*;

    fn decide(map: &LiveMapData, need_heal: bool) -> String {
        let mut g = DynamicWorldGraph::new();
        g.observe_map(map, 0);
        g.observe_component(map);
        match g.plan_next_goal(map, false, need_heal, false, None, false, false, 30) {
            None => "none".into(),
            Some(ExploreGoal::Interact { key, target, .. }) => {
                format!("interact|{key}|{},{}", target.0, target.1)
            }
            Some(ExploreGoal::TraverseEdge { edge_id, tile, .. }) => {
                format!("edge|{edge_id}|{},{}", tile.0, tile.1)
            }
            Some(ExploreGoal::WalkTile { target }) => format!("walk|{},{}", target.0, target.1),
        }
    }

    #[test]
    fn sds_top1_goal_flip_count_is_zero() {
        // PP_CANARY_DIR points at a scratch capture for offline diagnosis.
        let dir = std::env::var_os("PP_CANARY_DIR").map_or_else(
            || {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures/decision_canaries")
            },
            std::path::PathBuf::from,
        );
        let bless = std::env::var_os("PP_CANARY_BLESS").is_some();
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("decision canary directory")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        files.sort();
        assert!(!files.is_empty(), "no decision canary fixtures");
        let mut flips = Vec::new();
        for path in files {
            let text = std::fs::read_to_string(&path).unwrap();
            let mut out = String::new();
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                let mut row: Value = serde_json::from_str(line).expect("canary row");
                let map = LiveMapData::from_json(&row["map"]).expect("canary map");
                let got = serde_json::json!({
                    "healthy": decide(&map, false),
                    "need_heal": decide(&map, true),
                });
                // The decision itself must be reproducible, or a flip is noise.
                assert_eq!(got["healthy"], decide(&map, false).as_str(), "{}", map.map_key);
                if bless {
                    row["expected"] = got;
                    out.push_str(&serde_json::to_string(&row).unwrap());
                    out.push('\n');
                } else if row["expected"] != got {
                    flips.push(format!(
                        "{} {}: expected {} got {got}",
                        row["stage"], map.map_key, row["expected"]
                    ));
                }
            }
            if bless {
                std::fs::write(&path, out).unwrap();
            }
        }
        assert!(flips.is_empty(), "{} sds_top1 flips:\n{}", flips.len(), flips.join("\n"));
    }
}
