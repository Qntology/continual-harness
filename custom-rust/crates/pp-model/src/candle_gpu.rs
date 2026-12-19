//! GPU-accelerated inference via `Qntology/candle-rocm-vulkan` (AMD Radeon RX 6600 Vulkan / ROCm).
//! Falls back cleanly to CPU if no GPU runtime is available (PRD G-08).

use crate::{
    DensePatchOutput, NormWatchdog, ScoreError, DIM, HD, HEADS, IN_DIM, MLP_HIDDEN, OUT_DIM,
};
use anyhow::{bail, Context, Result};
use candle_core::{DType, Device, Tensor, D};
use image::{imageops::FilterType, RgbImage};
use safetensors::{Dtype, SafeTensors};
use std::path::Path;

fn probe_device(dev: candle_core::Result<Device>) -> Option<Device> {
    let d = dev.ok()?;
    let a = Tensor::arange(0f32, 6.0, &d).ok()?.reshape((2, 3)).ok()?;
    let b = a.t().ok()?.contiguous().ok()?;
    let _c = a.matmul(&b).ok()?.to_device(&Device::Cpu).ok()?;
    Some(d)
}

/// Select the best available `candle-rocm-vulkan` device (ROCm -> Vulkan -> Cpu).
pub fn select_best_device() -> (Device, String) {
    #[cfg(feature = "rocm")]
    if let Some(d) = probe_device(Device::new_rocm(0)) {
        return (d, "candle-rocm-vulkan:ROCm(0)".to_string());
    }
    #[cfg(feature = "vulkan")]
    if let Some(d) = probe_device(Device::new_vulkan(0)) {
        return (d, "candle-rocm-vulkan:Vulkan(0)".to_string());
    }
    (Device::Cpu, "candle-rocm-vulkan:Cpu".to_string())
}

/// Returns `(free_mb, total_mb)` for a GPU device if supported by the backend.
pub fn gpu_mem_info_mb(device: &Device) -> Option<(f64, f64)> {
    if device.is_cpu() {
        return None;
    }
    device.mem_info().ok().flatten().map(|(free, total)| {
        (
            free as f64 / (1024.0 * 1024.0),
            total as f64 / (1024.0 * 1024.0),
        )
    })
}

/// Trims idle GPU scratch pools on Vulkan/ROCm/CUDA after a forward pass.
pub fn trim_gpu_pool(device: &Device) {
    if !device.is_cpu() {
        let _ = device.trim_memory_pool(0);
    }
}

fn load_f32_tensor(
    st: &SafeTensors<'_>,
    name: &str,
    shape: &[usize],
    device: &Device,
) -> Result<Tensor> {
    let t = st
        .tensor(name)
        .with_context(|| format!("missing tensor {name}"))?;
    if t.dtype() != Dtype::F32 {
        bail!(
            "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
            t.dtype()
        );
    }
    let data: Vec<f32> = t
        .data()
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    let expected: usize = shape.iter().product();
    if data.len() != expected {
        bail!("tensor '{name}' len {} != {expected}", data.len());
    }
    Ok(Tensor::from_vec(data, shape, device)?)
}

/// GPU-resident `GemmaDensePatchHead-PokeUI` (5,913,600 F32 params + 32x768 prototype bank).
pub struct GpuDensePatchHead {
    pub device: Device,
    tap_norm: Tensor,                  // [1, 768]
    dw_w_t: Tensor,                    // [9, 768]
    dw_b: Tensor,                      // [1, 768]
    dw_idx_4x6: Vec<(Tensor, Tensor)>, // 9 pre-cached (idx[24], valid[24,1]) on GPU
    dw_scale_4x6: Tensor,              // [24, 1] pre-cached on GPU
    gate: Tensor,                      // [1, 768] sigmoid(local_gate)
    v_w_t: Tensor,                     // [768, 768]
    v_b: Tensor,                       // [1, 768]
    k_w_t: Tensor,                     // [768, 768]
    k_b: Tensor,                       // [1, 768]
    q_probe: Tensor,                   // [4, 192, 1]
    out_w_t: Tensor,                   // [768, 768]
    out_b: Tensor,                     // [1, 768]
    ctx_w_t: Tensor,                   // [768, 768]
    fc1_w_t: Tensor,                   // [768, 2304]
    fc1_b: Tensor,                     // [1, 2304]
    fc2_w_t: Tensor,                   // [2304, 768]
    fc2_b: Tensor,                     // [1, 768]
    bank_t: Tensor,                    // [768, N]
    pub watchdog: (f32, f32),
}

impl GpuDensePatchHead {
    pub fn load_safetensors(path: &Path, bank_vecs: &[Vec<f32>], device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
        }
        let wd = match st.tensor("watchdog_bounds") {
            Ok(t) => {
                let v: Vec<f32> = t
                    .data()
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                    .collect();
                (v[0], v[1])
            }
            Err(_) => (1e-3, 100.0),
        };
        let dw_w_t = load_f32_tensor(&st, "dw_conv.weight", &[9, DIM], device)?;
        let local_gate = load_f32_tensor(&st, "local_gate", &[1, DIM], device)?;
        let gate = candle_nn::ops::sigmoid(&local_gate)?;

        // Pre-cache (4, 6) dw_conv index/valid/scale tensors ONCE on GPU
        let (gh0, gw0, cells0) = (4usize, 6usize, 24usize);
        let mut dw_idx_4x6 = Vec::with_capacity(9);
        let mut n_p_4x6 = vec![0f32; cells0];
        for dr in -1isize..=1 {
            for dc in -1isize..=1 {
                let mut gathered = vec![0u32; cells0];
                let mut valid = vec![0f32; cells0];
                for r in 0..gh0 {
                    for c in 0..gw0 {
                        let p = r * gw0 + c;
                        let nr = r as isize + dr;
                        let nc = c as isize + dc;
                        if nr >= 0 && nr < gh0 as isize && nc >= 0 && nc < gw0 as isize {
                            let q = (nr as usize) * gw0 + (nc as usize);
                            gathered[p] = q as u32;
                            valid[p] = 1.0;
                            n_p_4x6[p] += 1.0;
                        }
                    }
                }
                let idx_t = Tensor::from_vec(gathered, (cells0,), device)?;
                let vmask_t = Tensor::from_vec(valid, (cells0, 1), device)?;
                dw_idx_4x6.push((idx_t, vmask_t));
            }
        }
        let scales_4x6: Vec<f32> = n_p_4x6.iter().map(|&n| 9.0 / n.max(1.0)).collect();
        let dw_scale_4x6 = Tensor::from_vec(scales_4x6, (cells0, 1), device)?;

        let n_bank = bank_vecs.len().max(1);
        let mut flat_bank = Vec::with_capacity(n_bank * DIM);
        for v in bank_vecs {
            flat_bank.extend_from_slice(v);
        }
        if bank_vecs.is_empty() {
            flat_bank.resize(DIM, 0.0);
        }
        let bank_t = Tensor::from_vec(flat_bank, (n_bank, DIM), device)?
            .t()?
            .contiguous()?;

