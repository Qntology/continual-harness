//! `raon-pokepilot`: clean-room sidecar CLI (doctor / audit / synth-shards / bench / serve-bridge / replay).
//! Talks to the original Python server over loopback only; never links an emulator or reads ROM graphics.

mod cognitive;
mod dex_db;
mod ice_puzzle;
mod jev_vulkan;
mod macro_planner;
mod pilot;
mod red_data;
mod red_pilot;
mod red_world;
mod rotating_gate;
mod rotating_puzzle;
mod sds_nav;
mod situation_router;
mod world_nav;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use pp_bench::{run_suite, sha256_file, suite_audit, write_reports, BenchCtx};
use pp_bridge::*;
use pp_model::{GemmaDensePatchHeadPokeUi, RaonGemmaMetricHead};
use pp_nms::*;
use pp_shard::*;
use pp_types::*;
use pp_vision::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "raon-pokepilot", about = "Raon-PokePilot clean-room sidecar")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    Doctor {
        #[arg(long)]
        repo: PathBuf,
    },
    Audit {
        #[arg(long)]
        repo: PathBuf,
    },
    SynthShards {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "diag")]
        split: String,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        release_seal: bool,
    },
    Bench {
        #[arg(long, default_value = "all")]
        suite: String,
        #[arg(long, default_value = "diag")]
        split: String,
        #[arg(long)]
        seed: Option<u64>,
        #[arg(long)]
        release_seal: bool,
        #[arg(long)]
        parity_dir: Option<PathBuf>,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    ServeBridge {
        #[arg(long)]
        mock: bool,
        #[arg(long, default_value = "http://127.0.0.1:8000")]
        url: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value = "red")]
        game: String,
        #[arg(long, default_value_t = 20)]
        max_steps: usize,
        #[arg(long)]
        trace: Option<PathBuf>,
        #[arg(long)]
        cognitive_url: Option<String>,
        #[arg(long, default_value = "jev-only")]
        vram_mode: String,
        #[arg(long, default_value = "zena")]
        jev_preset: String,
        #[arg(long)]
        raon_model_dir: Option<PathBuf>,
        #[arg(long, default_value = "off")]
        rag: String,
    },
    RedSplits {
        #[arg(long, default_value = "http://127.0.0.1:8000")]
        url: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        stage: Option<String>,
        /// Idle frames after loading a split; shifts the game's random numbers.
        #[arg(long, default_value_t = 0)]
        offset_frames: u32,
        /// Save the end state of a passed split where its manifest entry says.
        #[arg(long, default_value_t = false)]
        save_next: bool,
        /// Split manifest (default: PokemonRed-GBC/splits/red_splits.json).
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Report path (default: pokemon-red-rust/reports/red_rom_benchmark_report.json).
        #[arg(long)]
        out: Option<PathBuf>,
    },
    Track2Speedrun {
        #[arg(long, default_value = "http://127.0.0.1:8000")]
        url: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value = "0,7,19")]
        offsets: String,
        #[arg(long)]
        cognitive_url: Option<String>,
        #[arg(long, default_value = "jev-only")]
        vram_mode: String,
        #[arg(long, default_value = "zena")]
        jev_preset: String,
        #[arg(long)]
        raon_model_dir: Option<PathBuf>,
        #[arg(long, default_value = "off")]
        rag: String,
    },
    FullGame {
        #[arg(long, default_value = "http://127.0.0.1:8000")]
        url: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        cognitive_url: Option<String>,
        #[arg(long, default_value_t = 50000)]
        max_iters: usize,
        #[arg(long, default_value = "jev-only")]
        vram_mode: String,
        #[arg(long, default_value = "zena")]
        jev_preset: String,
        #[arg(long)]
        raon_model_dir: Option<PathBuf>,
        #[arg(long, default_value = "on")]
        rag: String,
    },
    StageRun {
        #[arg(long, default_value = "http://127.0.0.1:8000")]
        url: String,
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value = "stage_02")]
        stage_name: String,
        #[arg(long)]
        load_state: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset_frames: u32,
        #[arg(long)]
        target_badges: Option<u32>,
        #[arg(long)]
        target_champion: bool,
        #[arg(long)]
        save_next_state: Option<String>,
        #[arg(long)]
        report_out: Option<PathBuf>,
        #[arg(long, default_value_t = 25000)]
        max_iters: usize,
        #[arg(long)]
        cognitive_url: Option<String>,
        #[arg(long, default_value = "jev-only")]
        vram_mode: String,
        #[arg(long, default_value = "zena")]
        jev_preset: String,
        #[arg(long)]
        raon_model_dir: Option<PathBuf>,
        #[arg(long, default_value = "off")]
        rag: String,
    },
    JevVerify {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value = "jev-only")]
        vram_mode: String,
        #[arg(long, default_value = "zena")]
        jev_preset: String,
        #[arg(long)]
        raon_model_dir: Option<PathBuf>,
        #[arg(long, default_value_t = 12)]
        limit: usize,
    },
    JevExtract {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value = "jev-only")]
        vram_mode: String,
        #[arg(long, default_value = "zena")]
        jev_preset: String,
        #[arg(long)]
        raon_model_dir: Option<PathBuf>,
    },
    JevServe {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value_t = 8765)]
        port: u16,
        #[arg(long, default_value = "jev-only")]
        vram_mode: String,
        #[arg(long, default_value = "zena")]
        jev_preset: String,
        #[arg(long)]
        raon_model_dir: Option<PathBuf>,
        #[arg(long, default_value = "off")]
        rag: String,
    },
    Replay {
        #[arg(long)]
        trace: PathBuf,
    },
}

