//! Paired bootstrap confidence interval (95 %) over per-scenario outcome differences.

use crate::util::Rng;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BootCi {
    pub mean_diff: f64,
    pub lo: f64,
    pub hi: f64,
    pub n: usize,
}

/// CI95 of mean(a - b) with `resamples` paired resamples.
pub fn paired_bootstrap_ci95(a: &[f64], b: &[f64], resamples: usize, seed: u64) -> BootCi {
    assert_eq!(a.len(), b.len(), "paired samples need equal length");
    let n = a.len();
    let diffs: Vec<f64> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    let mean = diffs.iter().sum::<f64>() / n.max(1) as f64;
    if n == 0 {
        return BootCi {
            mean_diff: 0.0,
            lo: 0.0,
            hi: 0.0,
            n: 0,
        };
    }
    let mut rng = Rng::new(seed);
    let mut means: Vec<f64> = (0..resamples)
        .map(|_| {
            let mut s = 0.0;
            for _ in 0..n {
                s += diffs[rng.below(n)];
            }
            s / n as f64
        })
        .collect();
    means.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let q = |p: f64| means[((p * (resamples as f64 - 1.0)).round() as usize).min(resamples - 1)];
    BootCi {
        mean_diff: mean,
        lo: q(0.025),
        hi: q(0.975),
        n,
    }
}

/// Non-inferiority: lower bound of (ours - baseline) must exceed `-margin`.
pub fn non_inferior(ci: &BootCi, margin: f64) -> bool {
    ci.lo > -margin
}
/// Superiority: lower bound strictly above zero.
pub fn superior(ci: &BootCi) -> bool {
    ci.lo > 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_improvement_is_superior_and_noise_is_not() {
        let ours = vec![1.0; 200];
        let base: Vec<f64> = (0..200)
            .map(|i| if i % 10 == 0 { 0.0 } else { 1.0 })
            .collect();
        let ci = paired_bootstrap_ci95(&ours, &base, 1000, 7);
        assert!(ci.mean_diff > 0.09 && superior(&ci), "{ci:?}");
        let same = paired_bootstrap_ci95(&base, &base, 1000, 7);
        assert!(!superior(&same) && non_inferior(&same, 0.01));
        assert_eq!(
            paired_bootstrap_ci95(&ours, &base, 1000, 7),
            ci,
            "deterministic by seed"
        );
    }
}
