//! GPU-accelerated inference via `Qntology/candle-rocm-vulkan` (AMD Radeon RX 6600 Vulkan / ROCm).
//! Falls back cleanly to CPU if no GPU runtime is available (PRD G-08).

use crate::{DensePatchOutput, NormWatchdog, ScoreError, DIM, HD, HEADS, IN_DIM, MLP_HIDDEN, OUT_DIM};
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
    device
        .mem_info()
        .ok()
        .flatten()
        .map(|(free, total)| (free as f64 / (1024.0 * 1024.0), total as f64 / (1024.0 * 1024.0)))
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
    let t = st.tensor(name).with_context(|| format!("missing tensor {name}"))?;
    if t.dtype() != Dtype::F32 {
        bail!("tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)", t.dtype());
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
    tap_norm: Tensor,    // [1, 768]
    dw_w_t: Tensor,      // [9, 768]
    dw_b: Tensor,        // [1, 768]
    dw_idx_4x6: Vec<(Tensor, Tensor)>, // 9 pre-cached (idx[24], valid[24,1]) on GPU
    dw_scale_4x6: Tensor,              // [24, 1] pre-cached on GPU
    gate: Tensor,        // [1, 768] sigmoid(local_gate)
    v_w_t: Tensor,       // [768, 768]
    v_b: Tensor,         // [1, 768]
    k_w_t: Tensor,       // [768, 768]
    k_b: Tensor,         // [1, 768]
    q_probe: Tensor,     // [4, 192, 1]
    out_w_t: Tensor,     // [768, 768]
    out_b: Tensor,       // [1, 768]
    ctx_w_t: Tensor,     // [768, 768]
    fc1_w_t: Tensor,     // [768, 2304]
    fc1_b: Tensor,       // [1, 2304]
    fc2_w_t: Tensor,     // [2304, 768]
    fc2_b: Tensor,       // [1, 768]
    bank_t: Tensor,      // [768, N]
    pub watchdog: (f32, f32),
}