fn parse_split(s: &str) -> Result<SplitKind> {
    Ok(match s {
        "diag" => SplitKind::Diag,
        "holdout" => SplitKind::Holdout,
        o => bail!("unknown split '{o}'"),
    })
}

fn guard(split: &str, seed: Option<u64>, seal: bool) -> Result<(SplitKind, u64)> {
    let sp = parse_split(split)?;
    let seed = seed.unwrap_or(if sp == SplitKind::Holdout {
        UI_NN_HOLDOUT_SEED
    } else {
        UI_NN_DIAG_SEED
    });
    enforce_split_seed_guard(sp, seed, seal)?;
    Ok((sp, seed))
}

fn ctx_for(repo: &Path, split: SplitKind, seed: u64, seal: bool) -> BenchCtx {
    let mut c = BenchCtx::from_manifest_dir(split, seed, seal);
    c.repo_root = repo.to_path_buf();
    c.custom_root = repo.join("pokemon-red-rust");
    c
}

fn row(ok: Option<bool>, name: &str, detail: &str) -> bool {
    let tag = match ok {
        Some(true) => "PASS",
        Some(false) => "FAIL",
        None => "WARN",
    };
    println!("{tag}  {name:<28} {detail}");
    ok != Some(false)
}

fn doctor(repo: &Path) -> Result<i32> {
    let mut all = true;
    all &= row(
        Some(repo.join("server").join("app.py").exists()),
        "repo/server/app.py",
        &repo.display().to_string(),
    );
    let rom = repo.join("rom.gba");
    match std::fs::read(&rom) {
        Ok(b) => {
            let hdr_ok = b.len() >= 0xB0 && &b[0xAC..0xB0] == [b'B', b'P', b'E', b'E'].as_slice();
            all &= row(
                Some(b.len() == 16 * 1024 * 1024 && hdr_ok),
                "rom.gba",
                &format!(
                    "{} B, game code {:?}, sha256 {}",
                    b.len(),
                    String::from_utf8_lossy(&b[0xAC..0xB0]),
                    pp_bench::sha256_hex(&b)
                ),
            );
        }
        Err(_) => {
            row(
                None,
                "rom.gba",
                "not present (only needed by the Python server)",
            );
        }
    }
    let models = repo.join("pokemon-red-rust").join("models");
    let (dev, gpu_label) = pp_model::select_best_device();
    for (name, expect) in [
        ("raon_gemma_metric_head.safetensors", Some(6_511_624usize)),
        ("gemma_dense_poke_ui_head.safetensors", Some(5_913_600usize)),
        ("poke_vision_student.safetensors", None),
        ("raon_vision_bridge.safetensors", None),
        ("raon_text_tap_student.safetensors", None),
    ] {
        let p = models.join(name);
        if !p.exists() {
            row(None, name, "not trained yet");
            continue;
        }
        let res: Result<String> = (|| {
            let n_tensors = validate_safetensors_f32_only(&p)?;
            if name.starts_with("raon_gemma_metric_head") {
                let n =
                    RaonGemmaMetricHead::load_safetensors(pp_model::CpuBackend, &p)?.param_count();
                if let Some(exp) = expect {
                    if n != exp {
                        bail!("param_count {n} != expected {exp}");
                    }
                }
                Ok(format!("F32-only, {n} params ({n_tensors} tensors)"))
            } else if name.starts_with("gemma_dense") {
                let n = GemmaDensePatchHeadPokeUi::load_safetensors(&p)?.param_count;
                if let Some(exp) = expect {
                    if n != exp {
                        bail!("param_count {n} != expected {exp}");
                    }
                }
                Ok(format!("F32-only, {n} params ({n_tensors} tensors)"))
            } else if name.starts_with("poke_vision_student") {
                let _ = pp_model::GpuPokeVisionStudent::load_safetensors(&p, &dev)?;
                Ok(format!("F32-only, {n_tensors} tensors (GPU load OK)"))
            } else if name.starts_with("raon_vision_bridge") {
                let _ = pp_model::GpuRaonVisionBridge::load_safetensors(&p, &dev)?;
                Ok(format!("F32-only, {n_tensors} tensors (GPU load OK)"))
            } else {
                let _ = pp_model::GpuTextTapStudent::load_safetensors(&p, &dev)?;
                Ok(format!("F32-only, {n_tensors} tensors (GPU load OK)"))
            }
        })();
        match res {
            Ok(msg) => all &= row(Some(true), name, &msg),
            Err(e) => all &= row(Some(false), name, &format!("{e:#}")),
        }
    }
    let bank = repo
        .join("pokemon-red-rust")
        .join("shards")
        .join("poke_bank.gdt1");
    match std::fs::read(&bank)
        .ok()
        .and_then(|b| gdt1_from_bytes(&b).ok())
    {
        Some(b) => {
            all &= row(
                Some(!b.entries.is_empty()),
                "poke_bank.gdt1",
                &format!("{} entries, dim {}", b.entries.len(), b.dim),
            );
        }
        None => {
            row(None, "poke_bank.gdt1", "missing/unreadable");
        }
    }
    row(
        Some(!gpu_label.ends_with("Cpu")),
        "candle-rocm-vulkan GPU",
        &gpu_label,
    );
    let a = suite_audit(&ctx_for(repo, SplitKind::Diag, UI_NN_DIAG_SEED, false));
    all &= row(Some(a.passed), "POKE-G1 audit", &format!("{:?}", a.metrics));
    Ok(if all { 0 } else { 1 })
}

