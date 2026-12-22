//! Pokemon Red world knowledge and route planner.
//!
//! Everything map-, item- or story-specific comes from `knowledge/red/*.json`.

use anyhow::{Context, Result};
use pp_types::Button;
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::Path;

pub type Node = (usize, i32, i32);

const STEP_COST: u32 = 2;
const WARP_COST: u32 = 4;
const OVERWORLD: i64 = 0;
const FIELD_MOVE_COST: u32 = 20;

#[derive(Debug, Clone)]
pub struct Warp {
    pub x: i32,
    pub y: i32,
    pub to: Option<usize>,
    pub index: usize,
}

#[derive(Debug, Clone)]
pub struct Npc {
    pub sprite: String,
    pub text: String,
    pub stays: bool,
    pub pos: (i32, i32),
}

#[derive(Debug, Clone)]
struct Connection {
    dir: Button,
    to: Option<usize>,
    x: i32,
    y: i32,
}

#[derive(Debug, Clone, Default)]
pub struct WorldMap {
    /// Elevators lead wherever they were last sent.
    pub lift: bool,
    tileset: i64,
    grid: Vec<Vec<char>>,
    tiles: Vec<Vec<i64>>,
    pub warps: Vec<Warp>,
    pub npcs: Vec<Npc>,
    connections: Vec<Connection>,
}

