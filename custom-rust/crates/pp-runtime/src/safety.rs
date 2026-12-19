//! Hard interlocks SAF-01..05, ShopSpinboxGuard and CommitGuard. Model score never overrides these.

use pp_types::{Button, GameTitle, Rect};
use pp_vision::{CaptureVerdict, DELTA_MOVE_TOL};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SNAP_MOVE_HOLD: f32 = 0.12;
pub const MAX_CONSECUTIVE_CANCEL_LOOPS: u32 = 3;
pub const KEY_BOUNCE_MS: i64 = 45;
pub const SHOP_MAX_QTY: u32 = 10;
pub const SHOP_MAX_SPEND_FRAC: f64 = 0.35;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SafetyViolation {
    LayoutShift { snap_move: f32 },
    SurfaceChanged,
    NoopClickFault { count: u32 },
    CancelLoopStop,
    FocusStolen { front: String },
    Blackout,
    ShopKeyBlocked(String),
    ShopSpendBlocked(String),
}

/// SAF-01: hold (re-aim) when the target moved more than SNAP_MOVE_HOLD or the surface signature changed.
pub fn layout_shift_guard(
    planned: &Rect,
    now: &Rect,
    expected_sig: u64,
    current_sig: u64,
) -> Result<(), SafetyViolation> {
    if expected_sig != current_sig {
        return Err(SafetyViolation::SurfaceChanged);
    }
    let snap = planned.center_distance(now);
    if snap > SNAP_MOVE_HOLD {
        return Err(SafetyViolation::LayoutShift { snap_move: snap });
    }
    Ok(())
}

/// SAF-02: unchanged regions after input => NOOP_CLICK_FAULT; repeated cancels stop the macro.
#[derive(Debug, Default)]
pub struct NoopCancelGuard {
    pub noop_faults: u32,
    pub consecutive_cancels: u32,
}

impl NoopCancelGuard {
    pub fn record(&mut self, region_delta: f32, was_cancel: bool) -> Result<(), SafetyViolation> {
        if region_delta >= DELTA_MOVE_TOL {
            self.consecutive_cancels = 0;
            return Ok(());
        }
        self.noop_faults += 1;
        if was_cancel {
            self.consecutive_cancels += 1;
            if self.consecutive_cancels >= MAX_CONSECUTIVE_CANCEL_LOOPS {
                return Err(SafetyViolation::CancelLoopStop);
            }
        }
        Err(SafetyViolation::NoopClickFault {
            count: self.noop_faults,
        })
    }
}

/// SAF-03
pub struct FocusStealGuard {
    pub expected_window: String,
}

