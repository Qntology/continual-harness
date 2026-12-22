//! GemmaDensePatchHead-PokeUI inference (5,913,600 F32 params at 768d, mlp_hidden 2304).
//! Mirrors `premium-discount-distill/src/heads.rs` and `tools/distill/distill_poke_ui_head.py`.

use anyhow::{bail, Context, Result};
use std::path::Path;

pub const DIM: usize = 768;
pub const HEADS: usize = 4;
pub const HD: usize = DIM / HEADS;
pub const MLP_HIDDEN: usize = 2304;
pub const PARAM_COUNT: usize = 5_913_600;

/// Parameter count of the exported (merged) tensors, excluding `watchdog_bounds`.
pub fn expected_params() -> usize {
    DIM // tap_norm
        + 9 * DIM + DIM // dw conv
        + DIM // local_gate
        + 2 * (DIM * DIM + DIM) // v, k
        + HEADS * HD // q_probe
        + DIM * DIM + DIM // out_proj
        + DIM * DIM // ctx_proj
        + MLP_HIDDEN * DIM + MLP_HIDDEN + DIM * MLP_HIDDEN + DIM // mlp
}

#[derive(Debug, Clone)]
pub struct DensePatchOutput {
    pub patch_embeds: Vec<f32>,
    pub pooled_768: Vec<f32>,
    pub probe_weights: Vec<f32>,
    pub watchdog_triggered: bool,
}

pub struct GemmaDensePatchHeadPokeUi {
    tap_norm: Vec<f32>,
    dw_w: Vec<f32>,
    dw_b: Vec<f32>,
    local_gate: Vec<f32>,
    v_w: Vec<f32>,
    v_b: Vec<f32>,
    k_w: Vec<f32>,
    k_b: Vec<f32>,
    q_probe: Vec<f32>,
    out_w: Vec<f32>,
    out_b: Vec<f32>,
    ctx_w: Vec<f32>,
    fc1_w: Vec<f32>,
    fc1_b: Vec<f32>,
    fc2_w: Vec<f32>,
    fc2_b: Vec<f32>,
    pub watchdog: (f32, f32),
    pub param_count: usize,
}

fn lin(w: &[f32], b: Option<&[f32]>, x: &[f32], out: usize, inp: usize) -> Vec<f32> {
    (0..out)
        .map(|o| {
            let row = &w[o * inp..(o + 1) * inp];
            let mut acc = b.map_or(0.0f64, |b| b[o] as f64);
            for (a, c) in row.iter().zip(x) {
                acc += *a as f64 * *c as f64;
            }
            acc as f32
        })
        .collect()
}

fn gelu_tanh(x: f32) -> f32 {
    let x = x as f64;
    (0.5 * x * (1.0 + (0.797_884_560_802_865_4 * (x + 0.044715 * x * x * x)).tanh())) as f32
}

fn unit(v: &[f32]) -> Vec<f32> {
    let n = v.iter().map(|&x| (x as f64).powi(2)).sum::<f64>().sqrt();
    if n > 1e-12 {
        v.iter().map(|&x| (x as f64 / n) as f32).collect()
    } else {
        v.to_vec()
    }
}

fn norm(v: &[f32]) -> f64 {
    v.iter().map(|&x| (x as f64).powi(2)).sum::<f64>().sqrt()
}

