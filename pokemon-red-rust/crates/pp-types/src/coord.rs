use crate::action::Rect;
use serde::{Deserialize, Serialize};

/// Fixed input geometries. Integer metatile modes align one 16x16 game tile to exactly one 28x28
/// merge group (14px patch x merge 2), scale 1.75.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoordMode {
    RedIntegerMetatile,
    EmeraldIntegerMetatile,
    Handheld480x320,
    WebShowdown640x360Padded,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CoordTransform {
    pub mode: CoordMode,
    pub src_w: u32,
    pub src_h: u32,
    pub model_w: u32,
    pub model_h: u32,
    pub cell_px: u32,
    pub cols: u32,
    pub rows: u32,
    pub ego: Option<(u32, u32)>,
    /// First padded (invalid) model row; `model_h` when there is no padding.
    pub pad_from_y: u32,
}

impl CoordTransform {
    pub fn new(mode: CoordMode) -> CoordTransform {
        match mode {
            CoordMode::RedIntegerMetatile => CoordTransform {
                mode,
                src_w: 160,
                src_h: 144,
                model_w: 280,
                model_h: 252,
                cell_px: 28,
                cols: 10,
                rows: 9,
                ego: Some((4, 4)),
                pad_from_y: 252,
            },
            CoordMode::EmeraldIntegerMetatile => CoordTransform {
                mode,
                src_w: 240,
                src_h: 160,
                model_w: 420,
                model_h: 280,
                cell_px: 28,
                cols: 15,
                rows: 10,
                ego: Some((7, 4)),
                pad_from_y: 280,
            },
            CoordMode::Handheld480x320 => CoordTransform {
                mode,
                src_w: 480,
                src_h: 320,
                model_w: 480,
                model_h: 320,
                cell_px: 16,
                cols: 30,
                rows: 20,
                ego: None,
                pad_from_y: 320,
            },
            CoordMode::WebShowdown640x360Padded => CoordTransform {
                mode,
                src_w: 640,
                src_h: 360,
                model_w: 640,
                model_h: 384,
                cell_px: 16,
                cols: 40,
                rows: 24,
                ego: None,
                pad_from_y: 360,
            },
        }
    }

    pub fn scale_x(&self) -> f32 {
        self.model_w as f32 / self.src_w as f32
    }
    pub fn scale_y(&self) -> f32 {
        match self.mode {
            CoordMode::WebShowdown640x360Padded => 1.0,
            _ => self.model_h as f32 / self.src_h as f32,
        }
    }

    pub fn src_to_model(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.scale_x(), y * self.scale_y())
    }
    pub fn model_to_src(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.scale_x(), y / self.scale_y())
    }
    pub fn src_to_norm(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.src_w as f32, y / self.src_h as f32)
    }
    pub fn norm_to_src(&self, nx: f32, ny: f32) -> (f32, f32) {
        (nx * self.src_w as f32, ny * self.src_h as f32)
    }
    /// Model rect -> original click rect.
    pub fn model_rect_to_src(&self, r: &Rect) -> Rect {
        let (x, y) = self.model_to_src(r.x, r.y);
        Rect::new(x, y, r.w / self.scale_x(), r.h / self.scale_y())
    }
    pub fn is_padding_row(&self, model_y: f32) -> bool {
        model_y >= self.pad_from_y as f32
    }
    /// Walk-cell index of a model-space point.
    pub fn cell_of(&self, model_x: f32, model_y: f32) -> Option<(u32, u32)> {
        if model_x < 0.0 || model_y < 0.0 || self.is_padding_row(model_y) {
            return None;
        }
        let c = (model_x / self.cell_px as f32) as u32;
        let r = (model_y / self.cell_px as f32) as u32;
        (c < self.cols && r < self.rows).then_some((c, r))
    }
}
