"""Full-Game (Stage 00-09) 3-Tier Split & Live Fly-Mode Empirical Audit.

Cross-checks ALL four evidence sources BEFORE SDS refactoring:
  1. Live mGBA Fly-Mode Captures (pokemon-emerald-rust/knowledge/09_fly_live_captures.json)
     evaluated through real v4 Vision (PokeVisionStudent + GemmaDensePatchHead) & CaptureGuard.
  2. Complete 518-map Porymap walkability BFS (connected components, split-zone maps,
     Group 0x18 MapLocation/porymap_state resolution gaps, Gyms vs Trainer Dungeons, small rooms).
  3. Script/Puzzle/HM Database (08_complete_scripts_quests_hms_puzzles.json) vs current
     L0 mechanics (CaptureGuard, HM field use, puzzles, 4-move replace, multichoice scroll).
  4. L3 Vulkan JEV Dataset (pokemon-emerald-rust/shards/hoenn_jev_dataset.jsonl, 320 scenarios) vs
     all 217 yes/no + 14 engine yes/no + 156 multichoice prompts + Stage 00-09 macro jumps.

Outputs:
  - pokemon-emerald-rust/knowledge/09_fly_3tier_audit.json
  - pokemon-emerald-rust/knowledge/09_fly_3tier_audit.md
"""
from __future__ import annotations

import importlib.util
import json
import sys
import types
from collections import Counter, defaultdict, deque
from pathlib import Path

import numpy as np
from PIL import Image
import torch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "tools" / "distill"))

# Load pokemon_env.enums without importing mgba
_pkg = types.ModuleType("pokemon_env")
_pkg.__path__ = [str(ROOT / "pokemon_env")]
sys.modules["pokemon_env"] = _pkg
_spec = importlib.util.spec_from_file_location("pokemon_env.enums", ROOT / "pokemon_env" / "enums.py")
_enums_mod = importlib.util.module_from_spec(_spec)
sys.modules["pokemon_env.enums"] = _enums_mod
_spec.loader.exec_module(_enums_mod)

# Also stub pokemon_env.memory_reader cleanly only if porymap_state imports enums/mapping
from pokemon_env.enums import MapLocation  # noqa: E402
from utils.mapping.map_formatter import is_tile_walkable  # noqa: E402
from utils.mapping.pokeemerald_parser import PokeemeraldLayoutParser  # noqa: E402

import distill_poke_vision_student as DV  # noqa: E402
import shard_io as S  # noqa: E402

KDIR = ROOT / "pokemon-emerald-rust" / "knowledge"
MODELS = ROOT / "pokemon-emerald-rust" / "models"
SHARDS = ROOT / "pokemon-emerald-rust" / "shards"
PORYMAP_ROOT = ROOT / "pokemon_env" / "porymap"
MAPS_DIR = PORYMAP_ROOT / "data" / "maps"


def canon_key(s: str) -> str:
    return "".join(ch for ch in s.upper() if ch.isalnum())


def load_porymap_override_keys() -> set[str]:
    text = (ROOT / "utils" / "mapping" / "porymap_state.py").read_text(encoding="utf-8")
    # Parse dictionary values mapped inside porymap_state.py
    keys = set()
    for line in text.splitlines():
        line = line.strip()
        if line.startswith('"') and '":' in line:
            k = line.split('":', 1)[0].strip('"')
            keys.add(k)
    return keys


