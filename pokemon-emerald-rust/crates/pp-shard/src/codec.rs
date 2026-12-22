use crate::mrl::{unit_64, FULL_DIM};
use anyhow::{bail, Context, Result};
use half::{bf16, f16};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

pub const SHARD_VERSION: u32 = 2;
pub const SECTION_ALIGN: usize = 32;
pub const GDR1_CROP_BYTES: usize = 16 + 1 + 3 + FULL_DIM * 2 + 4 + 16 + 4; // 1580

pub fn q8_bytes(dim: usize) -> usize {
    dim / 32 * 34
}

fn pad32(n: usize) -> usize {
    (SECTION_ALIGN - n % SECTION_ALIGN) % SECTION_ALIGN
}

fn push_aligned(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(data);
    out.extend(std::iter::repeat(0u8).take(pad32(data.len())));
}

fn take_aligned<'a>(buf: &'a [u8], off: &mut usize, len: usize) -> Result<&'a [u8]> {
    let end = *off + len;
    if end > buf.len() {
        bail!("truncated shard: need {end} bytes, have {}", buf.len());
    }
    let s = &buf[*off..end];
    *off = end + pad32(len);
    Ok(s)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("shard.tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// `r = sqrt(mean(h^2) + 1e-12)` in F64, `u = h / r`, Q8_0 blocks of 32 (`f16 scale + 32 x i8`).
pub fn encode_unit_rms_q8_0(h: &[f32]) -> Result<(f32, Vec<u8>)> {
    let dim = h.len();
    if dim == 0 || dim % 32 != 0 {
        bail!("tap dim {dim} must be a positive multiple of 32");
    }
    let sum_sq: f64 = h.iter().map(|&v| (v as f64) * (v as f64)).sum();
    let r = ((sum_sq / dim as f64) + 1e-12).sqrt();
    let raw_rms = r as f32;
    let inv_r = 1.0 / (raw_rms as f64).max(1e-12);
    let mut q8 = vec![0u8; q8_bytes(dim)];
    for b in 0..dim / 32 {
        let mut u = [0f32; 32];
        let mut amax = 0f32;
        for j in 0..32 {
            let x = ((h[b * 32 + j] as f64) * inv_r) as f32;
            u[j] = x;
            amax = amax.max(x.abs());
        }
        let d = if amax > 0.0 { amax / 127.0 } else { 0.0 };
        let d16 = f16::from_f32(d);
        let d_eff = d16.to_f32();
        let blk = &mut q8[b * 34..(b + 1) * 34];
        blk[0..2].copy_from_slice(&d16.to_bits().to_le_bytes());
        let inv_d = if d_eff > 0.0 { 1.0 / d_eff } else { 0.0 };
        for j in 0..32 {
            blk[2 + j] = ((u[j] * inv_d).round().clamp(-127.0, 127.0) as i8) as u8;
        }
    }
    Ok((raw_rms, q8))
}

pub fn decode_unit_rms_q8_0(raw_rms: f32, q8: &[u8], dim: usize) -> Vec<f32> {
    let mut out = vec![0f32; dim];
    for b in 0..dim / 32 {
        let blk = &q8[b * 34..(b + 1) * 34];
        let d = f16::from_bits(u16::from_le_bytes([blk[0], blk[1]])).to_f32();
        let scale = raw_rms * d;
        for j in 0..32 {
            out[b * 32 + j] = (blk[2 + j] as i8 as f32) * scale;
        }
    }
    out
}

// ----------------------------------------------------------------------------- GDT1
#[derive(Debug, Clone, PartialEq)]
pub struct Gdt1Entry {
    pub role_id: u8,
    pub mode_group: u8,
    pub bank_cohesion_f32: f32,
    pub key_hash: u64,
    pub vec_f32: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gdt1Bank {
    pub dim: u16,
    pub entries: Vec<Gdt1Entry>,
}

pub fn gdt1_entry_bytes(dim: usize) -> usize {
    16 + dim * 4
}

pub fn gdt1_to_bytes(bank: &Gdt1Bank) -> Result<Vec<u8>> {
    let dim = bank.dim as usize;
    let mut out = Vec::new();
    let mut hdr = [0u8; 32];
    hdr[0..4].copy_from_slice(b"GDT1");
    hdr[4..8].copy_from_slice(&SHARD_VERSION.to_le_bytes());
    hdr[8..12].copy_from_slice(&(bank.entries.len() as u32).to_le_bytes());
    hdr[12..14].copy_from_slice(&bank.dim.to_le_bytes());
    out.extend_from_slice(&hdr);
    let mut body = Vec::with_capacity(bank.entries.len() * gdt1_entry_bytes(dim));
    for e in &bank.entries {
        if e.vec_f32.len() != dim {
            bail!("GDT1 entry vec len {} != dim {dim}", e.vec_f32.len());
        }
        if e.mode_group > 7 {
            bail!("mode_group {} out of 0..=7", e.mode_group);
        }
        body.push(e.role_id);
        body.push(e.mode_group);
        body.extend_from_slice(&[0u8; 2]);
        body.extend_from_slice(&e.bank_cohesion_f32.to_le_bytes());
        body.extend_from_slice(&e.key_hash.to_le_bytes());
        for v in unit_64(&e.vec_f32) {
            body.extend_from_slice(&v.to_le_bytes());
        }
    }
    push_aligned(&mut out, &body);
    Ok(out)
}

pub fn gdt1_from_bytes(buf: &[u8]) -> Result<Gdt1Bank> {
    if buf.len() < 32 || &buf[0..4] != b"GDT1" {
        bail!("invalid GDT1 magic");
    }
    let ver = u32::from_le_bytes(buf[4..8].try_into()?);
    if ver != SHARD_VERSION {
        bail!("unsupported GDT1 version {ver}");
    }
    let count = u32::from_le_bytes(buf[8..12].try_into()?) as usize;
    let dim = u16::from_le_bytes(buf[12..14].try_into()?);
    let per = gdt1_entry_bytes(dim as usize);
    let mut off = 32usize;
    let body = take_aligned(buf, &mut off, count * per)?;
    let mut entries = Vec::with_capacity(count);
    for c in body.chunks_exact(per) {
        entries.push(Gdt1Entry {
            role_id: c[0],
            mode_group: c[1],
            bank_cohesion_f32: f32::from_le_bytes(c[4..8].try_into()?),
            key_hash: u64::from_le_bytes(c[8..16].try_into()?),
            vec_f32: c[16..]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect(),
        });
    }
    Ok(Gdt1Bank { dim, entries })
}

pub fn write_gdt1(path: &Path, bank: &Gdt1Bank) -> Result<()> {
    atomic_write(path, &gdt1_to_bytes(bank)?)
}
pub fn read_gdt1(path: &Path) -> Result<Gdt1Bank> {
    gdt1_from_bytes(&fs::read(path).with_context(|| format!("read {}", path.display()))?)
}
/// Zero-copy style read via memory map.
pub fn mmap_read_gdt1(path: &Path) -> Result<Gdt1Bank> {
    let f = File::open(path)?;
    let m = unsafe { memmap2::Mmap::map(&f)? };
    gdt1_from_bytes(&m)
}

// ----------------------------------------------------------------------------- GDG2
#[derive(Debug, Clone, PartialEq)]
pub struct Gdg2Record {
    pub doc_id_hash: u64,
    pub vision_plan_hash: u64,
    pub domain_tag: u8,
    pub tap_dtype: u8,
    /// 768 or 1536 (stored at header bytes 42..44; 0 means 768 for legacy files).
    pub tap_dim: u16,
    pub orig_w: u32,
    pub orig_h: u32,
    pub grid_h: u16,
    pub grid_w: u16,
    pub raw_rms_f32: Vec<f32>,
    pub u_tap_q8_0: Vec<u8>,
    pub legibility_verdict: Vec<u8>,
    pub y_global_768_bf16: Vec<u16>,
}

impl Gdg2Record {
    pub fn patches(&self) -> usize {
        self.grid_h as usize * self.grid_w as usize
    }
    pub fn effective_dim(&self) -> usize {
        if self.tap_dim == 0 {
            768
        } else {
            self.tap_dim as usize
        }
    }
    pub fn bytes_per_patch(&self) -> usize {
        4 + q8_bytes(self.effective_dim())
    }
    pub fn validate(&self) -> Result<usize> {
        let n = self.patches();
        let dim = self.effective_dim();
        if dim % 32 != 0 {
            bail!("tap_dim {dim} not multiple of 32");
        }
        if self.raw_rms_f32.len() != n {
            bail!("raw_rms_f32 len {} != {n}", self.raw_rms_f32.len());
        }
        if self.u_tap_q8_0.len() != n * q8_bytes(dim) {
            bail!(
                "u_tap_q8_0 len {} != {}",
                self.u_tap_q8_0.len(),
                n * q8_bytes(dim)
            );
        }
        if self.legibility_verdict.len() != n {
            bail!("legibility_verdict len mismatch");
        }
        if self.y_global_768_bf16.len() != FULL_DIM {
            bail!(
                "y_global_768_bf16 len {} != {FULL_DIM}",
                self.y_global_768_bf16.len()
            );
        }
        Ok(n)
    }
    pub fn y_global_f32(&self) -> Vec<f32> {
        self.y_global_768_bf16
            .iter()
            .map(|&b| bf16::from_bits(b).to_f32())
            .collect()
    }
}

pub fn y_to_bf16(y: &[f32]) -> Vec<u16> {
    unit_64(y)
        .into_iter()
        .map(|v| bf16::from_f32(v).to_bits())
        .collect()
}

pub fn gdg2_to_bytes(rec: &Gdg2Record) -> Result<Vec<u8>> {
    let n = rec.validate()?;
    let mut hdr = Vec::with_capacity(64);
    hdr.extend_from_slice(b"GDG2");
    hdr.extend_from_slice(&SHARD_VERSION.to_le_bytes());
    hdr.extend_from_slice(&rec.doc_id_hash.to_le_bytes());
    hdr.extend_from_slice(&rec.vision_plan_hash.to_le_bytes());
    hdr.push(rec.domain_tag);
    hdr.push(rec.tap_dtype);
    hdr.extend_from_slice(&rec.grid_h.to_le_bytes());
    hdr.extend_from_slice(&rec.grid_w.to_le_bytes());
    hdr.extend_from_slice(&rec.orig_w.to_le_bytes());
    hdr.extend_from_slice(&rec.orig_h.to_le_bytes());
    hdr.extend_from_slice(&(n as u32).to_le_bytes());
    hdr.extend_from_slice(&rec.tap_dim.to_le_bytes());
    hdr.resize(64, 0);
    let mut out = hdr;
    let mut rms = Vec::with_capacity(n * 4);
    for v in &rec.raw_rms_f32 {
        rms.extend_from_slice(&v.to_le_bytes());
    }
    push_aligned(&mut out, &rms);
    push_aligned(&mut out, &rec.u_tap_q8_0);
    push_aligned(&mut out, &rec.legibility_verdict);
    let mut y = Vec::with_capacity(FULL_DIM * 2);
    for b in &rec.y_global_768_bf16 {
        y.extend_from_slice(&b.to_le_bytes());
    }
    push_aligned(&mut out, &y);
    Ok(out)
}

pub fn gdg2_from_bytes(buf: &[u8]) -> Result<Gdg2Record> {
    if buf.len() < 64 || &buf[0..4] != b"GDG2" {
        bail!("invalid GDG2 magic");
    }
    let ver = u32::from_le_bytes(buf[4..8].try_into()?);
    if ver != SHARD_VERSION {
        bail!("unsupported GDG2 version {ver}");
    }
    let doc_id_hash = u64::from_le_bytes(buf[8..16].try_into()?);
    let vision_plan_hash = u64::from_le_bytes(buf[16..24].try_into()?);
    let domain_tag = buf[24];
    let tap_dtype = buf[25];
    let grid_h = u16::from_le_bytes(buf[26..28].try_into()?);
    let grid_w = u16::from_le_bytes(buf[28..30].try_into()?);
    let orig_w = u32::from_le_bytes(buf[30..34].try_into()?);
    let orig_h = u32::from_le_bytes(buf[34..38].try_into()?);
    let n = u32::from_le_bytes(buf[38..42].try_into()?) as usize;
    let tap_dim = u16::from_le_bytes(buf[42..44].try_into()?);
    let dim = if tap_dim == 0 { 768 } else { tap_dim as usize };
    let mut off = 64usize;
    let rms = take_aligned(buf, &mut off, n * 4)?;
    let q8 = take_aligned(buf, &mut off, n * q8_bytes(dim))?;
    let leg = take_aligned(buf, &mut off, n)?;
    let y = take_aligned(buf, &mut off, FULL_DIM * 2)?;
    let rec = Gdg2Record {
        doc_id_hash,
        vision_plan_hash,
        domain_tag,
        tap_dtype,
        tap_dim,
        orig_w,
        orig_h,
        grid_h,
        grid_w,
        raw_rms_f32: rms
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect(),
        u_tap_q8_0: q8.to_vec(),
        legibility_verdict: leg.to_vec(),
        y_global_768_bf16: y
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect(),
    };
    rec.validate()?;
    Ok(rec)
}

pub fn write_gdg2(path: &Path, rec: &Gdg2Record) -> Result<()> {
    atomic_write(path, &gdg2_to_bytes(rec)?)
}
pub fn read_gdg2(path: &Path) -> Result<Gdg2Record> {
    gdg2_from_bytes(&fs::read(path).with_context(|| format!("read {}", path.display()))?)
}

// ----------------------------------------------------------------------------- GDR1
#[derive(Debug, Clone, PartialEq)]
pub struct Gdr1Crop {
    pub bbox_px: [u32; 4],
    pub role_kind: u8,
    pub y_crop_768_bf16: Vec<u16>,
    pub pos_phrase_id: u32,
    pub hard_neg_phrase_ids: [u32; 4],
    pub neg_kinds: [u8; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gdr1Record {
    pub doc_id_hash: u64,
    pub crops: Vec<Gdr1Crop>,
}

pub fn gdr1_to_bytes(rec: &Gdr1Record) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut hdr = [0u8; 32];
    hdr[0..4].copy_from_slice(b"GDR1");
    hdr[4..8].copy_from_slice(&SHARD_VERSION.to_le_bytes());
    hdr[8..16].copy_from_slice(&rec.doc_id_hash.to_le_bytes());
    hdr[16..18].copy_from_slice(&(rec.crops.len() as u16).to_le_bytes());
    out.extend_from_slice(&hdr);
    let mut body = Vec::with_capacity(rec.crops.len() * GDR1_CROP_BYTES);
    for c in &rec.crops {
        if c.y_crop_768_bf16.len() != FULL_DIM {
            bail!(
                "GDR1 crop embedding len {} != {FULL_DIM}",
                c.y_crop_768_bf16.len()
            );
        }
        for b in c.bbox_px {
            body.extend_from_slice(&b.to_le_bytes());
        }
        body.push(c.role_kind);
        body.extend_from_slice(&[0u8; 3]);
        for b in &c.y_crop_768_bf16 {
            body.extend_from_slice(&b.to_le_bytes());
        }
        body.extend_from_slice(&c.pos_phrase_id.to_le_bytes());
        for n in c.hard_neg_phrase_ids {
            body.extend_from_slice(&n.to_le_bytes());
        }
        body.extend_from_slice(&c.neg_kinds);
    }
    push_aligned(&mut out, &body);
    Ok(out)
}

pub fn gdr1_from_bytes(buf: &[u8]) -> Result<Gdr1Record> {
    if buf.len() < 32 || &buf[0..4] != b"GDR1" {
        bail!("invalid GDR1 magic");
    }
    let ver = u32::from_le_bytes(buf[4..8].try_into()?);
    if ver != SHARD_VERSION {
        bail!("unsupported GDR1 version {ver}");
    }
    let doc_id_hash = u64::from_le_bytes(buf[8..16].try_into()?);
    let count = u16::from_le_bytes(buf[16..18].try_into()?) as usize;
    let mut off = 32usize;
    let body = take_aligned(buf, &mut off, count * GDR1_CROP_BYTES)?;
    let mut crops = Vec::with_capacity(count);
    for c in body.chunks_exact(GDR1_CROP_BYTES) {
        let u32at = |o: usize| u32::from_le_bytes(c[o..o + 4].try_into().unwrap());
        let mut o = 16 + 4;
        let y: Vec<u16> = c[o..o + FULL_DIM * 2]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        o += FULL_DIM * 2;
        let pos = u32at(o);
        o += 4;
        let hard = [u32at(o), u32at(o + 4), u32at(o + 8), u32at(o + 12)];
        o += 16;
        crops.push(Gdr1Crop {
            bbox_px: [u32at(0), u32at(4), u32at(8), u32at(12)],
            role_kind: c[16],
            y_crop_768_bf16: y,
            pos_phrase_id: pos,
            hard_neg_phrase_ids: hard,
            neg_kinds: [c[o], c[o + 1], c[o + 2], c[o + 3]],
        });
    }
    Ok(Gdr1Record { doc_id_hash, crops })
}

pub fn write_gdr1(path: &Path, rec: &Gdr1Record) -> Result<()> {
    atomic_write(path, &gdr1_to_bytes(rec)?)
}
pub fn read_gdr1(path: &Path) -> Result<Gdr1Record> {
    gdr1_from_bytes(&fs::read(path).with_context(|| format!("read {}", path.display()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vecf(n: usize, s: f32) -> Vec<f32> {
        (0..n)
            .map(|i| ((i as f32) * 0.37 + s).sin() * 3.0)
            .collect()
    }

    #[test]
    fn record_sizes_match_prd() {
        assert_eq!(gdt1_entry_bytes(768), 3088);
        assert_eq!(4 + q8_bytes(768), 820);
        assert_eq!(4 + q8_bytes(1536), 1636);
        assert_eq!(GDR1_CROP_BYTES, 1580);
    }

    #[test]
    fn q8_roundtrip_precision() {
        for dim in [768usize, 1536] {
            let h = vecf(dim, 1.0);
            let (rms, q) = encode_unit_rms_q8_0(&h).unwrap();
            assert_eq!(q.len(), q8_bytes(dim));
            let d = decode_unit_rms_q8_0(rms, &q, dim);
            assert!(crate::mrl::cosine(&h, &d) > 0.9999);
        }
    }

    #[test]
    fn gdt1_roundtrip_and_alignment() {
        let bank = Gdt1Bank {
            dim: 768,
            entries: (0..3)
                .map(|i| Gdt1Entry {
                    role_id: i,
                    mode_group: i % 8,
                    bank_cohesion_f32: 0.5,
                    key_hash: 1000 + i as u64,
                    vec_f32: vecf(768, i as f32),
                })
                .collect(),
        };
        let b = gdt1_to_bytes(&bank).unwrap();
        assert_eq!(b.len() % 32, 0);
        let r = gdt1_from_bytes(&b).unwrap();
        assert_eq!(r.entries.len(), 3);
        let n: f64 = r.entries[0]
            .vec_f32
            .iter()
            .map(|&x| (x as f64).powi(2))
            .sum();
        assert!((n - 1.0).abs() < 1e-6);
        let mut bad = bank.clone();
        bad.entries[0].mode_group = 9;
        assert!(gdt1_to_bytes(&bad).is_err());
    }

    #[test]
    fn gdg2_roundtrip_768_and_1536() {
        for dim in [768usize, 1536] {
            let (gh, gw) = (2u16, 3u16);
            let n = (gh * gw) as usize;
            let mut rms = vec![];
            let mut q = vec![];
            for p in 0..n {
                let (r, qq) = encode_unit_rms_q8_0(&vecf(dim, p as f32)).unwrap();
                rms.push(r);
                q.extend(qq);
            }
            let rec = Gdg2Record {
                doc_id_hash: 1,
                vision_plan_hash: 2,
                domain_tag: 3,
                tap_dtype: 0,
                tap_dim: dim as u16,
                orig_w: 480,
                orig_h: 320,
                grid_h: gh,
                grid_w: gw,
                raw_rms_f32: rms,
                u_tap_q8_0: q,
                legibility_verdict: vec![0; n],
                y_global_768_bf16: y_to_bf16(&vecf(768, 9.0)),
            };
            let b = gdg2_to_bytes(&rec).unwrap();
            assert_eq!(gdg2_from_bytes(&b).unwrap(), rec);
        }
    }

    #[test]
    fn gdg2_legacy_zero_tap_dim_means_768() {
        let (r, q) = encode_unit_rms_q8_0(&vecf(768, 0.0)).unwrap();
        let rec = Gdg2Record {
            doc_id_hash: 1,
            vision_plan_hash: 1,
            domain_tag: 0,
            tap_dtype: 0,
            tap_dim: 0,
            orig_w: 16,
            orig_h: 16,
            grid_h: 1,
            grid_w: 1,
            raw_rms_f32: vec![r],
            u_tap_q8_0: q,
            legibility_verdict: vec![0],
            y_global_768_bf16: y_to_bf16(&vecf(768, 2.0)),
        };
        assert_eq!(
            gdg2_from_bytes(&gdg2_to_bytes(&rec).unwrap())
                .unwrap()
                .effective_dim(),
            768
        );
    }

    #[test]
    fn gdr1_roundtrip() {
        let rec = Gdr1Record {
            doc_id_hash: 5,
            crops: vec![Gdr1Crop {
                bbox_px: [1, 2, 3, 4],
                role_kind: 2,
                y_crop_768_bf16: y_to_bf16(&vecf(768, 3.0)),
                pos_phrase_id: 7,
                hard_neg_phrase_ids: [1, 2, 3, 4],
                neg_kinds: [0, 1, 3, 4],
            }],
        };
        let b = gdr1_to_bytes(&rec).unwrap();
        assert_eq!(gdr1_from_bytes(&b).unwrap(), rec);
    }

    #[test]
    fn file_io_and_mmap() {
        let dir = std::env::temp_dir().join("pp_shard_test");
        let bank = Gdt1Bank {
            dim: 768,
            entries: vec![Gdt1Entry {
                role_id: 1,
                mode_group: 2,
                bank_cohesion_f32: 0.1,
                key_hash: 3,
                vec_f32: vecf(768, 1.0),
            }],
        };
        let p = dir.join("a.gdt1");
        write_gdt1(&p, &bank).unwrap();
        assert_eq!(mmap_read_gdt1(&p).unwrap().entries.len(), 1);
        assert_eq!(read_gdt1(&p).unwrap().dim, 768);
    }
}
