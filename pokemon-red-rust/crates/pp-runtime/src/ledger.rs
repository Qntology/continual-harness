//! Inventory / economy / spatial / choice ledgers (observed state only; the server hides these from RAM).

use pp_types::GameTitle;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const RED_BAG_SLOTS: usize = 20;
pub const RED_RESERVED_FREE_SLOTS: usize = 3;
pub const RED_STACK_SAFE_MAX: u32 = 90;
pub const RED_PC_BOX_MONS: usize = 20;
pub const EMERALD_POCKET_CAPS: [usize; 5] = [30, 30, 16, 64, 46]; // items, key, balls, tm/hm, berries (berries: pret value)

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BagEntry {
    pub name: String,
    pub qty: u32,
    pub key_item: bool,
    /// Purpose finished -> safe to deposit in the PC.
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BagError {
    Full,
    BadPocket,
}

#[derive(Debug, Clone)]
pub struct InventoryLedger {
    pub title: GameTitle,
    pub red_bag: Vec<BagEntry>,
    pub pockets: [Vec<BagEntry>; 5],
    pub pc: Vec<BagEntry>,
}

impl InventoryLedger {
    pub fn new(title: GameTitle) -> Self {
        InventoryLedger {
            title,
            red_bag: vec![],
            pockets: Default::default(),
            pc: vec![],
        }
    }

    /// Red: one list of 20 slots, 99 per stack (overflow opens a new slot). Emerald: pocket index 0..=4.
    pub fn add(
        &mut self,
        name: &str,
        qty: u32,
        key_item: bool,
        pocket: usize,
    ) -> Result<(), BagError> {
        match self.title {
            GameTitle::Red => {
                let mut left = qty;
                // top up existing stacks first
                for e in self
                    .red_bag
                    .iter_mut()
                    .filter(|e| e.name == name && e.qty < 99)
                {
                    let take = (99 - e.qty).min(left);
                    e.qty += take;
                    left -= take;
                }
                while left > 0 {
                    if self.red_bag.len() >= RED_BAG_SLOTS {
                        return Err(BagError::Full);
                    }
                    let take = left.min(99);
                    self.red_bag.push(BagEntry {
                        name: name.into(),
                        qty: take,
                        key_item,
                        done: false,
                    });
                    left -= take;
                }
                Ok(())
            }
            _ => {
                let cap = *EMERALD_POCKET_CAPS.get(pocket).ok_or(BagError::BadPocket)?;
                let p = &mut self.pockets[pocket];
                if let Some(e) = p.iter_mut().find(|e| e.name == name) {
                    e.qty = (e.qty + qty).min(99);
                    return Ok(());
                }
                if p.len() >= cap {
                    return Err(BagError::Full);
                }
                p.push(BagEntry {
                    name: name.into(),
                    qty,
                    key_item,
                    done: false,
                });
                Ok(())
            }
        }
    }

    pub fn occupied_slots(&self) -> usize {
        self.red_bag.len()
    }

    /// Red keeps >= 3 slots free (<= 17/20).
    pub fn red_reserve_ok(&self) -> bool {
        self.red_bag.len() <= RED_BAG_SLOTS - RED_RESERVED_FREE_SLOTS
    }

    pub fn mark_done(&mut self, name: &str) {
        for e in self.red_bag.iter_mut().filter(|e| e.name == name) {
            e.done = true;
        }
    }

    /// Past the reserve, finished key items (ticket, lift key, HM originals...) go to the PC at the next Center.
    pub fn pending_pc_deposits(&self) -> Vec<String> {
        if self.title != GameTitle::Red || self.red_reserve_ok() {
            return vec![];
        }
        self.red_bag
            .iter()
            .filter(|e| e.key_item && e.done)
            .map(|e| e.name.clone())
            .collect()
    }

    pub fn deposit(&mut self, name: &str) -> bool {
        if let Some(i) = self
            .red_bag
            .iter()
            .position(|e| e.name == name && e.key_item && e.done)
        {
            let e = self.red_bag.remove(i);
            self.pc.push(e);
            true
        } else {
            false
        }
    }

    /// Per-item buy cap that keeps one stack <= 90 (99-stack glitch avoidance).
    pub fn buy_cap(&self, name: &str) -> u32 {
        let have: u32 = self
            .red_bag
            .iter()
            .filter(|e| e.name == name)
            .map(|e| e.qty)
            .sum();
        RED_STACK_SAFE_MAX.saturating_sub(have)
    }
}

/// Gen1 balls are refused when the current PC box holds 20 Pokemon.
pub fn red_can_throw_ball(current_box_mons: usize) -> bool {
    current_box_mons < RED_PC_BOX_MONS
}

#[derive(Debug, Clone)]
pub struct HealItem {
    pub name: &'static str,
    pub price: u32,
    pub hp: u32,
}

impl HealItem {
    pub fn yen_per_hp(&self) -> f32 {
        self.price as f32 / self.hp as f32
    }
}

pub fn rank_healing(items: &[HealItem]) -> Vec<HealItem> {
    let mut v = items.to_vec();
    v.sort_by(|a, b| a.yen_per_hp().partial_cmp(&b.yen_per_hp()).unwrap());
    v
}

#[derive(Debug, Clone)]
pub struct EconomyLedger {
    pub title: GameTitle,
    pub money: u32,
    /// Red: Safari Zone HM03 + Gold Teeth done.
    pub safari_done: bool,
}

pub const RED_SAFARI_RESERVE: u32 = 1500;

impl EconomyLedger {
    pub fn reserve_floor(&self) -> u32 {
        if self.title == GameTitle::Red && !self.safari_done {
            RED_SAFARI_RESERVE
        } else {
            0
        }
    }
    pub fn can_spend(&self, amount: u32) -> bool {
        self.money.saturating_sub(amount) >= self.reserve_floor() && amount <= self.money
    }
    /// Both Red and Emerald lose floor(money / 2) on a whiteout.
    pub fn blackout_loss(money: u32) -> u32 {
        money / 2
    }
    pub fn simulate_blackouts(money: u32, n: u32) -> Vec<u32> {
        let mut m = money;
        (0..n)
            .map(|_| {
                m -= Self::blackout_loss(m);
                m
            })
            .collect()
    }
    /// Cash above the reserve that should be converted into supplies before a risky fight.
    pub fn pre_boss_hedge_amount(&self) -> u32 {
        self.money.saturating_sub(self.reserve_floor())
    }
}

#[derive(Debug, Default, Clone)]
pub struct SpatialLedger {
    pub item_picked: HashSet<(String, u32, u32)>,
    pub virtual_obstacles: HashSet<(String, u32, u32)>,
    pub blocked_gates: HashSet<(String, u32, u32)>,
}

impl SpatialLedger {
    pub fn pick(&mut self, map: &str, cell: (u32, u32)) {
        self.item_picked.insert((map.into(), cell.0, cell.1));
    }
    pub fn is_picked(&self, map: &str, cell: (u32, u32)) -> bool {
        self.item_picked
            .contains(&(map.to_string(), cell.0, cell.1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChoiceSource {
    Manual,
    /// Selected while the spotlight was lit: kept apart from manual statistics.
    Coach,
    PeekAndReturn,
    AbandonedOrDefeated,
}

#[derive(Debug, Default, Clone)]
pub struct UniversalChoiceBook {
    pub entries: Vec<(String, ChoiceSource)>,
    pub coach_entries: Vec<String>,
    pub friction_candidates: Vec<String>,
    pub inaccessible_media_pages: u32,
}

impl UniversalChoiceBook {
    pub fn record(&mut self, label: &str, src: ChoiceSource) {
        match src {
            ChoiceSource::Coach => self.coach_entries.push(label.into()),
            ChoiceSource::PeekAndReturn => {} // exempt from penalty and from stats
            ChoiceSource::AbandonedOrDefeated => self.friction_candidates.push(label.into()),
            ChoiceSource::Manual => self.entries.push((label.into(), src)),
        }
    }
    pub fn note_pure_pixel_page(&mut self) {
        self.inaccessible_media_pages += 1;
    }
}

/// Per-title counters used by bench reports.
pub fn summarize(inv: &InventoryLedger) -> BTreeMap<&'static str, usize> {
    let mut m = BTreeMap::new();
    m.insert("red_slots", inv.red_bag.len());
    m.insert("pc_items", inv.pc.len());
    m.insert("emerald_items", inv.pockets[0].len());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_bag_20_slots_stack_99_and_reserve() {
        let mut l = InventoryLedger::new(GameTitle::Red);
        for i in 0..13 {
            l.add(&format!("KEY{i}"), 1, true, 0).unwrap();
        }
        assert!(l.red_reserve_ok());
        for i in 0..4 {
            l.add(&format!("ITEM{i}"), 1, false, 0).unwrap();
        }
        assert_eq!(l.occupied_slots(), 17);
        assert!(l.red_reserve_ok());
        l.add("ITEMX", 1, false, 0).unwrap();
        assert!(!l.red_reserve_ok());
        l.mark_done("KEY0");
        l.mark_done("KEY1");
        assert_eq!(
            l.pending_pc_deposits(),
            vec!["KEY0".to_string(), "KEY1".to_string()]
        );
        assert!(l.deposit("KEY0"));
        assert!(
            !l.deposit("ITEM0"),
            "only finished key items may be deposited"
        );
        assert_eq!(l.occupied_slots(), 17);
        // fill and overflow
        l.add("A", 1, false, 0).unwrap();
        l.add("B", 1, false, 0).unwrap();
        l.add("C", 1, false, 0).unwrap();
        assert_eq!(l.add("D", 1, false, 0), Err(BagError::Full));
    }

    #[test]
    fn stack_overflow_opens_new_slot_and_buy_cap_90() {
        let mut l = InventoryLedger::new(GameTitle::Red);
        l.add("POTION", 99, false, 0).unwrap();
        l.add("POTION", 5, false, 0).unwrap();
        assert_eq!(l.occupied_slots(), 2);
        let mut m = InventoryLedger::new(GameTitle::Red);
        m.add("BALL", 40, false, 0).unwrap();
        assert_eq!(m.buy_cap("BALL"), 50);
        assert!(red_can_throw_ball(19) && !red_can_throw_ball(20));
    }

    #[test]
    fn emerald_pockets_are_independent() {
        let mut l = InventoryLedger::new(GameTitle::Emerald);
        for i in 0..30 {
            l.add(&format!("I{i}"), 1, false, 0).unwrap();
        }
        assert_eq!(l.add("I30", 1, false, 0), Err(BagError::Full));
        assert!(
            l.add("HM01", 1, true, 1).is_ok(),
            "key items have their own pocket"
        );
        assert_eq!(l.add("x", 1, false, 7), Err(BagError::BadPocket));
    }

    #[test]
    fn economy_reserve_blackout_and_heal_ranking() {
        let mut e = EconomyLedger {
            title: GameTitle::Red,
            money: 2000,
            safari_done: false,
        };
        assert_eq!(e.reserve_floor(), 1500);
        assert!(e.can_spend(500) && !e.can_spend(501));
        e.safari_done = true;
        assert!(e.can_spend(2000) && !e.can_spend(2001));
        assert_eq!(
            EconomyLedger::simulate_blackouts(4000, 4),
            vec![2000, 1000, 500, 250]
        );
        assert_eq!(
            EconomyLedger {
                title: GameTitle::Emerald,
                money: 1000,
                safari_done: false
            }
            .pre_boss_hedge_amount(),
            1000
        );
        let items = [
            HealItem {
                name: "Potion",
                price: 300,
                hp: 20,
            },
            HealItem {
                name: "Hyper Potion",
                price: 1200,
                hp: 200,
            },
            HealItem {
                name: "Fresh Water",
                price: 200,
                hp: 50,
            },
            HealItem {
                name: "Energy Root",
                price: 800,
                hp: 200,
            },
        ];
        let r = rank_healing(&items);
        assert_eq!(r[0].name, "Fresh Water");
        assert!((r[1].yen_per_hp() - 4.0).abs() < 1e-6 && r[1].name == "Energy Root");
        assert_eq!(r.last().unwrap().name, "Potion");
    }

    #[test]
    fn spatial_and_choice_books_separate_streams() {
        let mut s = SpatialLedger::default();
        s.pick("ROUTE_102", (3, 4));
        assert!(s.is_picked("ROUTE_102", (3, 4)) && !s.is_picked("ROUTE_103", (3, 4)));
        let mut c = UniversalChoiceBook::default();
        c.record("FIGHT", ChoiceSource::Manual);
        c.record("FIGHT", ChoiceSource::Coach);
        c.record("BAG", ChoiceSource::PeekAndReturn);
        c.record("RUN", ChoiceSource::AbandonedOrDefeated);
        c.note_pure_pixel_page();
        assert_eq!(
            (
                c.entries.len(),
                c.coach_entries.len(),
                c.friction_candidates.len(),
                c.inaccessible_media_pages
            ),
            (1, 1, 1, 1)
        );
    }
}
