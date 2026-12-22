//! Deterministic pixel extractor (no model): guard -> align -> ink grid -> halo -> candidates.
//! The screen classifier here is a heuristic; the learned head replaces it in MVP-B.

use crate::{
    align_frame_to_merge_grid, black_frame, halo_1hop_mask, luma_from_rgb, surface_signature,
    transform_for, CaptureGuard, CaptureVerdict,
};
use pp_types::{GameTitle, Rect, ScreenKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiCandidate {
    pub id: u32,
    pub label: String,
    /// Normalised to the source frame, 0..1.
    pub rect: Rect,
    pub role_kind: u8,
    #[serde(skip)]
    pub feature_768: Vec<f32>,
    pub visible_ratio: f32,
    pub is_active: bool,
    pub is_chrome_disabled: bool,
    pub pp_zero: bool,
    pub fainted: bool,
    pub locked: bool,
    pub tile_pos: Option<(u32, u32)>,
    pub flow_inward: bool,
    pub obstacle_kind: Option<String>,
    pub score_hint: f32,
}

impl UiCandidate {
    pub fn simple(id: u32, label: &str, rect: Rect) -> UiCandidate {
        UiCandidate {
            id,
            label: label.to_string(),
            rect,
            role_kind: 0,
            feature_768: vec![],
            visible_ratio: 1.0,
            is_active: true,
            is_chrome_disabled: false,
            pp_zero: false,
            fainted: false,
            locked: false,
            tile_pos: None,
            flow_inward: false,
            obstacle_kind: None,
            score_hint: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractResult {
    pub verdict: CaptureVerdict,
    pub screen: ScreenKind,
    pub surface_sig: u64,
    pub candidates: Vec<UiCandidate>,
    pub protected_cells: Vec<usize>,
}

pub trait VisionExtractor {
    fn extract(&mut self, rgb: &[u8], w: u32, h: u32, hint: Option<ScreenKind>) -> ExtractResult;
}

pub struct DeterministicPixelExtractor {
    pub title: GameTitle,
    guard: CaptureGuard,
    /// Per-cell luma range that counts as "ink" (foreground).
    pub ink_thresh: u8,
}

impl DeterministicPixelExtractor {
    pub fn new(title: GameTitle) -> Self {
        DeterministicPixelExtractor {
            title,
            guard: CaptureGuard::new(),
            ink_thresh: 24,
        }
    }

    /// Dialog box = bright, low-variance band across the lower third.
    fn heuristic_screen(luma: &[u8], w: u32, h: u32) -> ScreenKind {
        let y0 = h * 2 / 3;
        let (mut sum, mut n) = (0u64, 0u64);
        for y in y0..h {
            for x in 0..w {
                sum += luma[(y * w + x) as usize] as u64;
                n += 1;
            }
        }
        if n > 0 && sum / n > 215 {
            ScreenKind::Dialog
        } else {
            ScreenKind::FieldOverworld
        }
    }

    fn feature_for(cell_luma: &[u8], c: u32, r: u32) -> Vec<f32> {
        // deterministic pseudo-embedding: seeded LCG projection of the cell statistics
        let mean = cell_luma.iter().map(|&v| v as f32).sum::<f32>()
            / cell_luma.len().max(1) as f32
            / 255.0;
        let mx = cell_luma.iter().copied().max().unwrap_or(0) as f32 / 255.0;
        let mut s = 0x9E3779B97F4A7C15u64 ^ ((c as u64) << 32) ^ r as u64;
        let mut v = Vec::with_capacity(768);
        for i in 0..768 {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let rnd = ((s >> 33) as f32 / (1u64 << 31) as f32) - 0.5;
            v.push(rnd * 0.1 + if i % 2 == 0 { mean } else { mx });
        }
        v
    }
}

impl VisionExtractor for DeterministicPixelExtractor {
    fn extract(&mut self, rgb: &[u8], w: u32, h: u32, hint: Option<ScreenKind>) -> ExtractResult {
        let luma = luma_from_rgb(rgb);
        let verdict = self.guard.observe("emulator", false, &luma);
        let sig_screen = hint.unwrap_or(ScreenKind::Unknown);
        let blank = ExtractResult {
            verdict,
            screen: ScreenKind::Unknown,
            surface_sig: surface_signature(&luma, w, h, sig_screen),
            candidates: vec![],
            protected_cells: vec![],
        };
        if verdict != CaptureVerdict::Readable || black_frame(&luma) {
            return blank;
        }
        let Some(t) = transform_for(self.title) else {
            return blank;
        };
        let Ok((al, aw, ah)) = align_frame_to_merge_grid(rgb, w, h, self.title) else {
            return blank;
        };
        let al_luma = luma_from_rgb(&al);
        let screen = hint.unwrap_or_else(|| Self::heuristic_screen(&luma, w, h));
        let (cols, rows, cp) = (t.cols as usize, t.rows as usize, t.cell_px);
        let mut active = vec![false; cols * rows];
        let mut cells_luma: Vec<Vec<u8>> = vec![vec![]; cols * rows];
        for r in 0..rows {
            for c in 0..cols {
                let mut cell = Vec::with_capacity((cp * cp) as usize);
                for y in 0..cp {
                    for x in 0..cp {
                        cell.push(al_luma[((r as u32 * cp + y) * aw + c as u32 * cp + x) as usize]);
                    }
                }
                let (mn, mx) = (
                    cell.iter().min().copied().unwrap_or(0),
                    cell.iter().max().copied().unwrap_or(0),
                );
                active[r * cols + c] = mx - mn > self.ink_thresh;
                cells_luma[r * cols + c] = cell;
            }
        }
        let keep = halo_1hop_mask(&active, rows, cols);
        let protected_cells: Vec<usize> = keep
            .iter()
            .enumerate()
            .filter(|(_, &k)| k)
            .map(|(i, _)| i)
            .collect();
        let mut candidates = vec![];
        for (i, &a) in active.iter().enumerate() {
            if !a {
                continue;
            }
            let (c, r) = ((i % cols) as u32, (i / cols) as u32);
            let rect = Rect::new(
                c as f32 / cols as f32,
                r as f32 / rows as f32,
                1.0 / cols as f32,
                1.0 / rows as f32,
            );
            let mut cand = UiCandidate::simple(candidates.len() as u32, "tile", rect);
            cand.tile_pos = Some((c, r));
            cand.feature_768 = Self::feature_for(&cells_luma[i], c, r);
            candidates.push(cand);
        }
        let _ = ah;
        ExtractResult {
            verdict,
            screen,
            surface_sig: surface_signature(&luma, w, h, screen),
            candidates,
            protected_cells,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_with_tile(w: u32, h: u32, tile: (u32, u32)) -> Vec<u8> {
        let mut f = vec![60u8; (w * h * 3) as usize];
        for y in tile.1 * 16..tile.1 * 16 + 16 {
            for x in tile.0 * 16..tile.0 * 16 + 16 {
                let i = ((y * w + x) * 3) as usize;
                f[i..i + 3].copy_from_slice(&[250, 250, 250]);
            }
        }
        // add contrast inside the tile so the cell reads as ink
        f
    }

    #[test]
    fn blank_dark_frame_is_skipped() {
        let mut e = DeterministicPixelExtractor::new(GameTitle::Emerald);
        let f = vec![0u8; 240 * 160 * 3];
        let r = e.extract(&f, 240, 160, None);
        assert_eq!(r.verdict, CaptureVerdict::Skip);
        assert!(r.candidates.is_empty());
    }

    #[test]
    fn ink_edges_make_candidates_with_halo() {
        let mut e = DeterministicPixelExtractor::new(GameTitle::Red);
        let f = frame_with_tile(160, 144, (4, 4));
        // tile is uniform white on grey bg: boundary cells are not ink, but a half-filled neighbour is.
        let mut f2 = f.clone();
        for y in 64..72 {
            for x in 80..88 {
                let i = ((y * 160 + x) * 3) as usize;
                f2[i..i + 3].copy_from_slice(&[10, 10, 10]);
            }
        }
        let r = e.extract(&f2, 160, 144, Some(ScreenKind::FieldOverworld));
        assert_eq!(r.verdict, CaptureVerdict::Readable);
        assert!(
            r.candidates.iter().any(|c| c.tile_pos == Some((5, 4))),
            "{:?}",
            r.candidates.iter().map(|c| c.tile_pos).collect::<Vec<_>>()
        );
        assert!(r.protected_cells.len() >= 9);
    }
}
