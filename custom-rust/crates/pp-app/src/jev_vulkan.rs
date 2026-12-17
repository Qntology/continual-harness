//! Native RX 6600 Vulkan 0-Generation JEV Engine (`KRAFTON/Raon-1-nano` via `raon-infer` + `GpuJevHead`).
//!
//! VRAM optimization:
//! - `lm_head` is NEVER loaded (0 MB VRAM, 0 MB RAM).
//! - `embed_tokens` and `per_layer_inputs.table` stay `HostGather` mmap (0 MB VRAM).
//! - Only the 24-layer pyramid-quantized backbone (~0.77 GB in `prd`) + `GpuJevHead` (7.3 MB F32)
//!   reside in Vulkan VRAM on a single shared device context.

use anyhow::{bail, Context, Result};
use candle_core::{Device, Tensor};
use pp_model::{gpu_mem_info_mb, trim_gpu_pool, GpuJevHead};
use raon_infer::device::{describe, select_device, trim_idle_gpu_pool, Backend};
use raon_infer::model::Model;
use raon_infer::weights::{BlockCache, Weights};
use raon_quant::pyramid::PyramidConfig;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;
use tokenizers::Tokenizer;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct JevPointerResult {
    pub selected_option: String,
    pub selected_idx: usize,
    pub confidence: f32,
    pub probs: Vec<f32>,
    pub elapsed_ms: f64,
}

pub struct RaonVulkanJevEngine {
    model: Model,
    tok: Tokenizer,
    jev_head: GpuJevHead,
    rag: bool,
    stage_hints: HashMap<u32, String>,
    #[allow(dead_code)]
    pub preset: String,
    pub weights_vram_mb: f64,
    pub device_desc: String,
}

impl RaonVulkanJevEngine {
    pub fn load(repo: &Path, model_dir: &Path, preset: &str, rag: bool) -> Result<Self> {
        let dev = select_device(Backend::Auto, 0)?;
        let device_desc = describe(&dev);
        let before_free_mb = gpu_mem_info_mb(&dev).map(|(f, _)| f);
        let cfg = PyramidConfig::preset(preset)?;
        let w = Weights::open_safetensors_quantized(
            model_dir,
            dev.clone(),
            preset,
            &cfg,
            None,
            &BlockCache::Default,
        )?;
        let model = Model::load(w)?;
        let layer_bytes = model
            .w
            .quant
            .as_ref()
            .map(|q| q.stats.lock().unwrap().bytes)
            .unwrap_or(0);
        let head_path = repo.join("custom-rust/models/raon_jev_head.safetensors");
        let head_bytes = std::fs::metadata(&head_path).map(|m| m.len()).unwrap_or(0);
        let jev_head = GpuJevHead::load_safetensors(&head_path, model.device())?;
        let tok = Tokenizer::from_file(model_dir.join("tokenizer.json"))
            .map_err(|e| anyhow::anyhow!("load tokenizer.json: {e}"))?;

        let mut stage_hints = HashMap::new();
        if rag {
            let st_path = repo.join("custom-rust/knowledge/05_stages/stages_master.json");
            if let Ok(txt) = std::fs::read_to_string(&st_path) {
                if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&txt) {
                    for (idx, st) in arr.into_iter().enumerate() {
                        if let Some(cc) = st["clear_conditions"].as_array() {
                            let summary: String = cc
                                .iter()
                                .take(2)
                                .filter_map(|v| v.as_str())
                                .collect::<Vec<_>>()
                                .join("; ");
                            let clipped: String = summary.chars().take(140).collect();
                            if !clipped.is_empty() {
                                stage_hints.insert(idx as u32, clipped);
                            }
                        }
                    }
                }
            }
        }

        let weights_vram_mb = (layer_bytes as f64 + head_bytes as f64) / (1024.0 * 1024.0);
        let after_free_mb = gpu_mem_info_mb(model.device()).map(|(f, _)| f);
        eprintln!(
            "[JEV_VULKAN loaded dev={} preset={} rag={} weights_vram_mb={:.1} free_before={:?} free_after={:?}]",
            device_desc, preset, rag, weights_vram_mb, before_free_mb, after_free_mb
        );

