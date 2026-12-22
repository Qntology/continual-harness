//! RaonGemmaMetricHead: 1536d tap -> MLP (GELU tanh) -> 768d (unit_64) with 256d MRL view, F32 only.
//! score = q . k_ui (both unit norm). Python reference: `tools/distill/shard_io.py::metric_head_forward`.

use crate::traits::*;
use anyhow::{bail, Context, Result};
use std::path::Path;

pub const IN_DIM: usize = 1536;
pub const OUT_DIM: usize = 768;
pub const MRL_DIM: usize = 256;

/// Finite check + norm window on the raw (pre-normalisation) output.
#[derive(Debug, Clone, Copy)]
pub struct NormWatchdog {
    pub min_norm: f64,
    pub max_norm: f64,
}

impl Default for NormWatchdog {
    fn default() -> Self {
        NormWatchdog {
            min_norm: 1e-6,
            max_norm: 1e6,
        }
    }
}

impl NormWatchdog {
    pub fn check(&self, v: &[f32]) -> Result<f64, ScoreError> {
        if v.iter().any(|x| !x.is_finite()) {
            return Err(ScoreError::NonFinite);
        }
        let n = v
            .iter()
            .map(|&x| (x as f64) * (x as f64))
            .sum::<f64>()
            .sqrt();
        if n < self.min_norm || n > self.max_norm {
            return Err(ScoreError::Watchdog(format!(
                "norm {n:e} outside [{:e}, {:e}]",
                self.min_norm, self.max_norm
            )));
        }
        Ok(n)
    }
}

pub fn gelu_tanh(x: f32) -> f32 {
    let x = x as f64;
    (0.5 * x * (1.0 + (0.797_884_560_802_865_4 * (x + 0.044715 * x * x * x)).tanh())) as f32
}

pub fn rms_norm_f32(x: &[f32], w: &[f32]) -> Vec<f32> {
    let ms = x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len() as f64;
    let inv = 1.0f32 / (ms as f32 + 1e-6f32).sqrt();
    x.iter().zip(w).map(|(v, w)| v * inv * w).collect()
}