impl GpuDensePatchHead {
    pub fn load_safetensors(path: &Path, bank_vecs: &[Vec<f32>], device: &Device) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let st = SafeTensors::deserialize(&bytes)?;
        for (name, v) in st.tensors() {
            if v.dtype() != Dtype::F32 {
                bail!("tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)", v.dtype());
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
        let bank_t = Tensor::from_vec(flat_bank, (n_bank, DIM), device)?.t()?.contiguous()?;

        Ok(Self {
            device: device.clone(),
            tap_norm: load_f32_tensor(&st, "tap_norm.weight", &[1, DIM], device)?,
            dw_w_t,
            dw_b: load_f32_tensor(&st, "dw_conv.bias", &[1, DIM], device)?,
            dw_idx_4x6,
            dw_scale_4x6,
            gate,
            v_w_t: load_f32_tensor(&st, "map.v_proj.weight", &[DIM, DIM], device)?.t()?.contiguous()?,
            v_b: load_f32_tensor(&st, "map.v_proj.bias", &[1, DIM], device)?,
            k_w_t: load_f32_tensor(&st, "map.k_proj.weight", &[DIM, DIM], device)?.t()?.contiguous()?,
            k_b: load_f32_tensor(&st, "map.k_proj.bias", &[1, DIM], device)?,
            q_probe: load_f32_tensor(&st, "map.q_probe", &[HEADS, HD, 1], device)?,
            out_w_t: load_f32_tensor(&st, "map.out_proj.weight", &[DIM, DIM], device)?.t()?.contiguous()?,
            out_b: load_f32_tensor(&st, "map.out_proj.bias", &[1, DIM], device)?,
            ctx_w_t: load_f32_tensor(&st, "ctx_proj.weight", &[DIM, DIM], device)?.t()?.contiguous()?,
            fc1_w_t: load_f32_tensor(&st, "mlp.fc1.weight", &[MLP_HIDDEN, DIM], device)?.t()?.contiguous()?,
            fc1_b: load_f32_tensor(&st, "mlp.fc1.bias", &[1, MLP_HIDDEN], device)?,
            fc2_w_t: load_f32_tensor(&st, "mlp.fc2.weight", &[DIM, MLP_HIDDEN], device)?.t()?.contiguous()?,
            fc2_b: load_f32_tensor(&st, "mlp.fc2.bias", &[1, DIM], device)?,
            bank_t,
            watchdog: wd,
        })
    }

    pub fn forward_and_score(&self, h_tap: &[f32], grid: (usize, usize)) -> Result<(DensePatchOutput, Vec<f32>)> {
        let (gh, gw) = grid;
        let cells = gh * gw;
        if h_tap.len() != cells * DIM {
            bail!("h_tap len {} != {cells}*{DIM}", h_tap.len());
        }
        let x = Tensor::from_slice(h_tap, (cells, DIM), &self.device)?;
        self.forward_and_score_tensor(&x, grid)
    }

    /// Zero-copy GPU-resident forward & score on an already-resident `[cells, 768]` tensor.
    pub fn forward_and_score_tensor(&self, x: &Tensor, grid: (usize, usize)) -> Result<(DensePatchOutput, Vec<f32>)> {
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
            dw_acc.broadcast_mul(&self.dw_scale_4x6)?.broadcast_add(&self.dw_b)?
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
        let k_h = k.reshape((cells, HEADS, HD))?.transpose(0, 1)?.contiguous()?; // [4, M, 192]
        let v_h = v.reshape((cells, HEADS, HD))?.transpose(0, 1)?.contiguous()?; // [4, M, 192]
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
        let h_mlp = pin.matmul(&self.fc1_w_t)?.broadcast_add(&self.fc1_b)?.gelu()?;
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
                bail!("tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)", v.dtype());
            }
        }
        let fc1_b_t = st.tensor("fc1.bias")?;
        let hidden = fc1_b_t.shape()[0];
        let in_norm_w = if st.tensor("in_norm.weight").is_ok() {
            Some(load_f32_tensor(&st, "in_norm.weight", &[1, IN_DIM], device)?)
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
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[hidden, IN_DIM], device)?.t()?.contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, hidden], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[OUT_DIM, hidden], device)?.t()?.contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, OUT_DIM], device)?,
            watchdog,
        })
    }

    pub fn embed(&self, tap: &[f32]) -> Result<Vec<f32>, ScoreError> {
        if tap.len() != IN_DIM {
            return Err(ScoreError::Shape(format!("tap len {} != {IN_DIM}", tap.len())));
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
            let h = x.matmul(&self.fc1_w_t)?.broadcast_add(&self.fc1_b)?.gelu()?;
            let y = h.matmul(&self.fc2_w_t)?.broadcast_add(&self.fc2_b)?;
            y.squeeze(0)?.to_vec1()
        };
        let y = go().map_err(|e| ScoreError::Shape(e.to_string()))?;
        let n = self.watchdog.check(&y)?;
        Ok(y.into_iter().map(|v| (v as f64 / n.max(1e-12)) as f32).collect())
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
                bail!("tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)", v.dtype());
            }
        }
        Ok(Self {
            device: device.clone(),
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[STUDENT_HID_DIM, STUDENT_IN_DIM], device)?.t()?.contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, STUDENT_HID_DIM], device)?,
            ln1_w: load_f32_tensor(&st, "ln1.weight", &[1, STUDENT_HID_DIM], device)?,
            ln1_b: load_f32_tensor(&st, "ln1.bias", &[1, STUDENT_HID_DIM], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[IN_DIM, STUDENT_HID_DIM], device)?.t()?.contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, IN_DIM], device)?,
        })
    }

    pub fn embed_tensor(&self, feat_2048: &[f32]) -> Result<Tensor, ScoreError> {
        if feat_2048.len() != STUDENT_IN_DIM {
            return Err(ScoreError::Shape(format!("feat len {} != {STUDENT_IN_DIM}", feat_2048.len())));
        }
        if feat_2048.iter().any(|x| !x.is_finite()) {
            return Err(ScoreError::NonFinite);
        }
        let go = || -> candle_core::Result<Tensor> {
            let x = Tensor::from_slice(feat_2048, (1, STUDENT_IN_DIM), &self.device)?;
            let h = x.matmul(&self.fc1_w_t)?.broadcast_add(&self.fc1_b)?.gelu()?;
            let mean = h.mean_keepdim(D::Minus1)?;
            let diff = h.broadcast_sub(&mean)?;
            let var = diff.sqr()?.mean_keepdim(D::Minus1)?;
            let inv = (var + 1e-5f64)?.sqrt()?.recip()?;
            let hn = diff.broadcast_mul(&inv)?.broadcast_mul(&self.ln1_w)?.broadcast_add(&self.ln1_b)?;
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
                bail!("tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)", v.dtype());
            }
        }
        let in_dim = 184usize;
        Ok(Self {
            device: device.clone(),
            in_norm: load_f32_tensor(&st, "in_norm.weight", &[1, in_dim], device)?,
            skip_w_t: load_f32_tensor(&st, "skip.weight", &[DIM, in_dim], device)?.t()?.contiguous()?,
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[DIM, in_dim], device)?.t()?.contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, DIM], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[DIM, DIM], device)?.t()?.contiguous()?,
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
                    cell[dst_off..dst_off + 28 * 3].copy_from_slice(&raw[src_off..src_off + 28 * 3]);
                }
                let desc = pp_vision::PatchTapProjector::cell_descriptor(&cell, tr, tc);
                feats.extend_from_slice(&desc);
            }
        }
        let f_t = Tensor::from_vec(feats, (24, 184), &self.device)?;
        let ms_in = f_t.sqr()?.mean_keepdim(D::Minus1)?;
        let f_norm = f_t.broadcast_mul(&(ms_in + 1e-6f64)?.sqrt()?.recip()?)?.broadcast_mul(&self.in_norm)?;
        let skip = f_norm.matmul(&self.skip_w_t)?;
        let h = f_norm.matmul(&self.fc1_w_t)?.broadcast_add(&self.fc1_b)?.gelu()?;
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
                bail!("tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)", v.dtype());
            }
        }
        let vg = load_f32_tensor(&st, "vis_gate", &[1, IN_DIM], device)?;
        Ok(Self {
            device: device.clone(),
            vis_norm: load_f32_tensor(&st, "vis_norm.weight", &[1, IN_DIM], device)?,
            fc1_w_t: load_f32_tensor(&st, "fc1.weight", &[DIM, IN_DIM], device)?.t()?.contiguous()?,
            fc1_b: load_f32_tensor(&st, "fc1.bias", &[1, DIM], device)?,
            fc2_w_t: load_f32_tensor(&st, "fc2.weight", &[IN_DIM, DIM], device)?.t()?.contiguous()?,
            fc2_b: load_f32_tensor(&st, "fc2.bias", &[1, IN_DIM], device)?,
            gate: candle_nn::ops::sigmoid(&vg)?,
        })
    }

    /// Zero-copy GPU-resident fusion on a `[1, 1536]` text tap tensor.
    pub fn fuse_tensor(&self, t_t: &Tensor, vis_pooled_768: &[f32], vis_arena_768: &[f32]) -> Result<Tensor> {
        let mut vp = Vec::with_capacity(IN_DIM);
        vp.extend_from_slice(vis_pooled_768);
        vp.extend_from_slice(vis_arena_768);
        let v_t = Tensor::from_vec(vp, (1, IN_DIM), &self.device)?;
        let ms = v_t.sqr()?.mean_keepdim(D::Minus1)?;
        let vn = v_t.broadcast_mul(&(ms + 1e-6f64)?.sqrt()?.recip()?)?.broadcast_mul(&self.vis_norm)?;
        let h = vn.matmul(&self.fc1_w_t)?.broadcast_add(&self.fc1_b)?.gelu()?;
        let delta = h.matmul(&self.fc2_w_t)?.broadcast_add(&self.fc2_b)?.broadcast_mul(&self.gate)?;
        Ok((t_t + delta)?)
    }

    pub fn fuse(&self, text_tap_1536: &[f32], vis_pooled_768: &[f32], vis_arena_768: &[f32]) -> Result<Vec<f32>> {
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
            q_fc1_w_t: load_f32_tensor(&st, "q_fc1.weight", &[JEV_MLP_HID, IN_DIM], device)?.t()?.contiguous()?,
            q_fc1_b: load_f32_tensor(&st, "q_fc1.bias", &[1, JEV_MLP_HID], device)?,
            q_fc2_w_t: load_f32_tensor(&st, "q_fc2.weight", &[JEV_QK_DIM, JEV_MLP_HID], device)?.t()?.contiguous()?,
            q_fc2_b: load_f32_tensor(&st, "q_fc2.bias", &[1, JEV_QK_DIM], device)?,
            k_fc1_w_t: load_f32_tensor(&st, "k_fc1.weight", &[JEV_MLP_HID, IN_DIM], device)?.t()?.contiguous()?,
            k_fc1_b: load_f32_tensor(&st, "k_fc1.bias", &[1, JEV_MLP_HID], device)?,
            k_fc2_w_t: load_f32_tensor(&st, "k_fc2.weight", &[JEV_QK_DIM, JEV_MLP_HID], device)?.t()?.contiguous()?,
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
        let q_h = q_in.matmul(&self.q_fc1_w_t)?.broadcast_add(&self.q_fc1_b)?.gelu()?;
        let q_raw = q_h.matmul(&self.q_fc2_w_t)?.broadcast_add(&self.q_fc2_b)?;
        let q_n = q_raw.sqr()?.sum_keepdim(D::Minus1)?.sqrt()?.clamp(1e-12f64, f64::MAX)?;
        let q = q_raw.broadcast_div(&q_n)?; // [1, 256]

        let k_h = k_in.matmul(&self.k_fc1_w_t)?.broadcast_add(&self.k_fc1_b)?.gelu()?;
        let k_raw = k_h.matmul(&self.k_fc2_w_t)?.broadcast_add(&self.k_fc2_b)?;
        let k_n = k_raw.sqr()?.sum_keepdim(D::Minus1)?.sqrt()?.clamp(1e-12f64, f64::MAX)?;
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
            q_fc1_w_t: load_f32_tensor(&st, "q_fc1.weight", &[JEV_QK_DIM, 2048], device)?.t()?.contiguous()?,
            q_fc1_b: load_f32_tensor(&st, "q_fc1.bias", &[1, JEV_QK_DIM], device)?,
            q_fc2_w_t: load_f32_tensor(&st, "q_fc2.weight", &[JEV_QK_DIM, JEV_QK_DIM], device)?.t()?.contiguous()?,
            q_fc2_b: load_f32_tensor(&st, "q_fc2.bias", &[1, JEV_QK_DIM], device)?,
            k_fc1_w_t: load_f32_tensor(&st, "k_fc1.weight", &[JEV_QK_DIM, 2048], device)?.t()?.contiguous()?,
            k_fc1_b: load_f32_tensor(&st, "k_fc1.bias", &[1, JEV_QK_DIM], device)?,
            k_fc2_w_t: load_f32_tensor(&st, "k_fc2.weight", &[JEV_QK_DIM, JEV_QK_DIM], device)?.t()?.contiguous()?,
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
        let hq = xq.matmul(&self.q_fc1_w_t)?.broadcast_add(&self.q_fc1_b)?.gelu()?;
        let q_raw = hq.matmul(&self.q_fc2_w_t)?.broadcast_add(&self.q_fc2_b)?;
        let q_n = q_raw.sqr()?.sum_keepdim(D::Minus1)?.sqrt()?.clamp(1e-12f64, f64::MAX)?;
        let q = q_raw.broadcast_div(&q_n)?; // [1, 256]

        let mut flat = Vec::with_capacity(options.len() * 2048);
        for opt in options {
            let target = opt.split_once(':').map(|(_, t)| t).unwrap_or("");
            let is_prev = (!target.is_empty() && facts_str.contains(&format!("prev={target}"))) as u8;
            let is_cur = (!target.is_empty() && facts_str.contains(&format!("map={target}"))) as u8;
            let o_clean = opt.replace([':', '_'], " ");
            let fk = hash_obs_prompt_2048(&format!("opt={opt} {o_clean} is_prev={is_prev} is_cur={is_cur}"));
            flat.extend_from_slice(&fk);
        }
        let xk = Tensor::from_vec(flat, (options.len(), 2048), &self.device)?;
        let hk = xk.matmul(&self.k_fc1_w_t)?.broadcast_add(&self.k_fc1_b)?.gelu()?;
        let k_raw = hk.matmul(&self.k_fc2_w_t)?.broadcast_add(&self.k_fc2_b)?;
        let k_n = k_raw.sqr()?.sum_keepdim(D::Minus1)?.sqrt()?.clamp(1e-12f64, f64::MAX)?;
        let k = k_raw.broadcast_div(&k_n)?; // [K, 256]

        let logits = (k.matmul(&q.t()?)?.squeeze(1)? * self.scale)?;
        let probs: Vec<f32> = candle_nn::ops::softmax_last_dim(&logits)?.to_vec1()?;
        if probs.iter().any(|x| !x.is_finite()) {
            bail!("GpuJevStudent produced non-finite probabilities");
        }
        Ok(probs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CpuBackend, GemmaDensePatchHeadPokeUi, RaonGemmaMetricHead};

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
        assert!(!matches!(dev, Device::Cpu), "expected real GPU (Vulkan/ROCm), got {label}");

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dense_path = root.join("models/gemma_dense_poke_ui_head.safetensors");
        let metric_path = root.join("models/raon_gemma_metric_head.safetensors");
        if !dense_path.exists() || !metric_path.exists() {
            return;
        }
        let cpu_dense = GemmaDensePatchHeadPokeUi::load_safetensors(&dense_path).unwrap();
        let gpu_dense = GpuDensePatchHead::load_safetensors(&dense_path, &[], &dev).unwrap();
        let h_tap: Vec<f32> = (0..24 * DIM).map(|i| ((i % 97) as f32 - 48.0) * 0.05).collect();
        let cpu_out = cpu_dense.forward_masked(&h_tap, (4, 6), &[]).unwrap();
        let (gpu_out, _) = gpu_dense.forward_and_score(&h_tap, (4, 6)).unwrap();
        let c_dense = cos_sim(&cpu_out.pooled_768, &gpu_out.pooled_768);
        let c_patches = cos_sim(&cpu_out.patch_embeds, &gpu_out.patch_embeds);
        println!("GPU vs CPU DensePatchHead pooled cos = {c_dense:.8}, 24-patch cos = {c_patches:.8}");
        assert!(c_dense >= 0.99999, "dense gpu parity {c_dense}");
        assert!(c_patches >= 0.99999, "patch gpu parity {c_patches}");

        let cpu_metric = RaonGemmaMetricHead::load_safetensors(CpuBackend, &metric_path).unwrap();
        let gpu_metric = GpuMetricHead::load_safetensors(&metric_path, &dev).unwrap();
        let tap: Vec<f32> = (0..IN_DIM).map(|i| ((i % 61) as f32 - 30.0) * 0.1).collect();
        let cm = cpu_metric.embed(&tap).unwrap();
        let gm = gpu_metric.embed(&tap).unwrap();
        let c_metric = cos_sim(&cm, &gm);
        println!("GPU vs CPU MetricHead cos = {c_metric:.8}");
        assert!(c_metric >= 0.99999, "metric gpu parity {c_metric}");

        let student_path = root.join("models/raon_text_tap_student.safetensors");
        if student_path.exists() {
            let cpu_student = GpuTextTapStudent::load_safetensors(&student_path, &Device::Cpu).unwrap();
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
            let cpu_vs = GpuPokeVisionStudent::load_safetensors(&vis_stu_path, &Device::Cpu).unwrap();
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
    }
}