        Ok(Self {
            device: device.clone(),
            tap_norm: load_f32_tensor(&st, "tap_norm.weight", &[1, DIM], device)?,
            dw_w_t,
            dw_b: load_f32_tensor(&st, "dw_conv.bias", &[1, DIM], device)?,
            dw_idx_4x6,
            dw_scale_4x6,
            gate,
            v_w_t: load_f32_tensor(&st, "map.v_proj.weight", &[DIM, DIM], device)?
                .t()?
                .contiguous()?,
            v_b: load_f32_tensor(&st, "map.v_proj.bias", &[1, DIM], device)?,
            k_w_t: load_f32_tensor(&st, "map.k_proj.weight", &[DIM, DIM], device)?
                .t()?
                .contiguous()?,
            k_b: load_f32_tensor(&st, "map.k_proj.bias", &[1, DIM], device)?,
            q_probe: load_f32_tensor(&st, "map.q_probe", &[HEADS, HD, 1], device)?,
            out_w_t: load_f32_tensor(&st, "map.out_proj.weight", &[DIM, DIM], device)?
                .t()?
                .contiguous()?,
            out_b: load_f32_tensor(&st, "map.out_proj.bias", &[1, DIM], device)?,
            ctx_w_t: load_f32_tensor(&st, "ctx_proj.weight", &[DIM, DIM], device)?
                .t()?
                .contiguous()?,
            fc1_w_t: load_f32_tensor(&st, "mlp.fc1.weight", &[MLP_HIDDEN, DIM], device)?
                .t()?
                .contiguous()?,
            fc1_b: load_f32_tensor(&st, "mlp.fc1.bias", &[1, MLP_HIDDEN], device)?,
            fc2_w_t: load_f32_tensor(&st, "mlp.fc2.weight", &[DIM, MLP_HIDDEN], device)?
                .t()?
                .contiguous()?,
            fc2_b: load_f32_tensor(&st, "mlp.fc2.bias", &[1, DIM], device)?,
            bank_t,
            watchdog: wd,
        })
    }

    pub fn forward_and_score(
        &self,
        h_tap: &[f32],
        grid: (usize, usize),
    ) -> Result<(DensePatchOutput, Vec<f32>)> {
        let (gh, gw) = grid;
        let cells = gh * gw;
        if h_tap.len() != cells * DIM {
            bail!("h_tap len {} != {cells}*{DIM}", h_tap.len());
        }
        let x = Tensor::from_slice(h_tap, (cells, DIM), &self.device)?;
        self.forward_and_score_tensor(&x, grid)
    }

    /// Zero-copy GPU-resident forward & score on an already-resident `[cells, 768]` tensor.
    pub fn forward_and_score_tensor(
        &self,
        x: &Tensor,
        grid: (usize, usize),
    ) -> Result<(DensePatchOutput, Vec<f32>)> {
        let (gh, gw) = grid;
        let cells = gh * gw;
        // RMSNorm
        let ms = x.sqr()?.mean_keepdim(D::Minus1)?;
        let inv = (ms + 1e-6f64)?.sqrt()?.recip()?;
        let h_norm = x.broadcast_mul(&inv)?.broadcast_mul(&self.tap_norm)?;

        // Exact 3x3 partial depthwise conv on GPU (zero CPU->GPU uploads for (4, 6))
        let mut dw_acc = Tensor::zeros((cells, DIM), DType::F32, &self.device)?;
        let dw = if grid == (4, 6) {
            for (k, (idx, vmask)) in self.dw_idx_4x6.iter().enumerate() {
                let shifted = h_norm.index_select(idx, 0)?.broadcast_mul(vmask)?;
                let kw = self.dw_w_t.narrow(0, k, 1)?;
                dw_acc = (dw_acc + shifted.broadcast_mul(&kw)?)?;
            }
            dw_acc
                .broadcast_mul(&self.dw_scale_4x6)?
                .broadcast_add(&self.dw_b)?
        } else {
            let mut n_p_vec = vec![0f32; cells];
            for dr in -1isize..=1 {
                for dc in -1isize..=1 {
                    let k = ((dr + 1) * 3 + (dc + 1)) as usize;
                    let mut gathered = vec![0u32; cells];
                    let mut valid = vec![0f32; cells];
                    for r in 0..gh {
                        for c in 0..gw {
                            let p = r * gw + c;
                            let nr = r as isize + dr;
                            let nc = c as isize + dc;
                            if nr >= 0 && nr < gh as isize && nc >= 0 && nc < gw as isize {
                                let q = (nr as usize) * gw + (nc as usize);
                                gathered[p] = q as u32;
                                valid[p] = 1.0;
                                n_p_vec[p] += 1.0;
                            }
                        }
                    }
                    let idx = Tensor::from_vec(gathered, (cells,), &self.device)?;
                    let vmask = Tensor::from_vec(valid, (cells, 1), &self.device)?;
                    let shifted = h_norm.index_select(&idx, 0)?.broadcast_mul(&vmask)?;
                    let kw = self.dw_w_t.narrow(0, k, 1)?;
                    dw_acc = (dw_acc + shifted.broadcast_mul(&kw)?)?;
                }
            }
            let scales: Vec<f32> = n_p_vec.iter().map(|&n| 9.0 / n.max(1.0)).collect();
            let scale_t = Tensor::from_vec(scales, (cells, 1), &self.device)?;
            dw_acc.broadcast_mul(&scale_t)?.broadcast_add(&self.dw_b)?
        };
        let x_open = (h_norm + dw.broadcast_mul(&self.gate)?)?;

        let v = x_open.matmul(&self.v_w_t)?.broadcast_add(&self.v_b)?;
        let k = x_open.matmul(&self.k_w_t)?.broadcast_add(&self.k_b)?;

        // 4-head MAP probe attention
        let k_h = k
            .reshape((cells, HEADS, HD))?
            .transpose(0, 1)?
            .contiguous()?; // [4, M, 192]
        let v_h = v
            .reshape((cells, HEADS, HD))?
            .transpose(0, 1)?
            .contiguous()?; // [4, M, 192]
        let scale_att = 1.0 / (HD as f64).sqrt();
        let sc = (k_h.matmul(&self.q_probe)?.squeeze(2)? * scale_att)?; // [4, M]
        let attn = candle_nn::ops::softmax_last_dim(&sc)?; // [4, M]
        let probe_weights: Vec<f32> = attn.mean(0)?.to_vec1()?;
        let u_pool = attn.unsqueeze(1)?.matmul(&v_h)?.reshape((1, DIM))?; // [1, 768]

        let g_raw_t = u_pool.matmul(&self.out_w_t)?.broadcast_add(&self.out_b)?; // [1, 768]
        let g_raw_norm: f64 = g_raw_t.sqr()?.sum_all()?.sqrt()?.to_scalar::<f32>()? as f64;
        let g_unit = (g_raw_t.clone() / g_raw_norm.max(1e-12))?;
        let scores: Vec<f32> = g_unit.matmul(&self.bank_t)?.squeeze(0)?.to_vec1()?;
        let pooled_768: Vec<f32> = g_unit.squeeze(0)?.to_vec1()?;

        // Batched [cells, 768] patch MLP on GPU (`out_proj(v) + ctx -> fc1 -> gelu -> fc2 + res -> unit`)
        let ctx_t = g_raw_t.matmul(&self.ctx_w_t)?; // [1, 768]
        let vp = v.matmul(&self.out_w_t)?.broadcast_add(&self.out_b)?;
        let pin = vp.broadcast_add(&ctx_t)?;
        let h_mlp = pin
            .matmul(&self.fc1_w_t)?
            .broadcast_add(&self.fc1_b)?
            .gelu()?;
        let m2 = h_mlp.matmul(&self.fc2_w_t)?.broadcast_add(&self.fc2_b)?;
        let raw_patches = (pin + m2)?;
        let p_norms = raw_patches.sqr()?.sum_keepdim(D::Minus1)?.sqrt()?;
        let p_norms_vec: Vec<f32> = p_norms.squeeze(1)?.to_vec1()?;
        let patch_unit = raw_patches.broadcast_div(&p_norms.clamp(1e-12f64, f64::MAX)?)?;
        let patch_embeds: Vec<f32> = patch_unit.flatten_all()?.to_vec1()?;

        // Check watchdog on g_raw and every patch
        let mut wd = !g_raw_norm.is_finite()
            || g_raw_norm < self.watchdog.0 as f64
            || g_raw_norm > self.watchdog.1 as f64
            || pooled_768.iter().any(|x| !x.is_finite());
        for &pn in &p_norms_vec {
            let pn64 = pn as f64;
            if !pn64.is_finite() || pn64 < self.watchdog.0 as f64 || pn64 > self.watchdog.1 as f64 {
                wd = true;
            }
        }
        let _ = &self.bank_t;

        Ok((
            DensePatchOutput {
                patch_embeds,
                pooled_768,
                probe_weights,
                watchdog_triggered: wd,
            },
            scores,
        ))
    }
}

/// GPU-resident `RaonGemmaMetricHead` (6,511,624 F32 params).
pub struct GpuMetricHead {
    pub device: Device,
    in_norm_w: Option<Tensor>,
    fc1_w_t: Tensor,
    fc1_b: Tensor,
    fc2_w_t: Tensor,
    fc2_b: Tensor,
    pub watchdog: NormWatchdog,
}

impl GpuMetricHead {
    pub fn load_safetensors(path: &Path, device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
        }
        let fc1_b_t = st.tensor("fc1.bias")?;
        let hidden = fc1_b_t.shape()[0];
        let in_norm_w = if st.tensor("in_norm.weight").is_ok() {
            Some(load_f32_tensor(
                &st,
                "in_norm.weight",
                &[1, IN_DIM],
                device,
            )?)
        } else {
            None
        };
        let watchdog = if st.tensor("watchdog_bounds").is_ok() {
            let t = st.tensor("watchdog_bounds")?;
            let v: Vec<f32> = t
                .data()
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            NormWatchdog {
                min_norm: v[0] as f64,
                max_norm: v[1] as f64,
            }
        } else {
            NormWatchdog::default()
        };
        Ok(Self {
            device: device.clone(),
            in_norm_w,
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[hidden, IN_DIM], device)?
                .t()?
                .contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, hidden], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[OUT_DIM, hidden], device)?
                .t()?
                .contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, OUT_DIM], device)?,
            watchdog,
        })
    }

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
        let x = Tensor::from_slice(tap, (1, IN_DIM), &self.device)
            .map_err(|e| ScoreError::Shape(e.to_string()))?;
        self.embed_tensor(&x)
    }

    /// Zero-copy GPU-resident metric projection on a `[1, 1536]` tensor.
    pub fn embed_tensor(&self, x_in: &Tensor) -> Result<Vec<f32>, ScoreError> {
        let go = || -> candle_core::Result<Vec<f32>> {
            let mut x = x_in.clone();
            if let Some(w) = &self.in_norm_w {
                let ms = x.sqr()?.mean_keepdim(D::Minus1)?;
                let inv = (ms + 1e-6f64)?.sqrt()?.recip()?;
                x = x.broadcast_mul(&inv)?.broadcast_mul(w)?;
            }
            let h = x
                .matmul(&self.fc1_w_t)?
                .broadcast_add(&self.fc1_b)?
                .gelu()?;
            let y = h.matmul(&self.fc2_w_t)?.broadcast_add(&self.fc2_b)?;
            y.squeeze(0)?.to_vec1()
        };
        let y = go().map_err(|e| ScoreError::Shape(e.to_string()))?;
        let n = self.watchdog.check(&y)?;
        Ok(y.into_iter()
            .map(|v| (v as f64 / n.max(1e-12)) as f32)
            .collect())
    }
}

