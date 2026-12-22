//! Native RX 6600 Vulkan 0-Generation JEV Engine (`KRAFTON/Raon-1-nano` via `raon-infer` + `GpuJevHead`).
//!
//! VRAM optimization:
//! - `lm_head` is NEVER loaded (0 MB VRAM, 0 MB RAM).
//! - `embed_tokens` and `per_layer_inputs.table` stay `HostGather` mmap (0 MB VRAM).
//! - Only the 24-layer pyramid-quantized backbone (~0.77 GB in `prd`) + `GpuJevHead` (7.3 MB F32)
//!   reside in Vulkan VRAM on a single shared device context.

use anyhow::{bail, Context, Result};
use candle_core::{DType, Device, Tensor};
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
        let head_path = repo.join("pokemon-emerald-rust/models/raon_jev_head.safetensors");
        let head_bytes = std::fs::metadata(&head_path).map(|m| m.len()).unwrap_or(0);
        let jev_head = GpuJevHead::load_safetensors(&head_path, model.device())?;
        let tok = Tokenizer::from_file(model_dir.join("tokenizer.json"))
            .map_err(|e| anyhow::anyhow!("load tokenizer.json: {e}"))?;

        let mut stage_hints = HashMap::new();
        if rag {
            let st_path = repo.join("pokemon-emerald-rust/knowledge/05_stages/stages_master.json");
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

    /// Exact bit-for-bit match to `build_jev_hoenn_dataset.py::render_pointer_prompt_with_spans`.
    pub fn render_pointer_prompt(
        task: &str,
        facts: &Value,
        options: &[String],
    ) -> Result<(String, usize, Vec<(usize, usize)>)> {
        if options.len() < 2 {
            bail!("PointerPrompt needs >= 2 options");
        }
        let opt_arr = format!(
            "[ {} ]",
            options
                .iter()
                .map(|o| serde_json::to_string(o))
                .collect::<std::result::Result<Vec<_>, _>>()?
                .join(" , ")
        );
        let user_json = format!(
            "{{\"task\":{},\"facts\":{},\"raon_jev_head_options\":{opt_arr}}}",
            serde_json::to_string(task)?,
            serde_json::to_string(facts)?,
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
        let mut option_spans = Vec::with_capacity(options.len());
        for opt in options {
            let opt_s = serde_json::to_string(opt)?;
            let opt_b = opt_s.as_bytes();
            let rel = b[pos..]
                .windows(opt_b.len())
                .position(|w| w == opt_b)
                .with_context(|| format!("option {opt} not found in prompt"))?;
            let open_quote = pos + rel;
            let close_quote = open_quote + opt_b.len() - 1;
            if b[open_quote] != b'"' {
                bail!("expected opening quote at byte {open_quote}");
            }
            if b[close_quote] != b'"' {
                bail!("expected closing quote at byte {close_quote}");
            }
            if open_quote + 1 >= close_quote {
                bail!("empty option span for {opt}");
            }
            option_spans.push((open_quote + 1, close_quote));
            pos = close_quote + 1;
        }
        if !option_spans.windows(2).all(|w| w[0].1 < w[1].0)
            || option_spans.last().unwrap().1 >= query_byte
        {
            bail!("option_spans not strictly monotonic before query_byte");
        }
        Ok((text, query_byte, option_spans))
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

    fn extract_option_states(
        hs: &Tensor,
        offsets: &[(usize, usize)],
        spans: &[(usize, usize)],
    ) -> Result<Tensor> {
        let n_toks = offsets.len();
        let mut vecs = Vec::with_capacity(spans.len());
        for &(s_byte, e_byte) in spans {
            let mut first: Option<usize> = None;
            let mut last: usize = 0;
            for (ti, &(ts, te)) in offsets.iter().enumerate() {
                if te > s_byte && ts < e_byte {
                    if first.is_none() {
                        first = Some(ti);
                    }
                    last = ti;
                }
            }
            let f = first.unwrap_or_else(|| Self::find_tok_idx(offsets, e_byte.saturating_sub(1)));
            let l = if first.is_some() { last } else { f };
            if l >= n_toks.saturating_sub(1) {
                bail!("option span [{s_byte}, {e_byte}) reached last token (last={l}, n_toks={n_toks})");
            }
            let pooled = if l == f {
                hs.narrow(0, f, 1)?.squeeze(0)?
            } else {
                hs.narrow(0, f, l - f + 1)?.mean(0)?
            };
            vecs.push(pooled);
        }
        Ok(Tensor::stack(&vecs, 0)?)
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
            let disc_up: HashSet<String> =
                discovered_maps.iter().map(|m| m.to_uppercase()).collect();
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

        let (text, _q_byte, opt_spans) = Self::render_pointer_prompt(task, &eff_facts, &options)?;
        let enc = self
            .tok
            .encode(text.as_str(), false)
            .map_err(|e| anyhow::anyhow!("tokenize: {e}"))?;
        let ids = enc.get_ids();
        let offsets = enc.get_offsets();
        if ids.len() < 2 {
            bail!("encoded prompt too short ({})", ids.len());
        }

        let probs = {
            let mut st = self.model.new_state();
            let hs = self.model.forward(ids, &mut st)?;
            let t = hs.dim(0)?;
            let h_query = hs.narrow(0, t - 1, 1)?;
            let h_opts = Self::extract_option_states(&hs, offsets, &opt_spans)?;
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
        let ds_path = repo.join("pokemon-emerald-rust/shards/hoenn_jev_dataset.jsonl");
        let txt = std::fs::read_to_string(&ds_path)
            .with_context(|| format!("read {}", ds_path.display()))?;
        let mut by_cat: HashMap<String, Vec<Value>> = HashMap::new();
        for line in txt.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line)?;
            let cat = v["category"].as_str().unwrap_or("other").to_string();
            by_cat.entry(cat).or_default().push(v);
        }
        let mut sample = Vec::new();
        let cats = [
            "stages",
            "yes_no",
            "multichoice",
            "hm",
            "puzzles",
            "recovery",
        ];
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

    pub fn extract_dataset_cache(&self, repo: &Path) -> Result<(usize, usize)> {
        use std::io::{BufWriter, Write};
        let ds_path = repo.join("pokemon-emerald-rust/shards/hoenn_jev_dataset.jsonl");
        let txt = std::fs::read_to_string(&ds_path)
            .with_context(|| format!("read {}", ds_path.display()))?;
        let rows: Vec<Value> = txt
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let cats = [
            "stages",
            "yes_no",
            "multichoice",
            "hm",
            "puzzles",
            "recovery",
        ];
        let shards_dir = repo.join("pokemon-emerald-rust/shards");
        let hq_path = shards_dir.join("hoenn_jev_hq.f32");
        let ho_path = shards_dir.join("hoenn_jev_ho.f32");
        let mut hq_w = BufWriter::new(std::fs::File::create(&hq_path)?);
        let mut ho_w = BufWriter::new(std::fs::File::create(&ho_path)?);

        let mut opt_offsets = Vec::with_capacity(rows.len() + 1);
        opt_offsets.push(0usize);
        let mut gold_idx = Vec::with_capacity(rows.len());
        let mut category = Vec::with_capacity(rows.len());
        let mut is_val = Vec::with_capacity(rows.len());
        let mut total_opts = 0usize;
        let t0 = Instant::now();

        for (i, row) in rows.iter().enumerate() {
            let text = row["text"].as_str().context("missing row text")?;
            let opt_spans: Vec<(usize, usize)> = row["option_spans"]
                .as_array()
                .context("missing option_spans")?
                .iter()
                .map(|pair| {
                    let arr = pair.as_array().context("option_span not array")?;
                    let s = arr
                        .first()
                        .and_then(|v| v.as_u64())
                        .context("missing span start")? as usize;
                    let e = arr
                        .get(1)
                        .and_then(|v| v.as_u64())
                        .context("missing span end")? as usize;
                    if s >= e {
                        bail!("invalid empty option span [{s}, {e}) in row {i}");
                    }
                    Ok((s, e))
                })
                .collect::<Result<Vec<_>>>()?;
            if opt_spans.len() < 2 {
                bail!("row {i} has fewer than 2 option_spans");
            }
            let enc = self
                .tok
                .encode(text, false)
                .map_err(|e| anyhow::anyhow!("tokenize row {i}: {e}"))?;
            let ids = enc.get_ids();
            let offsets = enc.get_offsets();
            if ids.len() < 2 {
                bail!("row {i} encoded too short ({})", ids.len());
            }

            let mut st = self.model.new_state();
            let hs = self.model.forward(ids, &mut st)?;
            let t = hs.dim(0)?;
            let hq = hs
                .narrow(0, t - 1, 1)?
                .to_device(&Device::Cpu)?
                .to_dtype(DType::F32)?
                .flatten_all()?
                .to_vec1::<f32>()?;
            let ho = Self::extract_option_states(&hs, offsets, &opt_spans)?
                .to_device(&Device::Cpu)?
                .to_dtype(DType::F32)?
                .flatten_all()?
                .to_vec1::<f32>()?;

            if hq.len() != 1536 || ho.len() != opt_spans.len() * 1536 {
                bail!(
                    "row {i} unexpected hidden dim hq={} ho={}",
                    hq.len(),
                    ho.len()
                );
            }
            if !hq.iter().all(|v| v.is_finite()) || !ho.iter().all(|v| v.is_finite()) {
                bail!("row {i} non-finite hidden state");
            }

            for v in &hq {
                hq_w.write_all(&v.to_le_bytes())?;
            }
            for v in &ho {
                ho_w.write_all(&v.to_le_bytes())?;
            }

            total_opts += opt_spans.len();
            opt_offsets.push(total_opts);
            gold_idx.push(row["gold_idx"].as_u64().context("missing gold_idx")? as usize);
            let cat_s = row["category"].as_str().context("missing category")?;
            let cat_i = cats
                .iter()
                .position(|c| *c == cat_s)
                .with_context(|| format!("unknown category {cat_s}"))?;
            category.push(cat_i);
            is_val.push(row["is_val"].as_bool().unwrap_or(false));

            if (i + 1) % 20 == 0 {
                trim_idle_gpu_pool(self.model.device());
                trim_gpu_pool(self.model.device());
            }
            if (i + 1) % 40 == 0 || i + 1 == rows.len() {
                let el = t0.elapsed().as_secs_f64();
                println!(
                    "extract_dataset_cache: {}/{} ({:.2}s elapsed, {:.1} ms/prompt)",
                    i + 1,
                    rows.len(),
                    el,
                    (el * 1000.0) / ((i + 1) as f64)
                );
            }
        }
        hq_w.flush()?;
        ho_w.flush()?;

        let meta = serde_json::json!({
            "n_queries": rows.len(),
            "n_opts": total_opts,
            "hidden_dim": 1536,
            "opt_offsets": opt_offsets,
            "gold_idx": gold_idx,
            "category": category,
            "is_val": is_val,
        });
        std::fs::write(
            shards_dir.join("hoenn_jev_meta.json"),
            serde_json::to_string_pretty(&meta)?,
        )?;
        Ok((rows.len(), total_opts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn render_pointer_prompt_matches_python_format_and_closing_quote_offsets() {
        let opts = vec![
            "YES".to_string(),
            "NO".to_string(),
            "GOTO_MAP:MAP_A".to_string(),
        ];
        for facts in [
            json!({"ev": "yes_no", "dlg": "Quote \" and\nnewline"}),
            json!({"ev": "yes_no", "dlg": "Uh… POKéMON forget moves?"}),
        ] {
            let (text, q_byte, opt_spans) =
                RaonVulkanJevEngine::render_pointer_prompt("Answer Yes/No", &facts, &opts).unwrap();
            assert!(text.starts_with("System: Pokemon Emerald cognitive decision pointer."));
            assert!(text.ends_with("Assistant:"));
            assert_eq!(q_byte, text.len() - 1);
            let json_part = text
                .strip_prefix("System: Pokemon Emerald cognitive decision pointer. Select the best option from raon_jev_head_options.\nUser: ")
                .and_then(|s| s.strip_suffix("\nAssistant:"))
                .expect("User JSON envelope");
            assert!(json_part.contains("[ \"YES\" , \"NO\" , \"GOTO_MAP:MAP_A\" ]"));
            let parsed: Value = serde_json::from_str(json_part).expect("valid JSON");
            assert_eq!(parsed["raon_jev_head_options"], json!(opts));
            assert_eq!(opt_spans.len(), 3);
            let b = text.as_bytes();
            for (opt, &(s, e)) in opts.iter().zip(&opt_spans) {
                assert_eq!(b[s - 1], b'"');
                assert_eq!(b[e], b'"');
                assert_eq!(&text[s..e], opt.as_str());
                assert_eq!(b[e + 1], b' ');
            }
            assert!(opt_spans.windows(2).all(|w| w[0].1 < w[1].0));
        }
    }
}
