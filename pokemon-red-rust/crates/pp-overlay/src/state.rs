//! Overlay controller contract: spoken-slot lock, F12 emergency blackout timing, IME composition.

use serde::{Deserialize, Serialize};

pub const SPOKEN_SLOT_LOCK_MS: i64 = 20_000;
pub const F12_BLACKOUT_BUDGET_US: u64 = 16_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayMode {
    Notified,
    Armed,
    Executed,
    Blackout,
}

#[derive(Debug)]
pub struct OverlayController {
    pub mode: OverlayMode,
    spoken: Option<(u8, i64)>,
    pub ime_composing: bool,
    pub f12_latencies_us: Vec<u64>,
    pub external_focus: bool,
}

impl Default for OverlayController {
    fn default() -> Self {
        OverlayController {
            mode: OverlayMode::Notified,
            spoken: None,
            ime_composing: false,
            f12_latencies_us: vec![],
            external_focus: false,
        }
    }
}

impl OverlayController {
    pub fn arm(&mut self) {
        self.mode = OverlayMode::Armed;
    }

    /// Voice mode: lock the spoken badge number for 20 s.
    pub fn lock_spoken(&mut self, number: u8, now_ms: i64) {
        self.spoken = Some((number, now_ms));
    }
    pub fn spoken_locked(&self, now_ms: i64) -> Option<u8> {
        self.spoken
            .filter(|(_, t)| now_ms - t < SPOKEN_SLOT_LOCK_MS)
            .map(|(n, _)| n)
    }
    /// Bitmask for StickyNumberer `locked_numbers` (bit n = number n).
    pub fn locked_mask(&self, now_ms: i64) -> u16 {
        self.spoken_locked(now_ms).map_or(0, |n| 1u16 << n)
    }

    /// External window activation must not drop an armed plan nor collapse the dock.
    pub fn on_external_focus(&mut self) {
        self.external_focus = true; // intentionally no mode change
    }
    pub fn collapses_to_pill(&self) -> bool {
        self.external_focus && self.mode != OverlayMode::Armed
    }

    /// Esc / Enter are deferred while a Korean IME composition is in progress.
    pub fn handle_key(&mut self, key: &str) -> bool {
        if key.eq_ignore_ascii_case("F12") {
            return true;
        }
        !(self.ime_composing && matches!(key, "Escape" | "Enter"))
    }

    /// F12: highest priority; records the measured latency.
    pub fn emergency_blackout(&mut self, measured_us: u64) -> bool {
        self.mode = OverlayMode::Blackout;
        self.f12_latencies_us.push(measured_us);
        measured_us <= F12_BLACKOUT_BUDGET_US
    }
    pub fn f12_p100_us(&self) -> u64 {
        self.f12_latencies_us.iter().copied().max().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_lock_expires_after_20s_and_feeds_mask() {
        let mut c = OverlayController::default();
        c.lock_spoken(3, 1000);
        assert_eq!(c.spoken_locked(20_999), Some(3));
        assert_eq!(c.spoken_locked(21_000), None);
        assert_eq!(c.locked_mask(5000), 1 << 3);
        assert_eq!(c.locked_mask(30_000), 0);
    }

    #[test]
    fn armed_survives_external_focus_and_ime_defers_escape() {
        let mut c = OverlayController::default();
        c.arm();
        c.on_external_focus();
        assert_eq!(c.mode, OverlayMode::Armed);
        assert!(
            !c.collapses_to_pill(),
            "armed dock must not fold into a pill"
        );
        c.ime_composing = true;
        assert!(!c.handle_key("Escape") && !c.handle_key("Enter"));
        assert!(c.handle_key("ArrowLeft"));
        assert!(c.handle_key("F12"), "F12 always handled");
        c.ime_composing = false;
        assert!(c.handle_key("Escape"));
    }

    #[test]
    fn f12_budget() {
        let mut c = OverlayController::default();
        assert!(c.emergency_blackout(9_000));
        assert!(!c.emergency_blackout(20_000));
        assert_eq!(c.f12_p100_us(), 20_000);
        assert_eq!(c.mode, OverlayMode::Blackout);
    }
}