pub const STUDENT_IN_DIM: usize = 2048;
pub const STUDENT_HID_DIM: usize = 512;

fn fnv1a_64(text: &str) -> u64 {
    let mut h: u64 = 14_695_981_039_346_656_037;
    for b in text.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1_099_511_628_211);
    }
    h
}

/// Bit-exact FNV-1a 64-bit signed unigram+bigram hashing matching `distill_raon_tap_student.py`.
pub fn hash_obs_prompt_2048(prompt: &str) -> Vec<f32> {
    let lower = prompt.to_ascii_lowercase();
    let toks: Vec<&str> = lower.split_whitespace().collect();
    let mut v = vec![0.0f32; STUDENT_IN_DIM];
    for (i, t) in toks.iter().enumerate() {
        let h = fnv1a_64(t);
        let idx = (h % STUDENT_IN_DIM as u64) as usize;
        v[idx] += if (h >> 63) == 0 { 1.0 } else { -1.0 };
        if i + 1 < toks.len() {
            let bg = format!("{t}_{}", toks[i + 1]);
            let hb = fnv1a_64(&bg);
            let bidx = (hb % STUDENT_IN_DIM as u64) as usize;
            v[bidx] += if (hb >> 63) == 0 { 0.75 } else { -0.75 };
        }
    }
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

/// GPU-resident `RaonTextTapStudent` (2048 -> 512 GELU + LayerNorm -> 1536 F32), distilled from `KRAFTON/Raon-1-nano`.
pub struct GpuTextTapStudent {
    pub device: Device,
    fc1_w_t: Tensor,
    fc1_b: Tensor,
    ln1_w: Tensor,
    ln1_b: Tensor,
    fc2_w_t: Tensor,
    fc2_b: Tensor,
}

impl GpuTextTapStudent {
    pub fn load_safetensors(path: &Path, device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
        }
        Ok(Self {
            device: device.clone(),
            fc1_w_t: load_f32_tensor(
                &st,
                "fc1.weight",
                &[STUDENT_HID_DIM, STUDENT_IN_DIM],
                device,
            )?
            .t()?
            .contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, STUDENT_HID_DIM], device)?,
            ln1_w: load_f32_tensor(&st, "ln1.weight", &[1, STUDENT_HID_DIM], device)?,
            ln1_b: load_f32_tensor(&st, "ln1.bias", &[1, STUDENT_HID_DIM], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[IN_DIM, STUDENT_HID_DIM], device)?
                .t()?
                .contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, IN_DIM], device)?,
        })
    }

    pub fn embed_tensor(&self, feat_2048: &[f32]) -> Result<Tensor, ScoreError> {
        if feat_2048.len() != STUDENT_IN_DIM {
            return Err(ScoreError::Shape(format!(
                "feat len {} != {STUDENT_IN_DIM}",
                feat_2048.len()
            )));
        }
        if feat_2048.iter().any(|x| !x.is_finite()) {
            return Err(ScoreError::NonFinite);
        }
        let go = || -> candle_core::Result<Tensor> {
            let x = Tensor::from_slice(feat_2048, (1, STUDENT_IN_DIM), &self.device)?;
            let h = x
                .matmul(&self.fc1_w_t)?
                .broadcast_add(&self.fc1_b)?
                .gelu()?;
            let mean = h.mean_keepdim(D::Minus1)?;
            let diff = h.broadcast_sub(&mean)?;
            let var = diff.sqr()?.mean_keepdim(D::Minus1)?;
            let inv = (var + 1e-5f64)?.sqrt()?.recip()?;
            let hn = diff
                .broadcast_mul(&inv)?
                .broadcast_mul(&self.ln1_w)?
                .broadcast_add(&self.ln1_b)?;
            hn.matmul(&self.fc2_w_t)?.broadcast_add(&self.fc2_b)
        };
        go().map_err(|e| ScoreError::Shape(e.to_string()))
    }

    pub fn embed(&self, feat_2048: &[f32]) -> Result<Vec<f32>, ScoreError> {
        let y = self.embed_tensor(feat_2048)?;
        let out: Vec<f32> = y
            .squeeze(0)
            .and_then(|t| t.to_vec1())
            .map_err(|e| ScoreError::Shape(e.to_string()))?;
        if out.iter().any(|x| !x.is_finite()) {
            return Err(ScoreError::NonFinite);
        }
        Ok(out)
    }

    pub fn embed_prompt(&self, prompt: &str) -> Result<Vec<f32>, ScoreError> {
        self.embed(&hash_obs_prompt_2048(prompt))
    }
}

/// GPU-resident clean-room 28px translation-invariant per-patch 184d -> [24, 768] vision student (`poke_vision_student.safetensors`, F32).
pub struct GpuPokeVisionStudent {
    pub device: Device,
    in_norm: Tensor,
    skip_w_t: Tensor,
    fc1_w_t: Tensor,
    fc1_b: Tensor,
    fc2_w_t: Tensor,
    fc2_b: Tensor,
}

impl GpuPokeVisionStudent {
    pub fn load_safetensors(path: &Path, device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
        }
        let in_dim = 184usize;
        Ok(Self {
            device: device.clone(),
            in_norm: load_f32_tensor(&st, "in_norm.weight", &[1, in_dim], device)?,
            skip_w_t: load_f32_tensor(&st, "skip.weight", &[DIM, in_dim], device)?
                .t()?
                .contiguous()?,
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[DIM, in_dim], device)?
                .t()?
                .contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, DIM], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[DIM, DIM], device)?
                .t()?
                .contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, DIM], device)?,
        })
    }

    /// Zero-copy GPU-resident `[24, 768]` patch tap extraction.
    pub fn extract_taps_tensor(&self, rgb: &[u8], w: u32, h: u32) -> Result<Tensor> {
        let img = RgbImage::from_raw(w, h, rgb.to_vec()).context("RgbImage::from_raw")?;
        let resized = if w == 168 && h == 112 {
            img
        } else {
            image::imageops::resize(&img, 168, 112, FilterType::Triangle)
        };
        let raw = resized.as_raw();
        let mut feats = Vec::with_capacity(24 * 184);
        for tr in 0..4usize {
            for tc in 0..6usize {
                let mut cell = [0u8; 28 * 28 * 3];
                for dy in 0..28usize {
                    let src_off = ((tr * 28 + dy) * 168 + tc * 28) * 3;
                    let dst_off = dy * 28 * 3;
                    cell[dst_off..dst_off + 28 * 3]
                        .copy_from_slice(&raw[src_off..src_off + 28 * 3]);
                }
                let desc = pp_vision::PatchTapProjector::cell_descriptor(&cell, tr, tc);
                feats.extend_from_slice(&desc);
            }
        }
        let f_t = Tensor::from_vec(feats, (24, 184), &self.device)?;
        let ms_in = f_t.sqr()?.mean_keepdim(D::Minus1)?;
        let f_norm = f_t
            .broadcast_mul(&(ms_in + 1e-6f64)?.sqrt()?.recip()?)?
            .broadcast_mul(&self.in_norm)?;
        let skip = f_norm.matmul(&self.skip_w_t)?;
        let h = f_norm
            .matmul(&self.fc1_w_t)?
            .broadcast_add(&self.fc1_b)?
            .gelu()?;
        let mlp = h.matmul(&self.fc2_w_t)?.broadcast_add(&self.fc2_b)?;
        Ok((skip + mlp)?)
    }

    pub fn extract_taps_rgb(&self, rgb: &[u8], w: u32, h: u32) -> Result<Vec<f32>> {
        let out = self.extract_taps_tensor(rgb, w, h)?;
        let res: Vec<f32> = out.flatten_all()?.to_vec1()?;
        if res.iter().any(|x| !x.is_finite()) {
            bail!("GpuPokeVisionStudent produced non-finite output");
        }
        Ok(res)
    }
}

/// GPU-resident Vision-to-Raon1536 Bridge (`raon_vision_bridge.safetensors`, F32).
pub struct GpuRaonVisionBridge {
    pub device: Device,
    vis_norm: Tensor,
    fc1_w_t: Tensor,
    fc1_b: Tensor,
    fc2_w_t: Tensor,
    fc2_b: Tensor,
    gate: Tensor,
}

