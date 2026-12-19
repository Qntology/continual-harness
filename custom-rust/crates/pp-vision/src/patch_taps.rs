//! Clean-room 24x768 patch tap extraction (`GemmaDensePatchHead-PokeUI` input) and GBA battle panel detector.
//! Mirrors `tools/distill/poke_shard_dump.py::patch_taps` and `cell_descriptor`.

use anyhow::{bail, Context, Result};
use image::{imageops::FilterType, RgbImage};
use safetensors::{Dtype, SafeTensors};
use std::f32::consts::PI;
use std::path::Path;

pub const GH: usize = 4;
pub const GW: usize = 6;
pub const CELL: usize = 28;
pub const FEAT_DIM: usize = 184;
pub const TAP_DIM: usize = 768;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattlePanelMode {
    Root,
    Moves,
    Dialog,
}

/// Detect GBA 240x160 bottom battle panel mode (supports any scaled resolution via normalized coords).
pub fn detect_battle_panel_mode(rgb: &[u8], w: u32, h: u32) -> BattlePanelMode {
    if w == 0 || h == 0 || rgb.len() < (w * h * 3) as usize {
        return BattlePanelMode::Dialog;
    }
    let y0 = (h * 116) / 160;
    let y1 = (h * 154) / 160;
    let lx0 = (w * 8) / 240;
    let lx1 = (w * 152) / 240;
    let rx0 = (w * 124) / 240;
    let rx1 = (w * 234) / 240;

    let white_ratio = |x0: u32, x1: u32| -> f32 {
        let mut tot = 0u32;
        let mut wh = 0u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = ((y * w + x) * 3) as usize;
                let mn = rgb[idx].min(rgb[idx + 1]).min(rgb[idx + 2]);
                if mn > 225 {
                    wh += 1;
                }
                tot += 1;
            }
        }
        if tot == 0 {
            0.0
        } else {
            wh as f32 / tot as f32
        }
    };

    let left_white = white_ratio(lx0, lx1);
    let right_white = white_ratio(rx0, rx1);
    if left_white > 0.45 {
        BattlePanelMode::Moves
    } else if right_white > 0.45 && left_white < 0.25 {
        BattlePanelMode::Root
    } else {
        BattlePanelMode::Dialog
    }
}

pub struct PatchTapProjector {
    /// Row-major `[184, 768]` F32 projection matrix.
    proj: Vec<f32>,
}

impl PatchTapProjector {
    pub fn load_safetensors(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let st = SafeTensors::deserialize(bytes)?;
        let t = st.tensor("proj").context("missing tensor 'proj'")?;
        if t.dtype() != Dtype::F32 {
            bail!("tensor 'proj' dtype {:?} is not F32", t.dtype());
        }
        if t.shape() != [FEAT_DIM, TAP_DIM] {
            bail!(
                "tensor 'proj' shape {:?} != [{FEAT_DIM}, {TAP_DIM}]",
                t.shape()
            );
        }
        let proj: Vec<f32> = t
            .data()
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        Ok(Self { proj })
    }

    pub fn from_proj_vec(proj: Vec<f32>) -> Result<Self> {
        if proj.len() != FEAT_DIM * TAP_DIM {
            bail!("proj len {} != {}", proj.len(), FEAT_DIM * TAP_DIM);
        }
        Ok(Self { proj })
    }

