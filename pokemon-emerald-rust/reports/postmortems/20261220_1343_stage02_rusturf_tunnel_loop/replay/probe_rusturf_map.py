from utils.mapping.porymap_state import _format_porymap_info

for name in ("RUSTURF TUNNEL ALT", "RUSTURF TUNNEL"):
    r = _format_porymap_info(name, player_coords=(13, 5))
    jm = getattr(r, "json_map", None)
    print("===", name, "json_map?", jm is not None)
    if jm:
        print("dims", jm.get("dimensions"))
        print("objects", len(jm.get("objects") or []))
        for o in (jm.get("objects") or []):
            print(" obj", o.get("local_id"), o.get("x"), o.get("y"), o.get("graphics_id"), o.get("flag"))
