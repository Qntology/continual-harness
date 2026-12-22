"""Audit train/validation split integrity for JEV and live UI datasets.

Fails when the same canonical map (JEV) or the same source group (UI) occurs
on both sides of the split, or when a group's `is_val` flags disagree.
"""
from __future__ import annotations

import json
from collections import defaultdict
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
JEV = ROOT / "pokemon-emerald-rust" / "shards" / "hoenn_jev_dataset.jsonl"
UI = ROOT / "pokemon-emerald-rust" / "shards" / "live_emerald_frames_v4.npz"


def canon(raw: object) -> str:
    up = str(raw or "").strip().upper()
    if up.startswith("MAP_"):
        up = up[4:]
    key = "".join(c for c in up if c.isascii() and c.isalnum())
    return key[:-3] if key.endswith("ALT") else key


def audit_jev() -> dict[str, int]:
    rows = [json.loads(line) for line in JEV.read_text(encoding="utf-8").splitlines() if line.strip()]
    by_map: dict[str, set[str]] = defaultdict(set)
    by_yes_no: dict[tuple[str, str, str], set[str]] = defaultdict(set)
    for row in rows:
        group = str(row.get("split_group", ""))
        assert group.startswith("fold_"), f"missing JEV split_group: {row.get('category')}"
        assert bool(row.get("is_val")) == (group == "fold_0"), "JEV is_val/split_group mismatch"
        facts = row.get("facts") or {}
        mk = canon(facts.get("map", ""))
        by_map[mk].add(group)
        if row.get("category") == "yes_no":
            key = (mk, str(facts.get("dlg", "")), str(row.get("gold_opt", "")))
            by_yes_no[key].add(group)
    bad_maps = {m: g for m, g in by_map.items() if len(g) > 1}
    bad_yes_no = {k: g for k, g in by_yes_no.items() if len(g) > 1}
    assert not bad_maps, f"JEV maps on both splits: {list(bad_maps.items())[:3]}"
    assert not bad_yes_no, f"JEV yes/no variants on both splits: {list(bad_yes_no.items())[:3]}"
    return {
        "jev_rows": len(rows),
        "jev_maps": len(by_map),
        "jev_yes_no_groups": len(by_yes_no),
        "jev_val_rows": sum(bool(r.get("is_val")) for r in rows),
    }


def audit_ui() -> dict[str, int]:
    z = np.load(UI, allow_pickle=False)
    groups = z["split_group"].astype(str)
    is_val = z["is_val"].astype(bool)
    by_group: dict[str, set[bool]] = defaultdict(set)
    for group, val in zip(groups.tolist(), is_val.tolist()):
        by_group[str(group)].add(bool(val))
    bad = {g: v for g, v in by_group.items() if len(v) > 1}
    assert not bad, f"UI source groups on both splits: {list(bad.items())[:3]}"
    return {
        "ui_frames": len(groups),
        "ui_source_groups": len(by_group),
        "ui_val_frames": int(is_val.sum()),
        "ui_val_groups": len({g for g, v in by_group.items() if v == {True}}),
    }


def main() -> int:
    result = {**audit_jev(), **audit_ui()}
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())