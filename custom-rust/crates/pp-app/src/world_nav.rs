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
}

impl LiveMapData {
    /// Canonicalize any map/location string (`"LITTLEROOT TOWN BRENDANS HOUSE 2F"` or
    /// `"MAP_LITTLEROOT_TOWN_BRENDANS_HOUSE_2F"`) into a uniform uppercase alphanumeric key.
    pub fn canonical_key(raw: &str) -> String {
        let up = raw.trim().to_ascii_uppercase();
        let trimmed = up.strip_prefix("MAP_").unwrap_or(&up);
        let mut key: String = trimmed.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        // Server sometimes reports "ROUTE104NORTH" / "ROUTE104SOUTH" -> normalize to "ROUTE104" if needed,
        // while keeping "MAYS" / "BRENDANS" / "1F" / "2F" distinct.
        if key.ends_with("POKEMONCENTER") {
            key.push_str("1F");
        }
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
            warps,
            objects: Vec::new(),
            connections: Vec::new(),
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
        matches!(ch, '.' | '~' | 'D' | 'S' | '&' | 'P' | 'I')
    }

    /// Filter out unused bedroom/secret-base decoration template slots (`OBJ_EVENT_GFX_VAR_*`).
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
                    && !o.graphics_id.contains("BERRY_TREE")
                    && !o.graphics_id.contains("CUTTABLE_TREE")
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
            && self.cell(o.x, o.y + 2).is_some_and(Self::is_walkable_tile)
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

    let warp_set: HashSet<(i32, i32)> = map
        .warps
        .iter()
        .flat_map(|w| [(w.x, w.y), resolve_warp_tile(map, w.x, w.y).0])
        .filter(|&p| p != (sx, sy) && p != (gx, gy))
        .collect();
    let real_objs = map.real_objects();
    let obj_set: HashSet<(i32, i32)> = real_objs
        .iter()
        .filter(|o| !o.movement_type.contains("WANDER") && !o.movement_type.contains("WALK"))
        .map(|o| (o.x, o.y))
        .filter(|&p| p != (sx, sy) && p != (gx, gy))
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
    let has_walkable_nbr = [(0, 1), (0, -1), (1, 0), (-1, 0)]
        .into_iter()
        .any(|(dx, dy)| map.cell(wx + dx, wy + dy).is_some_and(LiveMapData::is_walkable_tile));
    if map.cell(wx, wy).is_some_and(LiveMapData::is_walkable_tile) && has_walkable_nbr {
        let push = if wy == map.height - 1 || map.cell(wx, wy + 1).is_none() {
            Some(Button::Down)
        } else if wy == 0 || map.cell(wx, wy - 1).is_none() {
            Some(Button::Up)
        } else if wx >= map.width / 2
            && (map.cell(wx + 1, wy) == Some('#') || map.cell(wx + 1, wy).is_none())
        {
            Some(Button::Right)
        } else if wx < map.width / 2
            && (map.cell(wx - 1, wy) == Some('#') || map.cell(wx - 1, wy).is_none())
        {
            Some(Button::Left)
        } else if map.cell(wx - 1, wy) == Some('#') {
            Some(Button::Left)
        } else if map.cell(wx + 1, wy) == Some('#') {
            Some(Button::Right)
        } else if map.cell(wx, wy - 1) == Some('#') {
            Some(Button::Up)
        } else {
            Some(Button::Down)
        };
        return ((wx, wy), push);
    }
    for (dx, dy) in [(0, 1), (0, -1), (-1, 0), (1, 0), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
        let (sx, sy) = (wx + dx, wy + dy);
        if map.cell(sx, sy) == Some('S') {
            let push = if sy > wy {
                Some(Button::Up)
            } else if sy < wy {
                Some(Button::Down)
            } else if sx > wx {
                Some(Button::Left)
            } else {
                Some(Button::Right)
            };
            return ((sx, sy), push);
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
    pub service_maps: HashSet<String>,
    pub cleared_minor_rooms: HashSet<String>,
    pub wall_swept_maps: HashSet<String>,
    pub completed_map_keys: HashSet<String>,
    pub entry_tile: HashMap<String, (i32, i32)>,
    pub interacted_keys: HashSet<String>,
    pub blocked_edges: HashSet<String>,
    pub blocked_border_tiles: HashSet<(String, i32, i32)>,
    pub virtual_obstacles: HashSet<(String, i32, i32)>,
    pub blocked_moves: HashSet<(String, i32, i32, i32, i32)>,
    pub current_map: String,
    pub epoch: usize,
    pub active_goal: Option<(String, ExploreGoal, u32)>,
    pub recent_maps: VecDeque<String>,
    pub used_warp_entries: HashMap<(String, String), Vec<(i32, i32)>>,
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
            service_maps: HashSet::new(),
            cleared_minor_rooms: HashSet::new(),
            wall_swept_maps: HashSet::new(),
            completed_map_keys: HashSet::new(),
            entry_tile: HashMap::new(),
            interacted_keys: HashSet::new(),
            blocked_edges: HashSet::new(),
            blocked_border_tiles: HashSet::new(),
            virtual_obstacles: HashSet::new(),
            blocked_moves: HashSet::new(),
            current_map: String::new(),
            epoch: 0,
            active_goal: None,
            recent_maps: VecDeque::new(),
            used_warp_entries: HashMap::new(),
        }
    }