impl GpuRaonVisionBridge {
    pub fn load_safetensors(path: &Path, device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
        }
        let vg = load_f32_tensor(&st, "vis_gate", &[1, IN_DIM], device)?;
        Ok(Self {
            device: device.clone(),
            vis_norm: load_f32_tensor(&st, "vis_norm.weight", &[1, IN_DIM], device)?,
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[DIM, IN_DIM], device)?
                .t()?
                .contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, DIM], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[IN_DIM, DIM], device)?
                .t()?
                .contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, IN_DIM], device)?,
            gate: candle_nn::ops::sigmoid(&vg)?,
        })
    }

    /// Zero-copy GPU-resident fusion on a `[1, 1536]` text tap tensor.
    pub fn fuse_tensor(
        &self,
        t_t: &Tensor,
        vis_pooled_768: &[f32],
        vis_arena_768: &[f32],
    ) -> Result<Tensor> {
        let mut vp = Vec::with_capacity(IN_DIM);
        vp.extend_from_slice(vis_pooled_768);
        vp.extend_from_slice(vis_arena_768);
        let v_t = Tensor::from_vec(vp, (1, IN_DIM), &self.device)?;
        let ms = v_t.sqr()?.mean_keepdim(D::Minus1)?;
        let vn = v_t
            .broadcast_mul(&(ms + 1e-6f64)?.sqrt()?.recip()?)?
            .broadcast_mul(&self.vis_norm)?;
        let h = vn
            .matmul(&self.fc1_w_t)?
            .broadcast_add(&self.fc1_b)?
            .gelu()?;
        let delta = h
            .matmul(&self.fc2_w_t)?
            .broadcast_add(&self.fc2_b)?
            .broadcast_mul(&self.gate)?;
        Ok((t_t + delta)?)
    }

    pub fn fuse(
        &self,
        text_tap_1536: &[f32],
        vis_pooled_768: &[f32],
        vis_arena_768: &[f32],
    ) -> Result<Vec<f32>> {
        let t_t = Tensor::from_slice(text_tap_1536, (1, IN_DIM), &self.device)?;
        let fused = self.fuse_tensor(&t_t, vis_pooled_768, vis_arena_768)?;
        let res: Vec<f32> = fused.squeeze(0)?.to_vec1()?;
        if res.iter().any(|x| !x.is_finite()) {
            bail!("GpuRaonVisionBridge produced non-finite output");
        }
        Ok(res)
    }
}

pub const JEV_QK_DIM: usize = 256;
pub const JEV_MLP_HID: usize = 512;

/// GPU-resident 0-Generation 2-Layer L2-Norm Cosine JEV Pointer Head (`1536 -> 512 -> 256`, F32-only).
pub struct GpuJevHead {
    pub device: Device,
    q_fc1_w_t: Tensor,
    q_fc1_b: Tensor,
    q_fc2_w_t: Tensor,
    q_fc2_b: Tensor,
    k_fc1_w_t: Tensor,
    k_fc1_b: Tensor,
    k_fc2_w_t: Tensor,
    k_fc2_b: Tensor,
    scale: f64,
}

impl GpuJevHead {
    pub fn load_safetensors(path: &Path, device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        let s_t = load_f32_tensor(&st, "logit_scale", &[1], device)?;
        let scale = s_t.to_vec1::<f32>()?[0] as f64;
        Ok(Self {
            device: device.clone(),
            q_fc1_w_t: load_f32_tensor(&st, "q_fc1.weight", &[JEV_MLP_HID, IN_DIM], device)?
                .t()?
                .contiguous()?,
            q_fc1_b: load_f32_tensor(&st, "q_fc1.bias", &[1, JEV_MLP_HID], device)?,
            q_fc2_w_t: load_f32_tensor(&st, "q_fc2.weight", &[JEV_QK_DIM, JEV_MLP_HID], device)?
                .t()?
                .contiguous()?,
            q_fc2_b: load_f32_tensor(&st, "q_fc2.bias", &[1, JEV_QK_DIM], device)?,
            k_fc1_w_t: load_f32_tensor(&st, "k_fc1.weight", &[JEV_MLP_HID, IN_DIM], device)?
                .t()?
                .contiguous()?,
            k_fc1_b: load_f32_tensor(&st, "k_fc1.bias", &[1, JEV_MLP_HID], device)?,
            k_fc2_w_t: load_f32_tensor(&st, "k_fc2.weight", &[JEV_QK_DIM, JEV_MLP_HID], device)?
                .t()?
                .contiguous()?,
            k_fc2_b: load_f32_tensor(&st, "k_fc2.bias", &[1, JEV_QK_DIM], device)?,
            scale,
        })
    }

    pub fn probabilities(&self, h_query: &[f32], h_opts: &[&[f32]]) -> Result<Vec<f32>> {
        if h_query.len() != IN_DIM || h_opts.is_empty() {
            bail!("invalid GpuJevHead input");
        }
        let q_in = Tensor::from_slice(h_query, (1, IN_DIM), &self.device)?;
        let mut flat = Vec::with_capacity(h_opts.len() * IN_DIM);
        for o in h_opts {
            if o.len() != IN_DIM {
                bail!("option hidden dim != {IN_DIM}");
            }
            flat.extend_from_slice(o);
        }
        let k_in = Tensor::from_vec(flat, (h_opts.len(), IN_DIM), &self.device)?;
        self.probabilities_tensor(&q_in, &k_in)
    }

    /// Zero-copy GPU-resident JEV scoring on `[1, 1536]` query and `[K, 1536]` option tensors.
    pub fn probabilities_tensor(&self, q_in: &Tensor, k_in: &Tensor) -> Result<Vec<f32>> {
        let q_h = q_in
            .matmul(&self.q_fc1_w_t)?
            .broadcast_add(&self.q_fc1_b)?
            .gelu()?;
        let q_raw = q_h.matmul(&self.q_fc2_w_t)?.broadcast_add(&self.q_fc2_b)?;
        let q_n = q_raw
            .sqr()?
            .sum_keepdim(D::Minus1)?
            .sqrt()?
            .clamp(1e-12f64, f64::MAX)?;
        let q = q_raw.broadcast_div(&q_n)?; // [1, 256]

        let k_h = k_in
            .matmul(&self.k_fc1_w_t)?
            .broadcast_add(&self.k_fc1_b)?
            .gelu()?;
        let k_raw = k_h.matmul(&self.k_fc2_w_t)?.broadcast_add(&self.k_fc2_b)?;
        let k_n = k_raw
            .sqr()?
            .sum_keepdim(D::Minus1)?
            .sqrt()?
            .clamp(1e-12f64, f64::MAX)?;
        let k = k_raw.broadcast_div(&k_n)?; // [K, 256]

        let logits = (k.matmul(&q.t()?)?.squeeze(1)? * self.scale)?; // [K]
        let probs: Vec<f32> = candle_nn::ops::softmax_last_dim(&logits)?.to_vec1()?;
        if probs.iter().any(|x| !x.is_finite()) {
            bail!("GpuJevHead produced non-finite probabilities");
        }
        Ok(probs)
    }
}

/// GPU-resident `< 0.5ms` Vulkan fallback JEV Student (`2048` hashed features -> `256` Q/K).
pub struct GpuJevStudent {
    pub device: Device,
    q_fc1_w_t: Tensor,
    q_fc1_b: Tensor,
    q_fc2_w_t: Tensor,
    q_fc2_b: Tensor,
    k_fc1_w_t: Tensor,
    k_fc1_b: Tensor,
    k_fc2_w_t: Tensor,
    k_fc2_b: Tensor,
    scale: f64,
}

impl GpuJevStudent {
    pub fn load_safetensors(path: &Path, device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        let s_t = load_f32_tensor(&st, "logit_scale", &[1], device)?;
        let scale = s_t.to_vec1::<f32>()?[0] as f64;
        Ok(Self {
            device: device.clone(),
            q_fc1_w_t: load_f32_tensor(&st, "q_fc1.weight", &[JEV_QK_DIM, 2048], device)?
                .t()?
                .contiguous()?,
            q_fc1_b: load_f32_tensor(&st, "q_fc1.bias", &[1, JEV_QK_DIM], device)?,
            q_fc2_w_t: load_f32_tensor(&st, "q_fc2.weight", &[JEV_QK_DIM, JEV_QK_DIM], device)?
                .t()?
                .contiguous()?,
            q_fc2_b: load_f32_tensor(&st, "q_fc2.bias", &[1, JEV_QK_DIM], device)?,
            k_fc1_w_t: load_f32_tensor(&st, "k_fc1.weight", &[JEV_QK_DIM, 2048], device)?
                .t()?
                .contiguous()?,
            k_fc1_b: load_f32_tensor(&st, "k_fc1.bias", &[1, JEV_QK_DIM], device)?,
            k_fc2_w_t: load_f32_tensor(&st, "k_fc2.weight", &[JEV_QK_DIM, JEV_QK_DIM], device)?
                .t()?
                .contiguous()?,
            k_fc2_b: load_f32_tensor(&st, "k_fc2.bias", &[1, JEV_QK_DIM], device)?,
            scale,
        })
    }

