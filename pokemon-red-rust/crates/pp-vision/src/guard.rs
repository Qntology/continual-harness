//! CaptureGuard (blackout frames never reach inference), SpinnerSuppressor, PerforationPolicy.

use pp_types::{Rect, ScreenKind};
use std::collections::HashMap;

pub const BLACK_LUMA_MAX: u8 = 8;
pub const BLACK_FRAME_RATIO: f32 = 0.995;
pub const BLACKOUT_FRAMES: u32 = 3;

pub fn black_frame(luma: &[u8]) -> bool {
    !luma.is_empty()
        && luma.iter().filter(|v| **v <= BLACK_LUMA_MAX).count() as f32
            >= BLACK_FRAME_RATIO * luma.len() as f32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureVerdict {
    Readable,
    Skip,
    Blocked { by_flag: bool },
}

#[derive(Debug, Clone, Default)]
pub struct CaptureGuard {
    window: Option<String>,
    black_run: u32,
    blocked: bool,
}

impl CaptureGuard {
    pub fn new() -> CaptureGuard {
        CaptureGuard::default()
    }
    pub fn observe(
        &mut self,
        window: &str,
        capture_protected: bool,
        luma: &[u8],
    ) -> CaptureVerdict {
        if self.window.as_deref() != Some(window) {
            self.window = Some(window.to_string());
            self.black_run = 0;
            self.blocked = false;
        }
        if capture_protected {
            self.blocked = true;
            return CaptureVerdict::Blocked { by_flag: true };
        }
        if !black_frame(luma) {
            self.black_run = 0;
            self.blocked = false;
            return CaptureVerdict::Readable;
        }
        self.black_run += 1;
        if self.blocked || self.black_run >= BLACKOUT_FRAMES {
            self.blocked = true;
            return CaptureVerdict::Blocked { by_flag: false };
        }
        CaptureVerdict::Skip
    }
    /// For portals / battle transitions: true while inference and key bursts must pause.
    pub fn in_blackout(&self) -> bool {
        self.black_run > 0 || self.blocked
    }
}

/// Suppresses candidates that blink in place (dialog wait arrow).
#[derive(Debug, Clone, Default)]
pub struct SpinnerSuppressor {
    window_ms: i64,
    min_toggles: u32,
    // key -> (last_present, toggles, window_start_ms)
    state: HashMap<(i32, i32), (bool, u32, i64)>,
}

impl SpinnerSuppressor {
    pub fn new() -> SpinnerSuppressor {
        SpinnerSuppressor {
            window_ms: 2000,
            min_toggles: 2,
            state: HashMap::new(),
        }
    }
    fn key(r: &Rect) -> (i32, i32) {
        let (cx, cy) = r.center();
        ((cx * 40.0).round() as i32, (cy * 40.0).round() as i32)
    }
    pub fn observe(&mut self, now_ms: i64, rect: &Rect, present: bool) {
        let k = Self::key(rect);
        let e = self.state.entry(k).or_insert((present, 0, now_ms));
        if now_ms - e.2 > self.window_ms {
            *e = (present, 0, now_ms);
        }
        if e.0 != present {
            e.1 += 1;
            e.0 = present;
        }
    }
    pub fn is_spinner(&self, rect: &Rect) -> bool {
        self.state
            .get(&Self::key(rect))
            .map_or(false, |e| e.1 >= self.min_toggles)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerforationPolicy {
    /// Full pass over every patch.
    Off,
    /// Incremental / perforated pass (same screen as last frame).
    Auto,
}

#[derive(Debug, Clone, Default)]
pub struct LiveNavPassPlanner {
    last: Option<ScreenKind>,
}

impl LiveNavPassPlanner {
    pub fn new() -> LiveNavPassPlanner {
        LiveNavPassPlanner::default()
    }
    /// First frame of a new screen_key forces a full scan.
    pub fn plan(&mut self, screen: ScreenKind) -> PerforationPolicy {
        let p = if self.last == Some(screen) {
            PerforationPolicy::Auto
        } else {
            PerforationPolicy::Off
        };
        self.last = Some(screen);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_frames_never_reach_vision_and_a_run_blocks() {
        let black = vec![0u8; 10_000];
        let mut dark_mode = vec![30u8; 10_000];
        for v in dark_mode.iter_mut().step_by(7) {
            *v = 220;
        }
        assert!(black_frame(&black) && !black_frame(&dark_mode) && !black_frame(&[]));
        let mut g = CaptureGuard::new();
        assert_eq!(g.observe("emu", false, &black), CaptureVerdict::Skip);
        assert_eq!(g.observe("emu", false, &black), CaptureVerdict::Skip);
        assert_eq!(
            g.observe("emu", false, &black),
            CaptureVerdict::Blocked { by_flag: false }
        );
        assert_eq!(
            g.observe("emu", false, &dark_mode),
            CaptureVerdict::Readable
        );
        assert_eq!(g.observe("emu", false, &black), CaptureVerdict::Skip);
        assert_eq!(
            g.observe("emu", false, &dark_mode),
            CaptureVerdict::Readable
        );
        assert!(!g.in_blackout());
        assert_eq!(
            g.observe("x", true, &dark_mode),
            CaptureVerdict::Blocked { by_flag: true }
        );
    }

    #[test]
    fn spinner_blinking_in_place_is_suppressed() {
        let mut s = SpinnerSuppressor::new();
        let arrow = Rect::new(0.9, 0.9, 0.03, 0.03);
        let steady = Rect::new(0.1, 0.1, 0.1, 0.1);
        for (i, p) in [true, false, true, false].iter().enumerate() {
            s.observe(i as i64 * 400, &arrow, *p);
            s.observe(i as i64 * 400, &steady, true);
        }
        assert!(s.is_spinner(&arrow));
        assert!(!s.is_spinner(&steady));
    }

    #[test]
    fn new_screen_forces_full_pass() {
        let mut p = LiveNavPassPlanner::new();
        assert_eq!(p.plan(ScreenKind::FieldOverworld), PerforationPolicy::Off);
        assert_eq!(p.plan(ScreenKind::FieldOverworld), PerforationPolicy::Auto);
        assert_eq!(p.plan(ScreenKind::BattleRoot), PerforationPolicy::Off);
    }
}
