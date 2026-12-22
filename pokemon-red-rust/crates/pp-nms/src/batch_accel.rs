//! Batch-accelerated Vision & Language NMS modeled on `logis-center` (`PatchPhraseDots` /
//! `score_patches_bank_neutral` / `nms_arena::run_arena`) and `premium-discount`
//! (`PrefixCsBound` + `lazy_sparse_dag_cosine_nms` + single-pass Gram `semantic_nms_batched`),
//! with `Qntology/candle-rocm-vulkan` GPU matmul acceleration.

use crate::spatial::{
    NmsItem, CENSORED_TAU_CAP, DUPLICATE_CENSOR_COS, MAD_SIGMAS, MAD_TO_SD, MIN_BG_PAIRS,
};
use candle_core::{Device, Tensor};
use std::cmp::Ordering;

pub const ARENA_MAX_ROUNDS: usize = 4;
pub const ARENA_MARGIN_RATIO: f32 = 0.5;
pub const GPU_MIN_DOT_ELEMS: usize = 64;

fn unit_vec(v: &[f32]) -> Vec<f32> {
    let nsq: f64 = v.iter().map(|&x| (x as f64) * (x as f64)).sum();
    if nsq > 1e-24 {
        let inv = 1.0 / nsq.sqrt();
        v.iter().map(|&x| ((x as f64) * inv) as f32).collect()
    } else {
        vec![0.0; v.len()]
    }
}

fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = 0.0f64;
    for (&x, &y) in a.iter().zip(b) {
        acc += (x as f64) * (y as f64);
    }
    acc as f32
}

/// Batched `[N, D] @ [D, M]` dot-product matrix (`logis-center::PatchPhraseDots` + GPU matmul).
#[derive(Debug, Clone)]
pub struct BatchDotMatrix {
    pub rows: usize,
    pub cols: usize,
    pub vals: Vec<f32>,
}

impl BatchDotMatrix {
    pub fn compute(rows: &[&[f32]], cols: &[&[f32]], gpu: Option<&Device>) -> Self {
        let n = rows.len();
        let m = cols.len();
        if n == 0 || m == 0 {
            return Self {
                rows: n,
                cols: m,
                vals: vec![],
            };
        }
        let d = rows[0].len();
        let uniform =
            d > 0 && rows.iter().all(|r| r.len() == d) && cols.iter().all(|c| c.len() == d);
        if uniform {
            if let Some(dev) =
                gpu.filter(|d_| !matches!(d_, Device::Cpu) && n * m >= GPU_MIN_DOT_ELEMS)
            {
                if let Ok(vals) = Self::compute_gpu(rows, cols, n, m, d, dev) {
                    return Self {
                        rows: n,
                        cols: m,
                        vals,
                    };
                }
            }
        }
        let mut vals = vec![0.0f32; n * m];
        for (i, r) in rows.iter().enumerate() {
            for (j, c) in cols.iter().enumerate() {
                vals[i * m + j] = dot_f32(r, c);
            }
        }
        Self {
            rows: n,
            cols: m,
            vals,
        }
    }

    fn compute_gpu(
        rows: &[&[f32]],
        cols: &[&[f32]],
        n: usize,
        m: usize,
        d: usize,
        dev: &Device,
    ) -> candle_core::Result<Vec<f32>> {
        let mut a = Vec::with_capacity(n * d);
        for r in rows {
            a.extend_from_slice(r);
        }
        let mut b = Vec::with_capacity(m * d);
        for c in cols {
            b.extend_from_slice(c);
        }
        let ta = Tensor::from_vec(a, (n, d), dev)?;
        let tb = Tensor::from_vec(b, (m, d), dev)?.t()?.contiguous()?;
        ta.matmul(&tb)?.flatten_all()?.to_vec1::<f32>()
    }

    /// Normalize once and compute the full `[N, N]` cosine Gram matrix `U @ U^T` in one batched matmul.
    pub fn gram_unit(vecs: &[&[f32]], gpu: Option<&Device>) -> (Vec<Vec<f32>>, Self) {
        let units: Vec<Vec<f32>> = vecs.iter().map(|v| unit_vec(v)).collect();
        let refs: Vec<&[f32]> = units.iter().map(|v| v.as_slice()).collect();
        let gram = Self::compute(&refs, &refs, gpu);
        (units, gram)
    }

    #[inline]
    pub fn at(&self, i: usize, j: usize) -> f32 {
        self.vals[i * self.cols + j]
    }
}

