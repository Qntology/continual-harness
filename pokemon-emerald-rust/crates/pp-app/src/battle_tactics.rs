//! When an item is worth a turn in a match.
//!
//! Everything here comes from the pilot's own side: its HP before and after a turn, and
//! what an item gives back. The opponent is only known by the mark of its name plate
//! (see `foe_plate`), so that a hit is remembered for the one that dealt it.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Look {
    mark: u64,
    user: String,
    hp: u32,
}

/// The hardest hit each of our members took from each opponent, in HP.
#[derive(Debug, Default)]
pub struct HitMemory {
    worst: HashMap<u64, HashMap<String, u32>>,
    last: Option<Look>,
}

impl HitMemory {
    /// Called whenever one of our own menus is up. `last_user_down` says that the member
    /// seen before has fainted since, which means the hit took at least all it had.
    pub fn look(&mut self, mark: Option<u64>, user: &str, hp: u32, last_user_down: bool) {
        let Some(mark) = mark else {
            self.last = None;
            return;
        };
        if let Some(last) = self.last.take().filter(|l| l.mark == mark) {
            let hit = if last.user == user {
                last.hp.saturating_sub(hp)
            } else if last_user_down {
                last.hp
            } else {
                0
            };
            if hit > 0 {
                let worst = self.worst.entry(mark).or_default().entry(last.user).or_insert(0);
                *worst = hit.max(*worst);
            }
        }
        self.last = Some(Look {
            mark,
            user: user.to_string(),
            hp,
        });
    }

    /// An item just brought the member on the field to `hp`; the hit that follows in the
    /// same turn is measured from there.
    pub fn healed_to(&mut self, hp: u32) {
        if let Some(last) = &mut self.last {
            last.hp = hp;
        }
    }

    /// The member seen last, whose fate decides how its last hit is counted.
    pub fn last_user(&self) -> Option<&str> {
        self.last.as_ref().map(|l| l.user.as_str())
    }

    /// The hardest hit this member took itself.
    pub fn own(&self, mark: Option<u64>, user: &str) -> Option<u32> {
        self.worst.get(&mark?)?.get(user).copied()
    }

    /// What this member has to expect: its own experience, else the worst of the others.
    /// A hit that nearly ended one member can be harmless to the next.
    pub fn worst(&self, mark: Option<u64>, user: &str) -> Option<u32> {
        self.own(mark, user)
            .or_else(|| self.worst.get(&mark?)?.values().max().copied())
    }

    pub fn battle_over(&mut self) {
        self.last = None;
    }
}

/// Is a potion that gives `amount` worth the turn? `worst` is the hardest hit seen from
/// this opponent.
///
/// The turn of the potion costs one hit as well. It only buys something when the member
/// can take that hit and still stand through another one; below that, the potion and the
/// turn are gone and nothing was gained over attacking once more.
///
/// With `plenty` of potions the limit is higher: a harder move than those seen so far
/// ended members at 39% while the bag held thirty potions.
pub fn heal_pays(hp: u32, max: u32, amount: u32, worst: Option<u32>, plenty: bool) -> bool {
    if hp == 0 || max == 0 {
        return false;
    }
    let low = |percent: u32| hp * 100 <= max * percent;
    match worst {
        None => low(45),
        Some(hit) => {
            let full = (hp + amount).min(max);
            // A quarter on top: the next hit can be harder than those seen so far.
            let next_hit_could_end_it = hp * 4 <= hit * 5;
            let limit = if plenty { 45 } else { 25 };
            (next_hit_could_end_it || low(limit)) && full > hit * 2
        }
    }
}

/// Will the member need a potion after a turn spent on its status? None may follow at once,
/// so one item then has to do both. A quarter of its HP stands for a hit not seen yet.
pub fn low_after_a_turn(hp: u32, max: u32, worst: Option<u32>, plenty: bool) -> bool {
    let left = hp.saturating_sub(worst.unwrap_or(max / 4)).max(1);
    heal_pays(left, max, max, worst, plenty)
}

/// Can the member spend a turn on the others? It knows what this opponent does to it,
/// takes two more such hits, and a potion gives back more than a hit takes.
pub fn stands_firm(hp: u32, max: u32, own_worst: Option<u32>) -> bool {
    own_worst.is_some_and(|hit| hp > hit * 2 && hit * 5 <= max * 2)
}

/// Is a revive worth the turn? Only while the last member standing takes the hit of this
/// turn and one more; else both go down in turn and nobody ever attacks.
pub fn revive_pays(hp: u32, max: u32, worst: Option<u32>) -> bool {
    match worst {
        None => hp * 100 > max * 45,
        Some(hit) => hp > hit * 2,
    }
}

