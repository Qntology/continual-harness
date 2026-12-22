"""Harvest real live GBA Emerald frames + honest RAM/UI labels across all 7 split savestates.

Clean-room: talks to the running 50x turbo server over loopback HTTP only.
Outputs strictly numeric arrays (`allow_pickle=False` compatible):
  - pokemon-emerald-rust/shards/live_emerald_frames_v2.npz
  - pokemon-emerald-rust/shards/live_emerald_frames_v2_summary.json
"""
from __future__ import annotations

import argparse
import base64
import io
import json
import sys
import time
import urllib.request
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import poke_shard_dump as P  # noqa: E402

ROOT = HERE.parents[1]
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
PID = P.PID

SPLITS = [
    ("00_init", "Emerald-GBAdvance/splits/00_init/00_init.state"),
    ("01_tutorial", "Emerald-GBAdvance/splits/01_tutorial/01_tutorial.state"),
    ("02_starter", "Emerald-GBAdvance/splits/02_starter/02_starter.state"),
    ("03_birch", "Emerald-GBAdvance/splits/03_birch/03_birch.state"),
    ("04_rival", "Emerald-GBAdvance/splits/04_rival/04_rival.state"),
    ("05_petalburg", "Emerald-GBAdvance/splits/05_petalburg/05_petalburg.state"),
    ("06_road", "Emerald-GBAdvance/splits/06_road/06_road.state"),
]


def http_json(url: str, data: dict | None = None, timeout: float = 10.0) -> dict:
    body = json.dumps(data).encode("utf-8") if data is not None else None
    req = urllib.request.Request(
        url,
        data=body,
        headers={"Content-Type": "application/json"} if body is not None else {},
        method="POST" if body is not None else "GET",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read().decode("utf-8"))


def wait_queue_empty(base_url: str, timeout_s: float = 15.0) -> None:
    t0 = time.time()
    while time.time() - t0 < timeout_s:
        st = http_json(f"{base_url}/status")
        if st.get("action_queue_length", 0) == 0:
            return
        time.sleep(0.01)


def send_buttons(base_url: str, buttons: list[str], hold: int = 8, release: int = 4) -> None:
    http_json(
        f"{base_url}/action",
        {"buttons": buttons, "hold_frames": hold, "release_frames": release, "speed": "fast"},
    )
    wait_queue_empty(base_url)


def decode_frame(st: dict) -> np.ndarray | None:
    b64 = st.get("visual", {}).get("screenshot_base64")
    if not b64:
        return None
    raw = base64.b64decode(b64)
    im = Image.open(io.BytesIO(raw)).convert("RGB")
    return np.asarray(im, dtype=np.uint8)


def ui_stats(rgb: np.ndarray) -> tuple[float, float, float, float, float]:
    h, w, _ = rgb.shape
    f = rgb.astype(np.float32) / 255.0
    luma = 0.299 * f[..., 0] + 0.587 * f[..., 1] + 0.114 * f[..., 2]
    mean_luma = float(luma.mean())
    y0, y1 = (3 * h) // 4, (19 * h) // 20
    xl0, xl1 = w // 20, (9 * w) // 20
    xr0, xr1 = (11 * w) // 20, (19 * w) // 20
    bl_luma = float(luma[y0:y1, xl0:xl1].mean())
    br_luma = float(luma[y0:y1, xr0:xr1].mean())
    wy0, wy1 = (74 * h) // 100, (95 * h) // 100
    wx0, wx1 = (5 * w) // 100, (95 * w) // 100
    sub = rgb[wy0:wy1, wx0:wx1]
    wf = float(((sub[..., 0] >= 232) & (sub[..., 1] >= 232) & (sub[..., 2] >= 232)).mean())
    # Yes/No modal box in Emerald typically sits on right side above dialog
    my0, my1 = (45 * h) // 100, (72 * h) // 100
    mx0, mx1 = (68 * w) // 100, (95 * w) // 100
    msub = rgb[my0:my1, mx0:mx1]
    yesno_wf = float(((msub[..., 0] >= 232) & (msub[..., 1] >= 232) & (msub[..., 2] >= 232)).mean())
    return mean_luma, bl_luma, br_luma, wf, yesno_wf


