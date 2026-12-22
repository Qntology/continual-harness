"""Clean-room audit + Hugging Face upload to Qntology/raon-1-poke-decision.

Reads HF_TOKEN strictly from env `HF_TOKEN` (never persisted to any file or log).
Refuses to run unless emerald_rom_benchmark_report.json (7/7 stages), diag_gate_report.json, and raon_live_checkpoint_report.json all pass.
Model card README.md intentionally contains ONLY the license & base-model reference per user directive.
"""
from __future__ import annotations

import json
import os
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
CUSTOM = ROOT / "pokemon-emerald-rust"
MODELS = CUSTOM / "models"
SHARDS = CUSTOM / "shards"
REPORTS = CUSTOM / "reports"
STAGE_DIR = REPORTS / "hf_release"
RAON_LOCAL = Path(os.environ.get("RAON_LOCAL", str(Path.home() / ".cache" / "raon-1-nano-local")))

sys.path.insert(0, str(HERE))
import poke_vha as V  # noqa: E402
import shard_io as S  # noqa: E402

REPO_ID = "Qntology/raon-1-poke-decision"
FORBIDDEN_SUFFIXES = (".pt", ".pth", ".pkl", ".pickle", ".gba", ".gbc", ".gb", ".sav", ".png", ".jpg")

README_LICENSE_ONLY = """---
license: apache-2.0
base_model: KRAFTON/Raon-1-nano
---

# raon-1-poke-decision

## License & Reference

- Licensed under the **Apache License 2.0** (`LICENSE`).
- Derived using base model reference: [KRAFTON/Raon-1-nano](https://huggingface.co/KRAFTON/Raon-1-nano) (Apache License 2.0).
"""


def main() -> int:
    tok = os.environ.get("HF_TOKEN")
    if not tok:
        raise SystemExit("HF_TOKEN env var is required (pass via process env only)")

    bench = json.loads((REPORTS / "emerald_rom_benchmark_report.json").read_text())
    diag = json.loads((REPORTS / "diag_gate_report.json").read_text())
    m_rep = json.loads((MODELS / "raon_metric_train_report.json").read_text())
    d_rep = json.loads((MODELS / "gemma_dense_train_report.json").read_text())
    l_rep = json.loads((REPORTS / "raon_live_checkpoint_report.json").read_text())
    assert bench.get("all_passed") and bench.get("stages_passed") == 7, "Emerald ROM benchmark must pass 7/7 before upload!"
    assert diag.get("all_passed"), "diag_gate_report.json must pass all gates before upload!"
    assert l_rep.get("passed"), "raon_live_checkpoint_report.json must pass before upload!"

    if STAGE_DIR.exists():
        shutil.rmtree(STAGE_DIR)
    STAGE_DIR.mkdir(parents=True, exist_ok=True)

    copies = [
        (MODELS / "raon_gemma_metric_head.safetensors", STAGE_DIR / "raon_gemma_metric_head.safetensors"),
        (MODELS / "gemma_dense_poke_ui_head.safetensors", STAGE_DIR / "gemma_dense_poke_ui_head.safetensors"),
        (SHARDS / "poke_bank.gdt1", STAGE_DIR / "poke_bank.gdt1"),
        (SHARDS / "poke_bank_meta.json", STAGE_DIR / "poke_bank_meta.json"),
    ]
    if (RAON_LOCAL / "LICENSE").exists():
        copies.append((RAON_LOCAL / "LICENSE", STAGE_DIR / "LICENSE"))
    for src, dst in copies:
        shutil.copy2(src, dst)

    cfg = {
        "model_type": "raon-1-poke-decision",
        "base_model": "KRAFTON/Raon-1-nano",
        "license": "apache-2.0",
        "base_hidden_size": 1536,
        "dtype": "float32",
        "mrl_dim": 256,
        "metric_head": {"file": "raon_gemma_metric_head.safetensors", "in_dim": 1536, "hidden_dim": 2824, "out_dim": 768,
                        "in_norm": True, "param_count": m_rep["param_count"]},
        "dense_patch_head": {"file": "gemma_dense_poke_ui_head.safetensors", "in_dim": 768, "out_dim": 768, "num_heads": 4,
                             "mlp_hidden": 2304, "param_count": d_rep["param_count"]},
        "prototype_bank": {"file": "poke_bank.gdt1", "dim": 768, "entries": 32, "mode_groups": 8},
    }
    (STAGE_DIR / "config.json").write_text(json.dumps(cfg, indent=2))
    (STAGE_DIR / "README.md").write_text(README_LICENSE_ONLY, encoding="utf-8")

    # Strict pre-upload clean-room audit
    for p in STAGE_DIR.iterdir():
        if p.suffix.lower() in FORBIDDEN_SUFFIXES:
            raise SystemExit(f"forbidden staged file: {p}")
        if p.suffix == ".safetensors":
            S.read_safetensors_f32(p)
            assert V.count_f16(p) == 0, p
        txt = p.read_text(encoding="utf-8", errors="ignore") if p.suffix in (".json", ".md") else ""
        if "hf_" in txt:
            raise SystemExit(f"potential secret string in {p}")

    from huggingface_hub import HfApi
    api = HfApi(token=tok)
    api.create_repo(repo_id=REPO_ID, repo_type="model", exist_ok=True)
    api.upload_folder(folder_path=str(STAGE_DIR), repo_id=REPO_ID, repo_type="model",
                      commit_message="Upload raon-1-poke-decision (Apache-2.0)")
    info = api.model_info(REPO_ID, files_metadata=True)
    remote = {s.rfilename: s.size for s in (info.siblings or [])}
    for p in STAGE_DIR.iterdir():
        assert p.name in remote and remote[p.name] == p.stat().st_size, f"mismatch {p.name}: {remote.get(p.name)} vs {p.stat().st_size}"
    print(f"UPLOAD VERIFIED: https://huggingface.co/{REPO_ID} ({len(list(STAGE_DIR.iterdir()))} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
