"""Manual developer play with synchronized RAM/UI/map/action evidence.

This is development-only tooling. It writes to pokemon-emerald-rust/reports/manual/<session>/
and never writes the harness stage traces under reports/parallel/.
"""
from __future__ import annotations

import argparse
import io
import json
import sys
import time
import urllib.request
from collections import Counter
from pathlib import Path
from typing import Any

from PIL import Image
import numpy as np

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_OUT = ROOT / "pokemon-emerald-rust" / "reports" / "manual"


def get_json(base: str, path: str, timeout: float = 5.0) -> dict[str, Any]:
    with urllib.request.urlopen(base + path, timeout=timeout) as resp:
        return json.load(resp)


def post_json(base: str, path: str, payload: dict[str, Any], timeout: float = 10.0) -> dict[str, Any]:
    req = urllib.request.Request(
        base + path,
        data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.load(resp)


def frame_features(rgb: np.ndarray) -> dict[str, float]:
    h, w = rgb.shape[:2]
    luma = 0.299 * rgb[:, :, 0] + 0.587 * rgb[:, :, 1] + 0.114 * rgb[:, :, 2]
    mean_luma = float(luma.mean() / 255.0)
    bl = luma[3 * h // 4 : 19 * h // 20, w // 20 : 9 * w // 20]
    br = luma[3 * h // 4 : 19 * h // 20, 11 * w // 20 : 19 * w // 20]
    wy0, wy1 = 74 * h // 100, 95 * h // 100
    wx0, wx1 = 5 * w // 100, 95 * w // 100
    white = rgb[wy0:wy1, wx0:wx1]
    white_frac = float(np.mean(np.all(white >= 232, axis=2))) if white.size else 0.0
    ur = rgb[42 * h // 100 : 68 * h // 100, 65 * w // 100 : 92 * w // 100]
    upper_right_white = float(np.mean(np.all(ur >= 232, axis=2))) if ur.size else 0.0
    upper = luma[18 * h // 100 : 35 * h // 100, 5 * w // 100 : 50 * w // 100]
    upper_text = float(np.mean(upper < 100)) if upper.size else 0.0
    return {
        "mean_luma": round(mean_luma, 6),
        "bottom_left_luma": round(float(bl.mean() / 255.0), 6),
        "bottom_right_luma": round(float(br.mean() / 255.0), 6),
        "bottom_white_frac": round(white_frac, 6),
        "upper_right_white_frac": round(upper_right_white, 6),
        "upper_text_frac": round(upper_text, 6),
    }


class UIClassifier:
    def __init__(self) -> None:
        import torch

        self.torch = torch
        here = ROOT / "tools" / "distill"
        sys.path.insert(0, str(here))
        import distill_poke_vision_student as DV
        import poke_shard_dump as P
        import shard_io as S

        self.DV, self.P, self.S = DV, P, S
        models = ROOT / "pokemon-emerald-rust" / "models"
        shards = ROOT / "pokemon-emerald-rust" / "shards"
        self.student = DV.PokeVisionStudent()
        wsd = S.read_safetensors_f32(models / "poke_vision_student.safetensors")
        self.student.load_state_dict(
            {
                (k.replace(".weight", "") if k.endswith(("norm.weight", "norm1.weight", "norm2.weight")) else k): torch.from_numpy(v)
                for k, v in wsd.items()
            }
        )
        self.student.eval()
        self.head = S.read_safetensors_f32(models / "gemma_dense_poke_ui_head.safetensors")
        self.protos = np.load(shards / "gemma2_vision_teacher.npz", allow_pickle=False)["protos"].astype(np.float32)
        self.inv = {int(v): k for k, v in P.PID.items()}

    def predict(self, image: Image.Image) -> dict[str, Any]:
        rgb = np.asarray(image.convert("RGB").resize((168, 112)), dtype=np.uint8)[None]
        with self.torch.no_grad():
            taps = self.student(self.DV.extract_184_batch(rgb)).numpy()
            out = self.S.dense_patch_head_forward(self.head, taps[0], (4, 6), [])
            scores = out["pooled_768"] @ self.protos.T
        top = np.argsort(-scores)[:5]
        top3 = [{"name": self.inv.get(int(i), str(i)), "score": round(float(scores[i]), 6)} for i in top[:3]]
        best = int(top[0])
        second = float(scores[top[1]]) if len(top) > 1 else 0.0
        return {
            "top1": self.inv.get(best, str(best)),
            "score": round(float(scores[best]), 6),
            "margin": round(float(scores[best] - second), 6),
            "top3": top3,
        }


def compact_state(st: dict[str, Any], frame_rel: str, visual: dict[str, Any]) -> dict[str, Any]:
    player = st.get("player") or {}
    game = st.get("game") or {}
    map_info = st.get("map") or {}
    pory = map_info.get("porymap") or {}
    return {
        "location": player.get("location"),
        "position": player.get("position"),
        "money": game.get("money", player.get("money")),
        "badges": game.get("badges"),
        "party": [
            {
                "species": p.get("species_name") or p.get("species"),
                "level": p.get("level"),
                "hp": p.get("current_hp"),
                "max_hp": p.get("max_hp"),
                "status": p.get("status"),
                "moves": p.get("moves"),
                "move_pp": p.get("move_pp"),
            }
            for p in (player.get("party") or game.get("party") or [])
            if isinstance(p, dict)
        ],
        "inventory": player.get("inventory") or game.get("items") or {},
        "dialog": game.get("dialog_text"),
        "in_battle": bool(game.get("is_in_battle") or game.get("in_battle")),
        "battle_info": game.get("battle_info"),
        "game_state": game.get("game_state"),
        "progress": game.get("progress_context") or {},
        "map": {
            "source": map_info.get("map_source"),
            "dimensions": pory.get("dimensions"),
            "ascii": pory.get("ascii"),
            "warps": pory.get("warps"),
            "objects": pory.get("objects"),
            "runtime_objects": map_info.get("object_events"),
        },
        "frame": frame_rel,
        "visual": visual,
    }


def diff_summary(before: dict[str, Any], after: dict[str, Any]) -> dict[str, Any]:
    keys = ["location", "position", "money", "badges", "party", "inventory", "dialog", "in_battle", "battle_info", "game_state", "progress"]
    return {k: {"before": before.get(k), "after": after.get(k)} for k in keys if before.get(k) != after.get(k)}


def frame_delta(before_rgb: np.ndarray, after_rgb: np.ndarray) -> dict[str, Any]:
    """Compare consecutive frames so advancing visual dialogs are not called locked."""
    if before_rgb.shape != after_rgb.shape:
        return {"changed": True, "mean_abs_diff": 255.0, "changed_frac": 1.0}
    diff = np.abs(before_rgb.astype(np.int16) - after_rgb.astype(np.int16))
    pixel_diff = np.max(diff, axis=2)
    changed_frac = float(np.mean(pixel_diff >= 8))
    mean_abs = float(np.mean(diff))
    return {
        "changed": bool(changed_frac >= 0.002 or mean_abs >= 0.5),
        "mean_abs_diff": round(mean_abs, 4),
        "changed_frac": round(changed_frac, 6),
    }


def outcome_for(
    button: str,
    before: dict[str, Any],
    after: dict[str, Any],
    executed: bool,
    frame_changed: bool = True,
) -> str:
    if not executed:
        return "not_executed"
    if before.get("location") != after.get("location"):
        return "map_transition"
    if before.get("in_battle") != after.get("in_battle"):
        return "battle_transition"
    if before.get("dialog") != after.get("dialog"):
        return "dialog_change"
    if any(before.get(k) != after.get(k) for k in ("badges", "party", "inventory", "money", "progress")):
        return "progression_state_change"
    if before.get("position") != after.get("position"):
        return "moved"
    vis_b = before.get("visual", {})
    vis_a = after.get("visual", {})
    after_dialog_box = bool(
        vis_a.get("bottom_white_frac", 0.0) >= 0.55
        and vis_a.get("bottom_left_luma", 0.0) >= 0.80
        and vis_a.get("bottom_right_luma", 0.0) >= 0.80
    )
    # A persistent visual dialog box is only "blocked" when the frame itself did
    # not change. Advancing text pages still show the same UI prototype.
    # Page turns can temporarily drop dialog_wait_spinner below 0.80, so a
    # low-confidence page with the same bottom box is still dialog progress,
    # not a cleared dialog.
    if vis_b.get("strong_visual_dialog") or vis_a.get("strong_visual_dialog"):
        if frame_changed:
            if vis_a.get("strong_visual_dialog") or after_dialog_box:
                return "visual_dialog_advanced"
            return "visual_dialog_cleared"
        if vis_a.get("strong_visual_dialog") or after_dialog_box:
            return "blocked_visual_dialog"
    return "no_state_change"


def hints_for(
    button: str,
    before: dict[str, Any],
    after: dict[str, Any],
    outcome: str,
    executed: bool,
    frame_changed: bool = True,
) -> list[str]:
    hints: list[str] = []
    vis_b = before.get("visual", {})
    vis_a = after.get("visual", {})
    if not executed:
        hints.append("input_not_executed_check_queue_and_server")
    if outcome == "no_state_change":
        hints.append("no_state_change_do_not_repeat_without_new_evidence")
    if outcome == "blocked_visual_dialog":
        hints.append("visual_dialog_lock_unchanged_frame")
        hints.append("visual_dialog_lock_without_ram_text")
    if outcome == "visual_dialog_advanced":
        hints.append("visual_dialog_page_changed_continue")
    if outcome == "visual_dialog_cleared":
        hints.append("visual_dialog_cleared_verify_next_frame")
    if button in {"UP", "DOWN", "LEFT", "RIGHT"} and outcome == "no_state_change":
        hints.append("collision_or_script_lock")
    if (
        button == "A"
        and vis_b.get("strong_visual_dialog")
        and vis_a.get("strong_visual_dialog")
        and not frame_changed
    ):
        hints.append("a_did_not_clear_visual_dialog")
    if button == "B" and vis_b.get("strong_visual_dialog") and not vis_a.get("strong_visual_dialog"):
        hints.append("b_may_close_visual_dialog")
    if outcome == "map_transition":
        hints.append("record_transition_for_progression")
    if outcome == "battle_transition":
        hints.append("battle_transition_verify_party_hp_pp_and_result")
    if outcome == "progression_state_change":
        hints.append("verify_badge_party_item_money_delta")
    return hints


def write_markdown(session_dir: Path, meta: dict[str, Any]) -> None:
    actions = []
    ap = session_dir / "actions.jsonl"
    if ap.exists():
        for line in ap.read_text(encoding="utf-8").splitlines():
            try:
                actions.append(json.loads(line))
            except json.JSONDecodeError:
                pass
    states: dict[str, dict[str, Any]] = {}
    sp = session_dir / "states.jsonl"
    if sp.exists():
        for line in sp.read_text(encoding="utf-8").splitlines():
            try:
                s = json.loads(line)
                states[s["state_id"]] = s["state"]
            except (json.JSONDecodeError, KeyError):
                pass
    transitions = [a for a in actions if a.get("outcome") == "map_transition"]
    hints = Counter(h for a in actions for h in (a.get("improvement_hints") or []))
    last = actions[-1] if actions else None
    lines = [
        f"# Manual Play Session: {meta['session']}",
        "",
        f"- control_mode: `{meta.get('control_mode', 'manual')}`",
        f"- port: `{meta.get('port')}`",
        f"- started_at: `{meta.get('started_at')}`",
        f"- actions: `{len(actions)}`",
        f"- map_transitions: `{len(transitions)}`",
        "",
        "## Progression Summary",
        "",
    ]
    if transitions:
        for a in transitions:
            b = states.get(a["before_state_id"], {})
            c = states.get(a["after_state_id"], {})
            lines.append(f"- `{b.get('location')}` -> `{c.get('location')}` via `{a.get('button')}`")
    else:
        lines.append("- No map transitions recorded yet.")
    if last:
        end = states.get(last["after_state_id"], {})
        lines += [
            "",
            "## Latest State",
            "",
            f"- location: `{end.get('location')}`",
            f"- position: `{end.get('position')}`",
            f"- badges: `{end.get('badges')}`",
            f"- party: `{end.get('party')}`",
            f"- money: `{end.get('money')}`",
            f"- inventory: `{end.get('inventory')}`",
            f"- dialog: `{end.get('dialog')}`",
            f"- in_battle: `{end.get('in_battle')}`",
        ]
    lines += ["", "## Action Timeline", "", "| step | button | before | after | UI top1 | outcome | hints |", "|---|---|---|---|---|---|---|"]
    for a in actions:
        b = states.get(a["before_state_id"], {})
        c = states.get(a["after_state_id"], {})
        ui = (c.get("visual", {}).get("ui") or {}).get("top1")
        lines.append(
            f"| {a['step']} | {a['button']} | {b.get('location')} {b.get('position')} | {c.get('location')} {c.get('position')} | {ui} | {a['outcome']} | {', '.join(a.get('improvement_hints') or [])} |"
        )
    lines += ["", "## Improvement Notes", ""]
    if hints:
        for hint, count in hints.most_common():
            lines.append(f"- `{hint}` x{count}")
    else:
        lines.append("- No improvement hints yet.")
    lines += [
        "",
        "## Next Review Steps",
        "",
        "1. Compare the same state against SDS goal selection, JEV options, and neural policy output.",
        "2. Record a concrete before/after hypothesis before changing runtime code.",
        "3. Add or update regression tests, then check side effects across all affected stages.",
        "4. Re-run clean 50x validation with a newly frozen model set; manual Fly/play evidence is development-only.",
    ]
    (session_dir / "session.md").write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=8001)
    ap.add_argument("--session", required=True)
    ap.add_argument("--buttons", default="")
    ap.add_argument("--out-root", type=Path, default=DEFAULT_OUT)
    ap.add_argument("--delay", type=float, default=0.20)
    ap.add_argument("--no-ui", action="store_true")
    args = ap.parse_args()

    session_dir = args.out_root / args.session
    frames_dir = session_dir / "frames"
    frames_dir.mkdir(parents=True, exist_ok=True)
    meta_path = session_dir / "session.json"
    if meta_path.exists():
        meta = json.loads(meta_path.read_text(encoding="utf-8"))
    else:
        meta = {
            "session": args.session,
            "control_mode": "manual",
            "port": args.port,
            "started_at": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
            "next_state_index": 0,
            "next_step": 0,
        }
    base = f"http://127.0.0.1:{args.port}"
    source = f"manual_{args.session}"
    classifier = None if args.no_ui else UIClassifier()

    def capture(label: str) -> tuple[dict[str, Any], str, np.ndarray]:
        st = get_json(base, "/state")
        raw = st.get("visual", {}).get("screenshot_base64") or ""
        image = Image.open(io.BytesIO(__import__("base64").b64decode(raw))).convert("RGB")
        rgb = np.asarray(image)
        visual = frame_features(rgb)
        if classifier is not None:
            visual["ui"] = classifier.predict(image)
            top1 = visual["ui"]["top1"]
            score = visual["ui"]["score"]
            geometry = bool(
                visual["bottom_white_frac"] >= 0.55
                and visual["bottom_left_luma"] >= 0.80
                and visual["bottom_right_luma"] >= 0.80
            )
            # Mirror pilot.rs strong_visual_dialog_evidence high tier. The manual
            # logger does not compute the Rust bottom-arena family, so the lower
            # 0.60..0.80 tier is intentionally not claimed here.
            visual["strong_visual_dialog"] = bool(
                top1 == "dialog_wait_spinner"
                and geometry
                and score >= 0.80
            )
            visual["visual_yes_no"] = bool(
                top1 == "dialog_wait_spinner"
                and geometry
                and 0.35 <= visual["upper_right_white_frac"] <= 0.75
            )
            visual["bright_editor"] = None
            if (
                visual["mean_luma"] >= 0.75
                and visual["bottom_white_frac"] >= 0.55
                and 0.25 <= visual["upper_right_white_frac"] <= 0.75
            ):
                if top1 == "modal_confirm_yes":
                    visual["bright_editor"] = (
                        "confirm" if visual["bottom_white_frac"] >= 0.80 else "main"
                    )
                elif top1 == "modal_cancel_no" and visual["bottom_white_frac"] < 0.80:
                    visual["bright_editor"] = "confirm"
                elif (
                    top1 == "field_path_progress"
                    and visual["mean_luma"] >= 0.84
                    and visual["bottom_white_frac"] < 0.80
                    and visual["bottom_left_luma"] >= 0.85
                    and visual["bottom_right_luma"] >= 0.80
                    and visual["upper_right_white_frac"] <= 0.45
                    and visual["upper_text_frac"] >= 0.004
                ):
                    visual["bright_editor"] = "word_grid"
        else:
            visual["strong_visual_dialog"] = False
        idx = int(meta["next_state_index"])
        meta["next_state_index"] = idx + 1
        state_id = f"{args.session}_state_{idx:06d}"
        frame_rel = f"frames/{state_id}.png"
        image.save(session_dir / frame_rel)
        state = compact_state(st, frame_rel, visual)
        with (session_dir / "states.jsonl").open("a", encoding="utf-8") as f:
            f.write(json.dumps({"state_id": state_id, "label": label, "t": time.time(), "state": state}, ensure_ascii=False) + "\n")
        meta_path.write_text(json.dumps(meta, indent=2), encoding="utf-8")
        return state, state_id, rgb

    buttons = [b.strip().upper() for b in args.buttons.split(",") if b.strip()]
    if not buttons:
        state, state_id, _ = capture("snapshot")
        print(json.dumps({"state_id": state_id, "state": state}, ensure_ascii=False, indent=2))
        write_markdown(session_dir, meta)
        return 0

    for button in buttons:
        before, before_id, before_rgb = capture(f"step_{meta['next_step']:06d}_before")
        recent_before_resp = get_json(base, "/recent_actions")
        server_clock_before = float(recent_before_resp.get("timestamp") or 0.0)
        prior_recent = recent_before_resp.get("recent_buttons") or []
        prior_matching = [
            a
            for a in prior_recent
            if a.get("source") == source and str(a.get("button", "")).upper() == button
        ]
        prior_match_stamps = [float(a.get("timestamp") or 0.0) for a in prior_matching]
        t0 = time.time()
        resp = post_json(
            base,
            "/mcp/press_buttons",
            {"buttons": [button], "source": source, "reasoning": "manual multi-layer progression analysis"},
        )
        queued_ok = bool(
            resp.get("success")
            and [str(b).upper() for b in (resp.get("buttons_queued") or [])] == [button]
        )
        execution = None
        execution_confirmation = None
        deadline = time.time() + 3.0
        while time.time() < deadline:
            try:
                recent_resp = get_json(base, "/recent_actions")
                recent = recent_resp.get("recent_buttons") or []
            except Exception:
                recent = []
            for a in reversed(recent):
                if a.get("source") != source or str(a.get("button", "")).upper() != button:
                    continue
                # Use the server's own /recent_actions clock to avoid WSL/Windows skew.
                stamp = float(a.get("timestamp") or 0.0)
                if server_clock_before > 0.0 and stamp < server_clock_before - 1.0:
                    continue
                # Prefer a new occurrence; tolerate truncation to the last 10 entries.
                if prior_match_stamps and stamp in prior_match_stamps and len(recent) < 10:
                    continue
                execution = a
                execution_confirmation = "recent_actions"
                break
            if execution is not None:
                break
            time.sleep(0.05)
        time.sleep(args.delay)
        after, after_id, after_rgb = capture(f"step_{meta['next_step']:06d}_after")
        frame_diff = frame_delta(before_rgb, after_rgb)
        ram_delta = diff_summary(before, after)
        state_changed = bool(ram_delta)
        if execution is None and queued_ok and state_changed:
            execution = {
                "button": button,
                "source": source,
                "timestamp": None,
                "completed": None,
                "confirmation": "ram_state_delta",
            }
            execution_confirmation = "ram_state_delta"
        executed = execution is not None
        frame_changed = bool(frame_diff["changed"])
        outcome = outcome_for(button, before, after, executed, frame_changed)
        hints = hints_for(button, before, after, outcome, executed, frame_changed)
        rec = {
            "session": args.session,
            "control_mode": "manual",
            "step": meta["next_step"],
            "button": button,
            "t": t0,
            "request": {"buttons": [button], "source": source},
            "queue_response": resp,
            "executed": executed,
            "execution_confirmation": execution_confirmation,
            "execution": execution,
            "before_state_id": before_id,
            "after_state_id": after_id,
            "frame_diff": frame_diff,
            "ram_delta": ram_delta,
            "outcome": outcome,
            "improvement_hints": hints,
        }
        meta["next_step"] = int(meta["next_step"]) + 1
        with (session_dir / "actions.jsonl").open("a", encoding="utf-8") as f:
            f.write(json.dumps(rec, ensure_ascii=False) + "\n")
        if hints:
            with (session_dir / "improvement_notes.jsonl").open("a", encoding="utf-8") as f:
                f.write(
                    json.dumps(
                        {
                            "session": args.session,
                            "control_mode": "manual",
                            "step": rec["step"],
                            "button": button,
                            "outcome": outcome,
                            "hints": hints,
                            "before_state_id": before_id,
                            "after_state_id": after_id,
                        },
                        ensure_ascii=False,
                    )
                    + "\n"
                )
        meta_path.write_text(json.dumps(meta, indent=2), encoding="utf-8")
        write_markdown(session_dir, meta)
        print(json.dumps({"step": rec["step"], "button": button, "executed": rec["executed"], "outcome": outcome, "hints": hints, "ram_delta": rec["ram_delta"], "after_ui": after.get("visual", {}).get("ui")}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
