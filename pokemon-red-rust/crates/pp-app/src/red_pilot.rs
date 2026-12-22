//! State-only Pokemon Red harness loop.
//!
//! The Emerald vision/JEV models are trained on 240x160 GBA frames and are not
//! valid on 160x144 Red frames, so this loop never loads `PilotModels`. It
//! consumes structured state (`/state`, including the on-screen text rows added
//! by `tools/red_fast_server.py`) and the server-side milestone tracker.
//!
//! Layers: battle/menu/dialog guards first, then recovery, training and the
//! story step from `red_world`. No map, NPC or item name appears in this file.

use crate::red_data::red_location_key;
use crate::red_world::{delta, load_guide, missing_goods, stock_of, Hop, Live, Node, StoryStep, World, DIRS};
use anyhow::Result;
use pp_bridge::ContinualHarnessClient;
use pp_types::Button;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const MOVE_HOLD: u32 = 16;
const MOVE_RELEASE: u32 = 12;
const BTN_HOLD: u32 = 8;
const BTN_RELEASE: u32 = 12;
const QUEUE_WAIT_MS: u64 = 45_000;
/// Consecutive walking tiles queued per decision when nothing can interrupt.
const MAX_STRIDE: usize = 4;
/// Refusals before an edge counts as blocked, and for how many steps it does.
const REFUSALS_TO_BLOCK: u32 = 3;
const BLOCK_STEPS: u64 = 24;
/// Overworld HP fraction below which the pilot goes to heal.
const HEAL_BELOW: f64 = 0.4;
/// Wild battles are abandoned below this HP fraction.
const FLEE_BELOW: f64 = 0.25;
/// Presses queued to run through battle text in one decision.
const TEXT_BURST: usize = 8;
/// Waits queued after a map change, while the position still lags the map.
const SETTLE_WAITS: usize = 5;
/// Heal below `TOP_UP_BELOW` when a nurse is at most this many tiles away.
const TOP_UP_BELOW: f64 = 0.8;
const TOP_UP_REACH: usize = 40;
/// Opens the locked doors drawn as `G`.
const DOOR_KEY: &str = "CARD KEY";
/// Field moves cannot be forgotten in this generation.
const FIELD_MOVES: [&str; 5] = ["CUT", "FLY", "SURF", "STRENGTH", "FLASH"];
/// Pushes on one warp tile before it is taken for a dud.
const WARP_LIMIT: u32 = 12;
/// Trainer battles: HP fraction below which medicine is used.
const MEDICINE_BELOW: f64 = 0.35;
const GRASS_COST: u32 = 6;

/// Text rows of the visible screen (18 rows of 20 glyphs), cursor included.
#[derive(Debug, Clone, Default)]
pub struct Screen(Vec<Vec<char>>);

