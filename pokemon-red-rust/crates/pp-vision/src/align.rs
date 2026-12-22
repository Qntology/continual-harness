//! Integer metatile alignment: one 16x16 game tile becomes exactly one 28x28 merge group
//! (14 px patch x merge 2), scale 1.75. Unaligned resizes smear a tile across neighbouring patches.

use pp_types::{CoordMode, CoordTransform, GameTitle};

fn mode_for(title: GameTitle) -> Option<CoordMode> {
    match title {
        GameTitle::Red => Some(CoordMode::RedIntegerMetatile),
        GameTitle::Emerald => Some(CoordMode::EmeraldIntegerMetatile),
        GameTitle::Showdown => None,
    }
}

pub fn transform_for(title: GameTitle) -> Option<CoordTransform> {
    mode_for(title).map(CoordTransform::new)
}

/// Nearest-neighbour 1.75x upscale of an RGB frame (src 160x144 or 240x160).
/// Because 16 * 1.75 = 28 exactly, tile edges land on merge-group edges.
pub fn align_frame_to_merge_grid(
    rgb: &[u8],
    w: u32,
    h: u32,
    title: GameTitle,
) -> Result<(Vec<u8>, u32, u32), String> {
    let t = transform_for(title)
        .ok_or_else(|| "Showdown frames use the padded web transform".to_string())?;
    if (w, h) != (t.src_w, t.src_h) {
        return Err(format!(
            "expected {}x{} frame for {title:?}, got {w}x{h}",
            t.src_w, t.src_h
        ));
    }
    if rgb.len() != (w * h * 3) as usize {
        return Err("rgb length mismatch".into());
    }
    let (ow, oh) = (t.model_w, t.model_h);
    let mut out = vec![0u8; (ow * oh * 3) as usize];
    for y in 0..oh {
        let sy = y * 4 / 7;
        for x in 0..ow {
            let sx = x * 4 / 7;
            let si = ((sy * w + sx) * 3) as usize;
            let di = ((y * ow + x) * 3) as usize;
            out[di..di + 3].copy_from_slice(&rgb[si..si + 3]);
        }
    }
    Ok((out, ow, oh))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TilePurity {
    /// Largest single-cell share of the tile's mass (1.0 = fully contained in one patch group).
    pub peak_purity: f32,
    /// Neighbouring cells touched beyond the primary one.
    pub bleed_cells: u32,
}

fn axis_shares(start: f32, end: f32, cell: f32) -> Vec<f32> {
    let first = (start / cell).floor() as i32;
    let last = ((end - 1e-4) / cell).floor() as i32;
    let total = end - start;
    (first..=last)
        .map(|c| {
            let lo = start.max(c as f32 * cell);
            let hi = end.min((c + 1) as f32 * cell);
            ((hi - lo).max(0.0)) / total
        })
        .collect()
}

/// Analytic purity of one 16x16 tile at source cell (col,row).
/// `aligned = true`: 1.75x scale, 28 px cells. `aligned = false`: naive resize to 224x224, 14 px patches.
pub fn measure_single_tile_purity(title: GameTitle, tile: (u32, u32), aligned: bool) -> TilePurity {
    let (sw, sh) = match title {
        GameTitle::Red => (160.0f32, 144.0f32),
        _ => (240.0, 160.0),
    };
    let (sx, sy, cell) = if aligned {
        (1.75f32, 1.75f32, 28.0f32)
    } else {
        (224.0 / sw, 224.0 / sh, 14.0)
    };
    let x0 = tile.0 as f32 * 16.0 * sx;
    let y0 = tile.1 as f32 * 16.0 * sy;
    let xs = axis_shares(x0, x0 + 16.0 * sx, cell);
    let ys = axis_shares(y0, y0 + 16.0 * sy, cell);
    let px = xs.iter().cloned().fold(0.0f32, f32::max);
    let py = ys.iter().cloned().fold(0.0f32, f32::max);
    let touched = (xs.iter().filter(|&&v| v > 1e-4).count()
        * ys.iter().filter(|&&v| v > 1e-4).count()) as u32;
    TilePurity {
        peak_purity: px * py,
        bleed_cells: touched.saturating_sub(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_tiles_never_bleed() {
        for (title, cols, rows) in [(GameTitle::Red, 10, 9), (GameTitle::Emerald, 15, 10)] {
            for r in 0..rows {
                for c in 0..cols {
                    let p = measure_single_tile_purity(title, (c, r), true);
                    assert!(
                        (p.peak_purity - 1.0).abs() < 1e-5,
                        "{title:?} ({c},{r}) {p:?}"
                    );
                    assert_eq!(p.bleed_cells, 0);
                }
            }
        }
    }

    #[test]
    fn unaligned_224_resize_bleeds() {
        let red = measure_single_tile_purity(GameTitle::Red, (4, 4), false);
        let em = measure_single_tile_purity(GameTitle::Emerald, (7, 4), false);
        assert!(red.peak_purity < 1.0 && red.bleed_cells >= 1, "{red:?}");
        assert!(em.peak_purity < 1.0 && em.bleed_cells >= 1, "{em:?}");
    }

    #[test]
    fn upscale_maps_tile_to_group() {
        // red frame with a single white 16x16 tile at (4,4)
        let (w, h) = (160u32, 144u32);
        let mut f = vec![0u8; (w * h * 3) as usize];
        for y in 64..80 {
            for x in 64..80 {
                let i = ((y * w + x) * 3) as usize;
                f[i..i + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
        let (o, ow, oh) = align_frame_to_merge_grid(&f, w, h, GameTitle::Red).unwrap();
        assert_eq!((ow, oh), (280, 252));
        let px = |x: u32, y: u32| o[((y * ow + x) * 3) as usize];
        assert_eq!(px(4 * 28, 4 * 28), 255);
        assert_eq!(px(5 * 28 - 1, 5 * 28 - 1), 255);
        assert_eq!(px(5 * 28, 4 * 28), 0);
        assert_eq!(px(4 * 28 - 1, 4 * 28), 0);
        assert!(align_frame_to_merge_grid(&f, 10, 10, GameTitle::Red).is_err());
    }
}
