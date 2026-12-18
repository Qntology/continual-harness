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
        let trimmed = up.strip_prefix("MAP_").unwrap_or(&up);
        let mut key: String = trimmed.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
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
                            movement_type: o
                                .get("movement_type")
                                .and_then(|m| m.as_str())
                                .unwrap_or("")
                                .to_string(),
                            trainer_type: o
                                .get("trainer_type")
                                .and_then(|t| t.as_str())
                                .unwrap_or("")
                                .to_string(),
                            range_x: o.get("movement_range_x").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                            range_y: o.get("movement_range_y").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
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
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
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
            has_puzzle_tiles: false,
        })
    }

    /// Fallback parser for `st["map"]["visual_map"]` when `/mcp/get_map_data` lacks a Porymap grid (e.g. `Map_11_01`).
    pub fn from_visual_map(state: &Value) -> Option<Self> {
        let location = state.get("player")?.get("location")?.as_str()?.trim().to_string();
        if location.is_empty() {
            return None;
        }
        let map_key = Self::canonical_key(&location);
        let vm = state.get("map")?.get("visual_map")?.as_str()?;
        let mut grid: Vec<Vec<char>> = Vec::new();
        let mut player: Option<(i32, i32)> = None;
        let mut s_warps: Vec<WarpInfo> = Vec::new();
        let mut d_warps: Vec<WarpInfo> = Vec::new();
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
                } else if ch == 'S' {
                    s_warps.push(WarpInfo {
                        x: x as i32,
                        y: y as i32,
                        dest_map: "__EXIT__".to_string(),
                    });
                } else if ch == 'D' {
                    d_warps.push(WarpInfo {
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
        let has_walkable_nbr = [(0, 1), (0, -1), (1, 0), (-1, 0)].into_iter().any(|(dx, dy)| {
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
        let mut out = Self {
            location,
            map_key,
            player,
            grid,
            width,
            height,
            warps: Vec::new(),
            objects: Vec::new(),
            connections: Vec::new(),
            has_puzzle_tiles: false,
        };
        let empty = HashSet::new();
        let reach_s: Vec<WarpInfo> = s_warps
            .into_iter()
            .filter(|w| astar_exact(&out, (w.x, w.y), &empty, false).is_some())
            .collect();
        if !reach_s.is_empty() {
            out.warps = reach_s;
        } else {
            let reach_d: Vec<WarpInfo> = d_warps
                .into_iter()
                .filter(|w| astar_exact(&out, (w.x, w.y), &empty, false).is_some())
                .collect();
            if !reach_d.is_empty() {
                out.warps = reach_d;
            }
        }
        if out.warps.is_empty() {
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
        matches!(ch, '.' | '~' | 'D' | 'S' | '&' | 'P' | 'I' | '^')
    }

    /// Parse one live `metatile_info` cell into (collision_blocked, surfable, behavior_name).
    fn live_cell(cell: &Value) -> Option<(bool, bool, String)> {
        let obj = cell.as_object()?;
        let collision = obj.get("collision").and_then(|v| v.as_i64()).unwrap_or(0);
        let passable = obj.get("passable").and_then(|v| v.as_bool()).unwrap_or(true);
        let surfable = obj.get("surfable").and_then(|v| v.as_bool()).unwrap_or(false);
        let behavior = obj.get("behavior").and_then(|v| v.as_str()).unwrap_or("NORMAL").to_string();
        Some((collision != 0 || !passable, surfable, behavior))
    }

    /// Reconcile the static Porymap grid with the live 15x15 RAM metatile window centred on the player
    /// (water, closed barriers, opened doors/switch-gated corridors). Returns non-NORMAL live behaviours.
    pub fn apply_live_ram_overlay(&mut self, state: &Value) -> HashMap<(i32, i32), String> {
        let mut behaviors: HashMap<(i32, i32), String> = HashMap::new();
        self.has_puzzle_tiles = false;
        let Some(rows) = state.get("map").and_then(|m| m.get("metatile_info")).and_then(|v| v.as_array()) else {
            return behaviors;
        };
        let is_indoor = self.connections.is_empty();
        let (px, py) = self.player;
        for (r, row) in rows.iter().enumerate() {
            let Some(cells) = row.as_array() else { continue };
            for (c, cell) in cells.iter().enumerate() {
                let (wx, wy) = (px + c as i32 - 7, py + r as i32 - 7);
                if (wx, wy) == self.player {
                    continue;
                }
                let Some(cur) = self.cell(wx, wy) else { continue };
                let Some((blocked, surfable, behavior)) = Self::live_cell(cell) else { continue };
                if behavior != "NORMAL" && !behavior.is_empty() {
                    if behavior.contains("ICE")
                        || behavior.contains("GYM")
                        || behavior.contains("SWITCH")
                        || behavior.contains("CRACKED")
                        || behavior.contains("TELEPORT")
                        || behavior.contains("ROTATING")
                    {
                        self.has_puzzle_tiles = true;
                    }
                    behaviors.insert((wx, wy), behavior.clone());
                }
                if matches!(cur, 'D' | 'S' | 'N' | 'P' | 'I') {
                    continue;
                }
                let on_outer_border = wx == 0 || wx == self.width - 1 || wy == 0 || wy == self.height - 1;
                let new_ch = if surfable {
                    'W'
                } else if blocked {
                    if matches!(cur, '.' | '~') { '#' } else { cur }
                } else if matches!(cur, '#' | 'W' | '↓' | '↑' | '←' | '→')
                    && !behavior.contains("JUMP")
                    && !(is_indoor && on_outer_border && cur == '#')
                {
                    '.'
                } else {
                    cur
                };
                if new_ch != cur {
                    self.grid[wy as usize][wx as usize] = new_ch;
                }
            }
        }
        behaviors
    }

    /// All generic Porymap `coord_events` trigger tiles keyed by canonical map key (zero map-specific logic).
    pub fn load_all_coord_events(repo: &std::path::Path) -> HashMap<String, Vec<(i32, i32)>> {
        let mut out: HashMap<String, Vec<(i32, i32)>> = HashMap::new();
        let root = repo.join("pokemon_env").join("porymap").join("data").join("maps");
        let Ok(rd) = std::fs::read_dir(&root) else { return out };
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            let Ok(txt) = std::fs::read_to_string(ent.path().join("map.json")) else { continue };
            let Ok(v) = serde_json::from_str::<Value>(&txt) else { continue };
            let Some(arr) = v.get("coord_events").and_then(|a| a.as_array()) else { continue };
            let mut tiles = Vec::new();
            for e in arr {
                if e.get("type").and_then(|t| t.as_str()) == Some("weather") {
                    continue;
                }
                if let (Some(x), Some(y)) = (e.get("x").and_then(|x| x.as_i64()), e.get("y").and_then(|y| y.as_i64())) {
                    tiles.push((x as i32, y as i32));
                }
            }
            if !tiles.is_empty() {
                out.insert(Self::canonical_key(&name), tiles);
            }
        }
        out
    }

    #[allow(dead_code)]
    pub fn is_walkable_with_surf(ch: char, can_surf: bool) -> bool {
        Self::is_walkable_tile(ch) || (can_surf && ch == 'W')
    }

    /// True if this indoor map is a trainer arena (Gym/Hideout/etc. with >= 2 trainers and zero tall grass).
    pub fn is_trainer_arena(&self) -> bool {
        self.connections.is_empty()
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && self.objects.iter().filter(|o| !o.trainer_type.is_empty() && o.trainer_type != "TRAINER_TYPE_NONE").count() >= 2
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
        !o.movement_type.contains("WANDER")
            && o.movement_type == "MOVEMENT_TYPE_FACE_DOWN"
            && !o.graphics_id.contains("ITEM_BALL")
            && !o.graphics_id.contains("BAG")
            && o.y >= 1
            && o.y <= self.height / 2
            && self.cell(o.x, o.y + 2).is_some_and(|c| Self::is_walkable_tile(c) || c == 'N')
            && [-1, 0, 1]
                .into_iter()
                .all(|dx| self.cell(o.x + dx, o.y + 1).is_some_and(|c| !Self::is_walkable_tile(c)))
    }

    /// True if `o` is a stationary shop clerk standing behind a corner/vertical service counter (e.g. Poke Mart).
    pub fn is_shop_counter_attendant(&self, o: &ObjInfo) -> bool {
        !o.movement_type.contains("WANDER")
            && o.movement_type == "MOVEMENT_TYPE_FACE_RIGHT"
            && self.cell(o.x + 1, o.y).is_some_and(|c| !Self::is_walkable_tile(c))
            && self.cell(o.x, o.y + 1).is_some_and(|c| !Self::is_walkable_tile(c))
    }

    /// True if this indoor map is a ground-floor shop counter facility (e.g. Poke Mart).
    pub fn has_shop_counter(&self) -> bool {
        self.connections.is_empty()
            && (self.width * self.height) <= 300
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && self.objects.iter().any(|o| self.is_shop_counter_attendant(o))
            && self.warps.iter().any(|w| w.y >= self.height - 2)
    }

    /// True if this indoor map contains a Porymap service counter (healing center or shop).
    pub fn has_service_counter(&self) -> bool {
        self.connections.is_empty()
            && (self.width * self.height) <= 300
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && (self.objects.iter().any(|o| self.is_north_counter_attendant(o))
                || self.has_shop_counter())
    }

    /// True if this is a ground-floor healing service facility (e.g. Pokemon Center 1F) with a bottom-border exit.
    pub fn is_ground_service_facility(&self) -> bool {
        self.connections.is_empty()
            && (self.width * self.height) <= 300
            && !self.grid.iter().flatten().any(|&c| c == '~')
            && self.objects.iter().any(|o| self.is_north_counter_attendant(o))
            && self.warps.iter().any(|w| w.y >= self.height - 2)
    }
}

#[derive(Copy, Clone, PartialEq)]
struct Node {
    f: f32,
    g: f32,
    x: i32,
    y: i32,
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
pub fn astar_path_field(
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
                && visit_heat.is_none_or(|vh| vh.get(&(map.map_key.clone(), p.0, p.1)).copied().unwrap_or(0.0) <= 0.0)
        })
        .collect();

    let mut dist: HashMap<(i32, i32), f32> = HashMap::new();
    let mut prev: HashMap<(i32, i32), ((i32, i32), Button)> = HashMap::new();
    let mut pq = BinaryHeap::new();
    let h0 = ((gx - sx).abs() + (gy - sy).abs()) as f32;
    dist.insert((sx, sy), 0.0);
    pq.push(Node { f: h0, g: 0.0, x: sx, y: sy });

    let mut best = (sx, sy);
    let mut best_h = (gx - sx).abs() + (gy - sy).abs();

    while let Some(Node { g, x, y, .. }) = pq.pop() {
        if g > *dist.get(&(x, y)).unwrap_or(&f32::INFINITY) {
            continue;
        }
        let hd = (gx - x).abs() + (gy - y).abs();
        if hd < best_h {
            best_h = hd;
            best = (x, y);
        }
        if (x, y) == (gx, gy) {
            best = (x, y);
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
            let Some(sym) = map.cell(nx, ny) else { continue };
            let is_g = (nx, ny) == (gx, gy);
            if !passable(sym, dx, dy, is_g) {
                continue;
            }
            if blocked_moves.is_some_and(|bm| bm.contains(&(map.map_key.clone(), x, y, nx, ny))) {
                continue;
            }
            if !is_g && (blocked.contains(&(map.map_key.clone(), nx, ny)) || obj_set.contains(&(nx, ny))) {
                continue;
            }
            let mut cost = 1.0f32;
            if !is_g && warp_set.contains(&(nx, ny)) {
                cost += 200.0;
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
                    if avoid_grass && !o.trainer_type.is_empty() && o.trainer_type != "TRAINER_TYPE_NONE" && d2 <= 9 {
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
            if ng < *dist.get(&(nx, ny)).unwrap_or(&f32::INFINITY) {
                dist.insert((nx, ny), ng);
                prev.insert((nx, ny), ((x, y), btn));
                let f = ng + ((gx - nx).abs() + (gy - ny).abs()) as f32;
                pq.push(Node { f, g: ng, x: nx, y: ny });
            }
        }
    }

    let mut path = Vec::new();
    let mut cur = best;
    while let Some(&(p, b)) = prev.get(&cur) {
        path.push(b);
        if p == (sx, sy) {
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
    let path = astar_path_field(map, (gx, gy), blocked, avoid_grass, visit_heat, blocked_moves);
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

/// General Porymap warp geometry: if `(wx, wy)` is walkable, walk there; else walk to adjacent walkable tile + step toward warp.
pub fn resolve_warp_tile(map: &LiveMapData, wx: i32, wy: i32) -> ((i32, i32), Option<Button>) {
    if map.cell(wx, wy + 1) == Some('S') {
        return ((wx, wy + 1), Some(Button::Up));
    }
    if map.cell(wx, wy).is_some_and(|c| !LiveMapData::is_walkable_tile(c)) || map.cell(wx, wy) == Some('D') {
        if map.cell(wx - 1, wy) == Some('S') {
            return ((wx - 1, wy), Some(Button::Right));
        }
        if map.cell(wx + 1, wy) == Some('S') {
            return ((wx + 1, wy), Some(Button::Left));
        }
    }
    if map.cell(wx, wy - 1) == Some('S') && map.cell(wx, wy + 1).is_none_or(|c| !LiveMapData::is_walkable_tile(c)) {
        return ((wx, wy - 1), Some(Button::Down));
    }
    let has_walkable_nbr = [(0, 1), (0, -1), (1, 0), (-1, 0)]
        .into_iter()
        .any(|(dx, dy)| map.cell(wx + dx, wy + dy).is_some_and(LiveMapData::is_walkable_tile));
    if map.cell(wx, wy).is_some_and(LiveMapData::is_walkable_tile) && has_walkable_nbr {
        let push = if wy == map.height - 1
            || map.cell(wx, wy + 1).is_none()
            || (map.cell(wx, wy + 1) == Some('#') && map.cell(wx, wy - 1).is_some_and(LiveMapData::is_walkable_tile))
        {
            Some(Button::Down)
        } else if wy == 0
            || map.cell(wx, wy - 1).is_none()
            || (map.cell(wx, wy - 1) == Some('#') && map.cell(wx, wy + 1).is_some_and(LiveMapData::is_walkable_tile))
        {
            Some(Button::Up)
        } else if wx == map.width - 1
            || map.cell(wx + 1, wy).is_none()
            || (map.cell(wx + 1, wy) == Some('#') && map.cell(wx - 1, wy).is_some_and(LiveMapData::is_walkable_tile))
        {
            Some(Button::Right)
        } else if wx == 0
            || map.cell(wx - 1, wy).is_none()
            || (map.cell(wx - 1, wy) == Some('#') && map.cell(wx + 1, wy).is_some_and(LiveMapData::is_walkable_tile))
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
        for (dx, dy) in [(0, 1), (0, -1), (-1, 0), (1, 0), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
            let (sx, sy) = (wx + dx, wy + dy);
            let has_nbr = want == 'S'
                || [(0, 1), (0, -1), (-1, 0), (1, 0)]
                    .into_iter()
                    .any(|(cx, cy)| map.cell(sx + cx, sy + cy).is_some_and(LiveMapData::is_walkable_tile));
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
        if map.cell(wx + dx, wy + dy).is_some_and(LiveMapData::is_walkable_tile) {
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
    let mid_x = cands.iter().map(|c| c.0).sum::<i32>() / (cands.len().max(1) as i32);
    let mid_y = cands.iter().map(|c| c.1).sum::<i32>() / (cands.len().max(1) as i32);
    let mut filtered: Vec<(i32, i32)> = cands
        .into_iter()
        .filter(|&(x, y)| {
            !blocked.contains(&(map.map_key.clone(), x, y))
                && !blocked_border.contains(&(map.map_key.clone(), x, y))
        })
        .collect();
    filtered.sort_by_key(|&(x, y)| {
        ((x - mid_x).abs() + (y - mid_y).abs()) * 4 + (x - map.player.0).abs() + (y - map.player.1).abs()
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

/// Online-discovered Hoenn world graph (starts empty; builds purely from `/mcp/get_map_data`).
pub struct DynamicWorldGraph {
    pub edges: HashMap<String, Vec<DynamicEdge>>,
    pub visit_counts: HashMap<String, u32>,
    pub visit_heat: HashMap<(String, i32, i32), f32>,
    pub epoch_visited: HashSet<String>,
    pub pending_object_maps: HashSet<String>,
    pub heal_hubs: HashSet<String>,
    pub non_heal_hubs: HashSet<String>,
    pub confirmed_heal_hubs: HashSet<String>,
    pub mart_hubs: HashSet<String>,
    pub arena_maps: HashSet<String>,
    pub key_aliases: HashMap<String, String>,
    pub service_maps: HashSet<String>,
    pub cleared_minor_rooms: HashSet<String>,
    pub wall_swept_maps: HashSet<String>,
    pub missing_npc_sweep_maps: HashSet<String>,
    pub completed_map_keys: HashSet<String>,
    pub entry_tile: HashMap<String, (i32, i32)>,
    pub interacted_keys: HashSet<String>,
    pub blocked_edges: HashSet<String>,
    pub blocked_border_tiles: HashSet<(String, i32, i32)>,
    pub virtual_obstacles: HashSet<(String, i32, i32)>,
    pub temp_dynamic_obstacles: HashMap<(String, i32, i32), u32>,
    pub blocked_obj_tiles: HashSet<(String, i32, i32)>,
    pub blocked_moves: HashSet<(String, i32, i32, i32, i32)>,
    pub current_map: String,
    pub prev_map: String,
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
    pub coord_triggers: HashMap<String, Vec<(i32, i32)>>,
    pub visited_components: HashSet<(String, u32)>,
    pub portal_dest_comp: HashMap<(String, u32, String), (String, u32)>,
    pub edge_comp_uses: HashMap<(String, u32, String), u32>,
    pub trigger_comp_uses: HashMap<(String, u32, i32, i32), u32>,
    pub last_comp: Option<(String, u32)>,
    pub last_portal_edge: Option<(String, u32, String)>,
    pub last_player_tile: Option<(String, i32, i32)>,
}

impl Default for DynamicWorldGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl DynamicWorldGraph {
    pub fn new() -> Self {
        Self {
            edges: HashMap::new(),
            visit_counts: HashMap::new(),
            visit_heat: HashMap::new(),
            epoch_visited: HashSet::new(),
            pending_object_maps: HashSet::new(),
            heal_hubs: HashSet::new(),
            non_heal_hubs: HashSet::new(),
            confirmed_heal_hubs: HashSet::new(),
            mart_hubs: HashSet::new(),
            arena_maps: HashSet::new(),
            key_aliases: HashMap::new(),
            service_maps: HashSet::new(),
            cleared_minor_rooms: HashSet::new(),
            wall_swept_maps: HashSet::new(),
            missing_npc_sweep_maps: HashSet::new(),
            completed_map_keys: HashSet::new(),
            entry_tile: HashMap::new(),
            interacted_keys: HashSet::new(),
            blocked_edges: HashSet::new(),
            blocked_border_tiles: HashSet::new(),
            virtual_obstacles: HashSet::new(),
            temp_dynamic_obstacles: HashMap::new(),
            blocked_obj_tiles: HashSet::new(),
            blocked_moves: HashSet::new(),
            current_map: String::new(),
            prev_map: String::new(),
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
            coord_triggers: HashMap::new(),
            visited_components: HashSet::new(),
            portal_dest_comp: HashMap::new(),
            edge_comp_uses: HashMap::new(),
            trigger_comp_uses: HashMap::new(),
            last_comp: None,
            last_portal_edge: None,
            last_player_tile: None,
        }
    }

    /// Record walkable sub-component transitions (switch-opened corridors, teleport pads, intra-map doors).
    /// Returns `(component_id, is_newly_visited_component)`.
    pub fn observe_component(&mut self, map: &LiveMapData) -> (u32, bool) {
        let comp_id = crate::sds_nav::compute_component_id(map);
        let comp = (map.map_key.clone(), comp_id);
        let is_new_comp = self.visited_components.insert(comp.clone());
        if let Some(last) = self.last_comp.clone() {
            if last != comp {
                if let Some(edge) = self.last_portal_edge.take() {
                    if edge.0 == last.0 && edge.1 == last.1 {
                        self.portal_dest_comp.insert(edge.clone(), comp.clone());
                        *self.edge_comp_uses.entry(edge).or_insert(0) += 1;
                    }
                }
            }
        }
        let tile = (map.map_key.clone(), map.player.0, map.player.1);
        if self.last_player_tile.as_ref() != Some(&tile) {
            if self
                .coord_triggers
                .get(&map.map_key)
                .is_some_and(|t| t.contains(&map.player))
            {
                *self
                    .trigger_comp_uses
                    .entry((map.map_key.clone(), comp_id, map.player.0, map.player.1))
                    .or_insert(0) += 1;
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
        let e = self.visit_heat.entry((map_key.to_string(), x, y)).or_insert(0.0);
        *e = (*e + 0.8).min(8.0);
    }

    pub fn has_valid_heal_hub(&self) -> bool {
        self.heal_hubs.iter().any(|k| !self.non_heal_hubs.contains(k))
    }

    pub fn mark_blocked_obj(&mut self, map_key: &str, x: i32, y: i32) {
        self.blocked_obj_tiles.insert((map_key.to_string(), x, y));
    }

    pub fn record_arena_whiteout(&mut self, arena_key: &str, party_lv: u32) -> u32 {
        let entry = self.arena_whiteouts.entry(arena_key.to_string()).or_insert((0, 0));
        entry.0 += 1;
        entry.1 = entry.1.max(party_lv);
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
        }
        unlocked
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
        self.temp_dynamic_obstacles.insert((map_key.to_string(), x, y), ttl.max(1));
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

    fn has_unvisited_neighbor(&self, map_key: &str) -> bool {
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
        if milestone_epoch > self.epoch {
            self.epoch = milestone_epoch;
            self.epoch_visited.clear();
            for sm in &self.service_maps {
                self.epoch_visited.insert(sm.clone());
            }
            self.pending_object_maps.clear();
            self.interacted_keys.clear();
            self.blocked_edges.clear();
            self.blocked_border_tiles.clear();
            self.virtual_obstacles.clear();
            self.temp_dynamic_obstacles.clear();
            self.blocked_obj_tiles.clear();
            self.blocked_moves.clear();
            self.active_goal = None;
            self.goal_timeouts.clear();
            self.goal_attempt_steps.clear();
            self.transitions_since_new_map = 0;
            self.sds.reset_on_epoch();
            self.visited_components.clear();
            self.portal_dest_comp.clear();
            self.edge_comp_uses.clear();
            self.trigger_comp_uses.clear();
            self.last_comp = None;
            self.last_portal_edge = None;
            self.last_player_tile = None;
        }
        self.epoch_visited.insert(map.map_key.clone());
        if map.has_service_counter() {
            self.service_maps.insert(map.map_key.clone());
        }
        if map.has_shop_counter() {
            self.mart_hubs.insert(map.map_key.clone());
        }
        if map.is_trainer_arena() {
            self.arena_maps.insert(map.map_key.clone());
        }
        if map.grid.iter().flatten().any(|&c| c == '~') {
            self.grass_maps.insert(map.map_key.clone());
        }
        let is_ground_service = map.is_ground_service_facility()
            || (self.heal_hubs.contains(&map.map_key) && !self.non_heal_hubs.contains(&map.map_key));
        if is_ground_service {
            self.heal_hubs.insert(map.map_key.clone());
            if let Some(stem) = map.map_key.strip_suffix("1F") {
                if !stem.is_empty() {
                    self.key_aliases.insert(stem.to_string(), map.map_key.clone());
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
        let is_open_passthrough = map.connections.is_empty()
            && (map.width * map.height) > 200
            && reachable_warps >= 2
            && !map.is_trainer_arena()
            && !map.has_service_counter();
        if !map.has_service_counter()
            && !is_open_passthrough
            && (map.connections.is_empty() || (reachable_borders <= 1 && reachable_warps == 0))
        {
            let has_pending = map.real_objects().iter().any(|o| {
                let key = Self::obj_key(&map.map_key, o);
                if self.interacted_keys.contains(&key)
                    || (o.trainer_type != "TRAINER_TYPE_NONE" && !o.trainer_type.is_empty())
                {
                    return false;
                }
                [(0, 1), (0, -1), (-1, 0), (1, 0)].into_iter().any(|(dx, dy)| {
                    let (ax, ay) = (o.x + dx, o.y + dy);
                    map.cell(ax, ay).is_some_and(LiveMapData::is_walkable_tile)
                        && astar_exact(map, (ax, ay), &self.virtual_obstacles, false).is_some()
                })
            });
            if has_pending {
                self.pending_object_maps.insert(map.map_key.clone());
            } else {
                self.pending_object_maps.remove(&map.map_key);
                let distinct_warp_dests: HashSet<String> = map
                    .warps
                    .iter()
                    .map(|w| LiveMapData::canonical_key(&w.dest_map))
                    .filter(|k| !k.is_empty() && k != &map.map_key)
                    .collect();
                if map.connections.is_empty()
                    && !map.has_service_counter()
                    && !map.is_trainer_arena()
                    && (map.width * map.height) <= 120
                    && distinct_warp_dests.len() <= 1
                    && map.real_objects().len() <= 4
                {
                    self.cleared_minor_rooms.insert(map.map_key.clone());
                }
            }
        } else {
            self.pending_object_maps.remove(&map.map_key);
        }
        if self.current_map != map.map_key {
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
                    self.used_warp_entries
                        .entry((map.map_key.clone(), prev_map))
                        .or_default()
                        .push((wx, wy));
                }
            }
            self.prev_map = self.current_map.clone();
            self.current_map = map.map_key.clone();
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
                self.temp_dynamic_obstacles.clear();
                self.blocked_obj_tiles.clear();
                self.blocked_moves.clear();
                self.cleared_minor_rooms.clear();
                self.transitions_since_new_map = 0;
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
                let comp_scope = format!("{}#c{}", map.map_key, crate::sds_nav::compute_component_id(map));
                let is_arena_pair = self.arena_maps.contains(&m0) || self.arena_maps.contains(&m1);
                if is_arena_pair {
                    if let Some((ref pm, pcid, ref peid)) = self.last_portal_edge {
                        self.sds.record_oscillation_reject(&format!("{pm}#c{pcid}"), peid);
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
                self.sds.observe_outcome(false, &m0, &m1);
                self.blocked_edges.clear();
                self.blocked_border_tiles.clear();
                self.virtual_obstacles.clear();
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
        for (i, w) in map.warps.iter().enumerate() {
            let dest_key = LiveMapData::canonical_key(&w.dest_map);
            if dest_key.is_empty() || (dest_key == map.map_key && is_ground_service) {
                continue;
            }
            if is_ground_service
                && w.y < map.height - 2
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
            if find_border_to(map, &c.direction, &empty_blk).is_none() {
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
            let entry = self.edges.entry(map.map_key.clone()).or_default();
            for e in list {
                if !entry.iter().any(|existing| existing.edge_id == e.edge_id) {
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

    pub fn mark_edge_blocked(&mut self, edge_id: String) {
        self.blocked_edges.insert(edge_id);
    }

    pub fn record_edge_alias(&mut self, from_map: &str, edge_id: &str, actual_dest: &str) {
        let alias_info: Option<(String, Option<(i32, i32)>)> = self.edges.get(from_map).and_then(|es| {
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
            if *vc >= 2
                && !self.arena_maps.contains(&nom)
                && !self.service_maps.contains(&nom)
            {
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
                            DynamicEdgeKind::Warp { x, y } => Some(((x - lx).abs() + (y - ly).abs(), (x, y))),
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

    pub fn mark_blocked_move(&mut self, map_key: &str, fx: i32, fy: i32, tx: i32, ty: i32) {
        self.blocked_moves.insert((map_key.to_string(), fx, fy, tx, ty));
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
                    q.push_back(e.dest_key.clone());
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
                        q.push_back(e.dest_key.clone());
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
                    if seen.insert(e.dest_key.clone()) {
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
                    let is_known_heal = self.heal_hubs.contains(&e.dest_key) && !self.non_heal_hubs.contains(&e.dest_key);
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
                let (tile, btn) = find_border_to_filtered(map, dir, &eff_blk, &self.blocked_border_tiles)?;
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
                    ExploreGoal::Interact { target, key, .. } => {
                        !self.interacted_keys.contains(key)
                            && !self.virtual_obstacles.contains(&(map.map_key.clone(), target.0, target.1))
                            && astar_exact_field(map, *target, &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
                    }
                    ExploreGoal::TraverseEdge { edge_id, tile, .. } => {
                        !self.blocked_edges.contains(edge_id)
                            && astar_exact_field(map, *tile, &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
                    }
                    ExploreGoal::WalkTile { target } => {
                        map.player != *target
                            && astar_exact_field(map, *target, &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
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
                        ExploreGoal::Interact { key, .. } if !key.starts_with("heal:") && !key.starts_with("shop:") => {
                            let c = self.goal_attempt_steps.entry(key.clone()).or_insert(0);
                            *c += 1;
                            if *c >= 140 {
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
                            if (map.player.0 - target.0).abs() + (map.player.1 - target.1).abs() <= 2 || *cnt >= 2 {
                                self.interacted_keys.insert(key.clone());
                            }
                        }
                        ExploreGoal::TraverseEdge { edge_id, tile, .. } => {
                            let cnt = self.goal_timeouts.entry(edge_id.clone()).or_insert(0);
                            *cnt = cnt.saturating_add(1);
                            let has_virtual_blockers =
                                self.virtual_obstacles.iter().any(|(m, _, _)| m == &map.map_key);
                            if (map.width * map.height) <= 200
                                || (map.player.0 - tile.0).abs() + (map.player.1 - tile.1).abs() <= 4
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
        if self.edges.len() >= 3
            && self.bfs_first_hop_to_pred(&map.map_key, |k| {
                !self.epoch_visited.contains(k)
                    && !self.cleared_minor_rooms.contains(k)
            }).is_none()
            && self.bfs_first_hop_to_pred(&map.map_key, |k| self.pending_object_maps.contains(k)).is_none()
            && self.bfs_first_hop_to_pred(&map.map_key, |k| self.visit_counts.get(k).copied().unwrap_or(0) == 0).is_none()
        {
            self.epoch_visited.clear();
            self.epoch_visited.insert(map.map_key.clone());
            for sm in &self.service_maps {
                self.epoch_visited.insert(sm.clone());
            }
            self.wall_swept_maps.clear();
            self.missing_npc_sweep_maps.clear();
            self.interacted_keys.clear();
            self.blocked_edges.clear();
            self.blocked_border_tiles.clear();
            self.virtual_obstacles.clear();
            self.temp_dynamic_obstacles.clear();
            self.blocked_obj_tiles.clear();
            self.blocked_moves.clear();
            self.goal_timeouts.clear();
            self.goal_attempt_steps.clear();
            self.transitions_since_new_map = 0;
            self.sds.reset_on_epoch();
        }
        if allow_wall_sweep
            && map.connections.is_empty()
            && !map.has_service_counter()
            && !map.is_trainer_arena()
            && (map.width * map.height) <= 120
            && !self.wall_swept_maps.contains(&map.map_key)
        {
            let any_wall_left = (1..map.height).any(|y| {
                (0..map.width).any(|x| {
                    let is_warp_tile = matches!(map.cell(x, y), Some('D' | 'S'))
                        || map.warps.iter().any(|w| (w.x, w.y) == (x, y));
                    let is_north_wall = map.cell(x, y - 1) == Some('#')
                        || self.virtual_obstacles.contains(&(map.map_key.clone(), x, y - 1));
                    !is_warp_tile
                        && is_north_wall
                        && map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                        && !self.virtual_obstacles.contains(&(map.map_key.clone(), x, y))
                        && !self.interacted_keys.contains(&format!("wall:{}:{x},{y}", map.map_key))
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
        if chosen.is_none() && !self.cleared_minor_rooms.is_empty() {
            self.cleared_minor_rooms.clear();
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
                ExploreGoal::Interact { key, .. } if !key.starts_with("heal:") && !key.starts_with("shop:") => {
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
        res
    }






    /// All discovered map keys (visited maps + unblocked outgoing edge destinations).
    pub fn discovered_map_keys(&self) -> HashSet<String> {
        let mut out: HashSet<String> = self.edges.keys().cloned().collect();
        for es in self.edges.values() {
            for e in es {
                if !self.blocked_edges.contains(&e.edge_id) && !e.dest_key.is_empty() {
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
                    if self.blocked_edges.contains(&e.edge_id) || e.dest_key.is_empty() {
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
            if is_map_loop && k == &self.prev_map {
                continue;
            }
            if self.cleared_minor_rooms.contains(k)
                || self.service_maps.contains(k)
                || self.completed_map_keys.contains(k)
            {
                continue;
            }
            let vc = self.visit_counts.get(k).copied().unwrap_or(0);
            let deg = self.edges.get(k).map_or(0, |e| e.len());
            let tier = if self.arena_retreat_maps.contains(k)
                && !self.completed_map_keys.contains(k)
                && !self.arena_needs_grind(k, party_lv)
            {
                0
            } else if (vc == 0 && !self.arena_needs_grind(k, party_lv))
                || self.has_unvisited_neighbor(k)
                || self.pending_object_maps.contains(k)
            {
                1
            } else if deg >= 4
                || (*d <= 3
                    && !self.cleared_minor_rooms.contains(k)
                    && !self.service_maps.contains(k)
                    && deg >= 2)
            {
                2
            } else {
                3
            };
            cands.push((tier, *d, k.clone()));
        }
        cands.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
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

/// Domain-neutral local-sensor + ego-memory prompt for the distilled indoor policy. Built purely from
/// the live RAM 7x7 metatile window + trajectory memory (identical string to `fly_clear_collector.py`).
pub fn build_indoor_policy_prompt(
    state: &Value,
    map_key: &str,
    pos: (i32, i32),
    prev: char,
    vc: u8,
    h3: &str,
) -> String {
    let vcc = vc.min(3);
    let mut out = format!("map={map_key} pos={},{} prev={prev} vc={vcc} h3={h3}", pos.0, pos.1);
    let rows = state
        .get("map")
        .and_then(|m| m.get("metatile_info"))
        .and_then(|v| v.as_array());
    for dy in -7i32..=7 {
        for dx in -7i32..=7 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let tag = if dx.abs().max(dy.abs()) <= 3 { 't' } else { 'o' };
            let cell = rows
                .and_then(|r| r.get((7 + dy) as usize))
                .and_then(|row| row.as_array())
                .and_then(|row| row.get((7 + dx) as usize));
            let (ch, beh) = match cell.and_then(LiveMapData::live_cell) {
                Some((blocked, surfable, behavior)) => {
                    let c = if surfable {
                        'w'
                    } else if blocked {
                        'x'
                    } else {
                        'f'
                    };
                    (c, behavior)
                }
                None => ('x', "NORMAL".to_string()),
            };
            out.push_str(&format!(" {tag}{dx}_{dy}={ch}"));
            if beh != "NORMAL" && !beh.is_empty() {
                out.push_str(&format!(" b{dx}_{dy}={}", beh.to_ascii_lowercase()));
            }
        }
    }
    out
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
        let m = mk_map(&[
            "######",
            "#....#",
            "#..DD#",
            "#..DD#",
        ]);
        assert_eq!(resolve_warp_tile(&m, 3, 3), ((3, 3), Some(Button::Down)));
        assert_eq!(resolve_warp_tile(&m, 4, 3), ((4, 3), Some(Button::Down)));
    }

    #[test]
    fn resolve_warp_tile_north_s_pad_pushes_down() {
        // Mirrors Route104 (10,31)/(11,31) where 'S' is directly north at y=0
        let m = mk_map(&[
            "#SS#",
            "#DD#",
            "####",
        ]);
        assert_eq!(resolve_warp_tile(&m, 1, 1), ((1, 0), Some(Button::Down)));
        assert_eq!(resolve_warp_tile(&m, 2, 1), ((2, 0), Some(Button::Down)));
    }

    #[test]
    fn resolve_warp_tile_south_s_pad_pushes_up() {
        // Mirrors PetalburgWoods north exit (14,4)/(15,4)
        let m = mk_map(&[
            "#DD#",
            "#SS#",
            "#..#",
        ]);
        assert_eq!(resolve_warp_tile(&m, 1, 0), ((1, 1), Some(Button::Up)));
        assert_eq!(resolve_warp_tile(&m, 2, 0), ((2, 1), Some(Button::Up)));
    }

    #[test]
    fn rank_cognitive_candidates_prefers_frontier_over_distant_alphabetical() {
        let mut g = DynamicWorldGraph::new();
        let edge = |dest: &str| DynamicEdge {
            edge_id: format!("e->{dest}"),
            kind: DynamicEdgeKind::Border { dir: "north".into() },
            dest_key: dest.to_string(),
        };
        // Unreachable one-way intro map
        g.edges.insert("INTRO_ONEWAY".into(), vec![edge("AAA_START_HOUSE")]);
        // Distant alphabetical house 3 hops away
        g.edges.insert("AAA_START_HOUSE".into(), vec![edge("TOWN_A")]);
        g.edges.insert("TOWN_A".into(), vec![edge("ROUTE_X"), edge("AAA_START_HOUSE")]);
        // Current map ROUTE_X <-> PREV_TUNNEL (looping), with TOWN_A having an unvisited neighbor
        g.edges.insert("ROUTE_X".into(), vec![edge("PREV_TUNNEL"), edge("TOWN_A")]);
        g.edges.insert("PREV_TUNNEL".into(), vec![edge("ROUTE_X")]);
        g.edges.insert("TOWN_A".into(), vec![edge("ROUTE_X"), edge("AAA_START_HOUSE"), edge("UNVISITED_GYM")]);
        g.visit_counts.insert("ROUTE_X".into(), 2);
        g.visit_counts.insert("TOWN_A".into(), 1);
        g.visit_counts.insert("AAA_START_HOUSE".into(), 2);
        g.prev_map = "PREV_TUNNEL".into();

        let ranked = g.rank_cognitive_candidates("ROUTE_X", true, 20, 4);
        assert!(!ranked.contains(&"INTRO_ONEWAY".to_string()));
        assert!(!ranked.contains(&"PREV_TUNNEL".to_string()));
        assert_eq!(ranked.first().map(|s| s.as_str()), Some("TOWN_A"));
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
    fn discovered_map_keys_and_rank_include_unvisited_warp_destinations_in_tier1() {
        let mut g = DynamicWorldGraph::new();
        let edge = |id: &str, dest: &str| DynamicEdge {
            edge_id: id.to_string(),
            kind: DynamicEdgeKind::Warp { x: 2, y: 2 },
            dest_key: dest.to_string(),
        };
        g.edges.insert(
            "RUSTBOROCITY".into(),
            vec![
                edge("e1", "VISITEDHOUSE"),
                edge("e2", "DEVONCORP1F"),
            ],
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
    fn from_visual_map_prefers_reachable_s_mat_over_north_wall_d() {
        let vm = "\
# # # # # # # # # # # #
# # . # . . . . D # # #
# # . . . . . . . . . #
# # . . . . . . . . . #
# # . . . . . . . . . #
# # . . . . . . . . . #
# # . . . . . . . . . #
# # . . . . . P S S . #
# # # # # # # # # # # #";
        let st = serde_json::json!({
            "player": { "location": "Map_11_01" },
            "map": { "visual_map": vm }
        });
        let m = LiveMapData::from_visual_map(&st).expect("parsed visual map");
        assert_eq!(m.warps.len(), 2);
        assert!(m.warps.iter().all(|w| w.y == 7 && (w.x == 8 || w.x == 9)), "got warps: {:?}", m.warps);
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
            g.blocked_edges.contains("RUSTURFTUNNEL->warp:1:VERDANTURFTOWN@29,16"),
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
            "##.##",
            "#...#",
            "#...#",
            "#####",
            "#...#",
            "#...#",
            "##.##",
        ];
        let grid: Vec<Vec<char>> = rows.iter().map(|r| r.chars().collect()).collect();
        let north = LiveMapData {
            location: "ROUTE 104".into(),
            map_key: "ROUTE104".into(),
            player: (2, 1),
            grid: grid.clone(),
            width: 5,
            height: 7,
            warps: vec![WarpInfo { x: 2, y: 2, dest_map: "PETALBURG_WOODS".into() }],
            objects: vec![],
            connections: vec![
                ConnInfo { direction: "up".into(), map: "RUSTBORO_CITY".into() },
                ConnInfo { direction: "down".into(), map: "PETALBURG_CITY".into() },
            ],
            has_puzzle_tiles: false,
        };
        let south = LiveMapData {
            player: (2, 5),
            warps: vec![WarpInfo { x: 2, y: 4, dest_map: "PETALBURG_WOODS".into() }],
            ..north.clone()
        };
        g.observe_map(&north, 29);
        g.observe_map(&south, 29);
        let es = g.edges.get("ROUTE104").expect("ROUTE104 edges");
        assert!(es.iter().any(|e| e.dest_key == "RUSTBOROCITY"), "must keep north RUSTBOROCITY edge: {es:?}");
        assert!(es.iter().any(|e| e.dest_key == "PETALBURGCITY"), "must add south PETALBURGCITY edge: {es:?}");
        assert!(es.iter().any(|e| e.dest_key == "PETALBURGWOODS"), "must have warp to PETALBURGWOODS: {es:?}");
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
        assert!(!g.pending_object_maps.contains("HOUSE2F"), "oscillating dead-end HOUSE2F must drop pending flag");
        assert!(g.pending_object_maps.contains("GYM"), "unfinished arena GYM must keep pending flag");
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
            kind: DynamicEdgeKind::Border { dir: "right".into() },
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
        assert!(ranked.contains(&"ROUTE116".to_string()), "distant unvisited border ROUTE116 must be reserved in top 8: {ranked:?}");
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

    fn meta15() -> Vec<Vec<Value>> {
        (0..15)
            .map(|_| {
                (0..15)
                    .map(|_| serde_json::json!({"collision":0,"passable":true,"surfable":false,"behavior":"NORMAL"}))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn apply_live_ram_overlay_updates_water_barriers_and_dynamic_stairs() {
        let mut m = mk(&["#######", "#.....#", "#.....#", "#.....#", "#.....#", "#######"], (3, 3));
        m.grid[3][4] = '.'; // will become water
        m.grid[3][2] = '.'; // will become barrier
        m.grid[2][3] = '#'; // will open
        m.grid[4][3] = '\u{2193}'; // dynamic stairs, opens (non JUMP)
        m.grid[1][3] = '\u{2193}'; // true ledge (JUMP) stays
        let mut meta = meta15();
        meta[7][8] = serde_json::json!({"collision":0,"passable":true,"surfable":true,"behavior":"POND_WATER"});
        meta[7][6] = serde_json::json!({"collision":1,"passable":false,"surfable":false,"behavior":"NORMAL"});
        meta[6][7] = serde_json::json!({"collision":0,"passable":true,"surfable":false,"behavior":"NORMAL"});
        meta[8][7] = serde_json::json!({"collision":0,"passable":true,"surfable":false,"behavior":"NORMAL"});
        meta[5][7] = serde_json::json!({"collision":0,"passable":true,"surfable":false,"behavior":"JUMP_SOUTH"});
        let st = serde_json::json!({"map": {"metatile_info": meta}});
        m.apply_live_ram_overlay(&st);
        assert_eq!(m.cell(4, 3), Some('W'));
        assert_eq!(m.cell(2, 3), Some('#'));
        assert_eq!(m.cell(3, 2), Some('.'));
        assert_eq!(m.cell(3, 4), Some('.'));
        assert_eq!(m.cell(3, 1), Some('\u{2193}'));
        assert!(!m.has_puzzle_tiles);
        meta[6][6] = serde_json::json!({"collision":0,"passable":true,"surfable":false,"behavior":"THIN_ICE"});
        let st2 = serde_json::json!({"map": {"metatile_info": meta}});
        m.apply_live_ram_overlay(&st2);
        assert!(m.has_puzzle_tiles);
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
        m.warps = vec![WarpInfo { x: 3, y: 2, dest_map: "TEST".into() }];
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        let es = g.edges.get("TEST").expect("edges");
        assert!(es.iter().any(|e| e.dest_key == "TEST"), "intra-map warp must be retained: {es:?}");
    }

    #[test]
    fn observe_map_service_facility_keeps_north_door_hides_mid_room_warp() {
        let mut m = mk(
            &[
                "#######", "#.....#", "#.###.#", "#.....#", "#.....#", "#.....#", "#.....#", "###D###",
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
            WarpInfo { x: 3, y: 7, dest_map: "OUTSIDE".into() },
            WarpInfo { x: 3, y: 1, dest_map: "NORTHHALL".into() },
            WarpInfo { x: 1, y: 1, dest_map: "STAIRS2F".into() },
            WarpInfo { x: 3, y: 3, dest_map: "MIDROOM".into() },
        ];
        assert!(m.is_ground_service_facility());
        let mut g = DynamicWorldGraph::new();
        g.observe_map(&m, 1);
        let es = g.edges.get("TEST").expect("edges");
        assert!(es.iter().any(|e| e.dest_key == "OUTSIDE"), "{es:?}");
        assert!(es.iter().any(|e| e.dest_key == "NORTHHALL"), "centered y==1 north door preserved: {es:?}");
        assert!(!es.iter().any(|e| e.dest_key == "STAIRS2F"), "side-wall 2F stairs hidden: {es:?}");
        assert!(!es.iter().any(|e| e.dest_key == "MIDROOM"), "mid-room warp hidden: {es:?}");
    }

    #[test]
    fn observe_component_tracks_portal_dest_and_coord_triggers() {
        let mut g = DynamicWorldGraph::new();
        g.coord_triggers.insert("TEST".into(), vec![(3, 1)]);
        let a = mk(&["#####", "#.#.#", "#####"], (1, 1));
        let b = LiveMapData { player: (3, 1), ..a.clone() };
        let (ca, new_a) = g.observe_component(&a);
        assert!(new_a);
        g.note_portal_attempt("TEST", ca, "e1");
        let (cb, new_b) = g.observe_component(&b);
        assert!(new_b);
        assert_ne!(ca, cb);
        assert_eq!(g.portal_dest_comp.get(&("TEST".to_string(), ca, "e1".to_string())), Some(&("TEST".to_string(), cb)));
        assert_eq!(g.edge_comp_uses.get(&("TEST".to_string(), ca, "e1".to_string())), Some(&1));
        assert_eq!(g.trigger_comp_uses.get(&("TEST".to_string(), cb, 3, 1)), Some(&1));
    }

    #[test]
    fn build_indoor_policy_prompt_encodes_inner_and_outer_live_ram() {
        let mut meta = meta15();
        meta[7][8] = serde_json::json!({"collision":1,"passable":false,"surfable":false,"behavior":"NORMAL"});
        meta[7][11] = serde_json::json!({"collision":0,"passable":true,"surfable":true,"behavior":"NORMAL"});
        meta[6][7] = serde_json::json!({"collision":0,"passable":true,"surfable":false,"behavior":"THIN_ICE"});
        let st = serde_json::json!({"map": {"metatile_info": meta}});
        let p = build_indoor_policy_prompt(&st, "K", (3, 4), 'u', 1, "llu");
        assert!(p.starts_with("map=K pos=3,4 prev=u vc=1 h3=llu"), "{p}");
        assert!(p.contains(" t1_0=x"), "{p}");
        assert!(p.contains(" o4_0=w"), "{p}");
        assert!(p.contains(" t0_-1=f b0_-1=thin_ice"), "{p}");
        assert!(!p.contains(" t0_0="), "{p}");
    }

    #[test]
    fn astar_path_field_avoids_unlisted_door_tiles_from_shifted_border_warps() {
        // Warps array is shifted to border row 3, leaving unlisted 'D' at (2,2) between (1,2) and (3,2).
        let mut m = mk(&["#####", "#...#", "#.D.#", "#####"], (1, 2));
        m.warps = vec![WarpInfo { x: 2, y: 3, dest_map: "OUT".into() }];
        let path = astar_path_field(&m, (3, 2), &HashSet::new(), false, None, None);
        assert_eq!(path, vec![Button::Up, Button::Right, Button::Right, Button::Down]);
    }

    #[test]
    fn apply_live_ram_overlay_preserves_indoor_outer_border_walls() {
        // Extended border-warp framing row (y=4) on an indoor map must stay '#' even if out-of-bounds RAM says passable,
        // while interior '#' tiles still open normally.
        let mut m = mk(
            &[
                "#######",
                "#..#..#",
                "#.....#",
                "#..D..#",
                "###D###",
            ],
            (2, 3),
        );
        let meta = meta15(); // all passable NORMAL
        let st = serde_json::json!({"map": {"metatile_info": meta}});
        m.apply_live_ram_overlay(&st);
        assert_eq!(m.cell(0, 4), Some('#'));
        assert_eq!(m.cell(2, 4), Some('#'));
        assert_eq!(m.cell(4, 4), Some('#'));
        assert_eq!(m.cell(3, 1), Some('.'));
    }

    #[test]
    fn astar_path_field_allows_doorway_mat_adjacent_to_border_door_goal() {
        // When routing to shifted border door (2,3), the adjacent doorway mat (2,2) must not be penalized.
        let mut m = mk(
            &[
                "#####",
                "#...#",
                "#.D.#",
                "##D##",
            ],
            (1, 2),
        );
        m.warps = vec![WarpInfo { x: 2, y: 3, dest_map: "OUT".into() }];
        let path = astar_path_field(&m, (2, 3), &HashSet::new(), false, None, None);
        assert_eq!(path, vec![Button::Right, Button::Down]);
    }

    #[test]
    fn resolve_warp_tile_snaps_boxed_door_to_adjacent_door_mat() {
        // Mirrors DewfordTown_Gym exit warps (4,28)/(7,28) boxed in by '#' next to doorway mats (5,27)/(6,27)
        let m = mk(
            &[
                "#####..#####",
                "#####DD#####",
                "####D##D####",
            ],
            (5, 0),
        );
        assert_eq!(resolve_warp_tile(&m, 4, 2), ((5, 1), Some(Button::Down)));
        assert_eq!(resolve_warp_tile(&m, 9, 2), ((9, 2), None));
    }
}
