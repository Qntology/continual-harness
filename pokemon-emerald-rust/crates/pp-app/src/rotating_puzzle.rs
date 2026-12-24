//! Rotating-tile puzzle model, ported from pokeemerald
//! `src/rotating_tile_puzzle.c` (Mossdeep Gym, Trick House puzzle 5).
//!
//! Stepping on a colored floor switch (`MoveRotatingTileObjects(color)`) shifts
//! every statue standing on that color's arrow metatile one tile along the
//! arrow (`METATILE_MossdeepGym_YellowArrow_Right` = 0x250, row width 8:
//! color=(mt-0x250)//8, dir=(mt-0x250)%8, dir 0..3 = right/down/left/up).
//! The runtime's static grid does not know about the moving statues, so the
//! reachable component never changes and SDS cycles the same switch forever
//! (stage_07: Purple switch 23,21 <-> 23,24 for hundreds of picks).
//!
//! The puzzle data is produced by the porymap builder (`rotating_tiles`) and
//! handed to the runtime through `/mcp/get_map_data`.  The solver is generic:
//! it enumerates the reachable statue configurations (switch presses + the
//! map's own teleport warps) and returns the sequence of switch tiles whose
//! configuration maximises the reachable area.

use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

pub type Tile = (i32, i32);

#[derive(Debug, Clone, Default)]
pub struct RotatingPuzzle {
    pub map_key: String,
    /// (x, y) -> (color row 0..4, direction 0..3 = right/down/left/up)
    pub tiles: HashMap<Tile, (u8, u8)>,
    /// (switch tile, color)
    pub switches: Vec<(Tile, u8)>,
    /// same-map teleport warp pairs (raw game coordinates)
    pub warps: HashMap<Tile, Tile>,
    pub initial: Vec<Tile>,
    /// simulated current statue positions (sorted)
    pub statues: Vec<Tile>,
    /// switch tiles to press, in order
    pub plan: Vec<(Tile, u8)>,
    pub plan_idx: usize,
    pub last_player: Option<Tile>,
    pub solved: bool,
    /// Gym-leader object tiles: the solver goal is a reachable component
    /// adjacent to one of them (max-area alone stalls in a purple cycle).
    pub leaders: Vec<Tile>,
    /// Static solid objects from the map template (trainers, gym guide, ...).
    /// The state's Map Data (JSON) objects list is reconciled/filtered at gym
    /// entry (observed: objects=1), so the solver must not rely on map.objects
    /// for NPC obstacles.
    pub blockers: Vec<Tile>,
    /// Sticky warp-hop tile chosen for the current plan step. Recomputing the
    /// hop every step flipped it ((9,18)->(1,23) but (8,18)->(9,18) -> the
    /// player walked back onto the warp and looped), so keep it until reached.
    pub hop: Option<Tile>,
}

fn statue_step(
    tiles: &HashMap<Tile, (u8, u8)>,
    statues: &[Tile],
    color: u8,
) -> Vec<Tile> {
    let mut out = Vec::with_capacity(statues.len());
    for &(x, y) in statues {
        if let Some(&(c, d)) = tiles.get(&(x, y)) {
            if c == color && d < 4 {
                let (dx, dy) = match d {
                    0 => (1, 0),
                    1 => (0, 1),
                    2 => (-1, 0),
                    _ => (0, -1),
                };
                out.push((x + dx, y + dy));
                continue;
            }
        }
        out.push((x, y));
    }
    out.sort();
    out
}