    pub fn score_options(&self, facts_str: &str, options: &[String]) -> Result<Vec<f32>> {
        if options.is_empty() {
            bail!("empty options");
        }
        let fq = hash_obs_prompt_2048(facts_str);
        let xq = Tensor::from_slice(&fq, (1, 2048), &self.device)?;
        let hq = xq
            .matmul(&self.q_fc1_w_t)?
            .broadcast_add(&self.q_fc1_b)?
            .gelu()?;
        let q_raw = hq.matmul(&self.q_fc2_w_t)?.broadcast_add(&self.q_fc2_b)?;
        let q_n = q_raw
            .sqr()?
            .sum_keepdim(D::Minus1)?
            .sqrt()?
            .clamp(1e-12f64, f64::MAX)?;
        let q = q_raw.broadcast_div(&q_n)?; // [1, 256]

        let mut flat = Vec::with_capacity(options.len() * 2048);
        for opt in options {
            let target = opt.split_once(':').map(|(_, t)| t).unwrap_or("");
            let is_prev =
                (!target.is_empty() && facts_str.contains(&format!("prev={target}"))) as u8;
            let is_cur = (!target.is_empty() && facts_str.contains(&format!("map={target}"))) as u8;
            let o_clean = opt.replace([':', '_'], " ");
            let fk = hash_obs_prompt_2048(&format!(
                "opt={opt} {o_clean} is_prev={is_prev} is_cur={is_cur}"
            ));
            flat.extend_from_slice(&fk);
        }
        let xk = Tensor::from_vec(flat, (options.len(), 2048), &self.device)?;
        let hk = xk
            .matmul(&self.k_fc1_w_t)?
            .broadcast_add(&self.k_fc1_b)?
            .gelu()?;
        let k_raw = hk.matmul(&self.k_fc2_w_t)?.broadcast_add(&self.k_fc2_b)?;
        let k_n = k_raw
            .sqr()?
            .sum_keepdim(D::Minus1)?
            .sqrt()?
            .clamp(1e-12f64, f64::MAX)?;
        let k = k_raw.broadcast_div(&k_n)?; // [K, 256]

        let logits = (k.matmul(&q.t()?)?.squeeze(1)? * self.scale)?;
        let probs: Vec<f32> = candle_nn::ops::softmax_last_dim(&logits)?.to_vec1()?;
        if probs.iter().any(|x| !x.is_finite()) {
            bail!("GpuJevStudent produced non-finite probabilities");
        }
        Ok(probs)
    }
}

pub const INDOOR_HID1: usize = 384;
pub const INDOOR_HID2: usize = 192;
pub const INDOOR_ACTIONS: usize = 6;
pub const INDOOR_ABSTAIN: usize = 5;
/// Map identity weights for indoor policy features. Training may use map
/// dropout for robustness, but the runtime hash keeps these weights.
pub const INDOOR_MAP_TOKEN_WEIGHT: f32 = 4.5;
pub const INDOOR_MAP_BIGRAM_WEIGHT: f32 = 2.0;

/// Signed FNV-1a 2048-d feature hashing for indoor policy prompts.
pub fn hash_indoor_prompt_2048(prompt: &str) -> Vec<f32> {
    let lower = prompt.to_ascii_lowercase();
    let toks: Vec<&str> = lower.split_whitespace().collect();
    let mut v = vec![0.0f32; STUDENT_IN_DIM];
    for (i, t) in toks.iter().enumerate() {
        if t.starts_with("map=") {
            for k in 0..4usize {
                let salted = format!("mk{k}:{t}");
                let hk = fnv1a_64(&salted);
                let idx = (hk % STUDENT_IN_DIM as u64) as usize;
                v[idx] += if (hk >> 63) == 0 {
                    INDOOR_MAP_TOKEN_WEIGHT
                } else {
                    -INDOOR_MAP_TOKEN_WEIGHT
                };
            }
        } else {
            let h = fnv1a_64(t);
            let idx = (h % STUDENT_IN_DIM as u64) as usize;
            v[idx] += if (h >> 63) == 0 { 1.0 } else { -1.0 };
        }
        if i + 1 < toks.len() {
            let bg = format!("{t}_{}", toks[i + 1]);
            let hb = fnv1a_64(&bg);
            let bidx = (hb % STUDENT_IN_DIM as u64) as usize;
            let bw = if t.starts_with("map=") {
                INDOOR_MAP_BIGRAM_WEIGHT
            } else {
                0.75f32
            };
            v[bidx] += if (hb >> 63) == 0 { bw } else { -bw };
        }
    }
    let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-8 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

pub const TILE_GRID_W: usize = 15;
pub const TILE_GRID_H: usize = 9;
pub const TILE_CELLS: usize = TILE_GRID_W * TILE_GRID_H;
pub const TILE_IN_DIM: usize = 192;
pub const TILE_HID: usize = 128;
pub const TILE_CLASSES: usize = 10;
pub const TILE_CHARS: [char; TILE_CLASSES] = ['.', '#', '~', 'W', 'D', 'N', '↓', '←', '→', '*'];

/// Per-frame 15x9 Emerald camera tile classification output (`dx in -7..=7, dy in -4..=4`).
#[derive(Debug, Clone)]
pub struct TileVisionGrid {
    pub classes: [u8; TILE_CELLS],
    pub chars: [char; TILE_CELLS],
    pub lumas: [f32; TILE_CELLS],
    pub probs: Vec<f32>,
}

impl TileVisionGrid {
    #[inline]
    pub fn cell_idx(dx: i32, dy: i32) -> Option<usize> {
        if (-7..=7).contains(&dx) && (-4..=4).contains(&dy) {
            Some(((dy + 4) as usize) * TILE_GRID_W + ((dx + 7) as usize))
        } else {
            None
        }
    }

    #[inline]
    pub fn char_at(&self, dx: i32, dy: i32) -> Option<char> {
        Self::cell_idx(dx, dy).map(|i| self.chars[i])
    }

    #[inline]
    pub fn luma_at(&self, dx: i32, dy: i32) -> f32 {
        Self::cell_idx(dx, dy).map(|i| self.lumas[i]).unwrap_or(0.0)
    }

    #[inline]
    pub fn probs_at(&self, dx: i32, dy: i32) -> Option<&[f32]> {
        Self::cell_idx(dx, dy).map(|i| &self.probs[i * TILE_CLASSES..(i + 1) * TILE_CLASSES])
    }
}

/// Extract 135 x 192 (8x8x3 2x2 box-averaged, normalized `u8/127.5 - 1.0`) features aligned to
/// Emerald GBA's `15x9` camera tile grid (`x0 = c*16, y0 = 8 + r*16`) + per-tile mean luma `[0, 1]`.
pub fn extract_tile_patches_135x192(
    rgb: &[u8],
    w: u32,
    h: u32,
) -> Result<(Vec<f32>, [f32; TILE_CELLS])> {
    if rgb.len() != (w as usize) * (h as usize) * 3 {
        bail!(
            "extract_tile_patches_135x192: buffer len {} != {}*{}*3",
            rgb.len(),
            w,
            h
        );
    }
    let owned;
    let raw: &[u8] = if w == 240 && h == 160 {
        rgb
    } else {
        let img = RgbImage::from_raw(w, h, rgb.to_vec()).context("RgbImage::from_raw")?;
        owned = image::imageops::resize(&img, 240, 160, FilterType::Triangle);
        owned.as_raw()
    };
    let mut feats = Vec::with_capacity(TILE_CELLS * TILE_IN_DIM);
    let mut lumas = [0.0f32; TILE_CELLS];
    for r in 0..TILE_GRID_H {
        let y0 = 8 + r * 16;
        for c in 0..TILE_GRID_W {
            let x0 = c * 16;
            let idx = r * TILE_GRID_W + c;
            let mut luma_sum = 0.0f32;
            for py in 0..16usize {
                let row_off = (y0 + py) * 240 + x0;
                for px in 0..16usize {
                    let o = (row_off + px) * 3;
                    luma_sum += 0.299 * raw[o] as f32
                        + 0.587 * raw[o + 1] as f32
                        + 0.114 * raw[o + 2] as f32;
                }
            }
            lumas[idx] = luma_sum / (256.0 * 255.0);
            for by in 0..8usize {
                let yy = y0 + by * 2;
                for bx in 0..8usize {
                    let xx = x0 + bx * 2;
                    let o00 = (yy * 240 + xx) * 3;
                    let o01 = (yy * 240 + xx + 1) * 3;
                    let o10 = ((yy + 1) * 240 + xx) * 3;
                    let o11 = ((yy + 1) * 240 + xx + 1) * 3;
                    for ch in 0..3usize {
                        let s = raw[o00 + ch] as u16
                            + raw[o01 + ch] as u16
                            + raw[o10 + ch] as u16
                            + raw[o11 + ch] as u16;
                        let q = ((s + 2) >> 2) as u8;
                        feats.push((q as f32) / 127.5 - 1.0);
                    }
                }
            }
        }
    }
    Ok((feats, lumas))
}

/// GPU/CPU-resident `TileVisionNet` (~61.7K F32 params): `240x160` RGB -> `15x9` tile class predictions.
pub struct GpuTileVisionNet {
    pub device: Device,
    fc0_w_t: Tensor,
    fc0_b: Tensor,
    norm0_w: Tensor,
    dw1_w: Tensor,
    dw1_b: Tensor,
    pw1_w_t: Tensor,
    pw1_b: Tensor,
    norm1_w: Tensor,
    dw2_w: Tensor,
    dw2_b: Tensor,
    pw2_w_t: Tensor,
    pw2_b: Tensor,
    norm2_w: Tensor,
    head_w_t: Tensor,
    head_b: Tensor,
    dw_idx: Vec<(Tensor, Tensor)>,
    dw_scale: Tensor,
}

impl GpuTileVisionNet {
    pub fn load_safetensors(path: &Path, device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
        }
        let mut dw_idx = Vec::with_capacity(9);
        let mut n_p = vec![0.0f32; TILE_CELLS];
        for dr in -1isize..=1 {
            for dc in -1isize..=1 {
                let mut gathered = vec![0u32; TILE_CELLS];
                let mut valid = vec![0.0f32; TILE_CELLS];
                for r in 0..TILE_GRID_H {
                    for c in 0..TILE_GRID_W {
                        let p = r * TILE_GRID_W + c;
                        let nr = r as isize + dr;
                        let nc = c as isize + dc;
                        if nr >= 0
                            && nr < TILE_GRID_H as isize
                            && nc >= 0
                            && nc < TILE_GRID_W as isize
                        {
                            let q = (nr as usize) * TILE_GRID_W + (nc as usize);
                            gathered[p] = q as u32;
                            valid[p] = 1.0;
                            n_p[p] += 1.0;
                        }
                    }
                }
                dw_idx.push((
                    Tensor::from_vec(gathered, (TILE_CELLS,), device)?,
                    Tensor::from_vec(valid, (TILE_CELLS, 1), device)?,
                ));
            }
        }
        let scales: Vec<f32> = n_p.iter().map(|&n| 9.0 / n.max(1.0)).collect();
        let dw_scale = Tensor::from_vec(scales, (TILE_CELLS, 1), device)?;

        Ok(Self {
            device: device.clone(),
            fc0_w_t: load_f32_tensor(&st, "fc0.weight", &[TILE_HID, TILE_IN_DIM], device)?
                .t()?
                .contiguous()?,
            fc0_b: load_f32_tensor(&st, "fc0.bias", &[1, TILE_HID], device)?,
            norm0_w: load_f32_tensor(&st, "norm0.weight", &[1, TILE_HID], device)?,
            dw1_w: load_f32_tensor(&st, "dw1.weight", &[9, TILE_HID], device)?,
            dw1_b: load_f32_tensor(&st, "dw1.bias", &[1, TILE_HID], device)?,
            pw1_w_t: load_f32_tensor(&st, "pw1.weight", &[TILE_HID, TILE_HID], device)?
                .t()?
                .contiguous()?,
            pw1_b: load_f32_tensor(&st, "pw1.bias", &[1, TILE_HID], device)?,
            norm1_w: load_f32_tensor(&st, "norm1.weight", &[1, TILE_HID], device)?,
            dw2_w: load_f32_tensor(&st, "dw2.weight", &[9, TILE_HID], device)?,
            dw2_b: load_f32_tensor(&st, "dw2.bias", &[1, TILE_HID], device)?,
            pw2_w_t: load_f32_tensor(&st, "pw2.weight", &[TILE_HID, TILE_HID], device)?
                .t()?
                .contiguous()?,
            pw2_b: load_f32_tensor(&st, "pw2.bias", &[1, TILE_HID], device)?,
            norm2_w: load_f32_tensor(&st, "norm2.weight", &[1, TILE_HID], device)?,
            head_w_t: load_f32_tensor(&st, "head.weight", &[TILE_CLASSES, TILE_HID], device)?
                .t()?
                .contiguous()?,
            head_b: load_f32_tensor(&st, "head.bias", &[1, TILE_CLASSES], device)?,
            dw_idx,
            dw_scale,
        })
    }

    fn rms_norm(x: &Tensor, w: &Tensor) -> candle_core::Result<Tensor> {
        let ms = x.sqr()?.mean_keepdim(D::Minus1)?;
        let inv = (ms + 1e-6f64)?.sqrt()?.recip()?;
        x.broadcast_mul(&inv)?.broadcast_mul(w)
    }

    fn dw_conv3x3(&self, x: &Tensor, w: &Tensor, b: &Tensor) -> candle_core::Result<Tensor> {
        let mut acc = Tensor::zeros((TILE_CELLS, TILE_HID), DType::F32, &self.device)?;
        for (k, (idx_t, valid_t)) in self.dw_idx.iter().enumerate() {
            let g = x.index_select(idx_t, 0)?;
            let wk = w.narrow(0, k, 1)?;
            let contrib = g.broadcast_mul(&wk)?.broadcast_mul(valid_t)?;
            acc = (acc + contrib)?;
        }
        acc.broadcast_mul(&self.dw_scale)?.broadcast_add(b)
    }

    pub fn predict_grid(&self, rgb: &[u8], w: u32, h: u32) -> Result<TileVisionGrid> {
        let (feats, lumas) = extract_tile_patches_135x192(rgb, w, h)?;
        let x = Tensor::from_vec(feats, (TILE_CELLS, TILE_IN_DIM), &self.device)?;
        let h0_pre = x
            .matmul(&self.fc0_w_t)?
            .broadcast_add(&self.fc0_b)?
            .gelu()?;
        let h0 = Self::rms_norm(&h0_pre, &self.norm0_w)?;

        let d1 = self.dw_conv3x3(&h0, &self.dw1_w, &self.dw1_b)?;
        let p1 = d1
            .matmul(&self.pw1_w_t)?
            .broadcast_add(&self.pw1_b)?
            .gelu()?;
        let h1 = Self::rms_norm(&(&h0 + p1)?, &self.norm1_w)?;

        let d2 = self.dw_conv3x3(&h1, &self.dw2_w, &self.dw2_b)?;
        let p2 = d2
            .matmul(&self.pw2_w_t)?
            .broadcast_add(&self.pw2_b)?
            .gelu()?;
        let h2 = Self::rms_norm(&(&h1 + p2)?, &self.norm2_w)?;

        let logits = h2.matmul(&self.head_w_t)?.broadcast_add(&self.head_b)?;
        let probs: Vec<f32> = candle_nn::ops::softmax_last_dim(&logits)?
            .flatten_all()?
            .to_vec1()?;
        if probs.len() != TILE_CELLS * TILE_CLASSES || probs.iter().any(|p| !p.is_finite()) {
            bail!("GpuTileVisionNet produced invalid probabilities");
        }
        let mut classes = [0u8; TILE_CELLS];
        let mut chars = ['.'; TILE_CELLS];
        for i in 0..TILE_CELLS {
            let row = &probs[i * TILE_CLASSES..(i + 1) * TILE_CLASSES];
            let best = row
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(k, _)| k)
                .unwrap_or(0);
            classes[i] = best as u8;
            chars[i] = TILE_CHARS[best];
        }
        Ok(TileVisionGrid {
            classes,
            chars,
            lumas,
            probs,
        })
    }
}