fn unit(v: &[f32]) -> Vec<f32> {
    let n = v
        .iter()
        .map(|&x| (x as f64) * (x as f64))
        .sum::<f64>()
        .sqrt();
    if n > 1e-12 {
        v.iter().map(|&x| ((x as f64) / n) as f32).collect()
    } else {
        v.to_vec()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadView {
    Full768,
    Mrl256,
}

pub struct RaonGemmaMetricHead<B: HeadBackend> {
    pub backend: B,
    pub hidden: usize,
    in_norm_w: Option<Vec<f32>>,
    fc1_w: Vec<f32>,
    fc1_b: Vec<f32>,
    fc2_w: Vec<f32>,
    fc2_b: Vec<f32>,
    pub watchdog: NormWatchdog,
    pub view: HeadView,
    fallbacks: u32,
}

impl<B: HeadBackend> RaonGemmaMetricHead<B> {
    pub fn from_tensors(
        backend: B,
        fc1_w: Vec<f32>,
        fc1_b: Vec<f32>,
        fc2_w: Vec<f32>,
        fc2_b: Vec<f32>,
    ) -> Result<Self> {
        Self::from_tensors_with_norm(
            backend,
            None,
            fc1_w,
            fc1_b,
            fc2_w,
            fc2_b,
            NormWatchdog::default(),
        )
    }

    pub fn from_tensors_with_norm(
        backend: B,
        in_norm_w: Option<Vec<f32>>,
        fc1_w: Vec<f32>,
        fc1_b: Vec<f32>,
        fc2_w: Vec<f32>,
        fc2_b: Vec<f32>,
        watchdog: NormWatchdog,
    ) -> Result<Self> {
        let hidden = fc1_b.len();
        if fc1_w.len() != hidden * IN_DIM
            || fc2_w.len() != OUT_DIM * hidden
            || fc2_b.len() != OUT_DIM
        {
            bail!("metric head tensor shapes do not match hidden={hidden}");
        }
        if let Some(w) = &in_norm_w {
            if w.len() != IN_DIM {
                bail!("in_norm.weight len {} != {IN_DIM}", w.len());
            }
        }
        Ok(RaonGemmaMetricHead {
            backend,
            hidden,
            in_norm_w,
            fc1_w,
            fc1_b,
            fc2_w,
            fc2_b,
            watchdog,
            view: HeadView::Full768,
            fallbacks: 0,
        })
    }

    pub fn param_count(&self) -> usize {
        self.in_norm_w.as_ref().map_or(0, |w| w.len())
            + self.fc1_w.len()
            + self.fc1_b.len()
            + self.fc2_w.len()
            + self.fc2_b.len()
    }

    /// Load `fc1.weight/bias`, `fc2.weight/bias` from an F32-only safetensors file (F16 rejected).
    pub fn load_safetensors(backend: B, path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        Self::from_safetensors_bytes(backend, &bytes)
    }

    pub fn from_safetensors_bytes(backend: B, bytes: &[u8]) -> Result<Self> {
        pp_shard_check(bytes)?;
        let st = safetensors::SafeTensors::deserialize(bytes)?;
        let get = |n: &str| -> Result<Vec<f32>> {
            let t = st
                .tensor(n)
                .with_context(|| format!("missing tensor {n}"))?;
            Ok(t.data()
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect())
        };
        let in_norm = if st.tensor("in_norm.weight").is_ok() {
            Some(get("in_norm.weight")?)
        } else {
            None
        };
        let watchdog = if st.tensor("watchdog_bounds").is_ok() {
            let v = get("watchdog_bounds")?;
            if v.len() != 2 || !v[0].is_finite() || !v[1].is_finite() || v[0] <= 0.0 || v[0] > v[1]
            {
                bail!("invalid watchdog_bounds {v:?}");
            }
            NormWatchdog {
                min_norm: v[0] as f64,
                max_norm: v[1] as f64,
            }
        } else {
            NormWatchdog::default()
        };
        Self::from_tensors_with_norm(
            backend,
            in_norm,
            get("fc1.weight")?,
            get("fc1.bias")?,
            get("fc2.weight")?,
            get("fc2.bias")?,
            watchdog,
        )
    }

    /// q768 (unit norm) from a 1536d tap, through the watchdog.
    pub fn embed(&self, tap: &[f32]) -> Result<Vec<f32>, ScoreError> {
        if tap.len() != IN_DIM {
            return Err(ScoreError::Shape(format!(
                "tap len {} != {IN_DIM}",
                tap.len()
            )));
        }
        if tap.iter().any(|x| !x.is_finite()) {
            return Err(ScoreError::NonFinite);
        }
        let normed;
        let tap: &[f32] = match &self.in_norm_w {
            Some(w) => {
                normed = rms_norm_f32(tap, w);
                &normed
            }
            None => tap,
        };
        let h: Vec<f32> = self
            .backend
            .linear(&self.fc1_w, &self.fc1_b, tap, self.hidden, IN_DIM)
            .into_iter()
            .map(gelu_tanh)
            .collect();
        let y = self
            .backend
            .linear(&self.fc2_w, &self.fc2_b, &h, OUT_DIM, self.hidden);
        self.watchdog.check(&y)?;
        Ok(unit(&y))
    }

    pub fn view_of(&self, q768: &[f32]) -> Vec<f32> {
        match self.view {
            HeadView::Full768 => q768.to_vec(),
            HeadView::Mrl256 => unit(&q768[..MRL_DIM]),
        }
    }
}

fn pp_shard_check(bytes: &[u8]) -> Result<()> {
    let st = safetensors::SafeTensors::deserialize(bytes)?;
    for (name, v) in st.tensors() {
        if v.dtype() != safetensors::Dtype::F32 {
            bail!("tensor '{name}' dtype {:?} is not F32", v.dtype());
        }
    }
    Ok(())
}

impl<B: HeadBackend> MetricScorer for RaonGemmaMetricHead<B> {
    fn score(&mut self, q_tap: &[f32], keys: &[Vec<f32>]) -> Result<Vec<f32>, ScoreError> {
        let q = match self.embed(q_tap) {
            Ok(q) => self.view_of(&q),
            Err(e) => {
                self.fallbacks += 1;
                return Err(e);
            }
        };
        let mut out = Vec::with_capacity(keys.len());
        for k in keys {
            let kv = match self.view {
                HeadView::Full768 => k.clone(),
                HeadView::Mrl256 => unit(&k[..MRL_DIM.min(k.len())]),
            };
            if kv.len() != q.len() {
                return Err(ScoreError::Shape(format!(
                    "key len {} != q len {}",
                    kv.len(),
                    q.len()
                )));
            }
            let kv = unit(&kv);
            out.push(
                q.iter()
                    .zip(&kv)
                    .map(|(a, b)| *a as f64 * *b as f64)
                    .sum::<f64>() as f32,
            );
        }
        Ok(out)
    }
    fn fallback_count(&self) -> u32 {
        self.fallbacks
    }
}

/// Weightless deterministic scorer for MVP-A / CPU CI: score = hint (clamped to 0..1).
pub struct DeterministicRuleScorer;

impl DeterministicRuleScorer {
    pub fn score_hints(hints: &[(u32, f32)]) -> Vec<(u32, f32)> {
        hints
            .iter()
            .map(|&(i, h)| {
                (
                    i,
                    if h.is_finite() {
                        h.clamp(0.0, 1.0)
                    } else {
                        f32::NAN
                    },
                )
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn tiny_head(hidden: usize, seed: u32) -> RaonGemmaMetricHead<CpuBackend> {
        let mut s = seed as u64 * 2654435761 + 1;
        let mut rnd = move || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (((s >> 33) as f32) / (1u64 << 31) as f32 - 0.5) * 0.1
        };
        let fc1_w: Vec<f32> = (0..hidden * IN_DIM).map(|_| rnd()).collect();
        let fc1_b: Vec<f32> = (0..hidden).map(|_| rnd()).collect();
        let fc2_w: Vec<f32> = (0..OUT_DIM * hidden).map(|_| rnd()).collect();
        let fc2_b: Vec<f32> = (0..OUT_DIM).map(|_| rnd()).collect();
        RaonGemmaMetricHead::from_tensors(CpuBackend, fc1_w, fc1_b, fc2_w, fc2_b).unwrap()
    }

    #[test]
    fn embed_is_unit_and_deterministic() {
        let h = tiny_head(16, 1);
        let tap: Vec<f32> = (0..IN_DIM).map(|i| (i as f32 * 0.01).sin()).collect();
        let q = h.embed(&tap).unwrap();
        let n: f64 = q.iter().map(|&x| (x as f64).powi(2)).sum();
        assert!((n - 1.0).abs() < 1e-5);
        assert_eq!(q, h.embed(&tap).unwrap());
    }

    #[test]
    fn self_key_scores_highest_and_mrl_view_works() {
        let mut h = tiny_head(16, 2);
        let tap: Vec<f32> = (0..IN_DIM).map(|i| (i as f32 * 0.02).cos()).collect();
        let q = h.embed(&tap).unwrap();
        let other: Vec<f32> = (0..OUT_DIM).map(|i| ((i * 7) as f32).sin()).collect();
        let s = h.score(&tap, &[q.clone(), other.clone()]).unwrap();
        assert!(s[0] > 0.999 && s[0] > s[1]);
        h.view = HeadView::Mrl256;
        let s2 = h.score(&tap, &[q, other]).unwrap();
        assert!(s2[0] > 0.999);
    }

    #[test]
    fn nan_input_and_watchdog_fall_back_and_count() {
        let mut h = tiny_head(8, 3);
        let mut tap = vec![0.1f32; IN_DIM];
        tap[5] = f32::NAN;
        assert!(h.score(&tap, &[vec![0.0; OUT_DIM]]).is_err());
        assert_eq!(h.fallback_count(), 1);
        h.watchdog = NormWatchdog {
            min_norm: 1e9,
            max_norm: 1e10,
        };
        assert!(matches!(
            h.embed(&vec![0.1f32; IN_DIM]),
            Err(ScoreError::Watchdog(_))
        ));
        assert!(h.embed(&vec![0.1f32; 10]).is_err());
    }

    #[test]
    fn f16_safetensors_is_rejected() {
        let hdr = "{\"fc1.weight\":{\"dtype\":\"F16\",\"shape\":[1],\"data_offsets\":[0,2]}}";
        let mut b = (hdr.len() as u64).to_le_bytes().to_vec();
        b.extend(hdr.bytes());
        b.extend([0u8, 0u8]);
        assert!(RaonGemmaMetricHead::from_safetensors_bytes(CpuBackend, &b).is_err());
    }

    fn st_f32(tensors: &[(&str, Vec<usize>, Vec<f32>)]) -> Vec<u8> {
        let mut header = String::from("{");
        let mut data: Vec<u8> = vec![];
        for (i, (n, shape, vals)) in tensors.iter().enumerate() {
            let start = data.len();
            for v in vals {
                data.extend(v.to_le_bytes());
            }
            if i > 0 {
                header.push(',');
            }
            header.push_str(&format!(
                "\"{n}\":{{\"dtype\":\"F32\",\"shape\":{shape:?},\"data_offsets\":[{start},{}]}}",
                data.len()
            ));
        }
        header.push('}');
        while header.len() % 8 != 0 {
            header.push(' ');
        }
        let mut b = (header.len() as u64).to_le_bytes().to_vec();
        b.extend(header.bytes());
        b.extend(data);
        b
    }

    #[test]
    fn optional_in_norm_and_watchdog_load_and_param_count() {
        let hidden = 4;
        let t = [
            ("in_norm.weight", vec![IN_DIM], vec![1.0f32; IN_DIM]),
            (
                "fc1.weight",
                vec![hidden, IN_DIM],
                (0..hidden * IN_DIM)
                    .map(|i| ((i % 17) as f32 - 8.0) * 0.01)
                    .collect(),
            ),
            ("fc1.bias", vec![hidden], vec![0.0; hidden]),
            (
                "fc2.weight",
                vec![OUT_DIM, hidden],
                (0..OUT_DIM * hidden)
                    .map(|i| ((i % 13) as f32 - 6.0) * 0.02)
                    .collect(),
            ),
            ("fc2.bias", vec![OUT_DIM], vec![0.1; OUT_DIM]),
            ("watchdog_bounds", vec![2], vec![0.5f32, 50.0]),
        ];
        let h = RaonGemmaMetricHead::from_safetensors_bytes(CpuBackend, &st_f32(&t)).unwrap();
        assert_eq!(h.hidden, hidden);
        assert_eq!(
            h.param_count(),
            IN_DIM + hidden * IN_DIM + hidden + OUT_DIM * hidden + OUT_DIM
        );
        assert_eq!(h.watchdog.min_norm, 0.5);
        assert_eq!(h.watchdog.max_norm, 50.0);
        let tap: Vec<f32> = (0..IN_DIM).map(|i| (i as f32 * 0.03).sin() * 3.0).collect();
        let q = h.embed(&tap).unwrap();
        let n: f64 = q.iter().map(|&x| (x as f64).powi(2)).sum();
        assert!((n - 1.0).abs() < 1e-5);
        // RMS norm makes the output invariant to input scale
        let tap2: Vec<f32> = tap.iter().map(|x| x * 7.0).collect();
        let q2 = h.embed(&tap2).unwrap();
        let cos: f64 = q.iter().zip(&q2).map(|(a, b)| *a as f64 * *b as f64).sum();
        assert!(cos > 0.99999);
        // bad watchdog rejected
        let bad = [
            (
                "fc1.weight",
                vec![hidden, IN_DIM],
                vec![0.0f32; hidden * IN_DIM],
            ),
            ("fc1.bias", vec![hidden], vec![0.0; hidden]),
            (
                "fc2.weight",
                vec![OUT_DIM, hidden],
                vec![0.0f32; OUT_DIM * hidden],
            ),
            ("fc2.bias", vec![OUT_DIM], vec![0.0; OUT_DIM]),
            ("watchdog_bounds", vec![2], vec![5.0f32, 1.0]),
        ];
        assert!(RaonGemmaMetricHead::from_safetensors_bytes(CpuBackend, &st_f32(&bad)).is_err());
    }

    #[test]
    fn rule_scorer_clamps_and_marks_nan() {
        let s = DeterministicRuleScorer::score_hints(&[(1, 2.0), (2, -1.0), (3, f32::NAN)]);
        assert_eq!(s[0].1, 1.0);
        assert_eq!(s[1].1, 0.0);
        assert!(s[2].1.is_nan());
    }
}
