# Stage 02 — Copy `pokemon-emerald-rust` → `pokemon-red-rust`

- Status: **completed**
- Timestamp: `2026-12-22T20:30:46+09:00`
- Repo: `C:\Users\HP\Documents\GitHub\continual-harness`

## Summary

Created `pokemon-red-rust` as a complete copy of `pokemon-emerald-rust`
(excluding the top-level `target/` build directory), gave it its own
`pokemon-red-rust` path identity, and switched the copied app's CLI/game
identity to Pokemon Red.

- Copied **445 files** (552,386,971 bytes) excluding `target/`; source and
  destination file lists are identical, with **0 SHA-256 mismatches**.
- Replaced **733 occurrences** of `pokemon-emerald-rust` with
  `pokemon-red-rust` across **64 strict-UTF-8 files** inside
  `pokemon-red-rust` only. No non-UTF-8 files needed skipping; CRLF/BOM bytes
  were preserved by byte-exact replacement after strict UTF-8 validation.
- Code identity changes:
  - `pokemon-red-rust/crates/pp-app/src/pilot.rs`: renamed
    `run_emerald_splits` → `run_red_splits`; replaced all **4**
    `GameTitle::Emerald` with `GameTitle::Red`.
  - `pokemon-red-rust/crates/pp-app/src/main.rs`: renamed enum variant
    `EmeraldSplits` → `RedSplits`; updated dispatch target
    `pilot::run_emerald_splits` → `pilot::run_red_splits`; changed
    `ServeBridge` `--game` default from `"emerald"` to `"red"`.
  - Deliberately left Red split state paths, milestone constants, report file
    names, and schemas for Stages 03/04.
- `pokemon-emerald-rust` was not modified; `Pokemon Red GBC.zip` was not
  touched; no commit or reset was performed.

## Commands run

Copy (Python `shutil.copytree` with `copy2`, ignoring only the source root's
`target/` directory), followed by file-list/size/SHA-256 comparison:

```powershell
python -  # copytree(pokemon-emerald-rust, pokemon-red-rust, ignore=root target/)
```

```text
copy_seconds 0.67
src_count 445
dst_count 445
file_lists_match True
sizes_match True
hash_mismatches 0
dst_target_exists_after_copy False
dst_dock_js_exists True
```

Reference replacement (UTF-8-safe, inside `pokemon-red-rust` only):

```powershell
python -  # strict UTF-8 check, then bytes.replace(pokemon-emerald-rust -> pokemon-red-rust)
```

```text
files_changed 64
occurrences_replaced 733
skipped_non_utf8 []
```

Verification:

```powershell
# from pokemon-red-rust
cargo metadata --no-deps --format-version 1
cargo check -p pp-app --release

# from repo root
git grep -n -I "pokemon-emerald-rust" -- pokemon-red-rust
git grep --cached -n -I "pokemon-emerald-rust" -- pokemon-red-rust
git add -A pokemon-red-rust
```

## Verification results

- **Copy completeness**: `pokemon-emerald-rust` = **445** files excluding
  `target/`; `pokemon-red-rust` = **445** files excluding `target/`; file
  lists identical, sizes identical, SHA-256 mismatches **0**.
  `pokemon-red-rust/target` did **not** exist immediately after the copy.
- **Path replacement**: filesystem-wide scan of `pokemon-red-rust` (excluding
  `target/`) found **0** remaining `pokemon-emerald-rust` occurrences.
- **`git grep -n -I "pokemon-emerald-rust" -- pokemon-red-rust`**:
  **exit 1, 0 matches** (no historical strings).
- **`git grep --cached -n -I "pokemon-emerald-rust" -- pokemon-red-rust`**:
  **exit 1, 0 matches**.
- **`cargo metadata --no-deps --format-version 1`** from
  `pokemon-red-rust`: **exit 0**, **10** workspace packages, all manifest
  paths under `pokemon-red-rust`.
- **`cargo check -p pp-app --release`** from `pokemon-red-rust`:
  **exit 0**, elapsed **45.38 s** wall (``Finished `release` profile
  [optimized] target(s) in 45.20s``), 0 errors, 7 warnings. Tail:

```text
warning: `pp-app` (bin "raon-pokepilot") generated 7 warnings (run `cargo fix --bin "raon-pokepilot" -p pp-app` to apply 3 suggestions)
    Finished `release` profile [optimized] target(s) in 45.20s
```

- **`target/` handling**: `pokemon-red-rust/target` was absent right after
  the copy, then recreated by `cargo check`; it is ignored by
  `pokemon-red-rust/.gitignore:1:target/`.
- **Staging**: `git add -A pokemon-red-rust` exited **0**; **444** files
  staged (`A` entries), 0 unstaged changes in `pokemon-red-rust` and 0
  unstaged changes in `pokemon-emerald-rust`. `git ls-files` counts:
  emerald **444**, red **444**.
- **Scope check**: `git diff --name-only -- pokemon-emerald-rust` = empty;
  no files outside `pokemon-red-rust` and the Stage 02 records were changed.

## Caveats

- `pokemon-red-rust/crates/pp-overlay/assets/dock.js` **was copied** and is
  present on disk (needed by `include_str!` in `pp-overlay`), but the root
  `.gitignore` rule `*.js` (`.gitignore:3:*.js`) ignores it. Therefore
  `git add -A pokemon-red-rust` staged 444 files and left `dock.js` ignored /
  untracked, matching the tracked-file state of `pokemon-emerald-rust`.
- `cargo check` recreated the ignored `pokemon-red-rust/target/` directory;
  it was not copied from emerald and is not staged.
- Red split state paths, milestone constants, report file names, and schemas
  are intentionally unchanged in Stage 02 (handled by Stages 03/04).
- Existing Stage 01 staged changes, the untracked
  `pokemon-rust-benchmark/` records, and `Pokemon Red GBC.zip` were left
  untouched. No commit or reset was performed.
