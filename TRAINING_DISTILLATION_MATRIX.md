# Training, Distillation, and Compute Coverage

Last updated: 2026-12-19

This document defines what "GPU support" and "training/distillation coverage" mean. A runtime
GPU inference path, a successful GPU smoke test, and a fully GPU-trained/validated model are
three different states.

## Status definitions

- `runtime_gpu`: the exported artifact is used by the Vulkan/Candle runtime.
- `gpu_smoke_only`: a small backward/optimizer test passed on Vulkan; the real model has not
  been trained or validated on GPU.
- `cpu_training`: the current training/distillation script runs on CPU PyTorch.
- `candidate_training`: a candidate is currently training; no final artifact yet.
- `not_retrained`: the artifact was not retrained in the current improvement cycle.
- `rejected_rolled_back`: a candidate was trained and rejected; the prior artifact is active.
- `gpu_port_pending`: the real training loop has not yet been ported and validated on GPU.

## Coverage matrix

| Component | Training/distillation script | Current artifact state | Compute state | Validation state |
|---|---|---|---|---|
| JEV head | `train_raon_jev_head.py` | Active 1,132-row baseline; 1,552-row candidates rejected | CPU PyTorch; GPU port pending | Yes/No and scenario split repaired; candidates rejected |
| JEV student | `train_raon_jev_head.py` | Active baseline; candidates rejected | CPU PyTorch; GPU port pending | Same JEV gate |
| JEV hidden-state cache | `extract_jev_raon_cache.py` | Existing cache | Vulkan extraction path exists; CPU HF fallback | Extraction, not training |
| UI head | `distill_poke_vision_student.py` | Active baseline restored; 10/80-epoch source-disjoint candidates rejected | DirectML path validated end-to-end; GPU training retained for future data | 80-epoch `ui_source_val_top1=0.6934`; candidates rejected |
| Vision student | `distill_poke_vision_student.py` | Active baseline, not retrained in this cycle | CPU PyTorch; GPU port pending | Same teacher data; no new live-data student objective |
| Indoor policy | `train_indoor_policy.py` | Active 1,132-sample baseline; map-disjoint/invariant/dropout candidates rejected | CPU PyTorch; GPU port pending | Map-transfer candidates rejected |
| Tile vision | `train_tile_vision.py` | Regenerated artifact, not used with SLAM off | CUDA branch exists, but current torch is CPU-only | `val_top1=0.9732`; not active navigation |
| Text tap student | `distill_raon_tap_student.py` | Existing artifact, not retrained in this cycle | CPU PyTorch; GPU port pending | `val_e2e_top1_768=0.973077` |
| Gemma metric head | `distill_raon_metric_head.py` | Existing artifact, not retrained in this cycle | CPU PyTorch; GPU port pending | `val_top1_768=1.0` |
| Vision bridge | `distill_raon_vision_bridge.py` | Existing artifact, not retrained in this cycle | CPU PyTorch; GPU port pending | `val_mm_top1=0.957692` |
| Teacher extraction | `extract_gemma2_teacher.py`, `extract_raon_taps.py`, `extract_cognitive_raon_cache.py` | Existing teacher caches | CPU HF extraction | Not training |
| Runtime inference | `candle_gpu.rs`, `pilot.rs`, `jev_vulkan.rs` | Active runtime path | RX 6600 Vulkan/Candle | Runtime parity/unit tests |
| GPU training backend | `vulkan_train_smoke.rs`; DirectML UI-head benchmark | Smoke test plus UI-head forward/backward benchmark | Vulkan AdamW passed; DirectML batch-128 UI-head step ~2.82x faster than CPU in local benchmark | `vulkan_adamw_value=4.1609926`; full-model GPU training still requires validation |

## DirectML benchmark notes

- A local UI-head forward/backward benchmark at batch 128 measured about **3.55x** speedup
  over CPU on the RX 6600 after replacing DirectML-unsupported fallback operations. This is a
  microbenchmark, not an end-to-end training result.
- DirectML required a device-safe `torch.eye` creation fix in `poke_vha.py`, power-iteration
  spectral normalization instead of SVD, a non-`lerp` AdamW, and batched calibration/evaluation.
- A 30-epoch DirectML candidate reached epoch 30 but hit calibration VRAM OOM before export;
  batched norm/pooled calibration fixed the OOM.
- The historical script default was 80 epochs; the active baseline report does not record its
  exact epoch count. The 80-epoch source-disjoint candidate also failed
  (`ui_source_val_top1=0.6934`), so epoch count alone does not resolve the gap.
- The failure is concentrated in `modal_cancel_no`, `shop_safe_buy_single`, and
  `modal_confirm_yes`; more diverse source images are required before retraining.

## What is not yet covered

- Not every training/distillation script has been ported to GPU.
- The Vulkan smoke test does not prove that the UI head, JEV head, bridge, or metric head can
  train on GPU with all required operators and acceptable memory use.
- The vision student, text tap student, metric head, and vision bridge were not retrained in
  this cycle.
- UI source-disjoint candidates were rejected and the active baseline restored; future
  retraining needs more diverse source images for the failed modal/shop classes.
- No final fixed-set 50x stage validation has been run with the new model/policy set.

## GPU port order

1. **Small MLPs first**: indoor policy, JEV head/student.
2. **Medium vision models**: tile vision and vision student.
3. **Large heads**: UI head, metric head, vision bridge.
4. **Teacher extraction**: only where a Vulkan path is already supported or a faithful port is
   practical; otherwise keep CPU extraction and document it.

## GPU port acceptance criteria

For each component, the GPU path must provide:

- identical dataset, split, seed, architecture, and hyperparameters
- forward/loss parity against the CPU implementation within a documented tolerance
- successful backward and optimizer steps with finite gradients
- exported F32 safetensors with the same tensor names and shapes
- the same holdout metrics as the CPU candidate, or a documented reason for any difference
- peak memory and epoch-time measurements
- a separate candidate artifact and report; the active model is not overwritten

If an operator is unsupported or memory is insufficient, keep that component on CPU and record
the limitation. Do not describe the whole pipeline as GPU-trained until every component in the
active model set has passed this gate.

## Distillation data rules

- Synthetic scenes, real frames, Fly trajectories, and teacher caches are versioned separately.
- Real-frame validation uses source/run-disjoint splits.
- Teacher caches are not validation labels for the same source images they trained on.
- A student is retrained only when its teacher/data/objective changes; otherwise the active
  student is retained and recorded as `not_retrained`.
- Final deployment uses an all-source refit after holdout evaluation, with the holdout report
  retained separately.