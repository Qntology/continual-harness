//! Gate suites (POKE-G1 .. G7) and supporting scenarios. Every suite returns a `gate-report/1`.

use crate::bootstrap::{non_inferior, paired_bootstrap_ci95, superior};
use crate::pathfinding_mini::run_pathfinding_mini;
use crate::synth::*;
use crate::util::*;
use anyhow::{Context, Result};
use pp_bridge::*;
use pp_model::*;
use pp_nms::*;
use pp_overlay::*;
use pp_runtime::*;
use pp_shard::*;
use pp_types::*;
use pp_vision::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct BenchCtx {
    pub repo_root: PathBuf,
    pub custom_root: PathBuf,
    pub split: SplitKind,
    pub seed: u64,
    pub release_seal: bool,
    pub parity_dir: Option<PathBuf>,
    pub head_weights: Option<PathBuf>,
    pub dense_weights: Option<PathBuf>,
}

impl BenchCtx {
    pub fn from_manifest_dir(split: SplitKind, seed: u64, release_seal: bool) -> BenchCtx {
        let custom = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..");
        let custom = custom.canonicalize().unwrap_or(custom);
        let repo = custom
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| custom.clone());
        BenchCtx {
            repo_root: repo,
            custom_root: custom,
            split,
            seed,
            release_seal,
            parity_dir: None,
            head_weights: None,
            dense_weights: None,
        }
    }
    pub fn default_parity_dir(&self) -> PathBuf {
        self.parity_dir
            .clone()
            .unwrap_or_else(|| self.custom_root.join("reports").join("parity"))
    }
}

fn start(c: &BenchCtx, gate: &str, scenario: &str) -> GateReport {
    let mut r = GateReport::new(gate, scenario, c.split, c.seed);
    r.started_at = iso_now();
    r.git_commit = git_commit(&c.repo_root);
    r.run_id = sha256_hex(format!("{gate}:{scenario}:{}:{}", c.seed, r.started_at).as_bytes())
        [..16]
        .to_string();
    r
}

fn finish(mut r: GateReport, passed: bool) -> GateReport {
    r.passed = passed;
    r.finished_at = iso_now();
    r
}

fn m(r: &mut GateReport, k: &str, v: f64) {
    r.metrics.insert(k.to_string(), v);
}
fn th(r: &mut GateReport, k: &str, v: &str) {
    r.thresholds.insert(k.to_string(), v.to_string());
}

// ============================================================================ G1 audit
pub fn suite_audit(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G1", "audit");
    let ws = audit_workspace_hygiene(&c.custom_root);
    let tools = audit_workspace_hygiene(&c.repo_root.join("tools"));
    let web = audit_web_assets(
        &c.custom_root
            .join("crates")
            .join("pp-overlay")
            .join("assets"),
    );
    let bundled = pp_overlay::scan_bundled_assets();
    let rule7_blocks =
        enforce_split_seed_guard(SplitKind::Holdout, UI_NN_HOLDOUT_SEED, false).is_err();
    let diag_ok = enforce_split_seed_guard(SplitKind::Diag, UI_NN_DIAG_SEED, false).is_ok();
    m(
        &mut r,
        "files_scanned",
        (ws.files_scanned + tools.files_scanned + web.files_scanned) as f64,
    );
    m(&mut r, "violations_workspace", ws.violations.len() as f64);
    m(&mut r, "violations_tools", tools.violations.len() as f64);
    m(
        &mut r,
        "violations_web_assets",
        (web.violations.len() + bundled.len()) as f64,
    );
    m(
        &mut r,
        "rule7_blocks_unsealed_holdout",
        rule7_blocks as u8 as f64,
    );
    m(&mut r, "rule7_allows_diag", diag_ok as u8 as f64);
    th(&mut r, "violations", "== 0 (no FP16 tensors / pickle / ROM bytes / GPL emulator crates / CDN / eval / innerHTML / inline handlers)");
    for v in ws
        .violations
        .iter()
        .chain(&tools.violations)
        .chain(&web.violations)
        .chain(&bundled)
    {
        r.notes.push(v.clone());
    }
    r.notes.push("emulator (mGBA/PyBoy) and the ROM stay in the Python server process; this workspace talks to it over loopback HTTP/WS only".into());
    let ok = ws.passed()
        && tools.passed()
        && web.passed()
        && bundled.is_empty()
        && rule7_blocks
        && diag_ok;
    finish(r, ok)
}

// ============================================================================ G2 parity
fn bits_to_f32(v: &Value) -> Vec<f32> {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|x| f32::from_bits(x.as_u64().unwrap_or(0) as u32))
                .collect()
        })
        .unwrap_or_default()
}

fn gdg2_from_json(v: &Value) -> Result<Gdg2Record> {
    let dim = v["tap_dim"].as_u64().context("tap_dim")? as usize;
    let (gh, gw) = (
        v["grid_h"].as_u64().unwrap() as u16,
        v["grid_w"].as_u64().unwrap() as u16,
    );
    let mut rms = vec![];
    let mut q8 = vec![];
    for t in v["taps_bits"].as_array().context("taps")? {
        let (r, q) = encode_unit_rms_q8_0(&bits_to_f32(t))?;
        rms.push(r);
        q8.extend(q);
    }
    Ok(Gdg2Record {
        doc_id_hash: v["doc_id_hash"].as_u64().unwrap(),
        vision_plan_hash: v["vision_plan_hash"].as_u64().unwrap(),
        domain_tag: v["domain_tag"].as_u64().unwrap() as u8,
        tap_dtype: 0,
        tap_dim: dim as u16,
        orig_w: v["orig_w"].as_u64().unwrap() as u32,
        orig_h: v["orig_h"].as_u64().unwrap() as u32,
        grid_h: gh,
        grid_w: gw,
        raw_rms_f32: rms,
        u_tap_q8_0: q8,
        legibility_verdict: v["legibility"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_u64().unwrap() as u8)
            .collect(),
        y_global_768_bf16: y_to_bf16(&bits_to_f32(&v["y_bits"])),
    })
}