/// CPU-resident (0 MB VRAM) indoor local-sensor policy: hashed 2048 prompt -> 384 -> 192 -> 6 actions
/// (`Up, Down, Left, Right, InteractA, ABSTAIN`) with optional L2-normalized `h2` OOD cosine gate.
pub struct GpuIndoorPolicy {
    pub device: Device,
    fc1_w_t: Tensor,
    fc1_b: Tensor,
    fc2_w_t: Tensor,
    fc2_b: Tensor,
    fc3_w_t: Tensor,
    fc3_b: Tensor,
    ood_protos_t: Option<Tensor>,
    ood_cos_thresh: f32,
}

impl GpuIndoorPolicy {
    pub fn load(path: &Path) -> Result<Self> {
        let device = Device::Cpu;
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
        }
        let (ood_protos_t, ood_cos_thresh) =
            match (st.tensor("ood_protos"), st.tensor("ood_cos_thresh")) {
                (Ok(pt), Ok(_)) => {
                    let shp = pt.shape();
                    if shp.len() != 2 || shp[0] == 0 || shp[1] != INDOOR_HID2 {
                        bail!("tensor 'ood_protos' shape {:?} != [K, {INDOOR_HID2}]", shp);
                    }
                    let p = load_f32_tensor(&st, "ood_protos", shp, &device)?
                        .t()?
                        .contiguous()?;
                    let th =
                        load_f32_tensor(&st, "ood_cos_thresh", &[1], &device)?.to_vec1::<f32>()?[0];
                    (Some(p), th)
                }
                _ => (None, 0.0),
            };
        Ok(Self {
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[INDOOR_HID1, STUDENT_IN_DIM], &device)?
                .t()?
                .contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, INDOOR_HID1], &device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[INDOOR_HID2, INDOOR_HID1], &device)?
                .t()?
                .contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, INDOOR_HID2], &device)?,
            fc3_w_t: load_f32_tensor(&st, "fc3.weight", &[INDOOR_ACTIONS, INDOOR_HID2], &device)?
                .t()?
                .contiguous()?,
            fc3_b: load_f32_tensor(&st, "fc3.bias", &[1, INDOOR_ACTIONS], &device)?,
            ood_protos_t,
            ood_cos_thresh,
            device,
        })
    }

    pub fn predict(&self, prompt: &str) -> Result<(usize, f32, [f32; INDOOR_ACTIONS])> {
        let f = hash_indoor_prompt_2048(prompt);
        let x = Tensor::from_slice(&f, (1, STUDENT_IN_DIM), &self.device)?;
        let h1 = x
            .matmul(&self.fc1_w_t)?
            .broadcast_add(&self.fc1_b)?
            .gelu()?;
        let h2 = h1
            .matmul(&self.fc2_w_t)?
            .broadcast_add(&self.fc2_b)?
            .gelu()?;
        let logits = h2.matmul(&self.fc3_w_t)?.broadcast_add(&self.fc3_b)?;
        let probs: Vec<f32> = candle_nn::ops::softmax_last_dim(&logits)?
            .squeeze(0)?
            .to_vec1()?;
        if probs.len() != INDOOR_ACTIONS || probs.iter().any(|p| !p.is_finite()) {
            bail!("GpuIndoorPolicy produced invalid probabilities");
        }
        let mut arr = [0.0f32; INDOOR_ACTIONS];
        arr.copy_from_slice(&probs);
        if let Some(protos_t) = &self.ood_protos_t {
            if self.ood_cos_thresh > 0.0 {
                let h2_n = h2
                    .sqr()?
                    .sum_keepdim(D::Minus1)?
                    .sqrt()?
                    .clamp(1e-12f64, f64::MAX)?;
                let h2_u = h2.broadcast_div(&h2_n)?;
                let sims: Vec<f32> = h2_u.matmul(protos_t)?.squeeze(0)?.to_vec1()?;
                let max_cos = sims.into_iter().fold(f32::NEG_INFINITY, f32::max);
                if !max_cos.is_finite() || max_cos < self.ood_cos_thresh {
                    return Ok((INDOOR_ABSTAIN, 1.0, arr));
                }
            }
        }
        let (best, conf) = arr
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, c)| (i, *c))
            .unwrap_or((INDOOR_ABSTAIN, 0.0));
        Ok((best, conf, arr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CpuBackend, GemmaDensePatchHeadPokeUi, RaonGemmaMetricHead};

    #[test]
    fn indoor_policy_hash_uses_map_identity_and_normalizes() {
        let a = hash_indoor_prompt_2048("map=ROUTE101 pos=1,2 prev=n vc=0 h3=nud t0_1=f");
        let b = hash_indoor_prompt_2048("map=MAUVILLECITYGYM pos=1,2 prev=n vc=0 h3=nud t0_1=f");
        assert_ne!(a, b);
        assert!((a.iter().map(|x| x * x).sum::<f32>().sqrt() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn indoor_policy_roundtrip_is_finite_deterministic_softmax() {
        use std::collections::HashMap;
        let dev = Device::Cpu;
        let mk = |n: usize, m: usize, seed: f32| -> Vec<f32> {
            (0..n * m)
                .map(|i| (((i as f32) * 0.013 + seed).sin()) * 0.05)
                .collect()
        };
        let mut tensors: HashMap<String, Tensor> = HashMap::new();
        tensors.insert(
            "fc1.weight".into(),
            Tensor::from_vec(
                mk(INDOOR_HID1, STUDENT_IN_DIM, 0.1),
                (INDOOR_HID1, STUDENT_IN_DIM),
                &dev,
            )
            .unwrap(),
        );
        tensors.insert(
            "fc1.bias".into(),
            Tensor::zeros((1, INDOOR_HID1), DType::F32, &dev).unwrap(),
        );
        tensors.insert(
            "fc2.weight".into(),
            Tensor::from_vec(
                mk(INDOOR_HID2, INDOOR_HID1, 0.7),
                (INDOOR_HID2, INDOOR_HID1),
                &dev,
            )
            .unwrap(),
        );
        tensors.insert(
            "fc2.bias".into(),
            Tensor::zeros((1, INDOOR_HID2), DType::F32, &dev).unwrap(),
        );
        tensors.insert(
            "fc3.weight".into(),
            Tensor::from_vec(
                mk(INDOOR_ACTIONS, INDOOR_HID2, 1.3),
                (INDOOR_ACTIONS, INDOOR_HID2),
                &dev,
            )
            .unwrap(),
        );
        tensors.insert(
            "fc3.bias".into(),
            Tensor::zeros((1, INDOOR_ACTIONS), DType::F32, &dev).unwrap(),
        );
        let tmp = std::env::temp_dir().join("pp_indoor_policy_test.safetensors");
        candle_core::safetensors::save(&tensors, &tmp).unwrap();
        let pol = GpuIndoorPolicy::load(&tmp).unwrap();
        let (a1, c1, p1) = pol
            .predict("map=x pos=1,2 comp=0 w=5 h=5 r=0 n=.....")
            .unwrap();
        let (a2, c2, p2) = pol
            .predict("map=x pos=1,2 comp=0 w=5 h=5 r=0 n=.....")
            .unwrap();
        assert_eq!(a1, a2);
        assert_eq!(c1, c2);
        assert_eq!(p1, p2);
        let s: f32 = p1.iter().sum();
        assert!((s - 1.0).abs() < 1e-4, "softmax sum {s}");
        assert!(a1 < INDOOR_ACTIONS);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn indoor_policy_ood_cosine_gate_abstains_below_threshold() {
        use std::collections::HashMap;
        let dev = Device::Cpu;
        let mut fc2_b = vec![0.0f32; INDOOR_HID2];
        fc2_b[0] = 5.0;
        let mut fc3_b = vec![0.0f32; INDOOR_ACTIONS];
        fc3_b[0] = 3.0;
        let mut proto_aligned = vec![0.0f32; INDOOR_HID2];
        proto_aligned[0] = 1.0;
        let mut proto_orth = vec![0.0f32; INDOOR_HID2];
        proto_orth[1] = 1.0;

        let build = |proto: Vec<f32>, path: &Path| {
            let mut t: HashMap<String, Tensor> = HashMap::new();
            t.insert(
                "fc1.weight".into(),
                Tensor::zeros((INDOOR_HID1, STUDENT_IN_DIM), DType::F32, &dev).unwrap(),
            );
            t.insert(
                "fc1.bias".into(),
                Tensor::zeros((1, INDOOR_HID1), DType::F32, &dev).unwrap(),
            );
            t.insert(
                "fc2.weight".into(),
                Tensor::zeros((INDOOR_HID2, INDOOR_HID1), DType::F32, &dev).unwrap(),
            );
            t.insert(
                "fc2.bias".into(),
                Tensor::from_vec(fc2_b.clone(), (1, INDOOR_HID2), &dev).unwrap(),
            );
            t.insert(
                "fc3.weight".into(),
                Tensor::zeros((INDOOR_ACTIONS, INDOOR_HID2), DType::F32, &dev).unwrap(),
            );
            t.insert(
                "fc3.bias".into(),
                Tensor::from_vec(fc3_b.clone(), (1, INDOOR_ACTIONS), &dev).unwrap(),
            );
            t.insert(
                "ood_protos".into(),
                Tensor::from_vec(proto, (1, INDOOR_HID2), &dev).unwrap(),
            );
            t.insert(
                "ood_cos_thresh".into(),
                Tensor::from_vec(vec![0.5f32], (1,), &dev).unwrap(),
            );
            candle_core::safetensors::save(&t, path).unwrap();
        };

        let tmp_ok = std::env::temp_dir().join("pp_indoor_policy_ood_ok.safetensors");
        build(proto_aligned, &tmp_ok);
        let pol_ok = GpuIndoorPolicy::load(&tmp_ok).unwrap();
        let (a_ok, c_ok, _) = pol_ok.predict("map=ID pos=1,2 prev=n vc=0 h3=nnn").unwrap();
        assert_eq!(a_ok, 0);
        assert!(c_ok > 0.5, "aligned ID expected high conf, got {c_ok}");
        let _ = std::fs::remove_file(&tmp_ok);

        let tmp_ood = std::env::temp_dir().join("pp_indoor_policy_ood_rej.safetensors");
        build(proto_orth, &tmp_ood);
        let pol_ood = GpuIndoorPolicy::load(&tmp_ood).unwrap();
        let (a_ood, c_ood, _) = pol_ood
            .predict("map=OOD pos=1,2 prev=n vc=0 h3=nnn")
            .unwrap();
        assert_eq!(a_ood, INDOOR_ABSTAIN);
        assert_eq!(c_ood, 1.0);
        let _ = std::fs::remove_file(&tmp_ood);
    }

    fn cos_sim(a: &[f32], b: &[f32]) -> f64 {
        let mut dot = 0.0f64;
        let mut na = 0.0f64;
        let mut nb = 0.0f64;
        for (&x, &y) in a.iter().zip(b) {
            dot += x as f64 * y as f64;
            na += (x as f64).powi(2);
            nb += (y as f64).powi(2);
        }
        dot / (na.sqrt() * nb.sqrt()).max(1e-12)
    }

    #[test]
    fn gpu_matches_cpu_parity_on_trained_models() {
        let (dev, label) = select_best_device();
        println!("ACTIVE GPU BACKEND: {label}");
        assert!(
            !matches!(dev, Device::Cpu),
            "expected real GPU (Vulkan/ROCm), got {label}"
        );

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dense_path = root.join("models/gemma_dense_poke_ui_head.safetensors");
        let metric_path = root.join("models/raon_gemma_metric_head.safetensors");
        if !dense_path.exists() || !metric_path.exists() {
            return;
        }
        let cpu_dense = GemmaDensePatchHeadPokeUi::load_safetensors(&dense_path).unwrap();
        let gpu_dense = GpuDensePatchHead::load_safetensors(&dense_path, &[], &dev).unwrap();
        let h_tap: Vec<f32> = (0..24 * DIM)
            .map(|i| ((i % 97) as f32 - 48.0) * 0.05)
            .collect();
        let cpu_out = cpu_dense.forward_masked(&h_tap, (4, 6), &[]).unwrap();
        let (gpu_out, _) = gpu_dense.forward_and_score(&h_tap, (4, 6)).unwrap();
        let c_dense = cos_sim(&cpu_out.pooled_768, &gpu_out.pooled_768);
        let c_patches = cos_sim(&cpu_out.patch_embeds, &gpu_out.patch_embeds);
        println!(
            "GPU vs CPU DensePatchHead pooled cos = {c_dense:.8}, 24-patch cos = {c_patches:.8}"
        );
        assert!(c_dense >= 0.99999, "dense gpu parity {c_dense}");
        assert!(c_patches >= 0.99999, "patch gpu parity {c_patches}");

        let cpu_metric = RaonGemmaMetricHead::load_safetensors(CpuBackend, &metric_path).unwrap();
        let gpu_metric = GpuMetricHead::load_safetensors(&metric_path, &dev).unwrap();
        let tap: Vec<f32> = (0..IN_DIM)
            .map(|i| ((i % 61) as f32 - 30.0) * 0.1)
            .collect();
        let cm = cpu_metric.embed(&tap).unwrap();
        let gm = gpu_metric.embed(&tap).unwrap();
        let c_metric = cos_sim(&cm, &gm);
        println!("GPU vs CPU MetricHead cos = {c_metric:.8}");
        assert!(c_metric >= 0.99999, "metric gpu parity {c_metric}");

        let student_path = root.join("models/raon_text_tap_student.safetensors");
        if student_path.exists() {
            let cpu_student =
                GpuTextTapStudent::load_safetensors(&student_path, &Device::Cpu).unwrap();
            let gpu_student = GpuTextTapStudent::load_safetensors(&student_path, &dev).unwrap();
            let prompt = "<obs> game=Pokemon Emerald [RULESET=GEN3] screen_key=battle_root vision_screen=battle_root variant=normal in_battle=1 </obs> [INTENT_BTN=BATTLE] Decision:";
            let cs = cpu_student.embed_prompt(prompt).unwrap();
            let gs = gpu_student.embed_prompt(prompt).unwrap();
            let c_student = cos_sim(&cs, &gs);
            println!("GPU vs CPU RaonTextTapStudent cos = {c_student:.8}");
            assert!(c_student >= 0.99999, "student gpu parity {c_student}");
        }

        let vis_stu_path = root.join("models/poke_vision_student.safetensors");
        if vis_stu_path.exists() {
            let cpu_vs =
                GpuPokeVisionStudent::load_safetensors(&vis_stu_path, &Device::Cpu).unwrap();
            let gpu_vs = GpuPokeVisionStudent::load_safetensors(&vis_stu_path, &dev).unwrap();
            let rgb = vec![120u8; 240 * 160 * 3];
            let cv = cpu_vs.extract_taps_rgb(&rgb, 240, 160).unwrap();
            let gv = gpu_vs.extract_taps_rgb(&rgb, 240, 160).unwrap();
            let c_vs = cos_sim(&cv, &gv);
            println!("GPU vs CPU PokeVisionStudent cos = {c_vs:.8}");
            assert!(c_vs >= 0.99999, "vision student gpu parity {c_vs}");
        }

        let bridge_path = root.join("models/raon_vision_bridge.safetensors");
        if bridge_path.exists() {
            let cpu_br = GpuRaonVisionBridge::load_safetensors(&bridge_path, &Device::Cpu).unwrap();
            let gpu_br = GpuRaonVisionBridge::load_safetensors(&bridge_path, &dev).unwrap();
            let t1536 = vec![0.1f32; IN_DIM];
            let v768 = vec![0.05f32; DIM];
            let cb = cpu_br.fuse(&t1536, &v768, &v768).unwrap();
            let gb = gpu_br.fuse(&t1536, &v768, &v768).unwrap();
            let c_br = cos_sim(&cb, &gb);
            println!("GPU vs CPU RaonVisionBridge cos = {c_br:.8}");
            assert!(c_br >= 0.99999, "vision bridge gpu parity {c_br}");
        }

        let jh_path = root.join("models/raon_jev_head.safetensors");
        if jh_path.exists() {
            let cpu_jh = GpuJevHead::load_safetensors(&jh_path, &Device::Cpu).unwrap();
            let gpu_jh = GpuJevHead::load_safetensors(&jh_path, &dev).unwrap();
            let hq = vec![0.1f32; IN_DIM];
            let ho1 = vec![0.2f32; IN_DIM];
            let ho2 = vec![-0.1f32; IN_DIM];
            let cp = cpu_jh.probabilities(&hq, &[&ho1, &ho2]).unwrap();
            let gp = gpu_jh.probabilities(&hq, &[&ho1, &ho2]).unwrap();
            assert!((cp[0] - gp[0]).abs() < 1e-5 && (gp.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        }

        let js_path = root.join("models/raon_jev_student.safetensors");
        if js_path.exists() {
            let cpu_js = GpuJevStudent::load_safetensors(&js_path, &Device::Cpu).unwrap();
            let gpu_js = GpuJevStudent::load_safetensors(&js_path, &dev).unwrap();
            let opts = vec!["YES".to_string(), "NO".to_string()];
            let cp = cpu_js.score_options("{\"ev\":\"yes_no\"}", &opts).unwrap();
            let gp = gpu_js.score_options("{\"ev\":\"yes_no\"}", &opts).unwrap();
            assert!((cp[0] - gp[0]).abs() < 1e-5 && (gp.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        }

        let tv_path = root.join("models/poke_tile_vision.safetensors");
        if tv_path.exists() {
            let cpu_tv = GpuTileVisionNet::load_safetensors(&tv_path, &Device::Cpu).unwrap();
            let gpu_tv = GpuTileVisionNet::load_safetensors(&tv_path, &dev).unwrap();
            let rgb: Vec<u8> = (0..240 * 160 * 3).map(|i| ((i * 37) % 256) as u8).collect();
            let cg = cpu_tv.predict_grid(&rgb, 240, 160).unwrap();
            let gg = gpu_tv.predict_grid(&rgb, 240, 160).unwrap();
            let c_tv = cos_sim(&cg.probs, &gg.probs);
            println!("GPU vs CPU TileVisionNet cos = {c_tv:.8}");
            assert!(c_tv >= 0.99999, "tile vision gpu parity {c_tv}");
            assert_eq!(cg.classes, gg.classes);
        }
    }

    #[test]
    fn tile_vision_net_roundtrip_and_grid_indexing() {
        use std::collections::HashMap;
        let dev = Device::Cpu;
        let mk = |n: usize, m: usize, s: f32| -> Vec<f32> {
            (0..n * m)
                .map(|i| ((i as f32 * 0.017 + s).sin()) * 0.04)
                .collect()
        };
        let mut t: HashMap<String, Tensor> = HashMap::new();
        t.insert(
            "fc0.weight".into(),
            Tensor::from_vec(
                mk(TILE_HID, TILE_IN_DIM, 0.1),
                (TILE_HID, TILE_IN_DIM),
                &dev,
            )
            .unwrap(),
        );
        t.insert(
            "fc0.bias".into(),
            Tensor::zeros((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "norm0.weight".into(),
            Tensor::ones((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "dw1.weight".into(),
            Tensor::from_vec(mk(9, TILE_HID, 0.2), (9, TILE_HID), &dev).unwrap(),
        );
        t.insert(
            "dw1.bias".into(),
            Tensor::zeros((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "pw1.weight".into(),
            Tensor::from_vec(mk(TILE_HID, TILE_HID, 0.3), (TILE_HID, TILE_HID), &dev).unwrap(),
        );
        t.insert(
            "pw1.bias".into(),
            Tensor::zeros((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "norm1.weight".into(),
            Tensor::ones((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "dw2.weight".into(),
            Tensor::from_vec(mk(9, TILE_HID, 0.4), (9, TILE_HID), &dev).unwrap(),
        );
        t.insert(
            "dw2.bias".into(),
            Tensor::zeros((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "pw2.weight".into(),
            Tensor::from_vec(mk(TILE_HID, TILE_HID, 0.5), (TILE_HID, TILE_HID), &dev).unwrap(),
        );
        t.insert(
            "pw2.bias".into(),
            Tensor::zeros((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "norm2.weight".into(),
            Tensor::ones((1, TILE_HID), DType::F32, &dev).unwrap(),
        );
        t.insert(
            "head.weight".into(),
            Tensor::from_vec(
                mk(TILE_CLASSES, TILE_HID, 0.6),
                (TILE_CLASSES, TILE_HID),
                &dev,
            )
            .unwrap(),
        );
        t.insert(
            "head.bias".into(),
            Tensor::zeros((1, TILE_CLASSES), DType::F32, &dev).unwrap(),
        );
        let tmp = std::env::temp_dir().join("pp_tile_vision_test.safetensors");
        candle_core::safetensors::save(&t, &tmp).unwrap();
        let net = GpuTileVisionNet::load_safetensors(&tmp, &dev).unwrap();
        let rgb = vec![96u8; 240 * 160 * 3];
        let g = net.predict_grid(&rgb, 240, 160).unwrap();
        assert_eq!(g.probs.len(), TILE_CELLS * TILE_CLASSES);
        assert!(g.lumas.iter().all(|&l| (l - 96.0 / 255.0).abs() < 1e-4));
        assert_eq!(TileVisionGrid::cell_idx(0, 0), Some(4 * 15 + 7));
        assert_eq!(TileVisionGrid::cell_idx(-8, 0), None);
        assert_eq!(TileVisionGrid::cell_idx(0, 5), None);
        assert!(g.char_at(0, 0).is_some());
        let _ = std::fs::remove_file(&tmp);
    }
}