impl RotatingPuzzle {
    /// Parse the `rotating_tiles` block of a `/mcp/get_map_data` response.
    /// Returns None for maps without the puzzle.
    pub fn from_map_json(v: &Value, map_key: &str) -> Option<Self> {
        let rt = v.get("rotating_tiles")?;
        if rt.is_null() {
            return None;
        }
        let mut tiles = HashMap::new();
        if let Some(arr) = rt.get("tiles").and_then(|x| x.as_array()) {
            for t in arr {
                let Some(a) = t.as_array() else { continue };
                if a.len() < 4 {
                    continue;
                }
                let (Some(x), Some(y), Some(c), Some(d)) = (
                    a[0].as_i64(),
                    a[1].as_i64(),
                    a[2].as_i64(),
                    a[3].as_i64(),
                ) else {
                    continue;
                };
                tiles.insert((x as i32, y as i32), (c as u8, d as u8));
            }
        }
        if tiles.is_empty() {
            return None;
        }
        let mut switches = Vec::new();
        if let Some(arr) = rt.get("switches").and_then(|x| x.as_array()) {
            for t in arr {
                let Some(a) = t.as_array() else { continue };
                if a.len() < 3 {
                    continue;
                }
                let (Some(x), Some(y), Some(c)) = (a[0].as_i64(), a[1].as_i64(), a[2].as_i64())
                else {
                    continue;
                };
                switches.push(((x as i32, y as i32), c as u8));
            }
        }
        if switches.is_empty() {
            // Other maps can have metatiles in the same numeric range without
            // being a rotating-tile puzzle (e.g. Sootopolis Gym 1F's ice
            // tiles produce a rotating_tiles block with 0 switches).
            return None;
        }
        let mut warps = HashMap::new();
        if let Some(arr) = rt.get("warp_pairs").and_then(|x| x.as_array()) {
            for t in arr {
                let Some(a) = t.as_array() else { continue };
                if a.len() < 4 {
                    continue;
                }
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    a[0].as_i64(),
                    a[1].as_i64(),
                    a[2].as_i64(),
                    a[3].as_i64(),
                ) else {
                    continue;
                };
                warps.insert((x1 as i32, y1 as i32), (x2 as i32, y2 as i32));
            }
        }
        let mut statues = Vec::new();
        if let Some(arr) = rt.get("statues").and_then(|x| x.as_array()) {
            for t in arr {
                let Some(a) = t.as_array() else { continue };
                if a.len() < 2 {
                    continue;
                }
                let (Some(x), Some(y)) = (a[0].as_i64(), a[1].as_i64()) else {
                    continue;
                };
                statues.push((x as i32, y as i32));
            }
        }
        statues.sort();
        let mut leaders = Vec::new();
        if let Some(arr) = rt.get("leaders").and_then(|x| x.as_array()) {
            for t in arr {
                let Some(a) = t.as_array() else { continue };
                if a.len() < 2 {
                    continue;
                }
                let (Some(x), Some(y)) = (a[0].as_i64(), a[1].as_i64()) else {
                    continue;
                };
                leaders.push((x as i32, y as i32));
            }
        }
        let mut blockers = Vec::new();
        if let Some(arr) = rt.get("blockers").and_then(|x| x.as_array()) {
            for t in arr {
                let Some(a) = t.as_array() else { continue };
                if a.len() < 2 {
                    continue;
                }
                let (Some(x), Some(y)) = (a[0].as_i64(), a[1].as_i64()) else {
                    continue;
                };
                blockers.push((x as i32, y as i32));
            }
        }
        Some(Self {
            map_key: map_key.to_string(),
            leaders,
            blockers,
            tiles,
            switches,
            warps,
            initial: statues.clone(),
            statues,
            plan: Vec::new(),
            plan_idx: 0,
            last_player: None,
            solved: false,
            hop: None,
        })
    }

    /// Reachable tiles from `start` given the current statue positions.
    /// Stepping onto a self-map warp tile also makes its destination reachable.
    pub fn reachable(
        &self,
        passable: &dyn Fn(i32, i32) -> bool,
        start: Tile,
        statues: &[Tile],
    ) -> HashSet<Tile> {
        let blocked: HashSet<Tile> = statues.iter().copied().collect();
        let mut seen = HashSet::new();
        if blocked.contains(&start) || !passable(start.0, start.1) {
            return seen;
        }
        let mut q = VecDeque::new();
        seen.insert(start);
        q.push_back(start);
        while let Some((x, y)) = q.pop_front() {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = (x + dx, y + dy);
                if seen.contains(&n) || blocked.contains(&n) || !passable(n.0, n.1) {
                    continue;
                }
                seen.insert(n);
                q.push_back(n);
                if let Some(&w) = self.warps.get(&n) {
                    if !seen.contains(&w) && !blocked.contains(&w) && passable(w.0, w.1) {
                        seen.insert(w);
                        q.push_back(w);
                    }
                }
            }
        }
        seen
    }

    /// BFS over statue configurations: returns the switch tiles to press in
    /// order so that the reachable area is maximised (the state that opens the
    /// path to the leaders).  Empty vec = already there / no plan needed.
    /// True when the reachable component has a tile adjacent to a leader.
    fn adjacent_to_leader(&self, comp: &HashSet<Tile>) -> bool {
        self.leaders.iter().any(|&(lx, ly)| {
            [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .any(|(dx, dy)| comp.contains(&(lx + dx, ly + dy)))
        })
    }

    /// BFS over (statues, player position) states.  A switch tile is NOT free
    /// corridor: stepping on it shifts the statues.  The old statues-only BFS
    /// treated switch tiles as walkable and produced a plan whose path crossed
    /// the purple switch (off-plan press -> plan cleared -> purple loop).
    /// Goal: a reachable position adjacent to a gym leader.
    /// Returns the switch tiles to press, in order.
    pub fn solve(
        &self,
        passable: &dyn Fn(i32, i32) -> bool,
        start: Tile,
    ) -> Option<Vec<(Tile, u8)>> {
        if self.switches.is_empty() || self.leaders.is_empty() {
            return None;
        }
        let switch_at = |t: Tile| -> Option<u8> {
            self.switches
                .iter()
                .find(|(s, _)| *s == t)
                .map(|(_, c)| *c)
        };
        let goal = |pos: Tile| -> bool {
            self.leaders
                .iter()
                .any(|&(lx, ly)| (pos.0 - lx).abs() + (pos.1 - ly).abs() == 1)
        };
        let mut index: HashMap<(Vec<Tile>, Tile), usize> = HashMap::new();
        let mut states: Vec<(Vec<Tile>, Tile)> = vec![(self.statues.clone(), start)];
        // (prev index, action) where action = Some((switch tile, color)) when
        // the move stepped onto a switch tile.
        let mut parent: Vec<Option<(usize, Option<(Tile, u8)>)>> = vec![None];
        index.insert((self.statues.clone(), start), 0);
        let mut q = VecDeque::new();
        q.push_back(0usize);
        let mut win: Option<usize> = None;
        while let Some(i) = q.pop_front() {
            let (st, pos) = states[i].clone();
            if goal(pos) {
                win = Some(i);
                break;
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = (pos.0 + dx, pos.1 + dy);
                if !passable(n.0, n.1) || st.contains(&n) {
                    continue;
                }
                let col = switch_at(n);
                let nst = match col {
                    Some(c) => statue_step(&self.tiles, &st, c),
                    None => st.clone(),
                };
                let mut dests = vec![n];
                if let Some(&w) = self.warps.get(&n) {
                    dests.push(w);
                }
                for d in dests {
                    let key = (nst.clone(), d);
                    if index.contains_key(&key) {
                        continue;
                    }
                    let j = states.len();
                    index.insert(key, j);
                    parent.push(Some((i, col.map(|c| (n, c)))));
                    states.push((nst.clone(), d));
                    q.push_back(j);
                }
            }
        }
        if std::env::var_os("PP_NAV_DEBUG").is_some() {
            eprintln!(
                "[ROT_PUZZLE bfs states={} win={:?} start={:?}]",
                states.len(),
                win,
                start
            );
        }
        let win = win?;
        let mut actions: Vec<(Tile, u8)> = Vec::new();
        let mut cur = win;
        while let Some((p, act)) = &parent[cur] {
            if let Some(a) = act {
                actions.push(*a);
            }
            cur = *p;
        }
        actions.reverse();
        Some(actions)
    }

    /// The game puts every statue back when the map is loaded from outside (after
    /// a whiteout, for example), so the simulated positions must follow.
    pub fn on_enter(&mut self) {
        self.statues = self.initial.clone();
        self.plan.clear();
        self.plan_idx = 0;
        self.last_player = None;
        self.solved = false;
        self.hop = None;
    }

    /// Called on every observe_map with the player's position.  A move onto a
    /// switch tile applies that switch's statue shift; the plan is advanced
    /// (or recomputed when the press does not match the plan).
    pub fn observe(&mut self, player: Tile, passable: &dyn Fn(i32, i32) -> bool) {
        if self.last_player == Some(player) {
            return;
        }
        let first = self.last_player.is_none();
        self.last_player = Some(player);
        if !first {
            if let Some(&(_, color)) = self.switches.iter().find(|(t, _)| *t == player) {
                self.statues = statue_step(&self.tiles, &self.statues, color);
                self.hop = None;
                if self.plan_idx < self.plan.len() && self.plan[self.plan_idx].1 == color {
                    self.plan_idx += 1;
                } else {
                    self.plan.clear();
                    self.plan_idx = 0;
                    self.solved = false;
                }
                if !self.plan.is_empty() && self.plan_idx >= self.plan.len() {
                    self.plan.clear();
                    self.plan_idx = 0;
                    // Do NOT mark solved here: the plan's last press may have
                    // been executed at a different (same-color) switch tile, so
                    // the resulting state need not be the solver's win state.
                    // Re-solve from the current state; an empty plan = win.
                    self.solved = false;
                }
                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                    eprintln!(
                        "[ROT_PUZZLE press color={} plan_idx={}/{} solved={} statues={:?}]",
                        color, self.plan_idx, self.plan.len(), self.solved, self.statues
                    );
                }
            }
        }
        if self.plan.is_empty() && !self.solved {
            if let Some(plan) = self.solve(passable, player) {
                if plan.is_empty() {
                    self.solved = true;
                }
                self.plan = plan;
                self.plan_idx = 0;
                self.hop = None;
                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                    let cols: Vec<u8> = self.plan.iter().map(|(_, c)| *c).collect();
                    eprintln!(
                        "[ROT_PUZZLE solve colors={:?} statues={:?}]",
                        cols, self.statues
                    );
                }
            }
        }
    }

    /// Reflect the simulated statue positions into the map's object list so
    /// the runtime's A* (solid_obstacles) blocks the CURRENT statue tiles, not
    /// the static porymap template positions.
    pub fn apply_to_objects(&self, map: &mut crate::world_nav::LiveMapData) {
        // visit_objects accumulation can leave stale duplicate statues at old
        // positions (44 objects instead of 36 -> extra solids shifted the
        // solver's reachable area). Keep exactly `statues.len()` statue objects
        // and move them to the simulated positions.
        let mut i = 0usize;
        map.objects.retain_mut(|o| {
            if o.graphics_id == "OBJ_EVENT_GFX_TRICK_HOUSE_STATUE" {
                if let Some(&(x, y)) = self.statues.get(i) {
                    o.x = x;
                    o.y = y;
                    i += 1;
                    return true;
                }
                return false;
            }
            true
        });
    }

    /// Next switch tile to walk to, if a plan step is pending.
    pub fn next_target(&self) -> Option<Tile> {
        if self.solved {
            return None;
        }
        self.plan.get(self.plan_idx).map(|(t, _)| *t)
    }

    /// Switch tiles that must be avoided while walking to the current plan
    /// target: every switch except the target itself and the tile the player
    /// already stands on.  Stepping on any other switch would fire an
    /// off-plan press and invalidate the solver plan (stage_07: the A* path
    /// to (8,10) crossed the (8,6) switch and reset the plan).
    pub fn blocked_switches_for_plan(&self, player: Tile) -> Vec<Tile> {
        let target = self.next_target();
        self.switches
            .iter()
            .filter(|(t, _)| Some(*t) != target && *t != player)
            .map(|(t, _)| *t)
            .collect()
    }

    /// The runtime A* does not traverse teleport warps, so a plan target in
    /// another (warp-free) component is unreachable by WalkTile.  Flood-fill
    /// the components over `passable` and return the first warp tile to step
    /// on to move from `start`'s component toward `target`'s component.
    pub fn warp_hop_toward(
        &self,
        passable: &dyn Fn(i32, i32) -> bool,
        start: Tile,
        target: Tile,
    ) -> Option<Tile> {
        if self.warps.is_empty() {
            return None;
        }
        let mut seen: HashSet<Tile> = HashSet::new();
        let mut q: VecDeque<Tile> = VecDeque::new();
        // first warp tile used to reach a tile (None = reached by walking from start)
        let mut hop: HashMap<Tile, Option<Tile>> = HashMap::new();
        seen.insert(start);
        hop.insert(start, None);
        q.push_back(start);
        while let Some(t) = q.pop_front() {
            let h = *hop.get(&t).unwrap_or(&None);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = (t.0 + dx, t.1 + dy);
                if seen.contains(&n) || !passable(n.0, n.1) {
                    continue;
                }
                seen.insert(n);
                hop.insert(n, h);
                if n == target {
                    return h;
                }
                q.push_back(n);
            }
            // Do not immediately re-enter the warp we are standing on: after a
            // teleport the player IS on the destination warp tile, and taking
            // that warp again would just bounce back (23,20)<->(9,18) forever.
            if t != start {
                if let Some(&w) = self.warps.get(&t) {
                    if !seen.contains(&w) && passable(w.0, w.1) {
                        seen.insert(w);
                        let hh = h.or(Some(t));
                        hop.insert(w, hh);
                        if w == target {
                            return hh;
                        }
                        q.push_back(w);
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny() -> RotatingPuzzle {
        // 6x1 corridor.  A statue at (2,0) blocks the way; it stands on a
        // color-0 right arrow (-> (3,0), a plain tile so it stops there).
        // Switch color 0 is at (0,0), the start.
        let mut tiles = HashMap::new();
        tiles.insert((2, 0), (0u8, 0u8));
        RotatingPuzzle {
            map_key: "TEST".into(),
            tiles,
            switches: vec![((0, 0), 0)],
            warps: HashMap::new(),
            initial: vec![(2, 0)],
            statues: vec![(2, 0)],
            plan: Vec::new(),
            plan_idx: 0,
            last_player: None,
            solved: false,
            hop: None,
            leaders: Vec::new(),
            blockers: Vec::new(),
        }
    }

    #[test]
    fn press_moves_statues_along_their_arrow() {
        let p = tiny();
        let s1 = statue_step(&p.tiles, &p.statues, 0);
        assert_eq!(s1, vec![(3, 0)]);
        // a statue on a plain tile never moves again; another color does nothing
        assert_eq!(statue_step(&p.tiles, &s1, 0), s1);
        assert_eq!(statue_step(&p.tiles, &p.statues, 2), p.statues);
    }

    #[test]
    fn solver_returns_switch_sequence_and_observe_applies_it() {
        let mut p = tiny();
        // leader-goal: after the press the statue moves to (3,0) and the
        // player can stand at (2,0), adjacent to the leader at (3,0).
        p.leaders = vec![(3, 0)];
        let passable = |x: i32, y: i32| (0..6).contains(&x) && y == 0;
        // initially the statue at (2,0) blocks the corridor: 2 tiles reachable
        assert_eq!(p.reachable(&passable, (0, 0), &p.statues).len(), 2);
        let plan = p.solve(&passable, (0, 0)).expect("plan");
        assert_eq!(plan, vec![((0, 0), 0)]);
        // observe: first call initialises, a move onto the switch applies the press
        p.observe((0, 0), &passable);
        assert!(!p.solved);
        assert_eq!(p.next_target(), Some((0, 0)));
        p.observe((1, 0), &passable); // not a switch -> no press
        assert_eq!(p.statues, vec![(2, 0)]);
        p.observe((0, 0), &passable); // back onto the switch -> press
        assert_eq!(p.statues, vec![(3, 0)]);
        assert!(p.solved);
        assert_eq!(p.next_target(), None);
    }

    #[test]
    fn from_map_json_parses_rotating_tiles() {
        let v = serde_json::json!({
            "rotating_tiles": {
                "tiles": [[1, 1, 0, 0], [2, 1, 1, 1]],
                "switches": [[0, 1, 0]],
                "warp_pairs": [[3, 0, 3, 2]],
                "statues": [[1, 1]]
            }
        });
        let p = RotatingPuzzle::from_map_json(&v, "TEST").expect("parsed");
        assert_eq!(p.tiles.len(), 2);
        assert_eq!(p.switches, vec![((0, 1), 0)]);
        assert_eq!(p.warps.get(&(3, 0)), Some(&(3, 2)));
        assert_eq!(p.statues, vec![(1, 1)]);
        assert!(RotatingPuzzle::from_map_json(&serde_json::json!({}), "X").is_none());
    }

    #[test]
    fn from_map_json_rejects_tile_range_without_switches() {
        // Sootopolis Gym 1F's ice metatiles fall in the same 0x250.. range and
        // the builder emits a rotating_tiles block with no switches.
        let v = serde_json::json!({
            "rotating_tiles": {
                "tiles": [[1, 1, 0, 0]],
                "switches": [],
                "warp_pairs": [],
                "statues": [],
                "leaders": [],
                "blockers": []
            }
        });
        assert!(RotatingPuzzle::from_map_json(&v, "SOOTOPOLISGYM1F").is_none());
    }

    #[test]
    fn blocked_switches_for_plan_excludes_target_and_player_tile() {
        let mut p = tiny();
        p.switches = vec![((0, 0), 0), ((4, 0), 1), ((5, 0), 2)];
        p.plan = vec![((4, 0), 1), ((4, 0), 1)];
        p.plan_idx = 0;
        // The plan target itself stays walkable.
        assert_eq!(p.blocked_switches_for_plan((0, 0)), vec![(5, 0)]);
        // Standing on the target (same-switch press): every other switch is blocked.
        assert_eq!(p.blocked_switches_for_plan((4, 0)), vec![(0, 0), (5, 0)]);
        // Solved: no pending target, every switch except the player tile is blocked.
        p.solved = true;
        assert_eq!(p.blocked_switches_for_plan((0, 0)), vec![(4, 0), (5, 0)]);
    }
}