fn parity_inner(c: &BenchCtx, r: &mut GateReport) -> Result<bool> {
    let dir = c.default_parity_dir();
    let read = |n: &str| {
        std::fs::read(dir.join(n)).with_context(|| {
            format!(
                "missing {} (run tools/distill/verify_parity.py)",
                dir.join(n).display()
            )
        })
    };
    let golden: Value = serde_json::from_slice(&read("golden_inputs.json")?)?;
    // 1. byte-for-byte encoder parity
    let gdt = &golden["gdt1"];
    let bank = Gdt1Bank {
        dim: gdt["dim"].as_u64().unwrap() as u16,
        entries: gdt["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| Gdt1Entry {
                role_id: e["role_id"].as_u64().unwrap() as u8,
                mode_group: e["mode_group"].as_u64().unwrap() as u8,
                bank_cohesion_f32: f32::from_bits(e["cohesion_bits"].as_u64().unwrap() as u32),
                key_hash: e["key_hash"].as_u64().unwrap(),
                vec_f32: bits_to_f32(&e["vec_bits"]),
            })
            .collect(),
    };
    let gdt1_eq = gdt1_to_bytes(&bank)? == read("poke_bank.gdt1")?;
    let g768_eq = gdg2_to_bytes(&gdg2_from_json(&golden["gdg2_768"])?)? == read("ui_vision.gdg2")?;
    let g1536_eq =
        gdg2_to_bytes(&gdg2_from_json(&golden["gdg2_1536"])?)? == read("raon_taps_1536.gdg2")?;
    let gr = &golden["gdr1"];
    let gdr1 = Gdr1Record {
        doc_id_hash: gr["doc_id_hash"].as_u64().unwrap(),
        crops: gr["crops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|cr| {
                let b: Vec<u32> = cr["bbox_px"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_u64().unwrap() as u32)
                    .collect();
                let h: Vec<u32> = cr["hard_neg_phrase_ids"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_u64().unwrap() as u32)
                    .collect();
                let n: Vec<u8> = cr["neg_kinds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_u64().unwrap() as u8)
                    .collect();
                Gdr1Crop {
                    bbox_px: [b[0], b[1], b[2], b[3]],
                    role_kind: cr["role_kind"].as_u64().unwrap() as u8,
                    y_crop_768_bf16: y_to_bf16(&bits_to_f32(&cr["y_bits"])),
                    pos_phrase_id: cr["pos_phrase_id"].as_u64().unwrap() as u32,
                    hard_neg_phrase_ids: [h[0], h[1], h[2], h[3]],
                    neg_kinds: [n[0], n[1], n[2], n[3]],
                }
            })
            .collect(),
    };
    let gdr1_eq = gdr1_to_bytes(&gdr1)? == read("ui_crops.gdr1")?;
    // 2. Python files must decode in Rust and obey unit_64 / dtype rules
    let py_bank = gdt1_from_bytes(&read("poke_bank.gdt1")?)?;
    let norm_err = py_bank
        .entries
        .iter()
        .map(|e| {
            (e.vec_f32
                .iter()
                .map(|&x| (x as f64).powi(2))
                .sum::<f64>()
                .sqrt()
                - 1.0)
                .abs()
        })
        .fold(0.0, f64::max);
    let head_path = resolve_model(
        c,
        c.head_weights.clone(),
        "raon_gemma_metric_head.safetensors",
        &dir,
    );
    let dense_path = resolve_model(
        c,
        c.dense_weights.clone(),
        "gemma_dense_poke_ui_head.safetensors",
        &dir,
    );
    let f32_tensors = validate_safetensors_f32_only(&head_path)?;
    let dense_f32_tensors = validate_safetensors_f32_only(&dense_path)?;
    // 3. metric head parity
    let mut head = RaonGemmaMetricHead::load_safetensors(CpuBackend, &head_path)?;
    let cases: Value = serde_json::from_slice(&read("head_cases.json")?)?;
    let (mut min768, mut min256, mut max_score_err) = (1.0f64, 1.0f64, 0.0f64);
    let mut nan_or_err = 0u32;
    for case in cases["cases"].as_array().unwrap() {
        let tap = bits_to_f32(&case["tap_bits"]);
        let py_q: Vec<f32> = case["q768"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap() as f32)
            .collect();
        match head.embed(&tap) {
            Ok(q) => {
                min768 = min768.min(cosine(&q, &py_q));
                let (a, b) = (unit_64(&q[..256]), unit_64(&py_q[..256]));
                min256 = min256.min(cosine(&a, &b));
                let keys: Vec<Vec<f32>> = case["keys_bits"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(bits_to_f32)
                    .collect();
                head.view = HeadView::Full768;
                let s = head.score(&tap, &keys)?;
                for (i, v) in case["scores_full"].as_array().unwrap().iter().enumerate() {
                    max_score_err = max_score_err.max((s[i] as f64 - v.as_f64().unwrap()).abs());
                }
                head.view = HeadView::Mrl256;
                let s = head.score(&tap, &keys)?;
                for (i, v) in case["scores_mrl256"].as_array().unwrap().iter().enumerate() {
                    max_score_err = max_score_err.max((s[i] as f64 - v.as_f64().unwrap()).abs());
                }
            }
            Err(_) => nan_or_err += 1,
        }
    }
    let fb = head.fallback_count() + nan_or_err;
    r.fallback_count = fb;
    // 4. dense patch head parity (full grid and sparse open_cells)
    let dense = GemmaDensePatchHeadPokeUi::load_safetensors(&dense_path)?;
    let dcases: Value = serde_json::from_slice(&read("dense_cases.json")?)?;
    let (mut dmin_pool, mut dmin_patch, mut dwd, mut dcount) = (1.0f64, 1.0f64, 0u32, 0u32);
    for case in dcases["cases"].as_array().unwrap() {
        let g = case["grid"].as_array().unwrap();
        let grid = (
            g[0].as_u64().unwrap() as usize,
            g[1].as_u64().unwrap() as usize,
        );
        let open: Vec<usize> = case["open_cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_u64().unwrap() as usize)
            .collect();
        let tap = bits_to_f32(&case["tap_bits"]);
        let py_pool: Vec<f32> = case["pooled"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap() as f32)
            .collect();
        let py_patch: Vec<f32> = case["patch_embeds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap() as f32)
            .collect();
        let out = dense.forward_masked(&tap, grid, &open)?;
        dcount += 1;
        if out.watchdog_triggered {
            dwd += 1;
        }
        dmin_pool = dmin_pool.min(cosine(&out.pooled_768, &py_pool));
        for (a, b) in out.patch_embeds.chunks(768).zip(py_patch.chunks(768)) {
            dmin_patch = dmin_patch.min(cosine(a, b));
        }
    }
    for (k, v) in [
        ("gdt1_bytes_equal", gdt1_eq as u8 as f64),
        ("gdg2_768_bytes_equal", g768_eq as u8 as f64),
        ("gdg2_1536_bytes_equal", g1536_eq as u8 as f64),
        ("gdr1_bytes_equal", gdr1_eq as u8 as f64),
        ("unit64_max_norm_error", norm_err),
        ("f32_tensor_count", f32_tensors as f64),
        ("min_cosine_768", min768),
        ("min_cosine_256", min256),
        ("max_abs_score_error", max_score_err),
        ("metric_head_params", head.param_count() as f64),
        ("dense_f32_tensor_count", dense_f32_tensors as f64),
        ("dense_head_params", dense.param_count as f64),
        ("dense_cases", dcount as f64),
        ("dense_min_cosine_pool", dmin_pool),
        ("dense_min_cosine_patch", dmin_patch),
        ("dense_watchdog_triggers", dwd as f64),
    ] {
        r.metrics.insert(k.into(), v);
    }
    for f in [
        "poke_bank.gdt1",
        "ui_vision.gdg2",
        "raon_taps_1536.gdg2",
        "ui_crops.gdr1",
    ] {
        if let Some(h) = sha256_file(&dir.join(f)) {
            r.artifact_hashes.insert(f.into(), h);
        }
    }
    for (k, p) in [
        ("raon_gemma_metric_head.safetensors", &head_path),
        ("gemma_dense_poke_ui_head.safetensors", &dense_path),
    ] {
        if let Some(h) = sha256_file(p) {
            r.artifact_hashes.insert(k.into(), h);
        }
    }
    th(r, "bytes_equal", "== 1 (Python writer == Rust writer)");
    th(r, "cosine", ">= 0.99999 (768d and 256d)");
    th(r, "unit64_max_norm_error", "< 1e-6");
    th(r, "fallback_count", "== 0");
    th(
        r,
        "dense_cosine",
        ">= 0.99999 (pooled and per-patch), dense_head_params == 5913600, 0 watchdog triggers",
    );
    let dense_ok = dmin_pool >= 0.99999
        && dmin_patch >= 0.99999
        && dwd == 0
        && dense.param_count == 5_913_600
        && dcount > 0;
    Ok(dense_ok
        && max_score_err < 1e-4
        && gdt1_eq
        && g768_eq
        && g1536_eq
        && gdr1_eq
        && norm_err < 1e-6
        && min768 >= 0.99999
        && min256 >= 0.99999
        && fb == 0
        && f32_tensors >= 4)
}

fn resolve_model(c: &BenchCtx, explicit: Option<PathBuf>, name: &str, dir: &Path) -> PathBuf {
    if let Some(p) = explicit {
        return p;
    }
    let a = dir.join(name);
    if a.exists() {
        return a;
    }
    c.custom_root.join("models").join(name)
}

pub fn suite_vision_parity(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G2", "parity");
    match parity_inner(c, &mut r) {
        Ok(ok) => finish(r, ok),
        Err(e) => {
            r.notes.push(format!("parity error: {e:#}"));
            finish(r, false)
        }
    }
}

// ============================================================================ G3 battle (synthetic)
const GEN3_TYPES: [PType; 17] = [
    PType::Normal,
    PType::Fighting,
    PType::Flying,
    PType::Poison,
    PType::Ground,
    PType::Rock,
    PType::Bug,
    PType::Ghost,
    PType::Steel,
    PType::Fire,
    PType::Water,
    PType::Grass,
    PType::Electric,
    PType::Psychic,
    PType::Ice,
    PType::Dragon,
    PType::Dark,
];
const ABILITIES: [Ability; 7] = [
    Ability::None,
    Ability::Levitate,
    Ability::VoltAbsorb,
    Ability::WaterAbsorb,
    Ability::FlashFire,
    Ability::ThickFat,
    Ability::Sturdy,
];

fn chart_vector_mismatches() -> u32 {
    use PType::*;
    use Ruleset::*;
    let v: [(Ruleset, PType, PType, f32); 14] = [
        (Gen1, Ghost, Psychic, 0.0),
        (Gen3, Ghost, Psychic, 2.0),
        (Gen1, Bug, Poison, 2.0),
        (Gen3, Bug, Poison, 0.5),
        (Gen1, Poison, Bug, 2.0),
        (Gen3, Poison, Bug, 1.0),
        (Gen1, Ice, Fire, 1.0),
        (Gen3, Ice, Fire, 0.5),
        (Gen3, Ghost, Steel, 0.5),
        (Gen3, Dark, Steel, 0.5),
        (Gen9, Ghost, Steel, 1.0),
        (Gen3, Electric, Ground, 0.0),
        (Gen3, Fighting, Ghost, 0.0),
        (Gen9, Dragon, Fairy, 0.0),
    ];
    v.iter()
        .filter(|(rs, a, d, e)| effectiveness(*rs, *a, *d) != *e)
        .count() as u32
}

pub fn suite_battle_ruleset(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G3", "battle_e1_e3_synthetic");
    let mismatches = chart_vector_mismatches();
    let mut rng = Rng::new(c.seed ^ 0xB477);
    let (mut ours, mut base) = (vec![], vec![]);
    let (mut invalid_clicks, mut abstains, mut total) = (0u32, 0u32, 0u32);
    let rs = Ruleset::Gen3;
    let mut tries = 0;
    while total < 400 && tries < 5000 {
        tries += 1;
        let moves: Vec<MoveSlot> = (0..4)
            .map(|i| {
                let t = GEN3_TYPES[rng.below(17)];
                let mut mv =
                    MoveSlot::damage(&format!("M{i}"), t, [40, 60, 80, 95, 120][rng.below(5)]);
                if rng.chance(0.3) {
                    mv.pp = Some(0);
                }
                if rng.chance(0.1) {
                    mv.locked = true;
                }
                mv
            })
            .collect();
        let foe = Defender::foe(
            GEN3_TYPES[rng.below(17)],
            if rng.chance(0.5) {
                Some(GEN3_TYPES[rng.below(17)])
            } else {
                None
            },
            ABILITIES[rng.below(ABILITIES.len())],
        );
        // need at least one genuinely usable move, otherwise the scenario has no right answer
        let usable = |mv: &MoveSlot| mv.pp != Some(0) && !mv.locked && move_vs(rs, mv, &foe) > 0.0;
        if !moves.iter().any(usable) {
            continue;
        }
        total += 1;
        let (_raw, _cen, asg) = assign_roles_to_moves(
            rs,
            &[
                TacticalRole::MainNuke,
                TacticalRole::PriorityFinisher,
                TacticalRole::StatSupport,
            ],
            &moves,
            &foe,
            1,
            &[],
        );
        let o = match asg[0] {
            Some((col, _, _)) => {
                if usable(&moves[col]) {
                    1.0
                } else {
                    invalid_clicks += 1;
                    0.0
                }
            }
            None => {
                abstains += 1;
                0.5
            }
        };
        // baseline: naive "highest power x type chart" ignoring PP, locks and abilities
        let bi = (0..4).max_by(|&a, &b| {
            let sa = moves[a].power as f32
                * dual_effectiveness(rs, moves[a].mtype, foe.types.0, foe.types.1);
            let sb = moves[b].power as f32
                * dual_effectiveness(rs, moves[b].mtype, foe.types.0, foe.types.1);
            sa.partial_cmp(&sb).unwrap()
        });
        let b = if bi.map_or(false, |i| usable(&moves[i])) {
            1.0
        } else {
            0.0
        };
        ours.push(o);
        base.push(b);
    }
    let ci = paired_bootstrap_ci95(&ours, &base, 1000, c.seed);
    let invalid_rate = invalid_clicks as f64 / total.max(1) as f64;
    m(&mut r, "scenarios", total as f64);
    m(&mut r, "type_chart_vector_mismatches", mismatches as f64);
    m(&mut r, "invalid_click_rate", invalid_rate);
    m(
        &mut r,
        "abstain_rate",
        abstains as f64 / total.max(1) as f64,
    );
    m(
        &mut r,
        "ours_mean_outcome",
        ours.iter().sum::<f64>() / ours.len().max(1) as f64,
    );
    m(
        &mut r,
        "baseline_mean_outcome",
        base.iter().sum::<f64>() / base.len().max(1) as f64,
    );
    m(&mut r, "paired_bootstrap_mean_diff", ci.mean_diff);
    m(&mut r, "paired_bootstrap_ci95_lo", ci.lo);
    m(&mut r, "paired_bootstrap_ci95_hi", ci.hi);
    th(&mut r, "invalid_click_rate", "< 0.005");
    th(
        &mut r,
        "paired_bootstrap_ci95_lo",
        "> 0 (superiority) and > -margin 0.02 (non-inferiority)",
    );
    r.notes.push("SYNTHETIC: Format-Gate scenarios only. Track A (poke-env + local Showdown 60-turn games) and Track B (in-game gym/rival save-state fights) were NOT run: no Showdown/poke-env/emulator in this environment.".into());
    let ok = mismatches == 0 && invalid_rate < 0.005 && superior(&ci) && non_inferior(&ci, 0.02);
    finish(r, ok)
}

// ============================================================================ core deterministic
#[derive(Debug, Default)]
struct CoreStats {
    total: u32,
    top1_battle: u32,
    top1_move: u32,
    chrome_selected: u32,
    polarity_confused: u32,
    shift_total: u32,
    shift_held: u32,
    offscreen_total: u32,
    offscreen_flagged: u32,
    digest: String,
}

fn run_core(seed: u64, n_per_screen: usize) -> CoreStats {
    let mut rng = Rng::new(seed);
    let mut st = CoreStats::default();
    let mut log = String::new();
    for screen in CORE_SCREENS {
        for _ in 0..n_per_screen {
            let muts = Mutations::random(&mut rng);
            let scene = synth_scene(&mut rng, screen, muts);
            let cands = scene.candidates();
            let scores = scene.scored(&mut rng);
            let q = PokeNmsBattleEngine::build_queues(screen, &cands, &scores);
            st.total += 1;
            let tb = scene.truth_battle();
            let tm = scene.truth_move();
            let ob = q.battle.first().map(|x| x.id as usize);
            let om = q.mv.first().map(|x| x.id as usize);
            if tb == ob {
                st.top1_battle += 1;
            }
            if tm == om {
                st.top1_move += 1;
            }
            for pick in [ob, om].into_iter().flatten() {
                if !scene.slots[pick].valid() && !screen.is_spatial() {
                    st.chrome_selected += 1;
                }
            }
            if tb != tm && ob.is_some() && ob == om {
                st.polarity_confused += 1;
            }
            if scene.mutations.layout_shift {
                if let Some(i) = ob {
                    st.shift_total += 1;
                    if layout_shift_guard(&scene.slots[i].rect, &scene.shifted_rect(i), 1, 1)
                        .is_err()
                    {
                        st.shift_held += 1;
                    }
                }
            }
            if screen == ScreenKind::BagScroll {
                for rc in q.battle.iter().chain(q.mv.iter()) {
                    if scene.slots[rc.id as usize].visible_ratio < 0.35 {
                        st.offscreen_total += 1;
                        if rc.require_pre_scroll {
                            st.offscreen_flagged += 1;
                        }
                    }
                }
            }
            log.push_str(&format!("{:?}:{:?}:{:?};", screen.key(), ob, om));
        }
    }
    st.digest = sha256_hex(log.as_bytes());
    st
}

pub fn suite_core_det(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G4", "core_det_oracle_fed");
    let a = run_core(c.seed, 40);
    let b = run_core(c.seed, 40);
    let t = a.total.max(1) as f64;
    m(&mut r, "scenes", a.total as f64);
    m(
        &mut r,
        "target_top1_accuracy_battle",
        a.top1_battle as f64 / t,
    );
    m(&mut r, "target_top1_accuracy_move", a.top1_move as f64 / t);
    m(&mut r, "chrome_misselect_count", a.chrome_selected as f64);
    m(
        &mut r,
        "polarity_confusion_count",
        a.polarity_confused as f64,
    );
    m(
        &mut r,
        "layout_shift_hold_rate",
        if a.shift_total > 0 {
            a.shift_held as f64 / a.shift_total as f64
        } else {
            1.0
        },
    );
    m(
        &mut r,
        "offscreen_flag_rate",
        if a.offscreen_total > 0 {
            a.offscreen_flagged as f64 / a.offscreen_total as f64
        } else {
            1.0
        },
    );
    m(
        &mut r,
        "deterministic_replay_equal",
        (a.digest == b.digest) as u8 as f64,
    );
    r.artifact_hashes
        .insert("core_digest".into(), a.digest.clone());
    r.notes.push("oracle-fed: scores come from the scene oracle (no vision model); screen-classification accuracy is not claimed here".into());
    let ok = a.top1_battle == a.total
        && a.top1_move == a.total
        && a.chrome_selected == 0
        && a.polarity_confused == 0
        && a.shift_held == a.shift_total
        && a.offscreen_flagged == a.offscreen_total
        && a.digest == b.digest;
    finish(r, ok)
}

// ============================================================================ G4 nav / macros
pub fn suite_nav_macro(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G4", "speed_nav");
    let mut rng = Rng::new(c.seed ^ 0xBA6);
    // (a) offscreen bag navigation lands on the target with the target visible
    let (mut ok_nav, mut total_nav) = (0u32, 0u32);
    for _ in 0..300 {
        let rows = 6 + rng.below(30);
        let cur = rng.below(rows);
        let target = rng.below(rows);
        let seq = plan_bag_navigation(
            GameTitle::Red,
            BagPos {
                pocket: 0,
                row: cur,
            },
            BagPos {
                pocket: 0,
                row: target,
            },
            1,
        )
        .unwrap();
        let (mut cursor, mut top) = (
            cur as i32,
            if cur >= VISIBLE_ROWS {
                cur - VISIBLE_ROWS + 1
            } else {
                0
            } as i32,
        );
        for b in &seq {
            cursor += match b {
                Button::Down => 1,
                Button::Up => -1,
                _ => 0,
            };
            if cursor < top {
                top = cursor;
            }
            if cursor >= top + VISIBLE_ROWS as i32 {
                top = cursor - VISIBLE_ROWS as i32 + 1;
            }
        }
        total_nav += 1;
        if cursor == target as i32 && row_visible_ratio(target, top as usize) >= 0.35 {
            ok_nav += 1;
        }
    }
    // (b) Emerald 2-D pockets
    let mut ok_pocket = 0u32;
    for _ in 0..200 {
        let (p0, p1) = (rng.below(5), rng.below(5));
        let seq = plan_bag_navigation(
            GameTitle::Emerald,
            BagPos {
                pocket: p0,
                row: rng.below(8),
            },
            BagPos {
                pocket: p1,
                row: rng.below(8),
            },
            5,
        )
        .unwrap();
        let rights = seq.iter().filter(|b| **b == Button::Right).count() as i32;
        let lefts = seq.iter().filter(|b| **b == Button::Left).count() as i32;
        if ((p0 as i32 + rights - lefts).rem_euclid(5)) as usize == p1 {
            ok_pocket += 1;
        }
    }
    // (c) layout-shift misclick suppression
    let (mut shift_total, mut shift_misclick) = (0u32, 0u32);
    for _ in 0..300 {
        let s = Rect::new(rng.f32() * 0.5, rng.f32() * 0.5, 0.2, 0.1);
        let moved = Rect::new(s.x, s.y + LAYOUT_SHIFT, s.w, s.h);
        shift_total += 1;
        if layout_shift_guard(&s, &moved, 1, 1).is_ok() {
            shift_misclick += 1;
        }
    }
    // (d) cancel loop cap
    let mut g = NoopCancelGuard::default();
    let mut loop_len = 0u32;
    loop {
        loop_len += 1;
        if g.record(0.0, true) == Err(SafetyViolation::CancelLoopStop) || loop_len > 20 {
            break;
        }
    }
    // (e) unchanged-frame detection on a real emulator-sized frame
    let f = vec![80u8; 160 * 144];
    let unchanged_detected = !moved(&f, &f);
    m(
        &mut r,
        "bag_nav_success_rate",
        ok_nav as f64 / total_nav as f64,
    );
    m(
        &mut r,
        "emerald_pocket_nav_success_rate",
        ok_pocket as f64 / 200.0,
    );
    m(
        &mut r,
        "layout_shift_misclick_rate",
        shift_misclick as f64 / shift_total as f64,
    );
    m(&mut r, "cancel_loop_length_until_stop", loop_len as f64);
    m(
        &mut r,
        "unchanged_frame_detected",
        unchanged_detected as u8 as f64,
    );
    th(&mut r, "bag_nav_success_rate", "== 1.0");
    th(&mut r, "layout_shift_misclick_rate", "== 0");
    th(
        &mut r,
        "cancel_loop_length_until_stop",
        "<= MAX_CONSECUTIVE_CANCEL_LOOPS (3)",
    );
    let ok = ok_nav == total_nav
        && ok_pocket == 200
        && shift_misclick == 0
        && loop_len <= MAX_CONSECUTIVE_CANCEL_LOOPS
        && unchanged_detected;
    finish(r, ok)
}

// ============================================================================ shop / economy softlocks
pub fn suite_shop_econ(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G4", "shop_econ_softlock");
    let mut rng = Rng::new(c.seed ^ 0x5409);
    // the exact DOWN -> A -> A cash-evaporation attack
    let mut evaporated = 0u32;
    for &(money, price) in &[(12_450u32, 200u32), (4_000, 100), (700, 300), (20_000, 700)] {
        let mut g = ShopSpinboxGuard::new(money, 0, price);
        g.open_spinbox();
        let mut spent = 0u32;
        for k in [Button::Down, Button::A, Button::A] {
            if g.filter_key(k).is_ok() {
                if let ShopDepth::Confirm { qty } = g.depth {
                    spent = qty * price; // would be paid on the confirming A
                }
            }
        }
        if spent as f64 > money as f64 * 0.05 {
            evaporated += 1;
        }
    }
    // fuzz: random key streams never exceed 35 % per transaction nor break the reserve floor
    let keys = [
        Button::Up,
        Button::Down,
        Button::Left,
        Button::Right,
        Button::A,
        Button::B,
    ];
    let mut violations = 0u32;
    let mut transactions = 0u32;
    for _ in 0..3000 {
        let money = 500 + rng.below(30_000) as u32;
        let reserve = if rng.chance(0.5) { 1500.min(money) } else { 0 };
        let price = [100u32, 200, 300, 700, 1200][rng.below(5)];
        let mut g = ShopSpinboxGuard::new(money, reserve, price);
        g.open_spinbox();
        for _ in 0..14 {
            let k = keys[rng.below(6)];
            let before = g.depth;
            if g.filter_key(k).is_ok() && k == Button::A {
                if let ShopDepth::Confirm { qty } = before {
                    // a purchase went through from Confirm -> ItemList
                    let total = qty * price;
                    transactions += 1;
                    if total as f64 > money as f64 * 0.35 || money.saturating_sub(total) < reserve {
                        violations += 1;
                    }
                    g.money = g.money.saturating_sub(total);
                    g.open_spinbox();
                }
            }
        }
    }
    // economy rules
    let bo = EconomyLedger::simulate_blackouts(4000, 4);
    let eco_ok = bo == vec![2000, 1000, 500, 250]
        && !(EconomyLedger {
            title: GameTitle::Red,
            money: 2000,
            safari_done: false,
        })
        .can_spend(600)
        && (EconomyLedger {
            title: GameTitle::Red,
            money: 2000,
            safari_done: true,
        })
        .can_spend(2000);
    let mut bag = InventoryLedger::new(GameTitle::Red);
    for i in 0..18 {
        let _ = bag.add(&format!("K{i}"), 1, true, 0);
        bag.mark_done(&format!("K{i}"));
    }
    let deposit_triggered = !bag.pending_pc_deposits().is_empty();
    m(&mut r, "cash_evaporation_events", evaporated as f64);
    m(&mut r, "fuzz_streams", 3000.0);
    m(&mut r, "fuzz_transactions_completed", transactions as f64);
    m(&mut r, "fuzz_spend_rule_violations", violations as f64);
    m(&mut r, "blackout_halving_correct", eco_ok as u8 as f64);
    m(
        &mut r,
        "red_bag_deposit_triggered_past_17",
        deposit_triggered as u8 as f64,
    );
    th(&mut r, "cash_evaporation_events", "== 0");
    th(&mut r, "fuzz_spend_rule_violations", "== 0");
    finish(
        r,
        evaporated == 0 && violations == 0 && eco_ok && deposit_triggered,
    )
}

pub fn suite_pathfinding_mini(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G4", "pathfinding_mini_synthetic");
    let res = run_pathfinding_mini(c.seed, 10);
    m(&mut r, "cases", res.cases as f64);
    m(
        &mut r,
        "exact_success_rate",
        res.exact as f64 / res.cases.max(1) as f64,
    );
    m(&mut r, "mean_clamped_progress", res.mean_clamped_progress);
    m(
        &mut r,
        "mean_expert_normalized_distance",
        res.mean_expert_norm_distance,
    );
    m(&mut r, "buttons_pressed", res.buttons_pressed as f64);
    r.notes.push("SYNTHETIC grids named after the six PRD maps; the original support package/corpus is absent, numbers are not comparable to it".into());
    r.notes.extend(res.failure_tags.iter().take(10).cloned());
    finish(r, res.exact == res.cases && res.cases > 0)
}

// ============================================================================ original bridge (mock server)
pub fn suite_original_bridge(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G4", "original_bridge_loopback_mock");
    let srv = MockServer::start(GameTitle::Red);
    let client = ContinualHarnessClient::new(&srv.addr, GameTitle::Red);
    let mut tracker = ActionTransactionTracker::new();
    let grid = TileGrid::new(10, 9);
    let none: HashSet<(u32, u32)> = HashSet::new();
    let mut virt: HashSet<(u32, u32)> = HashSet::new();
    let goal = (8u32, 4u32);
    let (mut steps, mut faults, mut replans) = (0u32, 0u32, 0u32);
    let mut queue_drain_only_success = 0u32;
    let mut reached = false;
    let res: Result<()> = (|| {
        for _ in 0..60 {
            let state = client.mcp_get_game_state()?;
            let (px, py) = (
                state["player"]["position"]["x"].as_u64().unwrap() as u32,
                state["player"]["position"]["y"].as_u64().unwrap() as u32,
            );
            if (px, py) == goal {
                reached = true;
                break;
            }
            let plan = local_astar(
                &grid,
                (px, py),
                goal,
                QuotaMode::SafeDetourD,
                &[],
                &none,
                &virt,
                &none,
            )
            .context("no local route")?;
            let next = plan.cells[1];
            let btn = if next.0 > px {
                Button::Right
            } else if next.0 < px {
                Button::Left
            } else if next.1 > py {
                Button::Down
            } else {
                Button::Up
            };
            let pre = client.frame_once()?;
            let id = tracker.begin(vec![btn], pre.seq, true);
            client.post_action(&[btn], "pp-bench", None)?;
            for _ in 0..200 {
                let q = client.queue_status()?;
                tracker.on_queue_status(&q);
                if q.queue_empty {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            // queue drained alone must not count as success
            if tracker.get(id).map(|t| t.state) == Some(TxState::Completed) {
                queue_drain_only_success += 1;
            }
            let mut post = client.frame_once()?;
            let mut tries = 0;
            while post.seq <= pre.seq && tries < 50 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                post = client.frame_once()?;
                tries += 1;
            }
            let d = frame_luma_delta(&luma_from_rgb(&pre.rgb), &luma_from_rgb(&post.rgb));
            tracker.on_post_frame(id, post.seq, d);
            steps += 1;
            if tracker.get(id).map(|t| t.state) == Some(TxState::Fault) {
                faults += 1;
                virt.insert(next);
                replans += 1;
            }
        }
        Ok(())
    })();
    if let Err(e) = &res {
        r.notes.push(format!("bridge error: {e:#}"));
    }
    m(&mut r, "goal_reached", reached as u8 as f64);
    m(&mut r, "steps", steps as f64);
    m(&mut r, "faults_from_invisible_wall", faults as f64);
    m(&mut r, "replans", replans as f64);
    m(
        &mut r,
        "queue_drain_only_successes",
        queue_drain_only_success as f64,
    );
    m(
        &mut r,
        "buttons_received_by_server",
        srv.received_buttons().len() as f64,
    );
    r.notes.push("loopback MOCK of server/app.py endpoints (no emulator): validates wire contract, tracking and invisible-wall recovery, not game logic".into());
    let ok = res.is_ok()
        && reached
        && faults >= 1
        && replans >= 1
        && queue_drain_only_success == 0
        && steps <= 20;
    finish(r, ok)
}

// ============================================================================ G5 overlay
pub fn suite_overlay_ux(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G5", "overlay_ux");
    let configs: Vec<Vec<Monitor>> = vec![
        vec![Monitor {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
            scale: 1.0,
        }],
        vec![
            Monitor {
                x: -1920,
                y: 0,
                w: 1920,
                h: 1080,
                scale: 1.0,
            },
            Monitor {
                x: 0,
                y: 0,
                w: 2560,
                h: 1440,
                scale: 1.5,
            },
        ],
        vec![
            Monitor {
                x: 0,
                y: -1080,
                w: 1920,
                h: 1080,
                scale: 1.25,
            },
            Monitor {
                x: 0,
                y: 0,
                w: 3840,
                h: 2160,
                scale: 1.5,
            },
        ],
    ];
    let (mut clipped, mut small, mut layouts) = (0i64, 0u32, 0u32);
    for mons in &configs {
        for mon in mons {
            for (dx, dy, w, h) in [
                (40, 40, 800, 600),
                (200, 100, 960, 640),
                (0, mon.h as i32 - 400, 700, 400),
            ] {
                let win = PxRect {
                    x: mon.x + dx,
                    y: mon.y + dy,
                    w,
                    h,
                };
                if let Some((l, mi)) = layout_dock(&win, mons) {
                    layouts += 1;
                    for b in [l.battle_btn, l.move_btn] {
                        clipped += clipped_px(&b, mons);
                        if (b.w as f32) < MIN_HITBOX_PX * mons[mi].scale - 0.01
                            || (b.h as f32) < MIN_HITBOX_PX * mons[mi].scale - 0.01
                        {
                            small += 1;
                        }
                    }
                    clipped += clipped_px(&l.dock, mons);
                }
            }
        }
    }
    // numbering flicker under +-0.004 jitter and 500ms occlusion
    let mut s = StickyNumberer::new(StickyConfig::default());
    let mut rng = Rng::new(c.seed);
    let base: Vec<Rect> = (0..6)
        .map(|i| Rect::new(0.1, 0.1 + 0.13 * i as f32, 0.6, 0.09))
        .collect();
    let mk = |rects: &[Rect]| -> Vec<RegionIn> {
        rects
            .iter()
            .map(|&rect| RegionIn {
                rect,
                is_event: false,
            })
            .collect()
    };
    let first = s.update(
        &mk(&base),
        &FrameCtx {
            screen_key: "bag".into(),
            now_ms: 0,
            ..Default::default()
        },
    );
    let mut flicker = 0u32;
    for f in 1..=200i64 {
        let jit: Vec<Rect> = base
            .iter()
            .map(|b| Rect::new(b.x, b.y + (rng.f32() - 0.5) * 0.008, b.w, b.h))
            .collect();
        let regs = if f % 50 == 0 { mk(&jit[..5]) } else { mk(&jit) }; // brief occlusion of the last row
        let out = s.update(
            &regs,
            &FrameCtx {
                screen_key: "bag".into(),
                now_ms: f * 16,
                ..Default::default()
            },
        );
        for (i, n) in out.iter().enumerate() {
            if *n != first[i] {
                flicker += 1;
            }
        }
    }
    // IME + F12
    let mut oc = OverlayController::default();
    oc.ime_composing = true;
    let ime_misfires = ["Escape", "Enter"]
        .iter()
        .filter(|k| oc.handle_key(k))
        .count();
    let t0 = std::time::Instant::now();
    let in_budget = oc.emergency_blackout(0);
    let f12_us = t0.elapsed().as_micros() as u64;
    let in_budget2 = oc.emergency_blackout(f12_us);
    m(&mut r, "layouts_checked", layouts as f64);
    m(&mut r, "min_hitbox_px", MIN_HITBOX_PX as f64);
    m(&mut r, "clipped_pixels", clipped as f64);
    m(&mut r, "hitbox_violations", small as f64);
    m(&mut r, "numbering_flicker_events", flicker as f64);
    m(&mut r, "ime_misfires", ime_misfires as f64);
    m(&mut r, "f12_software_latency_us", f12_us as f64);
    th(&mut r, "f12_software_latency_us", "<= 16600");
    r.notes.push("software-path measurements only: real multi-monitor Win32 windowing, IME and screen-to-photon F12 latency were not measured".into());
    finish(
        r,
        layouts > 0
            && clipped == 0
            && small == 0
            && flicker == 0
            && ime_misfires == 0
            && in_budget
            && in_budget2,
    )
}

// ============================================================================ G6 vram model + RX 6600 Vulkan hardware stress
pub fn suite_vram(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G6", "vram_wddm_contract");
    let book = CostBook::design_midpoint();
    let rx6600 = DeviceBudget {
        driver_free_mb: 7600.0,
        os_budget_free_mb: 7400.0,
        pool_idle_mb: 0.0,
    };
    let residency = plan_residency(&book, &rx6600);
    let tight_ok = plan_residency(
        &book,
        &DeviceBudget {
            driver_free_mb: 3000.0,
            os_budget_free_mb: 3000.0,
            pool_idle_mb: 0.0,
        },
    ) == Residency::SplitBatches;
    let pinned_ok = stage_pinned_lock_ok(31.9) && !stage_pinned_lock_ok(33.0);
    let accel_ok = accel_check(&[1.0, 2.0], &[1.0, 2.0], 1e-6)
        && !accel_check(&[1.0, 2.0], &[1.0, f32::NAN], 1e-6);

    m(&mut r, "design_total_mb", book.total_mb());
    m(&mut r, "available_mb", rx6600.available_mb());
    m(&mut r, "tight_budget_splits_batches", tight_ok as u8 as f64);
    m(
        &mut r,
        "stage_pinned_lock_threshold_ok",
        pinned_ok as u8 as f64,
    );
    m(&mut r, "accel_check_ok", accel_ok as u8 as f64);

    let models_dir = c.custom_root.join("models");
    let bank_path = c.custom_root.join("shards").join("poke_bank.gdt1");
    let (dev, gpu_label) = pp_model::select_best_device();
    let has_models = [
        "poke_vision_student.safetensors",
        "gemma_dense_poke_ui_head.safetensors",
        "raon_vision_bridge.safetensors",
        "raon_gemma_metric_head.safetensors",
        "raon_text_tap_student.safetensors",
    ]
    .iter()
    .all(|f| models_dir.join(f).exists())
        && bank_path.exists();

    let mut hw_ok = false;
    if has_models && !gpu_label.ends_with("Cpu") {
        let hw_res: Result<(u32, u32, u32, f64, f64, f64)> = (|| {
            let bank = gdt1_from_bytes(&std::fs::read(&bank_path)?)?;
            let bank_vecs: Vec<Vec<f32>> = bank.entries.iter().map(|e| e.vec_f32.clone()).collect();
            let bank_rows: Vec<&[f32]> =
                bank.entries.iter().map(|e| e.vec_f32.as_slice()).collect();
            let vision_student = pp_model::GpuPokeVisionStudent::load_safetensors(
                &models_dir.join("poke_vision_student.safetensors"),
                &dev,
            )?;
            let dense_gpu = pp_model::GpuDensePatchHead::load_safetensors(
                &models_dir.join("gemma_dense_poke_ui_head.safetensors"),
                &bank_vecs,
                &dev,
            )?;
            let vision_bridge = pp_model::GpuRaonVisionBridge::load_safetensors(
                &models_dir.join("raon_vision_bridge.safetensors"),
                &dev,
            )?;
            let metric_gpu = pp_model::GpuMetricHead::load_safetensors(
                &models_dir.join("raon_gemma_metric_head.safetensors"),
                &dev,
            )?;
            let tap_student = pp_model::GpuTextTapStudent::load_safetensors(
                &models_dir.join("raon_text_tap_student.safetensors"),
                &dev,
            )?;

            let dense_cpu = GemmaDensePatchHeadPokeUi::load_safetensors(
                &models_dir.join("gemma_dense_poke_ui_head.safetensors"),
            )?;
            let metric_cpu = RaonGemmaMetricHead::load_safetensors(
                CpuBackend,
                &models_dir.join("raon_gemma_metric_head.safetensors"),
            )?;

            let mut wd_triggers = 0u32;
            let mut non_finite = 0u32;
            let mut min_cos = 1.0f64;
            let t0 = std::time::Instant::now();
            for turn in 0..60u32 {
                let mut rgb = vec![0u8; 168 * 112 * 3];
                for (i, b) in rgb.iter_mut().enumerate() {
                    *b = ((i as u32 + turn * 37) % 251) as u8;
                }
                let taps_gpu = vision_student.extract_taps_tensor(&rgb, 168, 112)?;
                let (dout, _) = dense_gpu.forward_and_score_tensor(&taps_gpu, (4, 6))?;
                if dout.watchdog_triggered {
                    wd_triggers += 1;
                }
                let mut feat = vec![0.0f32; 2048];
                feat[(turn as usize * 17) % 2048] = 1.0;
                feat[(turn as usize * 53 + 7) % 2048] = 0.5;
                let tap_gpu = tap_student.embed_tensor(&feat)?;
                let fused_gpu =
                    vision_bridge.fuse_tensor(&tap_gpu, &dout.pooled_768, &dout.pooled_768)?;
                let q = metric_gpu.embed_tensor(&fused_gpu)?;
                let q_row = [q.as_slice()];
                let mat = BatchDotMatrix::compute(&q_row, &bank_rows, Some(&dev));
                if !q.iter().all(|v| v.is_finite()) || !mat.vals.iter().all(|v| v.is_finite()) {
                    non_finite += 1;
                }
                if turn % 20 == 0 {
                    let taps_cpu: Vec<f32> = taps_gpu.flatten_all()?.to_vec1()?;
                    let fused_cpu: Vec<f32> = fused_gpu.squeeze(0)?.to_vec1()?;
                    let cdout = dense_cpu.forward_masked(&taps_cpu, (4, 6), &[])?;
                    let cq = metric_cpu.embed(&fused_cpu)?;
                    min_cos = min_cos
                        .min(cosine(&dout.pooled_768, &cdout.pooled_768))
                        .min(cosine(&q, &cq));
                }
            }
            let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
            Ok((
                60,
                wd_triggers,
                non_finite,
                min_cos,
                total_ms,
                total_ms / 60.0,
            ))
        })();
        match hw_res {
            Ok((turns, wd, nf, min_cos, total_ms, mean_ms)) => {
                m(&mut r, "measured_on_hardware", 1.0);
                m(&mut r, "simulated_swaps_60_turns", 0.0);
                m(&mut r, "hw_turns_completed", turns as f64);
                m(&mut r, "hw_watchdog_triggers", wd as f64);
                m(&mut r, "hw_non_finite", nf as f64);
                m(&mut r, "hw_gpu_cpu_min_cos", min_cos);
                m(&mut r, "hw_total_ms", total_ms);
                m(&mut r, "hw_mean_turn_ms", mean_ms);
                r.notes.push(format!("HARDWARE VERIFIED on {gpu_label}: 5 clean-room F32 models co-resident for 60 turns, 0 swaps, gpu_cpu_min_cos={min_cos:.8}, mean={mean_ms:.2}ms/turn"));
                hw_ok = turns == 60 && wd == 0 && nf == 0 && min_cos >= 0.99999;
            }
            Err(e) => {
                m(&mut r, "measured_on_hardware", 0.0);
                r.notes
                    .push(format!("hardware stress failed on {gpu_label}: {e:#}"));
            }
        }
    } else {
        let swaps = if residency == Residency::CoResident {
            0
        } else {
            60
        };
        m(&mut r, "simulated_swaps_60_turns", swaps as f64);
        m(&mut r, "measured_on_hardware", 0.0);
        r.notes.push(format!(
            "CONTRACT-ONLY ({gpu_label}): models or GPU unavailable"
        ));
        hw_ok = residency == Residency::CoResident && swaps == 0;
    }
    finish(
        r,
        residency == Residency::CoResident && tight_ok && pinned_ok && accel_ok && hw_ok,
    )
}

// ============================================================================ G7 stage canary
//
// Static parity gate (Phase 5.5). The fixtures are the only place where a
// stage tag is allowed; the router they exercise stays domain-neutral. A flip
// in `topology_route_flip_count` or `row_mask_flip_count` blocks the freeze.
fn canary_signal(v: &Value, key: &str) -> bool {
    v.get(key).and_then(|x| x.as_bool()).unwrap_or(false)
}

pub fn suite_stage_canary(c: &BenchCtx) -> GateReport {
    let mut r = start(c, "POKE-G7", "stage_canary");
    let dir = c.custom_root.join("fixtures").join("stage_canaries");
    let manifest_path = dir.join("manifest.json");
    let manifest: Value = match std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
    {
        Some(v) => v,
        None => {
            r.notes.push(format!(
                "cannot read stage-canary manifest {}",
                manifest_path.display()
            ));
            return finish(r, false);
        }
    };
    let required: Vec<String> = manifest["required_stages"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let mut stages_seen: BTreeSet<String> = BTreeSet::new();
    let mut total = 0usize;
    let mut route_flips = 0usize;
    let mut mask_flips = 0usize;
    let mut bad_files = 0usize;
    for f in manifest["files"].as_array().cloned().unwrap_or_default() {
        let Some(name) = f.as_str() else {
            bad_files += 1;
            continue;
        };
        let path = dir.join(name);
        let doc: Value = match std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
        {
            Some(v) => v,
            None => {
                bad_files += 1;
                r.notes.push(format!("missing/invalid canary file {name}"));
                continue;
            }
        };
        let stage = doc["stage"].as_str().unwrap_or("").to_string();
        if !stage.is_empty() {
            stages_seen.insert(stage.clone());
        }
        for fx in doc["fixtures"].as_array().into_iter().flatten() {
            total += 1;
            let id = fx["id"].as_str().unwrap_or("<no-id>");
            let sig = &fx["signals"];
            let s = NavSituationSignals {
                in_battle: canary_signal(sig, "in_battle"),
                ram_dialog: canary_signal(sig, "ram_dialog"),
                transition_settle: canary_signal(sig, "transition_settle"),
                visual_ui_only: canary_signal(sig, "visual_ui_only"),
                indoor: canary_signal(sig, "indoor"),
                multi_floor_warp: canary_signal(sig, "multi_floor_warp"),
                puzzle_or_switch: canary_signal(sig, "puzzle_or_switch"),
                patrolling_npc: canary_signal(sig, "patrolling_npc"),
                service_counter: canary_signal(sig, "service_counter"),
                service_demand: canary_signal(sig, "service_demand"),
                stall_recovery: canary_signal(sig, "stall_recovery"),
            };
            let actual = route_nav_situation(&s);
            let expected = fx["expected_topology"].as_str().unwrap_or("");
            if actual.as_str() != expected {
                route_flips += 1;
                r.notes.push(format!(
                    "route flip {stage}/{id}: expected {expected}, got {}",
                    actual.as_str()
                ));
            }
            let mask: Vec<bool> = fx["expected_row_mask"]
                .as_array()
                .map(|a| a.iter().map(|x| x.as_bool().unwrap_or(false)).collect())
                .unwrap_or_default();
            if mask != actual.row_mask().to_vec() {
                mask_flips += 1;
                r.notes.push(format!(
                    "row-mask flip {stage}/{id}: expected {mask:?}, got {:?}",
                    actual.row_mask()
                ));
            }
        }
    }
    let missing = required
        .iter()
        .filter(|s| !stages_seen.contains(*s))
        .count();
    m(&mut r, "fixtures_total", total as f64);
    m(&mut r, "stages_covered", stages_seen.len() as f64);
    m(&mut r, "required_stages_missing", missing as f64);
    m(&mut r, "bad_canary_files", bad_files as f64);
    m(&mut r, "topology_route_flip_count", route_flips as f64);
    m(&mut r, "row_mask_flip_count", mask_flips as f64);
    th(&mut r, "topology_route_flip_count", "== 0");
    th(&mut r, "row_mask_flip_count", "== 0");
    th(&mut r, "required_stages_missing", "== 0");
    th(&mut r, "bad_canary_files", "== 0");
    r.notes.push(
        "static router parity only; ui_proto/sds_top1/jev_yes_no/indoor_abstain flips remain a pre-freeze requirement".into(),
    );
    let ok = route_flips == 0
        && mask_flips == 0
        && missing == 0
        && bad_files == 0
        && !required.is_empty()
        && total >= required.len() * 3;
    finish(r, ok)
}

// ============================================================================ dispatcher
pub const SUITES: [&str; 12] = [
    "audit",
    "core-det",
    "vision-parity",
    "battle-ruleset",
    "nav-macro",
    "shop-econ-softlock",
    "pathfinding-mini",
    "original-bridge",
    "overlay-ux",
    "vram-wddm",
    "stage-canary",
    "all",
];

pub fn run_suite(name: &str, c: &BenchCtx) -> Result<Vec<GateReport>> {
    Ok(match name {
        "audit" => vec![suite_audit(c)],
        "core-det" => vec![suite_core_det(c)],
        "vision-parity" => vec![suite_vision_parity(c)],
        "battle-ruleset" => vec![suite_battle_ruleset(c)],
        "nav-macro" => vec![suite_nav_macro(c)],
        "shop-econ-softlock" => vec![suite_shop_econ(c)],
        "pathfinding-mini" => vec![suite_pathfinding_mini(c)],
        "original-bridge" => vec![suite_original_bridge(c)],
        "overlay-ux" => vec![suite_overlay_ux(c)],
        "vram-wddm" => vec![suite_vram(c)],
        "stage-canary" => vec![suite_stage_canary(c)],
        "all" => {
            let mut v = vec![];
            for s in SUITES.iter().filter(|s| **s != "all") {
                v.extend(run_suite(s, c)?);
            }
            v
        }
        other => anyhow::bail!("unknown suite '{other}' (known: {})", SUITES.join(", ")),
    })
}

pub fn write_reports(path: &Path, reports: &[GateReport]) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let json = if reports.len() == 1 {
        serde_json::to_string_pretty(&reports[0])?
    } else {
        let all_passed = reports.iter().all(|r| r.passed);
        let mut by_gate: BTreeMap<String, bool> = BTreeMap::new();
        for r in reports {
            let e = by_gate.entry(r.gate.clone()).or_insert(true);
            *e &= r.passed;
        }
        serde_json::to_string_pretty(
            &serde_json::json!({"schema": "gate-report-bundle/1", "all_passed": all_passed, "by_gate": by_gate, "reports": reports}),
        )?
    };
    std::fs::write(path, json)?;
    Ok(())
}
