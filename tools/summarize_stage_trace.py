"""Summarize movement, battle, economy, and party changes from a stage trace."""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path
from typing import Any


def item_map(inv: dict[str, Any]) -> dict[str, int]:
    out: dict[str, int] = {}
    for pocket in inv.values():
        if not isinstance(pocket, list):
            continue
        for item in pocket:
            if isinstance(item, dict) and item.get("name"):
                out[str(item["name"])] = int(item.get("quantity") or 0)
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("trace")
    args = ap.parse_args()
    path = Path(args.trace)

    prev: dict[str, Any] | None = None
    transitions: list[dict[str, Any]] = []
    battles: list[dict[str, Any]] = []
    economy: list[dict[str, Any]] = []
    progression: list[dict[str, Any]] = []
    action_sources: Counter[str] = Counter()
    action_buttons: Counter[str] = Counter()
    battle_start: dict[str, Any] | None = None

    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        try:
            rec = json.loads(line)
        except json.JSONDecodeError:
            continue
        if rec.get("kind") == "action":
            a = rec.get("action") or {}
            action_sources[str(a.get("source") or "unknown")] += 1
            action_buttons[str(a.get("button") or "?")] += 1
            continue
        if rec.get("kind") != "state":
            continue
        cur = rec.get("state") or {}
        if prev is not None:
            if cur.get("location") != prev.get("location"):
                transitions.append({"from": prev.get("location"), "to": cur.get("location")})
            if cur.get("money") != prev.get("money"):
                economy.append({"kind": "money", "from": prev.get("money"), "to": cur.get("money")})
            old_items, new_items = item_map(prev.get("inventory") or {}), item_map(cur.get("inventory") or {})
            if old_items != new_items:
                names = sorted(set(old_items) | set(new_items))
                delta = {
                    n: [old_items.get(n, 0), new_items.get(n, 0)]
                    for n in names
                    if old_items.get(n, 0) != new_items.get(n, 0)
                }
                if delta:
                    economy.append({"kind": "items", "delta": delta})
            old_party, new_party = prev.get("party") or [], cur.get("party") or []
            for i, (old, new) in enumerate(zip(old_party, new_party)):
                changes = {
                    k: [old.get(k), new.get(k)]
                    for k in ("species", "level", "moves")
                    if old.get(k) != new.get(k)
                }
                if changes:
                    progression.append({"slot": i, "changes": changes})
            if not prev.get("in_battle") and cur.get("in_battle"):
                battle_start = {"party": cur.get("party"), "foe": (cur.get("battle_info") or {}).get("opponent_pokemon")}
            elif prev.get("in_battle") and not cur.get("in_battle") and battle_start is not None:
                battle_start["end_party"] = cur.get("party")
                battles.append(battle_start)
                battle_start = None
        prev = cur

    print(json.dumps({
        "trace": str(path),
        "map_transitions": transitions,
        "battles": battles,
        "economy_changes": economy,
        "party_progression_changes": progression,
        "action_sources": dict(action_sources),
        "action_buttons": dict(action_buttons),
    }, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())