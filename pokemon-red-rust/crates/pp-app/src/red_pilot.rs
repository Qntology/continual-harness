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
use crate::red_world::{bag_is_full, delta, load_guide, missing_goods, stock_of, Hop, Live, Node, StoryStep, World, DIRS};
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
/// Trainer battles: HP fraction below which medicine is used, and right after medicine.
const MEDICINE_BELOW: f64 = 0.5;
const MEDICINE_AGAIN_BELOW: f64 = 0.35;
/// The same for the strongest member while another one is on the field.
const TEND_BELOW: f64 = 0.6;
/// Turns of sleep left from which a cure is worth the turn.
const SLEEP_WORTH_CURING: i64 = 2;
/// Presses at the start of a battle: the opening text takes about three bursts.
const OPENING_BURST: usize = 20;
/// Decisions without a new map, level, badge or story step before the pilot forgets what
/// it believes about the world. The longest quiet stretch of a good run was 900.
const STALL_STEPS: u64 = 2_500;
/// The game waits this many failed requests in a row before the run is given up.
const MAX_FAILURES: u32 = 5;
/// Looks to wait for the menu of a machine that was just asked.
const MENU_WAITS: u32 = 14;
/// Looks at which the option errand may wait for the start menu.
const OPTIONS_PATIENCE: u32 = 25;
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
    /// Pass the turn with a move that does no damage.
    Pass,
    Flee,
    /// Use this bag item on the Pokemon in this party slot.
    Use(&'static str, usize),
}

/// Restoring items, best first, and the HP they give back.
const MEDICINE: [(&str, f64); 5] =
    [("FULL RESTORE", 999.0), ("MAX POTION", 999.0), ("HYPER POTION", 200.0), ("SUPER POTION", 50.0), ("POTION", 20.0)];

/// The best medicine in the bag that gives this Pokemon at least a quarter of its HP: the
/// one potion of the first hours is worth a turn then, and is not later.
fn medicine(st: &Value, mon: &Value) -> Option<&'static str> {
    let worth = mon["max_hp"].as_f64().unwrap_or(0.0) / 4.0;
    MEDICINE.into_iter().find(|(m, hp)| *hp >= worth && stock_of(st, m) > 0).map(|m| m.0)
}

/// Brings a fainted Pokemon back.
const REVIVE: &str = "REVIVE";
/// Cures every condition as well.
const CURE: &str = "FULL RESTORE";

/// Asleep for some turns yet, or frozen, which never ends by itself.
fn is_helpless(mon: &Value) -> bool {
    let status = mon["status"].as_str().unwrap_or("");
    let sleep = status.strip_prefix("SLP").map(|t| t.chars().filter(char::is_ascii_digit).collect::<String>());
    status.starts_with("FRZ") || sleep.is_some_and(|t| t.parse().unwrap_or(SLEEP_WORTH_CURING) >= SLEEP_WORTH_CURING)
}

