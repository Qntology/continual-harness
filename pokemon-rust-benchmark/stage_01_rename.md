# Stage 01 — Rename `custom-rust` → `pokemon-emerald-rust`

- Status: **completed**
- Timestamp: `2026-12-22T20:17:26+09:00`
- Repo: `C:\Users\HP\Documents\GitHub\continual-harness`

## Summary

Renamed the tracked directory `custom-rust` to `pokemon-emerald-rust` with
`git mv` (history preserved) and replaced every textual `custom-rust`
reference in tracked files with `pokemon-emerald-rust`.

- Renamed files: **444** tracked files (`git status` after staging: 441
  renames `R` plus 3 shown as `D`/`A` pairs because similarity fell below
  the detection threshold after reference edits; 64 of the moved files also
  have content edits).
- References updated: **1001 occurrences** of `custom-rust` across **128**
  tracked text files (64 inside the renamed directory, 64 outside it).
- All tracked changes were staged with `git add -u` (nothing committed or
  reset); the working tree has no unstaged tracked changes.
- Other spellings (`custom_rust`, `customrust`, `custom rust`, and case
  variants) had no matches in tracked files; nothing to change.
- All 128 rewritten files were strict UTF-8 (Korean text preserved). A
  post-edit integrity check confirmed every affected file equals its `HEAD`
  blob with only the exact ASCII token replacement (CRLF line endings and
  binary files unchanged); 0 mismatches.
- `Pokemon Red GBC.zip` was not touched. No commit or reset was performed.

## Commands run

Discovery:

```powershell
git grep -l -I "custom-rust"                    # 128 tracked files
git grep -n -I -E "custom_rust|customrust|custom rust"   # no matches (exit 1)
git ls-files | Where-Object { $_ -match 'custom[-_ ]?rust' }  # 444 paths, all under custom-rust/
```

Rename:

```powershell
git mv custom-rust pokemon-emerald-rust
```

Reference replacement (UTF-8-safe Python script, run from repo root):

```powershell
python "C:\Users\HP\AppData\Local\Temp\opencode\replace_custom_rust.py" "C:\Users\HP\Documents\GitHub\continual-harness"
```

The script obtains the file list from `git grep -l -I "custom-rust"`, reads
each file as bytes, decodes strictly as UTF-8, replaces `custom-rust` with
`pokemon-emerald-rust`, re-encodes as UTF-8 and writes the bytes back
(preserving BOM/CRLF). Output:

```text
files_matched=128
files_changed=128
occurrences_replaced=1001
```

Staging (all tracked changes; untracked files untouched):

```powershell
git add -u
```

Verification:

```powershell
git grep -n -I "custom-rust"                          # exit 1, no output
git grep --cached -n -I "custom-rust"                 # exit 1, no output
git grep -n -I -E "custom_rust|customrust|custom rust" # exit 1, no output
git status --short
cd pokemon-emerald-rust
cargo metadata --no-deps --format-version 1
cargo check -p pp-app --release
```

## Verification results

- `git grep -n -I "custom-rust"` and `git grep --cached -n -I "custom-rust"`:
  **no matches** (exit 1).
- `git grep -n -I -E "custom_rust|customrust|custom rust"`: **no matches**
  (exit 1). Case variants also checked: no matches.
- `git status --short`: 513 lines total — 441 renames `R`
  (`custom-rust/... -> pokemon-emerald-rust/...`), 3 deleted `D` + 3 added
  `A` entries for the 3 moved files whose similarity dropped below the
  rename-detection threshold, 64 modified files `M` outside the renamed
  directory, 2 untracked entries (`Pokemon Red GBC.zip` and
  `pokemon-rust-benchmark/`). All tracked changes are staged; no unrelated
  tracked files modified.
- Content integrity check against `HEAD`: 444/444 moved files verified,
  128/128 reference files verified, 123 binary files byte-identical,
  **0 mismatches**, no extra or missing changed files. This also confirms
  Korean text and CRLF line endings were preserved.
- `cargo metadata --no-deps --format-version 1` from
  `pokemon-emerald-rust`: **exit 0**. 10 workspace packages (`pp-types`,
  `pp-shard`, `pp-vision`, `pp-nms`, `pp-model`, `pp-bridge`, `pp-runtime`,
  `pp-overlay`, `pp-bench`, `pp-app`), all manifest paths under
  `pokemon-emerald-rust`.
- `cargo check -p pp-app --release` from `pokemon-emerald-rust`: **exit 101**
  after ~34 s (compile stopped on a pre-existing missing asset, not the
  rename):

```text
error: couldn't read `crates\pp-overlay\src\../assets/dock.js`: 지정된 파일을 찾을 수 없습니다. (os error 2)
 --> crates\pp-overlay\src\hygiene.rs:5:27
  |
5 | pub const DOCK_JS: &str = include_str!("../assets/dock.js");
  |                           ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

error: could not compile `pp-overlay` (lib) due to 1 previous error
```

## Caveats

- `crates/pp-overlay/assets/dock.js` is missing from `HEAD` as well
  (`git cat-file -e HEAD:custom-rust/crates/pp-overlay/assets/dock.js` exits
  128); the directory contains only `dock.css` and `dock.html`. The full
  `pp-app` build was therefore not completed in this stage; the lead handles
  the full build. No asset was fabricated.
- `git status` / `git diff --cached` detect 3 of the 444 renames as
  delete/add pairs because their similarity fell below the threshold after
  many reference edits (`knowledge/README.md`,
  `reports/model_improvement_ledger.jsonl`,
  `reports/postmortems/20261220_1555_stage02_littleroot_houses_loop/current_validation_baseline.json`).
  They were still moved with `git mv` and are byte-for-byte the expected
  transformed copies of their old paths; only Git's rename display/detection
  is affected.
- `cargo check` created `pokemon-emerald-rust/target/` (ignored by the
  directory's `.gitignore`). `Cargo.lock` content was not changed.
- The untracked benchmark log (`pokemon-rust-benchmark/STAGE_LOG.md`) still
  mentions `custom-rust` in its historical scope description; it is untracked
  and not part of `git grep`, which covers tracked files only.
