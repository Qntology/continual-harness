# Diagnostic stage_02 rerun — iter-limit fail (2026-12-20 18:29 KST)

- New manifest 4b193345 (binary 22ba6c88): added `edges` + `d_macro` to the SDS_CANDS debug line.
- Rerun: stage_02 only, --max-iters 8000, PP_NAV_DEBUG=1, started 17:44:32, runner 11260.
- Result: rc=1 passed=False at steps 19792, wall 2456s, battles 140, cog 88, badges 1.
- Never reached ROUTE103 (0 SDS_CANDS lines): location histogram dominated by
  RUSTURF TUNNEL ALT (2837 states) -> ROUTE104 (544) -> RUSTBORO CITY (542) -> ROUTE116 (497)
  -> PETALBURG WOODS (281) ...
- New diagnostics: SDS_CANDS lines 1634; n<=1 in 527; n<=1 with blocked_edges>0 in 19.
  Example tail: `SDS_CANDS map=RUSTURFTUNNEL n=1 ... blocked_edges=2 macro=None d_macro=99
  edges=["ROUTE116","VERDANTURFTOWN","ROUTE116"]`.
- Official progress_pct reads 0.0 because refreezing reset the manifest mtime (stage_01 /
  stage_03 reports predate the manifest); stage_clear_counts.json still has stage_01=1,
  stage_03=1.
- Next: rerun again for Route103 diagnostics, or pursue the tunnel loop / blocked_edges
  collapse (cap-hit blocks the edge permanently within the map visit).