impl WorldMap {
    pub fn cell(&self, x: i32, y: i32) -> Option<char> {
        let row = self.grid.get(usize::try_from(y).ok()?)?;
        row.get(usize::try_from(x).ok()?).copied()
    }
    fn tile(&self, x: i32, y: i32) -> i64 {
        self.tiles[y as usize][x as usize]
    }
    pub fn warp_at(&self, x: i32, y: i32) -> Option<&Warp> {
        self.warps.iter().find(|w| w.x == x && w.y == y)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Move {
    pub power: f64,
    pub accuracy: f64,
    pub kind: String,
    pub effect: i64,
}

/// Facts about the live game that change which edges are open.
#[derive(Debug, Default)]
pub struct Live {
    /// Sprites on the current map.
    pub occupied: HashSet<(i32, i32)>,
    /// Item balls on the current map: passable once picked up.
    pub items: HashSet<(i32, i32)>,
    /// Standing sprites believed to be there although off screen.
    pub remembered: HashSet<(i32, i32)>,
    /// Edges that recently refused a move.
    pub blocked: HashSet<(Node, Button)>,
    /// Extra cost for a tall-grass tile.
    pub grass_cost: u32,
    /// A party member can clear trees / carry the player over water.
    pub can_cut: bool,
    pub can_surf: bool,
    pub can_unlock: bool,
    /// Per map seen so far, cells that differed from the static map when last
    /// there: walkable or not.
    pub changed: HashMap<usize, HashMap<(i32, i32), bool>>,
    /// Warps that never fired although stood and pushed on.
    pub dead_warps: HashSet<Node>,
    /// Elevator and the floor it was last sent to.
    pub lift: Option<(usize, usize)>,
    /// Maps the story keeps closed for now.
    pub avoid: HashSet<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hop {
    Walk(Button),
    Warp,
}

#[derive(Debug, Clone, Default)]
pub struct World {
    pub maps: Vec<WorldMap>,
    index: HashMap<String, usize>,
    moves: HashMap<String, Move>,
    chart: HashMap<(String, String), f64>,
    pairs: HashSet<(i64, i64, i64)>,
    /// Floor tiles that drop the player to another map.
    holes: HashMap<Node, Node>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn int(v: &Value) -> i32 {
    v.as_i64().unwrap_or(0) as i32
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

pub fn walkable(ch: char) -> bool {
    matches!(ch, '.' | '~' | 'D' | '?' | '*' | 'I')
}

/// Direction of an arrow glyph: a ledge outdoors, a spinner tile indoors.
fn arrow(ch: char) -> Option<Button> {
    match ch {
        '↑' => Some(Button::Up),
        '↓' => Some(Button::Down),
        '←' => Some(Button::Left),
        '→' => Some(Button::Right),
        _ => None,
    }
}

pub fn delta(b: Button) -> (i32, i32) {
    match b {
        Button::Up => (0, -1),
        Button::Down => (0, 1),
        Button::Left => (-1, 0),
        Button::Right => (1, 0),
        _ => (0, 0),
    }
}

pub const DIRS: [Button; 4] = [Button::Up, Button::Down, Button::Left, Button::Right];

impl World {
    pub fn load(repo: &Path) -> Result<Self> {
        let path = repo.join("pokemon-red-rust/knowledge/red/world_graph.json");
        let raw = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        Ok(Self::from_json(&serde_json::from_str(&raw)?))
    }

    pub fn from_json(v: &Value) -> Self {
        let mut w = World::default();
        let empty = serde_json::Map::new();
        let maps = v["maps"].as_object().unwrap_or(&empty);
        for key in maps.keys() {
            w.index.insert(key.clone(), w.index.len());
        }
        for m in maps.values() {
            let find = |k: &Value| w.index.get(k.as_str().unwrap_or("")).copied();
            w.maps.push(WorldMap {
                lift: m["lift"].as_bool().unwrap_or(false),
                tileset: m["tileset"].as_i64().unwrap_or(-1),
                grid: list(&m["grid"]).iter().map(|r| text(r).chars().collect()).collect(),
                tiles: list(&m["tiles"])
                    .iter()
                    .map(|r| list(r).iter().map(|t| t.as_i64().unwrap_or(-1)).collect())
                    .collect(),
                warps: list(&m["warps"])
                    .iter()
                    .map(|x| Warp { x: int(&x["x"]), y: int(&x["y"]), to: find(&x["to"]), index: int(&x["warp"]).max(1) as usize - 1 })
                    .collect(),
                npcs: list(&m["npcs"])
                    .iter()
                    .map(|n| Npc { sprite: text(&n["sprite"]), text: text(&n["text"]), stays: n["stay"].as_bool().unwrap_or(false), pos: (int(&n["x"]), int(&n["y"])) })
                    .collect(),
                connections: list(&m["connections"])
                    .iter()
                    .map(|c| Connection {
                        dir: match c["dir"].as_str() {
                            Some("UP") => Button::Up,
                            Some("DOWN") => Button::Down,
                            Some("LEFT") => Button::Left,
                            _ => Button::Right,
                        },
                        to: find(&c["to"]),
                        x: int(&c["x"]),
                        y: int(&c["y"]),
                    })
                    .collect(),
            });
        }
        for (name, m) in v["moves"].as_object().unwrap_or(&empty) {
            w.moves.insert(
                name.clone(),
                Move {
                    power: m["power"].as_f64().unwrap_or(0.0),
                    accuracy: m["acc"].as_f64().unwrap_or(1.0),
                    kind: text(&m["type"]),
                    effect: m["effect"].as_i64().unwrap_or(0),
                },
            );
        }
        for row in list(&v["type_chart"]) {
            w.chart.insert((text(&row[0]), text(&row[1])), row[2].as_f64().unwrap_or(1.0));
        }
        for p in list(&v["pair_collisions"]) {
            let n = |i: usize| p[i].as_i64().unwrap_or(-1);
            w.pairs.insert((n(0), n(1), n(2)));
            w.pairs.insert((n(0), n(2), n(1)));
        }
        w
    }

    pub fn find(&self, key: &str) -> Option<usize> {
        self.index.get(key).copied()
    }

    /// Worth of a move outside any particular match-up.
    pub fn base_value(&self, mv: &str, types: &Value) -> f64 {
        let stab = |m: &Move| if list(types).iter().any(|t| t.as_str() == Some(&m.kind)) { 1.5 } else { 1.0 };
        self.moves.get(mv).map_or(0.0, |m| m.power * m.accuracy * stab(m))
    }

    /// Add the guide's `holes`: `[map, x, y, to_map, to_x, to_y]`.
    pub fn add_holes(&mut self, guide: &Value) {
        for h in list(&guide["holes"]) {
            if let (Some(a), Some(b)) = (self.find(&text(&h[0])), self.find(&text(&h[3]))) {
                self.holes.insert((a, int(&h[1]), int(&h[2])), (b, int(&h[4]), int(&h[5])));
            }
        }
    }

    /// Next step for pushing the boulder at `from` onto `goal`: walk along the
    /// buttons, the last one being the push. `None` when it cannot be done.
    pub fn boulder_plan(&self, player: Node, from: (i32, i32), goal: (i32, i32), live: &Live) -> Option<Vec<Button>> {
        type S = ((i32, i32), (i32, i32));
        let map = player.0;
        let m = &self.maps[map];
        let shut = |p: (i32, i32)| {
            live.changed.get(&map).and_then(|c| c.get(&p)).map(|open| !open)
                .unwrap_or(!m.cell(p.0, p.1).is_some_and(walkable))
        };
        let solid = |p: (i32, i32), b: (i32, i32)| {
            shut(p) || p != b && p != from && (live.occupied.contains(&p) || live.remembered.contains(&p))
        };
        let cliff = |a: (i32, i32), b: (i32, i32)| {
            self.pairs.contains(&(m.tileset, m.tile(a.0, a.1), m.tile(b.0, b.1)))
        };
        // An exit mat only fires when stepped on in the direction out of the map.
        let leaves = |p: (i32, i32), d: (i32, i32)| {
            m.warp_at(p.0, p.1).is_some() && (m.cell(p.0, p.1 + 1).is_some() || m.cell(p.0 + d.0, p.1 + d.1).is_none())
        };
        let start: S = ((player.1, player.2), from);
        let mut prev: HashMap<S, (S, Button)> = HashMap::new();
        let mut queue = std::collections::VecDeque::from([start]);
        while let Some(s) = queue.pop_front() {
            if s.1 == goal {
                let (mut out, mut cur) = (Vec::new(), s);
                while let Some((p, b)) = prev.get(&cur) {
                    out.push((*b, p.1 != cur.1));
                    cur = *p;
                }
                out.reverse();
                let first_push = out.iter().position(|(_, push)| *push)?;
                return Some(out[..=first_push].iter().map(|(b, _)| *b).collect());
            }
            for b in DIRS {
                let d = delta(b);
                let p = (s.0 .0 + d.0, s.0 .1 + d.1);
                if solid(p, s.1) || leaves(p, d) {
                    continue;
                }
                let n: S = if p == s.1 {
                    let q = (p.0 + d.0, p.1 + d.1);
                    if solid(q, s.1) || m.warp_at(q.0, q.1).is_some() || cliff(p, q) {
                        continue;
                    }
                    (p, q)
                } else if cliff(s.0, p) {
                    continue;
                } else {
                    (p, s.1)
                };
                if n != start && !prev.contains_key(&n) {
                    prev.insert(n, (s, b));
                    queue.push_back(n);
                }
            }
        }
        None
    }

    /// Every cell of `map` showing `glyph`.
    pub fn cells(&self, map: usize, glyph: char) -> Vec<(i32, i32)> {
        let rows = self.maps[map].grid.iter().enumerate();
        rows.flat_map(|(y, r)| {
            r.iter().enumerate().filter(move |(_, c)| **c == glyph).map(move |(x, _)| (x as i32, y as i32))
        })
        .collect()
    }

    pub fn grass_tiles(&self) -> HashSet<Node> {
        let mut out = HashSet::new();
        for (i, m) in self.maps.iter().enumerate() {
            for (y, row) in m.grid.iter().enumerate() {
                out.extend(row.iter().enumerate().filter(|(_, c)| **c == '~').map(|(x, _)| (i, x as i32, y as i32)));
            }
        }
        out
    }

    /// Hits at least nine times in ten.
    pub fn is_reliable(&self, mv: &str) -> bool {
        self.moves.get(mv).is_some_and(|m| m.accuracy >= 0.9)
    }

    /// Damage `mv` does at least (lowest roll, no critical hit).
    pub fn sure_damage(&self, mv: &str, me: &Value, foe: &Value) -> f64 {
        let accuracy = self.moves.get(mv).map_or(1.0, |m| m.accuracy).max(0.01);
        let level = me["level"].as_f64().unwrap_or(1.0);
        self.move_value(mv, me, foe) / accuracy * (2.0 * level / 5.0 + 2.0) / 50.0 * 0.85
    }

    /// Expected damage of `mv` in arbitrary units (Gen 1 rules).
    pub fn move_value(&self, mv: &str, me: &Value, foe: &Value) -> f64 {
        let Some(m) = self.moves.get(mv) else { return 0.0 };
        const SELF_KO: i64 = 7;
        const DREAM_EATER: i64 = 8;
        const OHKO: i64 = 38;
        if m.power <= 0.0 || [SELF_KO, DREAM_EATER, OHKO].contains(&m.effect) {
            return 0.0;
        }
        let special = ["Water", "Grass", "Fire", "Ice", "Electric", "Psychic", "Dragon"]
            .iter()
            .any(|t| t.eq_ignore_ascii_case(&m.kind));
        let num = |v: &Value| v.as_f64().unwrap_or(1.0).max(1.0);
        let ratio = if special {
            num(&me["special"]) / num(&foe["stats"]["special"])
        } else {
            num(&me["attack"]) / num(&foe["stats"]["defense"])
        };
        let stab = if list(&me["types"]).iter().any(|t| t.as_str() == Some(&m.kind)) { 1.5 } else { 1.0 };
        let eff: f64 = list(&foe["types"])
            .iter()
            .map(|t| self.chart.get(&(m.kind.clone(), text(t))).copied().unwrap_or(1.0))
            .product();
        m.power * m.accuracy * stab * eff * ratio
    }

    /// Tiles from which pressing A talks to a sprite at `pos`, with the facing.
    pub fn talk_spots(&self, map: usize, pos: (i32, i32)) -> Vec<(Node, Button)> {
        let m = &self.maps[map];
        let mut out = Vec::new();
        for face in DIRS {
            let (dx, dy) = delta(face);
            let mut at = (pos.0 - dx, pos.1 - dy);
            if m.cell(at.0, at.1) == Some('C') {
                at = (at.0 - dx, at.1 - dy); // across a service counter
            }
            if m.cell(at.0, at.1).is_some_and(walkable) {
                out.push(((map, at.0, at.1), face));
            }
        }
        out
    }

    fn step(&self, from: Node, dir: Button, here: usize, live: &Live, trust_memory: bool) -> Option<(Node, u32)> {
        if live.blocked.contains(&(from, dir)) {
            return None;
        }
        let (map, x, y) = from;
        let m = &self.maps[map];
        // Static maps show card-key doors open; once a map has been seen its
        // live tiles tell whether one is still shut.
        let seen = live.changed.get(&map);
        let cell = |x: i32, y: i32| match (m.cell(x, y), seen.and_then(|c| c.get(&(x, y)))) {
            (Some('G'), None) if seen.is_some() => Some('.'),
            (Some('G'), Some(false)) => Some('G'),
            (_, Some(true)) => Some('.'),
            (_, Some(false)) => Some('#'),
            (c, None) => c,
        };
        let (dx, dy) = delta(dir);
        let (nx, ny) = (x + dx, y + dy);
        let taken = |p: (i32, i32)| live.occupied.contains(&p) || trust_memory && live.remembered.contains(&p);
        let free = |n: Node| !(n.0 == here && taken((n.1, n.2)));
        let Some(ch) = cell(nx, ny) else {
            let c = m.connections.iter().find(|c| c.dir == dir)?;
            let to = c.to.filter(|t| !live.avoid.contains(t))?;
            let n = if dy != 0 { (to, x + c.x, c.y) } else { (to, c.x, y + c.y) };
            return self.maps[to].cell(n.1, n.2).filter(|c| walkable(*c) || *c == 'W' && live.can_surf).map(|_| (n, STEP_COST));
        };
        if m.tileset != OVERWORLD && arrow(ch).is_some() {
            // Spinner floor: slide until a stop tile or something solid.
            let (mut p, mut d, mut len) = ((nx, ny), delta(arrow(ch)?), 1u32);
            while len < 200 {
                let q = (p.0 + d.0, p.1 + d.1);
                let Some(c) = cell(q.0, q.1).filter(|c| walkable(*c) || arrow(*c).is_some()) else { break };
                (p, len) = (q, len + 1);
                if let Some(turn) = arrow(c) {
                    d = delta(turn);
                } else if c == '*' {
                    break;
                }
            }
            return Some(((map, p.0, p.1), STEP_COST * len));
        }
        let ledge = matches!((ch, dir), ('↓', Button::Down) | ('←', Button::Left) | ('→', Button::Right));
        if ledge {
            let n = (map, nx + dx, ny + dy);
            return (m.cell(n.1, n.2).is_some_and(walkable) && free(n)).then_some((n, STEP_COST * 2));
        }
        let n = (map, nx, ny);
        // Trees and shores need a field move first; the pilot runs it.
        if (ch == 't' && live.can_cut || ch == 'G' && live.can_unlock || ch == 'W' && live.can_surf) && free(n) {
            let shore = ch != 'W' || m.cell(x, y) != Some('W');
            return Some((n, STEP_COST + if shore { FIELD_MOVE_COST } else { 0 }));
        }
        if !walkable(ch) || !free(n) || self.pairs.contains(&(m.tileset, m.tile(x, y), m.tile(nx, ny))) {
            return None;
        }
        let pick_up = if map == here && live.items.contains(&(nx, ny)) { FIELD_MOVE_COST } else { 0 };
        Some((n, STEP_COST + pick_up + if ch == '~' { live.grass_cost } else { 0 }))
    }

    /// Cheapest route from `start` to a node accepted by `goal`. The start
    /// itself never counts, so callers must test it first.
    pub fn route(&self, start: Node, live: &Live, goal: impl Fn(Node) -> bool) -> Option<Vec<(Node, Hop)>> {
        self.search(start, live, true, &goal).or_else(|| {
            // A remembered sprite may be gone by now.
            if live.remembered.is_empty() { None } else { self.search(start, live, false, &goal) }
        })
    }

    fn search(
        &self,
        start: Node,
        live: &Live,
        trust_memory: bool,
        goal: &impl Fn(Node) -> bool,
    ) -> Option<Vec<(Node, Hop)>> {
        // The flag is true when the node was entered through a warp: the player
        // may then walk off a warp tile that otherwise leads away at once.
        type Key = (Node, bool);
        let first: Key = (start, true);
        let mut best: HashMap<Key, u32> = HashMap::from([(first, 0)]);
        let mut prev: HashMap<Key, (Key, Hop)> = HashMap::new();
        let mut heap = BinaryHeap::from([Reverse((0u32, first))]);
        while let Some(Reverse((cost, at))) = heap.pop() {
            if best[&at] < cost {
                continue;
            }
            if at != first && goal(at.0) {
                let (mut path, mut cur) = (Vec::new(), at);
                while let Some(&(p, hop)) = prev.get(&cur) {
                    path.push((cur.0, hop));
                    cur = p;
                }
                path.reverse();
                return Some(path);
            }
            let (map, x, y) = at.0;
            if let Some(to) = self.holes.get(&at.0).filter(|_| at != first) {
                let key = (*to, true);
                if best.get(&key).is_none_or(|b| cost < *b) {
                    best.insert(key, cost);
                    prev.insert(key, (at, Hop::Warp));
                    heap.push(Reverse((cost, key)));
                }
                continue;
            }
            let warp = self.maps[map].warp_at(x, y).filter(|w| w.to.is_some() && !live.dead_warps.contains(&at.0));
            let mut next: Vec<(Key, Hop, u32)> = Vec::new();
            if let Some(w) = warp.filter(|w| (at == first || !at.1) && !w.to.is_some_and(|t| live.avoid.contains(&t))) {
                let floor = live.lift.filter(|l| l.0 == map).map(|l| l.1);
                let to = floor.or(w.to).unwrap_or(map);
                let door = match floor {
                    Some(f) => self.maps[f].warps.iter().find(|d| d.to == Some(map)),
                    None => self.maps[to].warps.get(w.index),
                };
                if let Some(d) = door {
                    next.push((((to, d.x, d.y), true), Hop::Warp, WARP_COST));
                }
            }
            if warp.is_none() || at.1 {
                for dir in DIRS {
                    if let Some((n, c)) = self.step(at.0, dir, start.0, live, trust_memory) {
                        next.push(((n, false), Hop::Walk(dir), c));
                    }
                }
            }
            for (key, hop, c) in next {
                let total = cost + c;
                if best.get(&key).is_none_or(|b| total < *b) {
                    best.insert(key, total);
                    prev.insert(key, (at, hop));
                    heap.push(Reverse((total, key)));
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Default)]
pub struct StoryStep {
    pub id: String,
    pub goto: String,
    pub talk: String,
    pub train_to: i64,
    pub train_first: bool,
    /// No way back to a nurse: heal from the bag.
    pub no_nurse: bool,
    /// Cave to train in; tall grass when empty.
    pub train_in: String,
    /// Step to go back to when every Pokemon fainted.
    pub on_loss: String,
    /// Visit a nurse before starting this step.
    pub rest_first: bool,
    /// Tile to face and press A on (machines, switches).
    pub press: Option<(i32, i32)>,
    /// Item that teaches a move, and the move it may replace.
    pub teach: String,
    pub forget: String,
    /// Entry to pick in the menu the pressed machine opens.
    pub choose: String,
    /// Map that choice sends the elevator to.
    pub lift_to: String,
    /// Item to use from the bag at the goal.
    pub item: String,
    /// Exact tile to stand on.
    pub at: Option<(i32, i32)>,
    /// Glyph of the objects to search one after the other, and the text after
    /// which the next one is known to be a neighbour of the last.
    pub search: Option<char>,
    pub near_after: String,
    pub avoid: Vec<String>,
    /// Boulder (its text id) to push onto a tile.
    pub push: String,
    pub onto: (i32, i32),
    /// Switches to try when the goal is walled off: map, x, y.
    pub switches: Vec<(String, i32, i32)>,
    /// Goods to buy from the clerk talked to: name and wanted stock.
    pub buy: Vec<Goods>,
    /// Item to sell to that clerk, one at a time, until none is left.
    pub sell: String,
    done: Value,
}

impl StoryStep {
    /// Text that ends the step once it has been on screen.
    pub fn awaited_text(&self) -> Option<&str> {
        self.done["seen"].as_str()
    }

    /// `talked`: the step's own conversation has been held.
    /// `seen`: the awaited text has been on screen.
    pub fn is_done(&self, map_key: &str, st: &Value, talked: bool, seen: bool) -> bool {
        let g = &st["game"];
        let has_item = |name: &str| list(&g["items"]).iter().any(|i| i["name"].as_str() == Some(name));
        let Some(rules) = self.done.as_object().filter(|r| !r.is_empty()) else { return false };
        rules.iter().all(|(rule, want)| match rule.as_str() {
            "map" => want.as_str() == Some(map_key),
            "party_min" => list(&g["party"]).len() as i64 >= want.as_i64().unwrap_or(1),
            "item" => has_item(want.as_str().unwrap_or("")),
            "no_item" => !has_item(want.as_str().unwrap_or("")),
            "talked" => talked,
            // Enough in the bag, or no money for one more.
            "stock" => list(want).iter().all(|w| missing_goods(st, &goods(w)) == 0),
            "level_min" => list(&g["party"]).first().and_then(|p| p["level"].as_i64()) >= want.as_i64(),
            "not_map" => want.as_str() != Some(map_key),
            "seen" => seen,
            "move" => list(&g["party"]).iter().any(|p| list(&p["moves"]).contains(want)),
            "badge" => list(&g["badges"]).contains(want),
            _ => false,
        })
    }
}

/// Name, wanted stock and unit price.
pub type Goods = (String, i64, i64);

fn goods(v: &Value) -> Goods {
    (text(&v[0]), v[1].as_i64().unwrap_or(1), v[2].as_i64().unwrap_or(1).max(1))
}

/// How many more to buy, within the player's means.
pub fn missing_goods(st: &Value, (item, want, price): &Goods) -> i64 {
    let affordable = st["game"]["money"].as_i64().unwrap_or(0) / price;
    (want - stock_of(st, item)).min(affordable).max(0)
}

pub fn stock_of(st: &Value, item: &str) -> i64 {
    let held = list(&st["game"]["items"]).iter().find(|i| i["name"].as_str() == Some(item));
    held.map_or(0, |i| i["quantity"].as_i64().unwrap_or(0))
}

pub fn load_guide(repo: &Path, world: &mut World) -> Result<Vec<StoryStep>> {
    let path = repo.join("pokemon-red-rust/knowledge/red/story_guide.json");
    let raw = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let v: Value = serde_json::from_str(&raw)?;
    world.add_holes(&v);
    Ok(list(&v["steps"])
        .iter()
        .map(|s| StoryStep {
            id: text(&s["id"]),
            goto: text(&s["goto"]),
            talk: text(&s["talk"]),
            train_to: s["train_to"].as_i64().unwrap_or(0),
            train_first: s["train_first"].as_bool().unwrap_or(false),
            no_nurse: s["no_nurse"].as_bool().unwrap_or(false),
            train_in: text(&s["train_in"]),
            on_loss: text(&s["on_loss"]),
            rest_first: s["rest_first"].as_bool().unwrap_or(false),
            press: s["press"].is_array().then(|| (int(&s["press"][0]), int(&s["press"][1]))),
            teach: text(&s["teach"]),
            forget: text(&s["forget"]),
            choose: text(&s["choose"]),
            lift_to: text(&s["lift_to"]),
            item: text(&s["item"]),
            at: s["at"].is_array().then(|| (int(&s["at"][0]), int(&s["at"][1]))),
            search: s["search"].as_str().and_then(|t| t.chars().next()),
            near_after: text(&s["near_after"]),
            avoid: list(&s["avoid"]).iter().map(text).collect(),
            push: text(&s["push"]),
            onto: (int(&s["onto"][0]), int(&s["onto"][1])),
            switches: list(&s["switches"]).iter().map(|w| (text(&w[0]), int(&w[1]), int(&w[2]))).collect(),
            sell: text(&s["sell"]),
            buy: list(&s["buy"]).iter().map(goods).collect(),
            done: s["done"].clone(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn repo() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
    }

    fn tiny() -> World {
        World::from_json(&json!({
            "maps": {
                "A": {"tileset": 0, "grid": ["..D", ".#.", "...", "↓##", "..."],
                      "tiles": [[1,1,1],[1,1,1],[1,1,1],[1,1,1],[1,1,1]],
                      "warps": [{"x": 2, "y": 0, "to": "B", "warp": 1}], "npcs": [],
                      "connections": [{"dir": "LEFT", "to": "C", "x": 1, "y": 0}]},
                "B": {"tileset": 1, "grid": ["..", ".D"], "tiles": [[1,1],[1,1]],
                      "warps": [{"x": 1, "y": 1, "to": "A", "warp": 1}], "npcs": [], "connections": []},
                "C": {"tileset": 0, "grid": ["#.", "#.", "#.", "#.", "#."],
                      "tiles": [[1,1],[1,1],[1,1],[1,1],[1,1]], "warps": [], "npcs": [], "connections": []}
            },
            "moves": {"EMBER": {"power": 40, "acc": 1.0, "type": "Fire", "effect": 4},
                      "TACKLE": {"power": 35, "acc": 0.95, "type": "Normal", "effect": 0}},
            "type_chart": [["Fire", "Grass", 2.0], ["Normal", "Ghost", 0.0]],
            "pair_collisions": []
        }))
    }

    #[test]
    fn route_uses_warps_connections_and_one_way_ledges() {
        let w = tiny();
        let (a, b, c) = (w.find("A").unwrap(), w.find("B").unwrap(), w.find("C").unwrap());
        let live = Live::default();
        let r = w.route((a, 0, 0), &live, |n| n == (b, 0, 0)).unwrap();
        assert!(r.iter().any(|(_, h)| *h == Hop::Warp));
        let r = w.route((a, 0, 1), &live, |n| n.0 == c).unwrap();
        assert_eq!(r, vec![((c, 1, 1), Hop::Walk(Button::Left))]);
        let r = w.route((a, 0, 2), &live, |n| n == (a, 0, 4)).unwrap();
        assert_eq!(r.len(), 1); // one jump
        assert!(w.route((a, 0, 4), &live, |n| n == (a, 0, 2)).is_none());
    }

    #[test]
    fn route_avoids_sprites_and_refused_edges() {
        let w = tiny();
        let a = w.find("A").unwrap();
        let mut live = Live::default();
        live.occupied.extend([(0, 1), (2, 1)]); // both ways down
        assert!(w.route((a, 0, 0), &live, |n| n == (a, 0, 2)).is_none());
        live.occupied.clear();
        live.blocked.extend([((a, 0, 0), Button::Down), ((a, 2, 0), Button::Down)]);
        assert!(w.route((a, 0, 0), &live, |n| n == (a, 0, 2)).is_none());
    }

    #[test]
    fn move_value_applies_type_chart_and_stab() {
        let w = tiny();
        let me = json!({"attack": 10, "special": 10, "types": ["Fire", "Fire"]});
        let foe = |t: &str| json!({"stats": {"defense": 10, "special": 10}, "types": [t]});
        assert!(w.move_value("EMBER", &me, &foe("Grass")) > w.move_value("TACKLE", &me, &foe("Grass")));
        assert_eq!(w.move_value("TACKLE", &me, &foe("Ghost")), 0.0);
        assert_eq!(w.move_value("NONE", &me, &foe("Grass")), 0.0);
    }

    /// The shipped guide must name real maps and sprites, and every step must
    /// be reachable from the previous one.
    #[test]
    fn shipped_guide_is_reachable_in_the_shipped_world() {
        let mut w = World::load(&repo()).unwrap();
        let guide = load_guide(&repo(), &mut w).unwrap();
        let live = Live { can_cut: true, can_surf: true, can_unlock: true, ..Live::default() };
        let mut at: Node = (w.find("REDSHOUSE2F").unwrap(), 3, 6);
        // Steps without a place happen in the start menu.
        for s in guide.into_iter().filter(|s| !s.goto.is_empty()) {
            let map = w.find(&s.goto).unwrap_or_else(|| panic!("{}: unknown map", s.id));
            let path = w.route(at, &live, |n| n.0 == map);
            // Rooms without a way back open their doors only after a victory.
            assert!(path.is_some() || at.0 == map || s.no_nurse, "{}: no route", s.id);
            if let Some(p) = path {
                at = p.last().unwrap().0;
            }
            if !s.talk.is_empty() {
                let npc = w.maps[map].npcs.iter().find(|n| n.text == s.talk).expect("sprite exists");
                assert!(!w.talk_spots(map, npc.pos).is_empty(), "{}", s.id);
            }
        }
    }
}