    /// Compute 184-d descriptor for a 28x28 RGB cell `[28*28*3]`.
    pub fn cell_descriptor(cell: &[u8], r: usize, c: usize) -> [f32; FEAT_DIM] {
        let mut luma = [0f32; CELL * CELL];
        let mut mean_rgb = [0f32; 48];
        let mut hist = [0f32; 64];

        for y in 0..CELL {
            let by = y / 7;
            for x in 0..CELL {
                let bx = x / 7;
                let p = (y * CELL + x) * 3;
                let rf = cell[p] as f32 / 255.0;
                let gf = cell[p + 1] as f32 / 255.0;
                let bf = cell[p + 2] as f32 / 255.0;
                luma[y * CELL + x] = 0.299 * rf + 0.587 * gf + 0.114 * bf;

                let blk = by * 4 + bx;
                mean_rgb[blk * 3] += rf / 49.0;
                mean_rgb[blk * 3 + 1] += gf / 49.0;
                mean_rgb[blk * 3 + 2] += bf / 49.0;

                let qr = ((rf * 4.0) as i32).clamp(0, 3) as usize;
                let qg = ((gf * 4.0) as i32).clamp(0, 3) as usize;
                let qb = ((bf * 4.0) as i32).clamp(0, 3) as usize;
                hist[qr * 16 + qg * 4 + qb] += 1.0 / 784.0;
            }
        }

        let mut luma_mean = [0f32; 16];
        let mut gxs = [0f32; 16];
        let mut gys = [0f32; 16];
        let mut oh = [0f32; 8];
        let hi_edge = PI * 0.5 + 1e-6;

        for y in 0..CELL {
            let by = y / 7;
            for x in 0..CELL {
                let bx = x / 7;
                let blk = by * 4 + bx;
                let l = luma[y * CELL + x];
                luma_mean[blk] += l / 49.0;
                let gx = if x == 0 {
                    0.0
                } else {
                    (l - luma[y * CELL + (x - 1)]).abs()
                };
                let gy = if y == 0 {
                    0.0
                } else {
                    (l - luma[(y - 1) * CELL + x]).abs()
                };
                gxs[blk] += gx / 49.0;
                gys[blk] += gy / 49.0;

                let ang = gy.atan2(gx + 1e-9);
                let mag = (gx * gx + gy * gy).sqrt();
                let bin = (((ang / hi_edge) * 8.0).floor() as isize).clamp(0, 7) as usize;
                oh[bin] += mag;
            }
        }

        let mut lstd = [0f32; 16];
        for y in 0..CELL {
            let by = y / 7;
            for x in 0..CELL {
                let bx = x / 7;
                let blk = by * 4 + bx;
                let d = luma[y * CELL + x] - luma_mean[blk];
                lstd[blk] += d * d / 49.0;
            }
        }
        for v in &mut lstd {
            *v = v.sqrt();
        }

        let oh_sum: f32 = oh.iter().sum::<f32>() + 1e-6;
        for v in &mut oh {
            *v /= oh_sum;
        }

        let mut out = [0f32; FEAT_DIM];
        out[0..48].copy_from_slice(&mean_rgb);
        out[48..64].copy_from_slice(&lstd);
        out[64..80].copy_from_slice(&gxs);
        out[80..96].copy_from_slice(&gys);
        out[96..160].copy_from_slice(&hist);
        out[160..168].copy_from_slice(&oh);
        let mut k = 168;
        for fq in 1..=4 {
            let fq = fq as f32;
            let pr = PI * fq * (r as f32) / (GH as f32);
            let pc = PI * fq * (c as f32) / (GW as f32);
            out[k] = pr.sin();
            out[k + 1] = pr.cos();
            out[k + 2] = pc.sin();
            out[k + 3] = pc.cos();
            k += 4;
        }
        out
    }

    /// Extract `[24, 768]` row-major patch taps from an RGB frame of size `w x h`.
    pub fn extract_patch_taps(&self, rgb: &[u8], w: u32, h: u32) -> Result<Vec<f32>> {
        if w == 0 || h == 0 || rgb.len() != (w * h * 3) as usize {
            bail!("invalid RGB buffer {} for {w}x{h}", rgb.len());
        }
        let img = RgbImage::from_raw(w, h, rgb.to_vec()).context("RgbImage::from_raw")?;
        let tw = (GW * CELL) as u32;
        let th = (GH * CELL) as u32;
        let resized = if w == tw && h == th {
            img
        } else {
            image::imageops::resize(&img, tw, th, FilterType::Triangle)
        };
        let raw = resized.as_raw();
        let mut taps = vec![0f32; GH * GW * TAP_DIM];
        for r in 0..GH {
            for c in 0..GW {
                let mut cell = [0u8; CELL * CELL * 3];
                for y in 0..CELL {
                    let sy = r * CELL + y;
                    let src_off = (sy * (tw as usize) + c * CELL) * 3;
                    let dst_off = y * CELL * 3;
                    cell[dst_off..dst_off + CELL * 3]
                        .copy_from_slice(&raw[src_off..src_off + CELL * 3]);
                }
                let feat = Self::cell_descriptor(&cell, r, c);
                let out_slice = &mut taps[(r * GW + c) * TAP_DIM..(r * GW + c + 1) * TAP_DIM];
                for (f_i, &fv) in feat.iter().enumerate() {
                    if fv == 0.0 {
                        continue;
                    }
                    let row = &self.proj[f_i * TAP_DIM..(f_i + 1) * TAP_DIM];
                    let scaled = fv * 4.0;
                    for (dst, &w_val) in out_slice.iter_mut().zip(row) {
                        *dst += scaled * w_val;
                    }
                }
            }
        }
        Ok(taps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_taps_produces_finite_24x768() {
        let proj = vec![0.01f32; FEAT_DIM * TAP_DIM];
        let ext = PatchTapProjector::from_proj_vec(proj).unwrap();
        let mut rgb = vec![0u8; 240 * 160 * 3];
        for (i, b) in rgb.iter_mut().enumerate() {
            *b = ((i * 37) % 256) as u8;
        }
        let taps = ext.extract_patch_taps(&rgb, 240, 160).unwrap();
        assert_eq!(taps.len(), 24 * 768);
        assert!(taps.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn battle_panel_mode_distinguishes_root_and_moves() {
        let mut root = vec![30u8; 240 * 160 * 3];
        for y in 116..154 {
            for x in 124..234 {
                let i = (y * 240 + x) * 3;
                root[i..i + 3].copy_from_slice(&[245, 245, 245]);
            }
        }
        assert_eq!(
            detect_battle_panel_mode(&root, 240, 160),
            BattlePanelMode::Root
        );
        let mut moves = vec![30u8; 240 * 160 * 3];
        for y in 116..154 {
            for x in 8..152 {
                let i = (y * 240 + x) * 3;
                moves[i..i + 3].copy_from_slice(&[245, 245, 245]);
            }
        }
        assert_eq!(
            detect_battle_panel_mode(&moves, 240, 160),
            BattlePanelMode::Moves
        );
    }
}