const GOAL: (u32, u32) = (8, 4);

fn next_button(plan: &PathPlan, pos: (u32, u32)) -> Button {
    let next = plan.cells[1];
    if next.0 > pos.0 {
        Button::Right
    } else if next.0 < pos.0 {
        Button::Left
    } else if next.1 > pos.1 {
        Button::Down
    } else {
        Button::Up
    }
}

fn plan_for(pos: (u32, u32), virt: &HashSet<(u32, u32)>) -> Option<PathPlan> {
    let grid = TileGrid::new(10, 9);
    let none: HashSet<(u32, u32)> = HashSet::new();
    local_astar(
        &grid,
        pos,
        GOAL,
        QuotaMode::SafeDetourD,
        &[],
        &none,
        virt,
        &none,
    )
}

fn serve_bridge(mock: bool, game: &str, max_steps: usize, trace: Option<PathBuf>) -> Result<i32> {
    if !mock {
        bail!("only --mock is supported in this build (the live server needs the original Python app + emulator)");
    }
    let title = match game {
        "red" => GameTitle::Red,
        "emerald" => GameTitle::Emerald,
        o => bail!("unknown game '{o}'"),
    };
    let srv = MockServer::start(title);
    let client = ContinualHarnessClient::new(&srv.addr, title);
    let mut tracker = ActionTransactionTracker::new();
    let mut virt: HashSet<(u32, u32)> = HashSet::new();
    let mut rec = match &trace {
        Some(p) => Some(TraceRecorder::create(p)?),
        None => None,
    };
    let (mut steps, mut faults, mut reached) = (0u32, 0u32, false);
    for _ in 0..max_steps {
        let st = client.mcp_get_game_state()?;
        let pos = (
            st["player"]["position"]["x"].as_u64().context("x")? as u32,
            st["player"]["position"]["y"].as_u64().context("y")? as u32,
        );
        if pos == GOAL {
            reached = true;
            break;
        }
        let plan = plan_for(pos, &virt).context("no local route")?;
        let btn = next_button(&plan, pos);
        let next = plan.cells[1];
        let pre = client.frame_once()?;
        let id = tracker.begin(vec![btn], pre.seq, true);
        client.post_action(&[btn], "raon-pokepilot", None)?;
        for _ in 0..200 {
            let q = client.queue_status()?;
            tracker.on_queue_status(&q);
            if q.queue_empty {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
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
        let faulted = tracker.get(id).map(|t| t.state) == Some(TxState::Fault);
        let mut survivors = vec![format!("pos:{},{}", pos.0, pos.1)];
        survivors.extend({
            let mut v: Vec<_> = virt
                .iter()
                .map(|c| format!("virt:{},{}", c.0, c.1))
                .collect();
            v.sort();
            v
        });
        if let Some(r) = rec.as_mut() {
            r.record(&TraceRecord {
                run_id: "mock".into(),
                scenario_id: format!("mock_{game}"),
                frame_seq: steps as u64,
                survivors,
                selected_plan: Some(serde_json::json!({"label": format!("{btn:?}")})),
                nms_mode: "local_astar".into(),
                resolved_plane: "deterministic".into(),
                action_generation: steps as u64,
                micro_steps: vec![format!("{btn:?}")],
                error: if faulted {
                    Some("fault: invisible wall".into())
                } else {
                    None
                },
                ..Default::default()
            })?;
        }
        steps += 1;
        if faulted {
            faults += 1;
            virt.insert(next);
        }
    }
    let n = match rec {
        Some(r) => r.finish()?,
        None => 0,
    };
    println!("serve-bridge(mock,{game}): steps={steps} faults={faults} goal_reached={reached} trace_records={n}");
    Ok(if reached { 0 } else { 1 })
}

fn replay(trace: &Path) -> Result<i32> {
    let recs = read_trace(trace)?;
    if recs.is_empty() {
        bail!("empty trace");
    }
    let diffs = replay_decisions(&recs, |r| {
        let mut pos = None;
        let mut virt = HashSet::new();
        for s in &r.survivors {
            let parse = |v: &str| -> Option<(u32, u32)> {
                let (a, b) = v.split_once(',')?;
                Some((a.parse().ok()?, b.parse().ok()?))
            };
            if let Some(v) = s.strip_prefix("pos:") {
                pos = parse(v);
            } else if let Some(v) = s.strip_prefix("virt:") {
                if let Some(c) = parse(v) {
                    virt.insert(c);
                }
            }
        }
        let pos = pos?;
        let plan = plan_for(pos, &virt)?;
        Some(format!("{:?}", next_button(&plan, pos)))
    });
    println!("replay: {} records, {} diffs", recs.len(), diffs.len());
    Ok(if diffs.is_empty() { 0 } else { 1 })
}

fn synth_shards(out: &Path, split: &str, seed: Option<u64>, seal: bool) -> Result<i32> {
    let (_sp, seed) = guard(split, seed, seal)?;
    std::fs::create_dir_all(out)?;
    let mut s = seed | 1;
    let mut rnd = move || {
        s ^= s >> 12;
        s ^= s << 25;
        s ^= s >> 27;
        (s.wrapping_mul(0x2545F4914F6CDD1D) >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    };
    let entries = (0..8u8)
        .map(|i| Gdt1Entry {
            role_id: i % 5,
            mode_group: i,
            bank_cohesion_f32: 0.5,
            key_hash: 0x100 + i as u64,
            vec_f32: unit_64(&(0..768).map(|_| rnd()).collect::<Vec<_>>()),
        })
        .collect();
    let bank = Gdt1Bank { dim: 768, entries };
    std::fs::write(out.join("synth_bank.gdt1"), gdt1_to_bytes(&bank)?)?;
    println!(
        "synth-shards: wrote synth_bank.gdt1 (seed {seed}) to {}",
        out.display()
    );
    Ok(0)
}

fn parse_vram_mode(s: &str) -> Result<pilot::VramMode> {
    match s.to_ascii_lowercase().as_str() {
        "jev-only" | "jev_only" | "jev" => Ok(pilot::VramMode::JevOnly),
        "co-resident" | "co_resident" | "coresident" => Ok(pilot::VramMode::CoResident),
        o => bail!("unknown --vram-mode '{o}' (expected jev-only or co-resident)"),
    }
}

fn run() -> Result<i32> {
    match Cli::parse().cmd {
        Cmd::Doctor { repo } => doctor(&repo),
        Cmd::Audit { repo } => {
            let r = suite_audit(&ctx_for(&repo, SplitKind::Diag, UI_NN_DIAG_SEED, false));
            println!("{}", serde_json::to_string_pretty(&r)?);
            Ok(if r.passed { 0 } else { 1 })
        }
        Cmd::SynthShards {
            out,
            split,
            seed,
            release_seal,
        } => synth_shards(&out, &split, seed, release_seal),
        Cmd::Bench {
            suite,
            split,
            seed,
            release_seal,
            parity_dir,
            output,
        } => {
            let (sp, seed) = guard(&split, seed, release_seal)?;
            let mut c = BenchCtx::from_manifest_dir(sp, seed, release_seal);
            c.parity_dir = parity_dir;
            let reports = run_suite(&suite, &c)?;
            for r in &reports {
                println!(
                    "{} {:<34} {}",
                    r.gate,
                    r.scenario,
                    if r.passed { "PASS" } else { "FAIL" }
                );
            }
            if let Some(o) = output {
                write_reports(&o, &reports)?;
            }
            Ok(if reports.iter().all(|r| r.passed) {
                0
            } else {
                1
            })
        }
        Cmd::ServeBridge {
            mock,
            url,
            repo,
            game,
            max_steps,
            trace,
            cognitive_url,
            vram_mode,
            jev_preset,
            raon_model_dir,
            rag,
        } => {
            if mock {
                serve_bridge(mock, &game, max_steps, trace)
            } else {
                pilot::run_live_bridge(
                    &url,
                    &repo,
                    max_steps,
                    trace.as_deref(),
                    cognitive_url,
                    parse_vram_mode(&vram_mode)?,
                    &jev_preset,
                    rag == "on",
                    raon_model_dir.as_deref(),
                )
            }
        }
        Cmd::RedSplits { url, repo, stage, offset_frames, save_next, manifest, out } => {
            pilot::run_red_splits(&url, &repo, stage.as_deref(), offset_frames, save_next, manifest, out)
        }
        Cmd::Track2Speedrun {
            url,
            repo,
            offsets,
            cognitive_url,
            vram_mode,
            jev_preset,
            raon_model_dir,
            rag,
        } => {
            let offs: Vec<u32> = offsets
                .split(',')
                .filter_map(|s| s.trim().parse().ok())
                .collect();
            pilot::run_track2_speedrun(
                &url,
                &repo,
                &offs,
                cognitive_url,
                parse_vram_mode(&vram_mode)?,
                &jev_preset,
                rag == "on",
                raon_model_dir.as_deref(),
            )
        }
        Cmd::FullGame {
            url,
            repo,
            cognitive_url,
            max_iters,
            vram_mode,
            jev_preset,
            raon_model_dir,
            rag,
        } => pilot::run_live_bridge(
            &url,
            &repo,
            max_iters,
            None,
            cognitive_url,
            parse_vram_mode(&vram_mode)?,
            &jev_preset,
            rag == "on",
            raon_model_dir.as_deref(),
        ),
        Cmd::StageRun {
            url,
            repo,
            stage_name,
            load_state,
            offset_frames,
            target_badges,
            target_champion,
            save_next_state,
            report_out,
            max_iters,
            cognitive_url,
            vram_mode,
            jev_preset,
            raon_model_dir,
            rag,
        } => pilot::run_stage(
            &url,
            &repo,
            &stage_name,
            load_state.as_deref(),
            offset_frames,
            target_badges,
            target_champion,
            save_next_state.as_deref(),
            report_out.as_deref(),
            max_iters,
            cognitive_url,
            parse_vram_mode(&vram_mode)?,
            &jev_preset,
            rag == "on",
            raon_model_dir.as_deref(),
        ),
        Cmd::JevVerify {
            repo,
            vram_mode,
            jev_preset,
            raon_model_dir,
            limit,
        } => pilot::run_jev_verify(
            &repo,
            parse_vram_mode(&vram_mode)?,
            &jev_preset,
            raon_model_dir.as_deref(),
            limit,
        ),
        Cmd::JevExtract {
            repo,
            vram_mode,
            jev_preset,
            raon_model_dir,
        } => pilot::run_jev_extract(
            &repo,
            parse_vram_mode(&vram_mode)?,
            &jev_preset,
            raon_model_dir.as_deref(),
        ),
        Cmd::JevServe {
            repo,
            port,
            vram_mode,
            jev_preset,
            raon_model_dir,
            rag,
        } => pilot::run_jev_serve(
            &repo,
            port,
            parse_vram_mode(&vram_mode)?,
            &jev_preset,
            rag == "on",
            raon_model_dir.as_deref(),
        ),
        Cmd::Replay { trace } => replay(&trace),
    }
}

fn main() {
    let _ = sha256_file; // keep the helper linked for doctor output extensions
    match run() {
        Ok(c) => std::process::exit(c),
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(2);
        }
    }
}
