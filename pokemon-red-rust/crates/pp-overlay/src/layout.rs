//! Dock / scrim geometry. Pure maths so the no-clipping, 56px and DPI rules are testable without a window.

use pp_types::Rect;
use serde::{Deserialize, Serialize};

pub const MIN_HITBOX_PX: f32 = 56.0;
pub const SCRIM_RGBA: (u8, u8, u8, f32) = (6, 7, 10, 0.78);

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Monitor {
    /// Physical-pixel origin; may be negative (monitor left of / above the primary).
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// 1.0 = 100 %, 1.5 = 150 % ...
    pub scale: f32,
}

impl Monitor {
    pub fn right(&self) -> i32 {
        self.x + self.w as i32
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h as i32
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl PxRect {
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn inside(&self, m: &Monitor) -> bool {
        self.x >= m.x && self.y >= m.y && self.right() <= m.right() && self.bottom() <= m.bottom()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockLayout {
    pub dock: PxRect,
    pub battle_btn: PxRect,
    pub move_btn: PxRect,
}

/// Dock the two buttons along the bottom edge of the game window, clamped into the monitor holding
/// the window centre. Hit boxes are never smaller than 56 physical-density-independent px.
pub fn layout_dock(game_window: &PxRect, monitors: &[Monitor]) -> Option<(DockLayout, usize)> {
    let cx = game_window.x + game_window.w / 2;
    let cy = game_window.y + game_window.h / 2;
    let mi = monitors.iter().position(|m| m.contains(cx, cy))?;
    let m = &monitors[mi];
    let side = (MIN_HITBOX_PX * m.scale).ceil() as i32;
    let gap = (8.0 * m.scale).ceil() as i32;
    let dock_w = side * 2 + gap * 3;
    let dock_h = side + gap * 2;
    let mut x = game_window.x + (game_window.w - dock_w) / 2;
    let mut y = game_window.bottom() + gap;
    if y + dock_h > m.bottom() {
        y = game_window.bottom() - dock_h - gap; // not enough room below: dock inside the window bottom
    }
    x = x.clamp(m.x, (m.right() - dock_w).max(m.x));
    y = y.clamp(m.y, (m.bottom() - dock_h).max(m.y));
    let dock = PxRect {
        x,
        y,
        w: dock_w,
        h: dock_h,
    };
    let battle_btn = PxRect {
        x: x + gap,
        y: y + gap,
        w: side,
        h: side,
    };
    let move_btn = PxRect {
        x: x + gap * 2 + side,
        y: y + gap,
        w: side,
        h: side,
    };
    Some((
        DockLayout {
            dock,
            battle_btn,
            move_btn,
        },
        mi,
    ))
}

/// Spotlight cut-out around a normalised target rect inside the game window; evenodd = scrim minus hole.
pub fn cutout_for(target_norm: &Rect, game_window: &PxRect, ring_px: i32) -> PxRect {
    let x = game_window.x + (target_norm.x * game_window.w as f32) as i32 - ring_px;
    let y = game_window.y + (target_norm.y * game_window.h as f32) as i32 - ring_px;
    PxRect {
        x,
        y,
        w: (target_norm.w * game_window.w as f32) as i32 + ring_px * 2,
        h: (target_norm.h * game_window.h as f32) as i32 + ring_px * 2,
    }
}

/// Number of pixels of `r` that fall outside every monitor's union bounding check (0 = no clipping).
pub fn clipped_px(r: &PxRect, monitors: &[Monitor]) -> i64 {
    let total = r.w as i64 * r.h as i64;
    let mut covered = 0i64;
    for m in monitors {
        let x0 = r.x.max(m.x);
        let y0 = r.y.max(m.y);
        let x1 = r.right().min(m.right());
        let y1 = r.bottom().min(m.bottom());
        if x1 > x0 && y1 > y0 {
            covered += (x1 - x0) as i64 * (y1 - y0) as i64;
        }
    }
    (total - covered).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mons() -> Vec<Monitor> {
        vec![
            Monitor {
                x: -1920,
                y: 0,
                w: 1920,
                h: 1080,
                scale: 1.0,
            },
            Monitor {
                x: 0,
                y: 0,
                w: 2560,
                h: 1440,
                scale: 1.5,
            },
        ]
    }

    #[test]
    fn buttons_meet_56px_at_every_scale_and_never_clip() {
        for (win, expect_scale) in [
            (
                PxRect {
                    x: -1500,
                    y: 100,
                    w: 800,
                    h: 600,
                },
                1.0f32,
            ),
            (
                PxRect {
                    x: 300,
                    y: 200,
                    w: 960,
                    h: 640,
                },
                1.5,
            ),
        ] {
            let (l, mi) = layout_dock(&win, &mons()).unwrap();
            assert_eq!(mons()[mi].scale, expect_scale);
            for b in [l.battle_btn, l.move_btn] {
                assert!(
                    b.w as f32 >= MIN_HITBOX_PX * expect_scale - 0.01
                        && b.h as f32 >= MIN_HITBOX_PX * expect_scale - 0.01,
                    "{b:?}"
                );
                assert_eq!(clipped_px(&b, &mons()), 0);
            }
            assert!(l.dock.inside(&mons()[mi]));
            assert!(
                l.battle_btn.right() <= l.move_btn.x,
                "buttons do not overlap"
            );
        }
    }

    #[test]
    fn window_at_monitor_bottom_docks_inside() {
        let win = PxRect {
            x: 100,
            y: 800,
            w: 800,
            h: 640,
        }; // bottom == monitor bottom (1440)
        let (l, mi) = layout_dock(&win, &mons()).unwrap();
        assert!(l.dock.inside(&mons()[mi]));
        assert_eq!(clipped_px(&l.dock, &mons()), 0);
    }

    #[test]
    fn negative_coordinates_and_offscreen_window() {
        assert!(layout_dock(
            &PxRect {
                x: 9000,
                y: 9000,
                w: 10,
                h: 10
            },
            &mons()
        )
        .is_none());
        let c = cutout_for(
            &Rect::new(0.5, 0.5, 0.1, 0.1),
            &PxRect {
                x: -1000,
                y: 0,
                w: 1000,
                h: 500,
            },
            6,
        );
        assert_eq!((c.x, c.y), (-506, 244));
        assert!(
            clipped_px(
                &PxRect {
                    x: -2000,
                    y: 0,
                    w: 200,
                    h: 50
                },
                &mons()
            ) > 0
        );
    }

    #[test]
    fn scrim_constant_matches_spec() {
        assert_eq!(SCRIM_RGBA, (6, 7, 10, 0.78));
    }
}
