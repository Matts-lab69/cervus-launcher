# Step 10 — Independent QA report

## Scope and execution

Report-only review of the checked-out source; no application code was edited and no GUI was launched. This final pass is scoped to the closed UI fixwave documented in `docs/FINAL_FIX_REPORT.md`; it is not a broader re-audit.

Commands were run in the requested order with `CARGO_TARGET_DIR=<AUDIT_TARGET>` and `TMPDIR=<AUDIT_TARGET>/tmp`:

The four requested gates were executed in order after the final UI fixwave. The results below are from this independent run:

| Command | Result / exit |
| --- | --- |
| `cargo fmt --check` | passed, exit 0 |
| `cargo build --locked` | passed, exit 0 |
| `cargo test --locked` | passed, exit 0; **82 tests passed**, 0 failed/ignored (28 library + 8 controller failures + 3 controller process + 5 domain + 5 scanner + 6 Steam + 7 TOML repository + 10 U2 + 10 UI workflows). `main`, Windows-only process integration test binary, and doc tests each ran 0 tests. |
| `cargo clippy --locked --all-targets -- -D warnings` | passed, exit 0 |

The source inspection found no `TODO`, `todo!`, `unimplemented!`, “not implemented”, or generic `"error"` placeholder matches in `src/**/*.rs`. This is a bounded text search, not proof that every feature is complete.

## Findings

### Resolved — UI fixwave issues (no high/critical findings remain in this scoped review)

The final fix report documents R1–R8: running-game removal rejection clears confirmation while retaining the game; cancelled library picker clears its workflow state; candidate/import row updates preserve model identity; persistent error/pending flags include `library_error`; save retry requires pending writes and an error; themed button styling and keyboard/accessibility behavior; empty scan reports `NO_RESULTS`; and unused APIs were removed. Relevant UI workflow and model tests passed in this run. These are considered resolved for this scoped review; no critical or high finding remains. This does not claim GUI-level verification.

### Medium — Atomic replacement behavior is only demonstrated on Linux

`src/infra/library_store.rs:187-206` writes a temporary file, syncs it, and calls `fs::rename(from, to)` for replacement. The test `replace_overwrites_existing_file` at lines 270-277 passed on this Linux host. The implementation has no platform-specific replacement path; the Linux result does not establish that replacing an existing destination succeeds on Windows. This matters for routine library/config saves after the destination already exists. Windows compilation/runtime was not available here, so treat the Windows consequence as unverified, not as a confirmed Windows failure. Corruption backups are copied without replacing/deleting the source (`:66-95`, `:208-251`), and tests cover preservation and failed-backup behavior.

## Source review notes (not findings)

- **Layering:** Slint imports/usages were found in UI modules (`src/ui/view.rs`, `src/ui/runtime.rs`, `src/ui/app.rs`, `src/ui/mod.rs`); no Slint import was found under domain, application, or infra. No evidence of UI toolkit dependency crossing into those layers was found by this search.
- **Process stop / Steam ownership:** Native process stop uses `taskkill.exe` with `/PID <pid> /T /F` (`src/infra/process_launcher.rs:41-65`). Steam tracking has tests for AppID plus exact install root/owned parent and does not claim baseline processes (`src/infra/steam_process.rs` tests; command run confirms both pass). These facts do **not** prove Windows runtime behavior or a universal guarantee that every descendant/process tree is stopped.
- **Runtime/callback and copy:** The UI runtime creates the controller worker, handles commands through `UiEngine`, then publishes snapshots/workflows to the UI (`src/ui/runtime.rs:19-30, 43-110, 128-154`). Static copy is generated from `ui/texts.slint` for worker threads (`src/ui/copy.rs:1-4`). No GUI interaction was performed.
- **Focus/keyboard source review:** `ui/main.slint:265-268` handles Return via bubbling `key-pressed` and checks modal/selection/search focus; `ui/components/GameCard.slint:40-42` handles Return by invoking the card's clicked/activated callbacks; `ui/components/GameGrid.slint:9,22` routes activation with the game ID and running state. This is a source-level observation only: GUI and actual keyboard/focus behavior were never executed or verified interactively.
- **Steam availability:** Latest UI workflow tests cover Steam absence as a friendly empty result and Steam discovery unavailable on Linux (both passed). `TaskResult::SteamNotInstalled` and the Windows worker's `steam_path` distinction were not runtime-tested on Windows; a missing Steam installation remains distinct from an empty library by the reported source change, not by a Windows execution here.
- **Paths/arguments:** The reviewed code uses `PathBuf`/`Path::join` for filesystem paths; process launching passes native args with `Command::args`, and shell dispatch has explicit input rejection/quoting (`src/infra/process_launcher.rs:88-116, 167-188`). Tests cover argument parsing/round trips and paths containing spaces/unicode. This does not establish all Windows path or shell edge cases.
- **Diagnostics and legacy data:** Runtime/controller errors are sent to diagnostics (`src/ui/runtime.rs:48-59, 114-125`); diagnostics rotation has a passing unit test. TOML repository tests cover legacy migration, malformed documents, and preservation on invalid/future data. No panic/logging issue was established by this source review.

## Limitations

- Windows target was not installed. A Windows target check could not be completed: the recorded target-install attempt returned exit 127, and the attempted target compile reported `E0463` (target standard library unavailable). No Windows build or runtime claim is made.
- No GUI was run; visual layout, accessibility, native dialogs, and end-to-end desktop behavior remain unverified.
- Results cover this checkout and host only; no performance, packaging, installer, or real Steam-client validation was performed.