impl GemmaDensePatchHeadPokeUi {
    pub fn load_safetensors(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        Self::from_bytes(&bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let st = safetensors::SafeTensors::deserialize(bytes)?;
        let mut total = 0usize;
        for (name, v) in st.tensors() {
            if v.dtype() != safetensors::Dtype::F32 {
                bail!(
                    "tensor '{name}' dtype {:?} is not F32 (FP16 forbidden)",
                    v.dtype()
                );
            }
            if name != "watchdog_bounds" {
                total += v.shape().iter().product::<usize>();
            }
        }
        let get = |n: &str, len: usize| -> Result<Vec<f32>> {
            let t = st
                .tensor(n)
                .with_context(|| format!("missing tensor {n}"))?;
            let v: Vec<f32> = t
                .data()
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            if v.len() != len {
                bail!("tensor {n} has {} elems, expected {len}", v.len());
            }
            Ok(v)
        };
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
        Ok(GemmaDensePatchHeadPokeUi {
            tap_norm: get("tap_norm.weight", DIM)?,
            dw_w: get("dw_conv.weight", 9 * DIM)?,
            dw_b: get("dw_conv.bias", DIM)?,
            local_gate: get("local_gate", DIM)?,
            v_w: get("map.v_proj.weight", DIM * DIM)?,
            v_b: get("map.v_proj.bias", DIM)?,
            k_w: get("map.k_proj.weight", DIM * DIM)?,
            k_b: get("map.k_proj.bias", DIM)?,
            q_probe: get("map.q_probe", HEADS * HD)?,
            out_w: get("map.out_proj.weight", DIM * DIM)?,
            out_b: get("map.out_proj.bias", DIM)?,
            ctx_w: get("ctx_proj.weight", DIM * DIM)?,
            fc1_w: get("mlp.fc1.weight", MLP_HIDDEN * DIM)?,
            fc1_b: get("mlp.fc1.bias", MLP_HIDDEN)?,
            fc2_w: get("mlp.fc2.weight", DIM * MLP_HIDDEN)?,
            fc2_b: get("mlp.fc2.bias", DIM)?,
            watchdog: wd,
            param_count: total,
        })
    }

    fn rms_norm(&self, x: &[f32]) -> Vec<f32> {
        let ms = x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len() as f64;
        let inv = 1.0 / (ms as f32 + 1e-6).sqrt();
        x.iter()
            .zip(&self.tap_norm)
            .map(|(v, w)| v * inv * w)
            .collect()
    }

    /// `h_tap`: `[gh*gw, 768]` row-major. `open_cells` empty = all cells.
    pub fn forward_masked(
        &self,
        h_tap: &[f32],
        grid: (usize, usize),
        open_cells: &[usize],
    ) -> Result<DensePatchOutput> {
        let (gh, gw) = grid;
        let cells = gh * gw;
        if h_tap.len() != cells * DIM {
            bail!("h_tap len {} != {cells}*{DIM}", h_tap.len());
        }
        let mut h_norm = vec![0f32; cells * DIM];
        for c in 0..cells {
            h_norm[c * DIM..(c + 1) * DIM]
                .copy_from_slice(&self.rms_norm(&h_tap[c * DIM..(c + 1) * DIM]));
        }
        let mut mask = vec![0u8; cells];
        if open_cells.is_empty() {
            mask.fill(1);
        } else {
            for &c in open_cells {
                if c >= cells {
                    bail!("open cell {c} out of range");
                }
                mask[c] = 1;
            }
        }
        // masked partial depthwise 3x3
        let mut dw = vec![0f32; cells * DIM];
        for r in 0..gh {
            for c in 0..gw {
                let p = r * gw + c;
                if mask[p] == 0 {
                    continue;
                }
                let mut n_p = 0usize;
                for dr in -1isize..=1 {
                    for dc in -1isize..=1 {
                        let (nr, nc) = (r as isize + dr, c as isize + dc);
                        if nr >= 0
                            && nr < gh as isize
                            && nc >= 0
                            && nc < gw as isize
                            && mask[nr as usize * gw + nc as usize] != 0
                        {
                            n_p += 1;
                        }
                    }
                }
                let scale = 9.0f32 / n_p.max(1) as f32;
                let dst = &mut dw[p * DIM..(p + 1) * DIM];
                for dr in -1isize..=1 {
                    for dc in -1isize..=1 {
                        let (nr, nc) = (r as isize + dr, c as isize + dc);
                        if nr >= 0 && nr < gh as isize && nc >= 0 && nc < gw as isize {
                            let q = nr as usize * gw + nc as usize;
                            if mask[q] != 0 {
                                let k = ((dr + 1) * 3 + (dc + 1)) as usize;
                                for ch in 0..DIM {
                                    dst[ch] += self.dw_w[k * DIM + ch] * h_norm[q * DIM + ch];
                                }
                            }
                        }
                    }
                }
                for ch in 0..DIM {
                    dst[ch] = dst[ch] * scale + self.dw_b[ch];
                }
            }
        }
        let gate: Vec<f32> = self
            .local_gate
            .iter()
            .map(|&g| (1.0 / (1.0 + (-(g as f64)).exp())) as f32)
            .collect();
        let open: Vec<usize> = if open_cells.is_empty() {
            (0..cells).collect()
        } else {
            open_cells.to_vec()
        };
        let m = open.len();
        let x_open: Vec<Vec<f32>> = open
            .iter()
            .map(|&p| {
                (0..DIM)
                    .map(|ch| h_norm[p * DIM + ch] + dw[p * DIM + ch] * gate[ch])
                    .collect()
            })
            .collect();
        let v: Vec<Vec<f32>> = x_open
            .iter()
            .map(|x| lin(&self.v_w, Some(&self.v_b), x, DIM, DIM))
            .collect();
        let k: Vec<Vec<f32>> = x_open
            .iter()
            .map(|x| lin(&self.k_w, Some(&self.k_b), x, DIM, DIM))
            .collect();
        // MAP attention per head
        let mut u_pool = vec![0f32; DIM];
        let mut probe = vec![0f32; m];
        for h in 0..HEADS {
            let q = &self.q_probe[h * HD..(h + 1) * HD];
            let mut sc: Vec<f64> = (0..m)
                .map(|i| {
                    q.iter()
                        .zip(&k[i][h * HD..(h + 1) * HD])
                        .map(|(a, b)| *a as f64 * *b as f64)
                        .sum::<f64>()
                        / (HD as f64).sqrt()
                })
                .collect();
            let mx = sc.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let mut z = 0.0;
            for s in sc.iter_mut() {
                *s = (*s - mx).exp();
                z += *s;
            }
            for i in 0..m {
                let a = sc[i] / z;
                probe[i] += (a / HEADS as f64) as f32;
                for d in 0..HD {
                    u_pool[h * HD + d] += (a * v[i][h * HD + d] as f64) as f32;
                }
            }
        }
        let g_raw = lin(&self.out_w, Some(&self.out_b), &u_pool, DIM, DIM);
        let ctx = lin(&self.ctx_w, None, &g_raw, DIM, DIM);
        let mut wd = norm(&g_raw) < self.watchdog.0 as f64
            || norm(&g_raw) > self.watchdog.1 as f64
            || g_raw.iter().any(|x| !x.is_finite());
        let mut patch_embeds = Vec::with_capacity(m * DIM);
        for i in 0..m {
            let vp = lin(&self.out_w, Some(&self.out_b), &v[i], DIM, DIM);
            let pin: Vec<f32> = vp.iter().zip(&ctx).map(|(a, b)| a + b).collect();
            let h: Vec<f32> = lin(&self.fc1_w, Some(&self.fc1_b), &pin, MLP_HIDDEN, DIM)
                .into_iter()
                .map(gelu_tanh)
                .collect();
            let m2 = lin(&self.fc2_w, Some(&self.fc2_b), &h, DIM, MLP_HIDDEN);
            let raw: Vec<f32> = pin.iter().zip(&m2).map(|(a, b)| a + b).collect();
            let n = norm(&raw);
            if !n.is_finite() || n < self.watchdog.0 as f64 || n > self.watchdog.1 as f64 {
                wd = true;
            }
            patch_embeds.extend(unit(&raw));
        }
        Ok(DensePatchOutput {
            patch_embeds,
            pooled_768: unit(&g_raw),
            probe_weights: probe,
            watchdog_triggered: wd,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_bytes() -> Vec<u8> {
        let mut s = 12345u64;
        let mut rnd = move |scale: f32| {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (((s >> 33) as f32) / (1u64 << 31) as f32 - 0.5) * scale
        };
        let specs: Vec<(&str, Vec<usize>, f32, f32)> = vec![
            ("tap_norm.weight", vec![DIM], 0.0, 1.0),
            ("dw_conv.weight", vec![9, DIM], 0.1, 0.0),
            ("dw_conv.bias", vec![DIM], 0.01, 0.0),
            ("local_gate", vec![DIM], 0.1, 0.0),
            ("map.v_proj.weight", vec![DIM, DIM], 0.05, 0.0),
            ("map.v_proj.bias", vec![DIM], 0.01, 0.0),
            ("map.k_proj.weight", vec![DIM, DIM], 0.05, 0.0),
            ("map.k_proj.bias", vec![DIM], 0.01, 0.0),
            ("map.q_probe", vec![HEADS, HD], 0.2, 0.0),
            ("map.out_proj.weight", vec![DIM, DIM], 0.05, 0.0),
            ("map.out_proj.bias", vec![DIM], 0.01, 0.0),
            ("ctx_proj.weight", vec![DIM, DIM], 0.02, 0.0),
            ("mlp.fc1.weight", vec![MLP_HIDDEN, DIM], 0.05, 0.0),
            ("mlp.fc1.bias", vec![MLP_HIDDEN], 0.01, 0.0),
            ("mlp.fc2.weight", vec![DIM, MLP_HIDDEN], 0.05, 0.0),
            ("mlp.fc2.bias", vec![DIM], 0.01, 0.0),
        ];
        let mut header = String::from("{");
        let mut data: Vec<u8> = vec![];
        for (i, (name, shape, scale, base)) in specs.iter().enumerate() {
            let n: usize = shape.iter().product();
            let start = data.len();
            for _ in 0..n {
                data.extend((base + rnd(*scale)).to_le_bytes());
            }
            if i > 0 {
                header.push(',');
            }
            header.push_str(&format!("\"{name}\":{{\"dtype\":\"F32\",\"shape\":{shape:?},\"data_offsets\":[{start},{}]}}", data.len()));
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
    fn param_count_is_5_91m() {
        assert_eq!(expected_params(), 5_913_600);
        assert_eq!(PARAM_COUNT, 5_913_600);
    }

    #[test]
    fn forward_full_and_sparse_are_finite_unit() {
        let h = GemmaDensePatchHeadPokeUi::from_bytes(&synth_bytes()).unwrap();
        assert_eq!(h.param_count, 5_913_600);
        let (gh, gw) = (3usize, 4usize);
        let tap: Vec<f32> = (0..gh * gw * DIM)
            .map(|i| ((i as f32) * 0.013).sin())
            .collect();
        let full = h.forward_masked(&tap, (gh, gw), &[]).unwrap();
        assert_eq!(full.pooled_768.len(), DIM);
        assert_eq!(full.patch_embeds.len(), gh * gw * DIM);
        assert!(full.patch_embeds.iter().all(|x| x.is_finite()));
        let n: f64 = full.pooled_768.iter().map(|&x| (x as f64).powi(2)).sum();
        assert!((n - 1.0).abs() < 1e-4);
        let ps: f32 = full.probe_weights.iter().sum();
        assert!((ps - 1.0).abs() < 1e-4, "{ps}");
        let sp = h.forward_masked(&tap, (gh, gw), &[0, 5, 11]).unwrap();
        assert_eq!(sp.patch_embeds.len(), 3 * DIM);
        assert_eq!(sp.probe_weights.len(), 3);
        let ps: f32 = sp.probe_weights.iter().sum();
        assert!((ps - 1.0).abs() < 1e-4);
        assert!(h.forward_masked(&tap, (gh, gw), &[99]).is_err());
    }

    #[test]
    fn f16_and_missing_tensors_rejected() {
        let hdr = "{\"tap_norm.weight\":{\"dtype\":\"F16\",\"shape\":[1],\"data_offsets\":[0,2]}}";
        let mut b = (hdr.len() as u64).to_le_bytes().to_vec();
        b.extend(hdr.bytes());
        b.extend([0u8, 0u8]);
        assert!(GemmaDensePatchHeadPokeUi::from_bytes(&b).is_err());
    }
}
