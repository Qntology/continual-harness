//! Surface signatures and frame-delta measurement (`DELTA_MOVE_TOL`).

use pp_types::ScreenKind;

/// Mean luma delta below this after a move input means "nothing moved" (invisible wall / noop click).
pub const DELTA_MOVE_TOL: f32 = 0.002;

pub fn luma_from_rgb(rgb: &[u8]) -> Vec<u8> {
    rgb.chunks_exact(3)
        .map(|p| ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as u8)
        .collect()
}

/// Mean absolute luma difference normalised to 0..1.
pub fn frame_luma_delta(prev: &[u8], curr: &[u8]) -> f32 {
    if prev.len() != curr.len() || prev.is_empty() {
        return 1.0;
    }
    let s: u64 = prev
        .iter()
        .zip(curr)
        .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs() as u64)
        .sum();
    s as f32 / (prev.len() as f32 * 255.0)
}

pub fn moved(prev: &[u8], curr: &[u8]) -> bool {
    frame_luma_delta(prev, curr) >= DELTA_MOVE_TOL
}

fn fnv1a(mut h: u64, bytes: &[u8]) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Signature = resolution + screen kind + 8x8 block-mean luma quantised to 16 levels.
pub fn surface_signature(luma: &[u8], w: u32, h: u32, screen: ScreenKind) -> u64 {
    let mut s = 0xcbf29ce484222325u64;
    s = fnv1a(s, &w.to_le_bytes());
    s = fnv1a(s, &h.to_le_bytes());
    s = fnv1a(s, screen.key().as_bytes());
    if luma.len() == (w * h) as usize && w >= 8 && h >= 8 {
        for by in 0..8u32 {
            for bx in 0..8u32 {
                let (x0, x1) = (bx * w / 8, (bx + 1) * w / 8);
                let (y0, y1) = (by * h / 8, (by + 1) * h / 8);
                let (mut sum, mut n) = (0u64, 0u64);
                for y in y0..y1 {
                    for x in x0..x1 {
                        sum += luma[(y * w + x) as usize] as u64;
                        n += 1;
                    }
                }
                s = fnv1a(s, &[((sum / n.max(1)) >> 4) as u8]);
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_frames_are_not_a_move() {
        let a = vec![100u8; 1000];
        assert!(!moved(&a, &a));
        let mut b = a.clone();
        for v in b.iter_mut().take(100) {
            *v = 200;
        }
        assert!(moved(&a, &b));
        assert_eq!(frame_luma_delta(&a, &a[..10]), 1.0);
    }

    #[test]
    fn signature_depends_on_screen_and_content() {
        let l = vec![50u8; 64 * 64];
        let s1 = surface_signature(&l, 64, 64, ScreenKind::BattleRoot);
        let s2 = surface_signature(&l, 64, 64, ScreenKind::BagScroll);
        assert_ne!(s1, s2);
        let mut l2 = l.clone();
        for v in l2.iter_mut().take(64 * 32) {
            *v = 250;
        }
        assert_ne!(s1, surface_signature(&l2, 64, 64, ScreenKind::BattleRoot));
        assert_eq!(s1, surface_signature(&l, 64, 64, ScreenKind::BattleRoot));
    }
}