/// 64-dim `Q8` quantized prefix with provable Cauchy-Schwarz upper bound (`premium-discount::mrl_funnel::PrefixCsBound`).
#[derive(Debug, Clone)]
pub struct PrefixCsBound {
    pub prefix_q8: Vec<i8>,
    pub scale: f32,
    pub prefix_norm: f32,
    pub hat_norm: f32,
    pub recon_err: f32,
    pub tail_norm: f32,
}

impl PrefixCsBound {
    pub fn from_unit_vec(v: &[f32], prefix_dim: usize) -> Self {
        let p = prefix_dim.min(v.len());
        let mut amax = 0.0f32;
        let mut pre_sq = 0.0f64;
        for &x in &v[..p] {
            if x.is_finite() {
                amax = amax.max(x.abs());
                pre_sq += (x as f64) * (x as f64);
            }
        }
        let mut tail_sq = 0.0f64;
        for &x in &v[p..] {
            if x.is_finite() {
                tail_sq += (x as f64) * (x as f64);
            }
        }
        let scale = if amax > 1e-12 { amax / 127.0 } else { 0.0 };
        let mut prefix_q8 = vec![0i8; p];
        let mut hat_sq = 0.0f64;
        let mut err_sq = 0.0f64;
        for (i, &x) in v[..p].iter().enumerate() {
            let xf = if x.is_finite() { x } else { 0.0 };
            let q = if scale > 0.0 {
                (xf / scale).round_ties_even().clamp(-127.0, 127.0) as i8
            } else {
                0
            };
            prefix_q8[i] = q;
            let hat = (q as f64) * (scale as f64);
            hat_sq += hat * hat;
            let diff = (xf as f64) - hat;
            err_sq += diff * diff;
        }
        Self {
            prefix_q8,
            scale,
            prefix_norm: pre_sq.sqrt() as f32,
            hat_norm: hat_sq.sqrt() as f32,
            recon_err: err_sq.sqrt() as f32,
            tail_norm: tail_sq.sqrt() as f32,
        }
    }

    #[inline]
    pub fn cauchy_schwarz_upper_bound(a: &Self, b: &Self) -> f32 {
        let p = a.prefix_q8.len().min(b.prefix_q8.len());
        let mut idot: i32 = 0;
        for i in 0..p {
            idot += (a.prefix_q8[i] as i32) * (b.prefix_q8[i] as i32);
        }
        let dot_hat = (idot as f64) * (a.scale as f64) * (b.scale as f64);
        let err_ab = (a.recon_err as f64) * (b.prefix_norm as f64)
            + (a.hat_norm as f64) * (b.recon_err as f64);
        let err_ba = (b.recon_err as f64) * (a.prefix_norm as f64)
            + (b.hat_norm as f64) * (a.recon_err as f64);
        let tail_bound = (a.tail_norm as f64) * (b.tail_norm as f64);
        (dot_hat + err_ab.min(err_ba) + tail_bound + 1e-5).clamp(-1.0, 1.0) as f32
    }
}

/// Exact Lazy Sparse-DAG Cosine NMS (`premium-discount::semantic::lazy_sparse_dag_cosine_nms`).
/// Prunes impossible pairs with `64d Q8` `PrefixCsBound` with 0 false negatives.
pub fn lazy_sparse_dag_cosine_nms(vecs: &[&[f32]], scores: &[f32], tau: f32) -> Vec<usize> {
    let n = vecs.len().min(scores.len());
    if n == 0 {
        return vec![];
    }
    if n == 1 {
        return vec![0];
    }
    let units: Vec<Vec<f32>> = vecs[..n].iter().map(|v| unit_vec(v)).collect();
    let bounds: Vec<PrefixCsBound> = units
        .iter()
        .map(|u| PrefixCsBound::from_unit_vec(u, u.len().min(64)))
        .collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]).then(a.cmp(&b)));

    let mut kept: Vec<usize> = Vec::new();
    for i in order {
        let mut suppressed = false;
        for &k in &kept {
            if PrefixCsBound::cauchy_schwarz_upper_bound(&bounds[i], &bounds[k]) < tau {
                continue;
            }
            if dot_f32(units[i].as_slice(), units[k].as_slice()) >= tau {
                suppressed = true;
                break;
            }
        }
        if !suppressed {
            kept.push(i);
        }
    }
    kept
}

fn median_sorted(v: &[f32]) -> f64 {
    let n = v.len();
    (v[(n - 1) / 2] as f64 + v[n / 2] as f64) / 2.0
}