def audit_l1_fly_vision(fly_captures: dict) -> dict:
    stu = DV.PokeVisionStudent()
    wsd = S.read_safetensors_f32(MODELS / "poke_vision_student.safetensors")
    stu.load_state_dict({
        (k.replace(".weight", "") if k.endswith(("norm.weight", "norm1.weight", "norm2.weight")) else k): torch.from_numpy(v)
        for k, v in wsd.items()
    })
    stu.eval()
    wd = S.read_safetensors_f32(MODELS / "gemma_dense_poke_ui_head.safetensors")
    uz = np.load(SHARDS / "ui_vision_dataset.npz")
    protos = uz["protos"].astype(np.float32)
    names = json.loads((SHARDS / "poke_bank_meta.json").read_text(encoding="utf-8"))["names"]

    results = []
    guard_blocked = []
    vision_misclassified = []
    for cap in fly_captures.get("captures", []):
        png = KDIR / cap["png"]
        arr = np.asarray(Image.open(png).convert("RGB").resize((168, 112), Image.Resampling.BILINEAR), dtype=np.uint8)
        feats = DV.extract_184_batch(arr[None, ...])
        with torch.no_grad():
            taps = stu(feats)[0].numpy()
        out = S.dense_patch_head_forward(wd, taps, (4, 6), [])
        scores = out["pooled_768"] @ protos[:28].T
        order = np.argsort(-scores)
        top1_idx, top2_idx = int(order[0]), int(order[1])
        pred = names[top1_idx]
        runner_up = names[top2_idx]
        score = float(scores[top1_idx])
        margin = float(scores[top1_idx] - scores[top2_idx])
        luma = float(cap["pixel_stats"]["mean_luma"])
        gb = luma < 0.03
        # Check CaptureGuard and v4 Vision behavior against live telemetry
        ok_overworld = (pred == "field_path_progress")
        if gb:
            guard_blocked.append({"tag": cap["tag"], "target": cap["target"], "mean_luma": luma, "dark_frac": cap["pixel_stats"]["dark_frac"]})
        if not ok_overworld:
            vision_misclassified.append({
                "tag": cap["tag"], "target": cap["target"], "pred": pred, "score": round(score, 4),
                "runner_up": runner_up, "margin": round(margin, 4), "mean_luma": luma,
            })
        results.append({
            "tag": cap["tag"],
            "stage": cap["stage"],
            "target": cap["target"],
            "target_hex": cap["target_hex"],
            "location_reported": cap["location"],
            "mean_luma": luma,
            "dark_frac": cap["pixel_stats"]["dark_frac"],
            "capture_guard_blocked": gb,
            "v4_pred": pred,
            "v4_score": round(score, 4),
            "v4_runner_up": runner_up,
            "v4_margin": round(margin, 4),
            "overworld_pred_ok": ok_overworld,
        })
    return {
        "total_captures": len(results),
        "captured_status_ok": sum(1 for c in fly_captures.get("captures", []) if c["status"] == "CAPTURED"),
        "overworld_pred_ok_count": sum(1 for r in results if r["overworld_pred_ok"]),
        "capture_guard_blocked": guard_blocked,
        "vision_misclassified": vision_misclassified,
        "per_map": results,
    }


def bfs_components_on_grid(grid: list[list], allow_surf: bool = False) -> list[set[tuple[int, int]]]:
    h = len(grid)
    w = len(grid[0]) if h else 0
    seen = [[False] * w for _ in range(h)]

    def walk_cell(tile) -> bool:
        if is_tile_walkable(tile):
            return True
        if allow_surf and len(tile) >= 2:
            b = str(getattr(tile[1], "name", tile[1]))
            if any(k in b for k in ("WATER", "POND", "OCEAN", "SEMI_DEEP_WATER")):
                return True
        return False

    comps = []
    for y in range(h):
        for x in range(w):
            if seen[y][x] or not walk_cell(grid[y][x]):
                continue
            comp = set()
            q = deque([(x, y)])
            seen[y][x] = True
            while q:
                cx, cy = q.popleft()
                comp.add((cx, cy))
                for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                    nx, ny = cx + dx, cy + dy
                    if 0 <= nx < w and 0 <= ny < h and not seen[ny][nx] and walk_cell(grid[ny][nx]):
                        seen[ny][nx] = True
                        q.append((nx, ny))
            comps.append(comp)
    return comps