def classify_frame(st: dict, rgb: np.ndarray, mode_hint: str = "") -> int | None:
    mean_luma, bl_luma, br_luma, wf, yesno_wf = ui_stats(rgb)
    if mean_luma < 0.08:
        return None  # skip black fade transitions
    game = st.get("game", {})
    player = st.get("player", {})
    in_battle = bool(game.get("is_in_battle", False))
    has_dl = bool(game.get("dialogue_detected", {}).get("has_dialogue", False)) or bool(
        str(game.get("dialog_text") or "").strip()
    )
    gs = str(game.get("game_state") or "")
    loc = str(player.get("location") or "").strip()

    if in_battle:
        if mode_hint == "battle_bag":
            return PID["bag_use_potion"]
        if mode_hint == "battle_party":
            return PID["battle_party_switch"]
        if bl_luma >= 0.62 and br_luma >= 0.62:
            return PID["battle_move_super_eff"]
        return PID["battle_fight"]

    if mode_hint == "shop" and wf >= 0.35:
        return PID["shop_safe_buy_single"]
    if mode_hint == "bag":
        return PID["bag_use_potion"]

    is_white_dialog = wf >= 0.55 and bl_luma >= 0.80 and br_luma >= 0.80
    if has_dl or is_white_dialog or gs in ("dialog", "title", "menu") or not loc:
        if is_white_dialog and yesno_wf >= 0.55:
            return PID["modal_confirm_yes"]
        return PID["dialog_wait_spinner"]
    return PID["field_path_progress"]


def row3_neg(pos_label: int, idx: int) -> int:
    if pos_label == PID["dialog_wait_spinner"]:
        if idx % 4 == 0:
            return PID["modal_cancel_no"]
        return PID["field_path_progress"] if (idx % 5 != 0) else PID["battle_fight"]
    if pos_label == PID["modal_confirm_yes"]:
        return PID["field_path_progress"] if (idx % 2 == 0) else PID["dialog_wait_spinner"]
    return PID["dialog_wait_spinner"]


def pack_from_dump(dump_dir: Path) -> int:
    manifest = dump_dir / "manifest.jsonl"
    if not manifest.exists():
        raise SystemExit(f"missing {manifest}")
    rows = [json.loads(l) for l in manifest.read_text(encoding="utf-8").splitlines() if l.strip()]
    frames_168, labels, stage_ids = [], [], []
    stage_map = {nm: i for i, (nm, _) in enumerate(SPLITS)}
    summary: dict[str, dict[str, int]] = {}
    inv_pid = {v: k for k, v in PID.items()}
    for r in rows:
        fpath = dump_dir / r["file"]
        if not fpath.exists():
            continue
        arr = np.frombuffer(fpath.read_bytes(), dtype=np.uint8)
        if arr.size != 112 * 168 * 3:
            continue
        arr = arr.reshape(112, 168, 3)
        lab = int(r["label_id"])
        st_name = r["stage"]
        frames_168.append(arr)
        labels.append(lab)
        stage_ids.append(stage_map.get(st_name, 0))
        d = summary.setdefault(st_name, {})
        nm = inv_pid.get(lab, str(lab))
        d[nm] = d.get(nm, 0) + 1

    n = len(frames_168)
    rgb_arr = np.stack(frames_168).astype(np.uint8)
    lab_arr = np.array(labels, dtype=np.int64)
    st_arr = np.array(stage_ids, dtype=np.int64)
    is_val = np.array([(i % 5) == 4 for i in range(n)], dtype=bool)
    c_scene, c_mask, c_pos, c_neg, c_val = [], [], [], [], []
    row3_groups = ([18, 19], [20, 21], [22, 23])
    for i in range(n):
        neg = row3_neg(int(lab_arr[i]), i)
        for cells in row3_groups:
            m = np.zeros(24, dtype=np.float32)
            m[cells] = 1.0
            c_scene.append(i)
            c_mask.append(m)
            c_pos.append(int(lab_arr[i]))
            c_neg.append(neg)
            c_val.append(bool(is_val[i]))

    out_npz = SHARDS / "live_emerald_frames_v2.npz"
    np.savez_compressed(
        out_npz,
        rgb_168x112=rgb_arr,
        labels=lab_arr,
        is_val=is_val,
        stage_id=st_arr,
        crop_scene=np.array(c_scene, dtype=np.int64),
        crop_mask=np.stack(c_mask).astype(np.float32),
        crop_pos=np.array(c_pos, dtype=np.int64),
        crop_neg=np.array(c_neg, dtype=np.int64),
        crop_is_val=np.array(c_val, dtype=bool),
    )
    out_json = SHARDS / "live_emerald_frames_v2_summary.json"
    out_json.write_text(
        json.dumps({"total_frames": n, "val_frames": int(is_val.sum()), "by_stage": summary}, indent=2),
        encoding="utf-8",
    )
    print(f"Packed {out_npz} ({n} frames, {int(is_val.sum())} val) & {out_json}", flush=True)
    return 0


