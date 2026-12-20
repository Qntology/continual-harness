"""Read-only detailed state/action tracer for stage diagnosis.

Polls the fast server's public /state and /recent_actions endpoints and writes
compact JSONL snapshots. It never sends inputs or mutates the game.
"""
from __future__ import annotations

import argparse
import json
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any


def get_json(url: str, timeout: float = 3.0) -> dict[str, Any]:
    with urllib.request.urlopen(url, timeout=timeout) as resp:
        return json.load(resp)


def post_json(url: str, payload: dict[str, Any], timeout: float = 10.0) -> dict[str, Any]:
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.load(resp)


def wsl_path(p: Path) -> str:
    """Windows path -> WSL path (the server runs inside WSL)."""
    s = str(p.resolve())
    if len(s) >= 3 and s[1] == ":":
        return "/mnt/" + s[0].lower() + s[2:].replace("\\", "/")
    return s.replace("\\", "/")


def compact_state(st: dict[str, Any]) -> dict[str, Any]:
    player = st.get("player") or {}
    game = st.get("game") or {}
    map_info = st.get("map") or {}
    pory = map_info.get("porymap") or {}
    party = player.get("party") or game.get("party") or []
    ascii_map = pory.get("ascii")
    if isinstance(ascii_map, str) and len(ascii_map) > 4000:
        ascii_map = None
    return {
        "location": player.get("location"),
        "position": player.get("position"),
        "step_number": st.get("step_number"),
        "money": game.get("money", player.get("money")),
        "badges": game.get("badges"),
        "in_battle": bool(game.get("is_in_battle") or game.get("in_battle")),
        "battle_info": game.get("battle_info"),
        "dialog": game.get("dialog_text") or "",
        "progress": game.get("progress_context") or {},
        "map": {
            "source": map_info.get("map_source"),
            "dimensions": pory.get("dimensions"),
            "warps": pory.get("warps"),
            "objects": pory.get("objects"),
            "runtime_objects": map_info.get("object_events"),
            "ascii": ascii_map,
        },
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
            for p in party
            if isinstance(p, dict)
        ],
        "inventory": player.get("inventory") or {},
    }


def action_key(a: dict[str, Any]) -> tuple[Any, ...]:
    # start_pos/end_pos are lists in the server payload and therefore not
    # hashable; serialize them for the de-duplication key.
    pos = json.dumps(a.get("start_pos"), sort_keys=True, ensure_ascii=False)
    return (
        a.get("timestamp"),
        a.get("sequence_index"),
        a.get("button"),
        a.get("source"),
        pos,
    )


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--interval", type=float, default=0.20)
    ap.add_argument("--full-state-match", default=None,
                    help="save the full /state JSON while location contains this substring")
    ap.add_argument("--full-state-pos", default=None,
                    help="x,y: also save the full /state JSON when the player is at this position")
    ap.add_argument("--save-state-pos", default=None,
                    help="x,y: POST /save_state once when the player is at this position")
    ap.add_argument("--save-state-out", default=None,
                    help="path for the saved state file (default: <out>.pos.state)")
    ap.add_argument("--full-state-max", type=int, default=20)
    args = ap.parse_args()

    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    base = f"http://127.0.0.1:{args.port}"
    last_state: dict[str, Any] | None = None
    seen_actions: set[tuple[Any, ...]] = set()
    retry_deadline = time.time() + 60.0
    full_dir = None
    full_saved = 0
    pos_match = None
    if args.full_state_pos:
        try:
            px_s, py_s = args.full_state_pos.split(",")
            pos_match = (int(px_s), int(py_s))
        except ValueError:
            pos_match = None
    if args.full_state_match or pos_match is not None:
        full_dir = out.with_name(out.name + ".full")
        full_dir.mkdir(parents=True, exist_ok=True)
    save_pos = None
    if args.save_state_pos:
        try:
            sx, sy = args.save_state_pos.split(",")
            save_pos = (int(sx), int(sy))
        except ValueError:
            save_pos = None
    save_state_out = Path(args.save_state_out) if args.save_state_out else out.with_name(out.name + ".pos.state")
    state_saved = False
    # Prime the action de-duplicator so old history is not replayed as new.
    try:
        old = get_json(f"{base}/recent_actions").get("recent_buttons") or []
        seen_actions.update(action_key(a) for a in old if isinstance(a, dict))
    except Exception:
        pass

    with out.open("a", encoding="utf-8") as f:
        while True:
            try:
                st = get_json(f"{base}/state")
                cur = compact_state(st)
                if cur != last_state:
                    f.write(json.dumps({"kind": "state", "t": time.time(), "state": cur}, ensure_ascii=False) + "\n")
                    f.flush()
                    last_state = cur
                    hit = bool(
                        args.full_state_match
                        and args.full_state_match in (cur.get("location") or "")
                    )
                    if pos_match is not None:
                        p = cur.get("position") or {}
                        if p.get("x") == pos_match[0] and p.get("y") == pos_match[1]:
                            hit = True
                    if full_dir is not None and full_saved < args.full_state_max and hit:
                        fp = full_dir / f"full_{full_saved:03d}_step{cur.get('step_number')}.json"
                        fp.write_text(json.dumps(st, ensure_ascii=False), encoding="utf-8")
                        full_saved += 1
                    if save_pos is not None and not state_saved:
                        p = cur.get("position") or {}
                        if p.get("x") == save_pos[0] and p.get("y") == save_pos[1]:
                            try:
                                post_json(
                                    f"{base}/save_state",
                                    {"filepath": wsl_path(save_state_out)},
                                )
                                state_saved = True
                                print(f"[TRACE] saved state {save_state_out} step={cur.get('step_number')}", flush=True)
                            except Exception as exc:  # noqa: BLE001
                                print(f"[TRACE] save_state error: {exc}", flush=True)

                actions = get_json(f"{base}/recent_actions").get("recent_buttons") or []
                for a in actions:
                    if not isinstance(a, dict):
                        continue
                    k = action_key(a)
                    if k in seen_actions:
                        continue
                    seen_actions.add(k)
                    f.write(json.dumps({"kind": "action", "t": time.time(), "action": a}, ensure_ascii=False) + "\n")
                f.flush()
                retry_deadline = time.time() + 60.0
            except (urllib.error.URLError, TimeoutError, OSError):
                # A transient relay/server hiccup must not silently end the
                # evidence stream. Retry for a bounded period, then stop.
                if time.time() >= retry_deadline:
                    break
                time.sleep(0.5)
                continue
            except Exception as exc:
                f.write(json.dumps({"kind": "trace_error", "t": time.time(), "error": str(exc)}) + "\n")
                f.flush()
            time.sleep(max(0.05, args.interval))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
