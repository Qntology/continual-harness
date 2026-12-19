//! 1-hop halo (3x3 max-pool) over a merge-group grid: protects all 8 neighbours of any active group.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HaloPlan {
    pub kept_patch_indices: Vec<u32>,
    pub kept_group_indices: Vec<u32>,
    pub rep_blank_group: u32,
    pub total_groups: usize,
}

pub fn halo_1hop_mask(active: &[bool], hm: usize, wm: usize) -> Vec<bool> {
    assert_eq!(active.len(), hm * wm, "active grid length mismatch");
    let mut keep = vec![false; hm * wm];
    for r in 0..hm {
        for c in 0..wm {
            if !active[r * wm + c] {
                continue;
            }
            for rr in r.saturating_sub(1)..=(r + 1).min(hm - 1) {
                for cc in c.saturating_sub(1)..=(c + 1).min(wm - 1) {
                    keep[rr * wm + cc] = true;
                }
            }
        }
    }
    keep
}

pub fn plan_1hop_halo_indices_with_cap(
    patches: &[f32],
    grid_h: usize,
    grid_w: usize,
    merge_size: usize,
    patch_len: usize,
    ink_delta_thresh: f32,
    max_keep_pct: usize,
) -> Option<HaloPlan> {
    let m = merge_size.max(1);
    let (hm, wm) = (grid_h / m, grid_w / m);
    let total = hm * wm;
    if total <= 32 {
        return None;
    }
    let mm = m * m;
    let ge = mm * patch_len;
    if patches.len() < total * ge {
        return None;
    }
    let mut active = vec![false; total];
    for g in 0..total {
        let s = &patches[g * ge..(g + 1) * ge];
        let (mut mn, mut mx) = (f32::INFINITY, f32::NEG_INFINITY);
        for &v in s {
            mn = mn.min(v);
            mx = mx.max(v);
        }
        active[g] = (mx - mn) > ink_delta_thresh;
    }
    if active.iter().all(|&a| !a) {
        return None;
    }
    let mut keep = halo_1hop_mask(&active, hm, wm);
    let rep = keep.iter().position(|&k| !k)?;
    keep[rep] = true;
    let kept = keep.iter().filter(|&&k| k).count();
    if kept * 100 >= total * max_keep_pct.clamp(1, 100) {
        return None;
    }
    let mut kg = Vec::with_capacity(kept);
    let mut kp = Vec::with_capacity(kept * mm);
    for (g, &k) in keep.iter().enumerate() {
        if k {
            kg.push(g as u32);
            for j in 0..mm as u32 {
                kp.push((g * mm) as u32 + j);
            }
        }
    }
    Some(HaloPlan {
        kept_patch_indices: kp,
        kept_group_indices: kg,
        rep_blank_group: rep as u32,
        total_groups: total,
    })
}

pub fn plan_1hop_halo_indices(
    patches: &[f32],
    grid_h: usize,
    grid_w: usize,
    merge_size: usize,
    patch_len: usize,
    thresh: f32,
) -> Option<HaloPlan> {
    plan_1hop_halo_indices_with_cap(patches, grid_h, grid_w, merge_size, patch_len, thresh, 92)
}

/// Snap small foreground points (16x16 item balls, ledges, cursors) to a cell plus its 8 neighbours.
/// Returns the sorted, de-duplicated protected cell indices (row-major, `cols` wide).
pub fn snap_points_1hop_halo(points: &[(u32, u32)], cols: usize, rows: usize) -> Vec<usize> {
    let mut active = vec![false; cols * rows];
    for &(c, r) in points {
        if (c as usize) < cols && (r as usize) < rows {
            active[r as usize * cols + c as usize] = true;
        }
    }
    halo_1hop_mask(&active, rows, cols)
        .iter()
        .enumerate()
        .filter(|(_, &k)| k)
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halo_protects_all_8_neighbors_and_skips_dense_or_small() {
        let small = vec![0.0f32; 16 * 4 * 3];
        assert!(plan_1hop_halo_indices(&small, 8, 8, 2, 3, 0.05).is_none());
        let (hm, wm, merge, plen) = (10usize, 10usize, 2usize, 4usize);
        let ge = merge * merge * plen;
        let mut patches = vec![1.0f32; hm * wm * ge];
        patches[(5 * wm + 5) * ge] = -1.0;
        let plan = plan_1hop_halo_indices(&patches, hm * merge, wm * merge, merge, plen, 0.05)
            .expect("sparse ink");
        assert_eq!(plan.kept_group_indices.len(), 10);
        for dr in 4..=6 {
            for dc in 4..=6 {
                assert!(plan.kept_group_indices.contains(&((dr * wm + dc) as u32)));
            }
        }
        let blank = vec![0.5f32; hm * wm * ge];
        assert!(
            plan_1hop_halo_indices(&blank, hm * merge, wm * merge, merge, plen, 0.05).is_none()
        );
    }

    #[test]
    fn item_ball_snap_covers_neighbours() {
        let cells = snap_points_1hop_halo(&[(4, 4)], 10, 9);
        assert_eq!(cells.len(), 9);
        assert!(cells.contains(&(3 * 10 + 3)) && cells.contains(&(5 * 10 + 5)));
        // corner clamps
        assert_eq!(snap_points_1hop_halo(&[(0, 0)], 10, 9).len(), 4);
    }
}