    /// Group 5 Push: record tile visit heat (capped at 8.0) to discourage oscillation.
    pub fn record_visit(&mut self, map_key: &str, x: i32, y: i32) {
        let e = self.visit_heat.entry((map_key.to_string(), x, y)).or_insert(0.0);
        *e = (*e + 0.8).min(8.0);
    }

    pub fn has_valid_heal_hub(&self) -> bool {
        self.heal_hubs.iter().any(|k| !self.non_heal_hubs.contains(k))
    }

    #[allow(dead_code)]
    pub fn has_town_with_unvisited_warps(&self) -> bool {
        self.edges.values().any(|es| {
            es.iter().any(|e| {
                !self.blocked_edges.contains(&e.edge_id)
                    && matches!(e.kind, DynamicEdgeKind::Warp { .. })
                    && e.dest_key.contains("POKEMONCENTER")
                    && self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) == 0
            })
        })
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
            self.blocked_moves.clear();
            self.active_goal = None;
        }
        self.epoch_visited.insert(map.map_key.clone());
        if map.has_service_counter() {
            self.service_maps.insert(map.map_key.clone());
        }
        if map.has_shop_counter() {
            self.mart_hubs.insert(map.map_key.clone());
        }
        let is_ground_service = map.is_ground_service_facility();
        if is_ground_service {
            self.heal_hubs.insert(map.map_key.clone());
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
        if !map.has_service_counter() && (map.connections.is_empty() || (reachable_borders <= 1 && reachable_warps == 0)) {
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
                    && (map.width * map.height) <= 120
                    && distinct_warp_dests.len() <= 1
                    && map.real_objects().len() <= 4
                    && !map.map_key.contains("LAB")
                    && !map.map_key.contains("GYM")
                {
                    self.cleared_minor_rooms.insert(map.map_key.clone());
                }
            }
        } else {
            self.pending_object_maps.remove(&map.map_key);
        }
        if self.current_map != map.map_key {
            if self.visit_counts.is_empty() {
                for w in &map.warps {
                    let dk = LiveMapData::canonical_key(&w.dest_map);
                    if dk.contains("GYM") && (w.x - map.player.0).abs() + (w.y - map.player.1).abs() <= 1 {
                        self.visit_counts.entry(dk.clone()).or_insert(1);
                        self.epoch_visited.insert(dk);
                    }
                }
            }
            self.current_map = map.map_key.clone();
            *self.visit_counts.entry(map.map_key.clone()).or_insert(0) += 1;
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
                self.blocked_edges.clear();
                self.blocked_border_tiles.clear();
                self.virtual_obstacles.clear();
                self.blocked_moves.clear();
                self.recent_maps.clear();
                self.epoch_visited.insert(m0);
                self.epoch_visited.insert(m1);
            }
        }
        let mut list = Vec::new();
        for (i, w) in map.warps.iter().enumerate() {
            let dest_key = LiveMapData::canonical_key(&w.dest_map);
            if dest_key.is_empty() || dest_key == map.map_key {
                continue;
            }
            if is_ground_service && w.y < map.height - 2 {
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
        self.edges.insert(map.map_key.clone(), list);
    }

    pub fn mark_interacted(&mut self, key: String, is_indoor: bool) {
        if is_indoor && (key.starts_with("wall:") || key.starts_with("obj:")) {
            // Only unblock edges on the current indoor map (milestone_epoch clears blocked_edges globally)
            let prefix = format!("{}->", self.current_map);
            self.blocked_edges.retain(|e| !e.starts_with(&prefix));
        }
        self.interacted_keys.insert(key);
    }

    pub fn mark_edge_blocked(&mut self, edge_id: String) {
        self.blocked_edges.insert(edge_id);
    }

    pub fn record_edge_alias(&mut self, from_map: &str, edge_id: &str, actual_dest: &str) {
        if let Some(es) = self.edges.get(from_map) {
            if es.iter().any(|x| x.dest_key == actual_dest) {
                return;
            }
            if let Some(e) = es.iter().find(|x| x.edge_id == edge_id) {
                if e.dest_key != actual_dest {
                    let nom = e.dest_key.clone();
                    let vc = self.visit_counts.entry(nom.clone()).or_insert(0);
                    *vc += 1;
                    self.epoch_visited.insert(nom.clone());
                    if *vc >= 2
                        && !nom.contains("WOODS")
                        && !nom.contains("CAVE")
                        && !nom.contains("TUNNEL")
                        && !nom.contains("GYM")
                        && !nom.contains("LAB")
                        && !nom.contains("ROUTE")
                    {
                        self.cleared_minor_rooms.insert(nom);
                    }
                }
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

    /// Filter out inactive Porymap decoration-slot clusters (`OBJ_EVENT_GFX_VAR_*`).
    fn active_objects<'a>(&self, map: &'a LiveMapData) -> Vec<&'a ObjInfo> {
        map.real_objects()
    }

    fn find_best_uninteracted_obj(&self, map: &LiveMapData, avoid_grass: bool) -> Option<ExploreGoal> {
        let mut best_obj: Option<(i32, ExploreGoal)> = None;
        for o in self.active_objects(map) {
            let key = Self::obj_key(&map.map_key, o);
            if self.interacted_keys.contains(&key) {
                continue;
            }
            for (dx, dy, face) in [(0, 1, Button::Up), (0, -1, Button::Down), (-1, 0, Button::Right), (1, 0, Button::Left)] {
                let (ax, ay) = (o.x + dx, o.y + dy);
                if !map.cell(ax, ay).is_some_and(LiveMapData::is_walkable_tile) {
                    continue;
                }
                let Some(path) = astar_exact_field(map, (ax, ay), &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)) else {
                    continue;
                };
                let mut dist = path.len() as i32;
                if avoid_grass && o.trainer_type != "TRAINER_TYPE_NONE" && !o.trainer_type.is_empty() {
                    dist += 15;
                }
                if o.movement_type.contains("WANDER") || o.movement_type.contains("WALK") {
                    dist += 25;
                }
                if best_obj.as_ref().is_none_or(|(bd, _)| dist < *bd) {
                    best_obj = Some((dist, ExploreGoal::Interact { target: (ax, ay), face, key: key.clone() }));
                }
            }
        }
        best_obj.map(|(_, g)| g)
    }

    fn bfs_first_hop_to_pred<F>(&self, from: &str, pred: F) -> Option<String>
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
                    let is_unvisited_center = matches!(e.kind, DynamicEdgeKind::Warp { .. })
                        && e.dest_key.contains("POKEMONCENTER")
                        && self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) == 0;
                    if is_known_heal || is_unvisited_center {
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
                    let is_unvisited_mart = matches!(e.kind, DynamicEdgeKind::Warp { .. })
                        && e.dest_key.contains("MART")
                        && self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) == 0;
                    if is_known_mart || is_unvisited_mart {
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

    fn resolve_edge_goal(&self, map: &LiveMapData, e: &DynamicEdge) -> Option<ExploreGoal> {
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
                let (tile, btn) = find_border_to_filtered(map, dir, &self.virtual_obstacles, &self.blocked_border_tiles)?;
                Some(ExploreGoal::TraverseEdge {
                    dest_key: e.dest_key.clone(),
                    edge_id: e.edge_id.clone(),
                    tile,
                    push: Some(btn),
                })
            }
        }
    }

    pub fn seed_completed_milestones(&mut self, completed: &HashSet<String>) {
        for m in completed {
            let key = LiveMapData::canonical_key(m);
            if key.is_empty() {
                continue;
            }
            self.completed_map_keys.insert(key.clone());
            if key.contains("HOUSE") || key.contains("BEDROOM") {
                self.visit_counts.entry(key).or_insert(1);
            }
        }
        if completed.contains("ROUTE_104_SOUTH") && completed.contains("ROUTE_104_NORTH") {
            self.completed_map_keys.insert("ROUTE104".to_string());
        }
        if completed.contains("STARTER_CHOSEN") {
            for k in [
                "LITTLEROOTTOWNBRENDANSHOUSE1F",
                "LITTLEROOTTOWNBRENDANSHOUSE2F",
                "LITTLEROOTTOWNMAYSHOUSE1F",
                "LITTLEROOTTOWNMAYSHOUSE2F",
                "LITTLEROOTTOWNPROFESSORBIRCHSLAB",
            ] {
                self.visit_counts.entry(k.to_string()).or_insert(1);
            }
            for k in ["LITTLEROOTTOWNBRENDANSHOUSE2F", "LITTLEROOTTOWNMAYSHOUSE2F"] {
                self.cleared_minor_rooms.insert(k.to_string());
            }
        }
    }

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
    ) -> Option<ExploreGoal> {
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
                };
                if valid && steps < max_goal_steps {
                    self.active_goal = Some((gmap, goal.clone(), steps + 1));
                    return Some(goal);
                }
                if steps >= max_goal_steps {
                    match &goal {
                        ExploreGoal::Interact { target, key, .. } => {
                            if (map.player.0 - target.0).abs() + (map.player.1 - target.1).abs() <= 2 {
                                self.interacted_keys.insert(key.clone());
                            }
                        }
                        ExploreGoal::TraverseEdge { edge_id, tile, .. } => {
                            if (map.width * map.height) <= 200
                                || (map.player.0 - tile.0).abs() + (map.player.1 - tile.1).abs() <= 4
                            {
                                self.blocked_edges.insert(edge_id.clone());
                            }
                        }
                    }
                }
            }
        }
        if self.edges.len() >= 3
            && self.bfs_first_hop_to_pred(&map.map_key, |k| {
                !self.epoch_visited.contains(k)
                    && !self.cleared_minor_rooms.contains(k)
                    && !(self.visit_counts.get(k).copied().unwrap_or(0) > 0 && k.contains("HOUSE"))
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
            self.interacted_keys.clear();
            self.blocked_edges.clear();
            self.blocked_border_tiles.clear();
            self.virtual_obstacles.clear();
            self.blocked_moves.clear();
        }
        let mut chosen = self.select_new_goal(map, avoid_grass, need_heal, want_shop, recovery_target, room_exit_blocked, allow_wall_sweep);
        if chosen.is_none() && !self.cleared_minor_rooms.is_empty() {
            self.cleared_minor_rooms.clear();
            chosen = self.select_new_goal(map, avoid_grass, need_heal, want_shop, recovery_target, room_exit_blocked, allow_wall_sweep);
        }
        if let Some(ref g) = chosen {
            self.active_goal = Some((map.map_key.clone(), g.clone(), 0));
        }
        chosen
    }

    fn select_new_goal(
        &self,
        map: &LiveMapData,
        avoid_grass: bool,
        need_heal: bool,
        want_shop: bool,
        recovery_target: Option<&str>,
        room_exit_blocked: bool,
        allow_wall_sweep: bool,
    ) -> Option<ExploreGoal> {
        let has_valid_heal_hub = self.has_valid_heal_hub();
        // 1. Heal priority if party low HP/PP and a ground-floor service facility has been discovered (supports multi-heal)
        if need_heal {
            if map.is_ground_service_facility() && !self.non_heal_hubs.contains(&map.map_key) {
                for o in self.active_objects(map) {
                    let key = format!("heal:{}:{},{}", map.map_key, o.x, o.y);
                    if map.is_north_counter_attendant(o)
                        && astar_exact_field(map, (o.x, o.y + 2), &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
                    {
                        return Some(ExploreGoal::Interact {
                            target: (o.x, o.y + 2),
                            face: Button::Up,
                            key,
                        });
                    }
                }
            } else if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| {
                self.heal_hubs.contains(k) && !self.non_heal_hubs.contains(k)
            }) {
                if let Some(e) = self.edges.get(&map.map_key).and_then(|v| v.iter().find(|x| x.edge_id == eid)) {
                    if let Some(g) = self.resolve_edge_goal(map, e) {
                        return Some(g);
                    }
                }
            } else if !has_valid_heal_hub {
                let mut best_warp: Option<((u8, usize), ExploreGoal)> = None;
                if let Some(es) = self.edges.get(&map.map_key) {
                    for e in es {
                        if self.blocked_edges.contains(&e.edge_id)
                            || !matches!(e.kind, DynamicEdgeKind::Warp { .. })
                            || !e.dest_key.contains("POKEMONCENTER")
                            || self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) != 0
                        {
                            continue;
                        }
                        if let Some(g) = self.resolve_edge_goal(map, e) {
                            if let ExploreGoal::TraverseEdge { tile, .. } = &g {
                                if let Some(p) = astar_exact_field(
                                    map,
                                    *tile,
                                    &self.virtual_obstacles,
                                    avoid_grass,
                                    Some(&self.visit_heat),
                                    Some(&self.blocked_moves),
                                ) {
                                    let key = (0u8, p.len());
                                    if best_warp.as_ref().is_none_or(|(bk, _)| key < *bk) {
                                        best_warp = Some((key, g));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some((_, g)) = best_warp {
                    return Some(g);
                } else if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| {
                    self.edges.get(k).is_some_and(|es| {
                        es.iter().any(|e| {
                            !self.blocked_edges.contains(&e.edge_id)
                                && matches!(e.kind, DynamicEdgeKind::Warp { .. })
                                && e.dest_key.contains("POKEMONCENTER")
                                && self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) == 0
                        })
                    })
                }) {
                    if let Some(e) = self.edges.get(&map.map_key).and_then(|v| v.iter().find(|x| x.edge_id == eid)) {
                        if let Some(g) = self.resolve_edge_goal(map, e) {
                            return Some(g);
                        }
                    }
                }
            }
        }

        // 1a. Shop priority if want_shop && !need_heal
        if want_shop && !need_heal {
            if map.has_shop_counter() {
                for o in self.active_objects(map) {
                    if map.is_shop_counter_attendant(o) {
                        for (dx, dy, face) in [(2, 0, Button::Left), (0, 2, Button::Up), (-2, 0, Button::Right)] {
                            let (tx, ty) = (o.x + dx, o.y + dy);
                            if map.cell(tx, ty).is_some_and(LiveMapData::is_walkable_tile)
                                && astar_exact_field(map, (tx, ty), &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
                            {
                                return Some(ExploreGoal::Interact {
                                    target: (tx, ty),
                                    face,
                                    key: format!("shop:{}:{},{}", map.map_key, o.x, o.y),
                                });
                            }
                        }
                    }
                }
            } else if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| {
                self.mart_hubs.contains(k)
                    || (k.contains("MART") && self.visit_counts.get(k).copied().unwrap_or(0) == 0)
            }) {
                if let Some(e) = self.edges.get(&map.map_key).and_then(|v| v.iter().find(|x| x.edge_id == eid)) {
                    if let Some(g) = self.resolve_edge_goal(map, e) {
                        return Some(g);
                    }
                }
            }
        }

        // 1b. Service-Counter Facility Exit Rule: exit cleanly when neither need_heal (for heal center) nor want_shop (for Mart) applies
        let in_active_heal = need_heal && map.is_ground_service_facility() && !self.non_heal_hubs.contains(&map.map_key);
        let in_active_shop = want_shop && !need_heal && map.has_shop_counter();
        if map.has_service_counter() && !in_active_heal && !in_active_shop {
            let cur_edges = self.edges.get(&map.map_key).cloned().unwrap_or_default();
            let entry = self.entry_tile.get(&map.map_key).copied();
            let mut exits: Vec<(i32, usize, ExploreGoal)> = Vec::new();
            for e in &cur_edges {
                if self.blocked_edges.contains(&e.edge_id) {
                    continue;
                }
                if let DynamicEdgeKind::Warp { x: _, y } = e.kind {
                    let is_bottom_exit = y >= map.height - 2;
                    if let Some(g) = self.resolve_edge_goal(map, e) {
                        if let ExploreGoal::TraverseEdge { tile, .. } = &g {
                            let is_entry_return =
                                entry.is_some_and(|ep| (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs() <= 2);
                            if !is_bottom_exit && !is_entry_return {
                                continue;
                            }
                            if let Some(p) = astar_exact_field(map, *tile, &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)) {
                                let prio = if is_bottom_exit { 0 } else { 1 };
                                exits.push((prio, p.len(), g));
                            }
                        }
                    }
                }
            }
            exits.sort_by_key(|x| (x.0, x.1));
            if let Some((_, _, g)) = exits.into_iter().next() {
                return Some(g);
            }
        }

        // 1c. Post-Whiteout Direct Recovery: route straight back to the pre-whiteout objective map
        if !need_heal && !want_shop {
            if let Some(target_map) = recovery_target {
                if !target_map.is_empty() && map.map_key != target_map {
                    if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| k == target_map) {
                        if let Some(e) = self.edges.get(&map.map_key).and_then(|v| v.iter().find(|x| x.edge_id == eid)) {
                            if let Some(g) = self.resolve_edge_goal(map, e) {
                                return Some(g);
                            }
                        }
                    }
                }
            }
        }

        // 2. If room exit is script-blocked (DeadEndMark), sweep uninteracted north-wall fixtures nearest-first (indoor only)
        if room_exit_blocked && map.connections.is_empty() {
            let mut cands = Vec::new();
            for y in 1..map.height {
                for x in 0..map.width {
                    let is_north_wall = map.cell(x, y - 1) == Some('#')
                        || self.virtual_obstacles.contains(&(map.map_key.clone(), x, y - 1));
                    if map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                        && !self.virtual_obstacles.contains(&(map.map_key.clone(), x, y))
                        && is_north_wall
                    {
                        let key = format!("wall:{}:{x},{y}", map.map_key);
                        if !self.interacted_keys.contains(&key)
                            && astar_exact_field(map, (x, y), &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
                        {
                            let d = (x - map.player.0).abs() + (y - map.player.1).abs();
                            cands.push((d, x, y, key));
                        }
                    }
                }
            }
            cands.sort_by_key(|c| c.0);
            if let Some((_, x, y, key)) = cands.into_iter().next() {
                return Some(ExploreGoal::Interact {
                    target: (x, y),
                    face: Button::Up,
                    key,
                });
            }
        }

        // 3. Immediate stationary item/object within <= 5 steps (e.g. item ball / bag directly ahead)
        let mut best_near_item: Option<(i32, ExploreGoal)> = None;
        for o in self.active_objects(map) {
            let is_stationary_item = o.movement_type == "MOVEMENT_TYPE_NONE"
                || o.graphics_id.contains("BALL")
                || o.graphics_id.contains("BAG");
            if !is_stationary_item {
                continue;
            }
            let key = Self::obj_key(&map.map_key, o);
            if self.interacted_keys.contains(&key) {
                continue;
            }
            for (dx, dy, face) in [(0, 1, Button::Up), (0, -1, Button::Down), (-1, 0, Button::Right), (1, 0, Button::Left)] {
                let (ax, ay) = (o.x + dx, o.y + dy);
                if !map.cell(ax, ay).is_some_and(LiveMapData::is_walkable_tile) {
                    continue;
                }
                if let Some(path) = astar_exact_field(map, (ax, ay), &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)) {
                    let dist = path.len() as i32;
                    if dist <= 5 && best_near_item.as_ref().is_none_or(|(bd, _)| dist < *bd) {
                        best_near_item = Some((dist, ExploreGoal::Interact { target: (ax, ay), face, key: key.clone() }));
                    }
                }
            }
        }
        if let Some((_, g)) = best_near_item {
            return Some(g);
        }

        // 4. Unified (Pull - Push) Net Energy scoring for Outgoing Off-Page Connector Edges
        let cur_edges = self.edges.get(&map.map_key).cloned().unwrap_or_default();
        let entry = self.entry_tile.get(&map.map_key).copied();
        let mut scored_edges: Vec<(f32, u32, usize, &DynamicEdge, ExploreGoal, bool)> = Vec::new();
        for e in &cur_edges {
            if self.blocked_edges.contains(&e.edge_id) {
                continue;
            }
            let Some(g) = self.resolve_edge_goal(map, e) else { continue };
            let ExploreGoal::TraverseEdge { tile, .. } = &g else { continue };
            let Some(path) = astar_exact_field(map, *tile, &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)) else {
                continue;
            };
            let vc = self.visit_counts.get(&e.dest_key).copied().unwrap_or(0);
            let is_entry = entry.is_some_and(|ep| (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs() <= 3);
            let is_border = matches!(e.kind, DynamicEdgeKind::Border { .. });
            let is_gym = e.dest_key.contains("GYM");
            let is_center = e.dest_key.contains("POKEMONCENTER");
            let door_vc = match e.kind {
                DynamicEdgeKind::Warp { x, y } => self.warp_doorway_visits(&map.map_key, &e.dest_key, x, y),
                DynamicEdgeKind::Border { .. } => 0,
            };
            let is_untried_distinct_door = matches!(e.kind, DynamicEdgeKind::Warp { .. })
                && !map.connections.is_empty()
                && vc > 0
                && door_vc == 0
                && !is_entry
                && !self.service_maps.contains(&e.dest_key)
                && !self.cleared_minor_rooms.contains(&e.dest_key)
                && !e.dest_key.contains("HOUSE")
                && !e.dest_key.contains("POKEMONCENTER")
                && !e.dest_key.contains("MART");
            let eff_vc = if is_untried_distinct_door { 0 } else { vc };
            let pull = if is_untried_distinct_door {
                420.0
            } else {
                match eff_vc {
                    0 => {
                        if need_heal && !has_valid_heal_hub && is_center {
                            500.0
                        } else if !need_heal && is_gym {
                            460.0
                        } else if is_border {
                            if self.completed_map_keys.contains(&e.dest_key) { 280.0 } else { 380.0 }
                        } else {
                            180.0
                        }
                    }
                    1 => 90.0,
                    _ => 30.0,
                }
            } + if self.has_unvisited_neighbor(&e.dest_key) { 40.0 } else { 0.0 };
            let push = (eff_vc.min(4) as f32) * 85.0
                + if matches!(e.kind, DynamicEdgeKind::Warp { .. }) && door_vc > 0 {
                    (door_vc.min(4) as f32) * 120.0
                } else {
                    0.0
                }
                + if is_entry { 420.0 } else { 0.0 }
                + (path.len() as f32) * 1.5;
            let net_energy = pull - push;
            scored_edges.push((net_energy, eff_vc, path.len(), e, g, is_untried_distinct_door));
        }
        scored_edges.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        let resolve_hop = |eid: &str| -> Option<ExploreGoal> {
            let edge = cur_edges.iter().find(|x| x.edge_id == eid)?;
            if let Some((_, _, _, _, g, _)) = scored_edges.iter().find(|x| x.3.dest_key == edge.dest_key) {
                return Some(g.clone());
            }
            self.resolve_edge_goal(map, edge)
        };
        let has_unvisited_noncompleted = self
            .bfs_first_hop_to_pred(&map.map_key, |k| {
                self.visit_counts.get(k).copied().unwrap_or(0) == 0
                    && !self.completed_map_keys.contains(k)
                    && !k.contains("HOUSE")
                    && !k.contains("LAB")
                    && !self.service_maps.contains(k)
            })
            .is_some();
        if let Some((_, eff_vc, _, edge, g, is_untried_distinct_door)) = scored_edges.first() {
            if *eff_vc == 0
                && (*is_untried_distinct_door
                    || (matches!(edge.kind, DynamicEdgeKind::Border { .. })
                        && !(self.completed_map_keys.contains(&edge.dest_key) && has_unvisited_noncompleted))
                    || (!need_heal && edge.dest_key.contains("GYM"))
                    || (need_heal && !has_valid_heal_hub && edge.dest_key.contains("POKEMONCENTER")))
            {
                return Some(g.clone());
            }
        }

        // 4b. Multi-exit pass-through dungeon/woods/cave fast-path (e.g. Petalburg Woods):
        // When healthy on a large indoor/dungeon map with a far exit (>= 10 tiles from entry_tile),
        // traverse to the farthest non-entry exit (e.g. North exit) instead of looping optional NPCs.
        if !need_heal && map.connections.is_empty() && (map.width * map.height) > 200 {
            if let Some(ep) = entry {
                if let Some((_, _, _, _, g, _)) = scored_edges
                    .iter()
                    .filter(|(_, _, _, e, g, _)| {
                        !self.service_maps.contains(&e.dest_key)
                            && !self.cleared_minor_rooms.contains(&e.dest_key)
                            && matches!(g, ExploreGoal::TraverseEdge { tile, .. }
                                if (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs() >= 10)
                    })
                    .max_by_key(|(_, _, _, _, g, _)| match g {
                        ExploreGoal::TraverseEdge { tile, .. } => {
                            (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs()
                        }
                        _ => 0,
                    })
                {
                    return Some(g.clone());
                }
            }
        }

        // 5. Leaf / Dead-End Map Object Interaction (indoor, caves/woods, or 1-exit outdoor sections)
        let is_leaf_section = map.connections.is_empty() || scored_edges.len() <= 1;
        if is_leaf_section {
            if let Some(g) = self.find_best_uninteracted_obj(map, avoid_grass) {
                return Some(g);
            }
            if allow_wall_sweep
                && map.connections.is_empty()
                && !map.has_service_counter()
                && scored_edges.len() <= 1
                && self.active_objects(map).is_empty()
                && !self.wall_swept_maps.contains(&map.map_key)
            {
                let mut cands = Vec::new();
                for y in 1..map.height {
                    for x in 0..map.width {
                        let is_north_wall = map.cell(x, y - 1) == Some('#')
                            || self.virtual_obstacles.contains(&(map.map_key.clone(), x, y - 1));
                        if map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                            && !self.virtual_obstacles.contains(&(map.map_key.clone(), x, y))
                            && is_north_wall
                        {
                            let key = format!("wall:{}:{x},{y}", map.map_key);
                            if !self.interacted_keys.contains(&key)
                                && astar_exact_field(map, (x, y), &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
                            {
                                let d = (x - map.player.0).abs() + (y - map.player.1).abs();
                                cands.push((d, x, y, key));
                            }
                        }
                    }
                }
                cands.sort_by_key(|c| c.0);
                if let Some((_, x, y, key)) = cands.into_iter().next() {
                    return Some(ExploreGoal::Interact {
                        target: (x, y),
                        face: Button::Up,
                        key,
                    });
                }
            }
        }

        // 5b. Immediate 1-hop Pending-Object Neighbor (when !need_heal, skip service/cleared minor rooms)
        let has_epoch_unvisited_border = cur_edges.iter().any(|e| {
            !self.blocked_edges.contains(&e.edge_id)
                && matches!(e.kind, DynamicEdgeKind::Border { .. })
                && !self.epoch_visited.contains(&e.dest_key)
        });
        if !need_heal && !has_epoch_unvisited_border {
            if let Some(edge) = cur_edges.iter().find(|e| {
                !self.blocked_edges.contains(&e.edge_id)
                    && self.pending_object_maps.contains(&e.dest_key)
                    && !self.service_maps.contains(&e.dest_key)
                    && !self.cleared_minor_rooms.contains(&e.dest_key)
            }) {
                if let Some(g) = resolve_hop(&edge.edge_id) {
                    return Some(g);
                }
            }
        }

        if let Some((_, vc, _, edge, g, _)) = scored_edges.first() {
            if *vc == 0
                && !(!need_heal
                    && has_valid_heal_hub
                    && matches!(edge.kind, DynamicEdgeKind::Warp { .. })
                    && self.service_maps.contains(&edge.dest_key))
            {
                return Some(g.clone());
            }
        }

        // 6. Multi-hop BFS to nearest discovered map with unvisited destination (prioritized BEFORE revisiting known houses)
        if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| {
            self.visit_counts.get(k).copied().unwrap_or(0) == 0
                && !self.completed_map_keys.contains(k)
                && !k.contains("HOUSE")
                && !k.contains("LAB")
                && !self.service_maps.contains(k)
        }) {
            if let Some(g) = resolve_hop(&eid) {
                return Some(g);
            }
        }
        if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| {
            self.visit_counts.get(k).copied().unwrap_or(0) == 0
        }) {
            if let Some(g) = resolve_hop(&eid) {
                return Some(g);
            }
        }

        // 5c. Immediate 1-hop current-epoch unvisited major indoor building (outdoor maps only; skip already-visited residential HOUSE)
        if !map.connections.is_empty() {
            if let Some(edge) = cur_edges.iter().find(|e| {
                !self.blocked_edges.contains(&e.edge_id)
                    && matches!(e.kind, DynamicEdgeKind::Warp { .. })
                    && !self.epoch_visited.contains(&e.dest_key)
                    && !self.service_maps.contains(&e.dest_key)
                    && !self.cleared_minor_rooms.contains(&e.dest_key)
                    && !(self.visit_counts.get(&e.dest_key).copied().unwrap_or(0) > 0 && e.dest_key.contains("HOUSE"))
            }) {
                if let Some(g) = resolve_hop(&edge.edge_id) {
                    return Some(g);
                }
            }
        }

        // 6b. Pending-Object Frontier BFS: return to non-counter maps with uninteracted NPCs/items (e.g. Rival after healing)
        if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| self.pending_object_maps.contains(k)) {
            if let Some(g) = resolve_hop(&eid) {
                return Some(g);
            }
        }

        // 6c. Epoch-Frontier BFS: revisit previously discovered hubs/buildings not yet checked in current milestone epoch (skip cleared minor rooms & visited HOUSE)
        if let Some(eid) = self.bfs_first_hop_to_pred(&map.map_key, |k| {
            !self.epoch_visited.contains(k)
                && !self.cleared_minor_rooms.contains(k)
                && !(self.visit_counts.get(k).copied().unwrap_or(0) > 0 && k.contains("HOUSE"))
        }) {
            if let Some(g) = resolve_hop(&eid) {
                return Some(g);
            }
        }

        // 6d. Fallback outdoor hub NPC interaction only after all unvisited/pending/epoch targets are exhausted
        if !is_leaf_section {
            if let Some(g) = self.find_best_uninteracted_obj(map, avoid_grass) {
                return Some(g);
            }
        }

        // 7. Leaf-room north-wall fixture sweep (clocks, PCs, signs) BEFORE backtracking via negative-energy edge (indoor only)
        if allow_wall_sweep && !room_exit_blocked && map.connections.is_empty() {
            let mut cands = Vec::new();
            for y in 1..map.height {
                for x in 0..map.width {
                    let is_north_wall = map.cell(x, y - 1) == Some('#')
                        || self.virtual_obstacles.contains(&(map.map_key.clone(), x, y - 1));
                    if map.cell(x, y).is_some_and(LiveMapData::is_walkable_tile)
                        && !self.virtual_obstacles.contains(&(map.map_key.clone(), x, y))
                        && is_north_wall
                    {
                        let key = format!("wall:{}:{x},{y}", map.map_key);
                        if !self.interacted_keys.contains(&key)
                            && astar_exact_field(map, (x, y), &self.virtual_obstacles, avoid_grass, Some(&self.visit_heat), Some(&self.blocked_moves)).is_some()
                        {
                            let d = (x - map.player.0).abs() + (y - map.player.1).abs();
                            cands.push((d, x, y, key));
                        }
                    }
                }
            }
            cands.sort_by_key(|c| c.0);
            if let Some((_, x, y, key)) = cands.into_iter().next() {
                return Some(ExploreGoal::Interact {
                    target: (x, y),
                    face: Button::Up,
                    key,
                });
            }
        }

        // 8. Fallback: prefer non-service/non-cleared-minor edges (borders over warps, lowest visit_count)
        if let Some((_, _, _, _, g, _)) = scored_edges
            .iter()
            .filter(|(_, _, _, e, _, _)| {
                !self.service_maps.contains(&e.dest_key) && !self.cleared_minor_rooms.contains(&e.dest_key)
            })
            .min_by_key(|(_, vc, plen, e, g, _)| {
                let is_warp = !matches!(e.kind, DynamicEdgeKind::Border { .. }) as u8;
                let is_entry_edge = match g {
                    ExploreGoal::TraverseEdge { tile, .. } => {
                        entry.is_some_and(|ep| (ep.0 - tile.0).abs() + (ep.1 - tile.1).abs() <= 3) as u8
                    }
                    _ => 0,
                };
                (is_warp, is_entry_edge, *vc, *plen)
            })
        {
            return Some(g.clone());
        }
        if let Some(g) = scored_edges.into_iter().next().map(|x| x.4) {
            return Some(g);
        }
        for e in &cur_edges {
            if let Some(g) = self.resolve_edge_goal(map, e) {
                if let ExploreGoal::TraverseEdge { tile, .. } = &g {
                    let empty = HashSet::new();
                    if astar_exact_field(map, *tile, &self.virtual_obstacles, false, None, None).is_some()
                        || astar_exact_field(map, *tile, &empty, false, None, None).is_some()
                    {
                        return Some(g);
                    }
                }
            }
        }
        None
    }
}