/// Compute left-truncated MAD adaptive tau directly from a precomputed `[N, N]` cosine Gram matrix.
pub fn adaptive_tau_from_gram(gram: &BatchDotMatrix, base_tau: f32) -> f32 {
    let n = gram.rows;
    if n < 8 {
        return base_tau;
    }
    let mut bg = Vec::new();
    for i in 0..n {
        for j in (i + 1)..n {
            let c = gram.at(i, j);
            if c.is_finite() && c < DUPLICATE_CENSOR_COS {
                bg.push(c);
            }
        }
    }
    if bg.len() < MIN_BG_PAIRS {
        return base_tau;
    }
    bg.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let med = median_sorted(&bg);
    let mut dev: Vec<f32> = bg
        .iter()
        .filter(|&&v| (v as f64) <= med)
        .map(|&v| (med - v as f64) as f32)
        .collect();
    if dev.is_empty() {
        return base_tau;
    }
    dev.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
    let mad = median_sorted(&dev);
    let tau = med + MAD_SIGMAS * MAD_TO_SD * mad;
    (tau as f32).clamp(base_tau.min(CENSORED_TAU_CAP), CENSORED_TAU_CAP)
}

/// Single-pass batched Language/Semantic NMS:
/// computes `U @ U^T` once (on RX 6600 GPU when `N*N >= 64`) for adaptive `tau` AND reuses it
/// with `PrefixCsBound` pruning for zero-redundant-dot greedy suppression.
pub fn semantic_nms_batched(items: &[NmsItem], base_tau: f32, gpu: Option<&Device>) -> Vec<bool> {
    let n = items.len();
    if n == 0 {
        return vec![];
    }
    let refs: Vec<&[f32]> = items.iter().map(|i| i.vec.as_slice()).collect();
    let (units, gram) = BatchDotMatrix::gram_unit(&refs, gpu);
    let tau = adaptive_tau_from_gram(&gram, base_tau);
    let bounds: Vec<PrefixCsBound> = units
        .iter()
        .map(|u| PrefixCsBound::from_unit_vec(u, u.len().min(64)))
        .collect();

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        items[b]
            .score
            .partial_cmp(&items[a].score)
            .unwrap_or(Ordering::Equal)
            .then(items[a].id.cmp(&items[b].id))
    });

    let mut kept: Vec<usize> = Vec::new();
    let mut keep = vec![false; n];
    for i in order {
        let ok = kept.iter().all(|&k| {
            PrefixCsBound::cauchy_schwarz_upper_bound(&bounds[i], &bounds[k]) < tau
                || gram.at(i, k) < tau
        });
        if ok {
            kept.push(i);
            keep[i] = true;
        }
    }
    keep
}

