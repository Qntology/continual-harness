"""Create an all-fit view of a split dataset after holdout evaluation.

Pixels/labels/source groups are unchanged; only train/validation flags are
cleared so the final deployment model can see every real source image.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("input", type=Path)
    ap.add_argument("output", type=Path)
    args = ap.parse_args()
    z = np.load(args.input, allow_pickle=False)
    arrays = {k: z[k] for k in z.files}
    arrays["is_val"] = np.zeros(len(arrays["labels"]), dtype=bool)
    arrays["crop_is_val"] = np.zeros(len(arrays["crop_pos"]), dtype=bool)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(args.output, **arrays)
    summary = {
        "source": str(args.input),
        "frames": int(len(arrays["labels"])),
        "val_frames": 0,
        "purpose": "final_all_source_refit_after_holdout_evaluation",
    }
    args.output.with_suffix(".json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())