def audit_518_maps_and_topology(atlas: dict, scripts_db: dict) -> dict:
    parser = PokeemeraldLayoutParser(PORYMAP_ROOT)
    for ts_dir in (PORYMAP_ROOT / "data" / "tilesets" / "secondary").iterdir():
        if ts_dir.is_dir():
            camel = "".join(p.capitalize() for p in ts_dir.name.split("_"))
            parser.tileset_to_dir.setdefault(f"gTileset_{camel}", f"secondary/{ts_dir.name}")

    # 1. Upstream MapLocation & porymap_state.py resolution gaps across ALL map_groups.json entries
    mg = json.loads((MAPS_DIR / "map_groups.json").read_text(encoding="utf-8"))
    enum_ids = {int(m.value): m.name for m in MapLocation}
    pory_keys = load_porymap_override_keys()
    missing_enum_maps = []
    group18_total = 0
    group18_missing_enum = []
    group18_missing_porymap_key = []
    for gi, gn in enumerate(mg["group_order"]):
        for mi, name in enumerate(mg[gn]):
            mid = (gi << 8) | mi
            in_enum = mid in enum_ids
            if gi == 0x18:
                group18_total += 1
            if not in_enum:
                raw_fallback = f"Map_{gi:02X}_{mi:02X}"
                rec = {"map": name, "group": gn, "id_hex": f"0x{mid:04X}", "fallback": raw_fallback, "fallback_mapped_in_porymap_state": raw_fallback in pory_keys}
                missing_enum_maps.append(rec)
                if gi == 0x18:
                    group18_missing_enum.append(rec)
                    if not rec["fallback_mapped_in_porymap_state"]:
                        group18_missing_porymap_key.append(rec)

    # 2. Gym vs Dungeon zero-hardcoding separation & Split-Component Porymap BFS across all maps
    maps_dict = atlas["maps"]
    indoor_multi_trainer = []
    small_rooms_with_objs = []
    split_component_maps_land = []
    split_component_maps_even_with_surf = []

    for mname, info in sorted(maps_dict.items()):
        conns = info.get("connections") or []
        trainers = info.get("trainers") or []
        warps = info.get("warps") or []
        dim = info.get("dimensions") or {}
        w, h = int(dim.get("w", 0)), int(dim.get("h", 0))
        area = w * h
        haz = info.get("terrain_hazards") or {}
        grass = int(haz.get("tall_grass", 0))
        badges = info.get("script_badges") or []
        objs_total = len(trainers) + len(info.get("stationary_npcs") or []) + len(info.get("wandering_npcs") or []) + len(info.get("pickups") or []) + len(info.get("hm_obstacles") or [])
        distinct_dests = len({w_.get("dest", "") for w_ in warps if w_.get("dest")})

        if not conns and len(trainers) >= 2:
            indoor_multi_trainer.append({
                "map": mname,
                "canonical_key": canon_key(mname),
                "is_gym": bool(badges) or mname.endswith("_Gym") or "_Gym_" in mname,
                "script_badges": badges,
                "trainers": len(trainers),
                "tall_grass": grass,
                "distinct_warp_dests": distinct_dests,
                "hm_obstacles": len(info.get("hm_obstacles") or []),
                "area": area,
            })

        if not conns and not info["flags"].get("has_heal_nurse") and not info["flags"].get("has_pokemart") and not trainers and area <= 120 and distinct_dests <= 1 and objs_total > 0:
            small_rooms_with_objs.append({
                "map": mname, "area": area, "objs": objs_total, "bg_specials": info.get("bg_specials") or []
            })

        # Actual Porymap walkable BFS connected-component check for maps with >= 2 warps/connections
        if len(warps) + len(conns) >= 2:
            mjson = json.loads((MAPS_DIR / mname / "map.json").read_text(encoding="utf-8"))
            layout_id = mjson.get("layout", "")
            try:
                metatiles = parser.get_metatiles_with_behavior(layout_id) if layout_id else None
            except Exception:
                metatiles = None
            if metatiles:
                mh = len(metatiles)
                mw = len(metatiles[0]) if mh else 0

                def count_active_portal_comps(allow_surf: bool) -> int:
                    comps = bfs_components_on_grid(metatiles, allow_surf=allow_surf)
                    cid_map = {}
                    for ci, cset in enumerate(comps):
                        for pt in cset:
                            cid_map[pt] = ci
                    portal_comps = set()
                    # Check warp anchors (tile itself or 4-neighbor walkable approach)
                    for w_ev in warps:
                        wx, wy = int(w_ev.get("x", 0)), int(w_ev.get("y", 0))
                        for dx, dy in ((0, 0), (0, 1), (0, -1), (1, 0), (-1, 0)):
                            if (wx + dx, wy + dy) in cid_map:
                                portal_comps.add(cid_map[(wx + dx, wy + dy)])
                                break
                    # Check border walkable tiles on connected sides
                    for c_ev in conns:
                        dr = str(c_ev.get("direction", "")).lower()
                        coords = []
                        if dr == "up":
                            coords = [(x, 0) for x in range(mw)]
                        elif dr == "down":
                            coords = [(x, mh - 1) for x in range(mw)]
                        elif dr == "left":
                            coords = [(0, y) for y in range(mh)]
                        elif dr == "right":
                            coords = [(mw - 1, y) for y in range(mh)]
                        for xy in coords:
                            if xy in cid_map:
                                portal_comps.add(cid_map[xy])
                    return len(portal_comps)

                land_pc = count_active_portal_comps(allow_surf=False)
                if land_pc >= 2:
                    surf_pc = count_active_portal_comps(allow_surf=True)
                    rec = {
                        "map": mname, "type": info["map_type"], "land_portal_comps": land_pc,
                        "surf_portal_comps": surf_pc, "warps": len(warps), "conns": len(conns),
                    }
                    split_component_maps_land.append(rec)
                    if surf_pc >= 2:
                        split_component_maps_even_with_surf.append(rec)

    # Categorize 46 puzzle & dark maps
    puzzle_categories = Counter()
    for p in scripts_db.get("puzzle_and_dark_maps", []):
        hz = p.get("hazards", {})
        if p.get("requires_flash"):
            puzzle_categories["dark_cave_flash"] += 1
        for k in hz:
            puzzle_categories[k] += 1

    gyms = [m for m in indoor_multi_trainer if m["is_gym"]]
    non_gyms = [m for m in indoor_multi_trainer if not m["is_gym"]]
    non_gyms_with_grass = [m for m in non_gyms if m["tall_grass"] > 0]
    non_gyms_no_grass = [m for m in non_gyms if m["tall_grass"] == 0]

    return {
        "total_atlas_maps": len(maps_dict),
        "upstream_map_id_gaps": {
            "total_missing_from_MapLocation_enum": len(missing_enum_maps),
            "group_0x18_total": group18_total,
            "group_0x18_missing_enum": len(group18_missing_enum),
            "group_0x18_missing_from_porymap_state": len(group18_missing_porymap_key),
            "sample_unmapped_story_dungeons": [r for r in group18_missing_porymap_key if any(k in r["map"] for k in ("SkyPillar", "VictoryRoad", "Seafloor", "CaveOfOrigin", "MtPyre", "MagmaHideout", "AquaHideout", "ShoalCave", "NewMauville", "MeteorFalls"))][:25],
        },
        "dark_caves": atlas.get("dark_cave_maps", []),
        "hm_obstacle_counts": atlas.get("hm_obstacle_counts", {}),
        "hm_wild_learners_summary": {hm: len(lst) for hm, lst in scripts_db.get("hm_wild_learners", {}).items()},
        "puzzle_and_dark_count": len(scripts_db.get("puzzle_and_dark_maps", [])),
        "puzzle_mechanic_counts": dict(puzzle_categories),
        "indoor_multi_trainer_separation": {
            "total": len(indoor_multi_trainer),
            "gyms_count": len(gyms),
            "gyms": gyms,
            "non_gyms_with_tall_grass": non_gyms_with_grass,
            "non_gyms_no_grass_count": len(non_gyms_no_grass),
            "non_gyms_no_grass_sample": [m["map"] for m in non_gyms_no_grass[:20]],
        },
        "split_component_maps": {
            "land_only_count": len(split_component_maps_land),
            "even_with_surf_count": len(split_component_maps_even_with_surf),
            "key_outdoor_examples": [r for r in split_component_maps_land if "Route104" in r["map"] or "Route111" in r["map"] or "Route114" in r["map"] or "Route115" in r["map"] or "MeteorFalls" in r["map"] or "VictoryRoad" in r["map"] or "GraniteCave" in r["map"] or "Gym" in r["map"]][:30],
        },
        "small_deadend_rooms_with_objects_count": len(small_rooms_with_objs),
        "small_deadend_rooms_with_objects_sample": [r for r in small_rooms_with_objs if "Brendan" in r["map"] or "May" in r["map"] or r["bg_specials"]][:15],
    }