// ------------------------------------------------------------------ Vision Batch Bank-Neutral + Arena
/// `logis-center::vision_encoder::score_patches_bank_neutral`:
/// single batched `BatchDotMatrix` over `patches x (pos_protos + trap_protos)`,
/// pooled sigma z-score, trap prejudice subtraction (`zb - max(0, zp)`), and common-ink column centering.
pub fn score_patches_bank_neutral(
    patch_embeds: &[&[f32]],
    pos_protos: &[(String, &[f32])],
    trap_protos: &[&[f32]],
    gpu: Option<&Device>,
) -> (Vec<String>, Vec<Vec<f32>>) {
    let n = patch_embeds.len();
    let m = pos_protos.len();
    if n == 0 || m == 0 {
        return (vec![], vec![]);
    }
    let mut all_cols: Vec<&[f32]> = Vec::with_capacity(m + trap_protos.len());
    let order: Vec<String> = pos_protos.iter().map(|(name, _)| name.clone()).collect();
    for (_, p) in pos_protos {
        all_cols.push(p);
    }
    for &t in trap_protos {
        all_cols.push(t);
    }
    let dots = BatchDotMatrix::compute(patch_embeds, &all_cols, gpu);
    let zero_patch: Vec<bool> = patch_embeds
        .iter()
        .map(|p| p.iter().all(|&x| x == 0.0))
        .collect();

    // Max trap prejudice per patch
    let mut trap_max = vec![f32::MIN; n];
    if !trap_protos.is_empty() {
        for i in 0..n {
            if zero_patch[i] {
                continue;
            }
            let mut mp = f32::MIN;
            for tj in 0..trap_protos.len() {
                let s = dots.at(i, m + tj);
                if s > mp {
                    mp = s;
                }
            }
            trap_max[i] = mp;
        }
    }

    let mut raw_b = vec![vec![f32::MIN; n]; m];
    for ki in 0..m {
        for i in 0..n {
            if !zero_patch[i] {
                raw_b[ki][i] = dots.at(i, ki);
            }
        }
    }

    let mut mu_b = vec![0.0f32; m];
    let mut mu_p = 0.0f32;
    let mut p_cnt = 0usize;
    for &v in &trap_max {
        if v != f32::MIN {
            mu_p += v;
            p_cnt += 1;
        }
    }
    if p_cnt > 0 {
        mu_p /= p_cnt as f32;
    }

    let mut pooled_var = 0.0f32;
    let mut pooled_cnt = 0usize;
    for ki in 0..m {
        let mut sb = 0.0f32;
        let mut c = 0usize;
        for i in 0..n {
            if raw_b[ki][i] != f32::MIN {
                sb += raw_b[ki][i];
                c += 1;
            }
        }
        if c == 0 {
            continue;
        }
        mu_b[ki] = sb / c as f32;
        for i in 0..n {
            if raw_b[ki][i] != f32::MIN {
                let d = raw_b[ki][i] - mu_b[ki];
                pooled_var += d * d;
                pooled_cnt += 1;
            }
        }
    }
    let sd = if pooled_cnt > 1 {
        (pooled_var / pooled_cnt as f32).sqrt().max(1e-6)
    } else {
        1.0
    };

    let mut net = vec![vec![f32::MIN; n]; m];
    for ki in 0..m {
        for i in 0..n {
            if raw_b[ki][i] == f32::MIN {
                continue;
            }
            let zb = (raw_b[ki][i] - mu_b[ki]) / sd;
            let zp = if trap_max[i] == f32::MIN {
                0.0
            } else {
                ((trap_max[i] - mu_p) / sd).max(0.0)
            };
            net[ki][i] = zb - zp;
        }
    }

    // Column-center to remove common ink across all categories
    for i in 0..n {
        let mut s = 0.0f32;
        let mut c = 0usize;
        for ki in 0..m {
            if net[ki][i] != f32::MIN {
                s += net[ki][i];
                c += 1;
            }
        }
        if c < 2 {
            continue;
        }
        let mean = s / c as f32;
        for ki in 0..m {
            if net[ki][i] != f32::MIN {
                net[ki][i] -= mean;
            }
        }
    }

    (order, net)
}

#[derive(Debug, Clone)]
pub struct PatchVerdict {
    pub owner: Option<usize>,
    pub runner_up: Option<usize>,
    pub margin: f32,
}

#[derive(Debug, Clone)]
pub struct FieldTerritory {
    pub category: String,
    pub patches: Vec<usize>,
    pub mean_margin: f32,
    pub absent: bool,
}

#[derive(Debug, Clone)]
pub struct PatchArenaResult {
    pub verdicts: Vec<PatchVerdict>,
    pub territories: Vec<FieldTerritory>,
    pub rounds: usize,
    pub margin_gate: f32,
}

fn compete_patches(net_scores: &[Vec<f32>], active: &[bool], n: usize) -> Vec<PatchVerdict> {
    (0..n)
        .map(|i| {
            let mut best = f32::MIN;
            let mut best_hi = None;
            let mut second = f32::MIN;
            let mut second_hi = None;
            for (hi, row) in net_scores.iter().enumerate() {
                if !active[hi] || i >= row.len() {
                    continue;
                }
                let v = row[i];
                if !v.is_finite() || v <= 0.0 {
                    continue;
                }
                if v > best {
                    second = best;
                    second_hi = best_hi;
                    best = v;
                    best_hi = Some(hi);
                } else if v > second {
                    second = v;
                    second_hi = Some(hi);
                }
            }
            let margin = match (best_hi, second_hi) {
                (Some(_), Some(_)) => best - second,
                (Some(_), None) => best,
                _ => 0.0,
            };
            PatchVerdict {
                owner: best_hi,
                runner_up: second_hi,
                margin,
            }
        })
        .collect()
}