/// Party slot of the Pokemon on the field.
fn active_slot(st: &Value) -> Option<usize> {
    let me = &st["game"]["active_mon"];
    let name = me["species"].as_str().unwrap_or("");
    let same = |p: &Value| p["species_name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name));
    let team = party(st);
    team.iter()
        .position(|p| same(p) && p["level"] == me["level"])
        .or_else(|| team.iter().position(same))
}

/// HP fraction below which medicine is used, from the hardest hit of this battle: one
/// more like it must not end the member. Not twice in a row, or the foe is never hurt.
fn medicine_line(worst_hit: f64, just_healed: bool) -> f64 {
    if just_healed {
        MEDICINE_AGAIN_BELOW
    } else {
        MEDICINE_BELOW.max((1.5 * worst_hit).min(0.7))
    }
}

/// What to do with a turn against a trainer. Below `line` the active member needs medicine.
pub fn trainer_intent(st: &Value, line: f64) -> BattleIntent {
    let me = &st["game"]["active_mon"];
    let team = party(st);
    let slot = active_slot(st).unwrap_or(0);
    if foe_is_out(st) || hp_fraction(me) <= 0.0 {
        return BattleIntent::Fight;
    }
    // One strong member does the fighting. The other one cannot win, but the turns it
    // lasts are enough to get the strong one back.
    let level = |i: usize| team[i]["level"].as_i64().unwrap_or(0);
    let carry = (0..team.len()).max_by_key(|i| (level(*i), usize::MAX - i)).unwrap_or(0);
    if carry != slot && carry < team.len() {
        let hp = hp_fraction(&team[carry]);
        return match medicine(st, &team[carry]) {
            _ if hp <= 0.0 && stock_of(st, REVIVE) > 0 => BattleIntent::Use(REVIVE, carry),
            Some(item) if hp > 0.0 && hp < TEND_BELOW => BattleIntent::Use(item, carry),
            _ => BattleIntent::Fight,
        };
    }
    if is_helpless(me) && stock_of(st, CURE) > 0 {
        return BattleIntent::Use(CURE, slot);
    }
    match medicine(st, me) {
        Some(item) if hp_fraction(me) < line => BattleIntent::Use(item, slot),
        _ => BattleIntent::Fight,
    }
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

/// Move that passes the turn while the foe stores energy: it gives back twice what it takes
/// in that time, which ended a healthy lead in the first gym. `None` when a hit ends it now.
fn passing_move(world: &World, me: &Value, foe: &Value) -> Option<usize> {
    let mv = |i: usize| me["moves"][i].as_str().unwrap_or("");
    let has_pp = |i: &usize| me["move_pp"][*i].as_i64().unwrap_or(0) > 0;
    let hp = foe["current_hp"].as_f64().unwrap_or(f64::MAX);
    if (0..4).filter(has_pp).any(|i| world.is_reliable(mv(i)) && world.sure_damage(mv(i), me, foe) >= hp) {
        return None;
    }
    (0..4).filter(has_pp).find(|i| world.is_harmless(mv(*i)))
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
    let entry = |y: usize| screen.0[y].iter().skip(col + 1).collect::<String>();
    match (0..screen.0.len()).find(|y| entry(*y).trim_start().starts_with(label)) {
        Some(y) if y == row => vec![Button::A],
        Some(y) if y < row => vec![Button::Up],
        Some(_) => vec![Button::Down],
        // The end of a list without the entry: the game opened it further down.
        None if entry(row).starts_with("CANCEL") => vec![Button::Up; crate::red_world::BAG_SLOTS],
        None => vec![Button::Down],
    }
}

/// Next buttons at the counter of a shop to "BUY" or "SELL" so many of an item.
fn shop_buttons(screen: &Screen, deal: &str, item: &str, count: i64) -> Vec<Button> {
    let chosen = screen.has(&format!("▷{item}"));
    match screen.cursor() {
        Some(_) if screen.has("YES") => vec![Button::A],
        Some(_) if screen.has("QUIT") && !screen.has(item) && !screen.has("CANCEL") => pick(screen, deal),
        // The other list is still open. Goods that were just bought are in the list for selling
        // as well, and were sold again. Its box hides the end of "SELL", so BUY has to tell.
        Some(_) if screen.has("▷BUY") != (deal == "BUY") => vec![Button::B],
        // End of a list without the goods.
        Some(_) if !screen.has(item) && screen.has("▶CANCEL") => vec![Button::B],
        Some(_) => pick(screen, item),
        // The hollow cursor marks what the quantity box is for.
        None if chosen && screen.has("·01 ") => {
            let mut b = vec![Button::Up; (count - 1).clamp(0, 20) as usize];
            b.push(Button::A);
            b
        }
        // Two hollow cursors: the quantity box of other goods.
        None if screen.text().matches('▷').count() > 1 && !chosen => vec![Button::B],
        // A shop menu still being drawn; B would close it.
        None if screen.has("BUY") && screen.at(16, 18) != '▼' => vec![Button::Wait; 2],
        None if screen.has_text_box() => vec![Button::B],
        None => vec![],
    }
}

/// Party slot that should learn the move on offer: a member with a free place for it
/// forgets nothing.
fn learner(screen: &Screen, team: &[Value]) -> Option<usize> {
    let line = |y: usize| screen.0.get(y).map(|r| r.iter().collect::<String>()).unwrap_or_default();
    let able = |i: &usize| (2 * i..2 * i + 2).any(|y| line(y).contains("ABLE") && !line(y).contains("NOT ABLE"));
    let free = |i: usize| (0..4).any(|m| team[i]["moves"][m].as_str() == Some("NONE"));
    (0..team.len()).filter(able).min_by_key(|i| (!free(*i), *i))
}

/// Quick text, no battle animations, no question about switching.
const SETTINGS: [&str; 3] = ["FAST", "OFF", "SET"];

/// Next press in the open option menu; empty when every row is set.
fn option_buttons(screen: &Screen) -> Option<Vec<Button>> {
    if !(screen.has("TEXT SPEED") && screen.has("BATTLE STYLE")) {
        return None;
    }
    let Some((row, col)) = screen.cursor() else { return Some(vec![Button::Wait]) };
    let line: Vec<char> = screen.0[row].clone();
    let at = |word: &str| {
        let word: Vec<char> = word.chars().collect();
        line.windows(word.len()).position(|w| w == word)
    };
    Some(match SETTINGS.into_iter().find_map(at) {
        Some(c) if c == col + 1 => vec![Button::Down],
        Some(c) if c <= col => vec![Button::Left],
        Some(_) => vec![Button::Right],
        None => vec![],
    })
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
    let choice = match intent {
        BattleIntent::Pass => passing_move(world, me, foe),
        _ => best_move(world, me, foe),
    };
    let Some((row, _)) = screen.cursor() else {
        if screen.has("Use item on") || screen.has("CANCEL") || matches!(intent, BattleIntent::Use(..)) && !screen.has_text_box() {
            return vec![Button::Wait; 2]; // a menu is still being drawn
        }
        if foe["current_hp"].as_i64() == Some(0) {
            // Rewards follow, then maybe an evolution, which B would cancel.
            let wild = st["game"]["battle_info"]["battle_type"].as_str() == Some("wild");
            let closing = !wild && (screen.has("defeated") || screen.has("for winning"));
            let plain = ["fainted", "gained", "EXP."].iter().any(|t| screen.has(t));
            // A new move is offered in between. A burst of A once said yes to it, and one of
            // B says no to giving it up as well, for ever. So only known lines are rushed.
            return match (closing, plain) {
                (true, _) => vec![Button::A; 3],
                (_, true) => vec![Button::B; 3],
                _ => vec![Button::A],
            };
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
            BattleIntent::Fight | BattleIntent::Pass => vec![Button::Up, Button::Left, Button::A],
            BattleIntent::Flee => vec![Button::Down, Button::Right, Button::A],
            BattleIntent::Use(..) => vec![Button::Down, Button::Left, Button::A],
        };
    }
    if let BattleIntent::Use(item, slot) = intent {
        if screen.has("Use item on") {
            let mut out = shift(row / 2, slot, Button::Up, Button::Down);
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
    /// Set the game options (`SETTINGS`).
    Options,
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
    /// Map of the nurse this heal trip goes to.
    nurse: Option<usize>,
    /// The current battle: slot and HP fraction seen last, hardest hit so far, and whether
    /// the last turn went to medicine.
    last_look: (usize, f64),
    worst_hit: f64,
    just_healed: bool,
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
    /// On the way to a switch, which can be on another floor than the goal.
    lever_trip: bool,
    /// Switch that was just pressed; it counts once its text is on screen.
    pressed: Option<Node>,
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
    /// Text of the box at the last look, to see whether it is still being printed.
    box_text: String,
    /// Looks spent waiting for the menu that the current question opens.
    menu_waits: u32,
    options_set: bool,
    /// A scene can keep the start menu shut: next try at this step, and tries so far.
    options_from: u64,
    options_tries: u32,
    /// What counts as progress, and the step it last changed at.
    progress: (usize, i64, usize, usize),
    progress_at: u64,
    seen_maps: HashSet<String>,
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
            nurse: None,
            last_look: (0, 1.0),
            worst_hit: 0.0,
            just_healed: false,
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
            lever_trip: false,
            pressed: None,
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
            box_text: String::new(),
            menu_waits: 0,
            options_set: false,
            options_from: 0,
            options_tries: 0,
            progress: (0, 0, 0, 0),
            progress_at: 0,
            seen_maps: HashSet::new(),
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
        if self.trace && screen.cursor().is_none() {
            println!("[RED] {} text {:?}", self.steps, screen.0[12..18].iter().map(|r| r.iter().collect::<String>()).collect::<Vec<_>>());
        }
        let opening = !self.was_in_battle;
        self.was_in_battle = true;
        self.tried = None;
        let look = (active_slot(st).unwrap_or(0), hp_fraction(&st["game"]["active_mon"]));
        if opening {
            (self.worst_hit, self.just_healed) = (0.0, false);
        } else if look.0 == self.last_look.0 {
            self.worst_hit = self.worst_hit.max(self.last_look.1 - look.1);
        } else {
            self.just_healed = false; // that was not for the member who is out now
        }
        self.last_look = look;
        if opening {
            self.battles_seen += 1;
            if screen.cursor().is_none() {
                return self.send(&[Button::B; OPENING_BURST], "red_pilot_battle");
            }
        }
        let me = &st["game"]["active_mon"];
        if self.trace && screen.has("FIGHT") && screen.has("RUN") {
            let foe = &st["game"]["battle_info"]["opponent_pokemon"];
            println!(
                "[RED] {} turn {} L{} {}/{} pp={} {} vs {} L{} {}/{}",
                self.steps, me["species"], me["level"], me["current_hp"], me["max_hp"], me["move_pp"], me["status"],
                foe["species"], foe["level"], foe["current_hp"], foe["max_hp"],
            );
        }
        let wild = st["game"]["battle_info"]["battle_type"].as_str() == Some("wild");
        let wants_exp = me["level"].as_i64().unwrap_or(0) < self.train_target();
        let healthy = hp_fraction(me) >= FLEE_BELOW;
        let can_hurt = best_move(&self.world, me, &st["game"]["battle_info"]["opponent_pokemon"]).is_some();
        let intent = match wild {
            true if !(wants_exp && healthy && can_hurt) && !foe_is_out(st) => BattleIntent::Flee,
            true => BattleIntent::Fight,
            false => trainer_intent(st, medicine_line(self.worst_hit, self.just_healed)),
        };
        let storing = st["game"]["foe_storing"].as_bool() == Some(true);
        let foe = &st["game"]["battle_info"]["opponent_pokemon"];
        let intent = match intent {
            BattleIntent::Fight if storing && passing_move(&self.world, me, foe).is_some() => BattleIntent::Pass,
            other => other,
        };
        if matches!(intent, BattleIntent::Use(..)) && screen.has("Use item on") && screen.cursor().is_some() {
            self.just_healed = true;
        } else if !matches!(intent, BattleIntent::Use(..)) && screen.has("FIGHT") && screen.has("RUN") {
            self.just_healed = false;
        }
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
            self.menu_waits = 0;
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

    /// Nothing in a run lasts this long. Whatever the pilot believes about doors, people
    /// and finished talks may be wrong, so it looks at everything anew.
    fn check_progress(&mut self, st: &Value) {
        self.seen_maps.insert(self.last_location.clone());
        let level = party(st).iter().filter_map(|p| p["level"].as_i64()).max().unwrap_or(0);
        let now = (self.guide_at, level, self.last_badges.len(), self.seen_maps.len());
        if now != self.progress {
            (self.progress, self.progress_at) = (now, self.steps);
            return;
        }
        if self.steps - self.progress_at < STALL_STEPS {
            return;
        }
        self.progress_at = self.steps;
        println!("[RED] step={} no progress, looking at everything anew", self.steps);
        self.blocked.clear();
        self.dead_warps.clear();
        self.cleared.clear();
        self.levers_used.clear();
        self.misses.clear();
        self.changed.clear();
        self.search.clear();
        (self.strong_on, self.last_lever, self.last_warp, self.tried) = (None, None, None, None);
        (self.asked, self.talked, self.seen, self.healing) = (false, false, false, false);
        self.lever_trip = false;
        // The last step without proof may not have been finished, if it was only a talk.
        // Others, like handing something over, leave no proof although they are done.
        let unproven = |i: &usize| !self.guide[*i].is_done("", st, false, false);
        let last = (0..self.guide_at).rev().take(4).find(unproven);
        if let Some(i) = last.filter(|i| self.guide[*i].only_talk()) {
            self.guide_at = i;
        }
    }

    fn overworld_step(&mut self, st: &Value) -> Result<bool> {
        self.check_progress(st);
        if !self.options_set && self.steps >= self.options_from && !party(st).is_empty() {
            self.menu = Some(MenuTask::Options);
            return Ok(true);
        }
        let key = red_location_key(&self.last_location);
        while self.guide.get(self.guide_at).is_some_and(|s| s.is_done(&key, st, self.talked, self.seen)) {
            (self.asked, self.talked, self.seen) = (false, false, false);
            self.search.clear();
            self.levers_used.clear();
            self.lever_trip = false;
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
        if training {
            self.rested = false; // what a visit restored is used up in training
        }
        let npcs = &self.world.maps[here].npcs;
        // With a full bag an item stays where it is.
        let room = !bag_is_full(st);
        let is_item = |slot: &usize| room && npcs.get(slot - 1).is_some_and(|n| n.sprite.ends_with("POKE_BALL"));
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
        // Poison takes one HP every four steps: half of it was gone at the next battle.
        let ailing = lead["status"].as_str().is_some_and(|s| !matches!(s, "OK" | ""));
        if step.no_nurse {
            self.healing = false;
            if let Some(item) = medicine(st, &lead).filter(|_| hp > 0.0 && hp < TOP_UP_BELOW) {
                self.menu = Some(MenuTask::Use(item.to_string()));
                return Ok(true);
            }
        } else if !lead.is_null() && (hp < HEAL_BELOW || !has_pp) {
            // Far from a nurse, on the way through a forest, a potion saves the walk back.
            let item = medicine(st, &lead).filter(|_| has_pp && hp > 0.0 && !self.healing);
            if let Some(item) = item {
                let nurses = self.nurse_spots(here, &sprites);
                let near = self.world.route(at, &live, |n| nurses.contains_key(&n)).is_some_and(|p| p.len() <= TOP_UP_REACH);
                if !near && !nurses.contains_key(&at) {
                    self.menu = Some(MenuTask::Use(item.to_string()));
                    return Ok(true);
                }
            }
            self.healing = true;
        } else if step.rest_first && !self.rested && !training {
            if !self.healing {
                // The nurse next to the goal: a rest before a forest is gone after it.
                let nurses = self.nurse_spots(here, &sprites);
                self.nurse = self.world.find(&step.goto).and_then(|m| self.world.nearest_to(m, &live, &nurses));
            }
            self.healing = true;
        } else if hp >= 1.0 && !ailing {
            self.healing = false;
        } else if !self.healing && (hp < TOP_UP_BELOW || ailing) {
            let nurses = self.nurse_spots(here, &sprites);
            let way = self.world.route(at, &live, |n| nurses.contains_key(&n));
            self.healing = way.is_some_and(|p| p.len() <= TOP_UP_REACH);
        }
        if !self.healing {
            self.nurse = None;
        }
        if self.healing {
            let mut nurses = self.nurse_spots(here, &sprites);
            self.nurse = self.world.keep_choice(at, &live, &nurses, self.nurse);
            if let Some(town) = self.nurse {
                nurses.retain(|n, _| n.0 == town);
            }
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
        if training {
            let grass: HashSet<Node> = self.world.grass_tiles();
            let named = self.world.find(&step.train_in);
            let apart = |n: Node| (n.1 - at.1).abs() + (n.2 - at.2).abs();
            let going = match named.filter(|m| !grass.iter().any(|g| g.0 == *m)) {
                Some(cave) => {
                    // Every step in a cave can meet something, so pace four tiles at a time.
                    // A ladder would end the pacing and cost two changes of floor.
                    let doors: HashSet<(i32, i32)> = self.world.maps[cave].warps.iter().map(|w| (w.x, w.y)).collect();
                    let floor = |n: Node| n.0 == cave && !doors.contains(&(n.1, n.2));
                    let far = |n: Node| here != cave || apart(n) >= MAX_STRIDE as i32;
                    if here == cave {
                        // A shorter walk is better than a way out through a door.
                        let inside = live.stay_on(cave, self.world.maps.len());
                        for stride in (1..=MAX_STRIDE as i32).rev() {
                            if self.travel(at, &inside, |n| floor(n) && apart(n) >= stride)? {
                                return Ok(true);
                            }
                        }
                    }
                    self.travel(at, &live, |n| n.0 == cave && far(n))?
                }
                None => {
                    // Stay on the map while it has grass further on. Grass on both sides of a
                    // border is the nearest grass of each, and nothing appears in the first
                    // steps on a map: the pilot went back and forth there for ever.
                    let field = |n: Node| grass.contains(&n) && named.is_none_or(|m| m == n.0);
                    let inside = live.stay_on(here, self.world.maps.len());
                    self.travel(at, &inside, |n| n.0 == here && field(n) && apart(n) >= 3)?
                        || self.travel(at, &live, |n| n.0 != here && field(n))?
                }
            };
            if going {
                return Ok(true);
            }
        }
        // From the next floor the goal's map looks reachable again: without this the pilot
        // went up for the switch and straight back down.
        // On the goal's own map the goal comes first: its last door may just have opened.
        if self.lever_trip && self.world.find(&step.goto) != Some(here) && self.pull_lever(at, &live, &step)? {
            return Ok(true);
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
                // The known places first, then all of them.
                self.search = step.search_first.clone();
                let rest = self.world.cells(target, glyph);
                self.search.extend(rest.into_iter().filter(|c| !step.search_first.contains(c)));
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
                self.lever_trip = true; // until the switch has answered
                if pulled {
                    // The step onto this tile can start a battle, which swallows the press.
                    self.pressed = Some(at);
                }
                return Ok(true);
            }
        }
        self.lever_trip = false;
        Ok(false)
    }

    /// Party slot that knows `mv`.
    fn knower(&self, st: &Value, mv: &str) -> Option<usize> {
        party(st).iter().position(|p| (0..4).any(|i| p["moves"][i].as_str() == Some(mv)))
    }

    /// Is the text box still being filled? Without the arrow that asks for a button, text
    /// that has changed since the last look will go on, or a menu will open.
    fn is_printing(&mut self, screen: &Screen) -> bool {
        let text: String = if screen.has_text_box() {
            (13..17).flat_map(|y| (1..18).map(move |x| (y, x))).map(|(y, x)| screen.at(y, x)).collect()
        } else {
            String::new()
        };
        let changed = text != self.box_text;
        self.box_text = text;
        changed && screen.has_text_box() && screen.cursor().is_none() && screen.at(16, 18) != '▼'
    }

    /// Drive the start menu for the pending task, one press per step.
    fn menu_step(&mut self, st: &Value, screen: &Screen) -> Result<()> {
        let Some(task) = self.menu.clone() else { return Ok(()) };
        self.menu_steps += 1;
        if self.menu_steps > MENU_LIMIT {
            println!("[RED] step={} menu task gave up: {task:?}", self.steps);
            if task == MenuTask::Options {
                self.put_off_options();
            }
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
                    match (screen.cursor(), learner(screen, party(st))) {
                        (Some((at, _)), Some(to)) => {
                            let mut b = shift(at / 2, to, Button::Up, Button::Down);
                            b.push(Button::A);
                            b
                        }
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
                } else if screen.has_text_box() {
                    // Somebody is still talking, and START does nothing then.
                    self.menu_steps = 0;
                    vec![Button::B; 4]
                } else {
                    vec![Button::Start]
                }
            }
            MenuTask::Options => {
                if start_menu {
                    pick(screen, "OPTION")
                } else if let Some(b) = option_buttons(screen) {
                    if b.is_empty() {
                        (self.menu, self.menu_steps, self.options_set) = (None, 0, true);
                        vec![Button::B; 2]
                    } else {
                        b
                    }
                } else if self.menu_steps > OPTIONS_PATIENCE {
                    self.put_off_options();
                    vec![Button::B]
                } else if screen.has_text_box() {
                    vec![Button::B]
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

    /// The start menu stays shut while a scene plays. The options can wait.
    fn put_off_options(&mut self) {
        (self.menu, self.menu_steps) = (None, 0);
        self.options_tries += 1;
        self.options_from = self.steps + 60;
        self.options_set = self.options_tries >= 8;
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
        (self.nurse, self.lever_trip) = (None, false);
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
            if matches!(self.menu, Some(MenuTask::Use(_))) {
                self.menu = None; // meant for the place that was left
            }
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
            self.pressed = None;
            return self.battle_step(&st, &screen);
        }
        self.was_in_battle = false;
        self.disabled = None;
        if screen.has("Use item on") {
            // The list of Pokemon follows the question by a few frames.
            // The cursor may still stand on the member that was picked last.
            let b = match screen.cursor() {
                Some((row, _)) => {
                    let mut b = shift(row / 2, 0, Button::Up, Button::Down);
                    b.push(Button::A);
                    b
                }
                None => vec![Button::Wait],
            };
            return self.send(&b, "red_pilot_use_on");
        }
        if screen.has("evolving") {
            return self.send(&[Button::Wait; SETTLE_WAITS], "red_pilot_evolve");
        }
        if self.menu.is_some() {
            return self.menu_step(&st, &screen);
        }
        let in_box = screen.has_text_box();
        let printing = self.is_printing(&screen);
        if let Some(spot) = self.pressed.take().filter(|_| in_box) {
            self.changed.clear();
            (self.last_lever, self.lever_trip) = (Some(spot), false);
            self.levers_used.insert(spot);
        }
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
            let unwanted = step.sell.iter().find(|i| stock_of(&st, i) > 0).map(|i| ("SELL", i, 1));
            if let Some((deal, item, count)) = wanted.or(unwanted).filter(|_| self.asked) {
                let b = shop_buttons(&screen, deal, item, count);
                if !b.is_empty() {
                    return self.send(&b, "red_pilot_buy");
                }
            }
            // The menu opens with the last letter, and a B on its way closes it again. While
            // it is being drawn there is neither a text box nor a cursor: asking once more
            // then picked the first floor instead, for ever.
            let expected = !step.choose.is_empty() && self.asked && !self.talked && screen.cursor().is_none();
            if expected && (printing || !in_box) && self.menu_waits < MENU_WAITS {
                self.menu_waits += 1;
                return self.send(&[Button::Wait], "red_pilot_choose");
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
                if let Some(known) = step.search_next.get(&last) {
                    next = vec![*known];
                }
                self.search = next;
            }
        }
        if screen.has("BUY") && screen.has("QUIT") && screen.cursor().is_some() {
            return self.send(&[Button::B], "red_pilot_close_menu"); // nothing left to deal in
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
            // The rooms without a nurse are full of long speeches.
            let speech = self.guide.get(self.guide_at).is_some_and(|s| s.no_nurse);
            // One of these messages is shown once and ends the step: do not run past it.
            let once = self.guide.get(self.guide_at).is_some_and(|s| s.awaited_text().is_some());
            let burst = if once { 2 } else { TEXT_BURST / 2 };
            let n = if (hunting || speech) && b == Button::B { burst } else { 1 };
            let (b, n) = if n == 1 && b == Button::B && printing { (Button::Wait, 2) } else { (b, n) };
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

    pub fn guide_finished(&self) -> bool {
        self.guide_at >= self.guide.len()
    }

    /// Run `step_once` until all `targets` are completed (verified through
    /// `completed_set`) or `max_iters` is reached.
    ///
    /// With `to_the_end` the story guide must be finished as well.
    pub fn run_until(&mut self, targets: &[&str], to_the_end: bool, max_iters: usize) -> Result<bool> {
        let mut failures = 0;
        for i in 0..max_iters {
            if i % 16 == 0 {
                let done = self.completed_set().unwrap_or_default();
                if targets.iter().all(|t| done.contains(*t)) && (!to_the_end || self.guide_finished()) {
                    return Ok(true);
                }
            }
            // A step starts by looking at the game, so after a failed request the next one
            // simply goes on. A dead server fails every time.
            match self.step_once() {
                Ok(()) => failures = 0,
                Err(e) => {
                    failures += 1;
                    println!("[RED] step={} request failed ({failures}): {e:#}", self.steps);
                    if failures >= MAX_FAILURES {
                        return Err(e);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
            }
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

    /// The two lists of a shop as the game draws them.
    #[test]
    fn goods_just_bought_are_not_sold_again() {
        let list = |menu: [&str; 3], goods: [&str; 8]| {
            let mut rows = vec!["┌─────────┐┌─MONEY─┐".to_string()];
            rows.push(format!("│{}     ││ · 5000│", menu[0]));
            rows.push("│   ┌──────────────┐".into());
            for (i, left) in [menu[1], "   ", menu[2]].iter().enumerate() {
                rows.push(format!("│{left}│{}│", if i == 0 { "              " } else { goods[i - 1] }));
            }
            rows.extend((2..8).map(|i| format!("····│{}│", goods[i])));
            rows.push("┌───└──────────────┘".into());
            rows.extend((0..4).map(|_| "│                  │".to_string()));
            rows.push("└──────────────────┘".into());
            Screen::from_state(&json!({"game": {"screen": rows}}))
        };
        let own = ["▶HYPER POTION ", "         · 6  ", " TM34         ", "         · 1  ",
                   " CANCEL       ", "              ", "              ", "              "];
        let shelf = ["▶GREAT BALL   ", "         ·600 ", " HYPER POTION ", "        ·1500 ",
                     " MAX REPEL    ", "         ·700 ", " ESCAPE ROPE  ", "         ·550▼"];
        let selling = list([" BUY", "▷SE", " QU"], own);
        let buying = list(["▷BUY", " SE", " QU"], shelf);
        assert!(selling.has("▷SE│") && !selling.has("▷SELL"));
        assert_eq!(shop_buttons(&selling, "BUY", "HYPER POTION", 2), [Button::B], "its own potions");
        assert_eq!(shop_buttons(&selling, "SELL", "TM34", 1), [Button::Down]);
        assert_eq!(shop_buttons(&buying, "BUY", "HYPER POTION", 2), [Button::Down]);
        assert_eq!(shop_buttons(&buying, "SELL", "TM34", 1), [Button::B]);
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
    fn red_pilot_rushes_only_known_lines_after_a_knockout() {
        let w = world();
        let mut st = battle([35, 40, 25, 0]);
        st["game"]["battle_info"]["opponent_pokemon"]["current_hp"] = json!(0);
        st["game"]["battle_info"]["battle_type"] = json!("trainer");
        let on = |line: &str| battle_buttons(&w, &screen(&[(14, line)]), &st, BattleIntent::Fight);
        assert_eq!(on("│Enemy ONIX fainted!"), vec![Button::B; 3]);
        assert_eq!(on("│RED defeated BROCK!"), vec![Button::A; 3]);
        // Half a line of "Delete an older move to make room" must not be answered blindly.
        for line in ["│Delete an", "│CHARMANDER grew to", "│trying to learn", "│Abandon learning", "│"] {
            assert_eq!(on(line), vec![Button::A], "{line}");
        }
    }

    #[test]
    fn red_pilot_does_not_feed_a_foe_that_stores_energy() {
        let w = world();
        let mut st = battle([35, 40, 25, 0]);
        st["game"]["active_mon"]["level"] = json!(16);
        st["game"]["battle_info"]["opponent_pokemon"]["current_hp"] = json!(30);
        let moves = screen(&[(9, "│TYPE/"), (13, "    │▶SCRATCH"), (15, "    │ EMBER")]);
        // GROWL is the second move.
        assert_eq!(battle_buttons(&w, &moves, &st, BattleIntent::Pass), vec![Button::Down, Button::A]);
        // A hit that ends the fight is better, and without such a move there is no choice.
        let (me, mut foe) = (st["game"]["active_mon"].clone(), st["game"]["battle_info"]["opponent_pokemon"].clone());
        assert_eq!(passing_move(&w, &me, &foe), Some(1));
        foe["current_hp"] = json!(1);
        assert_eq!(passing_move(&w, &me, &foe), None);
        assert_eq!(passing_move(&w, &battle([35, 0, 25, 0])["game"]["active_mon"], &json!({"current_hp": 30})), None);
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
    fn red_pilot_teaches_the_member_with_a_free_place() {
        let party = |second: &str| json!([
            {"moves": ["SLASH", "CUT", "DIG", "EMBER"]},
            {"moves": ["SURF", second, "MIST", "SING"]}
        ]);
        let both = screen(&[(0, "▶CHARIZARD"), (1, "       ABLE"), (2, " LAPRAS"), (3, "       ABLE")]);
        assert_eq!(learner(&both, party("NONE").as_array().unwrap()), Some(1));
        assert_eq!(learner(&both, party("BODY SLAM").as_array().unwrap()), Some(0));
        let one = screen(&[(0, "▶CHARIZARD"), (1, "   NOT ABLE"), (2, " LAPRAS"), (3, "       ABLE")]);
        assert_eq!(learner(&one, party("BODY SLAM").as_array().unwrap()), Some(1));
    }

    #[test]
    fn red_pilot_sets_the_options_row_by_row() {
        let menu = |speed: &str, scene: &str, style: &str| {
            screen(&[(1, "│TEXT SPEED"), (3, speed), (6, "│BATTLE ANIMATION"), (8, scene), (11, "│BATTLE STYLE"), (13, style), (16, "  CANCEL")])
        };
        let (on, shift) = ("│▷ON       OFF", "│▷SHIFT    SET");
        assert_eq!(option_buttons(&menu("│ FAST ▶MEDIUM SLOW", on, shift)), Some(vec![Button::Left]));
        assert_eq!(option_buttons(&menu("│▶FAST  MEDIUM SLOW", on, shift)), Some(vec![Button::Down]));
        assert_eq!(option_buttons(&menu("│▷FAST  MEDIUM SLOW", "│▶ON       OFF", shift)), Some(vec![Button::Right]));
        assert_eq!(option_buttons(&menu("│▷FAST  MEDIUM SLOW", "│ ON      ▶OFF", shift)), Some(vec![Button::Down]));
        let done = screen(&[(1, "│TEXT SPEED"), (11, "│BATTLE STYLE"), (13, "│ SHIFT   ▷SET"), (16, " ▶CANCEL")]);
        assert_eq!(option_buttons(&done), Some(vec![]));
        assert_eq!(option_buttons(&screen(&[(3, "▶FAST")])), None);
    }

    #[test]
    fn red_pilot_uses_the_turns_of_the_weak_member_for_the_strong_one() {
        let st = |carry_hp: i64, revives: i64, active: &str, hp: i64, status: &str| {
            json!({"game": {
                "active_mon": {"species": active, "level": if active == "LAPRAS" { 15 } else { 66 }, "current_hp": hp, "max_hp": 100, "status": status},
                "battle_info": {"battle_type": "trainer", "opponent_pokemon": {"current_hp": 80}},
                "party": [{"species_name": "Charizard", "level": 66, "current_hp": carry_hp, "max_hp": 200},
                          {"species_name": "Lapras", "level": 15, "current_hp": 40, "max_hp": 60}],
                "items": [{"name": "REVIVE", "quantity": revives}, {"name": "FULL RESTORE", "quantity": 3}]
            }})
        };
        let of = |s: &Value| trainer_intent(s, medicine_line(0.2, false));
        assert_eq!(of(&st(0, 1, "LAPRAS", 40, "OK")), BattleIntent::Use("REVIVE", 0));
        assert_eq!(of(&st(100, 0, "LAPRAS", 40, "OK")), BattleIntent::Use("FULL RESTORE", 0));
        assert_eq!(of(&st(200, 0, "LAPRAS", 10, "OK")), BattleIntent::Fight, "nothing left to do for it");
        assert_eq!(of(&st(90, 1, "CHARIZARD", 90, "OK")), BattleIntent::Fight);
        assert_eq!(of(&st(30, 1, "CHARIZARD", 30, "OK")), BattleIntent::Use("FULL RESTORE", 0));
        assert_eq!(of(&st(90, 1, "CHARIZARD", 90, "SLP(4)")), BattleIntent::Use("FULL RESTORE", 0));
        assert_eq!(of(&st(90, 1, "CHARIZARD", 90, "SLP(1)")), BattleIntent::Fight);
        assert_eq!(of(&st(90, 1, "CHARIZARD", 90, "FRZ")), BattleIntent::Use("FULL RESTORE", 0));
        // Hits of 40%: at half its HP the next one could end it, but one turn in two attacks.
        let hard = |healed: bool| trainer_intent(&st(100, 1, "CHARIZARD", 50, "OK"), medicine_line(0.4, healed));
        assert_eq!(hard(false), BattleIntent::Use("FULL RESTORE", 0));
        assert_eq!(hard(true), BattleIntent::Fight);
    }

    #[test]
    fn red_pilot_uses_a_small_potion_only_for_a_small_pokemon() {
        let st = json!({"game": {"items": [{"name": "POTION", "quantity": 1}]}});
        assert_eq!(medicine(&st, &json!({"max_hp": 26})), Some("POTION"));
        assert_eq!(medicine(&st, &json!({"max_hp": 200})), None);
        let st = json!({"game": {"items": [{"name": "POTION", "quantity": 1}, {"name": "FULL RESTORE", "quantity": 2}]}});
        assert_eq!(medicine(&st, &json!({"max_hp": 200})), Some("FULL RESTORE"));
    }

    #[test]
    fn red_pilot_goes_back_up_at_the_end_of_a_list() {
        let end = screen(&[(4, " ×│ TM34"), (6, "  │▶CANCEL")]);
        assert_eq!(pick(&end, "REVIVE"), vec![Button::Up; crate::red_world::BAG_SLOTS]);
        assert_eq!(pick(&screen(&[(4, "  │▶TM34")]), "REVIVE"), vec![Button::Down]);
        assert_eq!(pick(&end, "TM34"), vec![Button::Up]);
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