def build_v3(base_url: str) -> int:
    """Extend live_emerald_frames_v2.npz with real Title, Naming Keyboard, and Bag frames."""
    v2_path = SHARDS / "live_emerald_frames_v2.npz"
    if not v2_path.exists():
        raise SystemExit(f"missing {v2_path}")
    z2 = np.load(v2_path, allow_pickle=False)
    frames_168: list[np.ndarray] = [x for x in z2["rgb_168x112"]]
    labels: list[int] = [int(x) for x in z2["labels"]]
    stage_ids: list[int] = [int(x) for x in z2["stage_id"]]
    added: dict[str, int] = {}
    inv_pid = {v: k for k, v in PID.items()}

    def add_rgb(rgb: np.ndarray, lab: int, stage_id: int = 0) -> bool:
        small = np.asarray(
            Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR),
            dtype=np.uint8,
        )
        for prev, plab in zip(frames_168[-32:], labels[-32:]):
            if plab == lab and float(np.abs(small.astype(np.float32) - prev.astype(np.float32)).mean()) < 2.2:
                return False
        frames_168.append(small)
        labels.append(lab)
        stage_ids.append(stage_id)
        nm = inv_pid[lab]
        added[nm] = added.get(nm, 0) + 1
        return True

    # 1. Include already-captured real GBA stall frames if present
    scratch = Path(r"C:\Users\lp\.gemini\antigravity\brain\02006a2e-bb43-43cb-8a6c-ee95d957a0f7\scratch")
    for fname, lab in [("birch_stall.png", PID["modal_confirm_yes"]), ("run2_check.png", PID["dialog_wait_spinner"])]:
        p = scratch / fname
        if p.exists():
            arr = np.asarray(Image.open(p).convert("RGB"), dtype=np.uint8)
            add_rgb(arr, lab, 2)

    # 2. Harvest Title Screen + Birch Intro + Player Naming Screen from 00_init
    http_json(f"{base_url}/debug/reset_milestones", {})
    http_json(f"{base_url}/load_state", {"filepath": "Emerald-GBAdvance/splits/00_init/00_init.state"})
    time.sleep(0.15)
    for step_i in range(45):
        st = http_json(f"{base_url}/state")
        rgb = decode_frame(st)
        if rgb is not None:
            ml, bl, br, wf, _ = ui_stats(rgb)
            if ml >= 0.08:
                loc = str(st.get("player", {}).get("location") or "").upper()
                has_dl = bool(st.get("game", {}).get("dialogue_detected", {}).get("has_dialogue", False))
                if not has_dl and wf < 0.45 and ml >= 0.30 and ("TITLE" in loc or not loc):
                    add_rgb(rgb, PID["modal_confirm_yes"], 0)
                elif has_dl or wf >= 0.55:
                    add_rgb(rgb, PID["dialog_wait_spinner"], 0)
                elif ml >= 0.15:
                    add_rgb(rgb, PID["field_path_progress"], 0)
        btns = ["Start", "A"] if step_i % 4 == 0 else ["A"]
        send_buttons(base_url, btns, hold=6, release=6)

    # 3. Harvest Overworld Bag Menu from 06_road
    http_json(f"{base_url}/debug/reset_milestones", {})
    http_json(f"{base_url}/load_state", {"filepath": "Emerald-GBAdvance/splits/06_road/06_road.state"})
    time.sleep(0.15)
    send_buttons(base_url, ["Start"], hold=6, release=6)
    send_buttons(base_url, ["Down", "A"], hold=6, release=10)
    for _ in range(4):
        st_b = http_json(f"{base_url}/state")
        rgb_b = decode_frame(st_b)
        if rgb_b is not None:
            add_rgb(rgb_b, PID["bag_use_potion"], 6)
        send_buttons(base_url, ["Right"], hold=5, release=6)

    n = len(frames_168)
    rgb_arr = np.stack(frames_168).astype(np.uint8)
    lab_arr = np.array(labels, dtype=np.int64)
    st_arr = np.array(stage_ids, dtype=np.int64)
    is_val = np.array([(i % 5) == 4 for i in range(n)], dtype=bool)
    c_scene, c_mask, c_pos, c_neg, c_val = [], [], [], [], []
    row3_groups = ([18, 19], [20, 21], [22, 23])
    for i in range(n):
        neg = row3_neg(int(lab_arr[i]), i)
        for cells in row3_groups:
            m = np.zeros(24, dtype=np.float32)
            m[cells] = 1.0
            c_scene.append(i)
            c_mask.append(m)
            c_pos.append(int(lab_arr[i]))
            c_neg.append(neg)
            c_val.append(bool(is_val[i]))

    out_npz = SHARDS / "live_emerald_frames_v3.npz"
    np.savez_compressed(
        out_npz,
        rgb_168x112=rgb_arr,
        labels=lab_arr,
        is_val=is_val,
        stage_id=st_arr,
        crop_scene=np.array(c_scene, dtype=np.int64),
        crop_mask=np.stack(c_mask).astype(np.float32),
        crop_pos=np.array(c_pos, dtype=np.int64),
        crop_neg=np.array(c_neg, dtype=np.int64),
        crop_is_val=np.array(c_val, dtype=bool),
    )
    counts = {inv_pid.get(int(k), str(k)): int((lab_arr == k).sum()) for k in np.unique(lab_arr)}
    out_json = SHARDS / "live_emerald_frames_v3_summary.json"
    out_json.write_text(
        json.dumps({"total_frames": n, "val_frames": int(is_val.sum()), "added_v3": added, "counts": counts}, indent=2),
        encoding="utf-8",
    )
    print(f"Saved {out_npz} ({n} frames, {int(is_val.sum())} val) added={added} counts={counts}", flush=True)
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", default="http://127.0.0.1:8000")
    ap.add_argument("--max-per-split", type=int, default=140)
    ap.add_argument("--l1-thresh", type=float, default=3.2)
    ap.add_argument("--from-dump", type=Path, default=None, help="pack live_dump_v2 dir into live_emerald_frames_v2.npz")
    ap.add_argument("--build-v3", action="store_true", help="extend v2 with real Title/Naming/Bag frames into v3")
    a = ap.parse_args()
    if a.build_v3:
        return build_v3(a.url)
    if a.from_dump is not None:
        return pack_from_dump(a.from_dump)

    SHARDS.mkdir(parents=True, exist_ok=True)
    frames_168: list[np.ndarray] = []
    labels: list[int] = []
    stage_ids: list[int] = []
    summary: dict[str, dict[str, int]] = {}

    inv_pid = {v: k for k, v in PID.items()}

    def maybe_add(st: dict, stage_idx: int, stage_name: str, mode_hint: str = "") -> bool:
        rgb = decode_frame(st)
        if rgb is None:
            return False
        lab = classify_frame(st, rgb, mode_hint=mode_hint)
        if lab is None:
            return False
        small = np.asarray(
            Image.fromarray(rgb).resize((168, 112), Image.Resampling.BILINEAR),
            dtype=np.uint8,
        )
        # Deduplicate against recent frames of the same label
        for prev, plab in zip(frames_168[-24:], labels[-24:]):
            if plab == lab and float(np.abs(small.astype(np.float32) - prev.astype(np.float32)).mean()) < a.l1_thresh:
                return False
        frames_168.append(small)
        labels.append(lab)
        stage_ids.append(stage_idx)
        d = summary.setdefault(stage_name, {})
        nm = inv_pid[lab]
        d[nm] = d.get(nm, 0) + 1
        return True

    for s_idx, (s_name, s_path) in enumerate(SPLITS):
        http_json(f"{a.url}/debug/reset_milestones", {})
        http_json(f"{a.url}/load_state", {"filepath": s_path})
        time.sleep(0.12)
        collected = 0
        st = http_json(f"{a.url}/state")
        if maybe_add(st, s_idx, s_name):
            collected += 1

        # Scripted diverse probes per stage
        if s_name == "00_init":
            probes = [["A"], ["Start"], ["Down"], ["A"], ["Up"], ["A"], ["Right"], ["A"]] * 16
        elif s_name in ("01_tutorial", "02_starter"):
            probes = [["A"], ["B"], ["Up"], ["Left"], ["Down"], ["Right"], ["A"], ["Down"], ["Right"], ["A"]] * 15
        else:
            probes = [
                ["Up"], ["Up"], ["Down"], ["Down"], ["Left"], ["Right"],
                ["A"], ["B"], ["Up", "Left", "A"], ["Down", "Right", "A"],
            ] * 14

        for step_i, btns in enumerate(probes):
            if collected >= a.max_per_split:
                break
            send_buttons(a.url, btns, hold=8, release=4)
            st = http_json(f"{a.url}/state")
            if maybe_add(st, s_idx, s_name):
                collected += 1

            # Capture overworld Bag menu on 04_rival / 05_petalburg
            if s_name in ("04_rival", "05_petalburg") and step_i == 20:
                if not st.get("game", {}).get("is_in_battle", False):
                    send_buttons(a.url, ["Start"], hold=6, release=6)
                    send_buttons(a.url, ["Down", "A"], hold=6, release=8)
                    st_bag = http_json(f"{a.url}/state")
                    if maybe_add(st_bag, s_idx, s_name, mode_hint="bag"):
                        collected += 1
                    send_buttons(a.url, ["B", "B", "B"], hold=5, release=5)

            # Capture battle moves / bag / party if in battle
            if st.get("game", {}).get("is_in_battle", False) and step_i % 6 == 0:
                # Battle FIGHT -> moves
                send_buttons(a.url, ["Up", "Left", "A"], hold=5, release=8)
                st_m = http_json(f"{a.url}/state")
                if maybe_add(st_m, s_idx, s_name):
                    collected += 1
                send_buttons(a.url, ["B"], hold=5, release=6)
                # Battle BAG
                send_buttons(a.url, ["Up", "Right", "A"], hold=5, release=10)
                st_bb = http_json(f"{a.url}/state")
                if maybe_add(st_bb, s_idx, s_name, mode_hint="battle_bag"):
                    collected += 1
                send_buttons(a.url, ["B", "B"], hold=5, release=6)

        print(f"[collect] {s_name}: {collected} frames -> {summary.get(s_name, {})}", flush=True)

    n = len(frames_168)
    rgb_arr = np.stack(frames_168).astype(np.uint8)
    lab_arr = np.array(labels, dtype=np.int64)
    st_arr = np.array(stage_ids, dtype=np.int64)
    is_val = np.array([(i % 5) == 4 for i in range(n)], dtype=bool)

    # Build row-3 (cells 18..23) crop supervision
    c_scene, c_mask, c_pos, c_neg, c_val = [], [], [], [], []
    row3_groups = ([18, 19], [20, 21], [22, 23])
    for i in range(n):
        neg = row3_neg(int(lab_arr[i]), i)
        for cells in row3_groups:
            m = np.zeros(24, dtype=np.float32)
            m[cells] = 1.0
            c_scene.append(i)
            c_mask.append(m)
            c_pos.append(int(lab_arr[i]))
            c_neg.append(neg)
            c_val.append(bool(is_val[i]))

    out_npz = SHARDS / "live_emerald_frames_v2.npz"
    np.savez_compressed(
        out_npz,
        rgb_168x112=rgb_arr,
        labels=lab_arr,
        is_val=is_val,
        stage_id=st_arr,
        crop_scene=np.array(c_scene, dtype=np.int64),
        crop_mask=np.stack(c_mask).astype(np.float32),
        crop_pos=np.array(c_pos, dtype=np.int64),
        crop_neg=np.array(c_neg, dtype=np.int64),
        crop_is_val=np.array(c_val, dtype=bool),
    )
    out_json = SHARDS / "live_emerald_frames_v2_summary.json"
    out_json.write_text(
        json.dumps({"total_frames": n, "val_frames": int(is_val.sum()), "by_stage": summary}, indent=2),
        encoding="utf-8",
    )
    print(f"Saved {out_npz} ({n} frames, {int(is_val.sum())} val) & {out_json}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