/// The bag row of the weakest potion that fills the gap, else of the strongest one.
/// `potions` lists `(row, amount)`.
pub fn fitting_potion(potions: &[(usize, u32)], missing: u32) -> Option<(usize, u32)> {
    potions
        .iter()
        .filter(|(_, amount)| *amount >= missing)
        .min_by_key(|(row, amount)| (*amount, *row))
        .or_else(|| {
            potions
                .iter()
                .max_by_key(|(row, amount)| (*amount, usize::MAX - *row))
        })
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOE: Option<u64> = Some(5);

    #[test]
    fn a_cure_leaves_room_for_the_next_hit() {
        // 130 of 232 looks fine, but the hit of this turn leaves 64 against hits of 66.
        assert!(!heal_pays(130, 232, 232, Some(66), true));
        assert!(low_after_a_turn(130, 232, Some(66), true));
        assert!(!low_after_a_turn(232, 232, Some(66), true));
        // Nothing known about the opponent yet.
        assert!(low_after_a_turn(98, 184, None, true));
        assert!(!low_after_a_turn(184, 184, None, true));
    }

    #[test]
    fn hits_are_remembered_per_opponent() {
        let mut m = HitMemory::default();
        assert_eq!(m.worst(FOE, "SWAMPERT"), None);
        m.look(FOE, "SWAMPERT", 232, false);
        m.look(FOE, "SWAMPERT", 166, false);
        assert_eq!(m.worst(FOE, "SWAMPERT"), Some(66));
        // The same turn seen twice, and a weaker hit.
        m.look(FOE, "SWAMPERT", 166, false);
        m.look(FOE, "SWAMPERT", 140, false);
        assert_eq!(m.worst(FOE, "SWAMPERT"), Some(66));
        // Healed to full, then hit again in the same turn.
        m.healed_to(232);
        m.look(FOE, "SWAMPERT", 142, false);
        assert_eq!(m.worst(FOE, "SWAMPERT"), Some(90));
        assert_eq!(m.last_user(), Some("SWAMPERT"));
        // It went down: at least everything it had left.
        m.look(FOE, "MANECTRIC", 191, true);
        assert_eq!(m.worst(FOE, "SWAMPERT"), Some(142));
        // Another opponent, another battle, no plate: nothing carries over.
        assert_eq!(m.worst(Some(6), "SWAMPERT"), None);
        m.battle_over();
        m.look(FOE, "MANECTRIC", 10, false);
        assert_eq!(m.worst(FOE, "SWAMPERT"), Some(142));
        assert_eq!(m.worst(None, "SWAMPERT"), None);
    }

    #[test]
    fn each_member_has_its_own_experience_with_an_opponent() {
        let mut m = HitMemory::default();
        m.look(FOE, "MANECTRIC", 191, false);
        m.look(FOE, "MANECTRIC", 45, false);
        // Not hit yet: the others are the best guess, but nothing it knows itself.
        assert_eq!(m.worst(FOE, "GARDEVOIR"), Some(146));
        assert_eq!(m.own(FOE, "GARDEVOIR"), None);
        m.look(FOE, "GARDEVOIR", 188, false);
        m.look(FOE, "GARDEVOIR", 122, false);
        assert_eq!(m.worst(FOE, "GARDEVOIR"), Some(66));
        assert_eq!(m.worst(FOE, "MANECTRIC"), Some(146));
    }

    #[test]
    fn a_sturdy_member_has_turns_to_spare() {
        // 58 of 232: two more hits are no danger.
        assert!(stands_firm(232, 232, Some(58)));
        assert!(!stands_firm(110, 232, Some(58)));
        // Nearly half of it goes with every hit: a potion only just keeps up.
        assert!(!stands_firm(232, 232, Some(100)));
        assert!(!stands_firm(232, 232, None), "not known yet");
    }

    #[test]
    fn a_change_of_member_is_not_a_hit() {
        let mut m = HitMemory::default();
        m.look(FOE, "SWAMPERT", 232, false);
        m.look(FOE, "GARDEVOIR", 100, false);
        assert_eq!(m.worst(FOE, "SWAMPERT"), None);
    }

    #[test]
    fn a_potion_is_used_when_it_buys_a_turn() {
        // Nothing known yet: the old limit.
        assert!(heal_pays(90, 232, 200, None, false));
        assert!(!heal_pays(120, 232, 200, None, true));
        // Hits of 66: fine at 166, due at 80.
        assert!(!heal_pays(166, 232, 200, Some(66), true));
        assert!(heal_pays(80, 232, 200, Some(66), false));
        // Hits of 143 against 191: healed to full it still falls to the second hit.
        assert!(!heal_pays(48, 191, 200, Some(143), true));
        // Small hits: wait until it is really low, unless there are plenty of potions.
        assert!(!heal_pays(90, 232, 200, Some(20), false));
        assert!(heal_pays(90, 232, 200, Some(20), true));
        assert!(heal_pays(50, 232, 200, Some(20), false));
        // A weak potion against a strong hit is a wasted turn.
        assert!(!heal_pays(12, 40, 20, Some(18), true));
        assert!(heal_pays(12, 40, 20, Some(11), false));
        assert!(!heal_pays(0, 232, 200, Some(20), true));
    }

    #[test]
    fn a_revive_needs_someone_who_can_take_it() {
        assert!(revive_pays(188, 188, None));
        assert!(!revive_pays(80, 188, None));
        assert!(revive_pays(188, 188, Some(70)));
        assert!(!revive_pays(106, 213, Some(73)), "falls before it attacks");
    }

    #[test]
    fn the_potion_fits_the_gap() {
        let bag = [(0, 9999), (1, 9999), (2, 200)];
        assert_eq!(fitting_potion(&bag, 150), Some((2, 200)));
        assert_eq!(fitting_potion(&bag, 230), Some((0, 9999)));
        assert_eq!(fitting_potion(&[(3, 20), (5, 50)], 60), Some((5, 50)));
        assert_eq!(fitting_potion(&[], 60), None);
    }
}
