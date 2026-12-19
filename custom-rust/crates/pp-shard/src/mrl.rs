//! F64 L2 normalisation (`unit_64`) and Matryoshka (MRL) truncation with the >= 256 floor.

use anyhow::{bail, Result};

pub const FULL_DIM: usize = 768;
pub const MRL_MIN_DIM: usize = 256;
pub const RAON_TAP_DIM: usize = 1536;

pub fn unit_64_inplace(v: &mut [f32]) {
    let norm = v
        .iter()
        .map(|&x| (x as f64) * (x as f64))
        .sum::<f64>()
        .sqrt();
    if norm > 1e-12 && norm.is_finite() {
        let inv = 1.0 / norm;
        for x in v.iter_mut() {
            *x = ((*x as f64) * inv) as f32;
        }
    }
}

pub fn unit_64(v: &[f32]) -> Vec<f32> {
    let mut o = v.to_vec();
    unit_64_inplace(&mut o);
    o
}

pub fn truncate_mrl_unit_64(v: &[f32], target_dim: usize) -> Result<Vec<f32>> {
    if target_dim < MRL_MIN_DIM {
        bail!("target_dim {target_dim} is below MRL preservation floor {MRL_MIN_DIM}");
    }
    if target_dim > v.len() {
        bail!(
            "target_dim {target_dim} exceeds embedding length {}",
            v.len()
        );
    }
    Ok(unit_64(&v[..target_dim]))
}

pub fn reject_f16_dtype(name: &str) -> Result<()> {
    let n = name.trim().to_ascii_lowercase();
    if matches!(n.as_str(), "f16" | "float16" | "half") {
        bail!("dtype '{name}' is forbidden (use f32 / bf16 for storage)");
    }
    Ok(())
}

pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let (mut d, mut na, mut nb) = (0f64, 0f64, 0f64);
    for (x, y) in a.iter().zip(b) {
        d += (*x as f64) * (*y as f64);
        na += (*x as f64) * (*x as f64);
        nb += (*y as f64) * (*y as f64);
    }
    if na <= 0.0 || nb <= 0.0 {
        0.0
    } else {
        d / (na.sqrt() * nb.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mrl_floor_and_norm() {
        let v: Vec<f32> = (0..768).map(|i| (i as f32).sin()).collect();
        assert!(truncate_mrl_unit_64(&v, 128).is_err());
        let t = truncate_mrl_unit_64(&v, 256).unwrap();
        let n: f64 = t.iter().map(|&x| (x as f64).powi(2)).sum();
        assert!((n - 1.0).abs() < 1e-6);
        assert!(reject_f16_dtype("F16").is_err() && reject_f16_dtype("f32").is_ok());
    }
}
