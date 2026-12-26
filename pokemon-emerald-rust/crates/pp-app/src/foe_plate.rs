//! What the battle screen shows about the opponent, and what our own moves did to it.
//!
//! The opponent's species and type are not read from memory: upstream has that switched
//! off and it stays off. A player still sees how far the opponent's HP bar drops after
//! a hit, and that is all this module uses. The name on the plate is hashed, only to
//! tell whether this is an opponent met before; it is never decoded.

use pp_nms::PType;
use std::collections::HashMap;

/// One reading of the opponent's plate in a single battle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoePlate {
    /// Filled share of the HP bar, in steps of 1/48.
    pub hp: f32,
    /// Hash of the glyph pixels of the name.
    pub mark: u64,
}

const SCREEN: (usize, usize) = (240, 160);
const BAR_ROW: usize = 34;
const BAR_FROM: usize = 52;
const BAR_LEN: usize = 48;
const FILLED: [[u8; 3]; 3] = [[0x73, 0xff, 0xad], [0xff, 0xe7, 0x39], [0xff, 0x5a, 0x39]];
const EMPTY: [u8; 3] = [0x52, 0x6b, 0x5a];
const INK: [u8; 3] = [0x42, 0x42, 0x42];

fn near(px: &[u8], c: [u8; 3]) -> bool {
    px.iter().zip(c).all(|(a, b)| a.abs_diff(b) <= 8)
}

