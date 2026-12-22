//! POKE-G1 hygiene audit and Rule-7 split/seed guard.

use anyhow::{bail, Result};
use pp_types::{SplitKind, UI_NN_HOLDOUT_SEED};
use std::fs;
use std::path::{Path, PathBuf};

/// Rule 7: hold-out access needs an explicit release seal.
pub fn enforce_split_seed_guard(split: SplitKind, seed: u64, release_seal: bool) -> Result<()> {
    if (split == SplitKind::Holdout || seed == UI_NN_HOLDOUT_SEED) && !release_seal {
        bail!("Rule 7: hold-out split / seed {UI_NN_HOLDOUT_SEED} requires --release-seal");
    }
    Ok(())
}

/// Every tensor must be `F32`; any `F16` (or other dtype) is rejected.
pub fn validate_safetensors_f32_only_bytes(bytes: &[u8]) -> Result<usize> {
    let st = safetensors::SafeTensors::deserialize(bytes)?;
    let mut n = 0;
    for (name, view) in st.tensors() {
        match view.dtype() {
            safetensors::Dtype::F32 => n += 1,
            safetensors::Dtype::F16 => bail!("tensor '{name}' is F16 (forbidden)"),
            other => bail!("tensor '{name}' has dtype {other:?}; only F32 is allowed"),
        }
    }
    Ok(n)
}

pub fn validate_safetensors_f32_only(path: &Path) -> Result<usize> {
    validate_safetensors_f32_only_bytes(&fs::read(path)?)
}

#[derive(Debug, Default, Clone)]
pub struct AuditReport {
    pub files_scanned: usize,
    pub violations: Vec<String>,
}

impl AuditReport {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }
}

const TEXT_EXT: [&str; 14] = [
    "rs", "md", "toml", "json", "jsonl", "py", "html", "css", "js", "lock", "txt", "ps1", "yml",
    "yaml",
];
const FORBIDDEN_EXT: [&str; 8] = ["pt", "pth", "pkl", "pickle", "gba", "gbc", "gb", "sav"];
const BANNED_CRATES: [&str; 6] = ["mgba", "libmgba", "pyboy", "rboy", "gb-emu", "mgba-sys"];

