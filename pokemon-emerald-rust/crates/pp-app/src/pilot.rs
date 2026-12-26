//! Genuine Model + Batch Vision/Language NMS Driven Autonomous Rust Pilot.
//!
//! Architecture (100% clean-room, zero hardcoded coordinates, zero quest scripts):
//!   1. `GpuDensePatchHead` + `score_patches_bank_neutral` + `run_patch_arena` (RX 6600 Vulkan) -> UI Screen & Target
//!   2. `GpuTextTapStudent` (distilled from `KRAFTON/Raon-1-nano`) -> `GpuMetricHead` -> `BatchDotMatrix` +
//!      `semantic_nms_batched` / `lazy_sparse_dag_cosine_nms` -> BATTLE & MOVE `ActionSlotPlan`s
//!   3. `DualButtonFsm` + `ReflexCompiler` + `pp-nms::tactical` (`double_center` + `exclusive_assign_by_score`)
//!   4. `DynamicWorldGraph` + Ego-Corridor Local A* + `DeadEndMark` + `DELTA_MOVE_TOL` (0.002) post-verification

use crate::cognitive::CognitiveManager;
use crate::dex_db::{parse_ptype as dex_parse_ptype, Gen3DexDb, ItemKind, MoveTarget};
use crate::battle_tactics::{self, HitMemory};
use crate::foe_plate::{self, FoePlate, MoveMemory, MoveOption};
use crate::jev_vulkan::RaonVulkanJevEngine;
use crate::macro_planner::{MacroPlanner, PlayerCapabilities};
use crate::sds_nav::{BattleIntent, SdsBattleArbiter, SdsMenuArbiter};
use crate::world_nav::{
    astar_path_field, build_indoor_policy_prompt_from_vision, DynamicEdgeKind, DynamicWorldGraph,
    ExploreGoal, LiveMapData, ObjInfo, VisualSlamState,
};
use anyhow::{Context, Result};
use pp_bridge::ContinualHarnessClient;
use pp_model::{
    hash_obs_prompt_2048, select_best_device, GpuDensePatchHead, GpuIndoorPolicy, GpuJevStudent,
    GpuMetricHead, GpuPokeVisionStudent, GpuRaonVisionBridge, GpuTextTapStudent, GpuTileVisionNet,
    TileVisionGrid, DIM,
};
use pp_nms::{
    adaptive_tau_from_gram, double_center, effectiveness, exclusive_assign_by_score,
    lazy_sparse_dag_cosine_nms, run_patch_arena, score_patches_bank_neutral, semantic_nms_batched,
    BatchDotMatrix, NmsItem, PType,
};
use pp_runtime::{DualButtonFsm, ReflexCompiler, ReflexKey, TapCtx, TapOutcome};
use pp_shard::{gdt1_from_bytes, Gdt1Bank};
use pp_types::{
    ActionSlotPlan, Button, GameTitle, Polarity, Rect, ResolvedPlane, Ruleset, ScreenKind,
};
use pp_vision::{luma_from_rgb, surface_signature};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::time::Instant;

pub const CANONICAL_GYM1_MILESTONES: [&str; 27] = [
    "GAME_RUNNING",
    "PLAYER_NAME_SET",
    "INTRO_CUTSCENE_COMPLETE",
    "LITTLEROOT_TOWN",
    "PLAYER_HOUSE_ENTERED",
    "PLAYER_BEDROOM",
    "CLOCK_SET",
    "RIVAL_HOUSE",
    "RIVAL_BEDROOM",
    "ROUTE_101",
    "STARTER_CHOSEN",
    "BIRCH_LAB_VISITED",
    "OLDALE_TOWN",
    "ROUTE_103",
    "RIVAL_BATTLE_WON",
    "RECEIVED_POKEDEX",
    "ROUTE_102",
    "PETALBURG_CITY",
    "DAD_FIRST_MEETING",
    "GYM_EXPLANATION",
    "ROUTE_104_SOUTH",
    "PETALBURG_WOODS",
    "TEAM_AQUA_GRUNT_DEFEATED",
    "ROUTE_104_NORTH",
    "RUSTBORO_CITY",
    "RUSTBORO_GYM_ENTERED",
    "STONE_BADGE",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VramMode {
    JevOnly,
    CoResident,
}

pub struct PilotModels {
    pub device_label: String,
    pub vram_mode: VramMode,
    pub dense: GpuDensePatchHead,
    pub metric: GpuMetricHead,
    pub student: GpuTextTapStudent,
    pub bank: Gdt1Bank,
    pub proto_names: Vec<String>,
    pub vision_student: GpuPokeVisionStudent,
    pub vision_bridge: GpuRaonVisionBridge,
    pub dex: Gen3DexDb,
    pub jev_student: Option<GpuJevStudent>,
    pub native_jev: Option<RaonVulkanJevEngine>,
    pub indoor_policy: Option<GpuIndoorPolicy>,
    pub tile_vision: GpuTileVisionNet,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct VisionEval {
    pub proto_id: usize,
    pub proto_name: String,
    pub screen_family: &'static str,
    pub bottom_arena_family: &'static str,
    pub score: f32,
    pub margin: f32,
    pub surprisal_z: f32,
    pub pooled_768: Vec<f32>,
    pub arena_768: Vec<f32>,
    pub watchdog_triggered: bool,
    pub is_trap: bool,
    pub surface_sig: u64,
    pub mean_luma: f32,
    pub center_luma: f32,
    pub bottom_left_luma: f32,
    pub bottom_right_luma: f32,
    pub bottom_white_frac: f32,
    pub bottom_left_cool_frac: f32,
    pub upper_right_white_frac: f32,
    pub upper_text_frac: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrightEditorState {
    Main,
    WordGrid,
    Confirm,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ActionDecision {
    pub proto_id: usize,
    pub proto_name: String,
    pub score: f32,
    pub margin: f32,
    pub watchdog_triggered: bool,
}

#[derive(Debug, Clone)]
pub struct ObsCheckpoint {
    pub stage: String,
    pub tag: String,
    pub prompt: String,
    pub expected_proto: String,
    pub intent: String,
}

impl PilotModels {
    pub fn load(repo: &Path) -> Result<Self> {
        Self::load_with_opts(repo, VramMode::JevOnly, None, "zena", false, true)
    }

    pub fn load_with_opts(
        repo: &Path,
        vram_mode: VramMode,
        raon_model_dir: Option<&Path>,
        jev_preset: &str,
        rag: bool,
        enable_native_jev: bool,
    ) -> Result<Self> {
        let custom = repo.join("pokemon-emerald-rust");
        let default_raon = std::path::PathBuf::from(r"C:\Users\lp\.cache\raon-1-nano-local");
        let model_dir = raon_model_dir.unwrap_or(default_raon.as_path());
        let jev_head_path = custom.join("models").join("raon_jev_head.safetensors");
        let native_jev = if enable_native_jev
            && model_dir.join("config.json").exists()
            && jev_head_path.exists()
        {
            match RaonVulkanJevEngine::load(repo, model_dir, jev_preset, rag) {
                Ok(eng) => Some(eng),
                Err(e) => {
                    eprintln!("[JEV_VULKAN] load failed, falling back to GpuJevStudent: {e:#}");
                    None
                }
            }
        } else {
            None
        };

        let (gpu_dev, gpu_label) = if let Some(ref nj) = native_jev {
            (nj.device().clone(), nj.device_desc.clone())
        } else if vram_mode == VramMode::JevOnly {
            (candle_core::Device::Cpu, "Cpu(SharedJevClient)".to_string())
        } else {
            select_best_device()
        };
        let (aux_dev, aux_label) = match vram_mode {
            VramMode::JevOnly => (candle_core::Device::Cpu, "Cpu(JevOnly)".to_string()),
            VramMode::CoResident => (gpu_dev.clone(), gpu_label.clone()),
        };

        let bank_bytes = std::fs::read(custom.join("shards").join("poke_bank.gdt1"))
            .context("read poke_bank.gdt1")?;
        let bank = gdt1_from_bytes(&bank_bytes)?;
        let bank_vecs: Vec<Vec<f32>> = bank.entries.iter().map(|e| e.vec_f32.clone()).collect();
        let dense = GpuDensePatchHead::load_safetensors(
            &custom
                .join("models")
                .join("gemma_dense_poke_ui_head.safetensors"),
            &bank_vecs,
            &aux_dev,
        )?;
        let metric = GpuMetricHead::load_safetensors(
            &custom
                .join("models")
                .join("raon_gemma_metric_head.safetensors"),
            &aux_dev,
        )?;
        let student = GpuTextTapStudent::load_safetensors(
            &custom
                .join("models")
                .join("raon_text_tap_student.safetensors"),
            &aux_dev,
        )?;
        let meta: Value = serde_json::from_str(&std::fs::read_to_string(
            custom.join("shards").join("poke_bank_meta.json"),
        )?)?;
        let proto_names = meta["names"]
            .as_array()
            .context("poke_bank_meta names")?
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect();
        let vision_student = GpuPokeVisionStudent::load_safetensors(
            &custom
                .join("models")
                .join("poke_vision_student.safetensors"),
            &aux_dev,
        )?;
        let vision_bridge = GpuRaonVisionBridge::load_safetensors(
            &custom.join("models").join("raon_vision_bridge.safetensors"),
            &aux_dev,
        )?;
        let dex = Gen3DexDb::load(repo);
        let jev_path = custom.join("models").join("raon_jev_student.safetensors");
        let jev_student = if native_jev.is_none() && jev_path.exists() {
            GpuJevStudent::load_safetensors(&jev_path, &gpu_dev).ok()
        } else {
            None
        };
        let jev_mb = native_jev.as_ref().map(|n| n.weights_vram_mb).unwrap_or(
            if matches!(gpu_dev, candle_core::Device::Cpu) {
                0.0
            } else {
                4.5
            },
        );
        let aux_vram_mb = if vram_mode == VramMode::JevOnly {
            0.0
        } else {
            70.0
        };
        let indoor_path = custom.join("models").join("raon_indoor_policy.safetensors");
        let indoor_policy = if indoor_path.exists() {
            match GpuIndoorPolicy::load(&indoor_path) {
                Ok(p) => Some(p),
                Err(e) => {
                    eprintln!("[INDOOR_POLICY] load failed: {e:#}");
                    None
                }
            }
        } else {
            None
        };
        let tile_vision = GpuTileVisionNet::load_safetensors(
            &custom.join("models").join("poke_tile_vision.safetensors"),
            &aux_dev,
        )?;
        let free_mb = pp_model::gpu_mem_info_mb(&gpu_dev)
            .map(|(f, _)| f)
            .unwrap_or(0.0);
        eprintln!(
            "[VRAM_OPT mode={:?} jev_dev={} jev_weights_mb={:.1} aux_dev={} aux_vram_mb={:.1} vram_free_mb={:.1}]",
            vram_mode, gpu_label, jev_mb, aux_label, aux_vram_mb, free_mb
        );
        Ok(Self {
            device_label: gpu_label,
            vram_mode,
            dense,
            metric,
            student,
            bank,
            proto_names,
            vision_student,
            vision_bridge,
            dex,
            jev_student,
            native_jev,
            indoor_policy,
            tile_vision,
        })
    }

    pub fn proto_family(proto: &str) -> &'static str {
        if proto.starts_with("battle_move") {
            "battle_moves"
        } else if proto.starts_with("battle_party") {
            "party_menu"
        } else if proto == "battle_bag_heal" || proto.starts_with("bag_") {
            "bag_menu"
        } else if proto.starts_with("battle_") {
            "battle_root"
        } else if proto.starts_with("pc_") {
            "pc_menu"
        } else if proto == "modal_cancel_no" {
            "start_menu"
        } else if proto.starts_with("modal_") {
            "modal_confirm"
        } else if proto.starts_with("dialog_") {
            "dialog"
        } else if proto.starts_with("shop_") {
            "shop_modal"
        } else if proto.starts_with("neg_") {
            "trap"
        } else {
            "field_overworld"
        }
    }

    pub fn coarse_family(fam: &str) -> &'static str {
        match fam {
            "battle_root" | "battle_moves" => "battle",
            "dialog" | "modal_confirm" | "start_menu" | "bag_menu" | "pc_menu" | "party_menu"
            | "shop_modal" => "dialog",
            "trap" => "trap",
            _ => "field_overworld",
        }
    }

    /// GPU Vision Student + DensePatchHead + Patch Arena NMS (`run_patch_arena` + Surprisal + abstention).
    pub fn eval_frame(&self, rgb: &[u8], w: u32, h: u32) -> Result<VisionEval> {
        let _span = pp_bridge::perf::span("vision");
        let taps_gpu = self.vision_student.extract_taps_tensor(rgb, w, h)?;
        let (out, scores) = self.dense.forward_and_score_tensor(&taps_gpu, (4, 6))?;
        let patches: Vec<&[f32]> = out.patch_embeds.chunks_exact(DIM).collect();
        let pos_protos: Vec<(String, &[f32])> = self
            .bank
            .entries
            .iter()
            .take(28)
            .enumerate()
            .map(|(i, e)| {
                let nm = self
                    .proto_names
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("p_{i}"));
                (nm, e.vec_f32.as_slice())
            })
            .collect();
        let trap_protos: Vec<&[f32]> = self
            .bank
            .entries
            .iter()
            .skip(28)
            .map(|e| e.vec_f32.as_slice())
            .collect();
        let (cats, net) = score_patches_bank_neutral(
            &patches,
            &pos_protos,
            &trap_protos,
            Some(&self.dense.device),
        );
        let arena = run_patch_arena(&cats, &net, &[]);
        let arena_winner_terr = arena
            .territories
            .iter()
            .filter(|t| !t.absent)
            .max_by(|a, b| a.patches.len().cmp(&b.patches.len()));
        let arena_winner = arena_winner_terr.map(|t| t.category.clone());
        let arena_patches_len = arena_winner_terr.map(|t| t.patches.len()).unwrap_or(0);
        let arena_768: Vec<f32> = if let Some(terr) = arena_winner_terr {
            let mut sum = vec![0.0f32; DIM];
            for &pi in &terr.patches {
                if let Some(p) = patches.get(pi) {
                    for (s, &v) in sum.iter_mut().zip(p.iter()) {
                        *s += v;
                    }
                }
            }
            let n = sum.iter().map(|&x| (x as f64).powi(2)).sum::<f64>().sqrt();
            if n > 1e-12 {
                sum.into_iter().map(|x| (x as f64 / n) as f32).collect()
            } else {
                out.pooled_768.clone()
            }
        } else {
            out.pooled_768.clone()
        };

        let mut bot_counts: HashMap<&'static str, usize> = HashMap::new();
        for t in arena.territories.iter().filter(|t| !t.absent) {
            let fam = Self::proto_family(&t.category);
            let cnt = t.patches.iter().filter(|&&pi| pi >= 18 && pi < 24).count();
            if cnt > 0 {
                *bot_counts.entry(fam).or_insert(0) += cnt;
            }
        }
        let bot_dlg = bot_counts.get("dialog").copied().unwrap_or(0);
        let bot_mod = bot_counts.get("modal_confirm").copied().unwrap_or(0);
        let bottom_dialog_cnt = bot_dlg + bot_mod;
        let bot_bat_root = bot_counts.get("battle_root").copied().unwrap_or(0);
        let bot_bat_moves = bot_counts.get("battle_moves").copied().unwrap_or(0);
        let bot_bat = bot_bat_root + bot_bat_moves;
        let (bottom_arena_family, bottom_arena_cnt) = bot_counts
            .into_iter()
            .max_by_key(|&(_, c)| c)
            .unwrap_or(("field_overworld", 0));

        // Symbol-Cosine Surprisal + Row-3 Bottom-Quarter Patch Fusion (GBA dialog/modal/battle live in bottom 25%)
        let row3 = &patches[18.min(patches.len())..patches.len().min(24)];
        let mut fused = Vec::with_capacity(28);
        let mut row3_dialog_max = f32::NEG_INFINITY;
        let mut row3_battle_max = f32::NEG_INFINITY;
        for (i, &dot) in scores.iter().take(28).enumerate() {
            let pvec = pos_protos[i].1;
            let row3_mean = if row3.is_empty() {
                dot
            } else {
                let s: f32 = row3
                    .iter()
                    .map(|p| p.iter().zip(pvec.iter()).map(|(a, b)| a * b).sum::<f32>())
                    .sum();
                s / (row3.len() as f32)
            };
            let cf = Self::coarse_family(Self::proto_family(&pos_protos[i].0));
            if cf == "dialog" {
                row3_dialog_max = row3_dialog_max.max(row3_mean);
            } else if cf == "battle" {
                row3_battle_max = row3_battle_max.max(row3_mean);
            }
            fused.push(0.85 * dot + 0.15 * row3_mean);
        }
        let allow_2v2 = matches!(bottom_arena_family, "battle_root" | "battle_moves");
        let mut best_id = 0usize;
        let mut best_score = f32::NEG_INFINITY;
        let mut runner_up = f32::NEG_INFINITY;
        for (i, &sc) in fused.iter().enumerate() {
            if !allow_2v2
                && self.proto_names.get(i).map(|s| s.as_str()) == Some("battle_2v2_foe_focus")
            {
                continue;
            }
            if sc > best_score {
                runner_up = best_score;
                best_score = sc;
                best_id = i;
            } else if sc > runner_up {
                runner_up = sc;
            }
        }
        let mean_f = fused.iter().sum::<f32>() / (fused.len().max(1) as f32);
        let var_f = fused
            .iter()
            .map(|&v| (v - mean_f) * (v - mean_f))
            .sum::<f32>()
            / (fused.len().max(1) as f32);
        let z_surprisal = (best_score - mean_f) / var_f.sqrt().max(1e-4);
        let max_trap = scores
            .iter()
            .skip(28)
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        let is_trap = max_trap >= 0.65 && max_trap > best_score + 0.12 && z_surprisal < 1.8;
        let (luma, mean_luma, center_luma) = frame_luma_stats(rgb, w, h);
        let (wu, hu) = (w as usize, h as usize);
        let sig = surface_signature(&luma, w, h, ScreenKind::FieldOverworld);
        let (mut bl_sum, mut bl_cnt, mut br_sum, mut br_cnt) = (0.0f32, 0usize, 0.0f32, 0usize);
        if luma.len() == wu * hu && wu >= 20 && hu >= 20 {
            let (y0, y1) = ((3 * hu) / 4, (19 * hu) / 20);
            let (xl0, xl1) = (wu / 20, (9 * wu) / 20);
            let (xr0, xr1) = ((11 * wu) / 20, (19 * wu) / 20);
            for y in y0..y1 {
                let row = &luma[y * wu..(y + 1) * wu];
                for x in xl0..xl1 {
                    bl_sum += row[x] as f32 / 255.0;
                    bl_cnt += 1;
                }
                for x in xr0..xr1 {
                    br_sum += row[x] as f32 / 255.0;
                    br_cnt += 1;
                }
            }
        }
        let bottom_left_luma = if bl_cnt > 0 {
            bl_sum / bl_cnt as f32
        } else {
            mean_luma
        };
        let bottom_right_luma = if br_cnt > 0 {
            br_sum / br_cnt as f32
        } else {
            mean_luma
        };
        let mut wf_cnt = 0usize;
        let mut wf_tot = 0usize;
        if rgb.len() == wu * hu * 3 && wu >= 20 && hu >= 20 {
            let (wy0, wy1) = ((74 * hu) / 100, (95 * hu) / 100);
            let (wx0, wx1) = ((5 * wu) / 100, (95 * wu) / 100);
            for y in wy0..wy1 {
                for x in wx0..wx1 {
                    let idx = (y * wu + x) * 3;
                    if rgb[idx] >= 232 && rgb[idx + 1] >= 232 && rgb[idx + 2] >= 232 {
                        wf_cnt += 1;
                    }
                    wf_tot += 1;
                }
            }
        }
        let bottom_white_frac = if wf_tot > 0 {
            wf_cnt as f32 / wf_tot as f32
        } else {
            0.0
        };
        let mut cool_cnt = 0usize;
        let mut cool_tot = 0usize;
        if rgb.len() == wu * hu * 3 && wu >= 20 && hu >= 20 {
            let (cy0, cy1) = ((76 * hu) / 100, (94 * hu) / 100);
            let (cx0, cx1) = ((6 * wu) / 100, (44 * wu) / 100);
            for y in cy0..cy1 {
                for x in cx0..cx1 {
                    let idx = (y * wu + x) * 3;
                    let (r, g, b) = (rgb[idx], rgb[idx + 1], rgb[idx + 2]);
                    let px_luma = (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) / 255.0;
                    let is_cool_box = b >= r.saturating_sub(8)
                        && b >= g.saturating_sub(22)
                        && b <= g.saturating_add(30)
                        && (0.10..=0.62).contains(&px_luma);
                    let is_crisp_text = r >= 220 && g >= 220 && b >= 220 && bottom_left_luma < 0.66;
                    if is_cool_box || is_crisp_text {
                        cool_cnt += 1;
                    }
                    cool_tot += 1;
                }
            }
        }
        let bottom_left_cool_frac = if cool_tot > 0 {
            cool_cnt as f32 / cool_tot as f32
        } else {
            0.0
        };
        // Generic visual-layout probes for modal editors (word grids) and the
        // standard upper-right Yes/No box. These are geometry, not map/stage rules.
        let mut ur_white_cnt = 0usize;
        let mut ur_white_tot = 0usize;
        let mut upper_text_cnt = 0usize;
        let mut upper_text_tot = 0usize;
        if rgb.len() == wu * hu * 3 && wu >= 20 && hu >= 20 {
            for y in (42 * hu / 100)..(68 * hu / 100) {
                for x in (65 * wu / 100)..(92 * wu / 100) {
                    let idx = (y * wu + x) * 3;
                    if rgb[idx] >= 232 && rgb[idx + 1] >= 232 && rgb[idx + 2] >= 232 {
                        ur_white_cnt += 1;
                    }
                    ur_white_tot += 1;
                }
            }
            for y in (18 * hu / 100)..(35 * hu / 100) {
                for x in (5 * wu / 100)..(50 * wu / 100) {
                    if luma[y * wu + x] < 100 {
                        upper_text_cnt += 1;
                    }
                    upper_text_tot += 1;
                }
            }
        }
        let upper_right_white_frac = if ur_white_tot > 0 {
            ur_white_cnt as f32 / ur_white_tot as f32
        } else {
            0.0
        };
        let upper_text_frac = if upper_text_tot > 0 {
            upper_text_cnt as f32 / upper_text_tot as f32
        } else {
            0.0
        };
        // Combine whole-scene `pooled_768` AND `run_patch_arena` consensus + Surprisal abstention
        let top_proto = self
            .proto_names
            .get(best_id)
            .cloned()
            .unwrap_or_else(|| format!("proto_{best_id}"));
        let margin = best_score - runner_up;
        let proto_name = if let Some(aw) = arena_winner {
            let aw_id = self.proto_names.iter().position(|n| n == &aw);
            let aw_score = aw_id
                .and_then(|i| fused.get(i).copied())
                .unwrap_or(f32::NEG_INFINITY);
            let aw_fam = Self::proto_family(&aw);
            if (allow_2v2 || aw != "battle_2v2_foe_focus")
                && arena_patches_len >= 4
                && aw_score >= best_score - 0.06
                && (margin < 0.08
                    || (bottom_arena_family == aw_fam
                        && matches!(
                            aw_fam,
                            "dialog"
                                | "battle_root"
                                | "battle_moves"
                                | "modal_confirm"
                                | "shop_modal"
                        )))
            {
                aw
            } else {
                top_proto
            }
        } else {
            top_proto
        };
        let win_id = self
            .proto_names
            .iter()
            .position(|n| n == &proto_name)
            .unwrap_or(best_id);
        let win_score = fused.get(win_id).copied().unwrap_or(best_score);
        let win_fam = Self::proto_family(&proto_name);
        let win_coarse = Self::coarse_family(win_fam);
        let best_other_coarse_score = fused
            .iter()
            .enumerate()
            .filter_map(|(j, &sc)| {
                let nm = self.proto_names.get(j).map(|s| s.as_str()).unwrap_or("");
                if !allow_2v2 && nm == "battle_2v2_foe_focus" {
                    return None;
                }
                (Self::coarse_family(Self::proto_family(nm)) != win_coarse).then_some(sc)
            })
            .fold(0.0f32, f32::max);
        let coarse_margin = win_score - best_other_coarse_score;
        let mut screen_family = win_fam;
        if screen_family == "shop_modal"
            && bottom_white_frac < 0.35
            && !(win_score >= 0.85 && coarse_margin >= 0.15)
        {
            screen_family = "field_overworld";
        }
        if screen_family == "battle_moves" && bottom_white_frac < 0.35 {
            if win_score >= 0.80 && coarse_margin >= 0.18 && bottom_left_cool_frac >= 0.42 {
                screen_family = "battle_root";
            } else {
                screen_family = "field_overworld";
            }
        }
        if screen_family == "battle_root"
            && (mean_luma < 0.18
                || (bottom_left_cool_frac < 0.42 && !(win_score >= 0.80 && coarse_margin >= 0.18))
                || bottom_left_luma >= 0.66
                || ((win_score < 0.62 || coarse_margin < 0.10)
                    && bottom_arena_family != "battle_root"))
        {
            screen_family = "field_overworld";
        }
        if matches!(screen_family, "battle_root" | "battle_moves")
            && win_score < 0.55
            && !matches!(bottom_arena_family, "battle_root" | "battle_moves")
        {
            screen_family = "field_overworld";
        }
        if z_surprisal < 1.20 || coarse_margin < 0.03 {
            screen_family = "field_overworld";
        }
        if screen_family == "modal_confirm" && (win_score < 0.52 || coarse_margin < 0.08) {
            screen_family = "field_overworld";
        }
        if screen_family == "dialog"
            && (win_score < 0.36
                || coarse_margin < 0.03
                || (win_score < 0.72
                    && !matches!(bottom_arena_family, "dialog" | "modal_confirm")
                    && row3_dialog_max < 0.30))
        {
            screen_family = "field_overworld";
        }
        // Row-3 Patch Arena NMS rescue AFTER pooled abstention (bottom 25% of GBA frame holds dialog/modal/battle UI)
        if screen_family == "field_overworld"
            && bottom_dialog_cnt >= 3
            && bottom_dialog_cnt > bot_bat
            && row3_dialog_max >= 0.25
        {
            screen_family = if bot_mod > bot_dlg && win_score >= 0.45 {
                "modal_confirm"
            } else {
                "dialog"
            };
        } else if screen_family == "field_overworld"
            && bot_bat_root >= 4
            && bot_bat_root > bottom_dialog_cnt
            && mean_luma >= 0.18
            && bottom_left_cool_frac >= 0.42
            && bottom_left_luma < 0.62
            && row3_battle_max >= 0.35
        {
            screen_family = "battle_root";
        } else if screen_family == "field_overworld"
            && bot_bat_moves >= 4
            && bot_bat_moves > bottom_dialog_cnt
            && bottom_white_frac >= 0.35
            && row3_battle_max >= 0.35
        {
            screen_family = "battle_moves";
        } else if screen_family == "field_overworld"
            && bottom_arena_cnt >= 4
            && ((bottom_arena_family == "battle_root"
                && mean_luma >= 0.18
                && bottom_left_cool_frac >= 0.42
                && bottom_left_luma < 0.62
                && row3_battle_max >= 0.35)
                || (bottom_arena_family == "battle_moves" && bottom_white_frac >= 0.35)
                || (bottom_arena_family == "shop_modal" && bottom_white_frac >= 0.35))
            && coarse_margin < 0.18
        {
            screen_family = bottom_arena_family;
        }
        // White dialog box rescue (all RGB battle overrides removed: neural + Patch Arena NMS decide battles)
        if screen_family == "field_overworld"
            && bottom_white_frac >= 0.55
            && bottom_left_luma >= 0.78
            && bottom_right_luma >= 0.78
        {
            screen_family = if row3_battle_max > row3_dialog_max + 0.08 && bot_bat >= 3 {
                "battle_moves"
            } else {
                "dialog"
            };
        }
        let arena_768 = if matches!(
            screen_family,
            "dialog" | "modal_confirm" | "battle_root" | "battle_moves" | "shop_modal"
        ) {
            let mut ui_sum = vec![0.0f32; DIM];
            let mut ui_cnt = 0usize;
            for t in arena.territories.iter().filter(|t| !t.absent) {
                if Self::proto_family(&t.category) == screen_family {
                    for &pi in t.patches.iter().filter(|&&pi| pi >= 18 && pi < 24) {
                        if let Some(p) = patches.get(pi) {
                            for (s, &v) in ui_sum.iter_mut().zip(p.iter()) {
                                *s += v;
                            }
                            ui_cnt += 1;
                        }
                    }
                }
            }
            if ui_cnt == 0 {
                for p in row3 {
                    for (s, &v) in ui_sum.iter_mut().zip(p.iter()) {
                        *s += v;
                    }
                    ui_cnt += 1;
                }
            }
            let n = ui_sum
                .iter()
                .map(|&x| (x as f64).powi(2))
                .sum::<f64>()
                .sqrt();
            if ui_cnt > 0 && n > 1e-12 {
                ui_sum.into_iter().map(|x| (x as f64 / n) as f32).collect()
            } else {
                arena_768
            }
        } else {
            arena_768
        };
        let (out_score, out_margin) = if screen_family == win_fam {
            (win_score, coarse_margin)
        } else {
            let fam_coarse = Self::coarse_family(screen_family);
            let mut fam_max = f32::NEG_INFINITY;
            let mut other_max = f32::NEG_INFINITY;
            for (j, &sc) in fused.iter().enumerate() {
                let nm = self.proto_names.get(j).map(|s| s.as_str()).unwrap_or("");
                if !allow_2v2 && nm == "battle_2v2_foe_focus" {
                    continue;
                }
                let pf = Self::proto_family(nm);
                if pf == screen_family {
                    fam_max = fam_max.max(sc);
                } else if Self::coarse_family(pf) != fam_coarse {
                    other_max = other_max.max(sc);
                }
            }
            let fs = if fam_max.is_finite() { fam_max } else { 0.0 };
            let os = if other_max.is_finite() {
                other_max
            } else {
                0.0
            };
            (fs, fs - os)
        };
        Ok(VisionEval {
            proto_id: win_id,
            proto_name,
            screen_family,
            bottom_arena_family,
            score: out_score,
            margin: out_margin,
            surprisal_z: z_surprisal,
            pooled_768: out.pooled_768,
            arena_768,
            watchdog_triggered: out.watchdog_triggered,
            is_trap,
            surface_sig: sig,
            mean_luma,
            center_luma,
            bottom_left_luma,
            bottom_right_luma,
            bottom_white_frac,
            bottom_left_cool_frac,
            upper_right_white_frac,
            upper_text_frac,
        })
    }

    /// Distilled `RaonTextTapStudent` + `RaonVisionBridge` -> `GpuMetricHead` -> Batch GPU Matmul + Language Semantic NMS.
    pub fn decide_action(
        &self,
        obs_prompt: &str,
        intent: Polarity,
        vis_pooled: &[f32],
        vis_arena: &[f32],
    ) -> Result<ActionDecision> {
        let sfx = match intent {
            Polarity::Battle => "[INTENT_BTN=BATTLE] Decision:",
            Polarity::Move => "[INTENT_BTN=MOVE] Decision:",
        };
        let full_prompt = format!("{obs_prompt} {sfx}");
        let feat = hash_obs_prompt_2048(&full_prompt);
        let tap_gpu = self.student.embed_tensor(&feat)?;
        let fused_gpu = self
            .vision_bridge
            .fuse_tensor(&tap_gpu, vis_pooled, vis_arena)?;
        let q_768 = self.metric.embed_tensor(&fused_gpu)?;

        let bank_rows: Vec<&[f32]> = self
            .bank
            .entries
            .iter()
            .map(|e| e.vec_f32.as_slice())
            .collect();
        let q_row: [&[f32]; 1] = [q_768.as_slice()];
        let mat = BatchDotMatrix::compute(&q_row, &bank_rows, Some(&self.dense.device));
        let scores: Vec<f32> = (0..bank_rows.len()).map(|j| mat.vals[j]).collect();

        // Build candidate pool excluding trap anchors (28..31) and deduplicate via batched Semantic NMS
        let vec_refs: Vec<&[f32]> = self
            .bank
            .entries
            .iter()
            .take(28)
            .map(|e| e.vec_f32.as_slice())
            .collect();
        let scores_28: Vec<f32> = scores.iter().take(28).copied().collect();
        let gram = BatchDotMatrix::compute(&vec_refs, &vec_refs, Some(&self.dense.device));
        let tau = adaptive_tau_from_gram(&gram, 0.85).clamp(0.75, 0.92);
        let dag_keep = lazy_sparse_dag_cosine_nms(&vec_refs, &scores_28, tau);
        let kept: Vec<usize> = if dag_keep.is_empty() {
            let cands: Vec<NmsItem> = self
                .bank
                .entries
                .iter()
                .take(28)
                .enumerate()
                .map(|(i, e)| NmsItem {
                    id: i as u32,
                    vec: e.vec_f32.clone(),
                    score: scores_28[i],
                })
                .collect();
            let mask = semantic_nms_batched(&cands, tau, Some(&self.dense.device));
            let mut idxs: Vec<usize> = mask
                .iter()
                .enumerate()
                .filter_map(|(i, &k)| k.then_some(i))
                .collect();
            idxs.sort_by(|&a, &b| scores_28[b].total_cmp(&scores_28[a]));
            idxs
        } else {
            dag_keep
        };

        let best = kept.first().copied().unwrap_or(0);
        let second = kept.get(1).copied().unwrap_or(best);
        let best_score = scores.get(best).copied().unwrap_or(0.0);
        let second_score = if second == best {
            0.0
        } else {
            scores.get(second).copied().unwrap_or(0.0)
        };
        let proto_name = self
            .proto_names
            .get(best)
            .cloned()
            .unwrap_or_else(|| format!("proto_{best}"));
        Ok(ActionDecision {
            proto_id: best,
            proto_name,
            score: best_score,
            margin: best_score - second_score,
            watchdog_triggered: false,
        })
    }
}

// ------------------------------------------------------------------ CaptureGuard Helper
fn frame_luma_stats(rgb: &[u8], w: u32, h: u32) -> (Vec<u8>, f32, f32) {
    let luma = luma_from_rgb(rgb);
    let mean_luma = if luma.is_empty() {
        1.0
    } else {
        luma.iter().map(|&v| v as f32 / 255.0).sum::<f32>() / luma.len() as f32
    };
    let (wu, hu) = (w as usize, h as usize);
    let center_luma = if luma.len() == wu * hu && wu >= 8 && hu >= 8 {
        let (cy0, cy1) = ((3 * hu) / 8, (5 * hu) / 8);
        let (cx0, cx1) = ((3 * wu) / 8, (5 * wu) / 8);
        let mut c_sum = 0.0f32;
        let mut c_cnt = 0usize;
        for y in cy0..cy1 {
            let row = &luma[y * wu..(y + 1) * wu];
            for x in cx0..cx1 {
                c_sum += row[x] as f32 / 255.0;
                c_cnt += 1;
            }
        }
        if c_cnt > 0 {
            c_sum / c_cnt as f32
        } else {
            mean_luma
        }
    } else {
        mean_luma
    };
    (luma, mean_luma, center_luma)
}

pub fn capture_guard_blocks(mean_luma: f32, center_luma: f32) -> bool {
    mean_luma < 0.03 && center_luma < 0.03
}

// ------------------------------------------------------------------ Gen3 Tactical Battle Engine (via pp-nms + Gen3DexDb)
/// In a double battle both members are ordered one after the other. The first one's own
/// state machine stands at 5 ("order confirmed") while the second one's menu is up.
fn ordering_partner(state: &Value) -> Option<&Value> {
    let battle = state.get("game")?.get("battle_info")?;
    if !battle["is_double_battle"].as_bool().unwrap_or(false)
        || battle["battle_phase"].as_u64() != Some(5)
    {
        return None;
    }
    battle
        .get("partner_pokemon")
        .filter(|m| m["current_hp"].as_u64().unwrap_or(0) > 0)
}

/// The member whose order is asked for: the partner in the second half of a double
/// turn, the one the battle reports otherwise, else the first one standing.
fn active_battler(state: &Value) -> Option<&Value> {
    let party = state["player"]["party"]
        .as_array()
        .or_else(|| state["game"]["party"].as_array());
    ordering_partner(state)
        .or_else(|| {
            state
                .get("game")
                .and_then(|g| g.get("battle_info"))
                .and_then(|b| b.get("player_pokemon"))
        })
        .filter(|m| {
            m["current_hp"].as_u64().unwrap_or(0) > 0
                && m["moves"].as_array().is_some_and(|a| !a.is_empty())
        })
        .or_else(|| {
            party.and_then(|p| p.iter().find(|m| m["current_hp"].as_u64().unwrap_or(0) > 0))
        })
        .or_else(|| party.and_then(|p| p.first()))
}

/// Is somebody left to send in? The partner of a double battle is out there already: with
/// everybody else down, the switch that nobody asked for was answered turn after turn.
fn someone_in_reserve(state: &Value) -> bool {
    let partner = &state["game"]["battle_info"]["partner_pokemon"];
    let fights = |m: &Value| {
        battler_name(m) == battler_name(partner) && m["max_hp"] == partner["max_hp"]
    };
    state["player"]["party"]
        .as_array()
        .or_else(|| state["game"]["party"].as_array())
        .is_some_and(|p| {
            p.iter().any(|m| m["current_hp"].as_u64().unwrap_or(0) > 0 && !fights(m))
        })
}

fn battler_name(mon: &Value) -> &str {
    mon["species_name"]
        .as_str()
        .or_else(|| mon["species"].as_str())
        .unwrap_or("")
}

fn battler_pp(mon: &Value) -> Vec<u32> {
    mon["move_pp"]
        .as_array()
        .map(|a| a.iter().map(|v| v.as_u64().unwrap_or(0) as u32).collect())
        .unwrap_or_default()
}

/// The damaging moves with PP left, as `MoveMemory` weighs them.
fn move_options(mon: &Value, dex: &Gen3DexDb, blocked_slot: Option<usize>) -> Vec<MoveOption> {
    let pp = battler_pp(mon);
    let species = battler_name(mon);
    mon["moves"]
        .as_array()
        .into_iter()
        .flatten()
        .take(4)
        .enumerate()
        .filter(|(slot, _)| Some(*slot) != blocked_slot && pp.get(*slot).is_none_or(|p| *p > 0))
        .filter_map(|(slot, mv)| {
            let name = mv.as_str()?;
            let strength = dex.move_value(species, name) / 100.0;
            (strength > 0.0).then(|| MoveOption {
                slot,
                kind: dex.move_info(name).0,
                strength,
            })
        })
        .collect()
}

fn best_move_slot(
    state: &Value,
    dex: &Gen3DexDb,
    battle_turn: u32,
    is_arena_or_must_fight: bool,
    blocked_slot: Option<usize>,
) -> usize {
    let Some(lead) = active_battler(state) else {
        return 0;
    };
    let moves = lead["moves"].as_array();
    let pps = lead["move_pp"].as_array();
    let sp = battler_name(lead);
    let (mt1, mt2) = dex.species_types(sp).unwrap_or((PType::Normal, None));
    let hp = lead["current_hp"].as_f64().unwrap_or(1.0);
    let max_hp = lead["max_hp"].as_f64().unwrap_or(1.0).max(1.0);

    let foe_sp = state["game"]["battle_info"]["opponent_pokemon"]["species"]
        .as_str()
        .or_else(|| state["game"]["battle_info"]["opponent_species"].as_str())
        .or_else(|| state["game"]["battle_info"]["foe_species"].as_str())
        .unwrap_or("");
    let foe_types_arr = state["game"]["battle_info"]["opponent_pokemon"]["types"].as_array();
    let foe_parsed: Option<(PType, Option<PType>)> =
        if let Some(arr) = foe_types_arr.filter(|a| !a.is_empty()) {
            let t1 = dex_parse_ptype(arr[0].as_str().unwrap_or(""));
            let t2 = arr.get(1).and_then(|v| v.as_str()).map(dex_parse_ptype);
            Some((t1, t2))
        } else if let Some(ft) = dex.species_types(foe_sp) {
            Some(ft)
        } else if let Some(ot) = state["game"]["battle_info"]["opponent_type"].as_str() {
            Some((dex_parse_ptype(ot), None))
        } else {
            None
        };
    let foe_known = foe_parsed.is_some();
    let (foe1, foe2) = foe_parsed.unwrap_or((PType::Normal, None));
    // True double battles need the ally-damage term: these moves hit every
    // adjacent Pokemon (ally included).  stage_07 Tate & Liza: without this
    // Swampert spammed Earthquake (best raw score) and killed its own ally.
    let is_double = state["game"]["battle_info"]["is_double_battle"]
        .as_bool()
        .unwrap_or(false);

    let is_trainer_b = is_arena_or_must_fight;
    let mut raw_scores = vec![vec![-1.0f32; 4]; 2]; // Format Gate: PP=0 stays -1.0 (ABSENT)
    if let Some(mvs) = moves {
        for (i, mv_v) in mvs.iter().take(4).enumerate() {
            let mv = mv_v.as_str().unwrap_or("").trim();
            if mv.is_empty() || mv.eq_ignore_ascii_case("NONE") {
                continue;
            }
            let pp = pps
                .and_then(|a| a.get(i))
                .and_then(|v| v.as_i64())
                .unwrap_or(10);
            if pp <= 0 {
                continue;
            }
            let (t, pw, is_drain) = dex.move_info(mv);
            let stab = if t == mt1 || Some(t) == mt2 { 1.5 } else { 1.0 };
            let eff = effectiveness(Ruleset::Gen3, t, foe1)
                * foe2.map_or(1.0, |f| effectiveness(Ruleset::Gen3, t, f));
            let mut sc = (pw * stab * eff) / 100.0;
            if is_double && dex.move_target(mv) == MoveTarget::FoesAndAlly {
                sc *= 0.15;
            }
            if foe_known {
                if is_drain && eff >= 1.0 && hp < max_hp * 0.70 {
                    sc *= 1.6;
                }
            } else if (is_trainer_b || (battle_turn >= 5 && battle_turn % 2 == 1))
                && pw > 0.0
                && t != PType::Normal
                && (t == mt1 || Some(t) == mt2)
            {
                // Adaptive tactical escalation in gyms/trainer battles (STAB elemental advantage)
                sc *= 2.2;
                if is_drain && hp < max_hp * 0.85 {
                    sc *= 1.3;
                }
            }
            if blocked_slot == Some(i) {
                sc *= 0.05;
            }
            raw_scores[0][i] = sc.max(0.01);
            raw_scores[1][i] = if pw == 0.0 { 0.05 } else { 0.01 };
        }
    }
    let centered = double_center(&raw_scores);
    let assign = exclusive_assign_by_score(&centered, -0.5);
    if let Some(Some((slot, _, _))) = assign.first() {
        if raw_scores[0][*slot] > 0.0 {
            return *slot;
        }
    }
    if let Some(Some((slot, _, _))) = assign.get(1) {
        if raw_scores[0][*slot] > 0.0 {
            return *slot;
        }
    }
    if let Some((slot, _)) = (0..4)
        .filter(|&i| raw_scores[0][i] > 0.0)
        .map(|i| (i, raw_scores[0][i].max(raw_scores[1][i])))
        .max_by(|a, b| a.1.total_cmp(&b.1))
    {
        return slot;
    }
    0
}

fn move_dirs(idx: usize) -> (Button, Button) {
    match idx {
        0 => (Button::Up, Button::Left),
        1 => (Button::Up, Button::Right),
        2 => (Button::Down, Button::Left),
        _ => (Button::Down, Button::Right),
    }
}

#[derive(Debug, Clone, Default)]
pub struct MapHazardStats {
    pub wild_battles: u32,
    pub wild_hp_drain_ema: f32,
    pub wild_max_lv: u32,
    pub trainer_battles: u32,
    pub trainer_hp_drain_ema: f32,
    pub trainer_max_lv: u32,
}

/// A door's text box can take a few planner steps to reach its Yes/No question.
const DOOR_PROMPT_STEPS: u64 = 8;

/// Standing turns to allow after a text box was closed, in case another one follows. They
/// are waited out inside one decision (`hold_for_next_box`) and credited to the counters,
/// because several rules expect them there. As separate decisions they made up 40-60% of
/// all decisions on the field.
const DIALOG_GRACE_ITERS: u32 = 12;
/// How often in a row to wait while a script holds the controls and no box is seen. After
/// that it may be a window the eyes do not know, and the usual rules press a button.
const SCRIPT_WAITS: u8 = 2;

/// Who gets an item used from the battle bag. Without one it is the first row.
#[derive(Debug, Clone, PartialEq, Eq)]
enum BagTarget {
    Fainted,
    /// Name and full HP.
    Member(String, u64),
}

/// What to do with a turn of a match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchOrder {
    Attack,
    /// Potion in this bag row; HP afterwards.
    Heal { row: usize, to: u32 },
    /// Revive in this bag row.
    Revive { row: usize },
    /// Potion in this bag row for a waiting member (party slot).
    Tend { row: usize, slot: usize },
    /// Party slot of the member that should take over.
    Switch { slot: usize },
}

/// Turns spent on waiting members while one opponent is on the field. It may use them to
/// get stronger, so there has to be an end.
const CARE_TURNS: u8 = 4;
/// From this many potions on, the bag is not the limit of a match.
const PLENTY_OF_POTIONS: u32 = 8;

/// What a level gained in the current battle still asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LevelUpPrompt {
    /// Nothing: battle text is advanced with B, which also answers "No".
    #[default]
    None,
    /// A better move is offered, or the evolution scene is due, which B cancels.
    PressA,
    /// A full move set is asked to give up a better move for a worse one.
    Decline,
}

// ------------------------------------------------------------------ Live Genuine Rust Pilot
pub struct RustPilot<'a> {
    pub client: &'a ContinualHarnessClient,
    pub models: &'a PilotModels,
    pub fsm: DualButtonFsm,
    pub reflex: ReflexCompiler,
    pub graph: DynamicWorldGraph,
    pub steps: u64,
    pub total_gba_frames: u64,
    pub battles_seen: u64,
    pub vision_steps: u64,
    pub vision_wd: u64,
    pub vision_agree: u64,
    pub vision_checked: u64,
    pub vision_confusion: HashMap<String, HashMap<String, u64>>,
    pub trap_blocks: u64,
    pub gpu_infer_ms_total: f64,
    pub checkpoints: Vec<ObsCheckpoint>,
    seen_cp_keys: HashSet<String>,
    gen: u64,
    last_xy: Option<(i32, i32)>,
    last_luma: f32,
    stuck: u32,
    run_tries: u32,
    room_exit_blocked: bool,
    prev_was_ui: bool,
    modal_streak: u32,
    dialog_streak: u32,
    /// Set when a visual dialog starts: (player tile, last move direction).
    /// If the dialog ends with the player one tile back (a scripted
    /// push-back like Route111's vicious sandstorm), that tile is a barrier.
    dialog_pushback: Option<((i32, i32), Button)>,
    /// Iterations left to wait after a message box closed: Emerald scripts
    /// often open the next msgbox immediately (Briney: WaitUpPeeko ->
    /// ItsYouLetsSailToDewford YES/NO), and sampling in the gap sees a plain
    /// overworld. Without this hold the pilot walks away and marks the NPC done.
    dialog_grace_iters: u32,
    /// Waits since the controls were last seen free (`SCRIPT_WAITS`).
    script_waits: u8,
    battle_nonmenu_streak: u32,
    battle_move_turns: u32,
    was_in_battle: bool,
    pre_battle_hp: f32,
    pre_battle_map: String,
    min_battle_hp: f32,
    near_edge: Option<(String, String)>,
    ui_streak: u32,
    heal_interact_tries: u32,
    last_dir: Button,
    last_action_was_move: bool,
    indoor_policy_recent: Vec<(String, (i32, i32), Button)>,
    indoor_mem_map: String,
    indoor_mem_last_xy: Option<(i32, i32)>,
    indoor_prev_act: char,
    indoor_hist: VecDeque<char>,
    indoor_tile_visits: HashMap<(i32, i32), u8>,
    recent_trainer_drain_ema: f32,
    recent_foe_lv: u32,
    bag_cursor_remembered: bool,
    bag_fail_streak: u8,
    interact_attempts: HashMap<String, u8>,
    /// Dialogs opened so far with a patrolling character.
    patrol_answers: HashMap<String, u32>,
    last_edge_goal: Option<(String, String)>,
    edge_ui_interrupts: HashMap<String, u32>,
    /// Border edge -> tiles pushed that did not lead out. Kept apart from the text
    /// boxes above: a few wrong tiles plus one cutscene closed the only way on.
    border_push_misses: HashMap<String, u32>,
    last_milestone_epoch: usize,
    same_pos_dialog_turns: u32,
    stationary_turns: u32,
    last_hp_ratio: f32,
    last_atk_pp: u32,
    map_hazards: HashMap<String, MapHazardStats>,
    pre_battle_is_trainer: bool,
    pre_battle_money: u32,
    pre_battle_xy: Option<(i32, i32)>,
    /// The battle began on tall grass, where a wild Pokemon is possible even
    /// next to a scripted character.
    pre_battle_on_grass: bool,
    pre_battle_story_opponent: Option<String>,
    beaten_story_opponents: HashSet<String>,
    pre_battle_foe_lv: u32,
    prev_model_wants_heal: bool,
    prev_model_wants_shop: bool,
    heal_committed: bool,
    /// Map left unfinished to go and heal; revisited once healed.
    heal_resume_map: Option<String>,
    heal_resume_comp: Option<(String, u32)>,
    /// Step of the last A press on a character, and how often a hidden window
    /// that followed it was confirmed.
    talk_step: u64,
    talk_confirms: u8,
    use_visual_slam: bool,
    cached_map: Option<LiveMapData>,
    map_cache_age: u32,
    gridless_fail_counts: HashMap<String, u8>,
    visit_objects: (String, Vec<ObjInfo>),
    subgrid_origin: HashMap<String, (i32, i32)>,
    prev_move_dir: Option<Button>,
    last_completed: HashSet<String>,
    last_wall_interact_map: Option<String>,
    switch_phase: u8,
    edge_moved_since_ui: bool,
    gym_badges_at_entry: u32,
    battles_at_map_entry: u64,
    /// Per member that gives orders: the lead, and the partner of a double battle.
    last_battle_pp_sum: [u32; 2],
    stale_move_turns: [u32; 2],
    last_move_slot: [Option<usize>; 2],
    fainted_streak: u32,
    whiteout_target_map: Option<String>,
    shop_cooldown_until: u64,
    shop_buys_this_visit: u32,
    /// Shop -> stock row that was seen to sell a healing item.
    shop_heal_row: HashMap<String, usize>,
    shop_dry_visits: HashMap<String, u32>,
    overworld_potion_cooldown_until: u64,
    battle_potion_tries: u32,
    /// Set by a battle heal, cleared only by sending a move. It must survive a
    /// false battle end: a line of dialogue inside a long fight looked like one
    /// and refilled `battle_potion_tries`, so the pilot healed ten turns in a row.
    healed_since_move: [bool; 2],
    /// Last step at which a Yes/No box belongs to a door the pilot pressed A on.
    door_prompt_until: Option<u64>,
    /// Map and tile from which that door was pressed.
    door_press_at: Option<(String, (i32, i32))>,
    /// Map on which a match with prize money was just won.
    /// Map and tile of the last won trainer battle, until the trainer is marked as done.
    beaten_trainer_at: Option<(String, (i32, i32))>,
    dump_counts: HashMap<String, usize>,
    dump_total: usize,
    same_map_iters: u32,
    /// Party size and summed levels at the last step. The sum moves only when a
    /// member gains a level. The level of the first member standing also moves
    /// when the order changes or a member faints, which is not a level-up.
    last_party_levels: Option<(usize, u32)>,
    /// Species and level of every member when the current battle began.
    battle_entry_party: Vec<(String, u32)>,
    level_up_prompt: LevelUpPrompt,
    level_up_declines: u8,
    /// The opponent's plate on the current frame, while one can be read.
    foe_plate: Option<FoePlate>,
    /// The last plate seen in this battle; menus hide it.
    last_foe_mark: Option<u64>,
    move_memory: MoveMemory,
    hits: HitMemory,
    /// Switches made of our own accord against the opponent with this mark.
    own_switches: (Option<u64>, u8),
    /// Turns spent on waiting members, and the opponent that was out.
    care_turns: (Option<u64>, u8),
    /// Times the moves menu was left again since the last move, to use an item instead.
    menu_backouts: u8,
    /// The party screen of the current forced switch was already answered once.
    switch_answered: bool,
    /// RAM reported the current battle at least once; looks since it stopped to.
    ram_saw_battle: bool,
    ram_clear_looks: u8,
    /// Standing turns that were deliberate waits, not a sign of being stuck.
    credited_waits: u32,
    /// Ends the run as soon as the state shows it, before anything else is decided.
    stop_badges: Option<u32>,
    stop_champion: bool,
    evo_protect_until: u64,
    last_dlg_text: String,
    prev_dlg_text: String,
    progress_epoch_bonus: usize,
    last_seen_badges: u32,
    last_seen_hms: usize,
    last_seen_key_items: Vec<String>,
    seen_ever_key_items: HashSet<String>,
    last_is_champion: bool,
    progress_initialized: bool,
    arena_entered_from_outside: bool,
    steps_since_progress: u32,
    /// The same count, but a won match on the way does not end it.
    story_ticks: u32,
    last_unbox_reset: Option<(String, (i32, i32))>,
    unbox_reset_streak: u32,
    room_live_npc_talks: HashMap<String, u8>,
    vis_in_battle: bool,
    battle_vis_streak: u8,
    ow_exit_streak: u8,
    non_battle_vis_streak: u8,
    battle_anchor_xy: Option<(i32, i32)>,
    battle_anchor_loc: Option<String>,
    bag_start_downs: Option<usize>,
    bag_downs_epoch: (u32, usize),
    last_tile_grid: Option<TileVisionGrid>,
    slam_frame_seq: u64,
    slam: VisualSlamState,
    battle_sds: SdsBattleArbiter,
    menu_sds: SdsMenuArbiter,
    pub macro_planner: MacroPlanner,
    pub cognitive: CognitiveManager,
    pub journal: crate::cognitive::EpisodeJournal,
}

impl<'a> RustPilot<'a> {
    pub fn new(client: &'a ContinualHarnessClient, models: &'a PilotModels) -> Self {
        Self::new_with_cognitive(client, models, None)
    }

    pub fn new_with_cognitive(
        client: &'a ContinualHarnessClient,
        models: &'a PilotModels,
        cognitive_url: Option<String>,
    ) -> Self {
        Self {
            client,
            models,
            fsm: DualButtonFsm::new(),
            reflex: ReflexCompiler::new(),
            graph: DynamicWorldGraph::new(),
            steps: 0,
            total_gba_frames: 0,
            battles_seen: 0,
            vision_steps: 0,
            vision_wd: 0,
            vision_agree: 0,
            vision_checked: 0,
            vision_confusion: HashMap::new(),
            trap_blocks: 0,
            gpu_infer_ms_total: 0.0,
            checkpoints: Vec::new(),
            seen_cp_keys: HashSet::new(),
            gen: 1,
            last_xy: None,
            last_luma: 0.5,
            stuck: 0,
            run_tries: 0,
            room_exit_blocked: false,
            prev_was_ui: false,
            modal_streak: 0,
            dialog_streak: 0,
            dialog_pushback: None,
            dialog_grace_iters: 0,
            script_waits: 0,
            battle_nonmenu_streak: 0,
            battle_move_turns: 0,
            was_in_battle: false,
            pre_battle_hp: 1.0,
            pre_battle_map: String::new(),
            min_battle_hp: 1.0,
            near_edge: None,
            ui_streak: 0,
            heal_interact_tries: 0,
            last_dir: Button::Up,
            last_action_was_move: false,
            indoor_policy_recent: Vec::new(),
            indoor_mem_map: String::new(),
            indoor_mem_last_xy: None,
            indoor_prev_act: 'n',
            indoor_hist: VecDeque::from(['n', 'n', 'n']),
            indoor_tile_visits: HashMap::new(),
            recent_trainer_drain_ema: 0.0,
            recent_foe_lv: 0,
            bag_cursor_remembered: false,
            bag_fail_streak: 0,
            interact_attempts: HashMap::new(),
            patrol_answers: HashMap::new(),
            last_edge_goal: None,
            edge_ui_interrupts: HashMap::new(),
            border_push_misses: HashMap::new(),
            last_milestone_epoch: 0,
            same_pos_dialog_turns: 0,
            stationary_turns: 0,
            last_hp_ratio: 1.0,
            last_atk_pp: 0,
            map_hazards: HashMap::new(),
            pre_battle_is_trainer: false,
            pre_battle_money: 0,
            pre_battle_xy: None,
            pre_battle_on_grass: false,
            pre_battle_story_opponent: None,
            beaten_story_opponents: HashSet::new(),
            pre_battle_foe_lv: 0,
            prev_model_wants_heal: false,
            prev_model_wants_shop: false,
            heal_committed: false,
            heal_resume_map: None,
            heal_resume_comp: None,
            talk_step: 0,
            talk_confirms: 0,
            use_visual_slam: std::env::var("PP_USE_SLAM")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
            cached_map: None,
            map_cache_age: 0,
            gridless_fail_counts: HashMap::new(),
            visit_objects: (String::new(), Vec::new()),
            subgrid_origin: HashMap::new(),
            prev_move_dir: None,
            last_completed: HashSet::new(),
            last_wall_interact_map: None,
            switch_phase: 0,
            edge_moved_since_ui: false,
            gym_badges_at_entry: 0,
            battles_at_map_entry: 0,
            last_battle_pp_sum: [0; 2],
            stale_move_turns: [0; 2],
            last_move_slot: [None; 2],
            fainted_streak: 0,
            whiteout_target_map: None,
            shop_cooldown_until: 0,
            shop_buys_this_visit: 0,
            shop_heal_row: HashMap::new(),
            shop_dry_visits: HashMap::new(),
            overworld_potion_cooldown_until: 0,
            battle_potion_tries: 0,
            healed_since_move: [false; 2],
            door_prompt_until: None,
            door_press_at: None,
            beaten_trainer_at: None,
            dump_counts: HashMap::new(),
            dump_total: 0,
            same_map_iters: 0,
            last_party_levels: None,
            battle_entry_party: Vec::new(),
            level_up_prompt: LevelUpPrompt::None,
            level_up_declines: 0,
            foe_plate: None,
            last_foe_mark: None,
            move_memory: MoveMemory::default(),
            hits: HitMemory::default(),
            own_switches: (None, 0),
            care_turns: (None, 0),
            menu_backouts: 0,
            switch_answered: false,
            ram_saw_battle: false,
            ram_clear_looks: 0,
            credited_waits: 0,
            stop_badges: None,
            stop_champion: false,
            evo_protect_until: 0,
            last_dlg_text: String::new(),
            prev_dlg_text: String::new(),
            progress_epoch_bonus: 0,
            last_seen_badges: 0,
            last_seen_hms: 0,
            last_seen_key_items: Vec::new(),
            seen_ever_key_items: HashSet::new(),
            last_is_champion: false,
            progress_initialized: false,
            arena_entered_from_outside: false,
            steps_since_progress: 0,
            story_ticks: 0,
            last_unbox_reset: None,
            unbox_reset_streak: 0,
            room_live_npc_talks: HashMap::new(),
            vis_in_battle: false,
            battle_vis_streak: 0,
            ow_exit_streak: 0,
            non_battle_vis_streak: 0,
            battle_anchor_xy: None,
            battle_anchor_loc: None,
            bag_start_downs: None,
            bag_downs_epoch: (0, 0),
            last_tile_grid: None,
            slam_frame_seq: 0,
            slam: VisualSlamState::new(),
            battle_sds: SdsBattleArbiter::new(),
            menu_sds: SdsMenuArbiter::new(),
            macro_planner: MacroPlanner::new(),
            cognitive: CognitiveManager::new(cognitive_url),
            journal: crate::cognitive::EpisodeJournal::default(),
        }
    }

    pub fn send_and_wait(
        &mut self,
        buttons: &[Button],
        hold: Option<u32>,
        release: Option<u32>,
        source: &str,
    ) -> Result<()> {
        if buttons.is_empty() {
            return Ok(());
        }
        self.client
            .post_action_timed(buttons, source, Some("fast"), hold, release)?;
        let is_dir_btn = buttons
            .iter()
            .any(|b| matches!(b, Button::Up | Button::Down | Button::Left | Button::Right));
        self.last_action_was_move = matches!(
            source,
            "model_nav_obj"
                | "model_nav_edge"
                | "model_warp_push"
                | "model_unbox_sidestep"
                | "model_explore_sidestep"
                | "model_corridor_escape"
                | "model_overworld_sidestep"
                | "model_warp_stepoff"
                | "model_van_exit"
        ) || (source == "model_indoor_policy" && is_dir_btn);
        self.steps += buttons.len() as u64;
        let hf = hold.unwrap_or(10) as u64;
        let rf = release.unwrap_or(8) as u64;
        let expected_frames = (buttons.len() as u64) * (hf + rf);
        self.total_gba_frames += expected_frames;
        self.client.wait_queue_empty_hint(45_000, expected_frames)?;
        Ok(())
    }

    /// Coarse visual+location scope key for `SdsMenuArbiter`, separating Start/PokéNav/MatchCall/Bag/PC/Mart.
    fn menu_scope_key(cur_loc_key: &str, rx: i32, ry: i32, vis: &VisionEval) -> String {
        let luma_bin = (vis.mean_luma * 4.0).floor() as i32;
        let wf_bin = (vis.bottom_white_frac * 4.0).floor() as i32;
        let bl_bin = (vis.bottom_left_luma * 4.0).floor() as i32;
        let br_bin = (vis.bottom_right_luma * 4.0).floor() as i32;
        let cen_bin = (vis.center_luma * 4.0).floor() as i32;
        format!(
            "{cur_loc_key}@{rx},{ry}#{}#{}#l{luma_bin}#w{wf_bin}#bl{bl_bin}#br{br_bin}#c{cen_bin}",
            vis.screen_family, vis.proto_name
        )
    }

    fn exec_menu_action(
        &mut self,
        act: crate::sds_nav::MenuAction,
        tag_prefix: &str,
    ) -> Result<()> {
        match act {
            crate::sds_nav::MenuAction::CancelB => self.send_and_wait(
                &[Button::B; 3],
                Some(4),
                Some(20),
                &format!("{tag_prefix}_cancel_b"),
            ),
            crate::sds_nav::MenuAction::ConfirmBurst => self.send_and_wait(
                &[Button::A; 4],
                Some(4),
                Some(16),
                &format!("{tag_prefix}_confirm_burst"),
            ),
            crate::sds_nav::MenuAction::WrapUp => self.send_and_wait(
                &[Button::Up, Button::A],
                Some(4),
                Some(10),
                &format!("{tag_prefix}_wrap_up"),
            ),
            crate::sds_nav::MenuAction::SubmitStart => self.send_and_wait(
                &[Button::Start, Button::A],
                Some(4),
                Some(10),
                &format!("{tag_prefix}_submit_start"),
            ),
            crate::sds_nav::MenuAction::Slot(k) => {
                let mut seq = vec![Button::Down; k];
                seq.push(Button::A);
                self.send_and_wait(&seq, Some(4), Some(10), &format!("{tag_prefix}_slot_{k}"))
            }
        }
    }

    fn dialog_advance_allowed(
        party_size: usize,
        has_dl: bool,
        in_battle: bool,
        map_present: bool,
        strong_visual_dialog: bool,
    ) -> bool {
        // RAM dialog text, battle, or a strong learned dialog-box signature are
        // real dialog evidence. A bright floor alone is not.
        has_dl || in_battle || strong_visual_dialog || (party_size > 0 && !map_present)
    }

    fn strong_visual_dialog_evidence(
        proto_name: &str,
        score: f32,
        bottom_white_frac: f32,
        bottom_left_luma: f32,
        bottom_right_luma: f32,
        bottom_arena_family: &str,
    ) -> bool {
        // Real text boxes (including intro/NPC dialogs whose text is not in the
        // RAM dialog field) produce a dialog_wait_spinner prototype and a bright
        // bottom text region. The lower tier still requires bottom-row patch
        // consensus, so bright floors with only a white-box signature stay out.
        proto_name == "dialog_wait_spinner"
            && bottom_white_frac >= 0.55
            && bottom_left_luma >= 0.80
            && bottom_right_luma >= 0.80
            && (score >= 0.80 || (score >= 0.60 && bottom_arena_family == "dialog"))
    }

    /// The pilot chose this door as its goal, so "enter?" is answered with Yes.
    /// The default No sent it away and the door was then recorded as blocked.
    fn door_prompt_needs_yes(step: u64, until: Option<u64>) -> bool {
        until.is_some_and(|u| step <= u)
    }

    /// A door that was used before is open. An unknown one gets three presses.
    fn door_keeps_waiting(used_before: bool, presses: u32) -> bool {
        used_before || presses < 3
    }

    fn yes_no_repeat_needs_yes(stationary_turns: u32) -> bool {
        // Some story prompts loop on NO (for example, an NPC insisting that
        // the player accept a request). Escalate to YES only after the same
        // position has shown the prompt for several turns.
        stationary_turns >= 6
    }

    fn visual_yes_no_prompt(vis: &VisionEval) -> bool {
        // Standard Gen-3 Yes/No windows occupy the upper-right, above the
        // bottom text box. A normal dialog has no such second white box.
        vis.proto_name == "dialog_wait_spinner"
            && vis.bottom_white_frac >= 0.55
            && vis.bottom_left_luma >= 0.80
            && vis.bottom_right_luma >= 0.80
            && (0.35..=0.75).contains(&vis.upper_right_white_frac)
    }

    fn bright_editor_state(vis: &VisionEval) -> Option<BrightEditorState> {
        // Full-screen word/phrase editors are bright, have a bottom instruction
        // box, and an upper-right white panel. This is a layout signature, not a
        // stage or map rule. Confirmation/quit prompts have a taller white box.
        if vis.mean_luma < 0.75
            || vis.bottom_white_frac < 0.55
            || !(0.25..=0.75).contains(&vis.upper_right_white_frac)
        {
            return None;
        }
        if vis.screen_family == "start_menu"
            && vis.proto_name == "modal_cancel_no"
            && vis.bottom_arena_family == "start_menu"
        {
            return Some(BrightEditorState::Confirm);
        }
        if vis.screen_family == "modal_confirm" && vis.proto_name == "modal_confirm_yes" {
            if vis.bottom_white_frac >= 0.80 {
                Some(BrightEditorState::Confirm)
            } else {
                Some(BrightEditorState::Main)
            }
        } else if vis.screen_family == "dialog"
            && vis.proto_name == "field_path_progress"
            && vis.mean_luma >= 0.84
            && vis.bottom_white_frac < 0.80
            && vis.bottom_left_luma >= 0.85
            && vis.bottom_right_luma >= 0.80
            && vis.upper_right_white_frac <= 0.45
            && vis.upper_text_frac >= 0.004
        {
            Some(BrightEditorState::WordGrid)
        } else {
            None
        }
    }

    fn bright_editor_action(vis: &VisionEval) -> Option<Vec<Button>> {
        match Self::bright_editor_state(vis)? {
            BrightEditorState::WordGrid => Some(vec![Button::B]),
            BrightEditorState::Confirm => Some(vec![Button::Up, Button::A]),
            BrightEditorState::Main => {
                if vis.upper_text_frac >= 0.015 {
                    // Open the editor's delete-all confirmation first.
                    Some(vec![Button::Up, Button::A])
                } else {
                    // Empty editor: B opens the quit confirmation.
                    Some(vec![Button::B])
                }
            }
        }
    }

    fn ram_world_has_cached_map(cur_loc_key: &str, cached_map_key: Option<&str>) -> bool {
        // RAM location can come from battery-save data while the visual scene
        // is still title/intro. A matching cached Porymap is evidence that the
        // RAM location belongs to the active overworld, not title/save preview.
        !cur_loc_key.is_empty() && cached_map_key == Some(cur_loc_key)
    }

    /// W1 T0 guard boundary: a black-fade CaptureGuard may be exempted only when
    /// the RAM location matches the cached Porymap graph (active world). Dark
    /// gyms/caves (e.g. Dewford Gym mean_luma=0.0172) are valid active worlds;
    /// a black title/fade frame without a matching graph stays guarded.
    fn capture_guard_active_world_exempt(
        mean_luma: f32,
        center_luma: f32,
        ram_loc_key: &str,
        cached_map_key: Option<&str>,
    ) -> bool {
        capture_guard_blocks(mean_luma, center_luma)
            && Self::ram_world_has_cached_map(ram_loc_key, cached_map_key)
    }

    fn should_wait_for_ram_map(
        party_size: usize,
        has_dl: bool,
        in_battle: bool,
        ram_world_active: bool,
        strong_visual_dialog: bool,
    ) -> bool {
        // A transient map/Porymap read failure during active overworld play is
        // not a title/cutscene. With an empty party there is no RAM dialog to
        // justify A/Start input, so wait for the next map frame instead. Strong
        // visual dialog evidence overrides the wait so real dialogs can advance.
        party_size == 0 && !has_dl && !in_battle && ram_world_active && !strong_visual_dialog
    }

    fn dialog_should_sidestep(
        has_dl: bool,
        is_white_dialog_box: bool,
        same_pos_dialog_turns: u32,
        dialog_streak: u32,
        esc_turns: u32,
    ) -> bool {
        // RAM text is the strongest dialog evidence. A white box can be a bright
        // floor false positive, so allow a longer grace period before stepping
        // off; without any hard evidence, escape sooner.
        !has_dl
            && (same_pos_dialog_turns
                >= esc_turns.saturating_add(if is_white_dialog_box { 8 } else { 4 })
                || dialog_streak >= if is_white_dialog_box { 20 } else { 12 })
    }

    fn advance_or_escape_dialog(
        &mut self,
        party_size: usize,
        has_map: bool,
        in_heal_center: bool,
        need_heal_flag: bool,
        lvup_active: bool,
        has_dl: bool,
        is_white_dialog_box: bool,
        sidestep: Option<Button>,
        stationary_turns: u32,
    ) -> Result<()> {
        // Hold still for a few iterations after advancing a message box so an
        // immediately-following msgbox can appear (see dialog_grace_iters).
        self.dialog_grace_iters = DIALOG_GRACE_ITERS;
        let esc_turns = if party_size == 0 {
            25
        } else if in_heal_center && need_heal_flag {
            45
        } else {
            18
        };
        let stuck_in_ui = stationary_turns >= esc_turns
            || (party_size > 0 && !(in_heal_center && need_heal_flag) && self.ui_streak >= 55);
        if !lvup_active
            && Self::dialog_should_sidestep(
                has_dl,
                is_white_dialog_box,
                stationary_turns,
                self.dialog_streak,
                esc_turns,
            )
        {
            if let Some(btn) = sidestep {
                self.last_dir = btn;
                self.last_action_was_move = true;
                self.send_and_wait(&[btn], Some(10), Some(8), "model_dialog_sidestep")?;
                return Ok(());
            }
        }
        if !lvup_active && party_size > 0 && stationary_turns >= 24 && stationary_turns % 8 == 0 {
            self.send_and_wait(
                &[Button::Start, Button::A],
                Some(5),
                Some(10),
                "model_modal_start_escape",
            )
        } else if !lvup_active
            && (party_size > 0 || has_map)
            && stuck_in_ui
            && stationary_turns % 4 != 3
        {
            self.send_and_wait(&[Button::B; 4], Some(4), Some(14), "model_dialog_b_escape")
        } else {
            self.send_and_wait(&[Button::A], Some(4), Some(3), "model_dialog_a")
        }
    }

    /// Does a script, a menu, a door or the return from a battle hold the controls on the
    /// field? `None` when the server does not say.
    fn controls_locked(st: &Value) -> Option<bool> {
        st["game"]["controls_locked"].as_bool()
    }

    /// Waits for whatever may follow a closed text box: another box, a battle, a scripted
    /// walk. It ends as soon as something shows up, or when the game gives the controls
    /// back. Without that signal the field has to be quiet for 50 ms per turn asked for.
    fn hold_for_next_box(&mut self) -> Result<()> {
        let turns = std::mem::take(&mut self.dialog_grace_iters);
        self.wait_for_controls(turns)?;
        // This decision counted one standing turn; the rest were waited out in it.
        let rest = turns.saturating_sub(1);
        self.stationary_turns = self.stationary_turns.saturating_add(rest);
        self.credited_waits = self.credited_waits.saturating_add(turns);
        self.steps_since_progress = self.steps_since_progress.saturating_add(rest);
        self.story_ticks = self.story_ticks.saturating_add(rest);
        Ok(())
    }

    /// Turns on this tile that were not waited on purpose. A long talk with short gaps
    /// between its boxes counted as being stuck, and was answered with B, which means No.
    fn idle_turns(&self, party_size: usize) -> u32 {
        if party_size == 0 {
            self.stationary_turns
        } else {
            self.stationary_turns.saturating_sub(self.credited_waits)
        }
    }

    fn wait_for_controls(&mut self, turns: u32) -> Result<()> {
        let quiet_enough = std::time::Duration::from_millis(50 * u64::from(turns));
        let started = Instant::now();
        let mut quiet: Option<(Instant, String, f32, f32)> = None;
        let mut free_looks = 0u8;
        while started.elapsed() < quiet_enough * 3 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let Ok(st) = self.client.get_state() else { break };
            let frame = st["visual"]["screenshot_base64"]
                .as_str()
                .and_then(|b| pp_bridge::decode_b64_png(b).ok());
            let Some((w, h, rgb)) = frame else { break };
            let vis = self.models.eval_frame(&rgb, w, h)?;
            if Self::is_vision_dialog(&st, &vis)
                || st["game"]["is_in_battle"].as_bool() == Some(true)
                || vis.screen_family != "field_overworld"
            {
                break;
            }
            if let Some(locked) = Self::controls_locked(&st) {
                // Twice, because a map script may take over in the very next frame.
                free_looks = if locked { 0 } else { free_looks + 1 };
                if free_looks >= 2 {
                    break;
                }
                continue;
            }
            let at = format!("{} {}", st["player"]["location"], st["player"]["position"]);
            let same = quiet.as_ref().filter(|(_, spot, mean, center)| {
                *spot == at
                    && (mean - vis.mean_luma).abs() < 0.012
                    && (center - vis.center_luma).abs() < 0.015
            });
            match same {
                Some((since, ..)) if since.elapsed() >= quiet_enough => break,
                Some(_) => {}
                None => quiet = Some((Instant::now(), at, vis.mean_luma, vis.center_luma)),
            }
        }
        Ok(())
    }

    fn advance_battle_nonmenu(&mut self) -> Result<()> {
        // A is only safe while a level-up has something to accept. Anywhere else
        // it picks whatever the cursor is on: the last move, or "Yes" when a
        // trainer asks whether to switch before the next opponent.
        match self.level_up_prompt {
            LevelUpPrompt::PressA => {
                return self.send_and_wait(&[Button::A; 4], Some(4), Some(4), "model_battle_evo_a");
            }
            LevelUpPrompt::Decline if self.level_up_declines < 10 => {
                // "Make room for it?" B, "Stop learning it?" A.
                self.level_up_declines += 1;
                self.send_and_wait(&[Button::B], Some(4), Some(40), "model_battle_decline_b")?;
                return self.send_and_wait(
                    &[Button::A],
                    Some(4),
                    Some(60),
                    "model_battle_decline_a",
                );
            }
            _ => {}
        }
        if self.battle_nonmenu_streak >= 12 && self.battle_nonmenu_streak % 7 == 0 {
            // Long non-menu streak in battle: the luma-based action-menu classifier
            // can miss a menu (borderline luma). Probe the FIGHT sequence; if the
            // action menu is up this opens the moves menu.
            return self.send_and_wait(
                &[Button::Up, Button::Left, Button::A],
                Some(4),
                Some(8),
                "model_battle_fight_probe",
            );
        }
        if self.battle_nonmenu_streak >= 6 && self.battle_nonmenu_streak % 3 == 0 {
            self.send_and_wait(&[Button::B], Some(4), Some(20), "model_battle_unstick_b")?;
            self.send_and_wait(&[Button::A], Some(4), Some(14), "model_battle_unstick_a")
        } else {
            self.send_and_wait(&[Button::B; 8], Some(3), Some(3), "model_battle_advance")
        }
    }

    fn hidden_window_is_a_question(step: u64, talk_step: u64, confirms: u8) -> bool {
        talk_step > 0 && step.saturating_sub(talk_step) <= 4 && confirms < 3
    }

    /// The server sends no grid during battles. While the cached map of the same
    /// place bridges the gap this is not a map without a grid; counting it
    /// locked a gym to the visual stand-in after one long leader battle.
    fn note_missing_grid(counts: &mut HashMap<String, u8>, loc: &str, bridged_by_cache: bool) {
        if !loc.is_empty() && !bridged_by_cache {
            let c = counts.entry(loc.to_string()).or_insert(0);
            *c = c.saturating_add(1);
        }
    }

    /// Did the battle end in a whiteout? Losing always moves the player to a
    /// healing place, so when the location is known and unchanged, a refilled
    /// HP bar (level-up, story heal) is not a loss.
    fn battle_was_lost(
        from: &str,
        now: &str,
        min_hp_ratio: f32,
        hp_before: f32,
        hp_after: f32,
    ) -> bool {
        if min_hp_ratio <= 0.01 {
            return true;
        }
        if from.is_empty() || now.is_empty() {
            return hp_before < 0.95 && hp_after >= 0.99;
        }
        // A scripted battle can also end somewhere else (the first battle, a
        // catching tutorial), but then the party is still in good shape.
        from != now && min_hp_ratio < 0.5
    }

    /// Trainers with a line of sight who stand next to the player. Leaders and story
    /// characters carry no trainer type and are left out: they do speak again.
    fn adjacent_line_trainers(map: &LiveMapData) -> Vec<String> {
        map.real_objects()
            .into_iter()
            .filter(|o| (o.x - map.player.0).abs() + (o.y - map.player.1).abs() == 1)
            .filter(|o| {
                o.trainer_type.starts_with("TRAINER_TYPE_") && o.trainer_type != "TRAINER_TYPE_NONE"
            })
            .map(|o| DynamicWorldGraph::obj_key(&map.map_key, o))
            .collect()
    }

    /// Key of the scripted (non line-of-sight) character standing next to the
    /// player when a battle starts. Ordinary route/gym trainers carry a trainer
    /// type; story opponents do not. An adjacent ordinary trainer makes the
    /// opponent ambiguous, so it yields `None`.
    fn adjacent_story_opponent(map: &LiveMapData, at: (i32, i32)) -> Option<String> {
        let adjacent: Vec<_> = map
            .real_objects()
            .into_iter()
            .filter(|o| (o.x - at.0).abs() + (o.y - at.1).abs() == 1)
            .filter(|o| !o.graphics_id.contains("ITEM_BALL"))
            .collect();
        let scripted =
            |t: &str| t.is_empty() || t == "TRAINER_TYPE_NONE";
        if adjacent.iter().any(|o| !scripted(&o.trainer_type)) {
            return None;
        }
        adjacent
            .first()
            .map(|o| DynamicWorldGraph::obj_key(&map.map_key, o))
    }

    pub fn completed_from_state(state: &Value) -> Option<HashSet<String>> {
        let obj = state.get("milestones")?.as_object()?;
        let mut out = HashSet::new();
        for (name, val) in obj {
            if val["completed"].as_bool().unwrap_or(false) {
                out.insert(name.clone());
            }
        }
        Some(out)
    }

    pub fn completed_set(&self) -> Result<HashSet<String>> {
        let m = self.client.get_milestones()?;
        let mut out = HashSet::new();
        if let Some(arr) = m["milestones"].as_array() {
            for item in arr {
                if item["completed"].as_bool().unwrap_or(false) {
                    if let Some(name) = item["name"].as_str().or_else(|| item["id"].as_str()) {
                        out.insert(name.to_string());
                    }
                }
            }
        }
        Ok(out)
    }

    fn party_atk_pp_and_drain(state: &Value, dex: &Gen3DexDb) -> (u32, bool, bool) {
        let party = state["player"]["party"]
            .as_array()
            .or_else(|| state["game"]["party"].as_array());
        let Some(lead) = party.and_then(|p| p.first()) else {
            return (20, false, false);
        };
        let (mt1, mt2) = dex
            .species_types(lead["species_name"].as_str().unwrap_or(""))
            .unwrap_or((PType::Normal, None));
        let moves = lead["moves"].as_array();
        let pps = lead["move_pp"].as_array();
        let mut total_pp = 0u32;
        let mut has_drain = false;
        let mut has_stab = false;
        let mut stab_pp = 0u32;
        if let Some(mvs) = moves {
            for (i, mv_v) in mvs.iter().take(4).enumerate() {
                let mv = mv_v.as_str().unwrap_or("").trim();
                if mv.is_empty() || mv.eq_ignore_ascii_case("NONE") {
                    continue;
                }
                let (t, pw, is_drain) = dex.move_info(mv);
                if is_drain {
                    has_drain = true;
                }
                if pw > 0.0 {
                    let pp = pps
                        .and_then(|a| a.get(i))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                    total_pp += pp;
                    if t != PType::Normal && (t == mt1 || Some(t) == mt2) {
                        has_stab = true;
                        stab_pp += pp;
                    }
                }
            }
        }
        (total_pp, has_drain, has_stab && stab_pp <= 3)
    }

    fn badges_from_state(state: &Value) -> u32 {
        let b = &state["game"]["badges"];
        if let Some(arr) = b.as_array() {
            arr.iter()
                .filter(|v| {
                    v.as_bool().unwrap_or(false) || v.as_str().is_some_and(|s| !s.is_empty())
                })
                .count() as u32
        } else if let Some(n) = b.as_u64() {
            n as u32
        } else {
            state["player"]["badges"]
                .as_array()
                .map(|a| a.len() as u32)
                .unwrap_or(0)
        }
    }

    fn money_from_state(state: &Value) -> u32 {
        state["game"]["money"]
            .as_u64()
            .or_else(|| state["player"]["money"].as_u64())
            .unwrap_or(0) as u32
    }

    /// Everything in the item pocket, so that any item used on the field is noticed.
    fn item_pocket_total(state: &Value) -> Option<u32> {
        let items = state["player"]["inventory"]["items"].as_array();
        // The state leaves the inventory out once every pocket is empty. Without a party
        // as well, it was simply not read.
        if items.is_none() && state["player"]["party"].as_array().is_none() {
            return None;
        }
        Some(
            items
                .into_iter()
                .flatten()
                .map(|i| i["quantity"].as_u64().unwrap_or(0) as u32)
                .sum(),
        )
    }

    /// Returns `(total_potions, first_potion_slot, total_revives, first_revive_slot, bag_items_slots, has_sellable_loot)`.
    fn inventory_summary(
        state: &Value,
        dex: &Gen3DexDb,
    ) -> (u32, Option<usize>, u32, Option<usize>, usize, bool) {
        let items = state["player"]["inventory"]["items"]
            .as_array()
            .or_else(|| state["game"]["items"].as_array());
        let Some(items) = items else {
            return (0, None, 0, None, 0, false);
        };
        let mut total_potions = 0u32;
        let mut first_potion_slot = None;
        let mut total_revives = 0u32;
        let mut first_revive_slot = None;
        let mut has_loot = false;
        for (idx, it) in items.iter().enumerate() {
            let nm = it["name"]
                .as_str()
                .or_else(|| it["item"].as_str())
                .unwrap_or("");
            let qty = it["quantity"]
                .as_u64()
                .or_else(|| it["count"].as_u64())
                .unwrap_or(1) as u32;
            match dex.item_kind(nm) {
                ItemKind::HealHp => {
                    total_potions += qty;
                    if first_potion_slot.is_none() {
                        first_potion_slot = Some(idx);
                    }
                }
                ItemKind::Revive => {
                    total_revives += qty;
                    if first_revive_slot.is_none() {
                        first_revive_slot = Some(idx);
                    }
                }
                ItemKind::SellLoot => has_loot = true,
                _ => {}
            }
        }
        (
            total_potions,
            first_potion_slot,
            total_revives,
            first_revive_slot,
            items.len(),
            has_loot,
        )
    }

    /// Returns `(active_hp_ratio, lowest_alive_ratio, first_fainted_idx, lowest_alive_idx)` across party slots.
    fn party_heal_targets(state: &Value) -> (f32, f32, Option<usize>, Option<usize>) {
        let party = state["player"]["party"]
            .as_array()
            .or_else(|| state["game"]["party"].as_array());
        let mut lowest_alive_ratio = 1.0f32;
        let mut first_alive_ratio: Option<f32> = None;
        let mut first_fainted_idx = None;
        let mut lowest_alive_idx = None;
        if let Some(arr) = party {
            for (idx, m) in arr.iter().enumerate() {
                let hp = m["current_hp"].as_f64().unwrap_or(0.0).max(0.0) as f32;
                let mx = (m["max_hp"].as_f64().unwrap_or(1.0) as f32).max(1.0);
                if hp <= 0.0 {
                    if first_fainted_idx.is_none() {
                        first_fainted_idx = Some(idx);
                    }
                } else {
                    let r = (hp / mx).clamp(0.0, 1.0);
                    if first_alive_ratio.is_none() {
                        first_alive_ratio = Some(r);
                    }
                    if hp < mx && (lowest_alive_idx.is_none() || r < lowest_alive_ratio) {
                        lowest_alive_ratio = r;
                        lowest_alive_idx = Some(idx);
                    }
                }
            }
        }
        let active_hp_ratio = state
            .get("game")
            .and_then(|g| g.get("battle_info"))
            .and_then(|b| b.get("player_pokemon"))
            .and_then(|m| {
                let mx = m["max_hp"].as_f64()?;
                let hp = m["current_hp"].as_f64().unwrap_or(0.0);
                if mx <= 0.0 || hp <= 0.0 {
                    return None;
                }
                Some((hp / mx) as f32)
            })
            .unwrap_or_else(|| first_alive_ratio.unwrap_or(0.0))
            .clamp(0.0, 1.0);
        (
            active_hp_ratio,
            lowest_alive_ratio,
            first_fainted_idx,
            lowest_alive_idx,
        )
    }

    fn advance_indoor_memory_state(
        mem_map: &mut String,
        last_xy: &mut Option<(i32, i32)>,
        prev_act: &mut char,
        hist: &mut VecDeque<char>,
        tile_visits: &mut HashMap<(i32, i32), u8>,
        recent: &mut Vec<(String, (i32, i32), Button)>,
        map_key: &str,
        pos: (i32, i32),
        last_dir: Button,
    ) -> (char, u8, String) {
        let jumped = last_xy.is_some_and(|(lx, ly)| (lx - pos.0).abs() + (ly - pos.1).abs() >= 4);
        if *mem_map != map_key || jumped {
            *mem_map = map_key.to_string();
            *prev_act = 'n';
            *hist = VecDeque::from(['n', 'n', 'n']);
            tile_visits.clear();
            recent.clear();
        } else if let Some((mut cx, mut cy)) = *last_xy {
            // Step orthogonal components so the final step aligns with `last_dir` when both axes moved.
            let axes: [(bool, i32); 2] = if matches!(last_dir, Button::Up | Button::Down) {
                [(true, pos.0 - cx), (false, pos.1 - cy)]
            } else {
                [(false, pos.1 - cy), (true, pos.0 - cx)]
            };
            for (is_x, delta) in axes {
                if delta == 0 {
                    continue;
                }
                let (sdx, sdy, ch) = match (is_x, delta > 0) {
                    (true, true) => (1, 0, 'r'),
                    (true, false) => (-1, 0, 'l'),
                    (false, true) => (0, 1, 'd'),
                    (false, false) => (0, -1, 'u'),
                };
                for _ in 0..delta.abs() {
                    let e = tile_visits.entry((cx, cy)).or_insert(0);
                    *e = (*e).saturating_add(1).min(3);
                    *prev_act = ch;
                    if hist.len() >= 3 {
                        hist.pop_front();
                    }
                    hist.push_back(ch);
                    cx += sdx;
                    cy += sdy;
                }
            }
        }
        *last_xy = Some(pos);
        let vc = tile_visits.get(&pos).copied().unwrap_or(0).min(3);
        let h3: String = hist.iter().collect();
        (*prev_act, vc, h3)
    }

    fn sync_indoor_memory(&mut self, map_key: &str, pos: (i32, i32)) -> (char, u8, String) {
        Self::advance_indoor_memory_state(
            &mut self.indoor_mem_map,
            &mut self.indoor_mem_last_xy,
            &mut self.indoor_prev_act,
            &mut self.indoor_hist,
            &mut self.indoor_tile_visits,
            &mut self.indoor_policy_recent,
            map_key,
            pos,
            self.last_dir,
        )
    }

    fn record_indoor_action(&mut self, map_key: &str, pos: (i32, i32), ch: char) {
        let _ = self.sync_indoor_memory(map_key, pos);
        let entry = self.indoor_tile_visits.entry(pos).or_insert(0);
        *entry = (*entry).saturating_add(1).min(3);
        self.indoor_prev_act = ch;
        if self.indoor_hist.len() >= 3 {
            self.indoor_hist.pop_front();
        }
        self.indoor_hist.push_back(ch);
    }

    fn execute_battle_moves_turn(
        &mut self,
        st: &Value,
        active_pp_sum: u32,
        in_arena_fight: bool,
        reflex_label: Option<&str>,
    ) -> Result<()> {
        let who = usize::from(ordering_partner(st).is_some());
        if active_pp_sum == 0 {
            self.last_battle_pp_sum[who] = 0;
            self.stale_move_turns[who] = 0;
            self.last_move_slot[who] = None;
            self.battle_move_turns += 1;
            self.send_and_wait(
                &[Button::A, Button::A],
                Some(4),
                Some(8),
                "model_battle_struggle",
            )?;
            return Ok(());
        }
        if self.battle_move_turns > 0 && active_pp_sum == self.last_battle_pp_sum[who] {
            self.stale_move_turns[who] += 1;
        } else {
            self.stale_move_turns[who] = 0;
            self.last_move_slot[who] = None;
        }
        self.last_battle_pp_sum[who] = active_pp_sum;
        if self.stale_move_turns[who] >= 3 {
            self.stale_move_turns[who] = 0;
            self.last_move_slot[who] = None;
            self.send_and_wait(
                &[Button::B, Button::B, Button::B],
                Some(4),
                Some(6),
                "model_battle_submenu_escape",
            )?;
            return Ok(());
        }
        let blocked_slot = (self.stale_move_turns[who] >= 1)
            .then_some(self.last_move_slot[who])
            .flatten();
        let idx = best_move_slot(
            st,
            &self.models.dex,
            self.battle_move_turns,
            in_arena_fight,
            blocked_slot,
        );
        let idx = self.weigh_move_by_effect(st, idx, blocked_slot);
        self.last_move_slot[who] = Some(idx);
        self.menu_backouts = 0;
        self.battle_move_turns += 1;
        let (d1, d2) = move_dirs(idx);
        if let Some(lbl) = reflex_label {
            let rk = ReflexKey {
                screen: ScreenKind::BattleMoves,
                prototype_key_hash: idx as u64,
                layout_variant: 0,
                polarity: Polarity::Battle,
                semantic_target: lbl.to_string(),
            };
            self.reflex.observe(&rk, &[d1, d2, Button::A], true, true);
        }
        self.healed_since_move[who] = false;
        self.send_and_wait(
            &[d1, d2, Button::A, Button::A],
            Some(4),
            Some(8),
            "model_battle_move",
        )
    }

    /// Replaces the usual move when the opponent's HP bar showed that it does little,
    /// and notes the move that is about to be sent so that its effect can be seen.
    fn weigh_move_by_effect(
        &mut self,
        st: &Value,
        usual: usize,
        blocked_slot: Option<usize>,
    ) -> usize {
        let Some(mon) = active_battler(st) else {
            return usual;
        };
        let options = move_options(mon, &self.models.dex, blocked_slot);
        let slot = self.move_memory.pick(self.foe_plate, &options, usual);
        if slot != usual && std::env::var_os("PP_NAV_DEBUG").is_some() {
            if let Some(p) = self.foe_plate {
                let worth: Vec<String> = options
                    .iter()
                    .map(|o| format!("{}:{:.2}", o.slot, self.move_memory.expected(p.mark, o)))
                    .collect();
                eprintln!(
                    "[MOVE_PICK step={} user={} foe={:04x} foe_hp={:.2} usual={usual} pick={slot} worth={worth:?}]",
                    self.steps,
                    battler_name(mon),
                    p.mark & 0xffff,
                    p.hp,
                );
            }
        }
        if let Some(option) = options.iter().find(|o| o.slot == slot) {
            let pp = battler_pp(mon).get(slot).copied().unwrap_or(0);
            self.move_memory
                .sent(self.foe_plate, *option, battler_name(mon), pp);
        }
        slot
    }

    fn is_indoor_policy_room(m: &LiveMapData) -> bool {
        m.connections.is_empty() && !m.has_service_counter() && (m.width * m.height) <= 1800
    }

    /// Normalizes the vision classifier's screen family against RAM battle/dialog ground truth.
    fn effective_screen_family(
        in_battle: bool,
        is_battle_moves_menu: bool,
        vis_family: &str,
        has_dl: bool,
        is_white_dialog_box: bool,
        party_size: usize,
    ) -> &str {
        // Bright floors can satisfy the white-box heuristic. For an empty
        // party, only RAM dialog text is allowed to promote the screen to a
        // dialog; otherwise the intro can be trapped in a dialog A loop.
        let white_dialog = party_size > 0 && is_white_dialog_box;
        if in_battle {
            if is_battle_moves_menu {
                "battle_moves"
            } else {
                "battle_root"
            }
        } else if matches!(vis_family, "battle_root" | "battle_moves") {
            if has_dl || white_dialog {
                "dialog"
            } else {
                "field_overworld"
            }
        } else if vis_family == "field_overworld" && (has_dl || white_dialog) {
            "dialog"
        } else if vis_family == "shop_modal" {
            "shop_modal_4depth"
        } else {
            vis_family
        }
    }

    /// Is the way through a door over? The game keeps the controls until the player has
    /// arrived, so two looks with free controls settle it, even in a dark cave.
    fn arrival_over(
        locked: Option<bool>,
        free_looks: u8,
        saw_dark: bool,
        stable_bright: u8,
    ) -> bool {
        match locked {
            Some(_) => free_looks >= 2,
            None => Self::warp_settle_done(saw_dark, stable_bright),
        }
    }

    fn warp_settle_done(saw_dark: bool, stable_bright: u8) -> bool {
        // The fade is usually over before the first look at this speed. Six looks are
        // about 400 frames on the same tile of the same map; any movement starts over.
        (saw_dark && stable_bright >= 2) || (!saw_dark && stable_bright >= 6)
    }

    /// Pick the least-visited walkable neighbor, avoiding warps and immediate reversal.
    fn select_sidestep_dir(
        map: &LiveMapData,
        graph: &DynamicWorldGraph,
        last_dir: Button,
        avoid_last_dir: bool,
    ) -> Option<Button> {
        let rev_dir = match last_dir {
            Button::Up => Button::Down,
            Button::Down => Button::Up,
            Button::Left => Button::Right,
            Button::Right => Button::Left,
            other => other,
        };
        let dirs = [
            (0, -1, Button::Up),
            (0, 1, Button::Down),
            (-1, 0, Button::Left),
            (1, 0, Button::Right),
        ];
        let pick_with = |strict_non_blocker: bool| -> Option<Button> {
            dirs.iter()
                .copied()
                .filter_map(|(dx, dy, b)| {
                    let (nx, ny) = (map.player.0 + dx, map.player.1 + dy);
                    let cell = map.cell(nx, ny)?;
                    if !LiveMapData::is_walkable_tile(cell) {
                        return None;
                    }
                    let is_warp = matches!(cell, 'D' | 'S')
                        || map.warps.iter().any(|w| (w.x, w.y) == (nx, ny));
                    if strict_non_blocker
                        && (is_warp
                            || graph
                                .virtual_obstacles
                                .contains(&(map.map_key.clone(), nx, ny))
                            || graph.blocked_moves.contains(&(
                                map.map_key.clone(),
                                map.player.0,
                                map.player.1,
                                nx,
                                ny,
                            ))
                            || map.real_objects().iter().any(|o| (o.x, o.y) == (nx, ny)))
                    {
                        return None;
                    }
                    let heat_bin = (graph
                        .visit_heat
                        .get(&(map.map_key.clone(), nx, ny))
                        .copied()
                        .unwrap_or(0.0)
                        * 10.0)
                        .round() as i32;
                    let is_rev = (b == rev_dir) as u8;
                    let is_avoid = (avoid_last_dir && b == last_dir) as u8;
                    Some(((is_warp as u8, heat_bin, is_rev, is_avoid), b))
                })
                .min_by_key(|(k, _)| *k)
                .map(|(_, b)| b)
        };
        pick_with(true).or_else(|| pick_with(false))
    }

    fn pick_sidestep_button(&self, map: &LiveMapData, avoid_last_dir: bool) -> Option<Button> {
        Self::select_sidestep_dir(map, &self.graph, self.last_dir, avoid_last_dir)
    }

    fn unbox_should_press_b(is_white_dialog_box: bool, is_real_ui: bool, streak: u32) -> bool {
        // A real dialog normally closes on the first B. If the same tile
        // still reports UI on the next unbox, treat it as a possible vision
        // false positive and fall through to menu/sidestep recovery instead
        // of pressing B forever.
        (is_white_dialog_box || is_real_ui) && streak < 2
    }

    fn next_unbox_streak(
        last_unbox_reset: &mut Option<(String, (i32, i32))>,
        unbox_reset_streak: &mut u32,
        map_key: &str,
        player: (i32, i32),
    ) -> u32 {
        if last_unbox_reset
            .as_ref()
            .is_some_and(|(m, xy)| m == map_key && *xy == player)
        {
            *unbox_reset_streak = unbox_reset_streak.saturating_add(1);
        } else {
            *last_unbox_reset = Some((map_key.to_string(), player));
            *unbox_reset_streak = 1;
        }
        *unbox_reset_streak
    }

    fn should_count_stuck(has_dl: bool, last_action_was_move: bool) -> bool {
        // A visual-only dialog/white box must not hide a stationary A-button
        // loop. RAM text is the only evidence that keeps A-only no-progress
        // from incrementing the stuck counter.
        !has_dl || last_action_was_move
    }

    fn step_dialog_counters(
        dlg_txt: &str,
        prev_dlg_text: &mut String,
        same_pos_dialog_turns: &mut u32,
        modal_streak: &mut u32,
        is_real_ui: bool,
        same_xy: bool,
    ) -> bool {
        let trimmed = dlg_txt.trim();
        let dlg_changed = !trimmed.is_empty() && trimmed != prev_dlg_text.as_str();
        if !trimmed.is_empty() {
            *prev_dlg_text = trimmed.to_string();
        } else if !is_real_ui {
            prev_dlg_text.clear();
        }
        if dlg_changed {
            *same_pos_dialog_turns = 0;
            *modal_streak = 0;
        } else if is_real_ui && same_xy {
            *same_pos_dialog_turns += 1;
        } else {
            *same_pos_dialog_turns = 0;
        }
        dlg_changed
    }

    fn finish_obj_interact(
        &mut self,
        map_key: &str,
        indoor_room: bool,
        obj_key: String,
        obj_xy: Option<(i32, i32)>,
    ) -> bool {
        let opened = if let Ok(fr2) = self.client.frame_once() {
            if let Ok(vis2) = self.models.eval_frame(&fr2.rgb, fr2.w, fr2.h) {
                let white2 = vis2.bottom_left_luma >= 0.76 && vis2.bottom_right_luma >= 0.76;
                white2 || vis2.mean_luma < 0.04 || vis2.screen_family != "field_overworld"
            } else {
                true
            }
        } else {
            true
        };
        let tries = self.interact_attempts.entry(obj_key.clone()).or_insert(0);
        *tries += 1;
        if !opened && *tries >= 2 {
            if let Some(pt) = obj_xy {
                if self.use_visual_slam {
                    self.slam.mark_false_live_npc(map_key, pt);
                }
            }
        }
        // One dialog retry: a short msgbox can be the first of two consecutive
        // msgboxes (Briney SailingIntro: WaitUpPeeko -> ItsYouLetsSailToDewford
        // MSGBOX_YESNO). The pilot may sample the gap and walk away, so do not
        // permanently mark the object interacted after the first dialog — allow
        // one more talk. The second dialog (or the third failed try) marks it.
        // Two characters on a loop pass the same tile: the first answers may
        // all come from the other one (Peeko instead of Mr. Briney).
        let patrol = indoor_room
            && self
                .cached_map
                .as_ref()
                .is_some_and(|m| m.map_key == map_key && m.is_patrolling_key(&obj_key));
        let (dialog_done, failed_done) = if patrol {
            // Presses into the empty tile are waiting, not talking: count the
            // answers alone, or one word from Peeko ends the wait.
            let answers = self.patrol_answers.entry(obj_key.clone()).or_insert(0);
            *answers += opened as u32;
            (opened && *answers >= 8, !opened && *tries >= 60)
        } else {
            (opened && *tries >= 2, !opened && *tries >= 3)
        };
        if dialog_done || failed_done {
            self.graph.mark_interacted(obj_key, indoor_room);
            self.graph.sds.observe_outcome(opened, map_key, map_key);
        } else {
            self.graph.active_goal = None;
        }
        opened
    }

    fn try_adjacent_obj_interact(&mut self, map: &LiveMapData, live_only: bool) -> Result<bool> {
        let adj_obj = [
            (0, -1, Button::Up),
            (0, 1, Button::Down),
            (-1, 0, Button::Left),
            (1, 0, Button::Right),
        ]
        .into_iter()
        .find_map(|(dx, dy, b)| {
            let (ax, ay) = (map.player.0 + dx, map.player.1 + dy);
            map.real_objects()
                .iter()
                .find(|o| {
                    (o.x, o.y) == (ax, ay)
                        && (!live_only || o.movement_type == "VISUAL_LIVE_NPC")
                        && !self
                            .graph
                            .interacted_keys
                            .contains(&DynamicWorldGraph::obj_key(&map.map_key, o))
                })
                .map(|o| (b, DynamicWorldGraph::obj_key(&map.map_key, o), (o.x, o.y)))
        });
        let Some((face_btn, adj_key, obj_xy)) = adj_obj else {
            return Ok(false);
        };
        self.last_dir = face_btn;
        self.send_and_wait(&[face_btn], Some(6), Some(10), "model_face")?;
        self.send_and_wait(&[Button::A], Some(6), Some(16), "model_interact")?;
        self.talk_step = self.steps;
        self.talk_confirms = 0;
        self.stuck = 0;
        let opened = self.finish_obj_interact(
            &map.map_key,
            map.connections.is_empty(),
            adj_key,
            Some(obj_xy),
        );
        if opened && live_only {
            *self
                .room_live_npc_talks
                .entry(map.map_key.clone())
                .or_insert(0) += 1;
        }
        Ok(true)
    }

    fn is_vision_battle(vis: &VisionEval) -> bool {
        matches!(vis.screen_family, "battle_root" | "battle_moves")
            || vis.proto_name.starts_with("battle_party")
    }

    /// Beside the person the goal wants to talk to, a menu label on a plain field frame
    /// is a misreading: no menu is open. Working it anyway opened the START menu over
    /// and over and the talk never happened.
    fn talk_outranks_menu_label(near_interactable: u8, screen_family: &str, box_open: bool) -> bool {
        near_interactable == 1 && screen_family == "field_overworld" && !box_open
    }

    /// Does this edge lead back into the map it starts on? Ids read
    /// `MAP->warp:3:MAP@7,79`.
    fn is_same_map_door(edge_id: &str, map_key: &str) -> bool {
        edge_id
            .rsplit_once('@')
            .is_some_and(|(head, _)| head.ends_with(&format!(":{map_key}")))
    }

    fn has_hard_dialog_evidence(st: &Value) -> bool {
        !st["game"]["dialog_text"]
            .as_str()
            .unwrap_or("")
            .trim()
            .is_empty()
    }

    fn is_vision_dialog(st: &Value, vis: &VisionEval) -> bool {
        Self::has_hard_dialog_evidence(st)
            || (vis.bottom_white_frac >= 0.55
                && vis.bottom_left_luma >= 0.80
                && vis.bottom_right_luma >= 0.80)
    }

    fn transition_settle_interrupted(st: &Value, vis: &VisionEval) -> bool {
        // Weak visual-only bottom-box evidence must not trap the pilot in the
        // transition-settle early return: that path never reaches the normal
        // dialog-advance/escape logic. Only a battle or RAM-backed dialog is a
        // hard reason to defer the rest of the step.
        Self::is_vision_battle(vis) || Self::has_hard_dialog_evidence(st)
    }

    fn battle_anchor_moved(
        anchor_xy: Option<(i32, i32)>,
        anchor_loc: Option<&str>,
        cur_xy: Option<(i32, i32)>,
        cur_loc: &str,
    ) -> (bool, bool) {
        let pos_changed = anchor_xy.zip(cur_xy).is_some_and(|(a, b)| a != b);
        let loc_changed = anchor_loc.is_some_and(|l| !cur_loc.is_empty() && l != cur_loc);
        (pos_changed, loc_changed)
    }

    /// Pure-vision battle hysteresis with 2-frame entry confirmation and self-healing exit.
    #[allow(clippy::too_many_arguments)]
    fn step_vis_in_battle(
        vis_in_battle: &mut bool,
        battle_vis_streak: &mut u8,
        ow_exit_streak: &mut u8,
        non_battle_vis_streak: &mut u8,
        party_size: usize,
        vis: &VisionEval,
        is_clear_ow: bool,
        pos_changed: bool,
        loc_changed: bool,
        ram_in_battle: bool,
    ) -> (bool, bool) {
        // Iterations without one battle-like frame after which the RAM flag is
        // taken for stuck. The longest real scene without a battle screen stays
        // far below this.
        const RAM_FLAG_STUCK: u8 = 200;
        let vis_bat_now = Self::is_vision_battle(vis);
        let mut entered = false;
        let mut exited = false;
        if !*vis_in_battle {
            *ow_exit_streak = 0;
            *non_battle_vis_streak = 0;
            if party_size > 0 && vis_bat_now {
                *battle_vis_streak = battle_vis_streak.saturating_add(1);
                if (vis.screen_family == "battle_root"
                    && PilotModels::proto_family(&vis.proto_name) == "battle_root"
                    && vis.score >= 0.65
                    && vis.margin >= 0.08)
                    || *battle_vis_streak >= 2
                {
                    *vis_in_battle = true;
                    *battle_vis_streak = 0;
                    entered = true;
                }
            } else {
                *battle_vis_streak = 0;
            }
        } else {
            *battle_vis_streak = 0;
            if is_clear_ow {
                *ow_exit_streak = ow_exit_streak.saturating_add(1);
            } else {
                *ow_exit_streak = 0;
            }
            if !vis_bat_now && vis.mean_luma >= 0.08 && vis.mean_luma <= 0.88 {
                *non_battle_vis_streak = non_battle_vis_streak.saturating_add(1);
            } else if vis_bat_now {
                *non_battle_vis_streak = 0;
            }
            let looks_over = *ow_exit_streak >= 2
                || (is_clear_ow && vis.score >= 0.65 && vis.margin >= 0.08)
                || *non_battle_vis_streak >= 6
                || pos_changed
                || loc_changed;
            // Attack animations and the evolution scene can look like the field.
            // The game clears its own battle flag only when the field is back, so
            // while it is set the battle is not over, whatever the frame shows.
            // Leaving early opened the field menu in the middle of a fight.
            if looks_over && (!ram_in_battle || *non_battle_vis_streak >= RAM_FLAG_STUCK) {
                *vis_in_battle = false;
                *ow_exit_streak = 0;
                *non_battle_vis_streak = 0;
                exited = true;
            }
        }
        (entered, exited)
    }

    fn start_menu_bag_downs(
        bag_cursor_remembered: bool,
        learned_downs: Option<usize>,
        bag_fail_streak: u8,
    ) -> usize {
        if bag_cursor_remembered && bag_fail_streak == 0 {
            0
        } else if let Some(d) = learned_downs {
            d
        } else {
            [2, 1, 3][(bag_fail_streak as usize) % 3]
        }
    }

    fn bag_heal_retry_cooldown(bag_fail_streak: u8) -> u64 {
        if bag_fail_streak <= 6 {
            2
        } else {
            120
        }
    }

    #[cfg(test)]
    fn is_map_pos_out_of_bounds(m: &LiveMapData) -> bool {
        m.player.0 < 0 || m.player.0 >= m.width || m.player.1 < 0 || m.player.1 >= m.height
    }

    /// Low again right after a heal means the opponent takes back what an item
    /// gives, so another item only burns the turn: attack once in between.
    fn battle_heal_allowed(active_hp_ratio: f32, tries: u32, healed_since_move: bool) -> bool {
        active_hp_ratio <= 0.45 && tries < 4 && !healed_since_move
    }

    /// Bring a fainted mon back while the last one standing is healthy. Never two
    /// items in a row, for the same reason as `battle_heal_allowed`.
    fn battle_revive_allowed(
        alive: usize,
        fainted: usize,
        active_hp_ratio: f32,
        tries: u32,
        healed_since_move: bool,
    ) -> bool {
        alive == 1 && fainted > 0 && active_hp_ratio > 0.45 && tries < 4 && !healed_since_move
    }

    /// A lone member just short of its evolution is worth training right after the first
    /// lost match: the same level lost every rematch, the evolved form won them.
    fn level_worth_waiting_for(state: &Value, dex: &Gen3DexDb) -> Option<u32> {
        let party = Self::party_array(state).filter(|p| p.len() == 1)?;
        let level = party[0]["level"].as_u64()? as u32;
        let at = dex.evolve_level(party[0]["species_name"].as_str()?)?;
        (at > level && at - level <= 3).then_some(at)
    }

    fn party_array(state: &Value) -> Option<&Vec<Value>> {
        state["player"]["party"]
            .as_array()
            .or_else(|| state["game"]["party"].as_array())
            .filter(|p| !p.is_empty())
    }

    /// `(party size, sum of levels)`, or `None` while the party cannot be read.
    fn party_level_sum(state: &Value) -> Option<(usize, u32)> {
        let party = Self::party_array(state)?;
        let sum = party
            .iter()
            .map(|m| m["level"].as_u64().unwrap_or(0) as u32)
            .sum();
        Some((party.len(), sum))
    }

    fn party_leveled_up(before: Option<(usize, u32)>, now: Option<(usize, u32)>) -> bool {
        before
            .zip(now)
            .is_some_and(|((n0, s0), (n, s))| n == n0 && s > s0)
    }

    fn party_species_levels(state: &Value) -> Vec<(String, u32)> {
        Self::party_array(state)
            .map(|p| {
                p.iter()
                    .map(|m| {
                        (
                            m["species_name"].as_str().unwrap_or("").to_string(),
                            m["level"].as_u64().unwrap_or(0) as u32,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// What the text after a level-up may ask. `entry` is the party at the start of
    /// the battle: a member that is not in it has gained a level or evolved since.
    fn level_up_prompt_for(
        state: &Value,
        entry: &[(String, u32)],
        dex: &Gen3DexDb,
        just_leveled: bool,
        trainer_battle: bool,
        prize_paid: bool,
    ) -> LevelUpPrompt {
        let mut prompt = LevelUpPrompt::None;
        for m in Self::party_array(state).into_iter().flatten() {
            let species = m["species_name"].as_str().unwrap_or("");
            let level = m["level"].as_u64().unwrap_or(0) as u32;
            if level == 0 || entry.iter().any(|(s, l)| s == species && *l == level) {
                continue;
            }
            // The evolution scene comes after the battle: a wild one ends with the
            // level-up, a trainer first pays the prize.
            if dex.evolve_level(species).is_some_and(|at| level >= at)
                && (!trainer_battle || prize_paid)
            {
                return LevelUpPrompt::PressA;
            }
            if !just_leveled {
                continue;
            }
            let moves: Vec<&str> = m["moves"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            let full = moves.len() >= 4
                && moves
                    .iter()
                    .all(|k| !k.trim().is_empty() && !Gen3DexDb::same_move(k, "NONE"));
            if !full {
                continue; // A free slot takes the move without asking.
            }
            for new in dex.moves_learned_at(species, level) {
                if moves.iter().any(|k| Gen3DexDb::same_move(k, new)) {
                    continue;
                }
                // Accepting with A gives up the move at the top of the list.
                prompt = if dex.move_value(species, new) > dex.move_value(species, moves[0]) {
                    LevelUpPrompt::PressA
                } else {
                    LevelUpPrompt::Decline
                };
            }
        }
        prompt
    }

    /// `(alive, fainted, first fainted slot)` in the order the state lists the party.
    fn party_alive_fainted(state: &Value) -> (usize, usize, Option<usize>) {
        let hp: Vec<u64> = state["player"]["party"]
            .as_array()
            .or_else(|| state["game"]["party"].as_array())
            .map(|p| p.iter().map(|m| m["current_hp"].as_u64().unwrap_or(0)).collect())
            .unwrap_or_default();
        let fainted = hp.iter().filter(|h| **h == 0).count();
        (hp.len() - fainted, fainted, hp.iter().position(|h| *h == 0))
    }

    /// How many healing items to carry. A lost match shows the usual few are not
    /// enough, so the target then grows with what the money can pay for.
    /// How many potions to add after a lost match: what the money buys, up to twenty in
    /// the bag. Looking at the money alone, fourteen left over counted as nearly enough
    /// and the next attempt ran dry.
    fn restock_amount(have: u32, money: u32) -> u32 {
        (money / 1500).min(20u32.saturating_sub(have))
    }

    /// Fewer than this is not worth the way to the counter.
    const RESTOCK_MIN: u32 = 5;

    fn potion_target(base: u32, money: u32, lost_match: bool) -> u32 {
        if lost_match {
            (money / 1500).min(20).max(base)
        } else {
            base
        }
    }

    /// Buy healing items at the counter we are talking to. The stock is not known
    /// in advance, so buy one per row and watch the bag; the row that adds a
    /// healing item is remembered and used for the rest of the order.
    fn buy_healing_items(
        &mut self,
        shop: &str,
        have: u32,
        money: u32,
        target: u32,
    ) -> Result<bool> {
        const MAX_ROWS: usize = 5;
        let look = |me: &Self, pot: u32, cash: u32| -> (u32, u32) {
            me.client.get_state().map_or((pot, cash), |s| {
                (
                    Self::inventory_summary(&s, &me.models.dex).0,
                    Self::money_from_state(&s),
                )
            })
        };
        // Greeting -> BUY. The text needs the long release to finish.
        self.send_and_wait(&[Button::A; 2], Some(5), Some(70), "model_shop_buy_menu")?;
        let known = self.shop_heal_row.get(shop).copied();
        let first = known.unwrap_or(0);
        if first > 0 {
            self.send_and_wait(&vec![Button::Down; first], Some(5), Some(20), "model_shop_row")?;
        }
        let (mut pot, mut cash) = (have, money);
        let mut found = None;
        for row in first..MAX_ROWS.max(first + 1) {
            self.send_and_wait(&[Button::A; 4], Some(5), Some(80), "model_shop_buy_one")?;
            let (p, c) = look(self, pot, cash);
            let paid = cash.saturating_sub(c);
            let gained = p > pot;
            (pot, cash) = (p, c);
            if gained {
                found = Some((row, paid));
                break;
            }
            // Nothing sold (end of list or too expensive), a stale remembered
            // row, or too much spent on searching.
            if paid == 0 || known.is_some() || money - cash.min(money) > money / 3 {
                break;
            }
            self.send_and_wait(&[Button::Down], Some(5), Some(20), "model_shop_row")?;
        }
        if let Some((row, price)) = found {
            self.shop_heal_row.insert(shop.to_string(), row);
            self.shop_dry_visits.remove(shop);
            let more = target
                .saturating_sub(pot)
                .min(cash.checked_div(price).unwrap_or(0));
            if more > 0 {
                self.send_and_wait(&[Button::A], Some(5), Some(60), "model_shop_pick")?;
                let mut dial = vec![Button::Right; ((more - 1) / 10) as usize];
                dial.extend(vec![Button::Up; ((more - 1) % 10) as usize]);
                self.send_and_wait(&dial, Some(5), Some(12), "model_shop_quantity")?;
                self.send_and_wait(&[Button::A; 3], Some(5), Some(80), "model_shop_buy_more")?;
                (pot, cash) = look(self, pot, cash);
            }
        } else if known.is_some() {
            self.shop_heal_row.remove(shop);
        } else {
            let dry = self.shop_dry_visits.entry(shop.to_string()).or_insert(0);
            *dry += 1;
            if *dry >= 2 {
                self.graph.barren_shops.insert(shop.to_string());
                self.graph.mart_hubs.remove(shop);
            }
        }
        self.send_and_wait(&[Button::B; 6], Some(5), Some(60), "model_shop_exit")?;
        eprintln!(
            "[SHOP_BUY step={} map={shop} row={:?} potions={have}->{pot} money={money}->{cash} target={target}]",
            self.steps,
            found.map(|f| f.0)
        );
        Ok(pot > have)
    }

    fn is_items_pocket(vis: &VisionEval) -> bool {
        vis.screen_family == "bag_menu"
            && matches!(vis.proto_name.as_str(), "bag_use_potion" | "battle_bag_heal")
    }

    /// Turns the open bag to the items pocket. It reopens on the pocket used last, and on
    /// the ball pocket "use the potion" threw a ball at the opponent. `false`: this is no
    /// bag, so nothing may be pressed blindly.
    fn turn_bag_to_items(&mut self) -> Result<bool> {
        // Five turns bring back the pocket it opened on, so the turns count, not the looks.
        let (mut turned, mut fading) = (0, 0);
        while turned < 5 {
            let vis = self
                .client
                .frame_once()
                .ok()
                .and_then(|f| self.models.eval_frame(&f.rgb, f.w, f.h).ok());
            let Some(vis) = vis else {
                return Ok(true); // Cannot look: go on as before.
            };
            if Self::is_items_pocket(&vis) {
                if turned > 0 {
                    eprintln!("[BATTLE_BAG step={} pocket turned {turned} times]", self.steps);
                }
                return Ok(true);
            }
            if vis.screen_family == "bag_menu" {
                self.send_and_wait(
                    &[Button::Right],
                    Some(4),
                    Some(25),
                    "model_battle_bag_pocket_right",
                )?;
                turned += 1;
            } else if fading < 2 {
                self.send_and_wait(&[Button::Up], Some(4), Some(20), "model_battle_bag_top")?;
                fading += 1;
            } else {
                eprintln!(
                    "[BATTLE_BAG step={} not open: {} {}]",
                    self.steps, vis.screen_family, vis.proto_name
                );
                return Ok(false);
            }
        }
        Ok(true) // Every pocket was seen once: back where it opened.
    }

    /// The potions in the bag as `(row, HP)`.
    fn potion_rows(state: &Value, dex: &Gen3DexDb) -> Vec<(usize, u32)> {
        state["player"]["inventory"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(row, it)| Some((row, dex.heal_amount(it["name"].as_str()?)?)))
            .collect()
    }

    /// Share of the opponent's bar the member can be expected to take per turn.
    fn outlook(&self, mon: &Value, mark: u64) -> f32 {
        move_options(mon, &self.models.dex, None)
            .iter()
            .map(|o| self.move_memory.expected(mark, o))
            .fold(0.0, f32::max)
    }

    /// Weighs attacking against an item or another member, from what this opponent was
    /// seen to take and to deal.
    fn match_order(&self, st: &Value, revives: u32, revive_row: Option<usize>) -> MatchOrder {
        let num = |m: &Value, k: &str| m[k].as_u64().unwrap_or(0) as u32;
        let Some(mon) = active_battler(st) else {
            return MatchOrder::Attack;
        };
        let (hp, max) = (num(mon, "current_hp"), num(mon, "max_hp"));
        let mark = self.foe_plate.map(|p| p.mark);
        let worst = self.hits.worst(mark, battler_name(mon));
        let double = st["game"]["battle_info"]["is_double_battle"].as_bool().unwrap_or(false);
        let same = |m: &Value| {
            battler_name(m) == battler_name(mon)
                && num(m, "level") == num(mon, "level")
                && num(m, "max_hp") == max
        };
        let potions = Self::potion_rows(st, &self.models.dex);
        let plenty = Self::inventory_summary(st, &self.models.dex).0 >= PLENTY_OF_POTIONS;
        let (alive, fainted, _) = Self::party_alive_fainted(st);
        if self.battle_potion_tries >= 4 {
            return MatchOrder::Attack;
        }
        let who = usize::from(ordering_partner(st).is_some());
        let low = battle_tactics::low_after_a_turn(hp, max, worst, plenty);
        if let Some((row, full)) = Self::cure_in_battle(st, mon, &self.models.dex, low) {
            // Frozen or asleep it does nothing else with its turn.
            if !self.healed_since_move[who] {
                return MatchOrder::Heal { row, to: if full { max } else { hp } };
            }
        }
        // An opponent that cannot hurt this member gives time to get the others back.
        // Both lost championship matches ended with eight revives and thirty potions left.
        let spent = if self.care_turns.0 == mark { self.care_turns.1 } else { 0 };
        let firm = !double
            && spent < CARE_TURNS
            && battle_tactics::stands_firm(hp, max, self.hits.own(mark, battler_name(mon)));
        if firm {
            if let Some(row) = revive_row.filter(|_| fainted > 0 && revives as usize > fainted) {
                return MatchOrder::Revive { row };
            }
            let hurt = Self::party_array(st)
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(_, m)| {
                    let (h, x) = (num(m, "current_hp"), num(m, "max_hp"));
                    plenty && !same(m) && h > 0 && h * 100 <= x * 55
                })
                .max_by(|a, b| {
                    let of = |m: &Value| self.outlook(m, mark.unwrap_or(0));
                    of(a.1).total_cmp(&of(b.1))
                });
            if let Some((slot, m)) = hurt {
                let missing = num(m, "max_hp") - num(m, "current_hp");
                if let Some((row, _)) = battle_tactics::fitting_potion(&potions, missing) {
                    return MatchOrder::Tend { row, slot };
                }
            }
        }
        if let (Some(plate), Some(hit)) = (self.foe_plate, worst) {
            let mine = self.outlook(mon, plate.mark);
            let turns_left = hp.div_ceil(hit.max(1));
            if mine >= plate.hp * 1.15 && turns_left >= 2 {
                return MatchOrder::Attack; // The next hit ends it.
            }
            let loses_the_race = mine * (turns_left as f32) < plate.hp;
            let tried = if self.own_switches.0 == mark { self.own_switches.1 } else { 0 };
            if loses_the_race && tried < 2 && !double {
                let better = Self::party_array(st)
                    .into_iter()
                    .flatten()
                    .enumerate()
                    // It takes a hit on the way in and has to stand through it.
                    .filter(|(_, m)| {
                        let entry = self.hits.worst(mark, battler_name(m)).unwrap_or(hit);
                        !same(m) && num(m, "current_hp") * 5 > entry * 6
                    })
                    .map(|(slot, m)| (slot, self.outlook(m, plate.mark)))
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((slot, _)) = better.filter(|(_, o)| *o >= mine * 1.6 && *o > 0.0) {
                    return MatchOrder::Switch { slot };
                }
            }
        }
        if self.healed_since_move[who] {
            return MatchOrder::Attack;
        }
        if let Some((row, amount)) = battle_tactics::fitting_potion(&potions, max - hp.min(max)) {
            if battle_tactics::heal_pays(hp, max, amount, worst, plenty) {
                return MatchOrder::Heal { row, to: (hp + amount).min(max) };
            }
        }
        match revive_row {
            Some(row)
                if revives > 0
                    && alive == 1
                    && fainted > 0
                    && battle_tactics::revive_pays(hp, max, worst) =>
            {
                MatchOrder::Revive { row }
            }
            _ => MatchOrder::Attack,
        }
    }

    /// Bag row of what wakes or thaws the member, and whether it fills its HP as well.
    /// With `low` HP one item has to do both.
    fn cure_in_battle(
        st: &Value,
        mon: &Value,
        dex: &Gen3DexDb,
        low: bool,
    ) -> Option<(usize, bool)> {
        let status = mon["status"].as_str().unwrap_or("OK").to_ascii_uppercase();
        if !matches!(status.as_str(), "FREEZE" | "SLEEP") || mon["current_hp"].as_u64() == Some(0) {
            return None;
        }
        let items = st["player"]["inventory"]["items"].as_array()?;
        let name = |it: &Value| it["name"].as_str().unwrap_or("").to_string();
        let row = |pick: &dyn Fn(&str) -> bool| items.iter().position(|it| pick(&name(it)));
        let made_for_it = row(&|n| dex.cures(n, &status)).map(|r| (r, false));
        let full = row(&|n| Gen3DexDb::same_move(n, "FULL RESTORE")).map(|r| (r, true));
        if low { full.or(made_for_it) } else { made_for_it.or(full) }
    }

    fn carry_out(&mut self, st: &Value, order: MatchOrder, revives: u32) -> Result<()> {
        let who = usize::from(ordering_partner(st).is_some());
        let mark = self.foe_plate.map(|p| p.mark);
        let (name, max_hp, hp) = active_battler(st)
            .map(|m| {
                (
                    battler_name(m).to_string(),
                    m["max_hp"].as_u64().unwrap_or(0),
                    m["current_hp"].as_u64().unwrap_or(0),
                )
            })
            .unwrap_or_default();
        self.move_memory.forget_sent();
        match order {
            MatchOrder::Attack => {}
            MatchOrder::Heal { row, to } => {
                self.battle_potion_tries += 1;
                let worst = self.hits.worst(mark, &name);
                let ok = self
                    .execute_battle_bag_item(row, Some(BagTarget::Member(name.clone(), max_hp)))?;
                if ok {
                    self.healed_since_move[who] = true;
                    self.battle_potion_tries = 0;
                    self.hits.healed_to(to);
                }
                eprintln!(
                    "[BATTLE_HEAL step={} ok={ok} {name} {hp}->{to} row={row} worst_hit={worst:?}]",
                    self.steps
                );
            }
            MatchOrder::Revive { row } => {
                self.battle_potion_tries += 1;
                let ok = self.execute_battle_bag_item(row, Some(BagTarget::Fainted))?;
                if ok {
                    self.healed_since_move[who] = true;
                    self.battle_potion_tries = 0;
                    self.note_care(mark);
                }
                eprintln!("[BATTLE_REVIVE step={} ok={ok} left={revives} user={name} hp={hp}]", self.steps);
            }
            MatchOrder::Tend { row, slot } => {
                self.battle_potion_tries += 1;
                let Some((who_waits, full)) = Self::party_array(st)
                    .and_then(|p| p.get(slot))
                    .map(|m| (battler_name(m).to_string(), m["max_hp"].as_u64().unwrap_or(0)))
                else {
                    return Ok(());
                };
                let target = BagTarget::Member(who_waits.clone(), full);
                let ok = self.execute_battle_bag_item(row, Some(target))?;
                if ok {
                    self.battle_potion_tries = 0;
                    self.note_care(mark);
                }
                eprintln!("[BATTLE_TEND step={} ok={ok} {who_waits} row={row} user={name} hp={hp}]", self.steps);
            }
            MatchOrder::Switch { slot } => {
                let used = if self.own_switches.0 == mark { self.own_switches.1 } else { 0 };
                self.own_switches = (mark, used + 1);
                let wanted = Self::party_array(st).and_then(|p| p.get(slot)).cloned();
                if let Some(wanted) = wanted {
                    let ok = self.switch_member(&wanted)?;
                    eprintln!(
                        "[BATTLE_SWITCH step={} ok={ok} out={name} in={} foe={:04x}]",
                        self.steps,
                        battler_name(&wanted),
                        mark.unwrap_or(0) & 0xffff,
                    );
                }
            }
        }
        Ok(())
    }

    fn note_care(&mut self, mark: Option<u64>) {
        let spent = if self.care_turns.0 == mark { self.care_turns.1 } else { 0 };
        self.care_turns = (mark, spent + 1);
    }

    /// Who should follow a fainted member: the most damage to the opponent on the field
    /// before going down as well.
    fn best_substitute(&self, st: &Value) -> Option<Value> {
        let mark = self.last_foe_mark;
        Self::party_array(st)?
            .iter()
            .filter(|m| m["current_hp"].as_u64().unwrap_or(0) > 0)
            .map(|m| {
                let worst = self.hits.worst(mark, battler_name(m)).unwrap_or(0) as f32;
                let hp = m["current_hp"].as_f64().unwrap_or(0.0) as f32;
                let max = (m["max_hp"].as_f64().unwrap_or(1.0) as f32).max(1.0);
                let turns = if worst > 0.0 {
                    (hp / worst).clamp(0.5, 3.0)
                } else {
                    hp / max
                };
                (turns * self.outlook(m, mark.unwrap_or(0)), m)
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, m)| m.clone())
    }

    /// Picks `wanted` on the open party screen and sends it in. The game lists the party
    /// in screen order while that screen is open, the member on the field first.
    fn choose_on_party_screen(&mut self, wanted: &Value) -> Result<bool> {
        let key = |m: &Value| {
            (
                battler_name(m).to_string(),
                m["level"].as_u64().unwrap_or(0),
                m["max_hp"].as_u64().unwrap_or(0),
            )
        };
        let st = self.client.get_state()?;
        let row = Self::party_array(&st)
            .and_then(|p| p.iter().position(|m| key(m) == key(wanted)))
            .filter(|row| *row > 0);
        let Some(row) = row else {
            return Ok(false);
        };
        for _ in 0..row {
            self.send_and_wait(&[Button::Down], Some(4), Some(10), "model_battle_switch_next")?;
        }
        self.send_and_wait(&[Button::A], Some(4), Some(18), "model_battle_switch_menu")?;
        self.send_and_wait(&[Button::A], Some(4), Some(40), "model_battle_switch_confirm")?;
        Ok(true)
    }

    /// From the action menu: open the party screen and swap.
    fn switch_member(&mut self, wanted: &Value) -> Result<bool> {
        self.send_and_wait(
            &[Button::Up, Button::Left, Button::Down],
            Some(4),
            Some(6),
            "model_battle_party_nav",
        )?;
        self.send_and_wait(&[Button::A], Some(6), Some(75), "model_battle_party_open")?;
        for _ in 0..3 {
            let on_screen = self
                .client
                .frame_once()
                .ok()
                .and_then(|f| self.models.eval_frame(&f.rgb, f.w, f.h).ok())
                .is_some_and(|v| v.screen_family == "party_menu");
            if on_screen {
                return self.choose_on_party_screen(wanted);
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        self.send_and_wait(&[Button::B; 2], Some(4), Some(18), "model_battle_party_cancel")?;
        Ok(false)
    }

    /// Text and animations between two menus hold no decision. Keep advancing them inside
    /// one, until a menu is up, the battle ends or somebody's level or HP needs a look:
    /// deciding anew after every burst took over half of all decisions of a long match.
    fn advance_battle_text(&mut self, before: &Value) -> Result<()> {
        const LOOKS: u32 = 6;
        let marks = |s: &Value| {
            let (alive, fainted, _) = Self::party_alive_fainted(s);
            // An evolution follows the prize money, and B would cancel it.
            (Self::party_level_sum(s), alive, fainted, Self::money_from_state(s))
        };
        let start = marks(before);
        self.advance_battle_nonmenu()?;
        if self.level_up_prompt != LevelUpPrompt::None {
            return Ok(());
        }
        for _ in 1..LOOKS {
            let st = self.client.get_state()?;
            if st["game"]["is_in_battle"].as_bool() != Some(true) || marks(&st) != start {
                break;
            }
            let frame = st["visual"]["screenshot_base64"]
                .as_str()
                .and_then(|b| pp_bridge::decode_b64_png(b).ok());
            let Some((w, h, rgb)) = frame else { break };
            let vis = self.models.eval_frame(&rgb, w, h)?;
            self.move_memory.gone |= foe_plate::read(&rgb, w, h).is_none();
            let menu = vis.bottom_right_luma >= 0.62
                && (vis.bottom_left_luma < 0.62 || vis.bottom_white_frac >= 0.35);
            if menu || matches!(vis.screen_family, "party_menu" | "bag_menu") {
                break;
            }
            self.battle_nonmenu_streak += 1;
            self.advance_battle_nonmenu()?;
        }
        Ok(())
    }

    /// Use the item in bag slot `potion_slot`: a potion on the active mon, or with
    /// `revive` a revive on the first fainted one.
    fn execute_battle_bag_item(
        &mut self,
        potion_slot: usize,
        target: Option<BagTarget>,
    ) -> Result<bool> {
        let count = |s: Value| Self::item_pocket_total(&s);
        let pre_pot = self.client.get_state().ok().and_then(count).unwrap_or(1);
        self.send_and_wait(
            &[Button::Up, Button::Right],
            Some(4),
            Some(6),
            "model_battle_bag_nav",
        )?;
        self.send_and_wait(&[Button::A], Some(6), Some(75), "model_battle_bag")?;
        if !self.turn_bag_to_items()? {
            self.send_and_wait(&[Button::B; 3], Some(5), Some(16), "model_battle_bag_cleanup")?;
            return Ok(false);
        }
        self.send_and_wait(&[Button::Up; 12], Some(4), Some(6), "model_battle_bag_top")?;
        for _ in 0..potion_slot.min(12) {
            self.send_and_wait(
                &[Button::Down],
                Some(4),
                Some(10),
                "model_battle_bag_scroll",
            )?;
        }
        self.send_and_wait(&[Button::A], Some(6), Some(22), "model_battle_bag_item")?;
        self.send_and_wait(&[Button::A], Some(6), Some(75), "model_battle_bag_use")?;
        self.send_and_wait(
            &[Button::Left],
            Some(4),
            Some(10),
            "model_battle_bag_party_reset",
        )?;
        if let Some(target) = target {
            // While the party screen is open the game keeps the party in screen
            // order, so the slot must be read now and not before.
            let slot = self
                .client
                .get_state()
                .ok()
                .and_then(|s| match &target {
                    BagTarget::Fainted => Self::party_alive_fainted(&s).2,
                    BagTarget::Member(name, max_hp) => Self::party_array(&s)?.iter().position(|m| {
                        battler_name(m) == name && m["max_hp"].as_u64() == Some(*max_hp)
                    }),
                })
                .unwrap_or(0);
            for _ in 0..slot.min(5) {
                self.send_and_wait(
                    &[Button::Down],
                    Some(4),
                    Some(10),
                    "model_battle_bag_party_scroll",
                )?;
            }
        }
        self.send_and_wait(&[Button::A], Some(6), Some(55), "model_battle_bag_party")?;
        let post_pot = self.client.get_state().ok().and_then(count).unwrap_or(pre_pot);
        if post_pot < pre_pot {
            return Ok(true);
        }
        self.send_and_wait(
            &[Button::B; 6],
            Some(5),
            Some(16),
            "model_battle_bag_cleanup",
        )?;
        Ok(false)
    }

    fn execute_overworld_bag_heal(&mut self, item_slot: usize, target_idx: usize) -> Result<bool> {
        let pre_total = self
            .client
            .get_state()
            .ok()
            .and_then(|s| Self::item_pocket_total(&s))
            .unwrap_or(1);
        let downs = Self::start_menu_bag_downs(
            self.bag_cursor_remembered,
            self.bag_start_downs,
            self.bag_fail_streak,
        );
        self.send_and_wait(&[Button::Start], Some(6), Some(25), "model_ow_start")?;
        for _ in 0..downs {
            self.send_and_wait(&[Button::Down], Some(4), Some(12), "model_ow_start_scroll")?;
        }
        self.send_and_wait(&[Button::A], Some(6), Some(90), "model_ow_bag")?;
        let mut last_vis = self
            .client
            .frame_once()
            .ok()
            .and_then(|fr| self.models.eval_frame(&fr.rgb, fr.w, fr.h).ok());
        let mut found_bag = false;
        for attempt in 0..9 {
            if last_vis
                .as_ref()
                .is_some_and(|v| v.screen_family == "bag_menu")
            {
                if attempt == 0 && (!self.bag_cursor_remembered || self.bag_fail_streak > 0) {
                    self.bag_start_downs = Some(downs);
                }
                found_bag = true;
                break;
            }
            if attempt == 8 {
                break;
            }
            let mid_has_dlg = self.client.get_state().ok().is_some_and(|s| {
                !s["game"]["dialog_text"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .is_empty()
            });
            if last_vis
                .as_ref()
                .is_some_and(|v| v.screen_family == "field_overworld")
                && !mid_has_dlg
            {
                self.send_and_wait(&[Button::Start], Some(6), Some(25), "model_ow_start_resync")?;
                self.send_and_wait(
                    &[Button::Down],
                    Some(4),
                    Some(12),
                    "model_ow_bag_resync_down",
                )?;
                self.send_and_wait(&[Button::A], Some(6), Some(90), "model_ow_bag_resync_open")?;
            } else {
                self.send_and_wait(&[Button::B], Some(6), Some(95), "model_ow_bag_resync_back")?;
                if mid_has_dlg {
                    let still_dlg = self.client.get_state().ok().is_some_and(|s| {
                        !s["game"]["dialog_text"]
                            .as_str()
                            .unwrap_or("")
                            .trim()
                            .is_empty()
                    });
                    if still_dlg {
                        self.send_and_wait(
                            &[Button::B],
                            Some(6),
                            Some(50),
                            "model_ow_bag_resync_dlg_b",
                        )?;
                    }
                }
                let after_back = self
                    .client
                    .frame_once()
                    .ok()
                    .and_then(|fr| self.models.eval_frame(&fr.rgb, fr.w, fr.h).ok());
                if after_back
                    .as_ref()
                    .is_some_and(|v| v.screen_family == "field_overworld")
                {
                    self.send_and_wait(
                        &[Button::Start],
                        Some(6),
                        Some(25),
                        "model_ow_start_reopen",
                    )?;
                }
                self.send_and_wait(
                    &[Button::Down],
                    Some(4),
                    Some(12),
                    "model_ow_bag_resync_down",
                )?;
                self.send_and_wait(&[Button::A], Some(6), Some(90), "model_ow_bag_resync_open")?;
            }
            last_vis = self
                .client
                .frame_once()
                .ok()
                .and_then(|fr| self.models.eval_frame(&fr.rgb, fr.w, fr.h).ok());
        }
        if !found_bag {
            self.bag_cursor_remembered = false;
            self.bag_fail_streak = self.bag_fail_streak.saturating_add(1);
            self.overworld_potion_cooldown_until =
                self.steps + Self::bag_heal_retry_cooldown(self.bag_fail_streak);
            eprintln!(
                "[OW_BAG step={} slot={item_slot} tgt={target_idx} found=false vis={:?} fail_streak={}]",
                self.steps,
                last_vis.as_ref().map(|v| (v.screen_family, v.proto_name.as_str())),
                self.bag_fail_streak,
            );
            let now_ow = self
                .client
                .frame_once()
                .ok()
                .and_then(|fr| self.models.eval_frame(&fr.rgb, fr.w, fr.h).ok())
                .is_some_and(|v| v.screen_family == "field_overworld");
            if !now_ow {
                self.send_and_wait(&[Button::B], Some(6), Some(95), "model_ow_bag_recover_1")?;
                self.send_and_wait(&[Button::B], Some(6), Some(60), "model_ow_bag_recover_2")?;
                self.send_and_wait(&[Button::B], Some(4), Some(25), "model_ow_bag_recover_3")?;
            }
            return Ok(false);
        }
        let mut pocket_vis = last_vis;
        let mut aligned_items = false;
        for step in 0..5 {
            if step > 0 {
                pocket_vis = self
                    .client
                    .frame_once()
                    .ok()
                    .and_then(|fr| self.models.eval_frame(&fr.rgb, fr.w, fr.h).ok());
            }
            if pocket_vis.as_ref().is_some_and(|v| {
                v.screen_family == "bag_menu"
                    && matches!(v.proto_name.as_str(), "bag_use_potion" | "battle_bag_heal")
            }) {
                aligned_items = true;
                break;
            }
            self.send_and_wait(
                &[Button::Right],
                Some(4),
                Some(25),
                "model_ow_bag_pocket_right",
            )?;
        }
        if !aligned_items {
            self.bag_fail_streak = self.bag_fail_streak.saturating_add(1);
            self.overworld_potion_cooldown_until =
                self.steps + Self::bag_heal_retry_cooldown(self.bag_fail_streak);
            eprintln!(
                "[OW_BAG step={} slot={item_slot} tgt={target_idx} found=true aligned=false vis={:?} fail_streak={}]",
                self.steps,
                pocket_vis.as_ref().map(|v| (v.screen_family, v.proto_name.as_str())),
                self.bag_fail_streak,
            );
            self.send_and_wait(&[Button::B], Some(6), Some(95), "model_ow_bag_recover_1")?;
            self.send_and_wait(&[Button::B], Some(6), Some(60), "model_ow_bag_recover_2")?;
            self.send_and_wait(&[Button::B], Some(4), Some(25), "model_ow_bag_recover_3")?;
            return Ok(false);
        }
        for _ in 0..24 {
            self.send_and_wait(&[Button::Up], Some(4), Some(6), "model_ow_bag_top")?;
        }
        for _ in 0..item_slot.min(24) {
            self.send_and_wait(&[Button::Down], Some(4), Some(10), "model_ow_bag_scroll")?;
        }
        self.send_and_wait(&[Button::A], Some(6), Some(22), "model_ow_bag_item")?;
        self.send_and_wait(&[Button::A], Some(6), Some(80), "model_ow_bag_use")?;
        self.send_and_wait(
            &[Button::Left],
            Some(4),
            Some(10),
            "model_ow_bag_party_reset",
        )?;
        for _ in 0..target_idx.min(5) {
            self.send_and_wait(
                &[Button::Down],
                Some(4),
                Some(10),
                "model_ow_bag_party_scroll",
            )?;
        }
        self.send_and_wait(&[Button::A], Some(6), Some(230), "model_ow_bag_apply")?;
        self.send_and_wait(&[Button::A], Some(6), Some(80), "model_ow_bag_dismiss")?;
        self.send_and_wait(&[Button::B], Some(6), Some(110), "model_ow_bag_close")?;
        self.send_and_wait(&[Button::B], Some(6), Some(55), "model_ow_start_close")?;
        self.send_and_wait(
            &[Button::B],
            Some(4),
            Some(20),
            "model_ow_start_close_guard",
        )?;
        let post_total = self
            .client
            .get_state()
            .ok()
            .and_then(|s| Self::item_pocket_total(&s))
            .unwrap_or(pre_total);
        if post_total >= pre_total {
            self.bag_cursor_remembered = true;
            self.bag_fail_streak = self.bag_fail_streak.saturating_add(1);
            self.overworld_potion_cooldown_until =
                self.steps + Self::bag_heal_retry_cooldown(self.bag_fail_streak);
            eprintln!(
                "[OW_BAG step={} slot={item_slot} tgt={target_idx} found=true pre={pre_total} post={post_total} fail_streak={}]",
                self.steps, self.bag_fail_streak,
            );
            self.send_and_wait(&[Button::B], Some(6), Some(95), "model_ow_bag_recover_1")?;
            self.send_and_wait(&[Button::B], Some(6), Some(60), "model_ow_bag_recover_2")?;
            self.send_and_wait(&[Button::B], Some(4), Some(25), "model_ow_bag_recover_3")?;
            return Ok(false);
        }
        self.bag_cursor_remembered = true;
        self.bag_fail_streak = 0;
        eprintln!(
            "[OW_BAG step={} slot={item_slot} tgt={target_idx} found=true pre={pre_total} post={post_total} fail_streak={}]",
            self.steps, self.bag_fail_streak,
        );
        Ok(true)
    }

    /// `(bag slot, party slot)` of an item that cures the first member with a status.
    fn status_cure_targets(state: &Value, dex: &Gen3DexDb) -> Option<(usize, usize)> {
        let (who, status) = Self::party_array(state)?.iter().enumerate().find_map(|(i, m)| {
            let status = m["status"].as_str().unwrap_or("OK").to_ascii_uppercase();
            (m["current_hp"].as_u64().unwrap_or(0) > 0
                && !matches!(status.as_str(), "" | "OK" | "NORMAL" | "NONE"))
            .then_some((i, status))
        })?;
        let items = state["player"]["inventory"]["items"].as_array()?;
        let slot = items
            .iter()
            .position(|it| dex.cures(it["name"].as_str().unwrap_or(""), &status))?;
        Some((slot, who))
    }

    /// Extract canonicalized Key Items and HMs owned by the player from RAM inventory pockets (zero hardcoding).
    fn inventory_key_items_and_hms(state: &Value, dex: &Gen3DexDb) -> (Vec<String>, Vec<String>) {
        let mut key_items = Vec::new();
        let mut hms = Vec::new();
        for pocket_arr in [
            state["player"]["inventory"]["key_items"].as_array(),
            state["player"]["inventory"]["tms_hms"].as_array(),
            state["player"]["inventory"]["items"].as_array(),
            state["game"]["items"].as_array(),
        ]
        .into_iter()
        .flatten()
        {
            for it in pocket_arr {
                let nm = it["name"]
                    .as_str()
                    .or_else(|| it["item"].as_str())
                    .unwrap_or("");
                if nm.is_empty() || nm.eq_ignore_ascii_case("NONE") {
                    continue;
                }
                let canon = LiveMapData::canonical_key(nm);
                if canon.is_empty() {
                    continue;
                }
                match dex.item_kind(nm) {
                    ItemKind::KeyItem => key_items.push(canon),
                    ItemKind::Hm => hms.push(canon),
                    _ => {}
                }
            }
        }
        key_items.sort();
        key_items.dedup();
        hms.sort();
        hms.dedup();
        (key_items, hms)
    }

    fn extract_capabilities(state: &Value, dex: &Gen3DexDb) -> PlayerCapabilities {
        let (party_size, party_lv, _, _) = Self::party_stats(state);
        let badges = Self::badges_from_state(state);
        let mut caps = PlayerCapabilities {
            party_size,
            party_lv,
            badges,
            ..Default::default()
        };
        if let Some(party) = state["player"]["party"]
            .as_array()
            .or_else(|| state["game"]["party"].as_array())
        {
            for mon in party {
                if let Some(mvs) = mon["moves"].as_array() {
                    for mv in mvs {
                        let k = mv
                            .as_str()
                            .unwrap_or("")
                            .trim()
                            .to_ascii_uppercase()
                            .replace('_', " ");
                        match k.as_str() {
                            "CUT" if badges >= 1 => caps.can_cut = true,
                            "FLASH" if badges >= 2 => caps.can_flash = true,
                            "ROCK SMASH" if badges >= 3 => caps.can_rock_smash = true,
                            "STRENGTH" if badges >= 4 => caps.can_strength = true,
                            "SURF" if badges >= 5 => caps.can_surf = true,
                            "FLY" if badges >= 6 => caps.can_fly = true,
                            "DIVE" if badges >= 7 => caps.can_dive = true,
                            "WATERFALL" if badges >= 8 => caps.can_waterfall = true,
                            _ => {}
                        }
                    }
                }
            }
        }
        for pocket_arr in [
            state["player"]["inventory"]["items"].as_array(),
            state["player"]["inventory"]["key_items"].as_array(),
            state["player"]["inventory"]["tms_hms"].as_array(),
            state["game"]["items"].as_array(),
        ]
        .into_iter()
        .flatten()
        {
            for it in pocket_arr {
                let nm = it["name"]
                    .as_str()
                    .or_else(|| it["item"].as_str())
                    .unwrap_or("");
                match dex.item_kind(nm) {
                    ItemKind::KeyItem => {
                        caps.key_item_count += 1;
                        let up = nm.to_ascii_uppercase();
                        if up.contains("SCOPE") {
                            caps.has_devon_scope = true;
                        }
                        if up.contains("BIKE") {
                            caps.has_bike = true;
                        }
                    }
                    ItemKind::Hm => caps.hm_count += 1,
                    _ => {}
                }
            }
        }
        caps
    }

    #[allow(clippy::too_many_arguments)]
    fn v5_obs_prompt(
        eff_scr: &str,
        in_battle: bool,
        has_dl: bool,
        is_trainer: bool,
        can_escape: bool,
        party_size: usize,
        hp_pct: u32,
        hp_margin: f32,
        atk_pp: u32,
        low_stab_pp: bool,
        potions: u32,
        money: u32,
        heal_d: usize,
        mart_d: usize,
        party_lv: u32,
        foe_lv: u32,
        whiteout: u8,
        lvup: u8,
        has_map: &str,
        obs_kind: &str,
        hm_ready: u8,
        obj_kind: &str,
        near_interactable: u8,
        badges: u32,
        room_pend: &str,
        is_loop: u8,
        arena_wo: u32,
    ) -> String {
        let hp_b = if hp_pct <= 25 {
            "crit"
        } else if hp_pct <= 50 {
            "low"
        } else if hp_pct <= 79 {
            "mid"
        } else {
            "high"
        };
        let mg_b = if hp_margin < 1.10 {
            "danger"
        } else if hp_margin < 1.55 {
            "tight"
        } else {
            "safe"
        };
        let pp_b = if atk_pp <= 3 || low_stab_pp {
            "empty"
        } else if atk_pp <= 8 {
            "low"
        } else {
            "ok"
        };
        let pot_b = if potions == 0 {
            "none"
        } else if potions <= 2 {
            "few"
        } else {
            "stocked"
        };
        let mon_b = if money < 300 {
            "poor"
        } else if money < 600 {
            "buy"
        } else {
            "rich"
        };
        let hd_b = if heal_d == 0 {
            "here"
        } else if heal_d <= 16 {
            "near"
        } else if heal_d <= 35 {
            "mid"
        } else {
            "far"
        };
        let md_b = if mart_d == 0 {
            "here"
        } else if mart_d <= 18 {
            "near"
        } else {
            "far"
        };
        let lv_b = if party_lv < foe_lv + 1 {
            "under"
        } else if party_lv == foe_lv + 1 {
            "even"
        } else {
            "over"
        };
        format!(
            "<obs> [GEN3] scr={eff_scr} bat={} dl={} tr={} esc={} ps={party_size} hp={hp_b} mg={mg_b} pp={pp_b} pot={pot_b} mon={mon_b} hd={hd_b} md={md_b} lv={lv_b} wo={whiteout} lvup={lvup} map={has_map} obs={obs_kind} hm={hm_ready} obj={obj_kind} ni={near_interactable} bdg={badges} room_pend={room_pend} loop={is_loop} arena_wo={arena_wo} </obs>",
            in_battle as u8,
            has_dl as u8,
            is_trainer as u8,
            can_escape as u8,
        )
    }

    fn party_stats(state: &Value) -> (usize, u32, f32, String) {
        let party = state["player"]["party"]
            .as_array()
            .or_else(|| state["game"]["party"].as_array());
        let psize = party.map(|p| p.len()).unwrap_or(0);
        let Some(arr) = party.filter(|p| !p.is_empty()) else {
            return (0, 0, 1.0, "NONE".into());
        };
        let mut sum_hp = 0.0f32;
        let mut sum_max = 0.0f32;
        for m in arr {
            sum_hp += m["current_hp"].as_f64().unwrap_or(0.0).max(0.0) as f32;
            sum_max += (m["max_hp"].as_f64().unwrap_or(1.0) as f32).max(1.0);
        }
        let active = arr
            .iter()
            .find(|m| m["current_hp"].as_f64().unwrap_or(0.0) > 0.0)
            .unwrap_or(&arr[0]);
        let lv = active["level"].as_u64().unwrap_or(0) as u32;
        let sp = active["species_name"]
            .as_str()
            .unwrap_or("TREECKO")
            .to_string();
        (psize, lv, (sum_hp / sum_max.max(1.0)).clamp(0.0, 1.0), sp)
    }

    fn record_cp(
        &mut self,
        stage: &str,
        tag: &str,
        prompt: &str,
        intent: &str,
        expected_proto: &str,
    ) {
        let key = format!("{stage}:{tag}");
        if !self.seen_cp_keys.insert(key) {
            return;
        }
        self.checkpoints.push(ObsCheckpoint {
            stage: stage.to_string(),
            tag: tag.to_string(),
            prompt: prompt.to_string(),
            expected_proto: expected_proto.to_string(),
            intent: intent.to_string(),
        });
    }

    fn make_plan(
        &self,
        button: Polarity,
        dec: &ActionDecision,
        surface_sig: u64,
        macro_buttons: Vec<Button>,
    ) -> ActionSlotPlan {
        ActionSlotPlan {
            button,
            target_badge_num: None,
            target_rect: Rect::new(0.1, 0.72, 0.8, 0.25),
            prototype_key_hash: dec.proto_id as u64,
            candidate_id: 0,
            label: dec.proto_name.clone(),
            net_score: dec.score,
            margin_over_runner_up: dec.margin,
            require_pre_scroll: false,
            commit_guard: false,
            resolved_plane: ResolvedPlane::Reflex,
            frame_seq: self.steps,
            expected_surface_sig: surface_sig,
            plan_hash: 0,
            expires_at_ms: (self.steps * 20) as i64 + 10_000,
            action_generation: self.gen,
            macro_buttons,
        }
        .seal()
    }

    /// Rotating-gate maps (Fortree Gym): the porymap collision grid does not
    /// include the gates, so a plain A* path bumps into them. Use the gate
    /// model (ported from pokeemerald) with the current VAR_TEMP orientations
    /// to plan one step toward the goal's target tile.
    fn rotating_gate_next_dir(
        &self,
        st: &serde_json::Value,
        map: &LiveMapData,
        goal: &ExploreGoal,
    ) -> Option<Button> {
        let gates = crate::rotating_gate::gates_for_map(&map.map_key)?;
        let gate_dbg = std::env::var_os("PP_NAV_DEBUG").is_some();
        let tv: Vec<i64> = st
            .pointer("/game/temp_vars")?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_i64())
            .collect();
        if tv.len() < 4 {
            return None;
        }
        let ori = crate::rotating_gate::orientations_from_temp_vars(&tv);
        if ori.len() < gates.len() {
            return None;
        }
        let target = match goal {
            ExploreGoal::Interact { target, .. } => *target,
            ExploreGoal::WalkTile { target } => *target,
            ExploreGoal::TraverseEdge { tile, .. } => *tile,
        };
        if map.player == target {
            return None;
        }
        let walkable = |x: i32, y: i32| -> bool {
            if x < 0 || y < 0 || x >= map.width || y >= map.height {
                return false;
            }
            let Some(ch) = map.cell(x, y) else {
                return false;
            };
            if !LiveMapData::is_walkable_tile(ch) {
                return false;
            }
            if map.real_objects().iter().any(|o| o.x == x && o.y == y) {
                return false;
            }
            if self
                .graph
                .virtual_obstacles
                .contains(&(map.map_key.clone(), x, y))
            {
                return false;
            }
            true
        };
        let ledge = |x: i32, y: i32| -> Option<usize> {
            match map.cell(x, y) {
                Some('↓') => Some(1),
                Some('↑') => Some(0),
                Some('←') => Some(2),
                Some('→') => Some(3),
                _ => None,
            }
        };
        let is_goal = |x: i32, y: i32| (x, y) == target;
        if gate_dbg {
            eprintln!(
                "[GATE_DBG] map={} player={:?} target={:?} ori={:?} vobs={}",
                map.map_key,
                map.player,
                target,
                ori,
                self.graph.virtual_obstacles.len()
            );
        }
        let plan = crate::rotating_gate::plan_path(
            &gates,
            &ori,
            map.player,
            &walkable,
            &ledge,
            &is_goal,
            20000,
        );
        if gate_dbg {
            eprintln!("[GATE_DBG] plan={:?}", plan.as_ref().map(|p| p.len()));
        }
        let plan = plan?;
        let d = *plan.first()?;
        Some(match d {
            0 => Button::Up,
            1 => Button::Down,
            2 => Button::Left,
            _ => Button::Right,
        })
    }

/// Single genuine Model + Batch-NMS control step (NO stage/coordinate/NPC hardcoding).
pub fn step_once(&mut self, stage: &str, milestone_epoch: usize) -> Result<()> {
        self.graph.current_step = self.steps;
        self.graph.no_progress_ticks = self.story_ticks;
        if milestone_epoch > self.last_milestone_epoch {
            self.last_milestone_epoch = milestone_epoch;
            self.steps_since_progress = 0;
            self.story_ticks = 0;
            self.interact_attempts.clear();
        self.patrol_answers.clear();
            self.edge_ui_interrupts.clear();
            self.border_push_misses.clear();
            self.last_edge_goal = None;
            self.edge_moved_since_ui = false;
            self.shop_buys_this_visit = 0;
            self.room_live_npc_talks.clear();
            self.menu_sds.reset();
            self.cognitive.on_milestone_epoch(self.steps);
        }
        let mut st = self.client.get_state()?;
        // Refresh the rotating-gate orientations from VAR_TEMP_0..3
        // (state.game.temp_vars) for the gate-aware SDS candidate scoring.
        if let Some(arr) = st.pointer("/game/temp_vars").and_then(|v| v.as_array()) {
            let tv: Vec<i64> = arr.iter().filter_map(|v| v.as_i64()).collect();
            if tv.len() >= 4 {
                crate::rotating_gate::set_current_orientations(Some(
                    crate::rotating_gate::orientations_from_temp_vars(&tv),
                ));
            }
        }
        let (fw, fh, frgb) = if let Some(b64) = st["visual"]["screenshot_base64"]
            .as_str()
            .filter(|s| !s.is_empty())
        {
            match pp_bridge::decode_b64_png(b64) {
                Ok(decoded) => decoded,
                Err(_) => {
                    let fr = self.client.frame_once()?;
                    (fr.w, fr.h, fr.rgb)
                }
            }
        } else {
            let fr = self.client.frame_once()?;
            (fr.w, fr.h, fr.rgb)
        };
        let t0 = Instant::now();
        let mut vis = self.models.eval_frame(&frgb, fw, fh)?;
        self.gpu_infer_ms_total += t0.elapsed().as_secs_f64() * 1000.0;
        self.vision_steps += 1;

        // CaptureGuard: pause briefly during black fades, but allow dark cave/gym center spotlight (e.g. Dewford Gym mean_luma=0.017).
        // W1 T0 guard boundary: exempt only when the RAM location matches the cached Porymap graph (active world).
        let ram_loc_key_pre = LiveMapData::canonical_key(st["player"]["location"].as_str().unwrap_or(""));
        let cached_map_key_pre = self.cached_map.as_ref().map(|m| m.map_key.as_str());
        if capture_guard_blocks(vis.mean_luma, vis.center_luma)
            && !Self::capture_guard_active_world_exempt(
                vis.mean_luma,
                vis.center_luma,
                &ram_loc_key_pre,
                cached_map_key_pre,
            )
        {
            std::thread::sleep(std::time::Duration::from_millis(15));
            self.total_gba_frames += 3;
            return Ok(());
        }
        self.slam_frame_seq = self.slam_frame_seq.saturating_add(1);
        if let Some(done_st) = Self::completed_from_state(&st) {
            self.last_completed = done_st;
        }
        self.graph.tick_temp_obstacles();
        let dlg_txt = st["game"]["dialog_text"].as_str().unwrap_or("").to_string();
        if !dlg_txt.trim().is_empty() {
            self.last_dlg_text = dlg_txt.trim().chars().take(120).collect();
        }
        let has_dl = !dlg_txt.trim().is_empty();
        let (party_size, party_lv, hp_ratio, _sp) = Self::party_stats(&st);
        let is_white_dialog_pre = vis.bottom_white_frac >= 0.55
            && vis.bottom_left_luma >= 0.80
            && vis.bottom_right_luma >= 0.80;
        let vis_bat_now = Self::is_vision_battle(&vis);
        let is_clear_ow = vis.screen_family == "field_overworld"
            && !is_white_dialog_pre
            && !vis_bat_now
            && (vis.mean_luma >= 0.08 || vis.center_luma >= 0.06)
            && vis.mean_luma <= 0.90;
        let loc_pre_key =
            LiveMapData::canonical_key(st["player"]["location"].as_str().unwrap_or(""));
        let xy_pre = st["player"]["position"]["x"]
            .as_i64()
            .map(|v| v as i32)
            .zip(st["player"]["position"]["y"].as_i64().map(|v| v as i32));
        let (pos_changed, loc_changed) = Self::battle_anchor_moved(
            self.battle_anchor_xy,
            self.battle_anchor_loc.as_deref(),
            xy_pre,
            &loc_pre_key,
        );
        let ram_in_battle = st["game"]["is_in_battle"].as_bool().unwrap_or(false);
        let (bat_entered, bat_exited) = Self::step_vis_in_battle(
            &mut self.vis_in_battle,
            &mut self.battle_vis_streak,
            &mut self.ow_exit_streak,
            &mut self.non_battle_vis_streak,
            party_size,
            &vis,
            is_clear_ow,
            pos_changed,
            loc_changed,
            ram_in_battle,
        );
        // The other way round: once the game itself has left a battle it had been in, two
        // looks are enough. Waiting for the picture sent battle inputs to the field.
        let mut bat_exited = bat_exited;
        if bat_entered {
            self.ram_saw_battle = false;
            self.ram_clear_looks = 0;
        }
        if self.vis_in_battle {
            self.ram_saw_battle |= ram_in_battle;
            self.ram_clear_looks = if ram_in_battle || !self.ram_saw_battle {
                0
            } else {
                self.ram_clear_looks.saturating_add(1)
            };
            if self.ram_clear_looks >= 2 {
                self.vis_in_battle = false;
                self.ow_exit_streak = 0;
                self.non_battle_vis_streak = 0;
                bat_exited = true;
            }
        }
        if bat_entered {
            self.battle_anchor_xy = xy_pre;
            self.battle_anchor_loc = (!loc_pre_key.is_empty()).then(|| loc_pre_key.clone());
            if self.use_visual_slam {
                if let (Some(ax), Some(ref aloc)) = (self.battle_anchor_xy, &self.battle_anchor_loc)
                {
                    self.slam
                        .rollback_recent_at(self.slam_frame_seq, 3, aloc, ax);
                }
            }
            self.battle_sds.on_battle_start();
        }
        if bat_exited {
            self.battle_anchor_xy = None;
            self.battle_anchor_loc = None;
            self.battle_sds.on_battle_end();
        }
        let in_battle = self.vis_in_battle;
        if std::env::var_os("PP_NAV_DEBUG").is_some()
            && (bat_entered || bat_exited || (in_battle && self.steps % 20 == 0))
        {
            let ev = if bat_entered {
                "enter"
            } else if bat_exited {
                "exit"
            } else {
                "in"
            };
            eprintln!(
                "[VIS_BATTLE {stage} step={} ev={ev} vscr={} proto={} sc={:.2} m={:.2} bl={:.2} br={:.2} wf={:.2} cool={:.2} ow_s={} nb_s={} ram={}]",
                self.steps,
                vis.screen_family,
                vis.proto_name,
                vis.score,
                vis.margin,
                vis.bottom_left_luma,
                vis.bottom_right_luma,
                vis.bottom_white_frac,
                vis.bottom_left_cool_frac,
                self.ow_exit_streak,
                self.non_battle_vis_streak,
                ram_in_battle as u8,
            );
        }
        if in_battle && has_dl {
            self.battle_sds.on_dialog_text(&dlg_txt);
        }
        let (active_hp_ratio, lowest_alive_ratio, first_fainted_idx, lowest_alive_idx) =
            Self::party_heal_targets(&st);
        let party_levels = Self::party_level_sum(&st);
        let leveled_up = Self::party_leveled_up(self.last_party_levels, party_levels);
        if party_levels.is_some() {
            self.last_party_levels = party_levels;
        }
        if leveled_up {
            self.evo_protect_until = self.steps + 180;
            self.level_up_declines = 0;
        }
        // The lead can gain its level while another member stands first in the
        // party, so the end of a training is also looked for on the field.
        if leveled_up || (!in_battle && self.graph.arena_training_done(party_lv)) {
            self.graph.on_party_level_up(party_lv);
            let pending_arenas: Vec<String> = self
                .graph
                .pending_object_maps
                .iter()
                .filter(|k| self.graph.arena_maps.contains(*k))
                .cloned()
                .collect();
            for g in pending_arenas {
                self.graph.visit_counts.remove(&g);
                self.graph.epoch_visited.remove(&g);
                self.graph.used_warp_entries.retain(|(_, dst), _| dst != &g);
                self.graph.goal_attempt_steps.retain(|k, _| !k.contains(&g));
            }
        }
        let lvup_active = !in_battle && self.steps < self.evo_protect_until;
        let (atk_pp, has_drain_move, low_stab_pp) =
            Self::party_atk_pp_and_drain(&st, &self.models.dex);
        let (potions, first_potion_slot, revives, first_revive_slot, _bag_slots, _has_loot) =
            Self::inventory_summary(&st, &self.models.dex);
        let mut caps = Self::extract_capabilities(&st, &self.models.dex);
        caps.clock_set = self.last_completed.contains("CLOCK_SET")
            || st["game"]["progress_context"]["clock_set"]
                .as_bool()
                .unwrap_or(false);
        let cap_changed = self
            .macro_planner
            .on_capability_change(&mut self.graph, &caps);
        if cap_changed
            && self
                .cognitive
                .active
                .as_ref()
                .is_some_and(|sg| sg.goal_type != "YES_OR_NO")
        {
            self.cognitive.active = None;
        }
        let money = Self::money_from_state(&st);
        let badges = Self::badges_from_state(&st);
        self.graph.cur_badges = badges;
        if (badges, party_size) != self.bag_downs_epoch {
            self.bag_start_downs = None;
            self.bag_downs_epoch = (badges, party_size);
        }
        let (ki_list, hm_list) = Self::inventory_key_items_and_hms(&st, &self.models.dex);
        self.journal
            .sync_inventory_and_badges(&self.graph.current_map, &ki_list, &hm_list, badges);
        self.last_is_champion = st["game"]["progress_context"]["is_champion"]
            .as_bool()
            .unwrap_or(false);
        if self.stop_badges.is_some_and(|goal| badges >= goal)
            || (self.stop_champion && self.last_is_champion)
        {
            // The run ends here. A new badge would still ask the planner for a route.
            self.last_seen_badges = badges;
            return Ok(());
        }
        let mut key_state_changed = false;
        if !self.progress_initialized {
            self.last_seen_badges = badges;
            self.last_seen_hms = hm_list.len();
            self.seen_ever_key_items.extend(ki_list.iter().cloned());
            self.last_seen_key_items = ki_list;
            self.progress_initialized = true;
        } else {
            let has_brand_new_ki = ki_list
                .iter()
                .any(|k| !self.seen_ever_key_items.contains(k));
            if badges > self.last_seen_badges
                || hm_list.len() > self.last_seen_hms
                || has_brand_new_ki
            {
                self.progress_epoch_bonus += 1;
                self.steps_since_progress = 0;
                self.story_ticks = 0;
                self.last_seen_badges = badges;
                self.last_seen_hms = hm_list.len();
                self.seen_ever_key_items.extend(ki_list.iter().cloned());
                self.last_seen_key_items = ki_list;
                key_state_changed = true;
            } else {
                self.last_seen_key_items = ki_list;
            }
        }
        if !in_battle {
            self.steps_since_progress = self.steps_since_progress.saturating_add(1);
            self.story_ticks = self.story_ticks.saturating_add(1);
        }
        if badges > self.gym_badges_at_entry
            && self.graph.arena_maps.contains(&self.graph.current_map)
        {
            self.graph
                .completed_map_keys
                .insert(self.graph.current_map.clone());
            self.graph.arena_whiteouts.remove(&self.graph.current_map);
            self.graph
                .arena_retreat_maps
                .remove(&self.graph.current_map);
            self.journal
                .push_event(format!("cleared:{}", self.graph.current_map));
        }
        let active_pp_sum: u32 = ordering_partner(&st)
            .unwrap_or(&st["game"]["battle_info"]["player_pokemon"])["move_pp"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_u64()).map(|x| x as u32).sum())
            .unwrap_or(atk_pp);
        let grind_mode = self.graph.any_arena_needs_grind(party_lv);
        let foe_lv_cur = st["game"]["battle_info"]["opponent_pokemon"]["level"]
            .as_u64()
            .unwrap_or(0) as u32;
        let want_xp = grind_mode || party_lv < 6 || (foe_lv_cur > 0 && party_lv < foe_lv_cur + 2);
        let max_run_tries: u32 = if want_xp { 0 } else { 3 };
        let in_arena_map = !self.graph.current_map.is_empty()
            && self.graph.arena_maps.contains(&self.graph.current_map);
        // A battle that began beside a scripted person, off the grass, is a match: the
        // game refuses to run from it, and three refusals were spent finding out.
        let scripted_match = in_battle
            && self.pre_battle_story_opponent.is_some()
            && !self.pre_battle_on_grass;
        let must_fight = self
            .battle_sds
            .must_fight(in_arena_map || scripted_match, want_xp);
        let is_trainer = self.battle_sds.escape_blocked;
        let allow_grass = party_size == 0 || party_lv < 6 || grind_mode;
        let active_fainted = in_battle
            && (st["game"]["battle_info"]["player_pokemon"]["is_fainted"]
                .as_bool()
                .unwrap_or(false)
                || st["game"]["battle_info"]["player_pokemon"]["current_hp"].as_u64() == Some(0));
        let is_battle_action_menu_vis =
            in_battle && vis.bottom_left_luma < 0.62 && vis.bottom_right_luma >= 0.62;
        if active_fainted && someone_in_reserve(&st) && !is_battle_action_menu_vis {
            self.fainted_streak += 1;
        } else {
            self.fainted_streak = 0;
        }
        // In a double battle the OTHER active pokemon can faint while
        // battle_info.player_pokemon (the lead) is still alive -> active_fainted
        // stays false and the party switch prompt looped on B presses.
        // A party_menu screen in battle IS the forced switch prompt.
        let is_forced_party_switch = self.fainted_streak >= 2
            || (in_battle && vis.screen_family == "party_menu");
        if !is_forced_party_switch {
            self.switch_phase = 0;
            self.switch_answered = false;
        }
        let in_arena_fight = must_fight || in_arena_map;
        let is_battle_action_menu = in_battle
            && !is_forced_party_switch
            && !is_clear_ow
            && vis.bottom_left_luma < 0.62
            && vis.bottom_right_luma >= 0.62;
        let is_battle_moves_menu = in_battle
            && !is_forced_party_switch
            && !is_clear_ow
            && vis.screen_family != "bag_menu"
            && vis.bottom_white_frac >= 0.35
            && vis.bottom_left_luma >= 0.62
            && vis.bottom_right_luma >= 0.62;
        self.foe_plate = if in_battle {
            foe_plate::read(&frgb, fw, fh)
        } else {
            None
        };
        if let Some(p) = self.foe_plate {
            self.last_foe_mark = Some(p.mark);
        }
        if is_battle_action_menu || is_battle_moves_menu {
            if let Some(mon) = active_battler(&st) {
                let hp = mon["current_hp"].as_u64().unwrap_or(0) as u32;
                let last_user_down = self.hits.last_user().is_some_and(|user| {
                    Self::party_array(&st).into_iter().flatten().any(|m| {
                        battler_name(m) == user && m["current_hp"].as_u64() == Some(0)
                    })
                });
                self.hits.look(
                    self.foe_plate.map(|p| p.mark),
                    battler_name(mon),
                    hp,
                    last_user_down,
                );
                let seen =
                    self.move_memory
                        .observe(self.foe_plate, battler_name(mon), &battler_pp(mon));
                if let Some((kind, share)) =
                    seen.filter(|_| std::env::var_os("PP_NAV_DEBUG").is_some())
                {
                    eprintln!(
                        "[MOVE_SEEN step={} user={} kind={kind:?} took={share:.2} foe={:?}]",
                        self.steps,
                        battler_name(mon),
                        self.foe_plate.map(|p| (p.mark & 0xffff, p.hp)),
                    );
                }
            }
        }
        let is_white_dialog_box = !in_battle
            && vis.bottom_white_frac >= 0.55
            && vis.bottom_left_luma >= 0.80
            && vis.bottom_right_luma >= 0.80;
        let strong_visual_dialog = Self::strong_visual_dialog_evidence(
            &vis.proto_name,
            vis.score,
            vis.bottom_white_frac,
            vis.bottom_left_luma,
            vis.bottom_right_luma,
            vis.bottom_arena_family,
        );
        let visual_yes_no = Self::visual_yes_no_prompt(&vis);
        let hp_pct = (hp_ratio * 100.0).round() as u32;

        // Honest independent Vision Confusion Telemetry (truth NEVER reads vis.screen_family)
        let loc_raw = st["player"]["location"].as_str().unwrap_or("").trim();
        let mut cur_loc_key = LiveMapData::canonical_key(loc_raw);
        let mut px_opt = st["player"]["position"]["x"].as_i64().map(|v| v as i32);
        let mut py_opt = st["player"]["position"]["y"].as_i64().map(|v| v as i32);
        let mut ram_xy = px_opt.zip(py_opt);
        self.menu_sds.on_overworld_frame(
            &cur_loc_key,
            ram_xy,
            !in_battle
                && !has_dl
                && !is_white_dialog_box
                && vis.screen_family == "field_overworld"
                && self.stuck < 2,
        );
        if !in_battle {
            if has_dl && !dlg_txt.trim().is_empty() {
                self.menu_sds.on_dialog_event(&dlg_txt);
            } else if is_white_dialog_box && self.dialog_streak >= 3 {
                let vis_sig = format!("vis_dlg:{:016x}", vis.surface_sig);
                self.menu_sds.on_dialog_event(&vis_sig);
            }
        }
        let luma_bin = (vis.mean_luma * 4.0).floor() as i32;
        let (rx, ry) = ram_xy.unwrap_or((-1, -1));
        let menu_scope = Self::menu_scope_key(&cur_loc_key, rx, ry, &vis);
        let player_name_empty = st["player"]["name"]
            .as_str()
            .unwrap_or("")
            .trim()
            .is_empty();
        let truth_family = if in_battle {
            "battle"
        } else if has_dl
            || is_white_dialog_box
            || loc_raw.is_empty()
            || player_name_empty
            || party_size == 0
        {
            "dialog"
        } else {
            "field_overworld"
        };
        let pred_coarse = match vis.screen_family {
            "battle_root" | "battle_moves" => "battle",
            "party_menu" if in_battle => "battle",
            "dialog" | "modal_confirm" | "start_menu" | "shop_modal" | "bag_menu" | "pc_menu"
            | "party_menu" => "dialog",
            "field_overworld" => "field_overworld",
            other => other,
        };
        self.vision_checked += 1;
        if vis.watchdog_triggered {
            self.vision_wd += 1;
            self.trap_blocks += 1;
        }
        if vis.is_trap {
            self.trap_blocks += 1;
        }
        *self
            .vision_confusion
            .entry(truth_family.to_string())
            .or_default()
            .entry(vis.screen_family.to_string())
            .or_insert(0) += 1;
        if pred_coarse == truth_family {
            self.vision_agree += 1;
        } else if std::env::var_os("PP_VIS_DEBUG").is_some() {
            eprintln!(
                "[VIS_MISS step={} loc={} has_dl={} bl={:.2} br={:.2} wf={:.2} cool={:.2} luma={:.2} truth={} pred={} proto={} sc={:.2} m={:.2} z={:.2} bot={}]",
                self.steps, loc_raw, has_dl as u8, vis.bottom_left_luma, vis.bottom_right_luma, vis.bottom_white_frac, vis.bottom_left_cool_frac, vis.mean_luma,
                truth_family, vis.screen_family, vis.proto_name, vis.score, vis.margin, vis.surprisal_z, vis.bottom_arena_family
            );
        }
        if let Some(dump_dir) = std::env::var_os("PP_DUMP_LIVE_DIR") {
            let lbl_id: usize = if in_battle {
                if is_battle_moves_menu {
                    1
                } else {
                    0
                }
            } else if truth_family == "dialog" {
                23
            } else {
                8
            };
            let fam_key = format!("{stage}:{lbl_id}");
            let cnt = self.dump_counts.entry(fam_key).or_insert(0);
            if vis.mean_luma >= 0.08 && *cnt < 40 && self.steps % 3 == 0 {
                *cnt += 1;
                self.dump_total += 1;
                let dir = Path::new(&dump_dir);
                let _ = std::fs::create_dir_all(dir);
                let fname = format!("f_{stage}_{:05}.rgb", self.dump_total);
                let mut small = vec![0u8; 168 * 112 * 3];
                let (wu, hu) = (fw as usize, fh as usize);
                if wu > 0 && hu > 0 && frgb.len() == wu * hu * 3 {
                    for y in 0..112usize {
                        let sy = (y * hu) / 112;
                        for x in 0..168usize {
                            let sx = (x * wu) / 168;
                            let src = (sy * wu + sx) * 3;
                            let dst = (y * 168 + x) * 3;
                            small[dst..dst + 3].copy_from_slice(&frgb[src..src + 3]);
                        }
                    }
                    if std::fs::write(dir.join(&fname), &small).is_ok() {
                        let line = serde_json::to_string(&json!({
                            "file": fname,
                            "stage": stage,
                            "label_id": lbl_id,
                            "truth_family": truth_family,
                            "in_battle": in_battle,
                        }))
                        .unwrap_or_default();
                        use std::io::Write;
                        if let Ok(mut f) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(dir.join("manifest.jsonl"))
                        {
                            let _ = writeln!(f, "{line}");
                        }
                    }
                }
            }
        }

        // Reset battle run counter when out of battle & detect whiteout recovery
        let exited_battle_this_step = !in_battle && self.was_in_battle;
        if !in_battle {
            if self.was_in_battle {
                let cur_loc =
                    LiveMapData::canonical_key(st["player"]["location"].as_str().unwrap_or(""));
                let whited_out = Self::battle_was_lost(
                    &self.pre_battle_map,
                    &cur_loc,
                    self.min_battle_hp,
                    self.pre_battle_hp,
                    hp_ratio,
                );
                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                    eprintln!(
                        "[BATTLE_END step={} lost={whited_out} from={} now={cur_loc} graph_map={} trainer={} story={:?} min_hp={:.2} hp={hp_ratio:.2}]",
                        self.steps,
                        self.pre_battle_map,
                        self.graph.current_map,
                        self.pre_battle_is_trainer,
                        self.pre_battle_story_opponent,
                        self.min_battle_hp
                    );
                }
                if whited_out {
                    if !self.pre_battle_map.is_empty()
                        && !self.graph.heal_hubs.contains(&self.pre_battle_map)
                    {
                        self.whiteout_target_map = Some(self.pre_battle_map.clone());
                    }
                    self.graph.interacted_keys.clear();
                    self.graph.blocked_edges.clear();
                    self.graph.door_refusals.clear();
                    self.graph.blocked_border_tiles.clear();
                    self.graph.virtual_obstacles.clear();
                    self.graph.reapply_script_barriers();
                    self.graph.blocked_obj_tiles.clear();
                    self.graph.blocked_moves.clear();
                    self.menu_sds.reset();
                    self.interact_attempts.clear();
        self.patrol_answers.clear();
                    self.edge_ui_interrupts.clear();
                    self.border_push_misses.clear();
                    self.edge_moved_since_ui = false;
                    self.heal_committed = false;
                    self.heal_resume_map = None;
                    // The lost battle used up supplies: shopping is open again.
                    self.shop_cooldown_until = 0;
                    self.graph.resupply_until = self.steps + 600;
                    self.shop_buys_this_visit = 0;
                    // Fainting on the way to heal must not lose the place the
                    // trip started from; otherwise resume where we fainted.
                    // Arenas have their own rematch logic.
                    let place = self.heal_resume_comp.take().or_else(|| {
                        self.graph.last_comp.clone().filter(|(m, _)| {
                            m == &self.pre_battle_map && !self.graph.arena_maps.contains(m)
                        })
                    });
                    if place.is_some() {
                        self.graph.set_resume(place);
                    }
                    self.cached_map = None;
                    self.map_cache_age = 0;
                    self.visit_objects.0.clear();
                    self.visit_objects.1.clear();
                    self.graph.wall_swept_maps.clear();
                    if self.use_visual_slam {
                        self.slam.last_loc = (!cur_loc.is_empty()).then_some(cur_loc.clone());
                        self.slam.last_pos = None;
                        self.slam.clear_pre_obs_ring();
                    }
                    // Losing to a scripted opponent needs the same answer as
                    // losing in an arena: retry once, then train a level first.
                    let lost_to_story = self.pre_battle_story_opponent.is_some()
                        && (self.pre_battle_is_trainer || !self.pre_battle_on_grass);
                    if lost_to_story {
                        eprintln!(
                            "[STORY_LOSS {stage} step={} map={} lv={party_lv}]",
                            self.steps, self.pre_battle_map
                        );
                    }
                    // A cave with trainers counts as an arena, but fainting to
                    // its wild Pokemon is not a match to win: no rematch intent.
                    let wild_habitat = self.pre_battle_story_opponent.is_none()
                        && self
                            .map_hazards
                            .get(&self.pre_battle_map)
                            .is_some_and(|h| {
                                h.wild_battles >= 3 && h.wild_battles > h.trainer_battles
                            });
                    if lost_to_story
                        || (!wild_habitat
                            && self.graph.arena_maps.contains(&self.pre_battle_map))
                    {
                        self.journal
                            .push_event(format!("wo:{}", self.pre_battle_map));
                        self.graph
                            .arena_retreat_maps
                            .insert(self.pre_battle_map.clone());
                        let wo_cnt = self.graph.record_arena_whiteout(
                            &self.pre_battle_map,
                            party_lv,
                            Self::level_worth_waiting_for(&st, &self.models.dex),
                        );
                        if wo_cnt >= 2 {
                            self.whiteout_target_map = None;
                        } else {
                            self.graph.visit_counts.remove(&self.pre_battle_map);
                            self.graph.epoch_visited.remove(&self.pre_battle_map);
                            self.graph
                                .used_warp_entries
                                .retain(|(_, dst), _| dst != &self.pre_battle_map);
                        }
                    }
                }
        if !self.pre_battle_map.is_empty() {
            // A battle that starts mid-step makes that step look blocked, so marks
            // next to the battle tile are dropped. Everything learned further
            // away stays after a wild battle: dropping it all sent the agent
            // back to the same rocks after every encounter. A trainer may open
            // a gate, so any other battle still clears the whole map.
            // No battle-type flag is read: prize money, a blocked escape, an arena
            // or a scripted opponent each mark a battle as not wild.
            let looks_wild = !whited_out
                && !self.pre_battle_is_trainer
                && money <= self.pre_battle_money
                && self.pre_battle_story_opponent.is_none()
                && !self.graph.arena_maps.contains(&self.pre_battle_map);
            let keep_far = looks_wild
                .then_some(self.pre_battle_xy)
                .flatten();
            self.graph
                .forget_blocks_after_battle(&self.pre_battle_map, keep_far);
            self.graph.reapply_script_barriers();
                    let drain = if whited_out {
                        1.0
                    } else {
                        (self.pre_battle_hp - hp_ratio).max(0.0)
                    };
                    if !whited_out && money > self.pre_battle_money {
                        self.pre_battle_is_trainer = true;
                        self.beaten_trainer_at = ram_xy.map(|at| (cur_loc.clone(), at));
                    }
                    let hz = self
                        .map_hazards
                        .entry(self.pre_battle_map.clone())
                        .or_default();
                    if self.pre_battle_is_trainer {
                        hz.trainer_hp_drain_ema = if hz.trainer_battles == 0 {
                            drain
                        } else {
                            0.65 * hz.trainer_hp_drain_ema + 0.35 * drain
                        };
                        hz.trainer_battles += 1;
                        hz.trainer_max_lv = hz.trainer_max_lv.max(self.pre_battle_foe_lv);
                        self.recent_trainer_drain_ema = if self.recent_trainer_drain_ema <= 0.0 {
                            drain.max(0.18)
                        } else {
                            0.65 * self.recent_trainer_drain_ema + 0.35 * drain.max(0.18)
                        };
                        self.recent_foe_lv = self.recent_foe_lv.max(self.pre_battle_foe_lv);
                        let is_indoor_map = if self.use_visual_slam {
                            self.slam
                                .maps
                                .get(&self.pre_battle_map)
                                .is_some_and(|sm| sm.confirmed_conns.is_empty())
                        } else {
                            self.cached_map
                                .as_ref()
                                .filter(|cm| cm.map_key == self.pre_battle_map)
                                .map_or_else(
                                    || {
                                        self.graph.edges.get(&self.pre_battle_map).is_some_and(
                                            |es| {
                                                !es.iter().any(|e| {
                                                    matches!(e.kind, DynamicEdgeKind::Border { .. })
                                                })
                                            },
                                        )
                                    },
                                    |cm| cm.connections.is_empty(),
                                )
                        };
                        let indoor_grassless_non_svc =
                            !self.graph.service_maps.contains(&self.pre_battle_map)
                                && !self.graph.grass_maps.contains(&self.pre_battle_map)
                                && is_indoor_map;
                        if indoor_grassless_non_svc
                            && hz.trainer_battles >= 1
                            && self.graph.arena_maps.insert(self.pre_battle_map.clone())
                            && self.graph.current_map == self.pre_battle_map
                        {
                            self.arena_entered_from_outside = true;
                        }
                    } else {
                        hz.wild_hp_drain_ema = if hz.wild_battles == 0 {
                            drain
                        } else {
                            0.65 * hz.wild_hp_drain_ema + 0.35 * drain
                        };
                        hz.wild_battles += 1;
                        hz.wild_max_lv = hz.wild_max_lv.max(self.pre_battle_foe_lv);
                    }
                }
                if !whited_out && self.pre_battle_is_trainer {
                    self.steps_since_progress = 0;
                }
                if !whited_out && self.pre_battle_is_trainer && !self.pre_battle_map.is_empty() {
                    // Defeating a trainer can open previously gated doors: re-evaluate this map's blocked exits.
                    let prefix = format!("{}->", self.pre_battle_map);
                    self.graph.blocked_edges.retain(|e| !e.starts_with(&prefix));
                    self.graph
                        .door_refusals
                        .retain(|e, _| !e.starts_with(&prefix));
                    self.edge_ui_interrupts
                        .retain(|k, _| !k.starts_with(&prefix));
                    self.border_push_misses
                        .retain(|k, _| !k.starts_with(&prefix));
                    self.room_exit_blocked = false;
                    // A won scripted battle is a story advance even when no
                    // badge, HM or key item changes hands: re-open rooms seen
                    // before it. Arena maps keep their own badge/retreat logic.
                    if let Some(key) = self.pre_battle_story_opponent.take() {
                        if money > self.pre_battle_money
                            && !self.graph.arena_maps.contains(&self.pre_battle_map)
                            && self.beaten_story_opponents.insert(key.clone())
                        {
                            self.progress_epoch_bonus += 1;
                            self.steps_since_progress = 0;
                            self.story_ticks = 0;
                            key_state_changed = true;
                            self.graph.arena_whiteouts.remove(&self.pre_battle_map);
                            self.graph.arena_retreat_maps.remove(&self.pre_battle_map);
                            eprintln!("[STORY_WIN {stage} step={} opponent={key}]", self.steps);
                        }
                    }
                }
                self.pre_battle_story_opponent = None;
                self.pre_battle_is_trainer = false;
                self.pre_battle_foe_lv = 0;
                self.graph.active_goal = None;
                self.graph.goal_attempt_steps.clear();
                self.near_edge = None;
                self.prev_was_ui = false;
                self.ui_streak = 0;
                self.indoor_policy_recent.clear();
            }
            self.was_in_battle = false;
            self.pre_battle_hp = hp_ratio;
            self.pre_battle_map.clear();
            self.min_battle_hp = 1.0;
            self.run_tries = 0;
            self.battle_nonmenu_streak = 0;
            self.battle_move_turns = 0;
            self.battle_potion_tries = 0;
            self.last_battle_pp_sum = [0; 2];
            self.stale_move_turns = [0; 2];
            self.last_move_slot = [None; 2];
            self.fainted_streak = 0;
            self.menu_backouts = 0;
            self.own_switches = (None, 0);
            self.care_turns = (None, 0);
            self.last_foe_mark = None;
            self.hits.battle_over();
            self.move_memory.forget_sent();
        } else {
            self.same_pos_dialog_turns = 0;
            self.prev_dlg_text.clear();
            if !self.was_in_battle {
                self.was_in_battle = true;
                self.battle_entry_party = Self::party_species_levels(&st);
                self.pre_battle_hp = hp_ratio;
                self.pre_battle_map = self.graph.current_map.clone();
                self.pre_battle_money = money;
                self.pre_battle_xy = xy_pre;
                self.pre_battle_on_grass = self
                    .cached_map
                    .as_ref()
                    .filter(|m| m.map_key == self.pre_battle_map)
                    .zip(xy_pre)
                    .is_some_and(|(m, (x, y))| m.cell(x, y) == Some('~'));
                // The cached map keeps the position of its last refresh, which can
                // be many tiles old; the opponent is next to the live position.
                self.pre_battle_story_opponent = self
                    .cached_map
                    .as_ref()
                    .filter(|m| m.map_key == self.pre_battle_map)
                    .and_then(|m| {
                        let p = &st["player"]["position"];
                        let at = (p["x"].as_i64()? as i32, p["y"].as_i64()? as i32);
                        Self::adjacent_story_opponent(m, at)
                    });
                self.min_battle_hp = hp_ratio;
                self.pre_battle_is_trainer = is_trainer;
                self.pre_battle_foe_lv = 0;
            }
            self.level_up_prompt = Self::level_up_prompt_for(
                &st,
                &self.battle_entry_party,
                &self.models.dex,
                self.steps < self.evo_protect_until,
                st["game"]["battle_info"]["is_trainer_battle"]
                    .as_bool()
                    .unwrap_or(false),
                money > self.pre_battle_money,
            );
            self.pre_battle_is_trainer |= is_trainer;
            let foe_lv = st["game"]["battle_info"]["opponent_pokemon"]["level"]
                .as_u64()
                .unwrap_or(0) as u32;
            self.pre_battle_foe_lv = self.pre_battle_foe_lv.max(foe_lv);
            self.min_battle_hp = self.min_battle_hp.min(hp_ratio);
            self.near_edge = None;
            self.ui_streak = 0;
            if self.last_xy.is_some() {
                self.battles_seen += 1;
                self.last_xy = None;
            }
            if is_battle_action_menu || is_battle_moves_menu || is_forced_party_switch {
                self.battle_nonmenu_streak = 0;
            } else {
                self.battle_nonmenu_streak += 1;
            }
        }

        if vis.screen_family == "modal_confirm" {
            self.modal_streak += 1;
        } else {
            self.modal_streak = 0;
        }
        if vis.screen_family == "dialog" && !has_dl {
            self.dialog_streak += 1;
            if self.dialog_streak == 1 {
                if let (Some(x), Some(y)) = (px_opt, py_opt) {
                    self.dialog_pushback = Some(((x, y), self.last_dir));
                }
            }
        } else {
            if self.dialog_streak > 0 {
                if let Some(((bx, by), ddir)) = self.dialog_pushback.take() {
                    let (dx, dy) = match ddir {
                        Button::Up => (0, -1),
                        Button::Down => (0, 1),
                        Button::Left => (-1, 0),
                        Button::Right => (1, 0),
                        _ => (0, 0),
                    };
                    if let (Some(x), Some(y)) = (px_opt, py_opt) {
                        // Dialog ended with the player pushed back exactly
                        // one tile: the tile in front was a scripted barrier
                        // (e.g. Route111's vicious sandstorm push-back).
                        // Do NOT mark a map-edge border transition as a
                        // permanent barrier: a visual-only dialog false
                        // positive at a town/route border previously marked
                        // interior tiles and blocked every return path.
                        let map_w = st
                            .pointer("/map/porymap/dimensions/width")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i32;
                        let map_h = st
                            .pointer("/map/porymap/dimensions/height")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i32;
                        let front_x = bx + dx;
                        let front_y = by + dy;
                        let front_on_map_boundary = map_w > 0
                            && map_h > 0
                            && (front_x <= 0
                                || front_y <= 0
                                || front_x >= map_w - 1
                                || front_y >= map_h - 1);
                        if std::env::var_os("PP_NAV_DEBUG").is_some() {
                            eprintln!(
                                "[SCRIPT_BARRIER_DBG step={} map={} old=({},{}) dir={:?} new=({},{}) front=({},{}) dims={}x{} boundary={} pushback={}]",
                                self.steps,
                                cur_loc_key,
                                bx,
                                by,
                                ddir,
                                x,
                                y,
                                front_x,
                                front_y,
                                map_w,
                                map_h,
                                front_on_map_boundary,
                                (x, y) == (bx - dx, by - dy)
                            );
                        }
                        if !front_on_map_boundary && (x, y) == (bx - dx, by - dy) {
                            self.graph.mark_script_barrier(&cur_loc_key, bx, by);
                            self.graph.active_goal = None;
                        }
                    }
                }
            }
            self.dialog_streak = 0;
        }
        let is_real_ui = has_dl
            || is_white_dialog_box
            || (matches!(vis.screen_family, "dialog" | "modal_confirm")
                && vis.surprisal_z >= 2.2
                && vis.margin >= 0.12);
        if !in_battle && is_real_ui {
            self.ui_streak += 1;
        }
        let mut edge_blocked_now = false;
        if self.prev_was_ui && !is_real_ui && !in_battle {
            let cur_loc =
                LiveMapData::canonical_key(st["player"]["location"].as_str().unwrap_or(""));
            let cur_rebased_xy = match (
                st["player"]["position"]["x"].as_i64(),
                st["player"]["position"]["y"].as_i64(),
            ) {
                (Some(px), Some(py)) => {
                    let (ox, oy) = if self.use_visual_slam {
                        (0, 0)
                    } else {
                        self.subgrid_origin.get(&cur_loc).copied().unwrap_or((0, 0))
                    };
                    Some((px as i32 - ox, py as i32 - oy))
                }
                _ => None,
            };
            let escorted_back = cur_rebased_xy
                .zip(self.last_xy)
                .is_some_and(|((cx, cy), (lx, ly))| (cx - lx).abs() + (cy - ly).abs() >= 3);
            let is_small_room = if self.use_visual_slam {
                self.slam.maps.get(&cur_loc).is_none_or(|sm| {
                    sm.confirmed_conns.is_empty() && ((sm.max_x + 2) * (sm.max_y + 2)) <= 200
                })
            } else {
                self.cached_map
                    .as_ref()
                    .is_none_or(|m| m.connections.is_empty() && (m.width * m.height) <= 200)
            };
            let edge_cand = self.near_edge.take().or_else(|| {
                ((is_small_room || escorted_back) && self.ui_streak >= 2)
                    .then(|| self.last_edge_goal.clone())
                    .flatten()
            });
            if self.ui_streak >= 2 {
                self.stuck = 0;
                if !cur_loc.is_empty() {
                    self.graph
                        .virtual_obstacles
                        .retain(|(m, _, _)| m != &cur_loc);
                    // Script push-back barriers are permanent for the session; the
                    // UI-streak recovery retain above must not drop them (stage_04
                    // barrier6: battle exit -> ui_streak>=2 -> vobs 4 -> 0).
                    self.graph.reapply_script_barriers();
                    self.graph
                        .blocked_moves
                        .retain(|(m, _, _, _, _)| m != &cur_loc);
                }
                if let Some(wm) = self.last_wall_interact_map.take() {
                    if !cur_loc.is_empty() && cur_loc == wm {
                        self.graph.wall_swept_maps.insert(wm);
                    }
                }
                if let Some((em, eid)) = edge_cand {
                    if !cur_loc.is_empty()
                        && cur_loc == em
                        && !self.graph.is_proven_room_door(&eid)
                    {
                        if self.edge_moved_since_ui {
                            self.edge_moved_since_ui = false;
                            if let Some(xy) = cur_rebased_xy {
                                self.last_xy = Some(xy);
                            }
                            let cnt = self.edge_ui_interrupts.entry(eid.clone()).or_insert(0);
                            *cnt += 1;
                            let is_intra_e = Self::is_same_map_door(&eid, &em);
                            let threshold = if eid.contains("->border:") {
                                3
                            } else if is_intra_e {
                                5
                            } else if self.ui_streak >= 3 {
                                2
                            } else {
                                3
                            };
                            if *cnt >= threshold {
                                let dest_key = self
                                    .graph
                                    .edges
                                    .get(&em)
                                    .and_then(|es| {
                                        es.iter()
                                            .find(|e| e.edge_id == eid)
                                            .map(|e| e.dest_key.clone())
                                    })
                                    .unwrap_or_else(|| {
                                        eid.rsplit(':')
                                            .next()
                                            .map(|s| s.split('@').next().unwrap_or(s).to_string())
                                            .unwrap_or_default()
                                    });
                                self.graph.mark_edge_blocked(eid);
                                self.journal
                                    .record_blocked_hint(&dest_key, &self.last_dlg_text);
                                edge_blocked_now = true;
                                self.room_exit_blocked = true;
                                let obj_prefix = format!("obj:{em}:");
                                let wander_prefix = format!("obj:wander:{em}:");
                                self.graph.interacted_keys.retain(|k| {
                                    !k.starts_with(&obj_prefix) && !k.starts_with(&wander_prefix)
                                });
                                self.interact_attempts.clear();
        self.patrol_answers.clear();
                            }
                        }
                    } else {
                        self.room_exit_blocked = false;
                    }
                } else {
                    self.room_exit_blocked = false;
                }
            }
            self.ui_streak = 0;
            self.graph.active_goal = None;
            self.stuck = 0;
        } else if !is_real_ui {
            self.ui_streak = 0;
        }
        self.prev_was_ui = is_real_ui && !in_battle;

        if !in_battle {
            Self::step_dialog_counters(
                &dlg_txt,
                &mut self.prev_dlg_text,
                &mut self.same_pos_dialog_turns,
                &mut self.modal_streak,
                is_real_ui,
                ram_xy.is_some() && self.last_xy == ram_xy,
            );
        }
        // Map & DynamicWorldGraph observation (when in overworld)
        let mut map_opt: Option<LiveMapData> = None;
        let mut goal_opt: Option<ExploreGoal> = None;
        let mut near_interactable = 0u8;
        let mut front_blocked = 0u8;
        let mut need_heal_flag = false;
        let mut heal_urgency_cur = 0.0f32;
        let mut exp_total_drain_cur = 0.32f32;
        let mut heal_hops_cur = 99usize;
        let mut heal_dist = 20usize;
        let mut mart_dist = 99usize;
        let visual_ui_blocks_map = has_dl
            || strong_visual_dialog
            || visual_yes_no
            || Self::bright_editor_state(&vis).is_some();
        if !in_battle && !visual_ui_blocks_map && !loc_raw.is_empty() {
            let prev_map_key = self.graph.current_map.clone();
            let mut active_w = fw;
            let mut active_h = fh;
            let mut active_frgb = frgb.clone();
            let mut is_transition =
                !cur_loc_key.is_empty() && cur_loc_key != self.graph.current_map;
            let is_seamless_border = if self.use_visual_slam {
                self.slam
                    .maps
                    .get(&prev_map_key)
                    .is_some_and(|sm| sm.confirmed_conns.values().any(|dest| dest == &cur_loc_key))
            } else {
                self.cached_map.as_ref().is_some_and(|m| {
                    m.map_key == prev_map_key
                        && m.connections
                            .iter()
                            .any(|c| LiveMapData::canonical_key(&c.map) == cur_loc_key)
                })
            };
            let mut transition_saw_dark = vis.mean_luma < 0.12 && vis.center_luma < 0.12;
            if is_transition && !prev_map_key.is_empty() && party_size > 0 && !is_seamless_border {
                let mut last_settle_pos = (cur_loc_key.clone(), px_opt, py_opt);
                let mut stable_bright = if transition_saw_dark { 0u8 } else { 1u8 };
                let mut free_looks = 0u8;
                let mut settled_fr = None;
                for _ in 0..36 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    let fresh_fr = self.client.frame_once().ok();
                    let (fluma, fcenter) = if let Some(ref f) = fresh_fr {
                        let (_, ml, cl) = frame_luma_stats(&f.rgb, f.w, f.h);
                        (ml, cl)
                    } else {
                        (1.0, 1.0)
                    };
                    let dark = fluma < 0.12 && fcenter < 0.12;
                    if dark {
                        transition_saw_dark = true;
                        stable_bright = 0;
                    } else if stable_bright == 0 {
                        if let Some(ref f) = fresh_fr {
                            if let Ok(v_mid) = self.models.eval_frame(&f.rgb, f.w, f.h) {
                                if Self::is_vision_battle(&v_mid) {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    let Ok(fresh_st) = self.client.get_state() else {
                        continue;
                    };
                    let locked = Self::controls_locked(&fresh_st);
                    free_looks = if locked == Some(false) { free_looks + 1 } else { 0 };
                    if dark && free_looks < 2 {
                        continue;
                    }
                    let floc = LiveMapData::canonical_key(
                        fresh_st["player"]["location"].as_str().unwrap_or("").trim(),
                    );
                    let fpx = fresh_st["player"]["position"]["x"]
                        .as_i64()
                        .map(|v| v as i32);
                    let fpy = fresh_st["player"]["position"]["y"]
                        .as_i64()
                        .map(|v| v as i32);
                    let fpos = (floc, fpx, fpy);
                    if fpos == last_settle_pos {
                        stable_bright = stable_bright.saturating_add(1);
                    } else {
                        stable_bright = 1;
                    }
                    last_settle_pos = fpos;
                    // A scene that opens with a text box waits for A, not for the pilot to wait.
                    let boxed = locked == Some(true)
                        && fluma <= 0.90 // and not the white fade out of a cave
                        && fresh_fr.as_ref().is_some_and(|f| {
                            self.models
                                .eval_frame(&f.rgb, f.w, f.h)
                                .is_ok_and(|v| Self::is_vision_dialog(&fresh_st, &v))
                        });
                    st = fresh_st;
                    if let Some(f) = fresh_fr {
                        settled_fr = Some(f);
                    }
                    if boxed
                        || Self::arrival_over(locked, free_looks, transition_saw_dark, stable_bright)
                    {
                        break;
                    }
                }
                if let Some(fr2) = settled_fr {
                    if let Ok(v2) = self.models.eval_frame(&fr2.rgb, fr2.w, fr2.h) {
                        vis = v2;
                        active_w = fr2.w;
                        active_h = fr2.h;
                        active_frgb = fr2.rgb;
                    }
                }
                cur_loc_key = LiveMapData::canonical_key(
                    st["player"]["location"].as_str().unwrap_or("").trim(),
                );
                px_opt = st["player"]["position"]["x"].as_i64().map(|v| v as i32);
                py_opt = st["player"]["position"]["y"].as_i64().map(|v| v as i32);
                ram_xy = px_opt.zip(py_opt);
                is_transition = !cur_loc_key.is_empty() && cur_loc_key != self.graph.current_map;
                if Self::transition_settle_interrupted(&st, &vis) {
                    return Ok(());
                }
            }
            let intra_jump = !is_transition
                && !cur_loc_key.is_empty()
                && party_size > 0
                && self
                    .last_xy
                    .zip(ram_xy)
                    .is_some_and(|((lx, ly), (nx, ny))| (lx - nx).abs() + (ly - ny).abs() >= 4);
            if intra_jump {
                let mut stable_clear = 0u8;
                let mut settled_fr = None;
                for _ in 0..12 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    let fresh_fr = self.client.frame_once().ok();
                    let (fluma, fcenter) = if let Some(ref f) = fresh_fr {
                        let (_, ml, cl) = frame_luma_stats(&f.rgb, f.w, f.h);
                        (ml, cl)
                    } else {
                        (1.0, 1.0)
                    };
                    if (fluma < 0.12 && fcenter < 0.12) || fluma > 0.92 {
                        stable_clear = 0;
                        continue;
                    }
                    stable_clear = stable_clear.saturating_add(1);
                    if let Some(f) = fresh_fr {
                        settled_fr = Some(f);
                    }
                    if stable_clear >= 2 {
                        break;
                    }
                }
                if let Ok(fresh_st) = self.client.get_state() {
                    st = fresh_st;
                    cur_loc_key = LiveMapData::canonical_key(
                        st["player"]["location"].as_str().unwrap_or("").trim(),
                    );
                    px_opt = st["player"]["position"]["x"].as_i64().map(|v| v as i32);
                    py_opt = st["player"]["position"]["y"].as_i64().map(|v| v as i32);
                    ram_xy = px_opt.zip(py_opt);
                }
                if let Some(fr2) = settled_fr {
                    if let Ok(v2) = self.models.eval_frame(&fr2.rgb, fr2.w, fr2.h) {
                        vis = v2;
                        active_w = fr2.w;
                        active_h = fr2.h;
                        active_frgb = fr2.rgb;
                    }
                }
                if Self::transition_settle_interrupted(&st, &vis) {
                    return Ok(());
                }
            } else if exited_battle_this_step
                && !is_transition
                && !cur_loc_key.is_empty()
                && party_size > 0
            {
                let mut prev_luma: Option<(f32, f32)> = Some((vis.mean_luma, vis.center_luma));
                let mut stable_clear = 0u8;
                let mut settled_fr = None;
                for _ in 0..14 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    let fresh_fr = self.client.frame_once().ok();
                    let (fluma, fcenter) = if let Some(ref f) = fresh_fr {
                        let (_, ml, cl) = frame_luma_stats(&f.rgb, f.w, f.h);
                        (ml, cl)
                    } else {
                        (1.0, 1.0)
                    };
                    if (fluma < 0.04 && fcenter < 0.04) || fluma > 0.90 {
                        stable_clear = 0;
                        prev_luma = None;
                        continue;
                    }
                    if prev_luma.is_some_and(|(pm, pc)| {
                        (fluma - pm).abs() < 0.012 && (fcenter - pc).abs() < 0.015
                    }) {
                        stable_clear = stable_clear.saturating_add(1);
                    } else {
                        stable_clear = 1;
                    }
                    prev_luma = Some((fluma, fcenter));
                    if let Some(f) = fresh_fr {
                        settled_fr = Some(f);
                    }
                    if stable_clear >= 2 {
                        break;
                    }
                }
                if let Ok(fresh_st) = self.client.get_state() {
                    st = fresh_st;
                    cur_loc_key = LiveMapData::canonical_key(
                        st["player"]["location"].as_str().unwrap_or("").trim(),
                    );
                    px_opt = st["player"]["position"]["x"].as_i64().map(|v| v as i32);
                    py_opt = st["player"]["position"]["y"].as_i64().map(|v| v as i32);
                    ram_xy = px_opt.zip(py_opt);
                }
                if let Some(fr2) = settled_fr {
                    if let Ok(v2) = self.models.eval_frame(&fr2.rgb, fr2.w, fr2.h) {
                        vis = v2;
                        active_w = fr2.w;
                        active_h = fr2.h;
                        active_frgb = fr2.rgb;
                    }
                }
                if Self::transition_settle_interrupted(&st, &vis) {
                    return Ok(());
                }
            }
            let cur_loc_str = st["player"]["location"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_string();
            let mut from_vm = false;
            let parsed_map = if self.use_visual_slam {
                if let Some(cur_xy) = ram_xy.filter(|_| !cur_loc_key.is_empty()) {
                    let clean_ow_frame = !has_dl
                        && !is_white_dialog_box
                        && vis.screen_family == "field_overworld"
                        && (vis.mean_luma >= 0.04 || vis.center_luma >= 0.04)
                        && vis.mean_luma <= 0.90;
                    if clean_ow_frame {
                        let tv = self.models.tile_vision.predict_grid(
                            &active_frgb,
                            active_w,
                            active_h,
                        )?;
                        let transition_from = self
                            .slam
                            .last_loc
                            .clone()
                            .filter(|pl| !pl.is_empty() && pl != &cur_loc_key);
                        if let Some(prev_loc) = transition_from {
                            let prev_pos = self.slam.last_pos.unwrap_or((-1, -1));
                            self.slam.record_transition(
                                &prev_loc,
                                prev_pos,
                                self.last_dir,
                                &cur_loc_key,
                                cur_xy,
                                transition_saw_dark,
                                self.last_action_was_move,
                                exited_battle_this_step,
                                &tv,
                            );
                        } else if self.last_action_was_move
                            && self.prev_move_dir == Some(self.last_dir)
                            && self.slam.last_loc.as_deref() == Some(cur_loc_key.as_str())
                            && self.slam.last_pos == Some(cur_xy)
                            && self.stuck >= 1
                        {
                            let (dx, dy) = match self.last_dir {
                                Button::Up => (0, -1),
                                Button::Down => (0, 1),
                                Button::Left => (-1, 0),
                                Button::Right => (1, 0),
                                _ => (0, 0),
                            };
                            if dx != 0 || dy != 0 {
                                self.slam
                                    .record_bump(&cur_loc_key, (cur_xy.0 + dx, cur_xy.1 + dy));
                            }
                        }
                        if self.slam.last_loc.as_deref() != Some(cur_loc_key.as_str()) {
                            self.slam.clear_pre_obs_ring();
                        }
                        self.slam.snapshot_before_observe(
                            self.slam_frame_seq,
                            &cur_loc_key,
                            cur_xy,
                        );
                        self.slam.observe_frame(&cur_loc_str, cur_xy, &tv);
                        self.last_tile_grid = Some(tv);
                        self.slam.last_loc = Some(cur_loc_key.clone());
                        self.slam.last_pos = Some(cur_xy);
                    }
                    (self.slam.maps.contains_key(&cur_loc_key) || clean_ow_frame)
                        .then(|| self.slam.synthesize_live_map(&cur_loc_str, cur_xy))
                } else {
                    None
                }
            } else {
                let is_valid_map_pos = |m: &LiveMapData| -> bool {
                    m.player.0 >= 0
                        && m.player.0 < m.width
                        && m.player.1 >= 0
                        && m.player.1 < m.height
                        && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                            .into_iter()
                            .any(|(dx, dy)| {
                                m.cell(m.player.0 + dx, m.player.1 + dy)
                                    .is_some_and(LiveMapData::is_walkable_tile)
                            })
                };
                let rebase_subgrid =
                    |m: &mut LiveMapData, origins: &mut HashMap<String, (i32, i32)>| {
                        if m.player.0 >= 0
                            && m.player.0 < m.width
                            && m.player.1 >= 0
                            && m.player.1 < m.height
                        {
                            origins.remove(&m.map_key);
                            return;
                        }
                        if let Some(&(ox, oy)) = origins.get(&m.map_key) {
                            let (rx, ry) = (m.player.0 - ox, m.player.1 - oy);
                            if rx >= 0 && rx < m.width && ry >= 0 && ry < m.height {
                                m.player = (rx, ry);
                                return;
                            }
                        }
                        let best_warp = m
                            .warps
                            .iter()
                            .filter(|w| w.x >= 0 && w.x < m.width && w.y >= 0 && w.y < m.height)
                            .min_by_key(|w| {
                                let dest_mismatch =
                                    if LiveMapData::canonical_key(&w.dest_map) == prev_map_key {
                                        0
                                    } else {
                                        1
                                    };
                                let dx = (w.x - m.player.0).abs();
                                (dest_mismatch, dx, -w.y)
                            });
                        if let Some(w) = best_warp {
                            let ox = m.player.0 - w.x;
                            let oy = m.player.1 - w.y;
                            origins.insert(m.map_key.clone(), (ox, oy));
                            m.player = (w.x, w.y);
                        }
                    };
                let cached_xy = px_opt.zip(py_opt).map(|(px, py)| {
                    let (ox, oy) = self
                        .subgrid_origin
                        .get(&cur_loc_key)
                        .copied()
                        .unwrap_or((0, 0));
                    (px - ox, py - oy)
                });
                // Recover the last full Porymap snapshot when a transient MCP/map-state
                // refresh fails. The visual viewport is only a last resort: it has no
                // object/connection metadata and must not erase an already valid map.
                let cached_template = self.cached_map.clone();
                let cached_recover = || -> Option<LiveMapData> {
                    let cm = cached_template.as_ref()?;
                    if !cur_loc_key.is_empty() && cm.map_key != cur_loc_key {
                        return None;
                    }
                    let (rx, ry) = cached_xy.or(ram_xy)?;
                    let mut m = cm.clone();
                    m.player = (rx, ry);
                    is_valid_map_pos(&m).then_some(m)
                };
                if is_transition {
                    // Every entry deserves a fresh query: the visual stand-in has
                    // one exit and no characters, and once forced it was never
                    // questioned again.
                    self.gridless_fail_counts.remove(&cur_loc_key);
                }
                let force_visual = !cur_loc_key.is_empty()
                    && self
                        .gridless_fail_counts
                        .get(&cur_loc_key)
                        .copied()
                        .unwrap_or(0)
                        >= 3
                    && cached_template
                        .as_ref()
                        .is_none_or(|cm| cm.map_key != cur_loc_key);
                let raw_parsed = if force_visual {
                    from_vm = true;
                    LiveMapData::from_visual_map(&st)
                } else if let Some(cm) = self.cached_map.as_ref().filter(|cm| {
                    !cur_loc_key.is_empty()
                        && cm.map_key == cur_loc_key
                        && cached_xy.is_some_and(|(rx, ry)| {
                            rx >= 0 && rx < cm.width && ry >= 0 && ry < cm.height
                        })
                        && self.stuck == 0
                        && !self.prev_was_ui
                        && !self.was_in_battle
                        && self.map_cache_age < 25
                }) {
                    let mut m = cm.clone();
                    m.player = cached_xy.unwrap();
                    self.map_cache_age += 1;
                    Some(m)
                } else {
                    let mcp_raw = self.client.mcp_get_map_data();
                    if std::env::var_os("PP_NAV_DEBUG").is_some() {
                        if let Err(ref e) = mcp_raw {
                            eprintln!("[MAP_FETCH_ERR loc={} err={e}]", cur_loc_key);
                        }
                    }
                    if let Ok(ref raw) = mcp_raw {
                        let mk = raw
                            .get("location")
                            .and_then(|v| v.as_str())
                            .map(LiveMapData::canonical_key)
                            .unwrap_or_default();
                        if self
                            .graph
                            .rotating_puzzle
                            .as_ref()
                            .is_none_or(|p| p.map_key != mk)
                        {
                            if let Some(rp) =
                                crate::rotating_puzzle::RotatingPuzzle::from_map_json(raw, &mk)
                            {
                                self.graph.rotating_puzzle = Some(rp);
                            }
                        }
                        if self
                            .graph
                            .ice_puzzle
                            .as_ref()
                            .is_none_or(|p| p.map_key != mk)
                        {
                            if let Some(ip) =
                                crate::ice_puzzle::IcePuzzle::from_map_json(raw, &mk)
                            {
                                self.graph.ice_puzzle = Some(ip);
                            }
                        }
                    }
                    let mut m_raw = mcp_raw.ok().and_then(|raw| LiveMapData::from_json(&raw));
                    if let Some(ref mut m) = m_raw {
                        rebase_subgrid(m, &mut self.subgrid_origin);
                    }
                    let is_stale_warp_pos = |m: &LiveMapData| -> bool {
                        self.last_xy == Some(m.player)
                            && !m.warps.iter().any(|w| {
                                LiveMapData::canonical_key(&w.dest_map) == prev_map_key
                                    && (w.x - m.player.0).abs() + (w.y - m.player.1).abs() <= 3
                            })
                    };
                    if is_transition && party_size > 0 {
                        if let Some(ref m) = m_raw {
                            if !is_valid_map_pos(m) || is_stale_warp_pos(m) {
                                for _ in 0..8 {
                                    std::thread::sleep(std::time::Duration::from_millis(20));
                                    m_raw = self
                                        .client
                                        .mcp_get_map_data()
                                        .ok()
                                        .and_then(|raw| LiveMapData::from_json(&raw));
                                    if let Some(ref mut m2) = m_raw {
                                        rebase_subgrid(m2, &mut self.subgrid_origin);
                                    }
                                    if m_raw.as_ref().is_some_and(|mm| {
                                        is_valid_map_pos(mm) && !is_stale_warp_pos(mm)
                                    }) {
                                        break;
                                    }
                                }
                                if m_raw.as_ref().is_some_and(&is_stale_warp_pos) {
                                    std::thread::sleep(std::time::Duration::from_millis(20));
                                    return Ok(());
                                }
                            }
                        } else {
                            // Right after a warp the grid may not be loaded yet.
                            // One retry was enough only while requests were slow;
                            // a miss here builds a one-exit stand-in room and the
                            // agent walks straight back out of a real arena.
                            for _ in 0..8 {
                                std::thread::sleep(std::time::Duration::from_millis(20));
                                m_raw = self
                                    .client
                                    .mcp_get_map_data()
                                    .ok()
                                    .and_then(|raw| LiveMapData::from_json(&raw));
                                if m_raw.is_some() {
                                    break;
                                }
                            }
                            if let Some(ref mut m2) = m_raw {
                                rebase_subgrid(m2, &mut self.subgrid_origin);
                            }
                        }
                    }
                    let mut fallback_map = |reason: &str, detail: String| {
                        if let Some(m) = cached_recover() {
                            if std::env::var_os("PP_NAV_DEBUG").is_some() {
                                eprintln!(
                                    "[MAP_FALLBACK reason={reason} loc={} action=cached player={:?} {detail}]",
                                    cur_loc_key, m.player
                                );
                            }
                            from_vm = false;
                            Some(m)
                        } else {
                            if std::env::var_os("PP_NAV_DEBUG").is_some() {
                                eprintln!(
                                    "[MAP_FALLBACK reason={reason} loc={} action=visual {detail}]",
                                    cur_loc_key
                                );
                            }
                            from_vm = true;
                            LiveMapData::from_visual_map(&st)
                        }
                    };
                    match m_raw {
                        Some(m)
                            if (cur_loc_key.is_empty() || m.map_key == cur_loc_key)
                                && is_valid_map_pos(&m) =>
                        {
                            if !cur_loc_key.is_empty() {
                                self.gridless_fail_counts.remove(&cur_loc_key);
                            }
                            Some(m)
                        }
                        Some(m) => {
                            let reason = if !cur_loc_key.is_empty() && m.map_key != cur_loc_key {
                                "map_key_mismatch"
                            } else {
                                "invalid_map_pos"
                            };
                            fallback_map(
                                reason,
                                format!(
                                    "got={} player={:?} size={}x{}",
                                    m.map_key, m.player, m.width, m.height
                                ),
                            )
                        }
                        None => {
                            Self::note_missing_grid(
                                &mut self.gridless_fail_counts,
                                &cur_loc_key,
                                cached_recover().is_some(),
                            );
                            fallback_map("no_porymap_grid", String::new())
                        }
                    }
                };
                match raw_parsed {
                    Some(m)
                        if !from_vm
                            && (m.player.0 < 0
                                || m.player.0 >= m.width
                                || m.player.1 < 0
                                || m.player.1 >= m.height) =>
                    {
                        from_vm = true;
                        LiveMapData::from_visual_map(&st)
                    }
                    other => other,
                }
            };
            if let Some(mut map) = parsed_map {
                if !self.use_visual_slam && !from_vm {
                    if self.visit_objects.0 != map.map_key {
                        self.visit_objects = (map.map_key.clone(), map.objects.clone());
                    } else {
                        let mut seen_keys: HashSet<String> = self
                            .visit_objects
                            .1
                            .iter()
                            .map(|o| DynamicWorldGraph::obj_key(&map.map_key, o))
                            .collect();
                        for o in &map.objects {
                            let k = DynamicWorldGraph::obj_key(&map.map_key, o);
                            if seen_keys.insert(k) {
                                self.visit_objects.1.push(o.clone());
                            }
                        }
                        if map.objects.len() < self.visit_objects.1.len() {
                            map.objects = self
                                .visit_objects
                                .1
                                .iter()
                                .filter(|o| (o.x, o.y) != map.player)
                                .cloned()
                                .collect();
                        }
                    }
                }
                // Rotating-tile puzzle: move the solid statue objects to the
                // simulated positions (the static porymap template is stale).
                if let Some(rp) = self.graph.rotating_puzzle.as_ref() {
                    if rp.map_key == map.map_key {
                        rp.apply_to_objects(&mut map);
                    }
                }
                // Sootopolis ice puzzle: unlocked stairs become walkable.
                if let Some(ice) = self.graph.ice_puzzle.as_ref() {
                    if ice.map_key == map.map_key {
                        ice.apply_to_map(&mut map);
                    }
                }
                if !self.use_visual_slam
                    && !from_vm
                    && (self
                        .cached_map
                        .as_ref()
                        .is_none_or(|cm| cm.map_key != map.map_key)
                        || self.map_cache_age == 0)
                {
                    self.cached_map = Some(map.clone());
                    self.map_cache_age = 0;
                }
                let invalid_00 = map.player == (0, 0)
                    && [(1, 0), (0, 1), (-1, 0), (0, -1)]
                        .into_iter()
                        .all(|(dx, dy)| {
                            !map.cell(dx, dy).is_some_and(LiveMapData::is_walkable_tile)
                        });
                if !invalid_00
                    && map.player.0 >= 0
                    && map.player.0 < map.width
                    && map.player.1 >= 0
                    && map.player.1 < map.height
                {
                    let prev_map = self.graph.current_map.clone();
                    let eff_epoch =
                        milestone_epoch.max(self.last_completed.len()) + self.progress_epoch_bonus;
                    let pre_obs_epoch = self.graph.epoch;
                    if LiveMapData::canonical_key(st["player"]["location"].as_str().unwrap_or(""))
                        == map.map_key
                    {
                        crate::elevation::refresh(&st, &map.map_key);
                        if let (Some(x), Some(y)) = (px_opt, py_opt) {
                            crate::elevation::note_walker(&map.map_key, x, y);
                        }
                    }
                    self.graph.observe_map(&map, eff_epoch);
                    let (_comp_id, comp_is_new) = self.graph.observe_component(&map);
                    // First steps in a new outdoor area are progress. Advice given
                    // before it was reached can only lead back: in stage_01 it
                    // pulled the agent off the far side of the forest after two
                    // steps. The planner is asked again on the next stall.
                    let reached_new_area = comp_is_new && !map.connections.is_empty();
                    if (std::mem::take(&mut self.graph.resume_arrived) || reached_new_area)
                        && self
                            .cognitive
                            .active
                            .as_ref()
                            .is_some_and(|sg| sg.goal_type != "YES_OR_NO")
                    {
                        self.cognitive.active = None;
                    }
                    self.graph
                        .record_visit(&map.map_key, map.player.0, map.player.1);
                    if Self::is_indoor_policy_room(&map) {
                        if !self.use_visual_slam
                            && self.models.indoor_policy.is_some()
                            && !has_dl
                            && !is_white_dialog_box
                            && vis.screen_family == "field_overworld"
                        {
                            self.last_tile_grid = self
                                .models
                                .tile_vision
                                .predict_grid(&active_frgb, active_w, active_h)
                                .ok();
                        }
                        let ram_pos = (
                            st["player"]["position"]["x"]
                                .as_i64()
                                .unwrap_or(map.player.0 as i64) as i32,
                            st["player"]["position"]["y"]
                                .as_i64()
                                .unwrap_or(map.player.1 as i64) as i32,
                        );
                        let _ = self.sync_indoor_memory(&map.map_key, ram_pos);
                    }
                    if prev_map != map.map_key {
                        eprintln!(
                                "[TRACE {stage} step={}] {} -> {} pos=({},{}) slam={} vm={} lv={party_lv} hp={hp_pct}% epoch={eff_epoch}",
                                self.steps, prev_map, map.map_key, map.player.0, map.player.1, self.use_visual_slam as u8, from_vm as u8
                            );
                        if std::env::var_os("PP_NAV_DEBUG").is_some()
                            && !(self.graph.arena_whiteouts.is_empty()
                                && self.graph.arena_retreat_maps.is_empty()
                                && self.graph.resume_comp.is_none()
                                && self.whiteout_target_map.is_none())
                        {
                            eprintln!(
                                "[ARENA_STATE step={} retreat={:?} whiteouts={:?} target={:?} resume={:?}/{:?}]",
                                self.steps,
                                self.graph.arena_retreat_maps,
                                self.graph.arena_whiteouts,
                                self.whiteout_target_map,
                                self.heal_resume_map,
                                self.graph.resume_comp
                            );
                        }
                        self.journal.clear_blocked_hint(&map.map_key);
                        self.last_dlg_text.clear();
                        let cur_badges = Self::badges_from_state(&st);
                        let vc_now = self
                            .graph
                            .visit_counts
                            .get(&map.map_key)
                            .copied()
                            .unwrap_or(0);
                        if self.graph.epoch > pre_obs_epoch || cur_badges > self.gym_badges_at_entry
                        {
                            self.steps_since_progress = 0;
                            self.story_ticks = 0;
                            self.room_live_npc_talks.clear();
                        }
                        let in_arena_pair = self.graph.arena_maps.contains(&prev_map)
                            || self.graph.is_arena_map(&map);
                        let progressed = if in_arena_pair {
                            comp_is_new
                                || cur_badges > self.gym_badges_at_entry
                                || self.graph.epoch > pre_obs_epoch
                        } else {
                            vc_now <= 1
                                || self.graph.epoch > pre_obs_epoch
                                || cur_badges > self.gym_badges_at_entry
                                || self.graph.service_maps.contains(&prev_map)
                        };
                        self.graph
                            .sds
                            .observe_outcome(progressed, &prev_map, &map.map_key);
                        let battled_inside = self.battles_seen > self.battles_at_map_entry;
                        let room_progressed = progressed || cur_badges > self.gym_badges_at_entry;
                        self.graph.record_indoor_exit_outcome(
                            &prev_map,
                            room_progressed,
                            self.heal_committed,
                            battled_inside,
                        );
                        self.battles_at_map_entry = self.battles_seen;
                        if self.graph.arena_maps.contains(&prev_map)
                            && cur_badges > self.gym_badges_at_entry
                        {
                            self.graph.completed_map_keys.insert(prev_map.clone());
                            self.graph.arena_whiteouts.remove(&prev_map);
                            self.graph.arena_retreat_maps.remove(&prev_map);
                            self.journal.push_event(format!("cleared:{prev_map}"));
                        }
                        if self.graph.arena_maps.contains(&prev_map)
                            && !self.graph.epoch_exhausted_rooms.contains(&prev_map)
                            && self.arena_entered_from_outside
                            && cur_badges <= self.gym_badges_at_entry
                            && (battled_inside
                                || self.graph.arena_whiteouts.contains_key(&prev_map))
                            // A retreat is a trip to recover and retry (heal or
                            // whiteout), not merely "some object is still
                            // pending". A trainer-filled dungeon (arena_like)
                            // re-entered on pending objects loops forever:
                            // stage_02 replay #6, Rusturf Tunnel 4859→21780,
                            // COG_PLAN 21678 GOTO_MAP:RUSTURFTUNNEL, rw[2]=1.0.
                            && (self.heal_committed
                                || self.graph.arena_whiteouts.contains_key(&prev_map))
                        {
                            self.graph.arena_retreat_maps.insert(prev_map.clone());
                            self.graph.visit_counts.remove(&prev_map);
                            self.graph.epoch_visited.remove(&prev_map);
                            self.graph
                                .used_warp_entries
                                .retain(|(_, dst), _| dst != &prev_map);
                            let obj_prefix = format!("obj:{prev_map}:");
                            let wander_prefix = format!("obj:wander:{prev_map}:");
                            self.graph.interacted_keys.retain(|k| {
                                !k.starts_with(&obj_prefix) && !k.starts_with(&wander_prefix)
                            });
                            self.interact_attempts.retain(|k, _| {
                                !k.starts_with(&obj_prefix) && !k.starts_with(&wander_prefix)
                            });
                        } else if self.graph.arena_retreat_maps.contains(&prev_map)
                            && cur_badges <= self.gym_badges_at_entry
                        {
                            // A retreat re-entry that still produced no badge
                            // progress: stop retreating to the same arena this
                            // epoch. stage_02 replay #7: Rusturf Tunnel retreat
                            // was set at 11453, and at the Briney house 12547
                            // rw[2]=0.98 was back (exit warp 0.881 > Briney 0.831).
                            self.graph.arena_retreat_maps.remove(&prev_map);
                            self.graph.epoch_exhausted_rooms.insert(prev_map.clone());
                            self.graph.pending_object_maps.remove(&prev_map);
                        } else if self.graph.arena_retreat_maps.contains(&prev_map)
                            && !self.heal_committed
                            && !self.graph.pending_object_maps.contains(&prev_map)
                        {
                            self.graph.arena_retreat_maps.remove(&prev_map);
                        }
                        if self.graph.is_arena_map(&map)
                            || (map.connections.is_empty() && !map.has_service_counter())
                        {
                            self.gym_badges_at_entry = cur_badges;
                        }
                        self.arena_entered_from_outside =
                            !prev_map.is_empty() && self.graph.is_arena_map(&map);
                        self.room_exit_blocked = false;
                        let near_e = self.near_edge.take();
                        self.graph.record_warp_departure(
                            &prev_map,
                            &map.map_key,
                            near_e
                                .as_ref()
                                .and_then(|(em, eid)| (em == &prev_map).then_some(eid.as_str())),
                            self.last_xy,
                        );
                        if let Some((em, eid)) = near_e {
                            if em == prev_map {
                                self.graph.record_edge_alias(&prev_map, &eid, &map.map_key);
                            }
                        }
                        self.last_edge_goal = None;
                        self.edge_ui_interrupts.clear();
                        self.border_push_misses.clear();
                        self.edge_moved_since_ui = false;
                        self.ui_streak = 0;
                        self.stuck = 0;
                        self.stationary_turns = 0;
                        self.credited_waits = 0;
                        self.heal_interact_tries = 0;
                        self.same_pos_dialog_turns = 0;
                        self.prev_dlg_text.clear();
                        self.last_unbox_reset = None;
                        self.unbox_reset_streak = 0;
                        self.last_wall_interact_map = None;
                        self.same_map_iters = 0;
                    } else {
                        self.same_map_iters += 1;
                    }
                    let obs_xy = map.player;
                    if !in_battle && !has_dl && self.last_xy == Some(obs_xy) {
                        self.stationary_turns = self.stationary_turns.saturating_add(1);
                    } else {
                        self.stationary_turns = 0;
                        self.credited_waits = 0;
                    }
                    if ((hp_ratio >= 0.99 && self.last_hp_ratio < 0.95)
                        || (self.last_atk_pp > 0 && atk_pp > self.last_atk_pp + 2))
                        && map.is_ground_service_facility()
                    {
                        self.graph.confirmed_heal_hubs.insert(map.map_key.clone());
                        self.graph.non_heal_hubs.remove(&map.map_key);
                        self.graph
                            .sds
                            .observe_outcome(true, &map.map_key, &map.map_key);
                        self.recent_trainer_drain_ema = 0.0;
                        self.recent_foe_lv = 0;
                    }
                    self.last_hp_ratio = hp_ratio;
                    self.last_atk_pp = atk_pp;
                    if hp_ratio >= 0.95 && !low_stab_pp {
                        self.heal_interact_tries = 0;
                    }
                    if self.last_xy == Some(obs_xy) {
                        if Self::should_count_stuck(has_dl, self.last_action_was_move) {
                            self.stuck += 1;
                        }
                        if self.stuck >= 18 {
                            self.stuck = 0;
                            self.graph.active_goal = None;
                        } else if self.stuck >= 3
                            && self.last_action_was_move
                            && self.prev_move_dir == Some(self.last_dir)
                            && !has_dl
                            && !is_white_dialog_box
                            && !matches!(
                                vis.screen_family,
                                "start_menu" | "bag_menu" | "pc_menu" | "party_menu" | "shop_modal"
                            )
                        {
                            let (dx, dy) = match self.last_dir {
                                Button::Up => (0, -1),
                                Button::Down => (0, 1),
                                Button::Left => (-1, 0),
                                Button::Right => (1, 0),
                                _ => (0, 0),
                            };
                            let (nx, ny) = (map.player.0 + dx, map.player.1 + dy);
                            let has_uninteracted_obj = map
                                .real_objects()
                                .iter()
                                .find(|o| o.x == nx && o.y == ny)
                                .map(|o| DynamicWorldGraph::obj_key(&map.map_key, o))
                                .is_some_and(|k| !self.graph.interacted_keys.contains(&k));
                            if has_uninteracted_obj {
                                self.graph.mark_blocked_obj(&map.map_key, nx, ny);
                            } else if map.is_inside_wandering_npc_box(nx, ny) {
                                self.graph
                                    .mark_temp_dynamic_obstacle(&map.map_key, nx, ny, 6);
                            } else {
                                if self.use_visual_slam {
                                    self.slam.record_bump(&map.map_key, (nx, ny));
                                }
                                self.graph.mark_virtual_obstacle(&map.map_key, nx, ny);
                            }
                            self.graph.mark_blocked_move(
                                &map.map_key,
                                map.player.0,
                                map.player.1,
                                map.player.0 + dx,
                                map.player.1 + dy,
                            );
                            self.graph.active_goal = None;
                            front_blocked = 1;
                        }
                    } else {
                        self.stuck = 0;
                        self.last_unbox_reset = None;
                        self.unbox_reset_streak = 0;
                        self.edge_moved_since_ui = true;
                    }
                    self.last_xy = Some(obs_xy);
                    let can_run_wild = party_lv >= 7;
                    let hz = self.map_hazards.get(&map.map_key);
                    let exp_wild_per_fight = if let Some(h) = hz.filter(|h| h.wild_battles > 0) {
                        if can_run_wild {
                            (h.wild_hp_drain_ema * 0.15).clamp(0.02, 0.08)
                        } else {
                            h.wild_hp_drain_ema.clamp(0.05, 0.35)
                        }
                    } else if can_run_wild {
                        0.04
                    } else {
                        (0.16 * (5.0 / party_lv.max(5) as f32)).clamp(0.05, 0.22)
                    };
                    let has_grass_tiles = map.grid.iter().flatten().filter(|&&c| c == '~').count();
                    let exp_grass_drain = if has_grass_tiles > 0 {
                        ((has_grass_tiles as f32 / 25.0).clamp(0.4, 1.8) * exp_wild_per_fight)
                            .min(0.30)
                    } else {
                        0.0
                    };
                    let heal_hops = self.graph.hops_to_heal_hub(&map.map_key);
                    heal_hops_cur = heal_hops;
                    let inside_heal = map.is_ground_service_facility()
                        && !self.graph.non_heal_hubs.contains(&map.map_key);
                    let carry_hazard = !inside_heal && heal_hops >= 3;
                    let est_foe_lv = hz
                        .map(|h| h.trainer_max_lv.max(h.wild_max_lv + 2))
                        .or_else(|| {
                            (carry_hazard && self.recent_foe_lv > 0).then_some(self.recent_foe_lv)
                        })
                        .unwrap_or(5)
                        .max(5);
                    let lv_ratio = (est_foe_lv as f32 + 2.0) / (party_lv.max(1) as f32 + 2.0);
                    let exp_npc_drain = {
                        let base = hz
                            .filter(|h| h.trainer_battles > 0)
                            .map(|h| h.trainer_hp_drain_ema)
                            .or_else(|| {
                                (carry_hazard && self.recent_trainer_drain_ema > 0.0)
                                    .then_some(self.recent_trainer_drain_ema)
                            })
                            .unwrap_or((0.32 * lv_ratio * lv_ratio).clamp(0.10, 0.65));
                        if has_drain_move {
                            base * 0.78
                        } else {
                            base
                        }
                    };
                    let exp_total_drain = (exp_grass_drain + exp_npc_drain).clamp(0.12, 0.75);
                    exp_total_drain_cur = exp_total_drain;
                    heal_dist = (heal_hops * 14).min(99);
                    mart_dist = (self.graph.hops_to_mart_hub(&map.map_key) * 14).min(99);
                    if self.whiteout_target_map.as_deref() == Some(map.map_key.as_str()) {
                        self.whiteout_target_map = None;
                    }
                    let dynamic_thresh = (1.35 * exp_total_drain)
                        .clamp(0.38, if party_lv <= 5 { 0.78 } else { 0.65 });
                    let can_heal_somewhere =
                        heal_hops < 99 || self.graph.has_town_with_unvisited_warps();
                    let in_arena = self.graph.is_arena_map(&map);
                    let ready_unfinished_arena = !grind_mode
                        && self.graph.arena_retreat_maps.iter().any(|k| {
                            !self.graph.completed_map_keys.contains(k)
                                && !self.graph.arena_needs_grind(k, party_lv)
                        });
                    let pp_low_stab_relevant = low_stab_pp && (in_arena || ready_unfinished_arena);
                    let hp_deficit =
                        ((dynamic_thresh - hp_ratio) / dynamic_thresh.max(0.25)).clamp(0.0, 1.0);
                    let pp_deficit = if pp_low_stab_relevant || atk_pp <= 3 {
                        1.0
                    } else {
                        ((6.0 - atk_pp as f32) / 6.0).clamp(0.0, 0.35)
                    };
                    let arena_topup = if ready_unfinished_arena {
                        let prox =
                            (1.0 - (heal_dist as f32 - 14.0).max(0.0) / 14.0).clamp(0.0, 1.0);
                        ((0.89 - hp_ratio) / 0.25).clamp(0.0, 1.0) * prox
                    } else {
                        0.0
                    };
                    let policy_heal = if self.prev_model_wants_heal && hp_ratio < 0.85 {
                        ((0.85 - hp_ratio) / 0.25).clamp(0.25, 0.90)
                    } else {
                        0.0
                    };
                    let raw_heal_urgency = if party_size == 0 || !can_heal_somewhere {
                        0.0
                    } else {
                        (0.65 * hp_deficit + 0.35 * pp_deficit)
                            .max(hp_deficit.powf(0.65))
                            .max(arena_topup)
                            .max(policy_heal)
                            .clamp(0.0, 1.0)
                    };
                    if party_size == 0
                        || (hp_ratio >= 0.95 && atk_pp > 3 && !pp_low_stab_relevant)
                        || !can_heal_somewhere
                    {
                        // A heal trip is a detour: once healed, go back to the
                        // place that still had an unused way out. A whiteout
                        // already does this; a voluntary trip did not, and the
                        // agent restarted exploring from the first town.
                        let resume = self.heal_resume_map.take();
                        if self.heal_committed
                            && self.whiteout_target_map.is_none()
                            && !grind_mode
                        {
                            self.whiteout_target_map =
                                resume.filter(|m| m != &map.map_key);
                            let place = self.heal_resume_comp.take();
                            if place.is_some() {
                                self.graph.set_resume(place);
                            }
                        }
                        self.heal_committed = false;
                    } else if raw_heal_urgency >= 0.40 || atk_pp <= 3 || pp_low_stab_relevant {
                        if !self.heal_committed
                            && !in_arena
                            && !self.graph.service_maps.contains(&map.map_key)
                            && self.graph.has_untried_exit(&map)
                        {
                            self.heal_resume_map = Some(map.map_key.clone());
                            self.heal_resume_comp = Some((map.map_key.clone(), _comp_id));
                        }
                        self.heal_committed = true;
                    }
                    let inside_heal_urgency = if inside_heal && hp_ratio < 0.90 {
                        ((0.92 - hp_ratio) / 0.35).clamp(0.55, 1.0)
                    } else {
                        0.0
                    };
                    heal_urgency_cur = if self.heal_committed {
                        raw_heal_urgency.max(0.95)
                    } else {
                        raw_heal_urgency.max(inside_heal_urgency)
                    };
                    need_heal_flag = heal_urgency_cur >= 0.50;
                    map_opt = Some(map);
                }
            }
        }
        self.last_luma = vis.mean_luma;

        let eff_scr: &str = Self::effective_screen_family(
            in_battle,
            is_battle_moves_menu,
            vis.screen_family,
            has_dl,
            is_white_dialog_box,
            party_size,
        );
        let eff_has_dl = !in_battle
            && (has_dl
                || strong_visual_dialog
                || (party_size > 0
                    && (is_white_dialog_box || matches!(eff_scr, "dialog" | "modal_confirm"))));
        let foe_lv_eff = foe_lv_cur.max(party_lv);
        let obj_kind: &str = if party_size == 0 {
            "intro"
        } else if let Some(m) = map_opt.as_ref() {
            if m.is_ground_service_facility() {
                "center"
            } else if m.has_shop_counter() {
                "mart"
            } else if self.graph.is_arena_map(m) {
                "arena"
            } else if m.connections.is_empty() && (m.width * m.height) > 200 {
                "dungeon"
            } else if !m.warps.is_empty() && !m.connections.is_empty() {
                "town"
            } else {
                "route"
            }
        } else {
            "route"
        };
        let obs_kind: &str = if let Some(m) = map_opt.as_ref() {
            if !self.graph.temp_dynamic_obstacles.is_empty() {
                "npc_wand"
            } else if self.stuck >= 2
                && m.solid_obstacles()
                    .iter()
                    .any(|o| LiveMapData::is_hm_or_static_blocker(o))
            {
                "hm"
            } else if front_blocked == 1 {
                "npc_stat"
            } else {
                "none"
            }
        } else {
            "none"
        };
        let room_pend = map_opt
            .as_ref()
            .map(|m| MacroPlanner::room_pending_kind(&self.graph, m, &caps))
            .unwrap_or("none");
        let is_loop = MacroPlanner::is_map_looping(&self.graph) as u8;
        let arena_wo_raw = self
            .graph
            .arena_whiteouts
            .values()
            .map(|&(c, _)| c)
            .max()
            .unwrap_or(0);
        let arena_wo = arena_wo_raw.min(2);
        let hm_ready = map_opt.as_ref().is_some_and(|m| {
            m.solid_obstacles()
                .iter()
                .any(|o| caps.is_hm_obstacle_ready(o))
        }) as u8;
        let in_arena_now = map_opt.as_ref().is_some_and(|m| self.graph.is_arena_map(m));
        let ready_arena_now = !grind_mode
            && self.graph.arena_retreat_maps.iter().any(|k| {
                !self.graph.completed_map_keys.contains(k)
                    && !self.graph.arena_needs_grind(k, party_lv)
            });
        let pp_low_stab_obs = low_stab_pp && (in_arena_now || ready_arena_now);
        let obs_hp_ratio = if in_battle {
            active_hp_ratio
        } else if heal_hops_cur >= 3
            && ((revives > 0 && first_fainted_idx.is_some()) || potions > 0)
        {
            if first_fainted_idx.is_some() && revives > 0 {
                0.15
            } else {
                hp_ratio.min(lowest_alive_ratio)
            }
        } else {
            hp_ratio
        };
        let obs_hp_pct = (obs_hp_ratio * 100.0).round() as u32;
        let obs_hp_margin = (obs_hp_ratio / exp_total_drain_cur.max(0.12)).clamp(0.0, 9.9);
        let obs_potions = if !in_battle && first_fainted_idx.is_some() && revives > 0 {
            potions + revives
        } else {
            potions
        };
        let obs_prompt = Self::v5_obs_prompt(
            eff_scr,
            in_battle,
            eff_has_dl,
            is_trainer,
            !must_fight,
            party_size,
            obs_hp_pct,
            obs_hp_margin,
            atk_pp,
            pp_low_stab_obs,
            obs_potions,
            money,
            heal_dist,
            mart_dist,
            party_lv,
            foe_lv_eff,
            self.whiteout_target_map.is_some() as u8,
            lvup_active as u8,
            if map_opt.is_some() { "yes" } else { "no" },
            obs_kind,
            hm_ready,
            obj_kind,
            near_interactable,
            badges,
            room_pend,
            is_loop,
            arena_wo,
        );

        let t1 = Instant::now();
        let battle_dec = self.models.decide_action(
            &obs_prompt,
            Polarity::Battle,
            &vis.pooled_768,
            &vis.arena_768,
        )?;
        let move_dec = self.models.decide_action(
            &obs_prompt,
            Polarity::Move,
            &vis.pooled_768,
            &vis.arena_768,
        )?;
        self.gpu_infer_ms_total += t1.elapsed().as_secs_f64() * 1000.0;
        self.prev_model_wants_heal = !in_battle
            && eff_scr == "field_overworld"
            && move_dec.proto_name == "field_portal_warp";
        self.prev_model_wants_shop = !in_battle
            && eff_scr == "field_overworld"
            && (move_dec.proto_name == "shop_safe_buy_single"
                || battle_dec.proto_name == "shop_safe_buy_single");

        let cap_changed_revisit = cap_changed && !self.macro_planner.revisit_candidates.is_empty();
        let sds_tie_signal = self.graph.sds.last_routing.is_some_and(|r| {
            r.reason == premium_discount_sds::route::RouteReason::ContradictionOrTie
        });
        // A battle is no stall. Asking in the middle of one held it up for seconds each
        // time and left a travel target armed for when it ended.
        let cog_ev = self.cognitive.should_trigger(
            self.steps,
            if in_battle { 0 } else { self.same_map_iters },
            cap_changed_revisit || key_state_changed,
            arena_wo_raw,
            !in_battle && vis.screen_family == "modal_confirm" && !dlg_txt.trim().is_empty(),
            sds_tie_signal && !in_battle,
            edge_blocked_now,
            if in_battle { 0 } else { self.steps_since_progress },
        );
        let mut cached_ranked: Option<Vec<String>> = None;
        if !in_battle && eff_scr == "field_overworld" {
            // SDS owns routine orientation and map choice. JEV is reserved
            // for actual semantic/recovery events instead of periodic
            // cap_change calls that used to mint macro targets.
            let cands = self.graph.rank_cognitive_candidates(
                &self.graph.current_map,
                is_loop == 1,
                party_lv,
                8,
            );
            cached_ranked = Some(cands);
        }
        if let Some(ev) = cog_ev {
            let discovered = self.graph.discovered_map_keys();
            let ranked_cands = cached_ranked.unwrap_or_else(|| {
                self.graph.rank_cognitive_candidates(
                    &self.graph.current_map,
                    is_loop == 1,
                    party_lv,
                    8,
                )
            });
            let allow_sweep = room_pend != "none"
                && !(caps.party_size == 0 && caps.clock_set)
                && self.graph.room_sweep_allowed(&self.graph.current_map);
            let opts = CognitiveManager::build_options(
                ev,
                &self.graph.current_map,
                &ranked_cands,
                allow_sweep,
                arena_wo,
                potions,
                money,
                need_heal_flag,
            );
            let facts = if ev == "yes_no" {
                json!({
                    "ev": "yes_no",
                    "map": self.graph.current_map,
                    "dlg": dlg_txt.chars().take(110).collect::<String>(),
                })
            } else {
                let (ki_str, hist_str, blk_str) = self.journal.compact_fields();
                let mut m = serde_json::Map::new();
                m.insert("ev".into(), json!(ev));
                m.insert("rag".into(), json!(0));
                m.insert("map".into(), json!(self.graph.current_map));
                m.insert("bdg".into(), json!(badges));
                m.insert("ps".into(), json!(party_size));
                m.insert("lv".into(), json!(party_lv));
                m.insert("hp".into(), json!(hp_pct));
                m.insert("pot".into(), json!(potions));
                m.insert("mon".into(), json!(money));
                m.insert("hms".into(), json!(caps.usable_hm_mask()));
                m.insert("pend".into(), json!(room_pend));
                m.insert("awo".into(), json!(arena_wo));
                if !self.graph.prev_map.is_empty() {
                    m.insert("prev".into(), json!(self.graph.prev_map));
                }
                if !ki_str.is_empty() {
                    m.insert("ki".into(), json!(ki_str));
                }
                if !hist_str.is_empty() {
                    m.insert("hist".into(), json!(hist_str));
                }
                if !blk_str.is_empty() {
                    m.insert("blk".into(), json!(blk_str));
                }
                let dlg_clip: String = dlg_txt.trim().chars().take(110).collect();
                if !dlg_clip.is_empty() {
                    m.insert("dlg".into(), json!(dlg_clip));
                }
                Value::Object(m)
            };
            let plane = self.cognitive.query(
                self.steps,
                "Select next macro subgoal",
                &facts,
                &opts,
                &discovered,
                self.models.native_jev.as_ref(),
                self.models.jev_student.as_ref(),
            );
            if let Some(ref mut sg) = self.cognitive.active {
                sg.allow_macro_target = matches!(ev, "stall" | "blocked" | "arena_whiteout");
                eprintln!(
                    "[COG_PLAN step={} ev={} plane={:?} opts={:?} opt={} conf={:.3} macro_allowed={}]",
                    self.steps, ev, plane, opts, sg.selected_option, sg.confidence, sg.allow_macro_target
                );
            }
        }

        if let Some(ref map) = map_opt {
            let protect_sweep = room_pend != "none" || self.room_exit_blocked;
            let cur_d_macro = self
                .cognitive
                .active
                .as_ref()
                .and_then(|sg| sg.target_map.as_deref())
                .map_or(99, |tm| {
                    self.graph.bfs_hops_to_pred(&map.map_key, |k| k == tm)
                });
            if std::env::var_os("PP_NAV_DEBUG").is_some() {
                if let Some(sg) = self.cognitive.active.as_ref() {
                    if sg.goal_type == "GOTO_MAP"
                        && (cur_d_macro >= 99 || cur_d_macro != sg.last_d_macro)
                    {
                        let edges = self
                            .graph
                            .edges
                            .get(&map.map_key)
                            .map(|es| {
                                es.iter()
                                    .map(|e| {
                                        (
                                            e.dest_key.clone(),
                                            self.graph.blocked_edges.contains(&e.edge_id),
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        eprintln!(
                            "[MACRO_DEBUG step={} map={} target={:?} d_macro={} last_d={} age={} budget={} edges={:?}]",
                            self.steps,
                            map.map_key,
                            sg.target_map,
                            cur_d_macro,
                            sg.last_d_macro,
                            self.steps.saturating_sub(sg.last_progress_step),
                            sg.hop_budget_steps,
                            edges
                        );
                    }
                }
            }
            let (mut row_boost, cog_macro_target) = self.cognitive.sds_row_bias(
                self.steps,
                &map.map_key,
                heal_urgency_cur,
                protect_sweep,
                &self.graph.arena_maps,
                ready_arena_now && !grind_mode,
                cur_d_macro,
            );
            match move_dec.proto_name.as_str() {
                "field_portal_warp" if party_size > 0 && hp_ratio < 0.95 => row_boost[0] += 0.20,
                "field_interact_npc_item" => row_boost[3] += 0.12,
                "field_detour_obstacle" => row_boost[2] += 0.10,
                "field_path_progress" => {
                    if ready_arena_now && !grind_mode {
                        row_boost[2] += 0.12;
                    } else {
                        row_boost[4] += 0.08;
                    }
                }
                _ => {}
            }
            let lost_match = !self.graph.arena_whiteouts.is_empty();
            let target_pots =
                Self::potion_target(if grind_mode { 3 } else { 2 }, money, lost_match) as f32;
            let restock_due = lost_match
                && self.steps < self.graph.resupply_until
                && Self::restock_amount(potions, money) >= Self::RESTOCK_MIN;
            let pot_need = if restock_due {
                1.0
            } else {
                ((target_pots - potions as f32) / target_pots).clamp(0.0, 1.0)
            };
            let money_f = ((money as f32 - 400.0) / 400.0).clamp(0.0, 1.0);
            let mart_prox = if mart_dist <= 18 {
                (1.0 - (mart_dist as f32 - 14.0).max(0.0) / 10.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let shop_ready = (party_size > 0
                && party_lv >= 6
                && self.steps >= self.shop_cooldown_until
                && self.shop_buys_this_visit < 2) as u8 as f32;
            // Short on supplies after a lost match is a need of its own; it must
            // not depend on what the policy head happens to say on this frame.
            let resupply = restock_due || (lost_match && pot_need >= 0.5);
            let policy_shop_sig = if resupply || move_dec.proto_name == "shop_safe_buy_single" {
                1.0
            } else {
                0.0
            };
            let shop_urgency = (shop_ready
                * pot_need
                * money_f
                * mart_prox
                * hp_ratio.clamp(0.0, 1.0)
                * (1.0 - heal_urgency_cur)
                * policy_shop_sig)
                .clamp(0.0, 1.0);
            let macro_only_target = cog_macro_target
                .as_deref()
                .filter(|t| Some(*t) != self.whiteout_target_map.as_deref());
            if let Some((on, at)) = self.beaten_trainer_at.take() {
                if on == map.map_key && at == map.player {
                    let beaten = Self::adjacent_line_trainers(map);
                    if beaten.is_empty() {
                        // An older list of people: a trainer who walked up is not in it yet.
                        self.beaten_trainer_at = Some((on, at));
                    }
                    for key in beaten {
                        self.graph.mark_interacted(key, map.connections.is_empty());
                    }
                    self.dialog_grace_iters = self.dialog_grace_iters.min(2);
                }
            }
            goal_opt = self.macro_planner.plan_sds(
                &mut self.graph,
                map,
                &caps,
                !allow_grass,
                hp_ratio,
                heal_urgency_cur,
                shop_urgency,
                row_boost,
                self.whiteout_target_map.as_deref(),
                macro_only_target,
                self.room_exit_blocked,
            );
            if let Some(ExploreGoal::TraverseEdge { edge_id, .. }) = &goal_opt {
                let cid = crate::sds_nav::compute_component_id(map);
                self.graph.note_portal_attempt(&map.map_key, cid, edge_id);
            }
            if let Some(ExploreGoal::Interact { target, .. }) = &goal_opt {
                if *target == map.player {
                    near_interactable = 1;
                }
            }
        }
        if std::env::var_os("PP_NAV_DEBUG").is_some() && !in_battle {
            if let Some(ref m) = map_opt {
                eprintln!(
                    "[NAV_DEBUG {stage} step={} scr={eff_scr} vscr={} map={} pos={:?} heal={} grind={} topo={} goal={:?} m_proto={}]",
                    self.steps, vis.screen_family, m.map_key, m.player, need_heal_flag as u8, grind_mode as u8,
                    self.graph.sds.last_topology.map(|t| t.as_str()).unwrap_or("-"), goal_opt, move_dec.proto_name
                );
            }
        }
        if !in_battle && self.same_map_iters >= 120 && self.same_map_iters % 60 == 0 {
            eprintln!(
                "[STALL_DIAG {stage} step={} iters={} map={} pos={:?} hp={hp_pct}% pot={potions} mon={money} heal={} wo={:?} m_proto={} b_proto={} stuck={} goal={:?}]",
                self.steps,
                self.same_map_iters,
                map_opt.as_ref().map(|m| m.map_key.as_str()).unwrap_or(""),
                map_opt.as_ref().map(|m| m.player),
                self.heal_committed as u8,
                self.whiteout_target_map,
                move_dec.proto_name,
                battle_dec.proto_name,
                self.stuck,
                goal_opt,
            );
        }

        // Select active Polarity from live game/UI state
        let active_polarity = if eff_scr == "dialog"
            || eff_scr == "modal_confirm"
            || eff_scr == "battle_moves"
            || eff_has_dl
            || near_interactable == 1
            || (in_battle
                && (must_fight || self.run_tries >= max_run_tries || is_battle_moves_menu))
        {
            Polarity::Battle
        } else {
            Polarity::Move
        };
        let chosen = if active_polarity == Polarity::Battle {
            &battle_dec
        } else {
            &move_dec
        };
        if pred_coarse == truth_family && (!in_battle || eff_scr.starts_with("battle")) {
            self.record_cp(
                stage,
                eff_scr,
                &obs_prompt,
                if active_polarity == Polarity::Battle {
                    "BATTLE"
                } else {
                    "MOVE"
                },
                &chosen.proto_name,
            );
        }

        self.gen += 1;
        let ctx = TapCtx {
            now_ms: (self.steps * 20) as i64,
            surface_sig: vis.surface_sig,
            generation: self.gen,
            fast_exit_enabled: true,
        };
        let b_plan = self.make_plan(
            Polarity::Battle,
            &battle_dec,
            vis.surface_sig,
            vec![Button::A],
        );
        let m_plan = self.make_plan(Polarity::Move, &move_dec, vis.surface_sig, vec![Button::Up]);
        self.fsm.set_candidates(Polarity::Battle, vec![b_plan]);
        self.fsm.set_candidates(Polarity::Move, vec![m_plan]);
        let plan = match self.fsm.tap(active_polarity, ctx) {
            TapOutcome::Execute(p) => p,
            TapOutcome::Armed(_) => match self.fsm.tap(active_polarity, ctx) {
                TapOutcome::Execute(p) => p,
                _ => {
                    self.trap_blocks += 1;
                    return Ok(());
                }
            },
            TapOutcome::Held(_) => {
                self.trap_blocks += 1;
                return Ok(());
            }
        };

        let in_heal_center = !in_battle
            && map_opt.as_ref().is_some_and(|m| {
                m.is_ground_service_facility() && !self.graph.non_heal_hubs.contains(&m.map_key)
            });
        let can_bag_heal_now = !in_battle
            && !ram_in_battle
            // A scene holds the controls, and then the bag does not open. An open menu
            // holds them as well, but there the errand is already on its way.
            && (vis.screen_family != "field_overworld" || Self::controls_locked(&st) != Some(true))
            && !eff_has_dl
            && !is_white_dialog_box
            && self.steps >= self.overworld_potion_cooldown_until
            && !in_heal_center
            && ((revives > 0 && first_fainted_idx.is_some())
                || (potions > 0 && lowest_alive_ratio < 0.68));
        if !in_battle && visual_yes_no && party_size > 0 {
            // Visual-only Yes/No prompts have no RAM text. Prefer the safe
            // default (No) for optional prompts, while healing and JEV-approved
            // prompts explicitly select Yes.
            let jev_yes = self.cognitive.active.as_ref().and_then(|s| s.yes_no) == Some(true);
            let jev_no = self.cognitive.active.as_ref().and_then(|s| s.yes_no) == Some(false);
            let heal_context = map_opt
                .as_ref()
                .or_else(|| {
                    self.cached_map
                        .as_ref()
                        .filter(|m| m.map_key == cur_loc_key)
                })
                .is_some_and(|m| {
                    m.is_ground_service_facility() && !self.graph.non_heal_hubs.contains(&m.map_key)
                });
            let needs_heal_now = heal_context
                && (hp_ratio < 0.995
                    || lowest_alive_ratio < 0.995
                    || first_fainted_idx.is_some()
                    || atk_pp <= 3);
            let choose_yes = (heal_context && needs_heal_now)
                || (jev_yes && !jev_no)
                || Self::door_prompt_needs_yes(self.steps, self.door_prompt_until)
                || Self::yes_no_repeat_needs_yes(self.stationary_turns);
            if jev_yes || jev_no {
                self.cognitive.active = None;
            }
            if choose_yes {
                self.send_and_wait(
                    &[Button::Up, Button::A],
                    Some(4),
                    Some(6),
                    "model_visual_yes_no_yes",
                )?;
            } else {
                self.send_and_wait(
                    &[Button::Down, Button::A],
                    Some(4),
                    Some(6),
                    "model_visual_yes_no_no",
                )?;
            }
            return Ok(());
        }
        if !in_battle {
            if let Some(seq) = Self::bright_editor_action(&vis) {
                self.send_and_wait(&seq, Some(6), Some(10), "model_bright_editor_escape")?;
                return Ok(());
            }
        }
        if !in_battle
            && party_size > 0
            && !eff_has_dl
            && eff_scr == "field_overworld"
            && self.stuck < 3
            && goal_opt.is_none()
            && !(plan.label == "bag_use_potion" && can_bag_heal_now)
        {
            let policy_btn: Option<(Button, f32, char, i32, i32)> = if let (Some(pol), Some(m)) =
                (self.models.indoor_policy.as_ref(), map_opt.as_ref())
            {
                if Self::is_indoor_policy_room(m) {
                    self.indoor_policy_recent.retain(|e| e.0 == m.map_key);
                    let pos = (
                        st["player"]["position"]["x"]
                            .as_i64()
                            .unwrap_or(m.player.0 as i64) as i32,
                        st["player"]["position"]["y"]
                            .as_i64()
                            .unwrap_or(m.player.1 as i64) as i32,
                    );
                    let (prev_ch, vc, h3) = self.sync_indoor_memory(&m.map_key, pos);
                    if let Some(tv) = self.last_tile_grid.as_ref() {
                        let prompt = build_indoor_policy_prompt_from_vision(
                            tv, &m.map_key, pos, prev_ch, vc, &h3,
                        );
                        match pol.predict(&prompt) {
                            Ok((a, conf, _))
                                if a < pp_model::candle_gpu::INDOOR_ABSTAIN && conf >= 0.80 =>
                            {
                                let (btn, dx, dy, act_ch) = match a {
                                    0 => (Some(Button::Up), 0, -1, 'u'),
                                    1 => (Some(Button::Down), 0, 1, 'd'),
                                    2 => (Some(Button::Left), -1, 0, 'l'),
                                    3 => (Some(Button::Right), 1, 0, 'r'),
                                    _ => (Some(Button::A), 0, 0, 'a'),
                                };
                                let repeats = btn
                                    .map(|b| {
                                        self.indoor_policy_recent
                                            .iter()
                                            .filter(|e| e.1 == pos && e.2 == b)
                                            .count()
                                    })
                                    .unwrap_or(0);
                                let tile_passable = a >= 4
                                    || m.cell(m.player.0 + dx, m.player.1 + dy).is_some_and(|c| {
                                        LiveMapData::is_walkable_tile(c)
                                            || c == 'N'
                                            || (c == '↓' && dy == 1)
                                            || (c == '↑' && dy == -1)
                                            || (c == '←' && dx == -1)
                                            || (c == '→' && dx == 1)
                                    });
                                let max_rep = if a >= 4 || m.has_puzzle_tiles { 3 } else { 2 };
                                let passable = tile_passable
                                    || (m.has_puzzle_tiles && conf >= 0.90 && repeats == 0);
                                // The learned indoor policy proposes local movement only.
                                // Map exits (and out-of-bounds steps) stay under SDS control so
                                // a confident policy cannot walk out of an unfinished gym/room.
                                let target_xy = (m.player.0 + dx, m.player.1 + dy);
                                let external_exit = m.warps.iter().any(|w| {
                                    (w.x, w.y) == target_xy
                                        && LiveMapData::canonical_key(&w.dest_map) != m.map_key
                                });
                                let safe_policy_tile = btn == Some(Button::A)
                                    || (m.cell(target_xy.0, target_xy.1).is_some()
                                        && !external_exit);
                                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                                    eprintln!(
                                            "[INDOOR_DEBUG step={} map={} pos={:?} scr={} a={} conf={:.3} pass={} rep={} safe={}]",
                                            self.steps, m.map_key, pos, eff_scr, a, conf, passable, repeats, safe_policy_tile
                                        );
                                }
                                btn.filter(|_| passable && safe_policy_tile && repeats < max_rep)
                                    .map(|b| (b, conf, act_ch, dx, dy))
                            }
                            Ok((a, conf, _)) => {
                                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                                    eprintln!(
                                            "[INDOOR_DEBUG step={} map={} pos={:?} scr={} a={} conf={:.3} pass=false rep=0]",
                                            self.steps, m.map_key, pos, eff_scr, a, conf
                                        );
                                }
                                None
                            }
                            _ => None,
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            if let Some((btn, _conf, _act_ch, dx, dy)) = policy_btn {
                self.last_dir = btn;
                self.last_action_was_move = btn != Button::A;
                if btn != Button::A {
                    self.prev_move_dir = Some(btn);
                }
                let mut stepping_onto_special = false;
                if let Some(m) = map_opt.as_ref() {
                    let pos = (
                        st["player"]["position"]["x"]
                            .as_i64()
                            .unwrap_or(m.player.0 as i64) as i32,
                        st["player"]["position"]["y"]
                            .as_i64()
                            .unwrap_or(m.player.1 as i64) as i32,
                    );
                    stepping_onto_special = btn != Button::A
                        && (m.cell(pos.0 + dx, pos.1 + dy) == Some('*')
                            || self.last_tile_grid.as_ref().and_then(|g| g.char_at(dx, dy))
                                == Some('*'));
                    if btn == Button::A {
                        self.record_indoor_action(&m.map_key, pos, 'a');
                    }
                    self.indoor_policy_recent
                        .push((m.map_key.clone(), pos, btn));
                    if self.indoor_policy_recent.len() > 10 {
                        self.indoor_policy_recent.remove(0);
                    }
                }
                let (hf, rf) = if btn == Button::A {
                    (6, 12)
                } else if stepping_onto_special {
                    // Gym floor switches / thin-ice steps settle cleanly without spurious bumps.
                    (12, 42)
                } else {
                    (12, 10)
                };
                self.send_and_wait(&[btn], Some(hf), Some(rf), "model_indoor_policy")?;
                return Ok(());
            }
        }
        if !in_battle
            && vis.screen_family == "shop_modal"
            && (vis.bottom_white_frac >= 0.35 || has_dl)
            && self.stuck < 4
        {
            if let Some(act) = self.menu_sds.select_action(&menu_scope, 6) {
                self.exec_menu_action(act, "sds_shop_menu")?;
                return Ok(());
            }
        }
        if !in_battle
            && party_size > 0
            && !has_dl
            && !lvup_active
            && matches!(
                vis.screen_family,
                "start_menu" | "bag_menu" | "pc_menu" | "party_menu"
            )
            && !(plan.label == "bag_use_potion" && can_bag_heal_now)
        {
            let mut act = self.menu_sds.select_action(&menu_scope, 8);
            if act.is_none() && Self::controls_locked(&st) == Some(true) {
                // The empty turns leave room for a step, in case the menu is a misread
                // field. With the controls held there is no step: start over now.
                act = (0..4).find_map(|_| self.menu_sds.select_action(&menu_scope, 8));
            }
            if let Some(act) = act {
                if vis.screen_family == "start_menu" {
                    self.bag_cursor_remembered = false;
                }
                self.exec_menu_action(act, "sds_menu")?;
                return Ok(());
            }
        }
        if !in_battle
            && party_size > 0
            && !eff_has_dl
            && !is_white_dialog_box
            && !ram_in_battle
            && Self::controls_locked(&st) != Some(true)
            && !in_heal_center
            && vis.screen_family == "field_overworld"
            && self.steps >= self.overworld_potion_cooldown_until
        {
            if let Some((slot, target)) = Self::status_cure_targets(&st, &self.models.dex) {
                let _ = self.execute_overworld_bag_heal(slot, target)?;
                return Ok(());
            }
        }
        if in_battle && ram_in_battle && vis.screen_family == "bag_menu" {
            // Items are used from start to end inside one routine, so a bag seen here was
            // opened by a stray press. Direction keys in it would turn the pocket.
            self.send_and_wait(
                &[Button::B, Button::B],
                Some(4),
                Some(24),
                "model_battle_bag_close",
            )?;
            return Ok(());
        }
        if in_arena_fight && (is_battle_action_menu || is_battle_moves_menu) {
            let order = self.match_order(&st, revives, first_revive_slot);
            if order != MatchOrder::Attack {
                if is_battle_action_menu {
                    self.carry_out(&st, order, revives)?;
                    return Ok(());
                }
                // The moves menu came up first, by a press meant for the text before it.
                // Items and switches are one step back.
                if self.menu_backouts < 2 {
                    self.menu_backouts += 1;
                    self.send_and_wait(
                        &[Button::B],
                        Some(4),
                        Some(20),
                        "model_battle_moves_back",
                    )?;
                    return Ok(());
                }
            }
        }
        if is_forced_party_switch
            && active_fainted
            && vis.screen_family == "party_menu"
            && !self.switch_answered
            && ordering_partner(&st).is_none()
        {
            // The screen lists everyone, so send in who fits this opponent best instead
            // of trying the rows from the top.
            self.switch_answered = true;
            if let Some(wanted) = self.best_substitute(&st) {
                // The press that ended the text may have opened the small menu of a row, and
                // the rows were then counted inside it: one switch in six sent somebody else.
                // B closes it, and does nothing on this list itself; Left goes to the top.
                self.send_and_wait(
                    &[Button::B, Button::Left],
                    Some(4),
                    Some(14),
                    "model_battle_switch_reset",
                )?;
                if self.choose_on_party_screen(&wanted)? {
                    self.move_memory.forget_sent();
                    eprintln!(
                        "[BATTLE_SEND step={} in={} foe={:04x}]",
                        self.steps,
                        battler_name(&wanted),
                        self.last_foe_mark.unwrap_or(0) & 0xffff,
                    );
                    return Ok(());
                }
            }
        }
        if is_forced_party_switch {
            if self.switch_phase == 0 {
                self.switch_phase = 1;
                // The first B closes the page of a member, and the small menu comes back up
                // behind it, which the next one closes. The list itself ignores the rest.
                self.send_and_wait(
                    &[Button::B; 4],
                    Some(4),
                    Some(40),
                    "model_battle_switch_back",
                )?;
            } else {
                self.switch_phase = 0;
                self.send_and_wait(
                    &[Button::Down],
                    Some(4),
                    Some(10),
                    "model_battle_switch_next",
                )?;
                self.send_and_wait(&[Button::A], Some(4), Some(18), "model_battle_switch_menu")?;
                self.send_and_wait(
                    &[Button::A],
                    Some(4),
                    Some(28),
                    "model_battle_switch_confirm",
                )?;
            }
            return Ok(());
        }
        // Dispatch strictly from `plan.label` (chosen by Distilled Raon + VisionBridge + MetricHead + Language NMS + DualButtonFsm)
        match plan.label.as_str() {
            "battle_run_escape" if in_battle => {
                let want_run = !must_fight
                    && self.run_tries < max_run_tries
                    && self
                        .battle_sds
                        .select_intent(in_arena_map, want_xp, active_hp_ratio)
                        == BattleIntent::Run;
                if want_run && is_battle_action_menu {
                    self.run_tries += 1;
                    self.battle_sds.on_run_attempted();
                    self.send_and_wait(
                        &[Button::Down, Button::Right, Button::A],
                        Some(4),
                        Some(10),
                        "model_battle_run",
                    )?;
                } else if is_battle_moves_menu {
                    if want_run {
                        self.run_tries += 1;
                        self.battle_sds.on_run_attempted();
                        self.send_and_wait(
                            &[Button::B, Button::Down, Button::Right, Button::A],
                            Some(4),
                            Some(10),
                            "model_battle_run",
                        )?;
                    } else {
                        self.execute_battle_moves_turn(&st, active_pp_sum, in_arena_fight, None)?;
                    }
                } else if is_battle_action_menu {
                    self.send_and_wait(
                        &[Button::Up, Button::Left, Button::A],
                        Some(4),
                        Some(8),
                        "model_battle_fight",
                    )?;
                } else {
                    self.advance_battle_text(&st)?;
                }
                return Ok(());
            }
            "battle_bag_heal"
                if in_battle
                    && !in_arena_fight
                    && is_battle_action_menu
                    && potions > 0
                    && Self::battle_heal_allowed(
                        active_hp_ratio,
                        self.battle_potion_tries,
                        self.healed_since_move[0],
                    ) =>
            {
                self.battle_potion_tries += 1;
                if let Some(slot) = first_potion_slot {
                    if self.execute_battle_bag_item(slot, None)? {
                        self.healed_since_move[0] = true;
                        // The cap stops a menu that never yields an item. Items
                        // that work are paced by `healed_since_move` instead.
                        self.battle_potion_tries = 0;
                    }
                    return Ok(());
                }
            }
            "bag_use_potion" if can_bag_heal_now => {
                let (slot_opt, target_opt) = if revives > 0 && first_fainted_idx.is_some() {
                    (first_revive_slot, first_fainted_idx)
                } else {
                    (first_potion_slot, lowest_alive_idx)
                };
                if let (Some(slot), Some(target_idx)) = (slot_opt, target_opt) {
                    let _ = self.execute_overworld_bag_heal(slot, target_idx)?;
                    return Ok(());
                }
            }
            "battle_fight"
            | "battle_move_super_eff"
            | "battle_move_priority"
            | "battle_move_status"
            | "battle_party_switch"
            | "battle_bag_heal"
            | "battle_2v2_foe_focus"
                if in_battle =>
            {
                if is_battle_moves_menu {
                    self.execute_battle_moves_turn(
                        &st,
                        active_pp_sum,
                        in_arena_fight,
                        Some(plan.label.as_str()),
                    )?;
                } else if is_battle_action_menu {
                    let want_run = !must_fight
                        && party_lv >= 6
                        && self.run_tries < max_run_tries
                        && self
                            .battle_sds
                            .select_intent(in_arena_map, want_xp, active_hp_ratio)
                            == BattleIntent::Run;
                    if want_run {
                        self.run_tries += 1;
                        self.battle_sds.on_run_attempted();
                        self.send_and_wait(
                            &[Button::Down, Button::Right, Button::A],
                            Some(4),
                            Some(10),
                            "model_battle_run",
                        )?;
                    } else {
                        let idx = best_move_slot(
                            &st,
                            &self.models.dex,
                            self.battle_move_turns,
                            in_arena_fight,
                            None,
                        );
                        let seq = [Button::Up, Button::Left, Button::A];
                        let rk = ReflexKey {
                            screen: ScreenKind::BattleMoves,
                            prototype_key_hash: idx as u64,
                            layout_variant: 0,
                            polarity: Polarity::Battle,
                            semantic_target: plan.label.clone(),
                        };
                        self.reflex.observe(&rk, &seq, true, true);
                        self.send_and_wait(&seq, Some(4), Some(8), "model_battle_fight")?;
                    }
                } else {
                    self.advance_battle_text(&st)?;
                }
                return Ok(());
            }
            "modal_confirm_yes"
                if !in_battle
                    && (party_size == 0
                        || has_dl
                        || is_white_dialog_box
                        || (vis.screen_family == "modal_confirm"
                            && self.modal_streak >= 3
                            && self.stuck >= 3))
                    && !(party_size > 0
                        && !lvup_active
                        && !(in_heal_center && need_heal_flag)
                        && self.ui_streak >= 45)
                    && (self.modal_streak == 0
                        || (in_heal_center && need_heal_flag)
                        || self.modal_streak % 18 != 0) =>
            {
                if party_size > 0
                    && self.cognitive.active.as_ref().and_then(|s| s.yes_no) == Some(false)
                {
                    self.cognitive.active = None;
                    self.send_and_wait(&[Button::B], Some(5), Some(5), "model_jev_modal_no")?;
                    return Ok(());
                }
                if self.cognitive.active.as_ref().and_then(|s| s.yes_no) == Some(true) {
                    self.cognitive.active = None;
                }
                if !has_dl
                    && !is_white_dialog_box
                    && (party_size == 0
                        || (vis.screen_family == "modal_confirm"
                            && self.modal_streak >= 3
                            && self.stuck >= 3))
                {
                    self.send_and_wait(
                        &[Button::Start, Button::A, Button::A],
                        Some(6),
                        Some(14),
                        "model_modal_start_a",
                    )?;
                    return Ok(());
                }
                let max_up_a = if in_heal_center && need_heal_flag {
                    12
                } else {
                    4
                };
                let max_a = if in_heal_center && need_heal_flag {
                    35
                } else {
                    9
                };
                if self.modal_streak <= max_up_a {
                    self.send_and_wait(
                        &[Button::Up, Button::A],
                        Some(6),
                        Some(8),
                        "model_modal_confirm",
                    )?;
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    self.total_gba_frames += 14;
                } else if self.modal_streak <= max_a {
                    self.send_and_wait(&[Button::A], Some(4), Some(4), "model_modal_advance")?;
                } else if lvup_active {
                    self.send_and_wait(&[Button::A], Some(4), Some(4), "model_evo_a")?;
                } else {
                    self.send_and_wait(&[Button::B], Some(5), Some(5), "model_modal_cancel_b")?;
                    self.graph.active_goal = None;
                }
                return Ok(());
            }
            "modal_cancel_no" | "shop_abort_spinbox_exit" | "pc_withdraw_essential"
                if !in_battle
                    && !lvup_active
                    && party_size > 0
                    && !Self::talk_outranks_menu_label(
                        near_interactable,
                        vis.screen_family,
                        has_dl || is_white_dialog_box || strong_visual_dialog,
                    ) =>
            {
                if !has_dl
                    && !is_white_dialog_box
                    && !matches!(
                        vis.screen_family,
                        "start_menu" | "bag_menu" | "pc_menu" | "party_menu"
                    )
                {
                    if let Some(act) = self.menu_sds.select_action(&menu_scope, 8) {
                        self.exec_menu_action(act, "sds_modal_menu")?;
                        return Ok(());
                    }
                } else if self.stuck < 6 {
                    self.send_and_wait(&[Button::B], Some(4), Some(4), "model_cancel_b")?;
                    return Ok(());
                }
            }
                "dialog_advance_a" | "dialog_wait_spinner"
                    if !is_battle_action_menu
                        && !is_battle_moves_menu
                        && (vis.screen_family == "dialog"
                            || Self::dialog_advance_allowed(
                                party_size,
                                has_dl,
                                in_battle,
                                map_opt.is_some(),
                                strong_visual_dialog,
                            )) =>
            {
                if in_battle {
                    self.advance_battle_text(&st)?;
                } else {
                    // Strong visual dialog is enough to advance pages, but it must
                    // not suppress the no-RAM-text escape forever: gym
                    // barriers and bright floors can mimic a dialog box.
                    let dialog_sidestep = if !has_dl {
                        map_opt
                            .as_ref()
                            .and_then(|m| self.pick_sidestep_button(m, true))
                    } else {
                        None
                    };
                    self.advance_or_escape_dialog(
                        party_size,
                        map_opt.is_some(),
                        in_heal_center,
                        need_heal_flag,
                        lvup_active,
                        has_dl || vis.screen_family == "dialog",
                        is_white_dialog_box,
                        dialog_sidestep,
                        self.idle_turns(party_size),
                    )?;
                }
                return Ok(());
            }
            _ => {}
        }
        if !in_battle && (has_dl || strong_visual_dialog) {
            // Visual-only dialog evidence is soft: after a grace period the
            // pilot may step off the tile to escape false dialog boxes.
            let dialog_sidestep = if !has_dl {
                map_opt
                    .as_ref()
                    .and_then(|m| self.pick_sidestep_button(m, true))
            } else {
                None
            };
            self.advance_or_escape_dialog(
                party_size,
                map_opt.is_some(),
                in_heal_center,
                need_heal_flag,
                lvup_active,
                has_dl,
                is_white_dialog_box,
                dialog_sidestep,
                self.idle_turns(party_size),
            )?;
            return Ok(());
        }
        if let (Some((m, (x, y))), Some((px, py))) = (&self.door_press_at, self.last_xy) {
            // The door's own box is done once it has put the player somewhere else.
            if *m == self.graph.current_map && (px - x).abs() + (py - y).abs() >= 3 {
                self.dialog_grace_iters = self.dialog_grace_iters.min(2);
                self.door_press_at = None;
            }
        }
        if !in_battle
            && self.dialog_grace_iters > 0
            && matches!(
                vis.screen_family,
                "start_menu" | "bag_menu" | "pc_menu" | "party_menu"
            )
        {
            // The wait below ends at its first look on a menu. Stand still turn by turn, so
            // that the menu rules start over instead of the walking ones.
            self.dialog_grace_iters -= 1;
            self.credited_waits = self.credited_waits.saturating_add(1);
            std::thread::sleep(std::time::Duration::from_millis(20));
            return Ok(());
        }
        if !in_battle && self.dialog_grace_iters > 0 {
            // The previous msgbox was just closed. Do not take a movement
            // decision yet: wait briefly for a follow-up msgbox.
            return self.hold_for_next_box();
        }
        if !in_battle && party_size > 0 {
            if Self::controls_locked(&st) != Some(true) {
                self.script_waits = 0;
            } else if self.script_waits < SCRIPT_WAITS {
                // A step taken now is ignored and would mark the way as blocked.
                self.script_waits += 1;
                return self.wait_for_controls(DIALOG_GRACE_ITERS);
            }
        }

        // Overworld movement / interaction via DynamicWorldGraph + Ego-Corridor Local A*
        let Some(map) = map_opt else {
            if in_battle
                && !must_fight
                && self.run_tries < max_run_tries
                && self
                    .battle_sds
                    .select_intent(in_arena_map, want_xp, active_hp_ratio)
                    == BattleIntent::Run
                && is_battle_action_menu
            {
                self.run_tries += 1;
                self.battle_sds.on_run_attempted();
                self.send_and_wait(
                    &[Button::Down, Button::Right, Button::A],
                    Some(4),
                    Some(10),
                    "model_battle_run",
                )?;
            } else if in_battle && is_battle_moves_menu {
                self.execute_battle_moves_turn(&st, active_pp_sum, in_arena_fight, None)?;
            } else if in_battle && is_battle_action_menu {
                self.send_and_wait(
                    &[Button::Up, Button::Left, Button::A],
                    Some(4),
                    Some(8),
                    "model_battle_fight",
                )?;
            } else if in_battle {
                self.advance_battle_text(&st)?;
            } else if Self::should_wait_for_ram_map(
                party_size,
                has_dl,
                in_battle,
                Self::ram_world_has_cached_map(
                    &cur_loc_key,
                    self.cached_map.as_ref().map(|m| m.map_key.as_str()),
                ),
                strong_visual_dialog,
            ) {
                // The RAM location is active but this frame has no usable map.
                // Do not turn a transient map-read failure into cutscene A/Start
                // input; the next frame can recover from Porymap/cache.
                std::thread::sleep(std::time::Duration::from_millis(20));
            } else if party_size == 0
                && !has_dl
                && !is_white_dialog_box
                && plan.label == "field_path_progress"
            {
                self.send_and_wait(
                    &[Button::Right, Button::Right, Button::Right],
                    Some(15),
                    Some(2),
                    "model_van_exit",
                )?;
            } else if party_size == 0 && self.vision_steps % 4 == 0 {
                self.send_and_wait(
                    &[Button::Start, Button::A],
                    Some(6),
                    Some(8),
                    "model_title_start",
                )?;
            } else if party_size > 0
                && vis.screen_family == "field_overworld"
                && !has_dl
                && !is_white_dialog_box
            {
                let probes: [&[Button]; 4] = [
                    &[Button::Up, Button::Up],
                    &[Button::Down, Button::Down, Button::Down],
                    &[Button::Right, Button::Down, Button::Down],
                    &[Button::Left, Button::Down, Button::Down],
                ];
                let seq = probes[(self.vision_steps as usize) % probes.len()];
                self.send_and_wait(seq, Some(15), Some(1), "model_gridless_probe")?;
            } else {
                self.send_and_wait(&[Button::A], Some(5), Some(4), "model_cutscene_a")?;
            }
            return Ok(());
        };

        let Some(goal) = goal_opt else {
            if self.graph.has_clearable_blockers() || self.room_exit_blocked {
                let streak = Self::next_unbox_streak(
                    &mut self.last_unbox_reset,
                    &mut self.unbox_reset_streak,
                    &cur_loc_key,
                    map.player,
                );
                if std::env::var_os("PP_NAV_DEBUG").is_some() {
                    eprintln!(
                        "[UNBOX_DEBUG step={} streak={} blockers={} room_exit_blocked={} real_ui={} white_box={} proto={} score={:.3} z={:.2} margin={:.3} topo={:?}]",
                        self.steps,
                        streak,
                        self.graph.has_clearable_blockers() as u8,
                        self.room_exit_blocked as u8,
                        is_real_ui as u8,
                        is_white_dialog_box as u8,
                        vis.proto_name,
                        vis.score,
                        vis.surprisal_z,
                        vis.margin,
                        self.graph.sds.last_topology,
                    );
                }
                self.graph.virtual_obstacles.clear();
                self.graph.reapply_script_barriers();
                self.graph.temp_dynamic_obstacles.clear();
                self.graph.blocked_obj_tiles.clear();
                self.graph.blocked_moves.clear();
                self.graph.blocked_edges.clear();
                self.graph.blocked_border_tiles.clear();
                self.room_exit_blocked = false;
                if streak == 1 {
                    self.stuck = 0;
                }
                if self.use_visual_slam
                    && (streak >= 2 || self.pick_sidestep_button(&map, false).is_none())
                {
                    self.slam.clear_bumps_near(&cur_loc_key, map.player);
                }
                if Self::unbox_should_press_b(is_white_dialog_box, is_real_ui, streak) {
                    self.send_and_wait(&[Button::B], Some(5), Some(5), "model_unbox_b")?;
                } else if streak >= 2 {
                    if streak % 2 == 0 {
                        let hidden_scope = format!("{cur_loc_key}@{rx},{ry}#hidden_ui#l{luma_bin}");
                        if let Some(act) = self.menu_sds.select_action(&hidden_scope, 6) {
                            self.exec_menu_action(act, "sds_unbox_hidden_ui")?;
                        } else {
                            self.send_and_wait(&[Button::B], Some(5), Some(5), "model_unbox_b")?;
                        }
                    } else {
                        let step_btn = self.pick_sidestep_button(&map, true).unwrap_or_else(|| {
                            let probes = [Button::Down, Button::Left, Button::Right, Button::Up];
                            probes[((streak as usize) / 2) % probes.len()]
                        });
                        self.last_dir = step_btn;
                        self.last_action_was_move = true;
                        self.send_and_wait(&[step_btn], Some(10), Some(8), "model_unbox_sidestep")?;
                    }
                }
                return Ok(());
            }
            if self.stationary_turns >= 3 && !has_dl && !strong_visual_dialog {
                if let Some(step_btn) = self.pick_sidestep_button(&map, self.stationary_turns < 6) {
                    self.last_dir = step_btn;
                    self.last_action_was_move = true;
                    self.send_and_wait(&[step_btn], Some(10), Some(8), "model_explore_sidestep")?;
                    return Ok(());
                }
            }
            if self.stationary_turns >= 6 && !has_dl {
                if self.use_visual_slam {
                    self.slam.clear_live_npcs(&cur_loc_key);
                    self.slam.clear_bumps_near(&cur_loc_key, map.player);
                }
                let probes = [Button::Down, Button::Left, Button::Right, Button::Up];
                let step_btn = probes[((self.stationary_turns / 3) as usize) % probes.len()];
                self.last_dir = step_btn;
                self.last_action_was_move = true;
                self.send_and_wait(&[step_btn], Some(10), Some(8), "model_corridor_escape")?;
                return Ok(());
            }
            if matches!(
                vis.screen_family,
                "start_menu" | "bag_menu" | "pc_menu" | "party_menu" | "shop_modal"
            ) {
                self.send_and_wait(
                    &[Button::B, Button::B],
                    Some(4),
                    Some(18),
                    "model_menu_fallback_b",
                )?;
            } else {
                self.send_and_wait(&[Button::A], Some(4), Some(4), "model_explore_a")?;
            }
            return Ok(());
        };

        if party_size > 0
            && !in_battle
            && !has_dl
            && !is_white_dialog_box
            && !lvup_active
            && self.stationary_turns >= 6
            && self.stationary_turns % 3 == 0
        {
            // A window nobody recognised right after talking to someone is that
            // character's question. Closing it with B answers "No" for good: in
            // stage_02 that turned down the boat ride the story depends on.
            if Self::hidden_window_is_a_question(self.steps, self.talk_step, self.talk_confirms) {
                self.talk_confirms += 1;
                self.send_and_wait(&[Button::A], Some(6), Some(24), "sds_hidden_ui_talk_a")?;
                self.talk_step = self.steps;
                return Ok(());
            }
            let hidden_scope = format!("{cur_loc_key}@{rx},{ry}#hidden_ui#l{luma_bin}");
            if let Some(act) = self.menu_sds.select_action(&hidden_scope, 6) {
                self.exec_menu_action(act, "sds_hidden_ui")?;
                self.graph.active_goal = None;
                return Ok(());
            }
        }

        // General unstick if stuck on an undetected menu/PC/dialog in overworld (never press A on PC when party_size > 0)
        // Turns that were only waited are not a sign of being stuck: counting them made
        // the pilot step away from the person it was talking to after every text box.
        let still = if party_size == 0 {
            self.stationary_turns
        } else {
            self.stationary_turns.saturating_sub(self.credited_waits)
        };
        if (vis.screen_family == "field_overworld" || self.last_action_was_move)
            && still >= 4
            && still % 3 == 1
        {
            if party_size == 0 && map.connections.is_empty() {
                let phase = (still / 3) % 3;
                if phase == 1 {
                    self.send_and_wait(&[Button::A], Some(6), Some(40), "model_tutorial_ui_a")?;
                    self.send_and_wait(
                        &[Button::Up, Button::A],
                        Some(6),
                        Some(10),
                        "model_tutorial_ui_confirm",
                    )?;
                    if let Some(wm) = self.last_wall_interact_map.take() {
                        self.graph.wall_swept_maps.insert(wm);
                    }
                    self.graph.active_goal = None;
                    return Ok(());
                } else if phase == 2 {
                    if let Some((_, _, btn)) = [
                        (-1, 0, Button::Left),
                        (1, 0, Button::Right),
                        (0, 1, Button::Down),
                        (0, -1, Button::Up),
                    ]
                    .into_iter()
                    .find(|&(dx, dy, b)| {
                        b != self.last_dir
                            && map
                                .cell(map.player.0 + dx, map.player.1 + dy)
                                .is_some_and(LiveMapData::is_walkable_tile)
                    }) {
                        self.last_dir = btn;
                        self.prev_move_dir = Some(btn);
                        self.send_and_wait(&[btn], Some(16), Some(1), "model_overworld_sidestep")?;
                        self.graph.active_goal = None;
                        return Ok(());
                    }
                }
            } else if (still / 3) % 2 == 0 {
                let dirs = [
                    (-1, 0, Button::Left),
                    (1, 0, Button::Right),
                    (0, 1, Button::Down),
                    (0, -1, Button::Up),
                ];
                let rot = ((still / 3) as usize) % 4;
                if let Some((dx, dy, btn)) =
                    (0..4).map(|i| dirs[(rot + i) % 4]).find(|&(dx, dy, b)| {
                        let nx = map.player.0 + dx;
                        let ny = map.player.1 + dy;
                        b != self.last_dir
                            && map.cell(nx, ny).is_some_and(LiveMapData::is_walkable_tile)
                            && !self.graph.virtual_obstacles.contains(&(
                                map.map_key.clone(),
                                nx,
                                ny,
                            ))
                            && !self.graph.blocked_moves.contains(&(
                                map.map_key.clone(),
                                map.player.0,
                                map.player.1,
                                nx,
                                ny,
                            ))
                            && !map.real_objects().iter().any(|o| (o.x, o.y) == (nx, ny))
                    })
                {
                    let _ = (dx, dy);
                    self.last_dir = btn;
                    self.prev_move_dir = Some(btn);
                    self.send_and_wait(&[btn], Some(16), Some(1), "model_overworld_sidestep")?;
                    self.graph.active_goal = None;
                    return Ok(());
                }
            }
            self.send_and_wait(
                &[Button::B, Button::B],
                Some(5),
                Some(5),
                "model_overworld_unstick",
            )?;
            self.graph.active_goal = None;
            return Ok(());
        }

        if !need_heal_flag
            && map.connections.is_empty()
            && !map.has_service_counter()
            && !is_real_ui
            && !is_white_dialog_box
            && self
                .room_live_npc_talks
                .get(&map.map_key)
                .copied()
                .unwrap_or(0)
                < 3
            && self.try_adjacent_obj_interact(&map, true)?
        {
            return Ok(());
        }

        // Rotating-gate maps: plan with the gate model (see rotating_gate.rs)
        // instead of the plain A* that bumps into the gates.
        if vis.screen_family == "field_overworld" {
            if let Some(dir) = self.rotating_gate_next_dir(&st, &map, &goal) {
                self.last_dir = dir;
                self.prev_move_dir = Some(dir);
                self.send_and_wait(&[dir], Some(16), Some(1), "model_gate_rotate")?;
                return Ok(());
            }
        }

        match goal {
            ExploreGoal::Interact { target, face, key } => {
                self.near_edge = None;
                self.last_edge_goal = None;
                if map.player == target {
                    let already_facing = self.last_dir == face;
                    self.last_dir = face;
                    // Pressing a direction we already face walks into an empty
                    // tile. In front of a patrol that puts us on its path, where
                    // whoever leads stops forever; stay beside the path instead.
                    let patrol = map.connections.is_empty() && map.is_patrolling_key(&key);
                    if !(patrol && already_facing) {
                        self.send_and_wait(&[face], Some(6), Some(10), "model_face")?;
                    }
                    self.send_and_wait(&[Button::A], Some(6), Some(16), "model_interact")?;
                    if patrol {
                        // Waiting here is the plan, not being stuck; the number
                        // of tries is bounded in `finish_obj_interact`.
                        self.stationary_turns = 0;
                        self.credited_waits = 0;
                    }
                    self.talk_step = self.steps;
                    self.talk_confirms = 0;
                    self.stuck = 0;
                    if key.starts_with("shop:") {
                        let lost_match = !self.graph.arena_whiteouts.is_empty();
                        let restock = Self::restock_amount(potions, money);
                        let target = if lost_match && restock >= Self::RESTOCK_MIN {
                            potions + restock
                        } else {
                            Self::potion_target(2, money, lost_match)
                        };
                        if self.buy_healing_items(&map.map_key, potions, money, target)? {
                            self.shop_buys_this_visit += 1;
                        }
                        self.shop_cooldown_until = self.steps + 1500;
                        self.graph
                            .virtual_obstacles
                            .retain(|(m, _, _)| m != &map.map_key);
                        self.graph
                            .blocked_moves
                            .retain(|(m, _, _, _, _)| m != &map.map_key);
                        self.graph.active_goal = None;
                    } else if key.starts_with("heal:") {
                        self.heal_interact_tries += 1;
                        if self.heal_interact_tries >= 10
                            && !self.graph.confirmed_heal_hubs.contains(&map.map_key)
                        {
                            self.graph.non_heal_hubs.insert(map.map_key.clone());
                            self.graph.heal_hubs.remove(&map.map_key);
                            self.graph.active_goal = None;
                            self.heal_interact_tries = 0;
                        }
                        self.graph.mark_interacted(key, map.connections.is_empty());
                        self.graph
                            .sds
                            .observe_outcome(true, &map.map_key, &map.map_key);
                    } else if key.starts_with("obj:") {
                        let (dx, dy) = match face {
                            Button::Up => (0, -1),
                            Button::Down => (0, 1),
                            Button::Left => (-1, 0),
                            Button::Right => (1, 0),
                            _ => (0, 0),
                        };
                        let _ = self.finish_obj_interact(
                            &map.map_key,
                            map.connections.is_empty(),
                            key,
                            Some((target.0 + dx, target.1 + dy)),
                        );
                    } else {
                        if key.starts_with("wall:") {
                            self.last_wall_interact_map = Some(map.map_key.clone());
                        }
                        self.graph.mark_interacted(key, map.connections.is_empty());
                        self.graph
                            .sds
                            .observe_outcome(true, &map.map_key, &map.map_key);
                    }
                } else {
                    if key.starts_with("obj:") && self.try_adjacent_obj_interact(&map, false)? {
                        return Ok(());
                    }
                    let path = astar_path_field(
                        &map,
                        target,
                        &self.graph.virtual_obstacles,
                        !allow_grass,
                        Some(&self.graph.visit_heat),
                        Some(&self.graph.blocked_moves),
                    );
                    if path.is_empty() {
                        if self.graph.virtual_obstacles.is_empty()
                            && self.graph.blocked_moves.is_empty()
                        {
                            self.graph.mark_interacted(key, map.connections.is_empty());
                        } else {
                            self.graph.virtual_obstacles.clear();
                            self.graph.reapply_script_barriers();
                            self.graph.blocked_moves.clear();
                        }
                        self.graph.active_goal = None;
                        if self.stuck >= 2 {
                            if let Some((_, _, btn)) = [
                                (-1, 0, Button::Left),
                                (1, 0, Button::Right),
                                (0, 1, Button::Down),
                                (0, -1, Button::Up),
                            ]
                            .into_iter()
                            .find(|&(dx, dy, b)| {
                                b != self.last_dir
                                    && map
                                        .cell(map.player.0 + dx, map.player.1 + dy)
                                        .is_some_and(LiveMapData::is_walkable_tile)
                            }) {
                                self.last_dir = btn;
                                self.prev_move_dir = Some(btn);
                                self.send_and_wait(
                                    &[btn],
                                    Some(16),
                                    Some(1),
                                    "model_unbox_sidestep",
                                )?;
                                return Ok(());
                            }
                        }
                        self.send_and_wait(&[Button::B], Some(5), Some(5), "model_unbox_b")?;
                    } else {
                        let first = path[0];
                        self.last_dir = first;
                        let mut batch = vec![first];
                        if !key.starts_with("obj:") {
                            let (dx, dy) = match first {
                                Button::Up => (0, -1),
                                Button::Down => (0, 1),
                                Button::Left => (-1, 0),
                                Button::Right => (1, 0),
                                _ => (0, 0),
                            };
                            let (mut cx, mut cy) = (map.player.0 + dx, map.player.1 + dy);
                            for &b in path.iter().skip(1).take(9) {
                                if b != first {
                                    break;
                                }
                                cx += dx;
                                cy += dy;
                                let is_grass = map.cell(cx, cy) == Some('~');
                                let is_warp = matches!(map.cell(cx, cy), Some('S' | 'D'))
                                    || map.warps.iter().any(|w| (w.x, w.y) == (cx, cy));
                                let is_ledge =
                                    matches!(map.cell(cx, cy), Some('↓' | '←' | '→' | '↑'));
                                let is_obj =
                                    map.real_objects().iter().any(|o| (o.x, o.y) == (cx, cy));
                                if (!allow_grass && is_grass) || is_warp || is_ledge || is_obj {
                                    break;
                                }
                                batch.push(b);
                            }
                        }
                        let (hf, rf) = if key.starts_with("obj:") {
                            if self.prev_move_dir != Some(first) {
                                (16, 4)
                            } else {
                                (10, 8)
                            }
                        } else if batch.len() == 1 && self.prev_move_dir != Some(first) {
                            (16, 1)
                        } else {
                            (16, 0)
                        };
                        self.prev_move_dir = Some(first);
                        self.send_and_wait(&batch, Some(hf), Some(rf), "model_nav_obj")?;
                    }
                }
            }
            ExploreGoal::TraverseEdge {
                dest_key,
                edge_id,
                tile,
                push,
            } => {
                self.last_edge_goal = Some((map.map_key.clone(), edge_id.clone()));
                if map.player == tile {
                    self.near_edge = Some((map.map_key.clone(), edge_id.clone()));
                    if let Some(pbtn) = push {
                        self.last_dir = pbtn;
                        self.send_and_wait(&[pbtn], Some(15), Some(8), "model_warp_push")?;
                        if !edge_id.contains("->border:") {
                            self.edge_moved_since_ui = true;
                        }
                        let mut st2 = self.client.get_state()?;
                        let vis_check = |st_c: &Value| -> (bool, bool) {
                            if let Ok(fr_c) = self.client.frame_once() {
                                if let Ok(v_c) = self.models.eval_frame(&fr_c.rgb, fr_c.w, fr_c.h) {
                                    return (
                                        Self::is_vision_battle(&v_c),
                                        Self::is_vision_dialog(st_c, &v_c),
                                    );
                                }
                            }
                            (
                                !st_c["game"]["dialog_text"]
                                    .as_str()
                                    .unwrap_or("")
                                    .trim()
                                    .is_empty(),
                                false,
                            )
                        };
                        let (mut st2_battle, _) = vis_check(&st2);
                        let mut loc2 = LiveMapData::canonical_key(
                            st2["player"]["location"].as_str().unwrap_or(""),
                        );
                        let (ox2, oy2) = if self.use_visual_slam {
                            (0, 0)
                        } else {
                            self.subgrid_origin
                                .get(&map.map_key)
                                .copied()
                                .unwrap_or((0, 0))
                        };
                        let mut st2_pos = (
                            st2["player"]["position"]["x"]
                                .as_i64()
                                .unwrap_or(map.player.0 as i64) as i32
                                - ox2,
                            st2["player"]["position"]["y"]
                                .as_i64()
                                .unwrap_or(map.player.1 as i64) as i32
                                - oy2,
                        );
                        let mut pressed_door = false;
                        if dest_key == map.map_key
                            && !st2_battle
                            && loc2 == map.map_key
                            && st2_pos == map.player
                        {
                            pressed_door = true;
                            self.send_and_wait(
                                &[Button::A],
                                Some(6),
                                Some(14),
                                "model_warp_interact",
                            )?;
                            self.door_prompt_until = Some(self.steps + DOOR_PROMPT_STEPS);
                            self.door_press_at = Some((map.map_key.clone(), map.player));
                            st2 = self.client.get_state()?;
                            let (b2, _) = vis_check(&st2);
                            st2_battle = b2;
                            loc2 = LiveMapData::canonical_key(
                                st2["player"]["location"].as_str().unwrap_or(""),
                            );
                            st2_pos = (
                                st2["player"]["position"]["x"]
                                    .as_i64()
                                    .unwrap_or(map.player.0 as i64)
                                    as i32
                                    - ox2,
                                st2["player"]["position"]["y"]
                                    .as_i64()
                                    .unwrap_or(map.player.1 as i64)
                                    as i32
                                    - oy2,
                            );
                        }
                        let jumped2 = (st2_pos.0 - map.player.0).abs()
                            + (st2_pos.1 - map.player.1).abs()
                            >= 2;
                        // The door may be showing its text box: the player moves
                        // only after it closes. Judging now marked good doors as
                        // blocked and started a new goal in the middle of one.
                        if pressed_door
                            && !st2_battle
                            && loc2 == map.map_key
                            && st2_pos == map.player
                        {
                            let used = self.graph.is_proven_room_door(&edge_id);
                            let tries = self.edge_ui_interrupts.entry(edge_id.clone()).or_insert(0);
                            *tries += 1;
                            if Self::door_keeps_waiting(used, u32::from(*tries)) {
                                return Ok(());
                            }
                        }
                        // A bright floor can satisfy the visual white-box
                        // heuristic. Only RAM dialog text (or a real battle)
                        // is hard evidence that a warp was legitimately
                        // interrupted; otherwise repeated failed pushes must
                        // block the edge instead of looping forever.
                        let hard_ui_open = st2_battle || Self::has_hard_dialog_evidence(&st2);
                        if !edge_id.contains("->border:")
                            && DynamicWorldGraph::is_unexplored_dest(&dest_key)
                            && !st2_battle
                            && !hard_ui_open
                            && !jumped2
                            && loc2 == map.map_key
                            && st2_pos != map.player
                        {
                            let no_adj_wall =
                                [(1, 0), (-1, 0), (0, 1), (0, -1)]
                                    .into_iter()
                                    .all(|(dx, dy)| {
                                        map.cell(tile.0 + dx, tile.1 + dy).is_some_and(|c| c != '#')
                                    });
                            let cnt = self.edge_ui_interrupts.entry(edge_id.clone()).or_insert(0);
                            *cnt += 1;
                            if no_adj_wall || *cnt >= 2 {
                                if self.use_visual_slam {
                                    self.slam.mark_false_warp(&map.map_key, tile);
                                }
                                self.graph.mark_edge_blocked(edge_id);
                                self.graph
                                    .sds
                                    .observe_outcome(false, &map.map_key, &map.map_key);
                                self.graph.active_goal = None;
                            }
                        } else if !st2_battle
                            && loc2 == map.map_key
                            && !jumped2
                            && st2_pos == map.player
                        {
                            // Multi-wall warp push: try any other wall-facing direction from `tile` before marking blocked
                            let mut warped = false;
                            if !edge_id.contains("->border:") {
                                for (dx, dy, btn) in [
                                    (1, 0, Button::Right),
                                    (-1, 0, Button::Left),
                                    (0, -1, Button::Up),
                                    (0, 1, Button::Down),
                                ] {
                                    if btn == pbtn {
                                        continue;
                                    }
                                    let adj = map.cell(tile.0 + dx, tile.1 + dy);
                                    if adj == Some('#') || adj.is_none() {
                                        self.last_dir = btn;
                                        self.send_and_wait(
                                            &[btn],
                                            Some(15),
                                            Some(2),
                                            "model_warp_push",
                                        )?;
                                        let st_w = self.client.get_state()?;
                                        let (bat_w, _) = vis_check(&st_w);
                                        let loc_w = LiveMapData::canonical_key(
                                            st_w["player"]["location"].as_str().unwrap_or(""),
                                        );
                                        let wpos = (
                                            st_w["player"]["position"]["x"]
                                                .as_i64()
                                                .unwrap_or(map.player.0 as i64)
                                                as i32
                                                - ox2,
                                            st_w["player"]["position"]["y"]
                                                .as_i64()
                                                .unwrap_or(map.player.1 as i64)
                                                as i32
                                                - oy2,
                                        );
                                        let jumped = (wpos.0 - map.player.0).abs()
                                            + (wpos.1 - map.player.1).abs()
                                            >= 2;
                                        if bat_w || loc_w != map.map_key || jumped {
                                            warped = true;
                                            break;
                                        }
                                    }
                                }
                            }
                            if !warped && !hard_ui_open && !edge_id.contains("->border:") {
                                // A door/stair warp can be approachable only
                                // from a side tile (or the direct approach can
                                // be occupied). Try the other walkable
                                // neighbors of the warp instead of repeatedly
                                // pushing into the blocked face.
                                let (wdx, wdy) = match pbtn {
                                    Button::Up => (0, -1),
                                    Button::Down => (0, 1),
                                    Button::Left => (-1, 0),
                                    Button::Right => (1, 0),
                                    _ => (0, 0),
                                };
                                let warp_xy = (tile.0 + wdx, tile.1 + wdy);
                                let mut approaches: Vec<((i32, i32), Vec<Button>)> = Vec::new();
                                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                                    let a = (warp_xy.0 + dx, warp_xy.1 + dy);
                                    if a == tile || a == map.player {
                                        continue;
                                    }
                                    if !map
                                        .cell(a.0, a.1)
                                        .is_some_and(LiveMapData::is_walkable_tile)
                                    {
                                        continue;
                                    }
                                    let path = astar_path_field(
                                        &map,
                                        a,
                                        &self.graph.virtual_obstacles,
                                        !allow_grass,
                                        Some(&self.graph.visit_heat),
                                        Some(&self.graph.blocked_moves),
                                    );
                                    if !path.is_empty() {
                                        approaches.push((a, path));
                                    }
                                }
                                approaches.sort_by_key(|(_, path)| path.len());
                                if let Some((approach, path)) = approaches.into_iter().next() {
                                    // Emerald turns in place before walking.
                                    // Use short one-tile steps and press twice
                                    // when the path changes direction.
                                    let mut facing = pbtn;
                                    for step_btn in path {
                                        let presses = if step_btn == facing { 1 } else { 2 };
                                        for _ in 0..presses {
                                            self.last_dir = step_btn;
                                            self.send_and_wait(
                                                &[step_btn],
                                                Some(4),
                                                Some(12),
                                                "model_warp_approach",
                                            )?;
                                        }
                                        facing = step_btn;
                                    }
                                    // The 50x server can serve a cached state
                                    // for a few frames after a fast path. Wait
                                    // for the settled position before deciding
                                    // which way to push.
                                    std::thread::sleep(std::time::Duration::from_millis(120));
                                    let st_a = self.client.get_state()?;
                                    let apos = (
                                        st_a["player"]["position"]["x"]
                                            .as_i64()
                                            .unwrap_or(map.player.0 as i64)
                                            as i32
                                            - ox2,
                                        st_a["player"]["position"]["y"]
                                            .as_i64()
                                            .unwrap_or(map.player.1 as i64)
                                            as i32
                                            - oy2,
                                    );
                                    if apos == approach {
                                        let into = if approach == (warp_xy.0 - 1, warp_xy.1) {
                                            Some(Button::Right)
                                        } else if approach == (warp_xy.0 + 1, warp_xy.1) {
                                            Some(Button::Left)
                                        } else if approach == (warp_xy.0, warp_xy.1 - 1) {
                                            Some(Button::Down)
                                        } else if approach == (warp_xy.0, warp_xy.1 + 1) {
                                            Some(Button::Up)
                                        } else {
                                            None
                                        };
                                        if let Some(btn) = into {
                                            let presses = if btn == facing { 1 } else { 2 };
                                            for _ in 0..presses {
                                                self.last_dir = btn;
                                                self.send_and_wait(
                                                    &[btn],
                                                    Some(4),
                                                    Some(12),
                                                    "model_warp_push",
                                                )?;
                                            }
                                            std::thread::sleep(std::time::Duration::from_millis(
                                                120,
                                            ));
                                            let st_b = self.client.get_state()?;
                                            let loc_b = LiveMapData::canonical_key(
                                                st_b["player"]["location"].as_str().unwrap_or(""),
                                            );
                                            let bpos = (
                                                st_b["player"]["position"]["x"]
                                                    .as_i64()
                                                    .unwrap_or(map.player.0 as i64)
                                                    as i32
                                                    - ox2,
                                                st_b["player"]["position"]["y"]
                                                    .as_i64()
                                                    .unwrap_or(map.player.1 as i64)
                                                    as i32
                                                    - oy2,
                                            );
                                            if loc_b != map.map_key || bpos != approach {
                                                warped = true;
                                            }
                                        }
                                    }
                                }
                            }
                            if !warped && !hard_ui_open {
                                if edge_id.contains("->border:") {
                                    if self.use_visual_slam {
                                        self.slam.mark_false_oob(&map.map_key, pbtn, tile);
                                    }
                                    self.graph.blocked_border_tiles.insert((
                                        map.map_key.clone(),
                                        tile.0,
                                        tile.1,
                                    ));
                                    self.graph.active_goal = None;
                                    let cnt =
                                        self.border_push_misses.entry(edge_id.clone()).or_insert(0);
                                    *cnt += 1;
                                    if *cnt >= 12 {
                                        self.graph.mark_edge_blocked(edge_id);
                                        self.graph.sds.observe_outcome(
                                            false,
                                            &map.map_key,
                                            &map.map_key,
                                        );
                                    }
                                } else {
                                    let cnt =
                                        self.edge_ui_interrupts.entry(edge_id.clone()).or_insert(0);
                                    *cnt += 1;
                                    if *cnt >= 2 {
                                        if self.use_visual_slam
                                            && DynamicWorldGraph::is_unexplored_dest(&dest_key)
                                        {
                                            self.slam.mark_false_warp(&map.map_key, tile);
                                        }
                                        self.graph.mark_edge_blocked(edge_id);
                                        self.graph.sds.observe_outcome(
                                            false,
                                            &map.map_key,
                                            &map.map_key,
                                        );
                                        self.room_exit_blocked = true;
                                    }
                                }
                            }
                        }
                    } else {
                        let cnt = self.edge_ui_interrupts.entry(edge_id.clone()).or_insert(0);
                        *cnt += 1;
                        if *cnt >= 2 {
                            if self.use_visual_slam
                                && DynamicWorldGraph::is_unexplored_dest(&dest_key)
                            {
                                self.slam.mark_false_warp(&map.map_key, tile);
                            }
                            self.graph.mark_edge_blocked(edge_id);
                            self.graph
                                .sds
                                .observe_outcome(false, &map.map_key, &map.map_key);
                            self.room_exit_blocked = true;
                            self.graph.active_goal = None;
                        } else if let Some(btn) = self.pick_sidestep_button(&map, true) {
                            self.last_dir = btn;
                            self.last_action_was_move = true;
                            self.send_and_wait(&[btn], Some(10), Some(8), "model_warp_stepoff")?;
                        }
                    }
                } else {
                    let path = astar_path_field(
                        &map,
                        tile,
                        &self.graph.virtual_obstacles,
                        !allow_grass,
                        Some(&self.graph.visit_heat),
                        Some(&self.graph.blocked_moves),
                    );
                    if path.is_empty() {
                        if self.graph.virtual_obstacles.is_empty()
                            && self.graph.blocked_moves.is_empty()
                        {
                            self.graph.mark_edge_blocked(edge_id);
                            self.room_exit_blocked = true;
                        } else {
                            self.graph.virtual_obstacles.clear();
                            self.graph.reapply_script_barriers();
                            self.graph.blocked_moves.clear();
                        }
                        self.graph.active_goal = None;
                        if self.stuck >= 2 {
                            if let Some((_, _, btn)) = [
                                (-1, 0, Button::Left),
                                (1, 0, Button::Right),
                                (0, 1, Button::Down),
                                (0, -1, Button::Up),
                            ]
                            .into_iter()
                            .find(|&(dx, dy, b)| {
                                b != self.last_dir
                                    && map
                                        .cell(map.player.0 + dx, map.player.1 + dy)
                                        .is_some_and(LiveMapData::is_walkable_tile)
                            }) {
                                self.last_dir = btn;
                                self.prev_move_dir = Some(btn);
                                self.send_and_wait(
                                    &[btn],
                                    Some(16),
                                    Some(1),
                                    "model_unbox_sidestep",
                                )?;
                                return Ok(());
                            }
                        }
                        self.send_and_wait(&[Button::B], Some(5), Some(5), "model_unbox_b")?;
                    } else {
                        let first = path[0];
                        self.last_dir = first;
                        let mut batch = vec![first];
                        let (dx, dy) = match first {
                            Button::Up => (0, -1),
                            Button::Down => (0, 1),
                            Button::Left => (-1, 0),
                            Button::Right => (1, 0),
                            _ => (0, 0),
                        };
                        let (mut cx, mut cy) = (map.player.0 + dx, map.player.1 + dy);
                        let (mut end_x, mut end_y) = (cx, cy);
                        for &b in path.iter().skip(1).take(9) {
                            if b != first {
                                break;
                            }
                            cx += dx;
                            cy += dy;
                            let is_grass = map.cell(cx, cy) == Some('~');
                            let is_warp = matches!(map.cell(cx, cy), Some('S' | 'D'))
                                || map.warps.iter().any(|w| (w.x, w.y) == (cx, cy));
                            let is_ledge = matches!(map.cell(cx, cy), Some('↓' | '←' | '→' | '↑'));
                            let is_obj = map.real_objects().iter().any(|o| (o.x, o.y) == (cx, cy));
                            if (!allow_grass && is_grass) || is_warp || is_ledge || is_obj {
                                break;
                            }
                            batch.push(b);
                            end_x = cx;
                            end_y = cy;
                        }
                        let dist_start =
                            (map.player.0 - tile.0).abs() + (map.player.1 - tile.1).abs();
                        let dist_end = (end_x - tile.0).abs() + (end_y - tile.1).abs();
                        if dist_start <= 3 || dist_end <= 3 {
                            self.near_edge = Some((map.map_key.clone(), edge_id.clone()));
                        } else {
                            self.near_edge = None;
                        }
                        if dist_start <= 3 {
                            self.edge_moved_since_ui = true;
                        }
                        let (hf, rf) = if batch.len() == 1 && self.prev_move_dir != Some(first) {
                            (16, 1)
                        } else {
                            (16, 0)
                        };
                        self.prev_move_dir = Some(first);
                        self.send_and_wait(&batch, Some(hf), Some(rf), "model_nav_edge")?;
                    }
                }
            }
            ExploreGoal::WalkTile { target } => {
                self.near_edge = None;
                self.last_edge_goal = None;
                if map.player == target {
                    self.graph.active_goal = None;
                } else {
                    // While a rotating-tile plan step is pending, only the
                    // plan's own switch target may be stepped on: crossing any
                    // other switch tile fires an off-plan press and resets the
                    // solver (stage_07: walking to (8,10) crossed the (8,6)
                    // switch -> press color 4 -> plan lost -> re-solve loop).
                    let mut plan_blocked: Option<HashSet<(String, i32, i32)>> = None;
                    if let Some(rp) = self.graph.rotating_puzzle.as_ref() {
                        if rp.map_key == map.map_key && rp.next_target().is_some() {
                            let mut b = self.graph.virtual_obstacles.clone();
                            for sw in rp.blocked_switches_for_plan(map.player) {
                                b.insert((map.map_key.clone(), sw.0, sw.1));
                            }
                            plan_blocked = Some(b);
                        }
                    }
                    let blocked = plan_blocked
                        .as_ref()
                        .unwrap_or(&self.graph.virtual_obstacles);
                    let path = astar_path_field(
                        &map,
                        target,
                        blocked,
                        false,
                        Some(&self.graph.visit_heat),
                        Some(&self.graph.blocked_moves),
                    );
                    if path.is_empty() {
                        self.graph.active_goal = None;
                        self.send_and_wait(&[Button::B], Some(5), Some(5), "model_unbox_b")?;
                    } else {
                        // Ice puzzle: every plan tile must be stepped exactly once.
                        // A normal same-direction hold (16,0) walks TWO tiles and
                        // overshoots the path (stage_08: (8,20)->(8,18), then the
                        // goal (8,19) was already cracked -> fell to B1F).
                        // Send exactly one tile (16,1) and never batch.
                        let ice_step = self.graph.ice_puzzle.as_ref().is_some_and(|ice| {
                            ice.map_key == map.map_key
                                && ice.current_target(map.player) == Some(target)
                        });
                        let first = path[0];
                        self.last_dir = first;
                        let (dx, dy) = match first {
                            Button::Up => (0, -1),
                            Button::Down => (0, 1),
                            Button::Left => (-1, 0),
                            Button::Right => (1, 0),
                            _ => (0, 0),
                        };
                        let (mut cx, mut cy) = (map.player.0 + dx, map.player.1 + dy);
                        let mut batch = vec![first];
                        if !ice_step {
                            for &b in path.iter().skip(1).take(3) {
                                if b != first {
                                    break;
                                }
                                cx += dx;
                                cy += dy;
                                let is_warp = matches!(map.cell(cx, cy), Some('D' | 'S'))
                                    || map.warps.iter().any(|w| (w.x, w.y) == (cx, cy));
                                if is_warp {
                                    break;
                                }
                                batch.push(b);
                            }
                        }
                        let (hf, rf) = if ice_step {
                            // 16,1 still occasionally walked two tiles (stage_08
                            // ice2: (8,16)->(8,14) on the unlocked stair).
                            // The obj-walk path uses 10,8 for a reliable single
                            // tile; do the same for the ice plan.
                            (10, 8)
                        } else if batch.len() == 1 && self.prev_move_dir != Some(first) {
                            (16, 1)
                        } else {
                            (16, 0)
                        };
                        self.prev_move_dir = Some(first);
                        self.send_and_wait(&batch, Some(hf), Some(rf), "model_nav_edge")?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn run_until(&mut self, stage: &str, targets: &[&str], max_iters: usize) -> Result<bool> {
        let mut done = self.completed_set()?;
        for _ in 0..max_iters {
            if targets.iter().all(|t| done.contains(*t)) {
                let confirmed = self.completed_set()?;
                if targets.iter().all(|t| confirmed.contains(*t)) {
                    return Ok(true);
                }
                done = confirmed;
            }
            self.step_once(stage, done.len())?;
            if !self.last_completed.is_empty() {
                done = self.last_completed.clone();
            }
        }
        let done = self.completed_set()?;
        Ok(targets.iter().all(|t| done.contains(*t)))
    }
}

pub fn save_checkpoints(repo: &Path, cps: &[ObsCheckpoint]) -> Result<()> {
    let out = repo
        .join("pokemon-emerald-rust")
        .join("reports")
        .join("live_obs_checkpoints.jsonl");
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut buf = String::new();
    for c in cps {
        buf.push_str(&serde_json::to_string(&json!({
            "stage": c.stage,
            "tag": c.tag,
            "prompt": c.prompt,
            "expected_proto": c.expected_proto,
            "intent": c.intent
        }))?);
        buf.push('\n');
    }
    std::fs::write(out, buf)?;
    Ok(())
}

pub fn run_emerald_splits(url: &str, repo: &Path, stage_filter: Option<&str>) -> Result<i32> {
    let models = PilotModels::load(repo)?;
    let client = ContinualHarnessClient::new(url, GameTitle::Emerald);
    let splits: [(&str, &str, &[&str]); 7] = [
        (
            "00_init",
            "Emerald-GBAdvance/splits/00_init/00_init.state",
            &CANONICAL_GYM1_MILESTONES[0..3],
        ),
        (
            "01_tutorial",
            "Emerald-GBAdvance/splits/01_tutorial/01_tutorial.state",
            &CANONICAL_GYM1_MILESTONES[3..9],
        ),
        (
            "02_starter",
            "Emerald-GBAdvance/splits/02_starter/02_starter.state",
            &CANONICAL_GYM1_MILESTONES[9..11],
        ),
        (
            "03_birch",
            "Emerald-GBAdvance/splits/03_birch/03_birch.state",
            &CANONICAL_GYM1_MILESTONES[11..16],
        ),
        (
            "04_rival",
            "Emerald-GBAdvance/splits/04_rival/04_rival.state",
            &CANONICAL_GYM1_MILESTONES[16..20],
        ),
        (
            "05_petalburg",
            "Emerald-GBAdvance/splits/05_petalburg/05_petalburg.state",
            &CANONICAL_GYM1_MILESTONES[20..25],
        ),
        (
            "06_road",
            "Emerald-GBAdvance/splits/06_road/06_road.state",
            &CANONICAL_GYM1_MILESTONES[25..27],
        ),
    ];

    let mut results = Vec::new();
    let mut all_cps = Vec::new();
    let mut all_passed = true;

    for (name, st_file, reqs) in splits {
        if let Some(f) = stage_filter {
            if f != name {
                continue;
            }
        }
        let need_loc = name != "00_init";
        let need_party = !matches!(name, "00_init" | "01_tutorial" | "02_starter");
        for attempt in 0..4 {
            client.reset_milestones()?;
            client.load_state(st_file)?;
            std::thread::sleep(std::time::Duration::from_millis(100));
            if let Ok(st0) = client.get_state() {
                let loc0 = st0["player"]["location"].as_str().unwrap_or("").trim();
                let (ps0, _, _, _) = RustPilot::party_stats(&st0);
                if (!need_loc || !loc0.is_empty()) && (!need_party || ps0 > 0) {
                    break;
                }
            }
            if attempt == 3 {
                anyhow::bail!("savestate load verification failed for {name} ({st_file})");
            }
        }
        let mut pilot = RustPilot::new(&client, &models);
        let t0 = Instant::now();
        let passed = pilot.run_until(name, reqs, 3200)?;
        let elapsed_s = t0.elapsed().as_secs_f64();
        let in_game_s = pilot.total_gba_frames as f64 / 60.0;
        let done = pilot.completed_set()?;
        let missing: Vec<&str> = reqs
            .iter()
            .copied()
            .filter(|r| !done.contains(*r))
            .collect();
        let end_st = client.get_state()?;
        all_passed &= passed;
        all_cps.extend(pilot.checkpoints);
        let acc = if pilot.vision_checked == 0 {
            1.0
        } else {
            pilot.vision_agree as f64 / pilot.vision_checked as f64
        };
        println!(
            "[RUST SPLIT {name}] {} steps={} battles={} in_game_60fps={:.1}s wall={:.1}s live_vis_acc={:.3} missing={missing:?}",
            if passed { "PASS" } else { "FAIL" },
            pilot.steps,
            pilot.battles_seen,
            in_game_s,
            elapsed_s,
            acc,
        );
        results.push(json!({
            "stage": name,
            "passed": passed,
            "required": reqs,
            "missing": missing,
            "steps": pilot.steps,
            "battles_seen": pilot.battles_seen,
            "in_game_60fps_s": (in_game_s * 100.0).round() / 100.0,
            "wall_clock_s": (elapsed_s * 100.0).round() / 100.0,
            "end_location": end_st["player"]["location"],
            "vision_head_steps": pilot.vision_steps,
            "vision_watchdog_triggers": pilot.vision_wd,
            "trap_blocks": pilot.trap_blocks,
            "gpu_infer_ms_total": (pilot.gpu_infer_ms_total * 100.0).round() / 100.0,
            "live_vision_family_acc": acc,
            "vision_confusion": pilot.vision_confusion,
        }));
    }

    save_checkpoints(repo, &all_cps)?;
    let total_wd: u64 = results
        .iter()
        .map(|r| r["vision_watchdog_triggers"].as_u64().unwrap_or(0))
        .sum();
    let report = json!({
        "schema": "emerald-rom-benchmark/1",
        "runner": "raon-pokepilot-rust",
        "gpu_backend": models.device_label,
        "stages_passed": results.iter().filter(|r| r["passed"].as_bool().unwrap_or(false)).count(),
        "stages_total": results.len(),
        "vision_watchdog_triggers": total_wd,
        "all_passed": all_passed,
        "stages": results,
    });
    let out_path = repo
        .join("pokemon-emerald-rust")
        .join("reports")
        .join("emerald_rom_benchmark_report.json");
    std::fs::write(&out_path, serde_json::to_string_pretty(&report)?)?;
    println!(
        "RUST SPLITS SUMMARY: {}/{} -> {}",
        report["stages_passed"],
        report["stages_total"],
        out_path.display()
    );
    Ok(if all_passed { 0 } else { 1 })
}

pub fn run_track2_speedrun(
    url: &str,
    repo: &Path,
    offsets: &[u32],
    cognitive_url: Option<String>,
    vram_mode: VramMode,
    jev_preset: &str,
    rag: bool,
    raon_model_dir: Option<&Path>,
) -> Result<i32> {
    let models =
        PilotModels::load_with_opts(repo, vram_mode, raon_model_dir, jev_preset, rag, true)?;
    let client = ContinualHarnessClient::new(url, GameTitle::Emerald);
    let mut run_reports = Vec::new();
    let mut all_cps = Vec::new();

    for (idx, &offset_frames) in offsets.iter().enumerate() {
        client.reset_milestones()?;
        client.load_state("Emerald-GBAdvance/splits/00_init/00_init.state")?;
        std::thread::sleep(std::time::Duration::from_millis(400));
        if offset_frames > 0 {
            std::thread::sleep(std::time::Duration::from_millis(
                (offset_frames as u64 * 1000) / 80,
            ));
        }
        let mut pilot = RustPilot::new_with_cognitive(&client, &models, cognitive_url.clone());
        pilot.total_gba_frames += offset_frames as u64;
        let t0 = Instant::now();
        let passed = pilot.run_until(
            &format!("track2_run_{}", idx + 1),
            &CANONICAL_GYM1_MILESTONES,
            12000,
        )?;
        let wall_s = t0.elapsed().as_secs_f64();
        let in_game_s = pilot.total_gba_frames as f64 / 60.0;
        let done = pilot.completed_set()?;
        let completed_count = CANONICAL_GYM1_MILESTONES
            .iter()
            .filter(|m| done.contains(**m))
            .count();
        let run_ok = passed && pilot.vision_wd == 0;
        if idx == 0 && !pilot.checkpoints.is_empty() {
            all_cps = pilot.checkpoints;
        }
        println!(
            "[TRACK2 RUN {} (offset={offset_frames}f)] {} milestones={completed_count}/27 in_game={:.1}s wall={:.1}s wd={}",
            idx + 1,
            if run_ok { "PASS" } else { "FAIL" },
            in_game_s,
            wall_s,
            pilot.vision_wd
        );
        run_reports.push(json!({
            "run_index": idx + 1,
            "rng_offset_frames": offset_frames,
            "passed": run_ok,
            "milestones_completed": completed_count,
            "milestones_total": CANONICAL_GYM1_MILESTONES.len(),
            "in_game_60fps_s": (in_game_s * 100.0).round() / 100.0,
            "wall_clock_s": (wall_s * 100.0).round() / 100.0,
            "steps": pilot.steps,
            "battles_seen": pilot.battles_seen,
            "vision_watchdog_triggers": pilot.vision_wd,
            "gpu_infer_ms_total": (pilot.gpu_infer_ms_total * 100.0).round() / 100.0,
            "cognitive_calls": pilot.cognitive.calls,
            "cognitive_hits_live": pilot.cognitive.hits_live,
            "cognitive_hits_vulkan": pilot.cognitive.hits_vulkan,
            "cognitive_fallbacks": pilot.cognitive.fallbacks,
        }));
    }
    if !all_cps.is_empty() {
        save_checkpoints(repo, &all_cps)?;
    }
    let runs_passed = run_reports
        .iter()
        .filter(|r| r["passed"].as_bool().unwrap_or(false))
        .count();
    let all_passed = !run_reports.is_empty() && runs_passed == run_reports.len();
    let report = json!({
        "schema": "track2-speedrun/1",
        "runner": "raon-pokepilot-rust",
        "gpu_backend": models.device_label,
        "target_seconds": serde_json::Value::Null,
        "runs_passed": runs_passed,
        "runs_total": run_reports.len(),
        "all_passed": all_passed,
        "runs": run_reports,
    });
    let out_path = repo
        .join("pokemon-emerald-rust")
        .join("reports")
        .join("track2_speedrun_report.json");
    std::fs::write(&out_path, serde_json::to_string_pretty(&report)?)?;
    println!(
        "TRACK2 SUMMARY: {runs_passed}/{} PASS -> {}",
        run_reports.len(),
        out_path.display()
    );
    Ok(if all_passed { 0 } else { 1 })
}

pub fn run_live_bridge(
    url: &str,
    repo: &Path,
    max_steps: usize,
    trace_out: Option<&Path>,
    cognitive_url: Option<String>,
    vram_mode: VramMode,
    jev_preset: &str,
    rag: bool,
    raon_model_dir: Option<&Path>,
) -> Result<i32> {
    let models =
        PilotModels::load_with_opts(repo, vram_mode, raon_model_dir, jev_preset, rag, true)?;
    let client = ContinualHarnessClient::new(url, GameTitle::Emerald);
    let mut pilot = RustPilot::new_with_cognitive(&client, &models, cognitive_url);
    for _ in 0..max_steps {
        let done = pilot.completed_set().unwrap_or_default();
        pilot.step_once("live_bridge", done.len())?;
    }
    if let Some(p) = trace_out {
        let summary = json!({
            "schema": "live-bridge-trace/1",
            "runner": "raon-pokepilot-rust",
            "gpu_backend": models.device_label,
            "steps": pilot.steps,
            "vision_head_steps": pilot.vision_steps,
            "vision_watchdog_triggers": pilot.vision_wd,
            "trap_blocks": pilot.trap_blocks,
            "vision_confusion": pilot.vision_confusion,
        });
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(p, serde_json::to_string_pretty(&summary)?)?;
    }
    Ok(0)
}

#[allow(clippy::too_many_arguments)]
pub fn run_stage(
    url: &str,
    repo: &Path,
    stage_name: &str,
    load_state: Option<&str>,
    offset_frames: u32,
    target_badges: Option<u32>,
    target_champion: bool,
    save_next_state: Option<&str>,
    report_out: Option<&Path>,
    max_iters: usize,
    cognitive_url: Option<String>,
    vram_mode: VramMode,
    jev_preset: &str,
    rag: bool,
    raon_model_dir: Option<&Path>,
) -> Result<i32> {
    let use_native_jev = cognitive_url.as_ref().is_none_or(|s| s.trim().is_empty());
    let models = PilotModels::load_with_opts(
        repo,
        vram_mode,
        raon_model_dir,
        jev_preset,
        rag,
        use_native_jev,
    )?;
    let client = ContinualHarnessClient::new(url, GameTitle::Emerald);
    if let Some(st_path) = load_state.filter(|s| !s.trim().is_empty()) {
        client.load_state(st_path)?;
        std::thread::sleep(std::time::Duration::from_millis(400));
        if offset_frames > 0 {
            std::thread::sleep(std::time::Duration::from_millis(
                (offset_frames as u64 * 1000) / 80,
            ));
        }
    }
    let mut pilot = RustPilot::new_with_cognitive(&client, &models, cognitive_url);
    pilot.total_gba_frames += offset_frames as u64;
    let t0 = Instant::now();
    let mut cleared = false;
    let mut saved_next: Option<String> = None;
    pilot.stop_badges = target_badges;
    pilot.stop_champion = target_champion;

    // The milestone endpoint rebuilds the whole game state, which every step reads anyway,
    // and the server refreshes the list once a second at most.
    let mut milestones = 0usize;
    let mut polled: Option<Instant> = None;
    let mut iterations = 0usize;
    for _ in 0..max_iters {
        iterations += 1;
        if polled.is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(1050)) {
            if let Ok(done) = pilot.completed_set() {
                milestones = done.len();
            }
            polled = Some(Instant::now());
        }
        pilot.step_once(stage_name, milestones)?;
        let is_done = (target_champion && pilot.last_is_champion)
            || target_badges.is_some_and(|tb| pilot.last_seen_badges >= tb);
        if is_done {
            cleared = true;
            if let Some(sp) = save_next_state.filter(|s| !s.trim().is_empty()) {
                client.save_state(sp)?;
                saved_next = Some(sp.to_string());
            }
            break;
        }
    }

    let wall_s = t0.elapsed().as_secs_f64();
    let in_game_s = pilot.total_gba_frames as f64 / 60.0;
    let passed = cleared && pilot.vision_wd == 0;
    println!("[PERF {stage_name}] wall={wall_s:.1}s {}", pp_bridge::perf::summary());
    println!(
        "[STAGE {stage_name} (offset={offset_frames}f)] {} badges={} champion={} steps={} in_game={:.1}s wall={:.1}s cog={} wd={} iters={iterations}/{max_iters}",
        if passed { "PASS" } else { "FAIL" },
        pilot.last_seen_badges,
        pilot.last_is_champion,
        pilot.steps,
        in_game_s,
        wall_s,
        pilot.cognitive.calls,
        pilot.vision_wd
    );
    if let Some(out_path) = report_out {
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let report = json!({
            "schema": "stage-run/1",
            "stage": stage_name,
            "passed": passed,
            "offset_frames": offset_frames,
            "steps": pilot.steps,
            "iterations": iterations,
            "max_iters": max_iters,
            "in_game_60fps_s": (in_game_s * 100.0).round() / 100.0,
            "wall_clock_s": (wall_s * 100.0).round() / 100.0,
            "badges": pilot.last_seen_badges,
            "is_champion": pilot.last_is_champion,
            "battles_seen": pilot.battles_seen,
            "cognitive_calls": pilot.cognitive.calls,
            "cognitive_hits_live": pilot.cognitive.hits_live,
            "cognitive_hits_vulkan": pilot.cognitive.hits_vulkan,
            "cognitive_fallbacks": pilot.cognitive.fallbacks,
            "vision_watchdog_triggers": pilot.vision_wd,
            "saved_next_state": saved_next,
        });
        std::fs::write(out_path, serde_json::to_string_pretty(&report)?)?;
    }
    Ok(if passed { 0 } else { 1 })
}

pub fn run_jev_verify(
    repo: &Path,
    vram_mode: VramMode,
    jev_preset: &str,
    raon_model_dir: Option<&Path>,
    limit: usize,
) -> Result<i32> {
    let models =
        PilotModels::load_with_opts(repo, vram_mode, raon_model_dir, jev_preset, false, true)?;
    let rgb = vec![120u8; 240 * 160 * 3];
    let t0 = Instant::now();
    for _ in 0..10 {
        let vis = models.eval_frame(&rgb, 240, 160)?;
        let _ = models.decide_action(
            "<obs> game=Pokemon Emerald [RULESET=GEN3] screen_key=field_overworld </obs>",
            Polarity::Move,
            &vis.pooled_768,
            &vis.arena_768,
        )?;
        let _ = models.decide_action(
            "<obs> game=Pokemon Emerald [RULESET=GEN3] screen_key=field_overworld </obs>",
            Polarity::Battle,
            &vis.pooled_768,
            &vis.arena_768,
        )?;
    }
    let aux_ms = t0.elapsed().as_secs_f64() * 1000.0 / 10.0;
    println!(
        "AUX (Vision+2xReflex) mean_step_latency={aux_ms:.2} ms (mode={:?})",
        models.vram_mode
    );
    let Some(ref je) = models.native_jev else {
        anyhow::bail!("RaonVulkanJevEngine not loaded");
    };
    let (ok, tot, mean_ms) = je.verify_dataset(repo, limit)?;
    println!("JEV_VERIFY DONE: {ok}/{tot} mean={mean_ms:.1} ms");
    Ok(if ok * 10 >= tot * 7 { 0 } else { 1 })
}

pub fn run_jev_extract(
    repo: &Path,
    vram_mode: VramMode,
    jev_preset: &str,
    raon_model_dir: Option<&Path>,
) -> Result<i32> {
    let models =
        PilotModels::load_with_opts(repo, vram_mode, raon_model_dir, jev_preset, false, true)?;
    let Some(ref je) = models.native_jev else {
        anyhow::bail!("RaonVulkanJevEngine not loaded");
    };
    let (nq, no) = je.extract_dataset_cache(repo)?;
    println!("JEV_EXTRACT DONE: queries={nq} opts={no}");
    Ok(0)
}

fn send_http_json(stream: &mut std::net::TcpStream, status: &str, body: &Value) {
    use std::io::Write;
    let payload = body.to_string();
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(payload.as_bytes());
    let _ = stream.flush();
}

pub fn run_jev_serve(
    repo: &Path,
    port: u16,
    vram_mode: VramMode,
    jev_preset: &str,
    rag: bool,
    raon_model_dir: Option<&Path>,
) -> Result<i32> {
    use std::io::Read;
    let _ = vram_mode;
    let default_raon = std::path::PathBuf::from(r"C:\Users\lp\.cache\raon-1-nano-local");
    let model_dir = raon_model_dir.unwrap_or(default_raon.as_path());
    let je = RaonVulkanJevEngine::load(repo, model_dir, jev_preset, rag)?;
    let addr = format!("127.0.0.1:{port}");
    let listener = std::net::TcpListener::bind(&addr).with_context(|| format!("bind {addr}"))?;
    println!(
        "[JEV_SERVE] listening on http://{addr} dev={} weights_vram_mb={:.1}",
        je.device_desc, je.weights_vram_mb
    );
    let mut served = 0usize;
    for conn in listener.incoming() {
        let Ok(mut stream) = conn else { continue };
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
        let mut buf: Vec<u8> = Vec::with_capacity(4096);
        let mut tmp = [0u8; 2048];
        let mut hdr_end = None;
        loop {
            match stream.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        hdr_end = Some(pos);
                        break;
                    }
                    if buf.len() > 262_144 {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let Some(pos) = hdr_end else {
            send_http_json(
                &mut stream,
                "400 Bad Request",
                &json!({"error": "incomplete headers"}),
            );
            continue;
        };
        let (req_line, content_len) = {
            let hdr_str = String::from_utf8_lossy(&buf[..pos]);
            let mut lines = hdr_str.lines();
            let req = lines.next().unwrap_or("").to_string();
            let mut clen = 0usize;
            for line in lines {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        clen = v.trim().parse::<usize>().unwrap_or(0);
                    }
                }
            }
            (req, clen)
        };
        let body_start = pos + 4;
        while buf.len() < body_start + content_len {
            match stream.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.extend_from_slice(&tmp[..n]);
                    if buf.len() > 1_048_576 {
                        break;
                    }
                }
            }
        }
        if req_line.starts_with("GET /health") {
            send_http_json(
                &mut stream,
                "200 OK",
                &json!({
                    "status": "ok",
                    "device": je.device_desc,
                    "weights_vram_mb": je.weights_vram_mb,
                    "served": served,
                }),
            );
            continue;
        }
        if !req_line.starts_with("POST /plan") {
            send_http_json(
                &mut stream,
                "404 Not Found",
                &json!({"error": "unknown route"}),
            );
            continue;
        }
        let body_slice = &buf[body_start..buf.len().min(body_start + content_len)];
        let Ok(req_json) = serde_json::from_slice::<Value>(body_slice) else {
            send_http_json(
                &mut stream,
                "400 Bad Request",
                &json!({"error": "invalid json"}),
            );
            continue;
        };
        let task = req_json["task"]
            .as_str()
            .unwrap_or("Select next macro subgoal");
        let facts = &req_json["facts"];
        let options: Vec<String> = req_json["options"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let disc: HashSet<String> = req_json["discovered_maps"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        match je.score_pointer(task, facts, &options, &disc) {
            Ok(res) => {
                served += 1;
                send_http_json(
                    &mut stream,
                    "200 OK",
                    &json!({
                        "selected_option": res.selected_option,
                        "selected_idx": res.selected_idx,
                        "confidence": res.confidence,
                        "scores": res.probs,
                        "elapsed_ms": res.elapsed_ms,
                    }),
                );
            }
            Err(e) => {
                send_http_json(
                    &mut stream,
                    "500 Internal Server Error",
                    &json!({"error": format!("{e:#}")}),
                );
            }
        }
    }
    Ok(0)
}

#[cfg(test)]
mod battle_tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn layout_vis(
        proto_name: &str,
        screen_family: &'static str,
        bottom_arena_family: &'static str,
        score: f32,
        mean_luma: f32,
        bottom_white_frac: f32,
        bottom_left_luma: f32,
        bottom_right_luma: f32,
        upper_right_white_frac: f32,
        upper_text_frac: f32,
    ) -> VisionEval {
        VisionEval {
            proto_id: 0,
            proto_name: proto_name.to_string(),
            screen_family,
            bottom_arena_family,
            score,
            margin: 0.0,
            surprisal_z: 0.0,
            pooled_768: vec![],
            arena_768: vec![],
            watchdog_triggered: false,
            is_trap: false,
            surface_sig: 0,
            mean_luma,
            center_luma: mean_luma,
            bottom_left_luma,
            bottom_right_luma,
            bottom_white_frac,
            bottom_left_cool_frac: 0.0,
            upper_right_white_frac,
            upper_text_frac,
        }
    }

    #[test]
    fn potion_target_grows_only_after_a_lost_match() {
        assert_eq!(RustPilot::potion_target(2, 90_000, false), 2);
        assert_eq!(RustPilot::potion_target(2, 1_200, true), 2);
        assert_eq!(RustPilot::potion_target(3, 18_000, true), 12);
        assert_eq!(RustPilot::potion_target(3, 90_000, true), 20);
    }

    #[test]
    fn arena_stab_move_beats_non_stab_when_foe_unknown() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        let st = json!({
            "player": {
                "party": [{
                    "species_name": "Grovyle",
                    "current_hp": 40,
                    "max_hp": 46,
                    "moves": ["PURSUIT", "LEER", "ABSORB", "QUICK_ATTACK"],
                    "move_pp": [14, 30, 20, 30]
                }]
            }
        });
        assert_eq!(best_move_slot(&st, &dex, 0, true, None), 2);
    }

    #[test]
    fn best_move_slot_rotates_away_from_stale_blocked_slot() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        let st = json!({
            "player": {
                "party": [{
                    "species_name": "Swampert",
                    "current_hp": 200,
                    "max_hp": 200,
                    "moves": ["SURF", "EARTHQUAKE", "ICE_BEAM", "CRUNCH"],
                    "move_pp": [15, 10, 10, 15]
                }]
            }
        });
        let first = best_move_slot(&st, &dex, 0, true, None);
        let rotated = best_move_slot(&st, &dex, 1, true, Some(first));
        assert_ne!(
            rotated, first,
            "blocked slot {first} must rotate to another valid attacking move"
        );
    }

    #[test]
    fn double_battle_does_not_pick_ally_hitting_spread_move() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        let mut st = json!({
            "player": {
                "party": [{
                    "species_name": "Swampert",
                    "current_hp": 200,
                    "max_hp": 200,
                    "moves": ["SURF", "EARTHQUAKE", "ICE_BEAM", "CRUNCH"],
                    "move_pp": [15, 10, 10, 15]
                }]
            }
        });
        st["game"] = json!({"battle_info": {"is_double_battle": true}});
        let pick = best_move_slot(&st, &dex, 0, true, None);
        assert_ne!(
            pick, 1,
            "Earthquake hits the ally in a double battle and must not be chosen"
        );
    }

    #[test]
    fn capture_guard_allows_dewford_spotlight_blocks_black_fade() {
        assert!(capture_guard_blocks(0.0, 0.0));
        assert!(capture_guard_blocks(0.015, 0.02));
        // Real live Dewford Gym frame measured mean_luma=0.0172 while player center spotlight is bright
        assert!(!capture_guard_blocks(0.0172, 0.12));
    }

    #[test]
    fn capture_guard_is_exempt_only_when_ram_location_matches_cached_map() {
        assert!(RustPilot::capture_guard_active_world_exempt(
            0.015,
            0.02,
            "MAP_A",
            Some("MAP_A")
        ));
        assert!(!RustPilot::capture_guard_active_world_exempt(
            0.015,
            0.02,
            "MAP_A",
            Some("MAP_B")
        ));
        assert!(!RustPilot::capture_guard_active_world_exempt(
            0.015,
            0.02,
            "",
            Some("MAP_A")
        ));
        assert!(!RustPilot::capture_guard_active_world_exempt(
            0.5,
            0.5,
            "MAP_A",
            Some("MAP_A")
        ));
    }

    #[test]
    fn party_stats_uses_whole_party_hp_when_lead_fainted() {
        let single = json!({
            "player": {"party": [{"species_name": "Mudkip", "level": 12, "current_hp": 18, "max_hp": 36}]}
        });
        let (n1, lv1, r1, s1) = RustPilot::party_stats(&single);
        assert_eq!((n1, lv1, s1.as_str()), (1, 12, "Mudkip"));
        assert!((r1 - 0.5).abs() < 1e-4);

        let multi = json!({
            "player": {
                "party": [
                    {"species_name": "Blaziken", "level": 66, "current_hp": 0, "max_hp": 200},
                    {"species_name": "Swampert", "level": 65, "current_hp": 200, "max_hp": 200},
                    {"species_name": "Gardevoir", "level": 64, "current_hp": 100, "max_hp": 200}
                ]
            }
        });
        let (n2, lv2, r2, s2) = RustPilot::party_stats(&multi);
        assert_eq!((n2, lv2, s2.as_str()), (3, 65, "Swampert"));
        assert!((r2 - 0.5).abs() < 1e-4);
    }

    #[test]
    fn party_heal_targets_detects_fainted_and_lowest_alive_and_active_battler() {
        let st = json!({
            "player": {
                "party": [
                    {"species_name": "Blaziken", "level": 66, "current_hp": 0, "max_hp": 200},
                    {"species_name": "Swampert", "level": 65, "current_hp": 180, "max_hp": 200},
                    {"species_name": "Gardevoir", "level": 64, "current_hp": 60, "max_hp": 200}
                ]
            },
            "game": {
                "battle_info": {
                    "player_pokemon": {"current_hp": 40, "max_hp": 200}
                }
            }
        });
        let (active_r, lowest_r, fainted_idx, lowest_idx) = RustPilot::party_heal_targets(&st);
        assert!((active_r - 0.2).abs() < 1e-4);
        assert!((lowest_r - 0.3).abs() < 1e-4);
        assert_eq!(fainted_idx, Some(0));
        assert_eq!(lowest_idx, Some(2));
    }

    #[test]
    fn party_heal_targets_ignores_fainted_stale_battle_info() {
        let st = json!({
            "player": {
                "party": [
                    {"species_name": "Blaziken", "level": 67, "current_hp": 0, "max_hp": 200},
                    {"species_name": "Swampert", "level": 67, "current_hp": 0, "max_hp": 200},
                    {"species_name": "Manectric", "level": 64, "current_hp": 191, "max_hp": 191}
                ]
            },
            "game": {
                "battle_info": {
                    "player_pokemon": {"current_hp": 0, "max_hp": 200}
                }
            }
        });
        let (active_r, lowest_r, fainted_idx, lowest_idx) = RustPilot::party_heal_targets(&st);
        assert!((active_r - 1.0).abs() < 1e-4);
        assert!((lowest_r - 1.0).abs() < 1e-4);
        assert_eq!(fainted_idx, Some(0));
        assert_eq!(lowest_idx, None);
    }

    #[test]
    fn start_menu_bag_downs_learns_offset_and_uses_remembered_cursor() {
        assert_eq!(RustPilot::start_menu_bag_downs(false, None, 0), 2);
        assert_eq!(RustPilot::start_menu_bag_downs(false, None, 1), 1);
        assert_eq!(RustPilot::start_menu_bag_downs(false, None, 2), 3);
        assert_eq!(RustPilot::start_menu_bag_downs(false, Some(1), 0), 1);
        assert_eq!(RustPilot::start_menu_bag_downs(true, Some(1), 0), 0);
        assert_eq!(RustPilot::start_menu_bag_downs(true, Some(2), 1), 2);
    }

    #[test]
    fn warp_ui_evidence_requires_ram_dialog_text() {
        assert!(!RustPilot::has_hard_dialog_evidence(
            &json!({"game": {"dialog_text": ""}})
        ));
        assert!(!RustPilot::has_hard_dialog_evidence(&json!({"game": {}})));
        assert!(RustPilot::has_hard_dialog_evidence(
            &json!({"game": {"dialog_text": "NURSE: Shall we heal your Pokemon?"}})
        ));
    }

    #[test]
    fn vision_battle_helper_distinguishes_overworld_bag_from_battle() {
        let mk_v =
            |screen_family: &'static str, proto_name: &str, wf: f32, bl: f32, br: f32| VisionEval {
                proto_id: 0,
                proto_name: proto_name.to_string(),
                screen_family,
                bottom_arena_family: screen_family,
                score: 0.9,
                margin: 0.2,
                surprisal_z: 0.0,
                pooled_768: vec![],
                arena_768: vec![],
                watchdog_triggered: false,
                is_trap: false,
                surface_sig: 0,
                mean_luma: 0.5,
                center_luma: 0.5,
                bottom_left_luma: bl,
                bottom_right_luma: br,
                bottom_white_frac: wf,
                bottom_left_cool_frac: 0.0,
                upper_right_white_frac: 0.0,
                upper_text_frac: 0.0,
            };
        assert!(RustPilot::is_vision_battle(&mk_v(
            "battle_root",
            "battle_fight",
            0.0,
            0.2,
            0.8
        )));
        assert!(RustPilot::is_vision_battle(&mk_v(
            "battle_moves",
            "battle_move_super_eff",
            0.0,
            0.8,
            0.8
        )));
        assert!(!RustPilot::is_vision_battle(&mk_v(
            "bag_menu",
            "battle_bag_heal",
            0.0,
            0.2,
            0.2
        )));
        assert!(RustPilot::is_vision_dialog(
            &json!({}),
            &mk_v("dialog", "dialog_advance_a", 0.65, 0.85, 0.85)
        ));
    }

    #[test]
    fn door_prompt_is_accepted_only_right_after_pressing_the_door() {
        assert!(!RustPilot::door_prompt_needs_yes(10, None));
        assert!(RustPilot::door_prompt_needs_yes(559, Some(555 + DOOR_PROMPT_STEPS)));
        assert!(!RustPilot::door_prompt_needs_yes(600, Some(555 + DOOR_PROMPT_STEPS)));
    }

    #[test]
    fn door_is_not_judged_while_its_text_box_is_up() {
        assert!(RustPilot::door_keeps_waiting(false, 1));
        assert!(RustPilot::door_keeps_waiting(false, 2));
        assert!(!RustPilot::door_keeps_waiting(false, 3));
        assert!(RustPilot::door_keeps_waiting(true, 50));
    }

    #[test]
    fn revive_is_for_the_last_mon_standing() {
        assert!(RustPilot::battle_revive_allowed(1, 3, 0.9, 0, false));
        assert!(!RustPilot::battle_revive_allowed(2, 2, 0.9, 0, false));
        assert!(!RustPilot::battle_revive_allowed(1, 0, 0.9, 0, false));
        assert!(!RustPilot::battle_revive_allowed(1, 3, 0.3, 0, false));
        assert!(!RustPilot::battle_revive_allowed(1, 3, 0.9, 0, true));
        let st = json!({"player": {"party": [
            {"current_hp": 20}, {"current_hp": 0}, {"current_hp": 0}
        ]}});
        assert_eq!(RustPilot::party_alive_fainted(&st), (1, 2, Some(1)));
    }

    #[test]
    fn battle_heal_needs_a_move_in_between() {
        assert!(RustPilot::battle_heal_allowed(0.34, 0, false));
        // Hit for two thirds of full HP every turn: the second item is refused
        // even when a false battle end has reset the counter.
        assert!(!RustPilot::battle_heal_allowed(0.34, 0, true));
        assert!(!RustPilot::battle_heal_allowed(0.34, 4, false));
        assert!(!RustPilot::battle_heal_allowed(0.80, 0, false));
    }

    #[test]
    fn proto_family_maps_battle_bag_heal_to_bag_menu() {
        assert_eq!(PilotModels::proto_family("battle_bag_heal"), "bag_menu");
        assert_eq!(PilotModels::proto_family("bag_use_potion"), "bag_menu");
        assert_eq!(PilotModels::proto_family("battle_fight"), "battle_root");
    }

    #[test]
    fn an_arrival_is_over_when_the_game_gives_the_controls_back() {
        // Known from the game: neither a missed fade nor a still picture matters.
        assert!(!RustPilot::arrival_over(Some(true), 0, true, 9));
        assert!(!RustPilot::arrival_over(Some(false), 1, true, 9));
        assert!(RustPilot::arrival_over(Some(false), 2, false, 1));
        // An older server does not say: judged by the picture as before.
        assert!(!RustPilot::arrival_over(None, 0, false, 5));
        assert!(RustPilot::arrival_over(None, 0, false, 6));
        assert_eq!(RustPilot::controls_locked(&json!({"game": {}})), None);
        assert_eq!(
            RustPilot::controls_locked(&json!({"game": {"controls_locked": true}})),
            Some(true)
        );
    }

    #[test]
    fn warp_settle_done_waits_for_dark_fade_and_post_arrival_stability() {
        assert!(!RustPilot::warp_settle_done(false, 1));
        assert!(!RustPilot::warp_settle_done(false, 5));
        assert!(RustPilot::warp_settle_done(false, 6));
        assert!(!RustPilot::warp_settle_done(true, 0));
        assert!(!RustPilot::warp_settle_done(true, 1));
        assert!(RustPilot::warp_settle_done(true, 2));
    }

    #[test]
    fn bag_heal_retry_cooldown_scans_all_start_slots_then_backs_off() {
        for streak in 1..=6 {
            assert_eq!(RustPilot::bag_heal_retry_cooldown(streak), 2);
        }
        assert_eq!(RustPilot::bag_heal_retry_cooldown(7), 120);
        assert_eq!(RustPilot::bag_heal_retry_cooldown(8), 120);
    }

    #[test]
    fn is_map_pos_out_of_bounds_allows_in_bounds_vertical_drop() {
        let row = vec!['.'; 15];
        let mut m = LiveMapData {
            location: "TEST".to_string(),
            map_key: "TEST".to_string(),
            player: (10, 6),
            grid: vec![row; 21],
            width: 15,
            height: 21,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        assert!(!RustPilot::is_map_pos_out_of_bounds(&m));
        m.player = (-1, 6);
        assert!(RustPilot::is_map_pos_out_of_bounds(&m));
        m.player = (15, 6);
        assert!(RustPilot::is_map_pos_out_of_bounds(&m));
    }

    #[test]
    fn advance_indoor_memory_state_tracks_truth_and_handles_interrupts_and_jumps() {
        let mut mem_map = String::new();
        let mut last_xy = None;
        let mut prev_act = 'n';
        let mut hist = VecDeque::from(['n', 'n', 'n']);
        let mut visits = HashMap::new();
        let mut recent = Vec::new();

        // Enter room at (8, 12)
        let r0 = RustPilot::advance_indoor_memory_state(
            &mut mem_map,
            &mut last_xy,
            &mut prev_act,
            &mut hist,
            &mut visits,
            &mut recent,
            "GYM",
            (8, 12),
            Button::Up,
        );
        assert_eq!(r0, ('n', 0, "nnn".to_string()));

        // Multi-step batch Up*2 from (8, 12) to (8, 10) commits both steps cleanly
        let r1 = RustPilot::advance_indoor_memory_state(
            &mut mem_map,
            &mut last_xy,
            &mut prev_act,
            &mut hist,
            &mut visits,
            &mut recent,
            "GYM",
            (8, 10),
            Button::Up,
        );
        assert_eq!(r1, ('u', 0, "nuu".to_string()));
        assert_eq!(visits.get(&(8, 12)), Some(&1));
        assert_eq!(visits.get(&(8, 11)), Some(&1));

        // Step to (8, 9)
        let r2 = RustPilot::advance_indoor_memory_state(
            &mut mem_map,
            &mut last_xy,
            &mut prev_act,
            &mut hist,
            &mut visits,
            &mut recent,
            "GYM",
            (8, 9),
            Button::Up,
        );
        assert_eq!(r2, ('u', 0, "uuu".to_string()));

        // Interrupted step (battle/bump keeps position at (8, 9)): must NOT alter vc/prev/h3
        recent.push(("GYM".into(), (8, 9), Button::Down));
        let r_same = RustPilot::advance_indoor_memory_state(
            &mut mem_map,
            &mut last_xy,
            &mut prev_act,
            &mut hist,
            &mut visits,
            &mut recent,
            "GYM",
            (8, 9),
            Button::Down,
        );
        assert_eq!(r_same, ('u', 0, "uuu".to_string()));

        // Intra-map teleport jump |dx|+|dy| >= 4 resets visits, prev, h3, and recent
        let r_jump = RustPilot::advance_indoor_memory_state(
            &mut mem_map,
            &mut last_xy,
            &mut prev_act,
            &mut hist,
            &mut visits,
            &mut recent,
            "GYM",
            (8, 18),
            Button::Down,
        );
        assert_eq!(r_jump, ('n', 0, "nnn".to_string()));
        assert!(visits.is_empty());
        assert!(recent.is_empty());
    }

    #[test]
    fn effective_screen_family_rejects_battle_ui_outside_battle() {
        assert_eq!(
            RustPilot::effective_screen_family(false, false, "battle_root", false, false, 1),
            "field_overworld"
        );
        assert_eq!(
            RustPilot::effective_screen_family(false, true, "battle_moves", false, false, 1),
            "field_overworld"
        );
        assert_eq!(
            RustPilot::effective_screen_family(false, false, "battle_root", true, false, 0),
            "dialog"
        );
        assert_eq!(
            RustPilot::effective_screen_family(false, false, "battle_moves", false, true, 1),
            "dialog"
        );
        // Empty-party bright-floor false positives must not become dialog.
        assert_eq!(
            RustPilot::effective_screen_family(false, false, "battle_moves", false, true, 0),
            "field_overworld"
        );
        assert_eq!(
            RustPilot::effective_screen_family(true, false, "field_overworld", false, false, 1),
            "battle_root"
        );
        assert_eq!(
            RustPilot::effective_screen_family(true, true, "battle_root", false, false, 1),
            "battle_moves"
        );
        assert_eq!(
            RustPilot::effective_screen_family(false, false, "shop_modal", false, false, 1),
            "shop_modal_4depth"
        );
    }

    #[test]
    fn vis_in_battle_hysteresis_rejects_single_frame_glitch_and_self_heals() {
        let mk_v =
            |screen_family: &'static str, score: f32, margin: f32, mean_luma: f32| VisionEval {
                proto_id: 0,
                proto_name: screen_family.to_string(),
                screen_family,
                bottom_arena_family: screen_family,
                score,
                margin,
                surprisal_z: 2.0,
                pooled_768: vec![],
                arena_768: vec![],
                watchdog_triggered: false,
                is_trap: false,
                surface_sig: 0,
                mean_luma,
                center_luma: mean_luma,
                bottom_left_luma: 0.5,
                bottom_right_luma: 0.5,
                bottom_white_frac: 0.0,
                bottom_left_cool_frac: 0.0,
                upper_right_white_frac: 0.0,
                upper_text_frac: 0.0,
            };
        let mut in_bat = false;
        let mut bat_s = 0u8;
        let mut ow_s = 0u8;
        let mut nb_s = 0u8;

        // (a) Single ambiguous battle_moves frame must NOT latch battle mode
        let (ent, ex) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_moves", 0.72, 0.06, 0.55),
            false,
            false,
            false,
            false,
        );
        assert!(!in_bat && !ent && !ex);
        assert_eq!(bat_s, 1);

        // Next frame is clear overworld: streak resets
        let _ = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("field_overworld", 0.85, 0.25, 0.55),
            true,
            false,
            false,
            false,
        );
        assert!(!in_bat);
        assert_eq!(bat_s, 0);

        // (b) 2 consecutive battle_moves frames enter battle
        let _ = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_moves", 0.72, 0.06, 0.55),
            false,
            false,
            false,
            false,
        );
        let (ent2, _) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_moves", 0.74, 0.08, 0.55),
            false,
            false,
            false,
            false,
        );
        assert!(in_bat && ent2);

        // (c) Strong clear overworld exits immediately
        let (_, ex_ow) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("field_overworld", 0.80, 0.20, 0.55),
            true,
            false,
            false,
            false,
        );
        assert!(!in_bat && ex_ow);

        // Strong battle_root enters in 1 frame
        let (ent_r, _) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_root", 0.80, 0.20, 0.55),
            false,
            false,
            false,
            false,
        );
        assert!(in_bat && ent_r);

        // (d) 6 consecutive non-battle non-black dialog frames self-heal and exit
        for step in 0..5 {
            let (_, ex_d) = RustPilot::step_vis_in_battle(
                &mut in_bat,
                &mut bat_s,
                &mut ow_s,
                &mut nb_s,
                1,
                &mk_v("dialog", 0.75, 0.15, 0.55),
                false,
                false,
                false,
                false,
            );
            assert!(
                in_bat && !ex_d,
                "unexpected early exit on dialog step {step}"
            );
        }
        let (_, ex_d6) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("dialog", 0.75, 0.15, 0.55),
            false,
            false,
            false,
            false,
        );
        assert!(!in_bat && ex_d6);
    }

    #[test]
    fn battle_anchor_prevents_false_exit_after_wild_encounter_step_and_exits_on_subsequent_move() {
        let mk_v = |screen_family: &'static str, score: f32, margin: f32| VisionEval {
            proto_id: 0,
            proto_name: screen_family.to_string(),
            screen_family,
            bottom_arena_family: screen_family,
            score,
            margin,
            surprisal_z: 2.0,
            pooled_768: vec![],
            arena_768: vec![],
            watchdog_triggered: false,
            is_trap: false,
            surface_sig: 0,
            mean_luma: 0.45,
            center_luma: 0.45,
            bottom_left_luma: 0.5,
            bottom_right_luma: 0.5,
            bottom_white_frac: 0.5,
            bottom_left_cool_frac: 0.0,
            upper_right_white_frac: 0.0,
            upper_text_frac: 0.0,
        };
        let mut in_bat = false;
        let mut bat_s = 0u8;
        let mut ow_s = 0u8;
        let mut nb_s = 0u8;
        let mut anchor_xy: Option<(i32, i32)> = None;
        let mut anchor_loc: Option<String> = None;

        // Pre-battle move left last_pos at (12, 16), wild encounter triggers at (12, 18):
        // before entering battle, anchor is None -> (false, false).
        let (pc0, lc0) = RustPilot::battle_anchor_moved(
            anchor_xy,
            anchor_loc.as_deref(),
            Some((12, 18)),
            "GRANITECAVEB1F",
        );
        assert!((pc0, lc0) == (false, false));
        let (ent, ex) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_root", 0.99, 0.25),
            false,
            pc0,
            lc0,
            false,
        );
        assert!(ent && !ex && in_bat);
        anchor_xy = Some((12, 18));
        anchor_loc = Some("GRANITECAVEB1F".to_string());

        // Subsequent battle_root and battle_moves frames on (12, 18) must NOT false-exit.
        for fam in ["battle_root", "battle_moves", "battle_root"] {
            let (pc, lc) = RustPilot::battle_anchor_moved(
                anchor_xy,
                anchor_loc.as_deref(),
                Some((12, 18)),
                "GRANITECAVEB1F",
            );
            assert_eq!((pc, lc), (false, false));
            let (_, exited) = RustPilot::step_vis_in_battle(
                &mut in_bat,
                &mut bat_s,
                &mut ow_s,
                &mut nb_s,
                1,
                &mk_v(fam, 0.95, 0.20),
                false,
                pc,
                lc,
                false,
            );
            assert!(
                in_bat && !exited,
                "must stay in battle at anchor tile during {fam}"
            );
        }

        // Subsequent real movement to (12, 17) triggers exit cleanly and clears anchors.
        let (pc_m, lc_m) = RustPilot::battle_anchor_moved(
            anchor_xy,
            anchor_loc.as_deref(),
            Some((12, 17)),
            "GRANITECAVEB1F",
        );
        assert_eq!((pc_m, lc_m), (true, false));
        let (_, ex_m) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_root", 0.80, 0.15),
            false,
            pc_m,
            lc_m,
            false,
        );
        assert!(!in_bat && ex_m);
        anchor_xy = None;
        anchor_loc = None;
        assert!(anchor_xy.is_none() && anchor_loc.is_none());

        // Map warp clears false battle state too.
        let (ent2, _) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_root", 0.99, 0.25),
            false,
            false,
            false,
            false,
        );
        assert!(ent2 && in_bat);
        anchor_xy = Some((12, 18));
        anchor_loc = Some("GRANITECAVEB1F".to_string());
        let (pc_w, lc_w) = RustPilot::battle_anchor_moved(
            anchor_xy,
            anchor_loc.as_deref(),
            Some((7, 8)),
            "DEWFORDTOWNPOKEMONCENTER1F",
        );
        assert_eq!((pc_w, lc_w), (true, true));
        let (_, ex_w) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_root", 0.80, 0.15),
            false,
            pc_w,
            lc_w,
            false,
        );
        assert!(!in_bat && ex_w);
    }

    #[test]
    fn a_battle_is_not_over_while_the_game_says_it_runs() {
        let field = |score: f32, margin: f32| VisionEval {
            proto_id: 0,
            proto_name: "field_path_progress".to_string(),
            screen_family: "field_overworld",
            bottom_arena_family: "field_overworld",
            score,
            margin,
            surprisal_z: 2.0,
            pooled_768: vec![],
            arena_768: vec![],
            watchdog_triggered: false,
            is_trap: false,
            surface_sig: 0,
            mean_luma: 0.55,
            center_luma: 0.55,
            bottom_left_luma: 0.72,
            bottom_right_luma: 0.64,
            bottom_white_frac: 0.01,
            bottom_left_cool_frac: 0.01,
            upper_right_white_frac: 0.0,
            upper_text_frac: 0.0,
        };
        let (mut in_bat, mut bat_s, mut ow_s, mut nb_s) = (true, 0u8, 0u8, 0u8);
        // An animation that looks like the field, even with full confidence.
        for _ in 0..40 {
            let (_, ex) = RustPilot::step_vis_in_battle(
                &mut in_bat, &mut bat_s, &mut ow_s, &mut nb_s, 4, &field(0.97, 0.78), true, true,
                false, true,
            );
            assert!(in_bat && !ex);
        }
        // The flag drops: the same frame now ends the battle at once.
        let (_, ex) = RustPilot::step_vis_in_battle(
            &mut in_bat, &mut bat_s, &mut ow_s, &mut nb_s, 4, &field(0.97, 0.78), true, false,
            false, false,
        );
        assert!(!in_bat && ex);
        // A flag that never drops does not trap the pilot forever.
        in_bat = true;
        let mut left_after = None;
        for i in 0..255 {
            let (_, ex) = RustPilot::step_vis_in_battle(
                &mut in_bat, &mut bat_s, &mut ow_s, &mut nb_s, 4, &field(0.97, 0.78), true, false,
                false, true,
            );
            if ex {
                left_after = Some(i);
                break;
            }
        }
        assert_eq!(left_after, Some(199));
    }

    #[test]
    fn restocking_counts_what_is_in_the_bag() {
        // Every loss of the failed League run, as (potions left, money after it).
        let buys = |have, money| {
            let n = RustPilot::restock_amount(have, money);
            if n >= RustPilot::RESTOCK_MIN { n } else { 0 }
        };
        assert_eq!(buys(14, 57_900), 6);
        assert_eq!(buys(14, 36_600), 6);
        assert_eq!(buys(0, 28_700), 19);
        assert_eq!(buys(9, 12_750), 8);
        assert_eq!(buys(1, 16_775), 11);
        assert_eq!(buys(17, 57_900), 0, "three more are not worth the way");
        assert_eq!(buys(30, 57_900), 0);
        assert_eq!(buys(1, 3_344), 0);
    }

    #[test]
    fn in_a_double_battle_the_partner_is_asked_second() {
        let mon = |name: &str, hp: u32, mv: &str, pp: u32| {
            json!({"species": name, "current_hp": hp, "max_hp": 200,
                   "moves": [mv, "NONE", "NONE", "NONE"], "move_pp": [pp, 0, 0, 0]})
        };
        let st = |double: bool, phase: u32, partner_hp: u32| {
            json!({"player": {"party": []}, "game": {"battle_info": {
                "is_double_battle": double, "battle_phase": phase,
                "player_pokemon": mon("Swampert", 200, "SURF", 9),
                "partner_pokemon": mon("Gardevoir", partner_hp, "PSYCHIC", 8)}}})
        };
        let who = |s: &Value| battler_name(active_battler(s).unwrap()).to_string();
        assert_eq!(who(&st(true, 2, 150)), "Swampert");
        assert_eq!(who(&st(true, 5, 150)), "Gardevoir");
        assert_eq!(who(&st(true, 5, 0)), "Swampert", "the partner is down");
        assert_eq!(who(&st(false, 5, 150)), "Swampert", "single battle");
    }

    #[test]
    fn a_talk_is_not_mistaken_for_a_menu() {
        assert!(RustPilot::talk_outranks_menu_label(1, "field_overworld", false));
        assert!(!RustPilot::talk_outranks_menu_label(0, "field_overworld", false));
        assert!(!RustPilot::talk_outranks_menu_label(1, "bag_menu", false));
        assert!(!RustPilot::talk_outranks_menu_label(1, "field_overworld", true));
    }

    #[test]
    fn doors_between_rooms_of_one_map_are_recognised() {
        assert!(RustPilot::is_same_map_door("GYM->warp:9:GYM@7,79", "GYM"));
        assert!(!RustPilot::is_same_map_door("GYM->warp:1:TOWN@4,112", "GYM"));
        assert!(!RustPilot::is_same_map_door("GYM->warp:1:OLDGYM2@4,112", "GYM"));
        assert!(!RustPilot::is_same_map_door("GYM->border:up:ROUTE", "GYM"));
    }

    #[test]
    fn a_lone_member_close_to_evolving_is_worth_training() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        let party = |v: &[(&str, u32)]| {
            json!({"player": {"party": v.iter()
                .map(|(s, l)| json!({"species_name": s, "level": l})).collect::<Vec<_>>()}})
        };
        let want = |v: &[(&str, u32)]| RustPilot::level_worth_waiting_for(&party(v), &dex);
        assert_eq!(want(&[("Torchic", 14)]), Some(16));
        assert_eq!(want(&[("Torchic", 12)]), None, "too far away");
        assert_eq!(want(&[("Combusken", 16)]), None);
        assert_eq!(want(&[("Blaziken", 67)]), None);
        assert_eq!(want(&[("Torchic", 14), ("Zigzagoon", 5)]), None);
    }

    #[test]
    fn a_status_is_cured_with_an_item_that_fits() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        let st = |status: &str, hp: u32, items: &[&str]| {
            json!({"player": {
                "party": [
                    {"current_hp": 40, "max_hp": 40, "status": "OK"},
                    {"current_hp": hp, "max_hp": 40, "status": status}
                ],
                "inventory": {"items": items.iter()
                    .map(|n| json!({"name": n, "quantity": 2})).collect::<Vec<_>>()}}})
        };
        let find = |s: Value| RustPilot::status_cure_targets(&s, &dex);
        assert_eq!(find(st("PARALYSIS", 30, &["Potion", "Full Heal"])), Some((1, 1)));
        // The name as the game state gives it, not as the item table spells it.
        assert_eq!(find(st("PARALYSIS", 30, &["Paralyze Heal"])), Some((0, 1)));
        assert_eq!(find(st("POISON", 30, &["Parlyz Heal", "Potion"])), None);
        assert_eq!(find(st("OK", 30, &["Full Heal"])), None);
        assert_eq!(find(st("BURN", 0, &["Full Heal"])), None, "fainted");
        // In a match only what keeps the member from acting is worth a turn, and the item
        // made for it goes first.
        let cure_at = |low: bool, status: &str, items: &[&str]| {
            let s = st(status, 30, items);
            let mon = s["player"]["party"][1].clone();
            RustPilot::cure_in_battle(&s, &mon, &dex, low)
        };
        let cure = |status: &str, items: &[&str]| cure_at(false, status, items);
        assert_eq!(cure_at(true, "FREEZE", &["Full Heal", "Full Restore"]), Some((1, true)));
        assert_eq!(cure_at(true, "SLEEP", &["Hyper Potion", "Full Heal"]), Some((1, false)));
        assert_eq!(cure("FREEZE", &["Hyper Potion", "Full Restore", "Full Heal"]), Some((2, false)));
        assert_eq!(cure("SLEEP", &["Hyper Potion", "Full Restore"]), Some((1, true)));
        assert_eq!(cure("FREEZE", &["Hyper Potion"]), None);
        assert_eq!(cure("POISON", &["Full Heal"]), None);
    }

    #[test]
    fn the_partner_on_the_field_is_no_reserve() {
        let mon = |name: &str, hp: u32| json!({"species_name": name, "current_hp": hp, "max_hp": 150});
        let st = |party: Value, partner: Value| {
            json!({"player": {"party": party},
                   "game": {"battle_info": {"player_pokemon": mon("Blaziken", 0), "partner_pokemon": partner}}})
        };
        let (down, left) = (mon("Swampert", 0), mon("Swampert", 80));
        let duo = |third: &Value| json!([mon("Blaziken", 0), mon("Gardevoir", 115), third]);
        assert!(!someone_in_reserve(&st(duo(&down), mon("Gardevoir", 115))));
        assert!(someone_in_reserve(&st(duo(&left), mon("Gardevoir", 115))));
        assert!(someone_in_reserve(&st(duo(&down), Value::Null)), "single battle");
    }

    #[test]
    fn the_last_item_of_a_bag_can_be_seen_to_go() {
        let bag = |items: Value| json!({"player": {"party": [{}], "inventory": {"items": items}}});
        assert_eq!(RustPilot::item_pocket_total(&bag(json!([{"name": "Potion", "quantity": 1}]))), Some(1));
        assert_eq!(RustPilot::item_pocket_total(&json!({"player": {"party": [{}]}})), Some(0), "empty");
        assert_eq!(RustPilot::item_pocket_total(&json!({"player": {}})), None, "not read");
    }

    #[test]
    fn a_move_that_strikes_twice_counts_twice() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        assert_eq!(dex.move_value("", "DOUBLE KICK"), 60.0);
        assert!(dex.move_value("", "DOUBLE KICK") > dex.move_value("", "EMBER"));
    }

    #[test]
    fn party_order_and_fainting_are_not_level_ups() {
        let party = |v: &[(&str, u32, u32)]| {
            json!({"player": {"party": v.iter().map(|(s, l, h)| json!({
                "species_name": s, "level": l, "current_hp": h, "max_hp": 200,
                "moves": ["A", "B", "C", "D"], "move_pp": [5, 5, 5, 5]
            })).collect::<Vec<_>>()}})
        };
        let a = party(&[("Swampert", 64, 0), ("Blaziken", 66, 200)]);
        let b = party(&[("Blaziken", 66, 200), ("Swampert", 64, 90)]);
        let c = party(&[("Blaziken", 67, 200), ("Swampert", 64, 90)]);
        let sum = |s: &Value| RustPilot::party_level_sum(s);
        assert!(!RustPilot::party_leveled_up(sum(&a), sum(&b)));
        assert!(RustPilot::party_leveled_up(sum(&b), sum(&c)));
        assert!(!RustPilot::party_leveled_up(sum(&c), sum(&b)));
        // A member joined: the sum grew, nobody gained a level.
        let d = party(&[("Blaziken", 67, 200), ("Swampert", 64, 90), ("Gardevoir", 64, 100)]);
        assert!(!RustPilot::party_leveled_up(sum(&c), sum(&d)));
        assert!(!RustPilot::party_leveled_up(None, sum(&a)));
        assert!(!RustPilot::party_leveled_up(sum(&a), sum(&json!({}))));
    }

    #[test]
    fn a_is_pressed_only_for_an_evolution_or_a_better_move() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        let mon = |sp: &str, lv: u32, mv: [&str; 4]| {
            json!({"player": {"party": [{"species_name": sp, "level": lv, "current_hp": 30,
                "max_hp": 40, "moves": mv, "move_pp": [5, 5, 5, 5]}]}})
        };
        let old = ["SCRATCH", "GROWL", "FOCUS_ENERGY", "EMBER"];
        let entry = |sp: &str, lv: u32| vec![(sp.to_string(), lv)];
        let ask = |st: &Value, e: &[(String, u32)], fresh, trainer, paid| {
            RustPilot::level_up_prompt_for(st, e, &dex, fresh, trainer, paid)
        };
        // No level gained in this battle.
        let st = mon("Torchic", 15, old);
        assert_eq!(ask(&st, &entry("Torchic", 15), true, false, false), LevelUpPrompt::None);
        // Evolution after a wild battle, however long ago the level was gained.
        let st = mon("Torchic", 16, old);
        assert_eq!(ask(&st, &entry("Torchic", 15), false, false, false), LevelUpPrompt::PressA);
        // Against a trainer it is due only once the prize is paid.
        assert_eq!(ask(&st, &entry("Torchic", 15), false, true, false), LevelUpPrompt::None);
        assert_eq!(ask(&st, &entry("Torchic", 15), false, true, true), LevelUpPrompt::PressA);
        // Evolved: the new form is offered a better move than the first one.
        let st = mon("Combusken", 16, ["PECK", "GROWL", "FOCUS_ENERGY", "EMBER"]);
        assert_eq!(ask(&st, &entry("Torchic", 15), true, false, false), LevelUpPrompt::PressA);
        let st = mon("Combusken", 16, ["DOUBLE_KICK", "GROWL", "FOCUS_ENERGY", "EMBER"]);
        assert_eq!(ask(&st, &entry("Torchic", 15), true, false, false), LevelUpPrompt::None);
        // One level later a peck must not replace the kick.
        let st = mon("Combusken", 17, ["DOUBLE_KICK", "GROWL", "FOCUS_ENERGY", "EMBER"]);
        assert_eq!(ask(&st, &entry("Combusken", 16), true, false, false), LevelUpPrompt::Decline);
        assert_eq!(ask(&st, &entry("Combusken", 16), false, false, false), LevelUpPrompt::None);
        // Fully evolved, nothing to learn: a level-up in a long match asks nothing.
        let st = mon("Blaziken", 67, ["FLAMETHROWER", "BRICK_BREAK", "SKY_UPPERCUT", "BLAZE_KICK"]);
        assert_eq!(ask(&st, &entry("Blaziken", 66), true, true, false), LevelUpPrompt::None);
    }

    #[test]
    fn eval_frame_all_56_ui_frames_preserve_battle_and_prevent_dialog_overworld_false_battle() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let models =
            PilotModels::load_with_opts(&repo, VramMode::JevOnly, None, "zena", false, false)
                .expect("load CPU vision models");
        let ui_dir = repo.join("pokemon-emerald-rust").join("knowledge").join("ui_frames");
        let expect_battle = [
            "19_battle_wild_root.png",
            "20_battle_move_select.png",
            "45_battle_intro_swipe.png",
            "46_battle_wild_dialog_teal.png",
            "47_battle_attack_anim.png",
            "48_battle_dmg_hp_drop.png",
            "49_battle_faint_exp.png",
            "50_battle_post_exp_teal.png",
            "55_battle_move_anim.png",
            "56_battle_exp_gain.png",
        ];
        let expect_non_battle = [
            "03_birch_speech_dialog.png",
            "05_indoor_bedroom.png",
            "06_starter_route101.png",
            "07_birch_lab.png",
            "08_rival_outdoor.png",
            "09_petalburg_outdoor.png",
            "10_overworld_field.png",
            "11_start_menu.png",
            "14_bag_items_pocket.png",
            "21_battle_bag_menu.png",
            "24_dialog_wait_spinner.png",
            "25_nurse_yes_no_dialog.png",
            "27_mart_welcome_buy_sell.png",
            "42_rustboro_road_overworld.png",
            "43_route116_overworld.png",
            "44_rusturf_tunnel_overworld.png",
            "51_dewford_gym_dark_spotlight.png",
            "52_dewford_gym_dark_walk.png",
            "53_mauville_gym_overworld.png",
            "54_sootopolis_gym_ice.png",
            "66_route104_bridge_water_overworld.png",
            "67_route104_bridge_approach_overworld.png",
            "68_route104_beach_shore_overworld.png",
        ];
        let mut entries: Vec<_> = std::fs::read_dir(&ui_dir)
            .expect("read ui_frames")
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("png"))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        assert_eq!(entries.len(), 68, "expected all 68 UI PNG frames");
        for e in &entries {
            let name = e.file_name().to_string_lossy().to_string();
            let bytes = std::fs::read(e.path()).expect("read png");
            let (w, h, rgb) = pp_bridge::decode_png_rgb(&bytes).expect("decode png");
            let vis = models.eval_frame(&rgb, w, h).expect("eval_frame");
            let is_bat = RustPilot::is_vision_battle(&vis);
            if name.starts_with("66_") || name.starts_with("67_") || name.starts_with("68_") {
                assert_eq!(
                    vis.screen_family, "field_overworld",
                    "route104 overworld frame {name} must stay field_overworld, got {} (proto={} sc={:.3} m={:.3})",
                    vis.screen_family, vis.proto_name, vis.score, vis.margin
                );
            }
            if name.contains("_bag_items_") {
                assert_eq!(
                    (vis.screen_family, vis.proto_name.as_str()),
                    ("bag_menu", "bag_use_potion"),
                    "bag items frame {name} misclassified: vscr={} proto={} sc={:.3} m={:.3}",
                    vis.screen_family,
                    vis.proto_name,
                    vis.score,
                    vis.margin
                );
            } else if name.contains("_bag_pokeballs_") {
                assert_eq!(
                    (vis.screen_family, vis.proto_name.as_str()),
                    ("bag_menu", "bag_use_ball"),
                    "bag pokeballs frame {name} misclassified: vscr={} proto={} sc={:.3} m={:.3}",
                    vis.screen_family,
                    vis.proto_name,
                    vis.score,
                    vis.margin
                );
            } else if name.contains("_bag_tmhm_")
                || name.contains("_bag_berries_")
                || name.contains("_bag_keyitems_")
            {
                assert_eq!(
                    (vis.screen_family, vis.proto_name.as_str()),
                    ("bag_menu", "bag_pocket_switch"),
                    "bag pocket frame {name} misclassified: vscr={} proto={} sc={:.3} m={:.3}",
                    vis.screen_family,
                    vis.proto_name,
                    vis.score,
                    vis.margin
                );
            }
            if expect_battle.contains(&name.as_str()) {
                assert!(
                    is_bat,
                    "battle frame {name} misclassified: vscr={} proto={} sc={:.3} m={:.3}",
                    vis.screen_family, vis.proto_name, vis.score, vis.margin
                );
            } else if expect_non_battle.contains(&name.as_str()) {
                assert!(
                    !is_bat,
                    "non-battle frame {name} false battle: vscr={} proto={} sc={:.3} m={:.3}",
                    vis.screen_family, vis.proto_name, vis.score, vis.margin
                );
            } else if matches!(
                name.as_str(),
                "13_party_menu.png" | "22_battle_party_switch.png"
            ) {
                assert_eq!(
                    vis.screen_family, "party_menu",
                    "party frame {name} expected party_menu, got {} (proto={})",
                    vis.screen_family, vis.proto_name
                );
            } else {
                assert!(
                    !is_bat,
                    "unexpected UI frame {name} classified as battle: vscr={} proto={}",
                    vis.screen_family, vis.proto_name
                );
            }
        }
    }

    #[test]
    fn menu_scope_separates_start_pokenav_and_match_call() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let models =
            PilotModels::load_with_opts(&repo, VramMode::JevOnly, None, "zena", false, false)
                .expect("load CPU vision models");
        let ui_dir = repo.join("pokemon-emerald-rust").join("knowledge").join("ui_frames");
        let scope_of = |fname: &str| -> String {
            let bytes = std::fs::read(ui_dir.join(fname)).expect("read png");
            let (w, h, rgb) = pp_bridge::decode_png_rgb(&bytes).expect("decode png");
            let vis = models.eval_frame(&rgb, w, h).expect("eval_frame");
            RustPilot::menu_scope_key("RUSTBOROCITY", 12, 17, &vis)
        };
        let s_start = scope_of("11_start_menu.png");
        let s_pokenav = scope_of("40_pokenav_main.png");
        let s_match = scope_of("41_pokenav_matchcall.png");
        assert_ne!(s_start, s_pokenav);
        assert_ne!(s_start, s_match);
        assert_ne!(s_pokenav, s_match);
    }

    #[test]
    fn step_vis_in_battle_rejects_overridden_overworld_score_and_dewford_beach_stays_overworld() {
        let mk_v =
            |screen_family: &'static str, proto_name: &str, score: f32, margin: f32| VisionEval {
                proto_id: 0,
                proto_name: proto_name.to_string(),
                screen_family,
                bottom_arena_family: screen_family,
                score,
                margin,
                surprisal_z: 2.0,
                pooled_768: vec![],
                arena_768: vec![],
                watchdog_triggered: false,
                is_trap: false,
                surface_sig: 0,
                mean_luma: 0.65,
                center_luma: 0.65,
                bottom_left_luma: 0.66,
                bottom_right_luma: 0.72,
                bottom_white_frac: 0.02,
                bottom_left_cool_frac: 0.36,
                upper_right_white_frac: 0.0,
                upper_text_frac: 0.0,
            };
        let mut in_bat = false;
        let mut bat_s = 0u8;
        let mut ow_s = 0u8;
        let mut nb_s = 0u8;
        // Overworld prototype overridden to battle_root must NOT 1-frame latch battle.
        let (ent, ex) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_root", "field_path_progress", 0.96, 0.78),
            false,
            false,
            false,
            false,
        );
        assert!(
            !in_bat && !ent && !ex,
            "overworld proto cannot 1-frame latch VIS_BATTLE"
        );
        assert_eq!(bat_s, 1);

        // Next frame as overworld resets battle streak cleanly.
        let _ = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("field_overworld", "field_path_progress", 0.96, 0.78),
            true,
            false,
            false,
            false,
        );
        assert!(!in_bat);
        assert_eq!(bat_s, 0);

        // True neural battle_root prototype with strong score & margin still enters in 1 frame.
        let (ent_true, _) = RustPilot::step_vis_in_battle(
            &mut in_bat,
            &mut bat_s,
            &mut ow_s,
            &mut nb_s,
            1,
            &mk_v("battle_root", "battle_fight", 0.95, 0.70),
            false,
            false,
            false,
            false,
        );
        assert!(in_bat && ent_true);
    }

    #[test]
    fn hidden_window_after_talking_is_confirmed_a_bounded_number_of_times() {
        assert!(RustPilot::hidden_window_is_a_question(4471, 4470, 0));
        assert!(!RustPilot::hidden_window_is_a_question(4471, 4470, 3));
        assert!(!RustPilot::hidden_window_is_a_question(4490, 4470, 0));
        assert!(!RustPilot::hidden_window_is_a_question(3, 0, 0), "never talked");
    }

    #[test]
    fn missing_grid_during_a_battle_does_not_mark_the_map_as_gridless() {
        let mut counts = HashMap::new();
        for _ in 0..7 {
            RustPilot::note_missing_grid(&mut counts, "GYM", true);
        }
        assert!(counts.is_empty());
        for _ in 0..3 {
            RustPilot::note_missing_grid(&mut counts, "UNMAPPED", false);
        }
        assert_eq!(counts.get("UNMAPPED"), Some(&3));
    }

    #[test]
    fn refilled_hp_on_the_same_map_is_not_a_lost_battle() {
        assert!(!RustPilot::battle_was_lost("WOODS", "WOODS", 0.93, 0.93, 1.0));
        assert!(RustPilot::battle_was_lost("GYM", "TOWN", 0.20, 1.0, 1.0));
        assert!(!RustPilot::battle_was_lost("ROUTE", "GYM", 1.0, 1.0, 1.0));
        assert!(RustPilot::battle_was_lost("GYM", "GYM", 0.0, 1.0, 1.0));
        // Unknown location: the HP refill is the only evidence left.
        assert!(RustPilot::battle_was_lost("GYM", "", 0.20, 0.8, 1.0));
        assert!(!RustPilot::battle_was_lost("GYM", "", 0.20, 0.8, 0.5));
    }

    #[test]
    fn story_opponent_is_adjacent_scripted_character_not_route_trainer() {
        let obj = |x, y, gfx: &str, tt: &str| crate::world_nav::ObjInfo {
            x,
            y,
            graphics_id: gfx.into(),
            movement_type: "MOVEMENT_TYPE_FACE_DOWN".into(),
            trainer_type: tt.into(),
            range_x: 0,
            range_y: 0,
        };
        let mut map = LiveMapData {
            location: "FIELD".into(),
            map_key: "FIELD".into(),
            // Stale on purpose: only the live position passed in may count.
            player: (0, 4),
            grid: vec![".....".chars().collect(); 5],
            width: 5,
            height: 5,
            warps: vec![],
            objects: vec![obj(2, 1, "GFX_VAR_0", "TRAINER_TYPE_NONE")],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        assert_eq!(
            RustPilot::adjacent_story_opponent(&map, (2, 2)).as_deref(),
            Some("obj:FIELD:2,1")
        );
        // An ordinary line-of-sight trainer next to the player is the opponent.
        map.objects.push(obj(1, 2, "GFX_TWIN", "TRAINER_TYPE_NORMAL"));
        assert_eq!(RustPilot::adjacent_story_opponent(&map, (2, 2)), None);
        // Items, plants and distant characters are never opponents.
        map.objects = vec![
            obj(2, 1, "GFX_ITEM_BALL", "TRAINER_TYPE_NONE"),
            obj(3, 2, "GFX_BERRY_TREE", "TRAINER_TYPE_NONE"),
            obj(4, 4, "GFX_MAN_3", "TRAINER_TYPE_NONE"),
        ];
        assert_eq!(RustPilot::adjacent_story_opponent(&map, (2, 2)), None);
    }

    #[test]
    fn select_sidestep_dir_prefers_unvisited_branch_over_revisited_ping_pong() {
        let map = LiveMapData {
            location: "DARK GYM".into(),
            map_key: "DARKGYM".into(),
            player: (12, 14),
            grid: vec![
                "#####".chars().collect(),
                "##.##".chars().collect(),
                "#..##".chars().collect(),
                "##.##".chars().collect(),
            ],
            // Local coordinates: map (10..15, 12..16), use direct 15x16 grid for clarity:
            width: 5,
            height: 4,
            warps: vec![],
            objects: vec![],
            connections: vec![],
            has_puzzle_tiles: false,
        };
        let mut local_map = map;
        local_map.player = (2, 2); // Up=(2,1)='.', Left=(1,2)='.', Down=(2,3)='.'
        let mut g = DynamicWorldGraph::new();
        g.visit_heat.insert(("DARKGYM".into(), 2, 1), 1.5); // just came from Up
        g.visit_heat.insert(("DARKGYM".into(), 2, 3), 0.5);
        // Moved Down to (2,2) -> rev_dir is Up, Left (1,2) has visit_heat=0.0
        assert_eq!(
            RustPilot::select_sidestep_dir(&local_map, &g, Button::Down, true),
            Some(Button::Left),
            "must explore unvisited Left neighbor before revisited Down/Up corridor"
        );
    }

    #[test]
    fn unbox_reset_streak_persists_until_player_moves() {
        let mut last = None;
        let mut streak = 0u32;
        assert_eq!(
            RustPilot::next_unbox_streak(&mut last, &mut streak, "CITY", (7, 20)),
            1
        );
        assert_eq!(
            RustPilot::next_unbox_streak(&mut last, &mut streak, "CITY", (7, 20)),
            2
        );
        assert_eq!(
            RustPilot::next_unbox_streak(&mut last, &mut streak, "CITY", (7, 20)),
            3
        );
        // Stepping to a new tile resets streak to 1 on next unbox
        assert_eq!(
            RustPilot::next_unbox_streak(&mut last, &mut streak, "CITY", (7, 19)),
            1
        );
        // Map change resets streak to 1
        assert_eq!(
            RustPilot::next_unbox_streak(&mut last, &mut streak, "ROUTE", (7, 19)),
            1
        );
    }

    #[test]
    fn unbox_false_ui_falls_through_to_sidestep_after_repeated_b() {
        assert!(RustPilot::unbox_should_press_b(true, false, 1));
        assert!(RustPilot::unbox_should_press_b(false, true, 1));
        // Same tile + same UI on the next unbox: stop B-spamming and let the
        // caller try menu recovery / sidestep instead.
        assert!(!RustPilot::unbox_should_press_b(false, true, 2));
        assert!(!RustPilot::unbox_should_press_b(true, false, 3));
        assert!(!RustPilot::unbox_should_press_b(false, false, 1));
    }

    #[test]
    fn visual_only_ui_does_not_suppress_stuck_counter() {
        // Indoor white-box/dialog false positives previously kept stuck at 1
        // because is_real_ui was true and A does not set last_action_was_move.
        assert!(RustPilot::should_count_stuck(false, false));
        assert!(RustPilot::should_count_stuck(false, true));
        // Real RAM dialog text still owns the interaction.
        assert!(!RustPilot::should_count_stuck(true, false));
        assert!(RustPilot::should_count_stuck(true, true));
    }

    #[test]
    fn false_visual_dialog_sidesteps_instead_of_button_spam() {
        // No RAM text and no white box: repeated visual-dialog classifications
        // must eventually step off the tile.
        assert!(!RustPilot::dialog_should_sidestep(false, false, 0, 11, 18));
        assert!(RustPilot::dialog_should_sidestep(false, false, 0, 12, 18));
        assert!(RustPilot::dialog_should_sidestep(false, false, 22, 0, 18));
        // RAM text always keeps normal A/B handling. A white box gets a longer
        // grace period, then also sidesteps if it is a bright-floor false positive.
        assert!(!RustPilot::dialog_should_sidestep(true, false, 30, 20, 18));
        assert!(!RustPilot::dialog_should_sidestep(false, true, 10, 10, 18));
        assert!(RustPilot::dialog_should_sidestep(false, true, 30, 20, 18));
    }

    #[test]
    fn empty_party_dialog_requires_ram_text() {
        // Bright floors must not trap the empty-party intro in a dialog loop.
        assert!(!RustPilot::dialog_advance_allowed(
            0, false, false, true, false
        ));
        // Real cutscene text, battles, and strong visual dialog still advance.
        assert!(RustPilot::dialog_advance_allowed(
            0, true, false, true, false
        ));
        assert!(RustPilot::dialog_advance_allowed(
            0, false, true, true, false
        ));
        assert!(!RustPilot::dialog_advance_allowed(
            0, false, false, false, false
        ));
        assert!(RustPilot::dialog_advance_allowed(
            0, false, false, false, true
        ));
        // Non-empty parties no longer accept a white box on its own.
        assert!(!RustPilot::dialog_advance_allowed(
            1, false, false, true, false
        ));
        assert!(RustPilot::dialog_advance_allowed(
            1, false, false, false, false
        ));
        assert!(RustPilot::dialog_advance_allowed(
            1, false, false, true, true
        ));

        // During active RAM-world play, an empty-party map dropout waits for
        // recovery instead of sending A/Start. Strong visual dialog evidence
        // overrides the wait so real dialogs can advance.
        assert!(RustPilot::should_wait_for_ram_map(
            0, false, false, true, false
        ));
        assert!(!RustPilot::should_wait_for_ram_map(
            0, false, false, true, true
        ));
        assert!(!RustPilot::should_wait_for_ram_map(
            0, false, false, false, false
        ));
        assert!(!RustPilot::should_wait_for_ram_map(
            0, true, false, true, false
        ));
        assert!(!RustPilot::should_wait_for_ram_map(
            0, false, true, true, false
        ));
        assert!(!RustPilot::should_wait_for_ram_map(
            1, false, false, true, false
        ));

        // Real dialog boxes satisfy all visual evidence gates; bright floors
        // and unrelated UI prototypes do not.
        assert!(RustPilot::strong_visual_dialog_evidence(
            "dialog_wait_spinner",
            0.92,
            0.90,
            0.95,
            0.95,
            "field_overworld"
        ));
        assert!(!RustPilot::strong_visual_dialog_evidence(
            "field_path_progress",
            0.99,
            0.90,
            0.95,
            0.95,
            "dialog"
        ));
        assert!(RustPilot::strong_visual_dialog_evidence(
            "dialog_wait_spinner",
            0.638,
            0.853,
            0.940,
            0.942,
            "dialog"
        ));
        assert!(!RustPilot::strong_visual_dialog_evidence(
            "dialog_wait_spinner",
            0.70,
            0.90,
            0.95,
            0.95,
            "field_overworld"
        ));
        assert!(!RustPilot::strong_visual_dialog_evidence(
            "dialog_wait_spinner",
            0.92,
            0.20,
            0.95,
            0.95,
            "dialog"
        ));

        // A title/save-preview RAM location need not match any cached Porymap.
        // Route 101's transient map failure does have a matching cache.
        assert!(RustPilot::ram_world_has_cached_map(
            "ROUTE101",
            Some("ROUTE101")
        ));
        assert!(!RustPilot::ram_world_has_cached_map(
            "PETALBURGCITY",
            Some("TITLESEQUENCE")
        ));
        assert!(!RustPilot::ram_world_has_cached_map("PETALBURGCITY", None));
        assert!(!RustPilot::ram_world_has_cached_map("", None));
    }

    #[test]
    fn transition_settle_ignores_weak_visual_only_dialog() {
        let bright_bottom = layout_vis(
            "field_path_progress",
            "field_overworld",
            "field_overworld",
            0.69,
            0.82,
            0.85,
            0.88,
            1.0,
            0.0,
            0.0,
        );
        let empty_dialog = json!({"game": {"dialog_text": ""}});
        assert!(!RustPilot::transition_settle_interrupted(
            &empty_dialog,
            &bright_bottom
        ));

        let ram_dialog = json!({"game": {"dialog_text": "Real RAM text"}});
        assert!(RustPilot::transition_settle_interrupted(
            &ram_dialog,
            &bright_bottom
        ));

        let mut battle = bright_bottom.clone();
        battle.screen_family = "battle_root";
        battle.proto_name = "battle_root".to_string();
        assert!(RustPilot::transition_settle_interrupted(
            &empty_dialog,
            &battle
        ));
    }

    #[test]
    fn repeated_visual_yes_no_escalates_to_yes() {
        assert!(!RustPilot::yes_no_repeat_needs_yes(0));
        assert!(!RustPilot::yes_no_repeat_needs_yes(5));
        assert!(RustPilot::yes_no_repeat_needs_yes(6));
        assert!(RustPilot::yes_no_repeat_needs_yes(30));
    }

    #[test]
    fn visual_yes_no_and_bright_editor_layouts_are_generic() {
        let yes_no = layout_vis(
            "dialog_wait_spinner",
            "dialog",
            "dialog",
            0.870,
            0.514,
            0.817,
            0.894,
            0.975,
            0.526,
            0.0,
        );
        assert!(RustPilot::visual_yes_no_prompt(&yes_no));
        let nurse = layout_vis(
            "dialog_wait_spinner",
            "dialog",
            "field_overworld",
            0.994,
            0.693,
            0.829,
            0.944,
            0.942,
            0.484,
            0.0,
        );
        assert!(RustPilot::visual_yes_no_prompt(&nurse));
        let normal_dialog = layout_vis(
            "dialog_wait_spinner",
            "dialog",
            "start_menu",
            0.992,
            0.321,
            0.982,
            0.988,
            1.0,
            0.023,
            0.0,
        );
        assert!(!RustPilot::visual_yes_no_prompt(&normal_dialog));
        let mays = layout_vis(
            "dialog_wait_spinner",
            "dialog",
            "dialog",
            0.638,
            0.507,
            0.853,
            0.940,
            0.942,
            0.136,
            0.0,
        );
        assert!(!RustPilot::visual_yes_no_prompt(&mays));

        let main_nonempty = layout_vis(
            "modal_confirm_yes",
            "modal_confirm",
            "dialog",
            0.718,
            0.877,
            0.693,
            0.873,
            0.911,
            0.504,
            0.036,
        );
        assert_eq!(
            RustPilot::bright_editor_state(&main_nonempty),
            Some(BrightEditorState::Main)
        );
        assert_eq!(
            RustPilot::bright_editor_action(&main_nonempty),
            Some(vec![Button::Up, Button::A])
        );
        let main_empty = layout_vis(
            "modal_confirm_yes",
            "modal_confirm",
            "dialog",
            0.718,
            0.877,
            0.693,
            0.873,
            0.911,
            0.504,
            0.006,
        );
        assert_eq!(
            RustPilot::bright_editor_action(&main_empty),
            Some(vec![Button::B])
        );
        let word_grid = layout_vis(
            "field_path_progress",
            "dialog",
            "shop_modal",
            0.018,
            0.882,
            0.656,
            0.915,
            0.848,
            0.373,
            0.036,
        );
        assert_eq!(
            RustPilot::bright_editor_state(&word_grid),
            Some(BrightEditorState::WordGrid)
        );
        assert_eq!(
            RustPilot::bright_editor_action(&word_grid),
            Some(vec![Button::B])
        );
        let confirm = layout_vis(
            "modal_confirm_yes",
            "modal_confirm",
            "start_menu",
            0.850,
            0.881,
            0.857,
            0.926,
            0.968,
            0.617,
            0.0,
        );
        assert_eq!(
            RustPilot::bright_editor_state(&confirm),
            Some(BrightEditorState::Confirm)
        );
        assert_eq!(
            RustPilot::bright_editor_action(&confirm),
            Some(vec![Button::Up, Button::A])
        );
        let delete_confirm = layout_vis(
            "modal_cancel_no",
            "start_menu",
            "start_menu",
            0.784,
            0.871,
            0.708,
            0.869,
            0.927,
            0.617,
            0.0,
        );
        assert_eq!(
            RustPilot::bright_editor_state(&delete_confirm),
            Some(BrightEditorState::Confirm)
        );
        let naming = layout_vis(
            "modal_confirm_yes",
            "modal_confirm",
            "party_menu",
            0.993,
            0.760,
            0.017,
            0.663,
            0.653,
            0.047,
            0.50,
        );
        assert_eq!(RustPilot::bright_editor_state(&naming), None);
        let save_prompt = layout_vis(
            "modal_cancel_no",
            "start_menu",
            "shop_modal",
            0.997,
            0.846,
            0.883,
            0.945,
            0.966,
            0.524,
            0.0,
        );
        assert_eq!(RustPilot::bright_editor_state(&save_prompt), None);
    }

    #[test]
    fn dialog_counters_reset_on_new_page_text_for_multipage_dialog() {
        let mut prev = String::new();
        let mut same_turns = 0u32;
        let mut modal_streak = 0u32;
        assert!(RustPilot::step_dialog_counters(
            "Page 1",
            &mut prev,
            &mut same_turns,
            &mut modal_streak,
            true,
            true
        ));
        assert_eq!((same_turns, modal_streak), (0, 0));
        // Holding same page increments same_turns
        assert!(!RustPilot::step_dialog_counters(
            "Page 1",
            &mut prev,
            &mut same_turns,
            &mut modal_streak,
            true,
            true
        ));
        assert_eq!(same_turns, 1);
        same_turns = 17;
        modal_streak = 4;
        // Advancing to page 2 resets both counters before escape/yesno limits trigger
        assert!(RustPilot::step_dialog_counters(
            "Page 2",
            &mut prev,
            &mut same_turns,
            &mut modal_streak,
            true,
            true
        ));
        assert_eq!((same_turns, modal_streak), (0, 0));
        // Returning to clear overworld clears prev_dlg_text so revisiting page 2 counts as fresh
        assert!(!RustPilot::step_dialog_counters(
            "",
            &mut prev,
            &mut same_turns,
            &mut modal_streak,
            false,
            true
        ));
        assert!(prev.is_empty());
        assert!(RustPilot::step_dialog_counters(
            "Page 2",
            &mut prev,
            &mut same_turns,
            &mut modal_streak,
            true,
            true
        ));
        // Repeated no-OCR white-box UI frames while stationary must keep incrementing same_pos_dialog_turns
        let mut white_turns = 0u32;
        let mut white_modal = 0u32;
        let mut white_prev = String::new();
        for expected in 1..=20u32 {
            assert!(!RustPilot::step_dialog_counters(
                "",
                &mut white_prev,
                &mut white_turns,
                &mut white_modal,
                true,
                true
            ));
            assert_eq!(white_turns, expected);
        }
    }

    #[test]
    fn best_move_slot_never_falls_back_to_zero_pp_slot_when_only_status_move_has_pp() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let dex = Gen3DexDb::load(&repo);
        let st = json!({
            "player": {
                "party": [{
                    "species_name": "Combusken",
                    "current_hp": 52,
                    "max_hp": 67,
                    "moves": ["SAND_ATTACK", "DOUBLE_KICK", "FOCUS_ENERGY", "EMBER"],
                    "move_pp": [0, 0, 30, 0]
                }]
            }
        });
        assert_eq!(
            best_move_slot(&st, &dex, 2, true, None),
            2,
            "when only status move FOCUS_ENERGY at slot 2 has PP>0, must return 2 instead of falling back to 0-PP slot 0"
        );
    }
}