/// Reads the plate from a full-size frame. `None` when it is not on screen, still
/// sliding in, or laid out differently (double battles).
pub fn read(rgb: &[u8], w: u32, h: u32) -> Option<FoePlate> {
    if (w as usize, h as usize) != SCREEN || rgb.len() != SCREEN.0 * SCREEN.1 * 3 {
        return None;
    }
    let px = |x: usize, y: usize| {
        let i = (y * SCREEN.0 + x) * 3;
        &rgb[i..i + 3]
    };
    let framed = near(px(BAR_FROM - 1, BAR_ROW), [255, 255, 255])
        && near(px(BAR_FROM + BAR_LEN, BAR_ROW), [255, 255, 222])
        && near(px(41, BAR_ROW), [0xf7, 0x94, 0x73]);
    if !framed {
        return None;
    }
    let mut filled = 0;
    for i in 0..BAR_LEN {
        let p = px(BAR_FROM + i, BAR_ROW);
        if FILLED.iter().any(|c| near(p, *c)) {
            if filled != i {
                return None; // A gap: something covers the bar.
            }
            filled += 1;
        } else if !near(p, EMPTY) {
            return None;
        }
    }
    let (mut mark, mut ink) = (0xcbf2_9ce4_8422_2325u64, 0u32);
    for y in 19..30 {
        for x in 16..80 {
            let on = near(px(x, y), INK);
            ink += on as u32;
            mark = (mark ^ (on as u64 + 1)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    (ink > 0).then_some(FoePlate {
        hp: filled as f32 / BAR_LEN as f32,
        mark,
    })
}

/// One of the moves the pilot can choose now.
#[derive(Debug, Clone, Copy)]
pub struct MoveOption {
    pub slot: usize,
    pub kind: PType,
    /// Power with the same-type bonus, 1.0 = 100.
    pub strength: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    sum: f32,
    weight: f32,
}

#[derive(Debug, Clone)]
struct Sent {
    plate: FoePlate,
    option: MoveOption,
    user: String,
    pp: u32,
}

/// Damage done so far, as share of the opponent's bar per unit of strength, by opponent
/// and move type. It lasts for the whole run, so a rematch starts with what was learned.
#[derive(Debug, Default)]
pub struct MoveMemory {
    seen: HashMap<(u64, PType), Seen>,
    typical: Option<f32>,
    sent: Option<Sent>,
    /// The plate was away since the move: another one with the same name may be out now.
    pub gone: bool,
}

/// How much one guess counts against real hits.
const GUESS_WEIGHT: f32 = 0.2;
/// A move type never tried on this opponent is worth a little less than average.
const UNTRIED: f32 = 0.9;
/// The usual choice wins near ties.
const USUAL_BONUS: f32 = 1.05;

impl MoveMemory {
    fn typical(&self) -> f32 {
        self.typical.unwrap_or(0.4)
    }

    /// Expected share of the bar per unit of strength.
    fn rate(&self, mark: u64, kind: PType) -> f32 {
        match self.seen.get(&(mark, kind)) {
            Some(s) => (s.sum + GUESS_WEIGHT * self.typical()) / (s.weight + GUESS_WEIGHT),
            None => UNTRIED * self.typical(),
        }
    }

    pub fn expected(&self, mark: u64, option: &MoveOption) -> f32 {
        option.strength * self.rate(mark, option.kind)
    }

    /// The turn was used for something else, so there is nothing to compare.
    pub fn forget_sent(&mut self) {
        self.sent = None;
    }

    /// A move was just confirmed; `pp` is what it had left before that.
    pub fn sent(&mut self, plate: Option<FoePlate>, option: MoveOption, user: &str, pp: u32) {
        self.gone = false;
        self.sent = plate
            .filter(|_| option.strength > 0.0)
            .map(|plate| Sent {
                plate,
                option,
                user: user.to_string(),
                pp,
            });
    }

    /// A menu is up again, so the last turn is over: compare the bar. Returns the move
    /// type and the share of the bar it took, if the turn taught something.
    pub fn observe(
        &mut self,
        plate: Option<FoePlate>,
        user: &str,
        pp: &[u32],
    ) -> Option<(PType, f32)> {
        let now = plate?;
        let sent = self.sent.take()?;
        // Only a turn in which the move came out says anything about it.
        if user != sent.user || pp.get(sent.option.slot).is_none_or(|left| *left >= sent.pp) {
            return None;
        }
        let key = (sent.plate.mark, sent.option.kind);
        let same = now.mark == sent.plate.mark && now.hp <= sent.plate.hp;
        // Below a quarter its trainer may heal it first, and the hit takes it back to where it
        // was. Only a hit known to take nearly the whole bar does that; any other did nothing.
        let healed_first = sent.plate.hp < 0.25
            && self.seen.contains_key(&key)
            && self.expected(key.0, &sent.option) >= 0.6;
        // A full bar after a full bar can be the twin of the one that was just beaten.
        let twin = self.gone && now.hp >= 0.99;
        if same && (healed_first || twin) {
            return None;
        }
        let (share, weight) = if same {
            let share = sent.plate.hp - now.hp;
            // No effect and a miss look alike, so one zero counts half.
            (share, if share > 0.0 { 1.0 } else { 0.5 })
        } else {
            // Beaten, or healed by its trainer: the hit took at least what was left,
            // which says little when little was left.
            let at_least = sent.plate.hp / sent.option.strength;
            if sent.plate.hp < 0.5 || at_least <= self.rate(key.0, key.1) {
                return None;
            }
            (sent.plate.hp, 1.0)
        };
        let rate = share / sent.option.strength;
        let entry = self.seen.entry(key).or_default();
        entry.sum += rate * weight;
        entry.weight += weight;
        self.typical = Some(self.typical() * 0.9 + rate * 0.1);
        Some((sent.option.kind, share))
    }

    /// `usual` stands until one of our move types was tried on this opponent. From then
    /// on the move with the best expected damage is taken.
    pub fn pick(&self, plate: Option<FoePlate>, options: &[MoveOption], usual: usize) -> usize {
        let Some(mark) = plate.map(|p| p.mark) else {
            return usual;
        };
        if !options.iter().any(|o| self.seen.contains_key(&(mark, o.kind))) {
            return usual;
        }
        let worth = |o: &MoveOption| {
            self.expected(mark, o) * if o.slot == usual { USUAL_BONUS } else { 1.0 }
        };
        options
            .iter()
            .filter(|o| o.strength > 0.0)
            .max_by(|a, b| worth(a).total_cmp(&worth(b)))
            .map_or(usual, |o| o.slot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(filled: usize, name: &[(usize, usize)]) -> Vec<u8> {
        let mut f = vec![0xc6u8; SCREEN.0 * SCREEN.1 * 3];
        let mut set = |x: usize, y: usize, c: [u8; 3]| {
            let i = (y * SCREEN.0 + x) * 3;
            f[i..i + 3].copy_from_slice(&c);
        };
        for x in 39..50 {
            set(x, BAR_ROW, [0xf7, 0x94, 0x73]);
        }
        set(51, BAR_ROW, [255, 255, 255]);
        for i in 0..BAR_LEN {
            let c = match (i < filled, filled) {
                (false, _) => EMPTY,
                (_, 0..=9) => FILLED[2],
                (_, 10..=24) => FILLED[1],
                _ => FILLED[0],
            };
            set(BAR_FROM + i, BAR_ROW, c);
        }
        set(100, BAR_ROW, [255, 255, 222]);
        for (x, y) in name {
            set(*x, *y, INK);
        }
        f
    }

    #[test]
    fn reads_the_bar_and_marks_the_name() {
        let a = [(20, 21), (21, 22), (30, 25)];
        let b = [(20, 21), (22, 22), (30, 25)];
        let full = read(&frame(48, &a), 240, 160).unwrap();
        let half = read(&frame(21, &a), 240, 160).unwrap();
        let other = read(&frame(4, &b), 240, 160).unwrap();
        assert_eq!(full.hp, 1.0);
        assert!((half.hp - 21.0 / 48.0).abs() < 1e-6);
        assert_eq!(full.mark, half.mark);
        assert_ne!(full.mark, other.mark);
        // No name, a covered bar, another frame size, an empty picture.
        assert!(read(&frame(48, &[]), 240, 160).is_none());
        let mut covered = frame(48, &a);
        let i = (BAR_ROW * SCREEN.0 + 60) * 3;
        covered[i..i + 3].copy_from_slice(&[10, 200, 10]);
        assert!(read(&covered, 240, 160).is_none());
        assert!(read(&frame(48, &a), 160, 240).is_none());
        assert!(read(&vec![0; SCREEN.0 * SCREEN.1 * 3], 240, 160).is_none());
    }

    #[test]
    fn reads_real_battle_frames() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/foe_plate");
        let plate = |name: &str| {
            let png = std::fs::read(dir.join(name)).expect("fixture");
            let (w, h, rgb) = pp_bridge::decode_png_rgb(&png).expect("png");
            read(&rgb, w, h)
        };
        let full = plate("a_full.png").expect("full bar");
        let hurt = plate("b_yellow.png").expect("yellow bar");
        let low = plate("b_red.png").expect("red bar");
        assert_eq!(full.hp, 1.0);
        assert!((hurt.hp - 21.0 / 48.0).abs() < 1e-6, "{}", hurt.hp);
        assert!(low.hp < 0.2 && low.hp > 0.0);
        assert_eq!(hurt.mark, low.mark);
        assert_ne!(full.mark, low.mark);
        assert!(plate("no_plate.png").is_none());
    }

    const FOE: u64 = 7;

    fn plate(hp: f32) -> Option<FoePlate> {
        Some(FoePlate { hp, mark: FOE })
    }

    fn options() -> [MoveOption; 4] {
        // As a Swampert would see its own moves.
        [
            MoveOption { slot: 0, kind: PType::Water, strength: 1.425 },
            MoveOption { slot: 1, kind: PType::Ground, strength: 1.5 },
            MoveOption { slot: 2, kind: PType::Ice, strength: 0.95 },
            MoveOption { slot: 3, kind: PType::Dark, strength: 0.8 },
        ]
    }

    #[test]
    fn a_move_without_effect_is_dropped_for_one_that_works() {
        let o = options();
        let mut m = MoveMemory::default();
        assert_eq!(m.pick(plate(1.0), &o, 1), 1, "nothing known: the usual move");
        m.sent(plate(1.0), o[1], "SWAMPERT", 10);
        m.observe(plate(1.0), "SWAMPERT", &[15, 9, 10, 15]);
        let second = m.pick(plate(1.0), &o, 1);
        assert_eq!(second, 0, "no damage: try the next strong type");
        m.sent(plate(1.0), o[second], "SWAMPERT", 15);
        m.observe(plate(0.85), "SWAMPERT", &[14, 9, 10, 15]);
        let third = m.pick(plate(0.85), &o, 1);
        assert_eq!(third, 2, "resisted as well: ice is still untried");
        m.sent(plate(0.85), o[third], "SWAMPERT", 10);
        m.observe(plate(0.10), "SWAMPERT", &[14, 9, 9, 15]);
        assert_eq!(m.pick(plate(0.10), &o, 1), 2, "found the one that hurts");
        // The next opponent of the same kind is recognised at once.
        assert_eq!(m.pick(plate(1.0), &o, 1), 2);
        // A different one starts from the usual move again.
        assert_eq!(m.pick(Some(FoePlate { hp: 1.0, mark: 8 }), &o, 1), 1);
        assert_eq!(m.pick(None, &o, 1), 1, "no plate, no opinion");
    }

    #[test]
    fn a_good_move_is_kept() {
        let o = options();
        let mut m = MoveMemory::default();
        m.sent(plate(1.0), o[1], "SWAMPERT", 10);
        m.observe(plate(0.35), "SWAMPERT", &[15, 9, 10, 15]);
        assert_eq!(m.pick(plate(0.35), &o, 1), 1);
        // Beaten with little left: the small rest must not count as weak damage.
        m.sent(plate(0.35), o[1], "SWAMPERT", 9);
        m.observe(plate(1.0), "SWAMPERT", &[15, 8, 10, 15]);
        assert_eq!(m.pick(plate(1.0), &o, 1), 1);
    }

    #[test]
    fn a_turn_without_the_move_teaches_nothing() {
        let o = options();
        let mut m = MoveMemory::default();
        // Flinched or asleep: PP unchanged.
        m.sent(plate(1.0), o[1], "SWAMPERT", 10);
        m.observe(plate(1.0), "SWAMPERT", &[15, 10, 10, 15]);
        // Somebody else is out now.
        m.sent(plate(1.0), o[1], "SWAMPERT", 10);
        m.observe(plate(1.0), "GARDEVOIR", &[9, 9, 9, 9]);
        assert_eq!(m.pick(plate(1.0), &o, 1), 1);
        // The plate is hidden for a moment: the comparison waits for it.
        m.sent(plate(1.0), o[1], "SWAMPERT", 10);
        m.observe(None, "SWAMPERT", &[15, 9, 10, 15]);
        m.observe(plate(1.0), "SWAMPERT", &[15, 9, 10, 15]);
        assert_ne!(m.pick(plate(1.0), &o, 1), 1);
    }

    #[test]
    fn a_healed_opponent_and_its_twin_teach_nothing() {
        let bolt = MoveOption { slot: 0, kind: PType::Electric, strength: 1.0 };
        let plate = |hp| Some(FoePlate { mark: 7, hp });
        let mut m = MoveMemory::default();
        // Not known yet what the hit does to it: no change means that it did nothing.
        m.sent(plate(0.2), bolt, "MANECTRIC", 12);
        assert_eq!(m.observe(plate(0.2), "MANECTRIC", &[11]), Some((PType::Electric, 0.0)));
        let mut m = MoveMemory::default();
        m.sent(plate(1.0), bolt, "MANECTRIC", 11);
        assert!(m.observe(plate(0.02), "MANECTRIC", &[10]).is_some());
        // Its trainer healed it from 2%, and the hit took it back there.
        m.sent(plate(0.02), bolt, "MANECTRIC", 10);
        assert_eq!(m.observe(plate(0.02), "MANECTRIC", &[9]), None);
        // The first of two goes down in one hit; the second has the same name.
        m.sent(plate(1.0), bolt, "MANECTRIC", 9);
        m.gone = true;
        assert_eq!(m.observe(plate(1.0), "MANECTRIC", &[8]), None);
        // The same bar all along: no effect, or a miss.
        m.sent(plate(1.0), bolt, "MANECTRIC", 8);
        assert_eq!(m.observe(plate(1.0), "MANECTRIC", &[7]), Some((PType::Electric, 0.0)));
    }
}
