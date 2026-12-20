from utils.mapping.porymap_state import _format_porymap_info

r = _format_porymap_info("PETALBURG CITY GYM", player_coords=(4, 111))
jm = getattr(r, "json_map", None)
print("json_map?", jm is not None)
if jm:
    print("dims", jm.get("dimensions"))
    print("grid rows", len(jm.get("grid") or []))
    print("objects", len(jm.get("objects") or []))
    print("warps", len(jm.get("warps") or []))
    print("ascii lines", len((jm.get("ascii") or "").split("\n")))
    print("ascii head", (jm.get("ascii") or "")[:200])
    for o in (jm.get("objects") or [])[:10]:
        print("obj", o.get("x"), o.get("y"), o.get("graphics_id"), o.get("trainer_type"))