/// Multi-round exclusive patch competition (`logis-center::nms_arena::run_arena`).
pub fn run_patch_arena(
    categories: &[String],
    net_scores: &[Vec<f32>],
    protected: &[&str],
) -> PatchArenaResult {
    let k = categories.len().min(net_scores.len());
    let n = net_scores.first().map_or(0, Vec::len);
    if k == 0 || n == 0 {
        return PatchArenaResult {
            verdicts: vec![],
            territories: vec![],
            rounds: 0,
            margin_gate: 0.0,
        };
    }
    let mut active = vec![true; k];
    let mut verdicts = compete_patches(net_scores, &active, n);
    let mut margins: Vec<f32> = verdicts
        .iter()
        .filter(|v| v.owner.is_some() && v.runner_up.is_some())
        .map(|v| v.margin)
        .collect();
    let margin_gate = if margins.len() < 4 {
        0.0
    } else {
        margins.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
        margins[margins.len() / 2] * ARENA_MARGIN_RATIO
    };
    let mut rounds = 0usize;
    for _ in 0..ARENA_MAX_ROUNDS {
        rounds += 1;
        let mut firm = vec![0usize; k];
        for pv in &verdicts {
            if let Some(hi) = pv.owner {
                if pv.margin >= margin_gate {
                    firm[hi] += 1;
                }
            }
        }
        let mut changed = false;
        for hi in 0..k {
            if active[hi] && firm[hi] == 0 && !protected.iter().any(|&p| p == categories[hi]) {
                active[hi] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
        verdicts = compete_patches(net_scores, &active, n);
    }

    let mut patches = vec![Vec::new(); k];
    let mut msum = vec![0.0f32; k];
    for (i, pv) in verdicts.iter().enumerate() {
        if let Some(hi) = pv.owner {
            patches[hi].push(i);
            msum[hi] += pv.margin;
        }
    }
    let territories = (0..k)
        .map(|hi| {
            let cnt = patches[hi].len();
            FieldTerritory {
                category: categories[hi].clone(),
                patches: std::mem::take(&mut patches[hi]),
                mean_margin: if cnt == 0 { 0.0 } else { msum[hi] / cnt as f32 },
                absent: cnt == 0,
            }
        })
        .collect();
    PatchArenaResult {
        verdicts,
        territories,
        rounds,
        margin_gate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial::semantic_nms;

    fn det_vec(dim: usize, seed: u64) -> Vec<f32> {
        let mut s = seed ^ 0x9E37_79B9_7F4A_7C15;
        let v: Vec<f32> = (0..dim)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                ((s >> 40) as f32 / (1u64 << 24) as f32) - 0.5
            })
            .collect();
        unit_vec(&v)
    }

    #[test]
    fn batched_language_nms_matches_scalar_reference_exact() {
        let mut items = Vec::new();
        for i in 0..64u32 {
            let mut v = det_vec(768, 100 + (i % 16) as u64);
            if i >= 16 {
                // near-duplicates of first 16
                v[0] += 0.005 * ((i % 4) as f32);
                v = unit_vec(&v);
            }
            items.push(NmsItem {
                id: i,
                vec: v,
                score: 1.0 - (i as f32) * 0.01,
            });
        }
        let scalar = semantic_nms(&items, 0.85);
        let cpu_batched = semantic_nms_batched(&items, 0.85, None);
        assert_eq!(scalar, cpu_batched);
        if let Ok(gpu) = Device::new_vulkan(0) {
            let gpu_batched = semantic_nms_batched(&items, 0.85, Some(&gpu));
            assert_eq!(scalar, gpu_batched);
        }
        let refs: Vec<&[f32]> = items.iter().map(|i| i.vec.as_slice()).collect();
        let scores: Vec<f32> = items.iter().map(|i| i.score).collect();
        let dag_kept = lazy_sparse_dag_cosine_nms(&refs, &scores, 0.85);
        assert!(dag_kept.len() <= 20 && !dag_kept.is_empty());
    }

    #[test]
    fn batched_vision_bank_neutral_and_arena_eliminate_noise() {
        let base_a = det_vec(768, 1);
        let base_b = det_vec(768, 2);
        let trap = det_vec(768, 99);
        let mut patches = Vec::new();
        for i in 0..24 {
            if i < 14 {
                patches.push(base_a.clone());
            } else {
                patches.push(base_b.clone());
            }
        }
        let p_refs: Vec<&[f32]> = patches.iter().map(|v| v.as_slice()).collect();
        let noise = det_vec(768, 55);
        let pos = vec![
            ("cat_a".to_string(), base_a.as_slice()),
            ("cat_b".to_string(), base_b.as_slice()),
            ("ghost".to_string(), noise.as_slice()),
        ];
        let gpu = Device::new_vulkan(0).ok();
        let (cats, net) =
            score_patches_bank_neutral(&p_refs, &pos, &[trap.as_slice()], gpu.as_ref());
        let arena = run_patch_arena(&cats, &net, &[]);
        assert!(!arena.territories[0].absent);
        assert!(!arena.territories[1].absent);
        assert!(
            arena.territories[2].absent,
            "ghost noise category must be eliminated by arena"
        );
    }
}