        Ok(Self {
            model,
            tok,
            jev_head,
            rag,
            stage_hints,
            preset: preset.to_string(),
            weights_vram_mb,
            device_desc,
        })
    }

    pub fn device(&self) -> &Device {
        self.model.device()
    }

    /// Exact bit-for-bit match to `build_jev_hoenn_dataset.py::render_pointer_prompt`.
    pub fn render_pointer_prompt(
        task: &str,
        facts: &Value,
        options: &[String],
    ) -> Result<(String, usize, Vec<usize>)> {
        if options.len() < 2 {
            bail!("PointerPrompt needs >= 2 options");
        }
        let user_json = format!(
            "{{\"task\":{},\"facts\":{},\"raon_jev_head_options\":{}}}",
            serde_json::to_string(task)?,
            serde_json::to_string(facts)?,
            serde_json::to_string(options)?,
        );
        let text = format!(
            "System: Pokemon Emerald cognitive decision pointer. Select the best option from raon_jev_head_options.\nUser: {user_json}\nAssistant:"
        );
        let b = text.as_bytes();
        let query_byte = b.len() - 1;
        let marker = b"\"raon_jev_head_options\":[";
        let arr_pos = b
            .windows(marker.len())
            .position(|w| w == marker)
            .context("raon_jev_head_options marker not found")?;
        let mut pos = arr_pos + marker.len();
        let mut option_bytes = Vec::with_capacity(options.len());
        for opt in options {
            let opt_s = serde_json::to_string(opt)?;
            let opt_b = opt_s.as_bytes();
            let rel = b[pos..]
                .windows(opt_b.len())
                .position(|w| w == opt_b)
                .with_context(|| format!("option {opt} not found in prompt"))?;
            let close_quote = pos + rel + opt_b.len() - 1;
            if b[close_quote] != b'"' {
                bail!("expected closing quote at byte {close_quote}");
            }
            option_bytes.push(close_quote);
            pos = close_quote + 1;
        }
        if !option_bytes.windows(2).all(|w| w[0] < w[1]) || *option_bytes.last().unwrap() >= query_byte {
            bail!("option_bytes not strictly monotonic before query_byte");
        }
        Ok((text, query_byte, option_bytes))
    }

    fn find_tok_idx(offsets: &[(usize, usize)], byte_pos: usize) -> usize {
        for (ti, &(s, e)) in offsets.iter().enumerate() {
            if s <= byte_pos && byte_pos < e {
                return ti;
            }
        }
        for (ti, &(_s, e)) in offsets.iter().enumerate() {
            if e > byte_pos {
                return ti;
            }
        }
        offsets.len().saturating_sub(1)
    }

    pub fn score_pointer(
        &self,
        task: &str,
        facts: &Value,
        raw_opts: &[String],
        discovered_maps: &HashSet<String>,
    ) -> Result<JevPointerResult> {
        let t0 = Instant::now();
        let mut eff_facts = facts.clone();
        let mut options: Vec<String> = if !self.rag && !discovered_maps.is_empty() {
            let disc_up: HashSet<String> = discovered_maps.iter().map(|m| m.to_uppercase()).collect();
            let filtered: Vec<String> = raw_opts
                .iter()
                .filter(|o| {
                    if let Some(target) = o.strip_prefix("GOTO_MAP:") {
                        disc_up.contains(&target.trim().to_uppercase())
                    } else {
                        true
                    }
                })
                .cloned()
                .collect();
            if filtered.len() >= 2 {
                filtered
            } else {
                raw_opts.to_vec()
            }
        } else {
            if self.rag {
                if let Some(obj) = eff_facts.as_object_mut() {
                    let bdg = obj.get("bdg").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if let Some(hint) = self.stage_hints.get(&bdg) {
                        obj.insert("rag_hint".to_string(), Value::String(hint.clone()));
                    }
                }
            }
            raw_opts.to_vec()
        };
        if options.len() < 2 {
            options = vec!["ADVANCE_FRONTIER".to_string(), "SWEEP_ROOM".to_string()];
        }

        let (text, _q_byte, opt_bytes) = Self::render_pointer_prompt(task, &eff_facts, &options)?;
        let enc = self
            .tok
            .encode(text.as_str(), false)
            .map_err(|e| anyhow::anyhow!("tokenize: {e}"))?;
        let ids = enc.get_ids();
        let offsets = enc.get_offsets();
        if ids.len() < 2 {
            bail!("encoded prompt too short ({})", ids.len());
        }
        let opt_toks: Vec<u32> = opt_bytes
            .iter()
            .map(|&bo| Self::find_tok_idx(offsets, bo) as u32)
            .collect();

        let probs = {
            let mut st = self.model.new_state();
            let hs = self.model.forward(ids, &mut st)?;
            let t = hs.dim(0)?;
            let h_query = hs.narrow(0, t - 1, 1)?;
            let idx_t = Tensor::from_vec(opt_toks.clone(), (opt_toks.len(),), self.model.device())?;
            let h_opts = hs.index_select(&idx_t, 0)?;
            self.jev_head.probabilities_tensor(&h_query, &h_opts)?
        };
        trim_idle_gpu_pool(self.model.device());
        trim_gpu_pool(self.model.device());

        let (best_i, &conf) = probs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap_or((0, &0.0));
        Ok(JevPointerResult {
            selected_option: options[best_i].clone(),
            selected_idx: best_i,
            confidence: conf,
            probs,
            elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
        })
    }

    pub fn verify_dataset(&self, repo: &Path, limit: usize) -> Result<(usize, usize, f64)> {
        let ds_path = repo.join("custom-rust/shards/hoenn_jev_dataset.jsonl");
        let txt = std::fs::read_to_string(&ds_path).with_context(|| format!("read {}", ds_path.display()))?;
        let mut by_cat: HashMap<String, Vec<Value>> = HashMap::new();
        for line in txt.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line)?;
            let cat = v["category"].as_str().unwrap_or("other").to_string();
            by_cat.entry(cat).or_default().push(v);
        }
        let mut sample = Vec::new();
        let cats = ["stages", "yes_no", "multichoice", "hm", "puzzles", "recovery"];
        let mut round = 0usize;
        while sample.len() < limit {
            let mut added = false;
            for c in &cats {
                if let Some(list) = by_cat.get(*c) {
                    if round < list.len() && sample.len() < limit {
                        sample.push(list[round].clone());
                        added = true;
                    }
                }
            }
            if !added {
                break;
            }
            round += 1;
        }
        let mut ok = 0usize;
        let mut total_ms = 0.0f64;
        let empty_disc = HashSet::new();
        for (i, row) in sample.iter().enumerate() {
            let cat = row["category"].as_str().unwrap_or("?");
            let task = row["task"].as_str().unwrap_or("Select next macro subgoal");
            let facts = &row["facts"];
            let opts: Vec<String> = row["options"]
                .as_array()
                .unwrap_or(&vec![])
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            let gold = row["gold_opt"].as_str().unwrap_or("");
            let res = self.score_pointer(task, facts, &opts, &empty_disc)?;
            let hit = res.selected_option == gold;
            if hit {
                ok += 1;
            }
            total_ms += res.elapsed_ms;
            println!(
                "  [{:02}/{:02}] {:<11} {} gold={:<26} pred={:<26} conf={:.3} ({:.1} ms)",
                i + 1,
                sample.len(),
                cat,
                if hit { "PASS" } else { "MISS" },
                gold,
                res.selected_option,
                res.confidence,
                res.elapsed_ms
            );
        }
        let mean_ms = total_ms / sample.len().max(1) as f64;
        if let Some((free, total)) = gpu_mem_info_mb(self.device()) {
            println!(
                "JEV_VERIFY summary: {ok}/{} ({:.1}%), mean_latency={:.1} ms, vram_free={:.1}/{:.1} MB",
                sample.len(),
                (ok as f64 * 100.0) / sample.len().max(1) as f64,
                mean_ms,
                free,
                total
            );
        }
        Ok((ok, sample.len(), mean_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn render_pointer_prompt_matches_python_format_and_closing_quote_offsets() {
        let opts = vec!["YES".to_string(), "NO".to_string(), "GOTO_MAP:MAP_A".to_string()];
        let facts = json!({"ev": "yes_no", "dlg": "Quote \" and\nnewline"});
        let (text, q_byte, opt_bytes) =
            RaonVulkanJevEngine::render_pointer_prompt("Answer Yes/No", &facts, &opts).unwrap();
        assert!(text.starts_with("System: Pokemon Emerald cognitive decision pointer."));
        assert!(text.ends_with("Assistant:"));
        assert_eq!(q_byte, text.len() - 1);
        assert_eq!(opt_bytes.len(), 3);
        let b = text.as_bytes();
        for (opt, &bo) in opts.iter().zip(&opt_bytes) {
            assert_eq!(b[bo], b'"');
            assert!(text[..bo].ends_with(opt));
        }
        assert!(opt_bytes.windows(2).all(|w| w[0] < w[1]));
    }
}