impl FocusStealGuard {
    pub fn check(&self, front_window: &str) -> Result<(), SafetyViolation> {
        if front_window == self.expected_window {
            Ok(())
        } else {
            Err(SafetyViolation::FocusStolen {
                front: front_window.to_string(),
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    Pass,
    Bounce,
    DeferIme,
}

/// SAF-04: key bounce removal, IME composition deferral, F12 always passes first.
#[derive(Debug, Default)]
pub struct KeyBounceImeGuard {
    last: HashMap<String, i64>,
}

impl KeyBounceImeGuard {
    pub fn admit(&mut self, key: &str, now_ms: i64, ime_composing: bool) -> Admit {
        if key.eq_ignore_ascii_case("F12") {
            return Admit::Pass;
        }
        if ime_composing {
            return Admit::DeferIme;
        }
        if let Some(&t) = self.last.get(key) {
            if now_ms - t < KEY_BOUNCE_MS {
                return Admit::Bounce;
            }
        }
        self.last.insert(key.to_string(), now_ms);
        Admit::Pass
    }
}

/// SAF-05: no inference / key bursts while the frame is black (portal, battle intro).
pub fn blackout_guard(v: CaptureVerdict) -> Result<(), SafetyViolation> {
    match v {
        CaptureVerdict::Readable => Ok(()),
        _ => Err(SafetyViolation::Blackout),
    }
}

// ----------------------------------------------------------------------------- shop
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemCategory {
    Medicine,
    Ball,
    Repel,
    Tm,
    Vitamin,
    Incense,
    Mail,
    Decor,
    BattleItem,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShopItem {
    pub name: String,
    pub price: u32,
    pub category: ItemCategory,
}

/// Blacklist: secret-base decor, mail, vitamins (9,800), incense (9,600), unneeded TMs.
pub fn purchase_blacklisted(item: &ShopItem, needed_tms: &[&str]) -> bool {
    match item.category {
        ItemCategory::Vitamin
        | ItemCategory::Incense
        | ItemCategory::Mail
        | ItemCategory::Decor => true,
        ItemCategory::Tm => !needed_tms.iter().any(|t| item.name.eq_ignore_ascii_case(t)),
        _ => item.price >= 9600,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopDepth {
    Root,
    ItemList,
    QuantitySpinbox { qty: u32 },
    Confirm { qty: u32 },
}

/// 4-depth modal FSM: root -> item list -> quantity spinbox (x01) -> confirm.
/// DOWN/LEFT/RIGHT at x01 wrap to the maximum quantity (Red: x99, Emerald: affordable max), so they never pass.
pub struct ShopSpinboxGuard {
    pub depth: ShopDepth,
    pub money: u32,
    pub reserve_floor: u32,
    pub unit_price: u32,
    pub max_qty: u32,
}

impl ShopSpinboxGuard {
    pub fn new(money: u32, reserve_floor: u32, unit_price: u32) -> Self {
        ShopSpinboxGuard {
            depth: ShopDepth::Root,
            money,
            reserve_floor,
            unit_price,
            max_qty: SHOP_MAX_QTY,
        }
    }

    pub fn enter_item_list(&mut self) {
        self.depth = ShopDepth::ItemList;
    }
    pub fn open_spinbox(&mut self) {
        self.depth = ShopDepth::QuantitySpinbox { qty: 1 };
    }

    fn spend_ok(&self, qty: u32) -> Result<(), SafetyViolation> {
        let total = qty.saturating_mul(self.unit_price);
        if total as f64 > self.money as f64 * SHOP_MAX_SPEND_FRAC {
            return Err(SafetyViolation::ShopSpendBlocked(format!(
                "total {total} exceeds 35% of {}",
                self.money
            )));
        }
        if self.money.saturating_sub(total) < self.reserve_floor {
            return Err(SafetyViolation::ShopSpendBlocked(format!(
                "would drop below reserve floor {}",
                self.reserve_floor
            )));
        }
        Ok(())
    }

    /// Filter one key. Returns the key to send, or the violation.
    pub fn filter_key(&mut self, key: Button) -> Result<Button, SafetyViolation> {
        match self.depth {
            ShopDepth::QuantitySpinbox { qty } => match key {
                Button::Down | Button::Left | Button::Right => {
                    Err(SafetyViolation::ShopKeyBlocked(format!(
                        "{} in spinbox wraps to max quantity",
                        key.as_str()
                    )))
                }
                Button::Up => {
                    if qty >= self.max_qty {
                        return Err(SafetyViolation::ShopKeyBlocked(format!(
                            "quantity cap {} reached",
                            self.max_qty
                        )));
                    }
                    self.spend_ok(qty + 1)?;
                    self.depth = ShopDepth::QuantitySpinbox { qty: qty + 1 };
                    Ok(key)
                }
                Button::A => {
                    self.spend_ok(qty)?;
                    self.depth = ShopDepth::Confirm { qty };
                    Ok(key)
                }
                Button::B => {
                    self.depth = ShopDepth::ItemList;
                    Ok(key)
                }
                _ => Err(SafetyViolation::ShopKeyBlocked(
                    "key not allowed in spinbox".into(),
                )),
            },
            ShopDepth::Confirm { qty } => match key {
                // the confirm step re-checks the spend so a stale state can never pay
                Button::A => {
                    self.spend_ok(qty)?;
                    self.depth = ShopDepth::ItemList;
                    Ok(key)
                }
                Button::B => {
                    self.depth = ShopDepth::ItemList;
                    Ok(key)
                }
                _ => Ok(key),
            },
            _ => Ok(key),
        }
    }

    /// After leaving the shop: B, B, then one step away from the clerk (prevents A re-entry loops).
    pub fn exit_macro(clerk_dir: Button) -> Vec<Button> {
        let away = match clerk_dir {
            Button::Up => Button::Down,
            Button::Down => Button::Up,
            Button::Left => Button::Right,
            Button::Right => Button::Left,
            other => other,
        };
        vec![Button::B, Button::B, away]
    }
}

// ----------------------------------------------------------------------------- commit guard
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RiskyAction {
    MasterBall,
    MoveDelete,
    Terastallize,
    CatchGhostMarowak,
    RareKeyItemUse(String),
    BuyBlacklisted,
    OverwriteMove { important: bool },
    Normal,
}

/// True => one-tap fast exit is disabled and explicit confirmation is required.
pub fn commit_guard_needed(a: &RiskyAction) -> bool {
    !matches!(
        a,
        RiskyAction::Normal | RiskyAction::OverwriteMove { important: false }
    )
}

pub fn title_has_shoulders(t: GameTitle) -> bool {
    t != GameTitle::Red
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_shift_hold_and_surface_change() {
        let a = Rect::new(0.2, 0.2, 0.2, 0.1);
        assert!(layout_shift_guard(&a, &Rect::new(0.25, 0.2, 0.2, 0.1), 1, 1).is_ok());
        assert!(matches!(
            layout_shift_guard(&a, &Rect::new(0.5, 0.2, 0.2, 0.1), 1, 1),
            Err(SafetyViolation::LayoutShift { .. })
        ));
        assert_eq!(
            layout_shift_guard(&a, &a, 1, 2),
            Err(SafetyViolation::SurfaceChanged)
        );
    }

    #[test]
    fn noop_faults_accumulate_and_cancel_loop_stops() {
        let mut g = NoopCancelGuard::default();
        assert!(g.record(0.5, false).is_ok());
        assert!(matches!(
            g.record(0.0, true),
            Err(SafetyViolation::NoopClickFault { count: 1 })
        ));
        assert!(matches!(
            g.record(0.0, true),
            Err(SafetyViolation::NoopClickFault { count: 2 })
        ));
        assert_eq!(g.record(0.0, true), Err(SafetyViolation::CancelLoopStop));
        assert!(g.record(0.3, false).is_ok());
        assert_eq!(g.consecutive_cancels, 0);
    }

    #[test]
    fn focus_bounce_ime_and_f12() {
        let f = FocusStealGuard {
            expected_window: "mGBA".into(),
        };
        assert!(f.check("mGBA").is_ok() && f.check("Slack").is_err());
        let mut k = KeyBounceImeGuard::default();
        assert_eq!(k.admit("A", 1000, false), Admit::Pass);
        assert_eq!(k.admit("A", 1030, false), Admit::Bounce);
        assert_eq!(k.admit("A", 1100, false), Admit::Pass);
        assert_eq!(k.admit("Enter", 1100, true), Admit::DeferIme);
        assert_eq!(
            k.admit("F12", 1101, true),
            Admit::Pass,
            "F12 passes even during IME composition"
        );
        assert!(
            blackout_guard(CaptureVerdict::Skip).is_err()
                && blackout_guard(CaptureVerdict::Readable).is_ok()
        );
    }

    #[test]
    fn spinbox_blocks_down_left_right_and_caps_up() {
        let mut g = ShopSpinboxGuard::new(12_450, 0, 200);
        g.enter_item_list();
        g.open_spinbox();
        for k in [Button::Down, Button::Left, Button::Right] {
            assert!(
                matches!(g.filter_key(k), Err(SafetyViolation::ShopKeyBlocked(_))),
                "{k:?}"
            );
        }
        // DOWN, A, A would have bought 62 balls (12,400). Now it cannot even start.
        assert!(g.filter_key(Button::Up).is_ok());
        assert_eq!(g.depth, ShopDepth::QuantitySpinbox { qty: 2 });
        assert!(g.filter_key(Button::A).is_ok());
        assert_eq!(g.depth, ShopDepth::Confirm { qty: 2 });
        assert!(g.filter_key(Button::A).is_ok());
        assert_eq!(g.depth, ShopDepth::ItemList);
    }

    #[test]
    fn spend_cap_reserve_floor_and_qty_cap() {
        let mut g = ShopSpinboxGuard::new(1000, 0, 200); // 35% = 350 -> max 1 item
        g.open_spinbox();
        assert!(matches!(
            g.filter_key(Button::Up),
            Err(SafetyViolation::ShopSpendBlocked(_))
        ));
        assert!(g.filter_key(Button::A).is_ok());
        let mut r = ShopSpinboxGuard::new(1600, 1500, 200); // reserve 1500 leaves only 100
        r.open_spinbox();
        assert!(matches!(
            r.filter_key(Button::A),
            Err(SafetyViolation::ShopSpendBlocked(_))
        ));
        let mut big = ShopSpinboxGuard::new(1_000_000, 0, 10);
        big.open_spinbox();
        for _ in 0..9 {
            assert!(big.filter_key(Button::Up).is_ok());
        }
        assert!(
            matches!(
                big.filter_key(Button::Up),
                Err(SafetyViolation::ShopKeyBlocked(_))
            ),
            "qty cap 10"
        );
    }

    #[test]
    fn exit_macro_steps_away_from_clerk() {
        assert_eq!(
            ShopSpinboxGuard::exit_macro(Button::Up),
            vec![Button::B, Button::B, Button::Down]
        );
        assert_eq!(ShopSpinboxGuard::exit_macro(Button::Left)[2], Button::Right);
    }

    #[test]
    fn blacklist_and_commit_guard() {
        let v = ShopItem {
            name: "Protein".into(),
            price: 9800,
            category: ItemCategory::Vitamin,
        };
        let mail = ShopItem {
            name: "Wave Mail".into(),
            price: 50,
            category: ItemCategory::Mail,
        };
        let tm = ShopItem {
            name: "TM33".into(),
            price: 3000,
            category: ItemCategory::Tm,
        };
        let pot = ShopItem {
            name: "Potion".into(),
            price: 300,
            category: ItemCategory::Medicine,
        };
        assert!(purchase_blacklisted(&v, &[]) && purchase_blacklisted(&mail, &[]));
        assert!(purchase_blacklisted(&tm, &[]) && !purchase_blacklisted(&tm, &["TM33"]));
        assert!(!purchase_blacklisted(&pot, &[]));
        assert!(
            commit_guard_needed(&RiskyAction::MasterBall)
                && commit_guard_needed(&RiskyAction::CatchGhostMarowak)
        );
        assert!(commit_guard_needed(&RiskyAction::OverwriteMove {
            important: true
        }));
        assert!(!commit_guard_needed(&RiskyAction::Normal));
        assert!(!title_has_shoulders(GameTitle::Red));
    }
}