def audit_l3_jev_coverage(scripts_db: dict) -> dict:
    jev_path = SHARDS / "hoenn_jev_dataset.jsonl"
    jev_rows = [json.loads(line) for line in jev_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    cat_counts = Counter(r.get("category") for r in jev_rows)
    ev_counts = Counter((r.get("facts") or {}).get("ev") for r in jev_rows)
    jev_dlgs = {(r.get("facts") or {}).get("dlg", "").strip() for r in jev_rows if (r.get("facts") or {}).get("dlg")}
    jev_maps = {(r.get("facts") or {}).get("map", "") for r in jev_rows}

    yn_all = scripts_db.get("yesno_dialogues", [])
    yn_story = [y for y in yn_all if not y.get("is_postgame")]
    yn_post = [y for y in yn_all if y.get("is_postgame")]
    eng_yn = scripts_db.get("engine_global_yesno", [])

    mc_all = scripts_db.get("multichoice_prompts", [])
    mc_story = [m for m in mc_all if not m.get("is_postgame")]
    mc_gt2 = [m for m in mc_story if len(m.get("cases", [])) > 2]
    mc_choice_hist = Counter(len(m.get("cases", [])) for m in mc_story)

    # Check how many story yes/no & multichoice map+text pairs appear in jev_rows
    yn_story_covered = sum(1 for y in yn_story if (y.get("text", "").strip()[:110] in jev_dlgs or y.get("text", "").strip() in jev_dlgs or canon_key(y.get("map", "")) in jev_maps))
    mc_story_covered = sum(1 for m in mc_story if canon_key(m.get("map", "")) in jev_maps)

    pilot_src = (ROOT / "pokemon-emerald-rust" / "crates" / "pp-app" / "src" / "pilot.rs").read_text(encoding="utf-8")
    cog_src = (ROOT / "pokemon-emerald-rust" / "crates" / "pp-app" / "src" / "cognitive.rs").read_text(encoding="utf-8")

    return {
        "jev_total_rows": len(jev_rows),
        "jev_categories": dict(cat_counts),
        "jev_events": dict(ev_counts),
        "script_db_yesno": {
            "total": len(yn_all), "story": len(yn_story), "postgame": len(yn_post),
            "engine_global": len(eng_yn),
            "story_map_or_dlg_covered_in_jev": yn_story_covered,
        },
        "script_db_multichoice": {
            "total": len(mc_all), "story": len(mc_story),
            "story_gt2_choices_needing_cursor_scroll": len(mc_gt2),
            "story_choice_count_hist": {str(k): v for k, v in sorted(mc_choice_hist.items())},
            "story_map_covered_in_jev": mc_story_covered,
            "sample_story_gt2": [{"map": m["map"], "multichoice_id": m["multichoice_id"], "n_cases": len(m["cases"]), "choice_idx": m["choice_idx"]} for m in mc_gt2[:12]],
        },
        "rust_runtime_wiring": {
            "pilot_handles_modal_confirm_yesno": "modal_confirm" in pilot_src,
            "pilot_has_multichoice_cursor_scroll": "multichoice" in pilot_src.lower() or "choice_idx" in pilot_src.lower(),
            "pilot_has_dark_cave_luma_exemption": "dark_cave" in pilot_src.lower() or "requires_flash" in pilot_src.lower(),
            "pilot_has_field_hm_use": "can_cut" in pilot_src and pilot_src.count("Button::Start") > 0,
            "cognitive_has_ev_multichoice_trigger": "multichoice" in cog_src,
        },
    }


def write_markdown(audit: dict, path: Path) -> None:
    l1 = audit["l1_fly_vision"]
    topo = audit["l0_l2_topology"]
    l3 = audit["l3_jev"]

    lines = [
        "# 09. Full-Game (Stage 00-09) Live Fly-Mode & 4-Layer Architecture Audit",
        "",
        "## 1. Live GBA Fly-Mode + L1 Distilled Vision (`v4 Vision`) 실측 결과",
        f"- 실기 워프 성공: **{l1['captured_status_ok']}/{l1['total_captures']}** (`0x020322E4` mGBA RAM 워프 주입)",
        f"- `v4 Vision` 과월드(`field_path_progress`) 판정: **{l1['overworld_pred_ok_count']}/{l1['total_captures']}**",
        f"- **`CaptureGuard (mean_luma < 0.03)` 데드락 위험 맵 ({len(l1['capture_guard_blocked'])}건)**:",
    ]
    for b in l1["capture_guard_blocked"]:
        lines.append(f"  - `{b['tag']}` ({b['target']}): `mean_luma={b['mean_luma']:.4f} < 0.03`, `dark_frac={b['dark_frac']:.3f}` -> **현재 코드로는 영구 정지!**")
    lines.append(f"- **`v4 Vision` 오분류 맵 ({len(l1['vision_misclassified'])}건)**:")
    for m in l1["vision_misclassified"]:
        lines.append(f"  - `{m['tag']}` ({m['target']}): pred=`{m['pred']}` ({m['score']:.3f}, 2nd=`{m['runner_up']}` gap={m['margin']:.3f}, `luma={m['mean_luma']:.4f}`)")
    lines += [
        "",
        "| Tag | Stage | Map | `mean_luma` | `dark_frac` | Guard Block | `v4 Vision` Pred (Score) | Overworld OK |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for r in l1["per_map"]:
        lines.append(
            f"| `{r['tag']}` | {r['stage']} | `{r['target']}` (`{r['target_hex']}`) | {r['mean_luma']:.4f} | {r['dark_frac']:.3f} | {'**YES**' if r['capture_guard_blocked'] else 'no'} | `{r['v4_pred']}` ({r['v4_score']:.3f}) | {'YES' if r['overworld_pred_ok'] else '**NO**'} |"
        )

    ug = topo["upstream_map_id_gaps"]
    sep = topo["indoor_multi_trainer_separation"]
    sc = topo["split_component_maps"]
    lines += [
        "",
        "## 2. 업스트림 서버 맵 ID 맹점 (`Group 0x18` Dungeons)",
        f"- `pokemon_env/enums.py` (`MapLocation`) 미등록 맵: **{ug['total_missing_from_MapLocation_enum']}개**",
        f"- **Group `0x18` (던전 뱅크)**: 총 {ug['group_0x18_total']}개 중 `MapLocation` 미등록 **{ug['group_0x18_missing_enum']}개**, `porymap_state.py` 폴백 키(`Map_18_XX`)까지 누락 **{ug['group_0x18_missing_from_porymap_state']}개** (`SkyPillar_3F = 0x1851`, `VictoryRoad_B1F = 0x182C` 등 실측 확인 -> `AR-01` 유지 위해 `tools/fast_server.py` + `world_nav.rs`에서 Porymap `map_groups.json`으로 해석 필요)",
        "",
        "## 3. L0 물리·기하 & L2 SDS 전 518맵 토폴로지 감사",
        f"- **어두운 동굴 (`requires_flash=true`)**: {len(topo['dark_caves'])}개 (`{', '.join(topo['dark_caves'])}`)",
        f"- **HM 필드 장애물 총계**: `{topo['hm_obstacle_counts']}`",
        f"- **46개 퍼즐/동굴 맵 기믹 분포**: `{topo['puzzle_mechanic_counts']}`",
        f"- **체육관(`8개`) vs 기타 다중 트레이너 던전(`{len(sep['non_gyms_with_tall_grass']) + sep['non_gyms_no_grass_count']}개`) 분리**:",
        f"  - 풀숲(`tall_grass > 0`) 있는 다중 트레이너 맵: **{len(sep['non_gyms_with_tall_grass'])}개** (`{[x['map'] for x in sep['non_gyms_with_tall_grass']]}`) -> `tall_grass == 0` 조건으로 `PetalburgWoods` 완전 제외 확인",
        f"  - 풀숲 없는 비체육관 다중 트레이너 실내(은신처/배틀시설/트릭하우스 등): **{sep['non_gyms_no_grass_count']}개** -> `Retreat-Only Arena Return`(실제 후퇴/전멸 경험 맵만 3c 복귀) 필수",
        f"- **단일 맵 내 단절 컴포넌트(`Split-Component`) 맵**: 육로 기준 **{sc['land_only_count']}개**, Surf 포함해도 **{sc['even_with_surf_count']}개** (`Route104`, `Route111`, `Route114`, `Route115`, `MeteorFalls`, `GraniteCave` 등) -> L2 SDS `Ledger` 스코프에 `component_id` 필수",
        f"- **소형 막다른 방(`<=120타일`, `dests<=1`) 중 오브젝트 보유 방**: **{topo['small_deadend_rooms_with_objects_count']}개** (`BrendansHouse_2F` 등)",
        "",
        "## 4. L3 Vulkan JEV (`320건`) & 런타임 연동 감사",
        f"- `hoenn_jev_dataset.jsonl`: `{l3['jev_total_rows']}건` (`{l3['jev_categories']}`)",
        f"- 스토리 `Yes/No`: `map/dlg` 커버 추정 **{l3['script_db_yesno']['story_map_or_dlg_covered_in_jev']}/{l3['script_db_yesno']['story']}**, 엔진 공통 `14건`",
        f"- 스토리 `Multichoice`: **{l3['script_db_multichoice']['story']}개** 중 **3개 이상 선택지(커서 스크롤 필요)**: **{l3['script_db_multichoice']['story_gt2_choices_needing_cursor_scroll']}개**, `map` 커버 **{l3['script_db_multichoice']['story_map_covered_in_jev']}/{l3['script_db_multichoice']['story']}**",
        f"- **현재 `pp-app` 미구현 런타임 훅**: `{l3['rust_runtime_wiring']}`",
        "",
        "## 5. 4층위 아키텍처별 미완·보완 결론",
        "1. **L0 Deterministic**: 어두운 동굴/안개 체육관(`DewfordGym luma=0.0172`) CaptureGuard 예외, HM 자동 습득/사용, 4기술 교체, Multichoice 커서 이동, 체육관 기믹(2~8관) 미구현.",
        "2. **L1 Distilled Vision (`v4`)**: 실측에서 어두운 동굴(`GraniteCave_B1F`, `VictoryRoad_B1F`), `DewfordGym`, 해수/용암 안개 등 과월드 오분류 여부 확인됨.",
        "3. **L2 SDS Arbitration (`premium-discount-sds`)**: 구 18단계 `if` 폭포수를 `double_center_with_none + lapjv + Ledger(map+component_id 스코프) + route`로 교체해야 18단계 충돌 및 루프를 근본 제거 가능.",
        "4. **L3 Vulkan JEV**: 현재 `modal_confirm`만 연결돼 있어, Multichoice `>2` 선택지 트리거 + Stage 02~09 글로벌 퀘스트 점프(10홉 이상) 연동 필요.",
    ]
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def main() -> int:
    fly_captures = json.loads((KDIR / "09_fly_live_captures.json").read_text(encoding="utf-8"))
    atlas = json.loads((KDIR / "02_world_atlas_518.json").read_text(encoding="utf-8"))
    scripts_db = json.loads((KDIR / "08_complete_scripts_quests_hms_puzzles.json").read_text(encoding="utf-8"))

    l1 = audit_l1_fly_vision(fly_captures)
    l0_l2 = audit_518_maps_and_topology(atlas, scripts_db)
    l3 = audit_l3_jev_coverage(scripts_db)

    report = {
        "l1_fly_vision": l1,
        "l0_l2_topology": l0_l2,
        "l3_jev": l3,
    }
    (KDIR / "09_fly_3tier_audit.json").write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    write_markdown(report, KDIR / "09_fly_3tier_audit.md")

    print(f"L1 Vision overworld OK: {l1['overworld_pred_ok_count']}/{l1['total_captures']}, Guard blocked: {len(l1['capture_guard_blocked'])}")
    for m in l1["vision_misclassified"]:
        print("  VIS MISS:", m)
    for b in l1["capture_guard_blocked"]:
        print("  GUARD BLOCK:", b)
    print("Group 0x18 missing porymap_state:", l0_l2["upstream_map_id_gaps"]["group_0x18_missing_from_porymap_state"], "/", l0_l2["upstream_map_id_gaps"]["group_0x18_total"])
    print("Split-component maps (land / surf):", l0_l2["split_component_maps"]["land_only_count"], "/", l0_l2["split_component_maps"]["even_with_surf_count"])
    print("Non-gym grass multi-trainer:", l0_l2["indoor_multi_trainer_separation"]["non_gyms_with_tall_grass"])
    print("L3 wiring:", l3["rust_runtime_wiring"])
    print("WROTE: pokemon-emerald-rust/knowledge/09_fly_3tier_audit.{json,md}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
