use pp_nms::classify_margin;
use pp_types::{ResolvedPlane, TieKind};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FallbackReason {
    NonFinite,
    NormWatchdog,
    RerankerTimeout,
    RerankerError(String),
    NoCandidates,
    TiedWithoutReranker,
}

#[derive(Debug, thiserror::Error)]
pub enum ScoreError {
    #[error("non-finite value in model output")]
    NonFinite,
    #[error("norm watchdog tripped: {0}")]
    Watchdog(String),
    #[error("shape mismatch: {0}")]
    Shape(String),
}

/// Score one query against candidate prototypes (`k_ui`). Returns one score per key.
pub trait MetricScorer {
    fn score(&mut self, q_tap: &[f32], keys: &[Vec<f32>]) -> Result<Vec<f32>, ScoreError>;
    fn fallback_count(&self) -> u32 {
        0
    }
}

/// Cognitive re-ranker: may only reorder existing candidate ids (never invent coordinates).
pub trait CognitiveReranker {
    fn rerank(&mut self, top: &[(u32, f32)]) -> Result<Vec<u32>, RerankError>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum RerankError {
    Timeout,
    Failed(String),
}

/// Pluggable dense-math backend (CPU reference now; Candle / DirectML / wgpu later).
pub trait HeadBackend {
    fn name(&self) -> &'static str;
    /// y = W x + b with W [out, in] row-major.
    fn linear(&self, w: &[f32], b: &[f32], x: &[f32], out_dim: usize, in_dim: usize) -> Vec<f32>;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct CpuBackend;

impl HeadBackend for CpuBackend {
    fn name(&self) -> &'static str {
        "cpu"
    }
    fn linear(&self, w: &[f32], b: &[f32], x: &[f32], out_dim: usize, in_dim: usize) -> Vec<f32> {
        (0..out_dim)
            .map(|o| {
                let row = &w[o * in_dim..(o + 1) * in_dim];
                let mut acc = b[o] as f64;
                for (wi, xi) in row.iter().zip(x) {
                    acc += *wi as f64 * *xi as f64;
                }
                acc as f32
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreResult {
    pub top3: Vec<(u32, f32)>,
    pub margin_over_runner_up: f32,
    pub tie: TieKind,
    pub plane: ResolvedPlane,
    pub fallback: Option<FallbackReason>,
}

/// Decisive + low-risk -> Reflex (no LLM). Otherwise ask the reranker; on failure use the rule order
/// or abstain. NaN/Inf candidates are dropped; no candidate means Abstained.
pub fn resolve(
    scores: &[(u32, f32)],
    commit_guard: bool,
    reranker: Option<&mut dyn CognitiveReranker>,
) -> ScoreResult {
    let mut v: Vec<(u32, f32)> = scores
        .iter()
        .copied()
        .filter(|(_, s)| s.is_finite())
        .collect();
    let dropped_nonfinite = v.len() != scores.len();
    v.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    if v.is_empty() {
        return ScoreResult {
            top3: vec![],
            margin_over_runner_up: 0.0,
            tie: TieKind::Tied,
            plane: ResolvedPlane::Abstained,
            fallback: Some(if dropped_nonfinite {
                FallbackReason::NonFinite
            } else {
                FallbackReason::NoCandidates
            }),
        };
    }
    let margin = if v.len() > 1 { v[0].1 - v[1].1 } else { v[0].1 };
    let tie = classify_margin(margin);
    let top3: Vec<(u32, f32)> = v.iter().take(3).copied().collect();
    let mk = |top3: Vec<(u32, f32)>, plane, fallback| ScoreResult {
        top3,
        margin_over_runner_up: margin,
        tie,
        plane,
        fallback,
    };
    if tie == TieKind::Decisive && !commit_guard {
        return mk(
            top3,
            ResolvedPlane::Reflex,
            if dropped_nonfinite {
                Some(FallbackReason::NonFinite)
            } else {
                None
            },
        );
    }
    match reranker {
        Some(rr) => match rr.rerank(&top3) {
            Ok(order) => {
                let mut re: Vec<(u32, f32)> = order
                    .iter()
                    .filter_map(|id| top3.iter().find(|(i, _)| i == id).copied())
                    .collect();
                if re.is_empty() {
                    re = top3.clone();
                }
                mk(re, ResolvedPlane::Cognitive, None)
            }
            Err(RerankError::Timeout) => mk(
                top3,
                ResolvedPlane::RuleFallback,
                Some(FallbackReason::RerankerTimeout),
            ),
            Err(RerankError::Failed(m)) => mk(
                top3,
                ResolvedPlane::RuleFallback,
                Some(FallbackReason::RerankerError(m)),
            ),
        },
        None => {
            if tie == TieKind::Tied {
                mk(
                    top3,
                    ResolvedPlane::Abstained,
                    Some(FallbackReason::TiedWithoutReranker),
                )
            } else {
                mk(top3, ResolvedPlane::RuleFallback, None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(Result<Vec<u32>, RerankError>);
    impl CognitiveReranker for Fixed {
        fn rerank(&mut self, _t: &[(u32, f32)]) -> Result<Vec<u32>, RerankError> {
            self.0.clone()
        }
    }

    #[test]
    fn decisive_goes_reflex_unless_commit_guard() {
        let r = resolve(&[(1, 0.9), (2, 0.3)], false, None);
        assert_eq!((r.plane, r.tie), (ResolvedPlane::Reflex, TieKind::Decisive));
        let r = resolve(&[(1, 0.9), (2, 0.3)], true, None);
        assert_ne!(r.plane, ResolvedPlane::Reflex);
    }

    #[test]
    fn contested_uses_reranker_and_survives_its_failure() {
        let s = [(1, 0.50), (2, 0.45), (3, 0.1)];
        let mut ok = Fixed(Ok(vec![2, 1]));
        let r = resolve(&s, false, Some(&mut ok));
        assert_eq!((r.plane, r.top3[0].0), (ResolvedPlane::Cognitive, 2));
        let mut to = Fixed(Err(RerankError::Timeout));
        let r = resolve(&s, false, Some(&mut to));
        assert_eq!(
            (r.plane, r.fallback.clone()),
            (
                ResolvedPlane::RuleFallback,
                Some(FallbackReason::RerankerTimeout)
            )
        );
        assert_eq!(r.top3[0].0, 1);
        // a reranker can only return known ids
        let mut bogus = Fixed(Ok(vec![99]));
        assert_eq!(resolve(&s, false, Some(&mut bogus)).top3[0].0, 1);
    }

    #[test]
    fn nan_candidates_dropped_and_empty_abstains() {
        let r = resolve(&[(1, f32::NAN), (2, 0.8), (3, 0.1)], false, None);
        assert_eq!(r.top3[0].0, 2);
        let r = resolve(&[(1, f32::NAN)], false, None);
        assert_eq!(
            (r.plane, r.fallback),
            (ResolvedPlane::Abstained, Some(FallbackReason::NonFinite))
        );
        assert_eq!(
            resolve(&[], false, None).fallback,
            Some(FallbackReason::NoCandidates)
        );
        assert_eq!(
            resolve(&[(1, 0.5), (2, 0.5)], false, None).plane,
            ResolvedPlane::Abstained
        );
    }
}