impl Screen {
    pub fn from_state(st: &Value) -> Self {
        let rows = st["game"]["screen"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
        Self(rows.iter().map(|r| r.as_str().unwrap_or("").chars().collect()).collect())
    }
    fn at(&self, row: usize, col: usize) -> char {
        self.0.get(row).and_then(|r| r.get(col)).copied().unwrap_or(' ')
    }
    pub fn has_text_box(&self) -> bool {
        (self.at(12, 0), self.at(12, 19), self.at(17, 0), self.at(17, 19)) == ('┌', '┐', '└', '┘')
    }
    fn text(&self) -> String {
        self.0.iter().map(|r| r.iter().collect::<String>()).collect::<Vec<_>>().join("\n")
    }
    pub fn has(&self, needle: &str) -> bool {
        self.text().contains(needle)
    }
    /// (row, col) of the active menu cursor.
    pub fn cursor(&self) -> Option<(usize, usize)> {
        self.0.iter().enumerate().find_map(|(y, r)| r.iter().position(|c| *c == '▶').map(|x| (y, x)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleIntent {
    Fight,
    Flee,
    /// Use this bag item on the active Pokemon.
    Heal(&'static str),
}

/// Restoring items worth a turn, best first.
const MEDICINE: [&str; 4] = ["FULL RESTORE", "MAX POTION", "HYPER POTION", "SUPER POTION"];

fn medicine(st: &Value) -> Option<&'static str> {
    MEDICINE.into_iter().find(|m| stock_of(st, m) > 0)
}

fn hp_fraction(mon: &Value) -> f64 {
    mon["current_hp"].as_f64().unwrap_or(0.0) / mon["max_hp"].as_f64().unwrap_or(1.0).max(1.0)
}

fn foe_is_out(st: &Value) -> bool {
    st["game"]["battle_info"]["opponent_pokemon"]["current_hp"].as_i64() == Some(0)
}

fn party(st: &Value) -> &[Value] {
    st["game"]["party"].as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

/// Repeat `minus`/`plus` to move a menu cursor from `from` to `to`.
fn shift(from: usize, to: usize, minus: Button, plus: Button) -> Vec<Button> {
    if from > to {
        vec![minus; from - to]
    } else {
        vec![plus; to - from]
    }
}

/// Index of the move to use, if any deals damage: the most plentiful one that
/// surely finishes the foe, else the most damaging.
pub fn best_move(world: &World, me: &Value, foe: &Value) -> Option<usize> {
    let pp = |i: usize| me["move_pp"][i].as_i64().unwrap_or(0);
    let value = |i: usize| world.move_value(me["moves"][i].as_str().unwrap_or(""), me, foe);
    let hp = foe["current_hp"].as_f64().unwrap_or(f64::MAX);
    let finishes = |i: &usize| {
        let mv = me["moves"][*i].as_str().unwrap_or("");
        pp(*i) > 0 && hp > 0.0 && world.sure_damage(mv, me, foe) >= hp && world.is_reliable(mv)
    };
    if let Some(i) = (0..4).filter(finishes).max_by_key(|i| (pp(*i), usize::MAX - i)) {
        return Some(i);
    }
    (0..4).filter(|i| pp(*i) > 0 && value(*i) > 0.0).max_by(|a, b| value(*a).total_cmp(&value(*b)).then(b.cmp(a)))
}

/// Answer to a YES/NO box, or `None` when no such box is open.
pub fn yes_no_answer(screen: &Screen) -> Option<Button> {
    if !(screen.has("YES") && screen.has("NO")) || screen.cursor().is_none() {
        return None;
    }
    // Naming, optional switches and overwriting a move are declined.
    let declined = ["nickname", "change POK", "older move", "make room"];
    Some(if declined.iter().any(|t| screen.has(t)) { Button::B } else { Button::A })
}

/// One press towards the menu entry whose row contains `label`, or A on it.
/// Looks below when the entry is not visible yet.
pub fn pick(screen: &Screen, label: &str) -> Vec<Button> {
    let Some((row, col)) = screen.cursor() else { return vec![Button::A] };
    let hit = |y: &usize| screen.0[*y].iter().skip(col + 1).collect::<String>().trim_start().starts_with(label);
    match (0..screen.0.len()).find(hit) {
        Some(y) if y == row => vec![Button::A],
        Some(y) if y < row => vec![Button::Up],
        _ => vec![Button::Down],
    }
}

/// Handle the "learn a new move" conversation. `None` when it is not on screen.
pub fn learn_buttons(world: &World, screen: &Screen, mon: &Value, forced: Option<&str>) -> Option<Vec<Button>> {
    let moves: Vec<&str> =
        (0..4).filter_map(|i| mon["moves"][i].as_str()).filter(|m| *m != "NONE").collect();
    let worth = |m: &str| world.base_value(m, &mon["types"]);
    let worst = moves
        .iter()
        .copied()
        .filter(|m| !FIELD_MOVES.contains(m))
        .min_by(|a, b| worth(a).total_cmp(&worth(b)));
    let victim = forced.filter(|f| moves.contains(f)).or(worst)?;
    if screen.has("forgotten") || screen.has("Which move") {
        return Some(pick(screen, victim));
    }
    if screen.has("make room") && screen.has("YES") {
        // "move to make room / for SLASH?"
        let line = screen.0.get(16)?.iter().filter(|c| **c != '│').collect::<String>();
        let line = line.trim().trim_end_matches('?');
        let new = line.strip_prefix("for ").unwrap_or(line);
        let better = worth(new) > worth(victim);
        return Some(vec![if forced.is_some() || better { Button::A } else { Button::B }]);
    }
    None
}

/// Buttons for the current battle screen.
pub fn battle_buttons(world: &World, screen: &Screen, st: &Value, intent: BattleIntent) -> Vec<Button> {
    let me = &st["game"]["active_mon"];
    let foe = &st["game"]["battle_info"]["opponent_pokemon"];
    if let Some(b) = learn_buttons(world, screen, me, None) {
        return b;
    }
    if let Some(b) = yes_no_answer(screen) {
        return vec![b];
    }
    let choice = best_move(world, me, foe);
    let Some((row, _)) = screen.cursor() else {
        if screen.has("Use item on") || screen.has("CANCEL") || matches!(intent, BattleIntent::Heal(_)) && !screen.has_text_box() {
            return vec![Button::Wait; 2]; // a menu is still being drawn
        }
        if foe["current_hp"].as_i64() == Some(0) {
            // Rewards follow, then maybe an evolution, which B would cancel.
            // Trainers may ask about switching: one press at a time there.
            let wild = st["game"]["battle_info"]["battle_type"].as_str() == Some("wild");
            return vec![Button::A; if wild || party(st).len() < 2 { 3 } else { 1 }];
        }
        // Plain text. B only advances it: at the battle menu it does nothing.
        return vec![Button::B; TEXT_BURST];
    };
    if screen.has("TYPE/") || screen.has("disabled!") {
        // Move list: rows 13..=16 hold moves 1..=4.
        let have = (0..4).find(|i| me["move_pp"][*i].as_i64().unwrap_or(0) > 0).unwrap_or(0);
        let mut out = shift(row.saturating_sub(13), choice.unwrap_or(have), Button::Up, Button::Down);
        out.push(Button::A);
        return out;
    }
    if screen.has("FIGHT") && screen.has("RUN") {
        return match intent {
            BattleIntent::Fight => vec![Button::Up, Button::Left, Button::A],
            BattleIntent::Flee => vec![Button::Down, Button::Right, Button::A],
            BattleIntent::Heal(_) => vec![Button::Down, Button::Left, Button::A],
        };
    }
    if let BattleIntent::Heal(item) = intent {
        if screen.has("Use item on") {
            let name = me["species"].as_str().unwrap_or("");
            let slot = party(st).iter().position(|p| p["species_name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)));
            let mut out = shift(row / 2, slot.unwrap_or(0), Button::Up, Button::Down);
            out.push(Button::A);
            return out;
        }
        return pick(screen, item);
    }
    if screen.has("BAIT") {
        return vec![Button::Down, Button::Right, Button::A]; // safari: just run
    }
    if screen.has("SWITCH") && screen.has("CANCEL") {
        return vec![Button::A];
    }
    if screen.has("Bring out") {
        // Party list: two rows per member, first HP bar on row 1.
        let alive = party(st).iter().position(|p| p["current_hp"].as_i64().unwrap_or(0) > 0).unwrap_or(0);
        let mut out = shift(row / 2, alive, Button::Up, Button::Down);
        out.push(Button::A);
        return out;
    }
    vec![Button::B]
}

/// Directions to try while standing on a warp tile that did not fire: out of
/// the map first, then into every wall. Gen 1 door mats need that push.
pub fn warp_pushes(world: &World, at: Node) -> Vec<Button> {
    let m = &world.maps[at.0];
    let cell = |b: Button| m.cell(at.1 + delta(b).0, at.2 + delta(b).1);
    let mut out: Vec<Button> = DIRS.into_iter().filter(|b| cell(*b).is_none()).collect();
    out.extend(DIRS.into_iter().filter(|b| cell(*b).is_some_and(|c| !crate::red_world::walkable(c))));
    out.extend(DIRS.into_iter().filter(|b| cell(*b).is_some_and(crate::red_world::walkable)));
    out
}

/// Parse `GET /milestones` into the set of completed milestone names.
pub fn parse_completed_milestones(v: &Value) -> HashSet<String> {
    v["milestones"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter(|m| m["completed"].as_bool().unwrap_or(false))
        .filter_map(|m| m["name"].as_str().or_else(|| m["id"].as_str()).map(str::to_string))
        .collect()
}

fn is_champion_from_state(st: &Value) -> bool {
    st["game"]["progress_context"]["is_champion"].as_bool().unwrap_or(false)
}

/// A start-menu errand that spans several steps.
#[derive(Debug, Clone, PartialEq, Eq)]
enum MenuTask {
    /// Teach the move in this item, forgetting the named move if needed.
    Teach(String, String),
    /// Use a field move on the faced tile.
    Field(String, Node),
    /// Use an item from the bag.
    Use(String),
}

/// Steps after which a menu errand is abandoned.
const MENU_LIMIT: u32 = 60;

pub struct RedPilot<'a> {
    pub client: &'a ContinualHarnessClient,
    pub steps: u64,
    pub battles_seen: u64,
    pub total_frames: u64,
    pub last_location: String,
    pub last_badges: Vec<String>,
    pub last_is_champion: bool,

    world: World,
    guide: Vec<StoryStep>,
    guide_at: usize,
    healing: bool,
    /// The current defeat has been handled.
    lost: bool,
    /// A nurse was visited during the current step.
    rested: bool,
    was_in_battle: bool,
    disabled: Option<usize>,
    /// Last attempted edge, to notice moves the game refused.
    tried: Option<(Node, Button)>,
    refusals: u32,
    blocked: HashMap<(Node, Button), u64>,
    warp_tries: usize,
    last_warp: Option<Node>,
    warp_fails: u32,
    dead_warps: HashSet<Node>,
    /// Map on which STRENGTH is active.
    strong_on: Option<usize>,
    last_lever: Option<Node>,
    levers_used: HashSet<Node>,
    /// Consecutive looks at which a sprite was missing from its spot.
    misses: HashMap<usize, u32>,
    lift: Option<(usize, usize)>,
    /// Per visited map, where each standing sprite was last known to be;
    /// `None` once its spot was seen empty.
    standing: HashMap<usize, HashMap<usize, Option<(i32, i32)>>>,
    /// Live tile differences per visited map.
    changed: HashMap<usize, HashMap<(i32, i32), bool>>,
    /// Trees cleared during the current map visit.
    cleared: HashSet<Node>,
    /// The current step's conversation was started / has been seen.
    asked: bool,
    talked: bool,
    seen: bool,
    /// Search order for the current step's hidden switch, next one first.
    search: Vec<(i32, i32)>,
    searched: Option<(i32, i32)>,
    last_pos: (i64, i64),
    surfing: bool,
    facing: Option<Button>,
    menu: Option<MenuTask>,
    menu_steps: u32,
    /// `RED_TRACE=1` prints every decision.
    trace: bool,
}

impl<'a> RedPilot<'a> {
    pub fn new(client: &'a ContinualHarnessClient, repo: &Path) -> Result<Self> {
        let mut world = World::load(repo)?;
        let guide = load_guide(repo, &mut world)?;
        Ok(Self {
            client,
            steps: 0,
            battles_seen: 0,
            total_frames: 0,
            last_location: String::new(),
            last_badges: Vec::new(),
            last_is_champion: false,
            world,
            guide,
            guide_at: 0,
            healing: false,
            lost: false,
            rested: false,
            was_in_battle: false,
            disabled: None,
            tried: None,
            refusals: 0,
            blocked: HashMap::new(),
            warp_tries: 0,
            last_warp: None,
            warp_fails: 0,
            dead_warps: HashSet::new(),
            strong_on: None,
            last_lever: None,
            levers_used: HashSet::new(),
            misses: HashMap::new(),
            lift: None,
            standing: HashMap::new(),
            changed: HashMap::new(),
            cleared: HashSet::new(),
            asked: false,
            talked: false,
            seen: false,
            search: Vec::new(),
            searched: None,
            last_pos: (0, 0),
            surfing: false,
            facing: None,
            menu: None,
            menu_steps: 0,
            trace: std::env::var_os("RED_TRACE").is_some(),
        })
    }

    /// Start at guide step `id`: a split that begins mid-story must not redo
    /// steps whose end conditions no longer hold.
    pub fn start_guide_at(&mut self, id: &str) -> Result<()> {
        self.guide_at = self
            .guide
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| anyhow::anyhow!("unknown guide step {id}"))?;
        Ok(())
    }

    pub fn completed_set(&self) -> Result<HashSet<String>> {
        Ok(parse_completed_milestones(&self.client.get_milestones()?))
    }

    fn send(&mut self, buttons: &[Button], source: &str) -> Result<()> {
        if self.trace {
            println!("[RED] {} {} {:?} {source} {buttons:?}", self.steps, self.last_location, self.last_pos);
        }
        let walking = source == "red_pilot_move";
        let (hold, release) = if walking { (MOVE_HOLD, MOVE_RELEASE) } else { (BTN_HOLD, BTN_RELEASE) };
        self.client.post_action_timed(buttons, source, Some("fast"), Some(hold), Some(release))?;
        let frames = buttons.len() as u64 * u64::from(hold + release);
        self.client.wait_queue_empty_hint(QUEUE_WAIT_MS, frames)?;
        self.total_frames += frames;
        Ok(())
    }

    fn note_state(&mut self, st: &Value) {
        let xy = |k: &str| st["player"]["position"][k].as_i64().unwrap_or(0);
        self.last_pos = (xy("x"), xy("y"));
        self.surfing = st["game"]["surfing"].as_bool().unwrap_or(false);
        self.facing = match st["player"]["facing"].as_str() {
            Some("up") => Some(Button::Up),
            Some("down") => Some(Button::Down),
            Some("left") => Some(Button::Left),
            Some("right") => Some(Button::Right),
            _ => None,
        };
        if let Some(loc) = st["player"]["location"].as_str().map(str::trim).filter(|l| !l.is_empty()) {
            self.last_location = loc.to_string();
        }
        if let Some(arr) = st["game"]["badges"].as_array() {
            self.last_badges = arr.iter().filter_map(|b| b.as_str().map(str::to_string)).collect();
        }
        self.last_is_champion = is_champion_from_state(st);
    }

    /// Level the lead should reach for the current story step.
    fn train_target(&self) -> i64 {
        self.guide.get(self.guide_at).map_or(0, |s| s.train_to)
    }

    fn battle_step(&mut self, st: &Value, screen: &Screen) -> Result<()> {
        if self.trace && screen.has_text_box() && foe_is_out(st) {
            println!("[RED] {} text {:?}", self.steps, screen.0[12..18].iter().map(|r| r.iter().collect::<String>()).collect::<Vec<_>>());
        }
        if !self.was_in_battle {
            self.battles_seen += 1;
        }
        self.was_in_battle = true;
        self.tried = None;
        let me = &st["game"]["active_mon"];
        let wild = st["game"]["battle_info"]["battle_type"].as_str() == Some("wild");
        let wants_exp = me["level"].as_i64().unwrap_or(0) < self.train_target();
        let healthy = hp_fraction(me) >= FLEE_BELOW;
        let intent = match medicine(st).filter(|_| !wild && hp_fraction(me) < MEDICINE_BELOW && !foe_is_out(st)) {
            Some(item) if hp_fraction(me) > 0.0 => BattleIntent::Heal(item),
            _ if wild && !(wants_exp && healthy) => BattleIntent::Flee,
            _ => BattleIntent::Fight,
        };
        // The move list says so when the cursor is on a disabled move.
        if let Some((row @ 13..=16, _)) = screen.cursor().filter(|_| screen.has("disabled!")) {
            self.disabled = Some(row - 13);
        }
        let mut st = st.clone();
        if let Some(i) = self.disabled {
            st["game"]["active_mon"]["move_pp"][i] = Value::from(0);
        }
        let buttons = battle_buttons(&self.world, screen, &st, intent);
        self.send(&buttons, "red_pilot_battle")
    }

    /// Remember a refused edge; NPCs and scripts move on, so it expires.
    fn note_refusal(&mut self, at: Node) {
        self.blocked.retain(|_, until| *until > self.steps);
        match self.tried.take() {
            Some((from, dir)) if from == at => {
                self.refusals += 1;
                if self.refusals >= REFUSALS_TO_BLOCK {
                    self.cleared.clear(); // a tree may still stand
                    self.blocked.insert((from, dir), self.steps + BLOCK_STEPS);
                    self.refusals = 0;
                }
            }
            _ => self.refusals = 0,
        }
    }

    /// Live sprite positions by slot. Positions are derived from screen
    /// pixels, so anything outside the visible window or the map is stale.
    fn sprites(&self, st: &Value, at: Node) -> HashMap<usize, (i32, i32)> {
        let near = |p: (i32, i32)| {
            (p.0 - at.1).abs() <= 5 && (p.1 - at.2).abs() <= 4 && self.world.maps[at.0].cell(p.0, p.1).is_some()
        };
        let coord = |v: &Value| v.as_i64().unwrap_or(-1) as i32;
        st["map"]["object_events"]
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter_map(|o| Some((o["id"].as_u64()? as usize, (coord(&o["current_x"]), coord(&o["current_y"])))))
            .filter(|(_, p)| near(*p))
            .collect()
    }

    fn recall_sprites(&mut self, at: Node, sprites: &HashMap<usize, (i32, i32)>) {
        let npcs = &self.world.maps[at.0].npcs;
        let known = self.standing.entry(at.0).or_insert_with(|| {
            npcs.iter().enumerate().filter(|(_, n)| n.stays).map(|(i, n)| (i + 1, Some(n.pos))).collect()
        });
        for (slot, pos) in known.iter_mut() {
            let in_view = |p: (i32, i32)| (p.0 - at.1).abs() <= 4 && (p.1 - at.2).abs() <= 3;
            match sprites.get(slot) {
                Some(p) => {
                    *pos = Some(*p);
                    self.misses.remove(slot);
                }
                None if pos.is_some_and(in_view) => {
                    // Sprites blink out for a moment while a menu closes.
                    let n = self.misses.entry(*slot).or_insert(0);
                    *n += 1;
                    if *n >= 4 {
                        *pos = None;
                    }
                }
                None => {}
            }
        }
    }

    /// Spots and facings that talk to the sprites selected by `pick`.
    fn talk_goals(
        &self,
        here: usize,
        sprites: &HashMap<usize, (i32, i32)>,
        pick: impl Fn(usize, &crate::red_world::Npc) -> bool,
    ) -> HashMap<Node, Button> {
        let mut out = HashMap::new();
        for (map, m) in self.world.maps.iter().enumerate() {
            for (i, npc) in m.npcs.iter().enumerate().filter(|(_, n)| pick(map, n)) {
                let live = if map == here { sprites.get(&(i + 1)).copied() } else { None };
                out.extend(self.world.talk_spots(map, live.unwrap_or(npc.pos)));
            }
        }
        out
    }

    /// Nurses heal only from behind a counter.
    fn nurse_spots(&self, here: usize, sprites: &HashMap<usize, (i32, i32)>) -> HashMap<Node, Button> {
        self.talk_goals(here, sprites, |map, n| {
            let (x, y) = n.pos;
            n.sprite.ends_with("NURSE") && self.world.maps[map].cell(x, y + 1) == Some('C')
        })
    }

    fn travel(&mut self, at: Node, live: &Live, goal: impl Fn(Node) -> bool) -> Result<bool> {
        let Some(path) = self.world.route(at, live, goal) else { return Ok(false) };
        if self.trace {
            let (end, blocked) = (path.last().map(|p| p.0), self.blocked.len());
            let near: Vec<_> = live.occupied.iter().collect();
            println!("[RED] {} plan len={} end={end:?} sprites={near:?} refused={blocked}", self.steps, path.len());
        }
        if let Hop::Walk(dir) = path[0].1 {
            let to = path[0].0;
            let ch = self.world.maps[to.0].cell(to.1, to.2);
            if to.0 == at.0 && live.items.contains(&(to.1, to.2)) {
                self.send(&[dir, Button::A], "red_pilot_pick_up")?;
                return Ok(true);
            }
            if ch == Some('G') && live.changed.get(&to.0).and_then(|c| c.get(&(to.1, to.2))) == Some(&false) {
                self.send(&[dir, Button::A], "red_pilot_unlock")?;
                return Ok(true);
            }
            let mv = match ch {
                Some('t') if !self.cleared.contains(&to) => "CUT",
                Some('W') if !self.surfing => "SURF",
                _ => "",
            };
            if !mv.is_empty() {
                if self.facing != Some(dir) {
                    self.send(&[dir], "red_pilot_face")?;
                } else {
                    self.menu = Some(MenuTask::Field(mv.to_string(), to));
                }
                return Ok(true);
            }
        }
        let Hop::Walk(first) = path[0].1 else {
            let pushes = warp_pushes(&self.world, at);
            let dir = pushes[self.warp_tries % pushes.len()];
            self.warp_tries += 1;
            if self.last_warp != Some(at) {
                (self.last_warp, self.warp_fails) = (Some(at), 0);
            }
            self.warp_fails += 1;
            if self.warp_fails > WARP_LIMIT {
                self.dead_warps.insert(at);
            }
            self.send(&[dir], "red_pilot_move")?;
            return Ok(true);
        };
        self.warp_tries = 0;
        let mut run = vec![first];
        // Queue several tiles only where no encounter, warp or map edge follows.
        for pair in path.windows(2).take(MAX_STRIDE - 1) {
            let ((node, _), (next, hop)) = (pair[0], pair[1]);
            if live.items.contains(&(next.1, next.2)) {
                break;
            }
            let plain = node.0 == at.0 && matches!((self.world.maps[node.0].cell(node.1, node.2), live.grass_cost), (Some('.'), _) | (Some('~'), 0));
            match hop {
                Hop::Walk(dir) if plain && self.refusals == 0 => run.push(dir),
                _ => break,
            }
        }
        self.tried = Some((at, first));
        // A spinner or ledge carries the player several tiles.
        let far = path[0].0 .0 == at.0 && (path[0].0 .1 - at.1).abs() + (path[0].0 .2 - at.2).abs() != 1;
        if far {
            run.truncate(1);
        }
        self.send(&run, "red_pilot_move")?;
        if far {
            self.send(&[Button::Wait; 6], "red_pilot_slide")?;
        }
        Ok(true)
    }

    fn talk(&mut self, at: Node, live: &Live, spots: &HashMap<Node, Button>) -> Result<bool> {
        if let Some(face) = spots.get(&at) {
            self.asked = true;
            self.send(&[*face, Button::A], "red_pilot_interact")?;
            return Ok(true);
        }
        self.travel(at, live, |n| spots.contains_key(&n))
    }

    /// Move the step's boulder towards its tile, one push per call.
    fn push_boulder(&mut self, st: &Value, at: Node, live: &Live, step: &StoryStep) -> Result<bool> {
        let slot = self.world.maps[at.0].npcs.iter().position(|n| n.text == step.push).map(|i| i + 1);
        let Some(Some(from)) = slot.and_then(|s| self.standing[&at.0].get(&s).copied()) else {
            self.talked = true; // it fell through a hole
            return Ok(true);
        };
        if self.misses.contains_key(&slot.unwrap_or(0)) {
            return self.send(&[Button::Wait; 2], "red_pilot_look").map(|()| true);
        }
        if from == step.onto {
            self.talked = true;
            return Ok(true);
        }
        if self.strong_on != Some(at.0) {
            self.strong_on = Some(at.0);
            self.menu = Some(MenuTask::Field("STRENGTH".to_string(), at));
            return Ok(self.knower(st, "STRENGTH").is_some());
        }
        let Some(plan) = self.world.boulder_plan(at, from, step.onto, live) else { return Ok(false) };
        let (push, walk) = plan.split_last().map(|(p, w)| (*p, w.to_vec())).unwrap_or((Button::Wait, vec![]));
        if !walk.is_empty() {
            self.tried = Some((at, walk[0]));
            let n = walk.len().min(MAX_STRIDE);
            self.send(&walk[..n], "red_pilot_move")?;
        } else {
            // The first press only leans on the boulder.
            self.send(&[push, push, Button::Wait, Button::Wait], "red_pilot_push")?;
        }
        Ok(true)
    }

    fn overworld_step(&mut self, st: &Value) -> Result<bool> {
        let key = red_location_key(&self.last_location);
        while self.guide.get(self.guide_at).is_some_and(|s| s.is_done(&key, st, self.talked, self.seen)) {
            (self.asked, self.talked, self.seen) = (false, false, false);
            self.search.clear();
            self.levers_used.clear();
            self.rested = false;
            println!("[RED] step={} done={} at={key}", self.steps, self.guide[self.guide_at].id);
            self.guide_at += 1;
        }
        let Some(here) = self.world.find(&key) else { return Ok(false) };
        let xy = |k: &str| st["player"]["position"][k].as_i64().unwrap_or(0) as i32;
        let at: Node = (here, xy("x"), xy("y"));
        self.note_refusal(at);

        let sprites = self.sprites(st, at);
        self.recall_sprites(at, &sprites);
        let tiles = st["map"]["changed_tiles"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
        let tile = |c: &Value| Some(((c[0].as_i64()? as i32, c[1].as_i64()? as i32), c[2].as_bool()?));
        self.changed.insert(here, tiles.iter().filter_map(tile).collect());
        let lead = party(st).first().cloned().unwrap_or(Value::Null);
        let hp = hp_fraction(&lead);
        let step = self.guide.get(self.guide_at).cloned().unwrap_or_default();
        let training = step.train_first && lead["level"].as_i64().unwrap_or(0) < step.train_to;
        let npcs = &self.world.maps[here].npcs;
        let is_item = |slot: &usize| npcs.get(slot - 1).is_some_and(|n| n.sprite.ends_with("POKE_BALL"));
        let balls: Vec<usize> = (1..=npcs.len()).filter(is_item).collect();
        let solid = |pos: &dyn Fn(usize) -> Option<(i32, i32)>| -> HashSet<(i32, i32)> {
            (1..16).filter(|slot| !balls.contains(slot)).filter_map(pos).collect()
        };
        let live = Live {
            occupied: solid(&|slot| sprites.get(&slot).copied()),
            remembered: solid(&|slot| self.standing[&here].get(&slot).copied().flatten()),
            items: balls.iter().filter_map(|slot| sprites.get(slot).copied()).collect(),
            blocked: self.blocked.keys().copied().collect(),
            changed: self.changed.clone(),
            lift: self.lift,
            dead_warps: self.dead_warps.clone(),
            avoid: (0..self.world.maps.len())
                .filter(|m| self.world.maps[*m].lift && self.world.find(&step.goto) != Some(*m))
                .chain(step.avoid.iter().filter_map(|k| self.world.find(k)))
                .collect(),
            can_cut: self.knower(st, "CUT").is_some() && self.last_badges.iter().any(|b| b == "Cascade"),
            can_unlock: st["game"]["items"]
                .as_array()
                .is_some_and(|a| a.iter().any(|i| i["name"].as_str() == Some(DOOR_KEY))),
            can_surf: self.knower(st, "SURF").is_some() && self.last_badges.iter().any(|b| b == "Soul"),
            grass_cost: if training { 0 } else { GRASS_COST },
        };

        // Recovery: any nurse in the world will do; the planner finds the nearest.
        let has_pp = (0..4).any(|i| {
            lead["move_pp"][i].as_i64().unwrap_or(0) > 0
                && self.world.move_value(lead["moves"][i].as_str().unwrap_or(""), &lead, &Value::Null) > 0.0
        });
        if step.no_nurse {
            self.healing = false;
            if let Some(item) = medicine(st).filter(|_| hp < TOP_UP_BELOW - 0.2) {
                self.menu = Some(MenuTask::Use(item.to_string()));
                return Ok(true);
            }
        } else if !lead.is_null() && (hp < HEAL_BELOW || !has_pp) {
            self.healing = true;
        } else if step.rest_first && !self.rested {
            self.healing = true;
        } else if hp >= 1.0 {
            self.healing = false;
        } else if !self.healing && hp < TOP_UP_BELOW {
            let nurses = self.nurse_spots(here, &sprites);
            let way = self.world.route(at, &live, |n| nurses.contains_key(&n));
            self.healing = way.is_some_and(|p| p.len() <= TOP_UP_REACH);
        }
        if self.healing {
            let nurses = self.nurse_spots(here, &sprites);
            let asked = self.asked;
            let going = self.talk(at, &live, &nurses)?;
            self.asked = asked; // not the story conversation
            if going || self.pull_lever(at, &live, &step)? {
                return Ok(true);
            }
        }
        if !step.teach.is_empty() {
            self.menu = Some(MenuTask::Teach(step.teach.clone(), step.forget.clone()));
            return Ok(true);
        }
        if let Some(cave) = self.world.find(&step.train_in).filter(|_| training) {
            // Pace four tiles at a time: every cave step can meet something.
            let far = |n: Node| here != cave || (n.1 - at.1).abs() + (n.2 - at.2).abs() >= MAX_STRIDE as i32;
            if self.travel(at, &live, |n| n.0 == cave && far(n))? {
                return Ok(true);
            }
        } else if training {
            let grass: HashSet<Node> = self.world.grass_tiles();
            let far = |n: Node| n.0 != at.0 || (n.1 - at.1).abs() + (n.2 - at.2).abs() >= 3;
            if self.travel(at, &live, |n| grass.contains(&n) && far(n))? {
                return Ok(true);
            }
        }
        let Some(target) = self.world.find(&step.goto) else { return Ok(false) };
        if here == target && !step.talk.is_empty() {
            // Someone who left after a scripted meeting has been dealt with.
            let slot = self.world.maps[here].npcs.iter().position(|n| n.text == step.talk).map(|i| i + 1);
            if slot.is_some_and(|s| self.standing[&here].get(&s) == Some(&None)) {
                self.talked = true;
            }
        }
        if !step.push.is_empty() && here == target {
            return self.push_boulder(st, at, &live, &step);
        }
        if let Some(glyph) = step.search.filter(|_| here == target) {
            if self.search.is_empty() {
                self.search = self.world.cells(target, glyph);
            }
            while let Some(&tile) = self.search.first() {
                let spots: HashMap<Node, Button> = self.world.talk_spots(target, tile).into_iter().collect();
                if spots.contains_key(&at) {
                    self.search.remove(0);
                    self.searched = Some(tile);
                }
                if self.talk(at, &live, &spots)? {
                    return Ok(true);
                }
                self.search.remove(0); // out of reach
            }
        }
        if let Some(spot) = step.at {
            let goal = (target, spot.0, spot.1);
            if at == goal && !step.item.is_empty() {
                self.menu = Some(MenuTask::Use(step.item.clone()));
                return Ok(true);
            }
            if self.travel(at, &live, |n| n == goal)? {
                return Ok(true);
            }
        }
        if let Some(tile) = step.press {
            let spots: HashMap<Node, Button> = self.world.talk_spots(target, tile).into_iter().collect();
            if self.talk(at, &live, &spots)? {
                return Ok(true);
            }
        }
        if !step.talk.is_empty() {
            let spots = self.talk_goals(here, &sprites, |m, n| m == target && n.text == step.talk);
            if self.talk(at, &live, &spots)? {
                return Ok(true);
            }
        }
        if here == target && self.pull_lever(at, &live, &step)? {
            return Ok(true);
        }
        Ok(self.travel(at, &live, |n| n.0 == target)? || self.pull_lever(at, &live, &step)?)
    }

    /// Walled off: throw the nearest reachable switch of this step, then look
    /// at the doors anew.
    fn pull_lever(&mut self, at: Node, live: &Live, step: &StoryStep) -> Result<bool> {
        let mut levers: HashMap<Node, Button> = HashMap::new();
        for (map, x, y) in &step.switches {
            levers.extend(self.world.find(map).map(|m| self.world.talk_spots(m, (*x, *y))).unwrap_or_default());
        }
        levers.retain(|_, face| *face == Button::Up); // statues answer from below only
        // Another lever than the last one first: they undo each other.
        let mut others = levers.clone();
        others.retain(|spot, _| self.last_lever != Some(*spot));
        let mut untried = levers.clone();
        untried.retain(|spot, _| !self.levers_used.contains(spot));
        for choice in [untried, others, levers] {
            let pulled = choice.contains_key(&at);
            if !choice.is_empty() && self.talk(at, live, &choice)? {
                (self.asked, self.talked) = (false, false);
                if pulled {
                    self.changed.clear();
                    self.last_lever = Some(at);
                    self.levers_used.insert(at);
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Party slot that knows `mv`.
    fn knower(&self, st: &Value, mv: &str) -> Option<usize> {
        party(st).iter().position(|p| (0..4).any(|i| p["moves"][i].as_str() == Some(mv)))
    }

    /// Drive the start menu for the pending task, one press per step.
    fn menu_step(&mut self, st: &Value, screen: &Screen) -> Result<()> {
        let Some(task) = self.menu.clone() else { return Ok(()) };
        self.menu_steps += 1;
        if self.menu_steps > MENU_LIMIT {
            println!("[RED] step={} menu task gave up: {task:?}", self.steps);
            (self.menu, self.menu_steps) = (None, 0);
            return self.send(&[Button::B; 4], "red_pilot_close_menu");
        }
        let start_menu = screen.has("SAVE") && screen.has("EXIT");
        let buttons = match &task {
            MenuTask::Teach(item, forget) => {
                let lead = party(st).first().cloned().unwrap_or(Value::Null);
                if self.guide.get(self.guide_at).is_some_and(|s| s.is_done("", st, false, false)) {
                    (self.menu, self.menu_steps) = (None, 0);
                    vec![Button::B; 4]
                } else if let Some(b) = learn_buttons(&self.world, screen, &lead, Some(forget)) {
                    b
                } else if yes_no_answer(screen).is_some() {
                    vec![Button::A]
                } else if screen.has("TOSS") {
                    pick(screen, "USE")
                } else if screen.has("ABLE") {
                    let row = (0..18).find(|y| {
                        let r: String = screen.0[*y].iter().collect();
                        r.contains("ABLE") && !r.contains("NOT ABLE")
                    });
                    match (screen.cursor(), row) {
                        (Some((at, _)), Some(to)) if to / 2 > at / 2 => vec![Button::Down],
                        _ => vec![Button::A],
                    }
                } else if start_menu {
                    pick(screen, "ITEM")
                } else if screen.cursor().is_some() {
                    pick(screen, item)
                } else if screen.has_text_box() {
                    vec![Button::A]
                } else {
                    vec![Button::Start]
                }
            }
            MenuTask::Use(item) => {
                if start_menu {
                    pick(screen, "ITEM")
                } else if screen.has("TOSS") {
                    let b = pick(screen, "USE");
                    if b == [Button::A] {
                        (self.menu, self.menu_steps) = (None, 0);
                    }
                    b
                } else if screen.cursor().is_some() {
                    pick(screen, item)
                } else {
                    vec![Button::Start]
                }
            }
            MenuTask::Field(mv, tile) => {
                let slot = self.knower(st, mv).unwrap_or(0);
                if start_menu {
                    pick(screen, "POKéMON")
                } else if screen.has(mv) && screen.has("STATS") {
                    let b = pick(screen, mv);
                    if b == [Button::A] {
                        self.cleared.insert(*tile);
                        (self.menu, self.menu_steps) = (None, 0);
                    }
                    b
                } else if let Some((row, _)) = screen.cursor() {
                    let mut b = shift(row / 2, slot, Button::Up, Button::Down);
                    b.push(Button::A);
                    b
                } else {
                    vec![Button::Start]
                }
            }
        };
        self.send(&buttons, "red_pilot_menu")
    }

    /// Go back to where the story should resume after a defeat.
    fn note_loss(&mut self) {
        self.lost = true;
        let back = self.guide.get(self.guide_at).map(|s| s.on_loss.clone()).unwrap_or_default();
        if let Some(i) = self.guide.iter().position(|s| s.id == back) {
            self.guide_at = i;
        }
        println!("[RED] step={} lost, back to {}", self.steps, self.guide.get(self.guide_at).map_or("", |s| &s.id));
        (self.asked, self.talked, self.rested) = (false, false, false);
    }

    /// Execute one state-only control step.
    pub fn step_once(&mut self) -> Result<()> {
        self.steps += 1;
        let mut st = self.client.get_state()?;
        let came_from = self.last_location.clone();
        self.note_state(&st);
        if !came_from.is_empty() && came_from != self.last_location {
            // The map id changes a few frames before the coordinates do.
            self.cleared.clear();
            self.last_warp = None;
            self.strong_on = None;
            self.misses.clear();
            if let Some(map) = self.world.find(&red_location_key(&self.last_location)) {
                self.standing.remove(&map); // sprites are set up anew
            }
            self.send(&[Button::Wait; SETTLE_WAITS], "red_pilot_settle")?;
            st = self.client.get_state()?;
            self.note_state(&st);
        }
        let screen = Screen::from_state(&st);
        // A battle only ends on another map when every Pokemon fainted.
        let moved = !came_from.is_empty() && came_from != self.last_location;
        if (screen.has("blacked out") || moved && self.was_in_battle) && !self.lost {
            self.note_loss();
        }
        self.lost &= screen.has("blacked out") || st["game"]["is_in_battle"].as_bool().unwrap_or(false);
        if st["game"]["is_in_battle"].as_bool().unwrap_or(false) {
            return self.battle_step(&st, &screen);
        }
        self.was_in_battle = false;
        self.disabled = None;
        if screen.has("Use item on") {
            // The list of Pokemon follows the question by a few frames.
            let b = if screen.cursor().is_some() { Button::A } else { Button::Wait };
            return self.send(&[b], "red_pilot_use_on");
        }
        if screen.has("evolving") {
            return self.send(&[Button::Wait; SETTLE_WAITS], "red_pilot_evolve");
        }
        if self.menu.is_some() {
            return self.menu_step(&st, &screen);
        }
        let in_box = screen.has_text_box();
        self.rested |= in_box && screen.has("fighting fit");
        if self.trace && in_box {
            let line = |y: usize| screen.0[y][1..19].iter().collect::<String>();
            println!("[RED] {} text {:?} {:?}", self.steps, line(14), line(16));
        }
        let menu_step = self.guide.get(self.guide_at).is_some_and(|s| !s.choose.is_empty());
        self.talked |= self.asked && in_box && !menu_step;
        if let Some(step) = self.guide.get(self.guide_at) {
            self.seen |= step.awaited_text().is_some_and(|t| screen.has(t));
            let wanted = step.buy.iter().map(|g| ("BUY", &g.0, missing_goods(&st, g))).find(|t| t.2 > 0);
            let unwanted = Some(("SELL", &step.sell, 1)).filter(|t| stock_of(&st, t.1) > 0);
            if let Some((deal, item, count)) = wanted.or(unwanted).filter(|_| self.asked) {
                let b = match screen.cursor() {
                    Some(_) if screen.has("YES") => vec![Button::A],
                    Some(_) if screen.has("QUIT") && !screen.has(item) && !screen.has("CANCEL") => pick(&screen, deal),
                    // End of a list without the goods: the wrong list.
                    Some(_) if !screen.has(item) && screen.has("▶CANCEL") => vec![Button::B],
                    Some(_) => pick(&screen, item),
                    // The hollow cursor marks what the quantity box is for.
                    None if screen.has(&format!("▷{item}")) && screen.has("·01 ") => {
                        let mut b = vec![Button::Up; (count - 1).clamp(0, 20) as usize];
                        b.push(Button::A);
                        b
                    }
                    // Two hollow cursors: the quantity box of other goods.
                    None if screen.text().matches('▷').count() > 1 && !screen.has(&format!("▷{item}")) => vec![Button::B],
                    // A shop menu still being drawn; B would close it.
                    None if screen.has("BUY") && screen.at(16, 18) != '▼' => vec![Button::Wait; 2],
                    None if in_box => vec![Button::B],
                    None => vec![],
                };
                if !b.is_empty() {
                    return self.send(&b, "red_pilot_buy");
                }
            }
            if !step.choose.is_empty() && self.asked && screen.cursor().is_some() {
                let b = pick(&screen, &step.choose);
                self.talked |= b == [Button::A];
                if let (true, Some(from), Some(to)) =
                    (self.talked, self.world.find(&step.goto), self.world.find(&step.lift_to))
                {
                    self.lift = Some((from, to));
                }
                return self.send(&b, "red_pilot_choose");
            }
            if let (Some(glyph), Some(last), true) =
                (step.search, self.searched, in_box && !step.near_after.is_empty() && screen.has(&step.near_after))
            {
                let map = self.world.find(&step.goto).unwrap_or(0);
                let mut next = self.world.cells(map, glyph);
                next.retain(|c| (c.0 - last.0).abs() + (c.1 - last.1).abs() == 2);
                // Vary the guess: a wrong one resets the puzzle.
                let turn = self.steps as usize % next.len().max(1);
                next.rotate_left(turn);
                self.search = next;
            }
        }
        let lead = party(&st).first().cloned().unwrap_or(Value::Null);
        if let Some(b) = learn_buttons(&self.world, &screen, &lead, None) {
            return self.send(&b, "red_pilot_learn");
        }
        if let Some(b) = yes_no_answer(&screen) {
            return self.send(&[b], "red_pilot_dialog");
        }
        if screen.has_text_box() {
            self.tried = None;
            // A menu inside the box (service counters) needs A; plain text takes B,
            // which cannot start the same conversation again.
            let b = if screen.cursor().is_some() { Button::A } else { Button::B };
            // Switch hunting repeats the same prompt-free message many times.
            // So do nurses, once the treatment is over.
            let hunting = if self.healing {
                // `rested` hangs on her closing words: do not rush past them.
                let waiting = self.guide.get(self.guide_at).is_some_and(|s| s.rest_first) && !self.rested;
                hp_fraction(&lead) >= 1.0 && !waiting
            } else {
                self.guide.get(self.guide_at).is_some_and(|s| s.search.is_some())
            };
            let n = if hunting && b == Button::B { TEXT_BURST / 2 } else { 1 };
            return self.send(&vec![b; n], "red_pilot_dialog");
        }
        if screen.cursor().is_some() {
            return self.send(&[Button::B], "red_pilot_close_menu");
        }
        if self.refusals % 2 == 1 {
            // A refused move may be a full-screen picture waiting for a button.
            self.send(&[Button::B], "red_pilot_dismiss")?;
        }
        if !self.overworld_step(&st)? {
            self.send(&[Button::B, Button::Wait], "red_pilot_wait")?;
        }
        Ok(())
    }

    /// Run `step_once` until all `targets` are completed (verified through
    /// `completed_set`) or `max_iters` is reached.
    pub fn guide_finished(&self) -> bool {
        self.guide_at >= self.guide.len()
    }

    ///
    /// With `to_the_end` the story guide must be finished as well.
    pub fn run_until(&mut self, targets: &[&str], to_the_end: bool, max_iters: usize) -> Result<bool> {
        for i in 0..max_iters {
            if i % 16 == 0 {
                let done = self.completed_set()?;
                if targets.iter().all(|t| done.contains(*t)) && (!to_the_end || self.guide_finished()) {
                    return Ok(true);
                }
            }
            self.step_once()?;
        }
        let done = self.completed_set()?;
        Ok(targets.iter().all(|t| done.contains(*t)) && (!to_the_end || self.guide_finished()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn screen(lines: &[(usize, &str)]) -> Screen {
        let mut rows = vec![" ".repeat(20); 18];
        for (y, l) in lines {
            rows[*y] = format!("{l:<20}");
        }
        Screen::from_state(&json!({"game": {"screen": rows}}))
    }

    fn world() -> World {
        World::from_json(&json!({
            "maps": {"A": {"tileset": 0, "grid": ["...", ".D."], "tiles": [[1,1,1],[1,1,1]], "warps": [],
                           "npcs": [], "connections": []}},
            "moves": {"SCRATCH": {"power": 40, "acc": 1.0, "type": "Normal"},
                      "GROWL": {"power": 0, "acc": 1.0, "type": "Normal"},
                      "EMBER": {"power": 40, "acc": 1.0, "type": "Fire"}},
            "type_chart": [["Normal", "Rock", 0.5], ["Fire", "Rock", 0.5]]
        }))
    }

    fn battle(pp: [i64; 4]) -> Value {
        json!({"game": {
            "active_mon": {"moves": ["SCRATCH", "GROWL", "EMBER", "NONE"], "move_pp": pp, "types": ["Fire", "Fire"],
                           "attack": 20, "special": 20, "current_hp": 9, "max_hp": 20},
            "battle_info": {"opponent_pokemon": {"types": ["Rock"], "stats": {"defense": 60, "special": 15}}},
            "party": [{"current_hp": 0}, {"current_hp": 14}]
        }})
    }

    #[test]
    fn red_pilot_reads_text_box_and_cursor() {
        let s = screen(&[(12, "┌──────────────────┐"), (14, "│▶FIGHT PM        │"), (17, "└──────────────────┘")]);
        assert!(s.has_text_box());
        assert_eq!(s.cursor(), Some((14, 1)));
        assert!(!screen(&[(3, "FIGHT")]).has_text_box());
        assert!(!Screen::from_state(&json!({})).has_text_box());
    }

    #[test]
    fn red_pilot_battle_menus() {
        let w = world();
        let st = battle([35, 40, 25, 0]);
        let main = screen(&[(14, "        │▶FIGHT PM  │"), (16, "        │ ITEM  RUN │")]);
        assert_eq!(battle_buttons(&w, &main, &st, BattleIntent::Fight), vec![Button::Up, Button::Left, Button::A]);
        assert_eq!(battle_buttons(&w, &main, &st, BattleIntent::Flee), vec![Button::Down, Button::Right, Button::A]);
        // Ember (index 2) hits the weak special stat, cursor starts on move 1.
        let moves = screen(&[(9, "│TYPE/"), (13, "    │▶SCRATCH"), (15, "    │ EMBER")]);
        assert_eq!(battle_buttons(&w, &moves, &st, BattleIntent::Fight), vec![Button::Down, Button::Down, Button::A]);
        assert_eq!(best_move(&w, &battle([35, 40, 0, 0])["game"]["active_mon"], &st["game"]["battle_info"]["opponent_pokemon"]), Some(0));
        let list = screen(&[(1, "▶CHARMANDER"), (14, "│Bring out which")]);
        assert_eq!(battle_buttons(&w, &list, &st, BattleIntent::Fight), vec![Button::Down, Button::A]);
        assert_eq!(battle_buttons(&w, &screen(&[(14, "│Foe fainted!")]), &st, BattleIntent::Fight), vec![Button::B; TEXT_BURST]);
    }

    #[test]
    fn red_pilot_learns_only_better_moves() {
        let w = world();
        let st = battle([35, 40, 25, 0]);
        let mon = &st["game"]["active_mon"];
        let ask = |mv: &str| {
            let q = format!("│for {mv}?");
            let s = screen(&[(8, "              │▶YES│"), (10, "              │ NO │"), (14, "│move to make room"), (16, &q)]);
            learn_buttons(&w, &s, mon, None)
        };
        assert_eq!(ask("EMBER"), Some(vec![Button::A])); // GROWL makes way
        assert_eq!(ask("GROWL"), Some(vec![Button::B]));
        let list = screen(&[(8, "▶SCRATCH"), (9, " GROWL"), (10, " EMBER"), (14, "│Which move should")]);
        assert_eq!(learn_buttons(&w, &list, mon, None), Some(vec![Button::Down]));
    }

    #[test]
    fn red_pilot_answers_prompts() {
        let ask = |q: &str| yes_no_answer(&screen(&[(8, "              │▶YES│"), (10, "              │ NO │"), (14, q)]));
        assert_eq!(ask("│give a nickname"), Some(Button::B));
        assert_eq!(ask("│So! You want the"), Some(Button::A));
        assert_eq!(yes_no_answer(&screen(&[(14, "│NOTHING here")])), None);
    }

    #[test]
    fn red_pilot_pushes_out_of_the_map_first_on_a_warp() {
        assert_eq!(warp_pushes(&world(), (0, 1, 1))[0], Button::Down);
    }

    #[test]
    fn red_pilot_parses_completed_milestones() {
        let v = json!({"milestones": [{"name": "A", "completed": true}, {"id": "B", "completed": true},
                                      {"name": "C", "completed": false}, {}]});
        let done = parse_completed_milestones(&v);
        assert_eq!(done.len(), 2);
        assert!(done.contains("A") && done.contains("B"));
        assert!(parse_completed_milestones(&json!({"milestones": null})).is_empty());
    }
}
