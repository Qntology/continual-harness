"""Evaluate a UI head on the source-disjoint live v4 split.

Uses the existing vision student and the same numpy inference path as the live
scout, so two head artifacts can be compared on identical frames.
"""
from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import numpy as np
import torch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import distill_poke_vision_student as DV  # noqa: E402
import poke_shard_dump as P  # noqa: E402
import shard_io as S  # noqa: E402

ROOT = HERE.parents[1]
MODELS = ROOT / "pokemon-emerald-rust" / "models"
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--head", type=Path, default=MODELS / "gemma_dense_poke_ui_head.safetensors")
    ap.add_argument("--student", type=Path, default=MODELS / "poke_vision_student.safetensors")
    ap.add_argument("--data", type=Path, default=SHARDS / "live_emerald_frames_v4.npz")
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()

    z = np.load(args.data, allow_pickle=False)
    rgb = z["rgb_168x112"]
    labels = z["labels"].astype(np.int64)
    is_val = z["is_val"].astype(bool)
    groups = z["split_group"].astype(str)

    stu = DV.PokeVisionStudent()
    wsd = S.read_safetensors_f32(args.student)
    stu.load_state_dict({
        (k.replace(".weight", "") if k.endswith(("norm.weight", "norm1.weight", "norm2.weight")) else k): torch.from_numpy(v)
        for k, v in wsd.items()
    })
    stu.eval()
    wd = S.read_safetensors_f32(args.head)
    protos = np.load(SHARDS / "gemma2_vision_teacher.npz", allow_pickle=False)["protos"].astype(np.float32)

    pred = np.empty(len(labels), dtype=np.int64)
    with torch.no_grad():
        for start in range(0, len(rgb), 64):
            feats = DV.extract_184_batch(rgb[start : start + 64])
            taps = stu(feats).numpy()
            for j, tap in enumerate(taps):
                out = S.dense_patch_head_forward(wd, tap, (4, 6), [])
                pred[start + j] = int(np.argmax(out["pooled_768"] @ protos.T))

    ok = pred == labels

    def acc(mask: np.ndarray) -> float:
        return round(float(ok[mask].mean()), 6) if mask.any() else 0.0

    inv_pid = {int(v): k for k, v in P.PID.items()}
    per_class = {}
    for lab in sorted(set(labels[is_val].tolist())):
        per_class[inv_pid.get(int(lab), str(lab))] = acc(is_val & (labels == lab))
    field_id = int(P.PID["field_path_progress"])
    false_ui_ids = [int(P.PID[k]) for k in ("dialog_wait_spinner", "modal_confirm_yes", "modal_cancel_no")]
    field_val = is_val & (labels == field_id)
    report = {
        "head": str(args.head),
        "student": str(args.student),
        "data": str(args.data),
        "split_strategy": "v3_contiguous_run_and_ui_whole_source_tag",
        "all_top1": acc(np.ones(len(labels), dtype=bool)),
        "train_top1": acc(~is_val),
        "val_top1": acc(is_val),
        "v3_run_val_top1": acc(is_val & np.char.startswith(groups, "v3_run_")),
        "ui_source_val_top1": acc(is_val & np.char.startswith(groups, "ui_")),
        "field_val_false_ui_rate": round(float(np.isin(pred[field_val], false_ui_ids).mean()), 6) if field_val.any() else 0.0,
        "per_class_val_top1": per_class,
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())