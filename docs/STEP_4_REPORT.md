# Step 4: Scanner and form workflow

## Implemented APIs

- `application::scanner::{detect_executables, best_candidate, suggest_name, scan_library_folder}` returns path-based candidates, ranked suggestions, and per-install-folder rows including manual-resolution rows. Scanning is depth-bounded, entry-bounded, filters known redistributable/setup noise, and skips symlink/reparse roots and entries. `ImportSummary` carries added, duplicate, and unresolved-executable counts for later controller integration.
- `application::arguments::{parse_arguments, format_arguments}` round-trips separate native argument values, including spaces, empty quoted values, and backslashes; unmatched quotes return a validation error.
- `ui::game_form::GameForm::{from_game, validate}` is the editable UI-independent form model. Validation returns Spanish user-facing reasons or a domain `Game`, preserving existing UUID, timestamps, playtime, and legacy metadata when editing.
- `ui::dialogs::{DialogAdapter, DialogPurpose, DialogTask, DialogResult}` starts native `rfd` dialogs on serialized worker threads and returns selections through an `mpsc` receiver. Cancellation is represented by `Ok(None)`; titles are centralized in `ui::texts`.

## Files

- Added `src/application/scanner.rs`, `src/application/arguments.rs`, `src/ui/dialogs.rs`, `src/ui/game_form.rs`, `src/ui/texts.rs`, and `tests/scanner_tests.rs`.
- Exported scanner and UI modules in `src/application/mod.rs` and `src/ui/mod.rs`.
- `main.slint` and `main.rs` were intentionally not changed; the visual form and event-loop wiring remain Step 7 work.

## Validation

- `cargo fmt`: passed.
- `bash scripts/check-step.sh step-4`: passed fmt, build, tests, and Clippy with `-D warnings`.
- Test suite: 50 passed, 0 failed; 16 tests added for scanner, argument parsing, form validation, and dialog title mapping.

## Remaining verification

- Visual form composition and Slint event-loop integration are unverified and deferred to Step 7.
- Native picker interaction and Windows junction/reparse handling were not exercised on this Linux run; Windows reparse attributes are checked under `cfg(windows)`.
- Executable file readability is checked by opening the path. Runtime launch semantics for `.lnk` and batch files remain the responsibility of the process-launch integration, not this form/scanner layer.