fn walk(root: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name == "target" || name == ".git" || name == "__pycache__" {
                    continue;
                }
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

/// ROM-header signature built at run time so this source never contains it literally.
fn rom_markers() -> (Vec<u8>, Vec<u8>) {
    let title: Vec<u8> = ["POKEMON", " ", "EMER"].concat().into_bytes();
    let code: Vec<u8> = ["BP", "EE"].concat().into_bytes();
    (title, code)
}

fn looks_like_rom(bytes: &[u8]) -> bool {
    let (t, c) = rom_markers();
    bytes.len() >= 0xB0
        && bytes[0xA0..0xA0 + t.len()] == t[..]
        && bytes[0xAC..0xAC + c.len()] == c[..]
}

/// Scan a workspace root: forbidden extensions, FP16 tensors, ROM bytes, GPL-family crates.
pub fn audit_workspace_hygiene(root: &Path) -> AuditReport {
    let mut files = vec![];
    walk(root, &mut files);
    let mut rep = AuditReport::default();
    for p in files {
        rep.files_scanned += 1;
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let disp = p.display().to_string();
        if FORBIDDEN_EXT.contains(&ext.as_str()) {
            rep.violations
                .push(format!("forbidden file type .{ext}: {disp}"));
            continue;
        }
        if ext == "safetensors" {
            if let Err(e) = validate_safetensors_f32_only(&p) {
                rep.violations.push(format!("{disp}: {e}"));
            }
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "Cargo.toml" || name == "Cargo.lock" {
            if let Ok(s) = fs::read_to_string(&p) {
                for b in BANNED_CRATES {
                    let q1 = format!("name = \"{b}\"");
                    let q2 = format!("\n{b} =");
                    let q3 = format!("\n{b}.");
                    if s.contains(&q1) || s.contains(&q2) || s.contains(&q3) {
                        rep.violations
                            .push(format!("banned emulator crate '{b}' in {disp}"));
                    }
                }
            }
            continue;
        }
        if !TEXT_EXT.contains(&ext.as_str()) {
            if let Ok(bytes) = fs::read(&p) {
                if bytes.len() == 16 * 1024 * 1024 || looks_like_rom(&bytes) {
                    rep.violations
                        .push(format!("possible commercial ROM bytes: {disp}"));
                }
            }
        }
    }
    rep
}

/// Static scan of web assets for the zero-CDN / zero-eval / zero-inline-handler rules.
pub fn scan_web_asset(name: &str, text: &str) -> Vec<String> {
    let mut v = vec![];
    let lower = text.to_ascii_lowercase();
    for (pat, why) in [
        ("http://", "external URL"),
        ("https://", "external URL"),
        ("eval(", "eval"),
        ("innerhtml", "innerHTML"),
        ("document.write", "document.write"),
    ] {
        if lower.contains(pat) {
            v.push(format!("{name}: {why} ({pat})"));
        }
    }
    // inline event handler: whitespace + on<letters>= inside markup
    let b = lower.as_bytes();
    let mut i = 0;
    while i + 4 < b.len() {
        if (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n' || b[i] == b'"' || b[i] == b'\'')
            && b[i + 1] == b'o'
            && b[i + 2] == b'n'
        {
            let mut j = i + 3;
            while j < b.len() && b[j].is_ascii_lowercase() {
                j += 1;
            }
            if j > i + 5 && j < b.len() && b[j] == b'=' {
                v.push(format!("{name}: inline handler '{}'", &lower[i + 1..=j]));
            }
        }
        i += 1;
    }
    v
}

pub fn audit_web_assets(dir: &Path) -> AuditReport {
    let mut rep = AuditReport::default();
    let mut files = vec![];
    walk(dir, &mut files);
    for p in files {
        if let Ok(t) = fs::read_to_string(&p) {
            rep.files_scanned += 1;
            rep.violations
                .extend(scan_web_asset(&p.display().to_string(), &t));
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use pp_types::UI_NN_DIAG_SEED;

    fn st_bytes(dtype: &str, n: usize, elem: usize) -> Vec<u8> {
        let hdr = format!(
            "{{\"w\":{{\"dtype\":\"{dtype}\",\"shape\":[{n}],\"data_offsets\":[0,{}]}}}}",
            n * elem
        );
        let mut v = (hdr.len() as u64).to_le_bytes().to_vec();
        v.extend(hdr.bytes());
        v.extend(vec![0u8; n * elem]);
        v
    }

    #[test]
    fn f32_ok_f16_rejected() {
        assert_eq!(
            validate_safetensors_f32_only_bytes(&st_bytes("F32", 4, 4)).unwrap(),
            1
        );
        assert!(validate_safetensors_f32_only_bytes(&st_bytes("F16", 4, 2)).is_err());
    }

    #[test]
    fn rule7_blocks_holdout_without_seal() {
        assert!(enforce_split_seed_guard(SplitKind::Holdout, 1, false).is_err());
        assert!(enforce_split_seed_guard(SplitKind::Diag, UI_NN_HOLDOUT_SEED, false).is_err());
        assert!(enforce_split_seed_guard(SplitKind::Holdout, UI_NN_HOLDOUT_SEED, true).is_ok());
        assert!(enforce_split_seed_guard(SplitKind::Diag, UI_NN_DIAG_SEED, false).is_ok());
    }

    #[test]
    fn web_scan_catches_violations() {
        let bad = "<div onclick=\"x()\"></div><script>eval('1');el.innerHTML='a';</script><link href=\"https://cdn.x/a.css\">";
        assert!(scan_web_asset("t", bad).len() >= 4);
        assert!(
            scan_web_asset("t", "<div id=\"a\"></div><script src=\"dock.js\"></script>").is_empty()
        );
    }

    #[test]
    fn workspace_audit_flags_pickle_and_rom() {
        let d = std::env::temp_dir().join("pp_audit_test");
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("ok.json"), "{}").unwrap();
        assert!(audit_workspace_hygiene(&d).passed());
        fs::write(d.join("m.pkl"), b"x").unwrap();
        let mut rom = vec![0u8; 0x200];
        let (t, c) = rom_markers();
        rom[0xA0..0xA0 + t.len()].copy_from_slice(&t);
        rom[0xAC..0xAC + c.len()].copy_from_slice(&c);
        fs::write(d.join("blob.bin"), rom).unwrap();
        let r = audit_workspace_hygiene(&d);
        assert_eq!(r.violations.len(), 2, "{:?}", r.violations);
    }
}
