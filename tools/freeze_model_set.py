"""Write a frozen runtime model-set manifest for 50x stage validation."""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "pokemon-emerald-rust" / "reports" / "parallel" / "frozen_model_set.json"

ARTIFACTS = [
    "pokemon-emerald-rust/models/raon_jev_head.safetensors",
    "pokemon-emerald-rust/models/raon_jev_student.safetensors",
    "pokemon-emerald-rust/models/gemma_dense_poke_ui_head.safetensors",
    "pokemon-emerald-rust/models/poke_vision_student.safetensors",
    "pokemon-emerald-rust/models/raon_indoor_policy.safetensors",
    "pokemon-emerald-rust/models/poke_tile_vision.safetensors",
    "pokemon-emerald-rust/models/raon_vision_bridge.safetensors",
    "pokemon-emerald-rust/models/raon_gemma_metric_head.safetensors",
    "pokemon-emerald-rust/models/raon_text_tap_student.safetensors",
    "pokemon-emerald-rust/target/release/raon-pokepilot.exe",
    # Runtime/source files that affect stage behavior must also be frozen.
    "server/app.py",
    "utils/mapping/porymap_json_builder.py",
    "utils/mapping/porymap_state.py",
    "utils/mapping/ascii_map_loader.py",
    "pokemon_env/memory_reader.py",
    "tools/fast_server.py",
    "tools/run_parallel_stages.py",
    "tools/trace_stage_state.py",
    "tools/manual_review_snapshot.py",
]

REPORTS = [
    "pokemon-emerald-rust/models/raon_jev_head_report.json",
    "pokemon-emerald-rust/models/gemma_dense_train_report.json",
    "pokemon-emerald-rust/models/poke_vision_student_report.json",
    "pokemon-emerald-rust/models/raon_indoor_policy_report.json",
    "pokemon-emerald-rust/models/poke_tile_vision_report.json",
    "pokemon-emerald-rust/models/raon_vision_bridge_report.json",
    "pokemon-emerald-rust/models/raon_metric_train_report.json",
    "pokemon-emerald-rust/models/raon_tap_student_report.json",
]


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    artifacts = {}
    for rel in ARTIFACTS:
        p = ROOT / rel
        if not p.exists():
            raise SystemExit(f"missing artifact: {rel}")
        artifacts[rel] = {"sha256": sha256(p), "bytes": p.stat().st_size}
    reports = {}
    for rel in REPORTS:
        p = ROOT / rel
        if p.exists():
            reports[rel] = json.loads(p.read_text(encoding="utf-8"))
    manifest = {
        "schema": "frozen-model-set/1",
        "artifacts": artifacts,
        "reports": reports,
        "dataset": {
            "jev": "pokemon-emerald-rust/shards/hoenn_jev_dataset.jsonl",
            "ui": "pokemon-emerald-rust/shards/live_emerald_frames_v4.npz",
            "split_audit": "pokemon-emerald-rust/reports/split_leakage_audit.json",
        },
        "runtime": {
            "turbo": "50x",
            "slam": False,
            "jev_advisory_scale": 0.5,
            "jev_goto_map_macro_target": "stall_blocked_only",
            "empty_party_dialog_requires_ram_text": True,
            "empty_party_transient_map_wait": True,
            "strong_visual_dialog_evidence": "dialog_wait_spinner_score_0.80_bottom_geometry",
            "post_clock_empty_party_wall_sweep": False,
            "arrival_warp_tile_cooldown_steps": 12,
            "trainer_is_not_service_attendant": True,
            "gym_coord_trigger_tiles": True,
            "full_object_event_template_reader": True,
            "dead_end_room_goto_map_exclusion": True,
            "indoor_policy_requires_no_sds_goal": True,
            "automatic_watchdog": False,
            "manual_review_interval_seconds": 60,
            "manual_review_protocol": "MANUAL_REVIEW_PROTOCOL.md",
            "progress_percentage_reporting": "official_clear_and_live_run",
        },
        "validation_groups": [
            {"stages": ["stage_01", "stage_02", "stage_03"], "base_port": 8001, "jev_port": 8765},
            {"stages": ["stage_04", "stage_05", "stage_06"], "base_port": 8011, "jev_port": 8766},
            {"stages": ["stage_07", "stage_08", "stage_09"], "base_port": 8021, "jev_port": 8767},
        ],
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    print(json.dumps({k: manifest[k] for k in ("schema", "runtime", "validation_groups")}, indent=2))
    print(f"wrote {OUT}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
