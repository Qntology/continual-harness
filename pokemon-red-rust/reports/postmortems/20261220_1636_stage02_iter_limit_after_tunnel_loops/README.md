# Postmortem — Track R Group A (5th run, PP_NAV_DEBUG), stage_02 iter-limit fail (2026-12-20 16:36 KST)

## Run identity

- 5th Group A run, manifest `b6f25919…`, binary `ab2ae01a…`, started 16:06:54 with
  `PP_NAV_DEBUG=1` (live NAV_DEBUG logs captured).
- **stage_01 PASSED** (Stone badge, Mudkip Lv16, money 6000, step 9603) at review #15
  (16:27:38).
- **stage_03 PASSED** (badges=3) at review #2.
- **stage_02 FAILED rc=1 passed=False** at max-iters 5000: steps 11502, wall 1653.41s,
  battles 72, cognitive_calls 47, badges 1 (Stone). Official 2/9 = 22.2%.
- Runner exited after stage_02 (no processes, ports free).

## Timeline (stage_02)

- 16:07 Devon Corp 1F → Rustboro buildings → Route 104 → Petalburg Woods → Petalburg City
  → Oldale → Littleroot → …
- ~16:19-16:21 grunt battle WON (money 3228→3448) → item ball 30,2 → Route 114 Fossil
  Maniacs House → Route 116 → Rusturf Tunnel (4826) → stayed until 9354 (escape) →
  Rustboro City → Route 104 → Petalburg City PC (11428) → Route 104 → end at 11498.
- Reviews #18 (16:32:28), #19 (16:34:08), #20 (16:35:56) no progress → streak 3.
- Run ended at 16:35:56: `[STAGES] stage_02 (port 8002) finished rc=1 passed=False`.

## Signature

- stage_02 spent the largest chunk in RUSTURF TUNNEL ALT (4826→9354 = 4528 steps) with
  wild battles (72 battles total in the run) and goal flips (exit TraverseEdge
  ROUTE116@4,10 / Interact Wanda 25,4), before escaping.
- After escape: Rustboro → Route104 → Petalburg City PC → Route104 cycling (reviews 18-19
  no new map).
- Iteration budget (5000 iters) exhausted → rc=1 FAIL.

## Next

- The loops are long but escapable (tunnel escaped at 9354; earlier run escaped Littleroot).
  Options: (a) increase `--max-iters` for stage_02 (e.g. 8000–10000) given the observed
  escape latency, (b) fix the remaining loop (SDS goal flip exit vs Wanda interact).
- Live NAV_DEBUG logs are now captured (stage_02.log) for further analysis.
