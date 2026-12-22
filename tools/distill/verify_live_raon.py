"""Clean-room live checkpoint verification against offline KRAFTON/Raon-1-nano.

Loads ONLY:
  - C:\\Users\\lp\\.cache\\raon-1-nano-local (local_files_only=True)
  - pokemon-emerald-rust/models/raon_gemma_metric_head.safetensors
  - pokemon-emerald-rust/models/raon_text_tap_student.safetensors
  - pokemon-emerald-rust/shards/poke_bank.gdt1 & poke_bank_meta.json
ZERO EmbeddingGemma-2 imports or weights.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np
import torch
from safetensors.torch import load_file
from transformers import AutoModel, AutoTokenizer

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import distill_raon_tap_student as T  # noqa: E402
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
MODELS = ROOT / "pokemon-emerald-rust" / "models"
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
REPORTS = ROOT / "pokemon-emerald-rust" / "reports"
LOCAL_RAON = Path(r"C:\Users\lp\.cache\raon-1-nano-local")


def load_bank_protos() -> tuple[np.ndarray, list[str]]:
    meta = json.loads((SHARDS / "poke_bank_meta.json").read_text(encoding="utf-8"))
    names = meta["names"]
    data = (SHARDS / "poke_bank.gdt1").read_bytes()
    # GDT1 v2 header (32B): magic(4) + version(u32) + count(u32) + dim(u16) + pad(18)
    # Each entry: role_id(u8) + mode_group(u8) + pad(u16) + cohesion(f32) + key_hash(u64) + vec(dim*f32)
    assert len(data) >= 32 and data[:4] == b"GDT1", "invalid GDT1 header"
    count = int.from_bytes(data[8:12], "little")
    dim = int.from_bytes(data[12:14], "little")
    off = 32
    vecs = []
    for _ in range(count):
        off += 16  # 1+1+2+4+8
        v = np.frombuffer(data[off : off + dim * 4], dtype=np.float32).copy()
        off += dim * 4
        vecs.append(S.unit_64(v))
    return np.stack(vecs).astype(np.float32), names


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--input", type=str, default=None, help="Optional explicit checkpoint JSONL path")
    ap.add_argument("--min-agreement", type=float, default=0.85)
    ap.add_argument("--max-checkpoints", type=int, default=40)
    a = ap.parse_args()

    rows = []
    if a.input:
        cand_paths = [Path(a.input)]
    else:
        cand_paths = [
            REPORTS / fname
            for fname in (
                "live_obs_checkpoints_track2_v5.jsonl",
                "live_obs_checkpoints_track2.jsonl",
                "live_obs_checkpoints.jsonl",
            )
        ]
    for p in cand_paths:
        if p.exists():
            for line in p.read_text(encoding="utf-8").splitlines():
                if line.strip():
                    rows.append(json.loads(line))
            if not a.input:
                break
    # Deduplicate by (prompt, intent)
    seen = set()
    uniq = []
    for r in rows:
        k = (r["prompt"], r["intent"])
        if k not in seen:
            seen.add(k)
            uniq.append(r)
        if len(uniq) >= a.max_checkpoints:
            break
    if not uniq:
        raise SystemExit("No live checkpoints found")

    protos, names = load_bank_protos()
    protos_28 = protos[:28]
    wm = S.read_safetensors_f32(MODELS / "raon_gemma_metric_head.safetensors")
    stu_sd = load_file(str(MODELS / "raon_text_tap_student.safetensors"))
    student = T.RaonTextTapStudent()
    student.load_state_dict(stu_sd)
    student.eval()

    tok = AutoTokenizer.from_pretrained(str(LOCAL_RAON), trust_remote_code=True, local_files_only=True)
    model = AutoModel.from_pretrained(
        str(LOCAL_RAON),
        trust_remote_code=True,
        dtype=torch.bfloat16,
        low_cpu_mem_usage=True,
        local_files_only=True,
    )
    model.eval()

    cosines = []
    agrees = 0
    non_finite = 0
    details = []
    for r in uniq:
        full_prompt = f"{r['prompt']} [INTENT_BTN={r['intent']}] Decision:"
        ids = tok(full_prompt, return_tensors="pt")["input_ids"]
        with torch.no_grad():
            t_tap = model(input_ids=ids, use_cache=False).last_hidden_state[0, -1].float().numpy()
            x = torch.from_numpy(T.hash_obs_prompt_2048(full_prompt)).unsqueeze(0)
            s_tap = student(x)[0].numpy()
        if not (np.isfinite(t_tap).all() and np.isfinite(s_tap).all()):
            non_finite += 1
            continue
        cos = float(np.dot(t_tap, s_tap) / (np.linalg.norm(t_tap) * np.linalg.norm(s_tap) + 1e-12))
        cosines.append(cos)
        tq = S.metric_head_forward(wm, t_tap.astype(np.float32))
        sq = S.metric_head_forward(wm, s_tap.astype(np.float32))
        tp = int(np.argmax(tq @ protos_28.T))
        sp = int(np.argmax(sq @ protos_28.T))
        ok = tp == sp
        if ok:
            agrees += 1
        details.append({
            "stage": r.get("stage", ""),
            "tag": r.get("tag", ""),
            "intent": r.get("intent", ""),
            "tap_cosine": round(cos, 6),
            "teacher_proto": names[tp],
            "student_proto": names[sp],
            "agree": ok,
        })

    n = len(details)
    agreement = agrees / max(1, n)
    mean_cos = float(np.mean(cosines)) if cosines else 0.0
    passed = (agreement >= a.min_agreement) and (non_finite == 0) and (n > 0)
    rep = {
        "schema": "raon-live-checkpoint-report/1",
        "base_model": str(LOCAL_RAON),
        "checkpoints_evaluated": n,
        "mean_tap_cosine": round(mean_cos, 6),
        "teacher_student_proto_agreement": round(agreement, 6),
        "non_finite_count": non_finite,
        "runtime_requires_gemma2": False,
        "passed": passed,
        "details": details,
    }
    out_path = REPORTS / "raon_live_checkpoint_report.json"
    out_path.write_text(json.dumps(rep, indent=2), encoding="utf-8")
    print(f"verify_live_raon: n={n} mean_cos={mean_cos:.4f} agreement={agreement:.4f} non_finite={non_finite} passed={passed}")
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
