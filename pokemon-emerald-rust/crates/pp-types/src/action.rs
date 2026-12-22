use crate::screen::{GameTitle, Polarity, ResolvedPlane, TypeError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    Start,
    Select,
    L,
    R,
    Wait,
}

impl Button {
    /// Strict parse: unknown strings are an error, never silently `A`.
    pub fn parse_strict(s: &str) -> Result<Button, TypeError> {
        Ok(match s.trim().to_ascii_uppercase().as_str() {
            "UP" => Button::Up,
            "DOWN" => Button::Down,
            "LEFT" => Button::Left,
            "RIGHT" => Button::Right,
            "A" => Button::A,
            "B" => Button::B,
            "START" => Button::Start,
            "SELECT" => Button::Select,
            "L" => Button::L,
            "R" => Button::R,
            "WAIT" => Button::Wait,
            other => return Err(TypeError::UnknownButton(other.to_string())),
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Button::Up => "UP",
            Button::Down => "DOWN",
            Button::Left => "LEFT",
            Button::Right => "RIGHT",
            Button::A => "A",
            Button::B => "B",
            Button::Start => "START",
            Button::Select => "SELECT",
            Button::L => "L",
            Button::R => "R",
            Button::Wait => "WAIT",
        }
    }
    /// Red (GBC) has no shoulder buttons: the server rejects L/R.
    pub fn is_valid_for(self, title: GameTitle) -> bool {
        !(title == GameTitle::Red && matches!(self, Button::L | Button::R))
    }
    pub fn check_for(self, title: GameTitle) -> Result<Button, TypeError> {
        if self.is_valid_for(title) {
            Ok(self)
        } else {
            Err(TypeError::InvalidForTitle(self, title))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn is_finite(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.w.is_finite()
            && self.h.is_finite()
            && self.w >= 0.0
            && self.h >= 0.0
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
    pub fn area(&self) -> f32 {
        self.w * self.h
    }
    pub fn intersection_area(&self, o: &Rect) -> f32 {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        ((x1 - x0).max(0.0)) * ((y1 - y0).max(0.0))
    }
    pub fn iou(&self, o: &Rect) -> f32 {
        let inter = self.intersection_area(o);
        let uni = self.area() + o.area() - inter;
        if uni <= 0.0 {
            0.0
        } else {
            inter / uni
        }
    }
    pub fn center_distance(&self, o: &Rect) -> f32 {
        let (ax, ay) = self.center();
        let (bx, by) = o.center();
        ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt()
    }
    /// Fraction of this rect that lies inside `viewport`.
    pub fn visible_ratio(&self, viewport: &Rect) -> f32 {
        let a = self.area();
        if a <= 0.0 {
            0.0
        } else {
            (self.intersection_area(viewport) / a).clamp(0.0, 1.0)
        }
    }
}

/// Plan emitted by the decision core; the only thing the runtime may execute (PRD 10.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionSlotPlan {
    pub button: Polarity,
    pub target_badge_num: Option<u8>,
    pub target_rect: Rect,
    pub prototype_key_hash: u64,
    pub candidate_id: u32,
    pub label: String,
    pub net_score: f32,
    pub margin_over_runner_up: f32,
    pub require_pre_scroll: bool,
    pub commit_guard: bool,
    pub resolved_plane: ResolvedPlane,
    pub frame_seq: u64,
    pub expected_surface_sig: u64,
    pub plan_hash: u64,
    pub expires_at_ms: i64,
    pub action_generation: u64,
    pub macro_buttons: Vec<Button>,
}

impl ActionSlotPlan {
    /// NaN/Inf in scores or coordinates invalidates the plan (NMS-10).
    pub fn validate_finite(&self) -> Result<(), TypeError> {
        if !self.net_score.is_finite() {
            return Err(TypeError::NonFinite("net_score"));
        }
        if !self.margin_over_runner_up.is_finite() {
            return Err(TypeError::NonFinite("margin_over_runner_up"));
        }
        if !self.target_rect.is_finite() {
            return Err(TypeError::NonFinite("target_rect"));
        }
        Ok(())
    }

    /// Deterministic content hash binding Armed → Executed.
    pub fn compute_hash(&self) -> u64 {
        let mut h = Sha256::new();
        h.update([self.button as u8]);
        h.update(self.candidate_id.to_le_bytes());
        h.update(self.label.as_bytes());
        h.update(self.prototype_key_hash.to_le_bytes());
        h.update(self.frame_seq.to_le_bytes());
        h.update(self.expected_surface_sig.to_le_bytes());
        h.update(self.action_generation.to_le_bytes());
        for v in [
            self.target_rect.x,
            self.target_rect.y,
            self.target_rect.w,
            self.target_rect.h,
            self.net_score,
        ] {
            h.update(v.to_bits().to_le_bytes());
        }
        for b in &self.macro_buttons {
            h.update(b.as_str().as_bytes());
        }
        let d = h.finalize();
        u64::from_le_bytes(d[..8].try_into().unwrap())
    }

    pub fn seal(mut self) -> Self {
        self.plan_hash = self.compute_hash();
        self
    }
}
