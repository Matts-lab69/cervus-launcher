# Step 8 robustness

Updated: 2026-11-11.

## Implemented

The minimal standard-library logger in `src/diagnostics.rs` writes timestamped
records to `<data>/logs/cervus.log`, rotates at 1 MiB to `cervus.log.1`, and
escapes CR/LF to retain one physical line per record. No tracing/appender
dependency or lockfile change was needed. Worker diagnostics record changed
load/config/command errors without logging them on every polling interval.

The panic hook is installed before UI initialization, uses `try_lock` when a
logger exists, records the panic and shows an error notice. It does not claim
to recover state after a panic: the notice asks the user to restart. Fatal UI
initialization errors are logged and surfaced, returning a failure exit code.

Logger tests use isolated temporary data only. The former public logger test
that resolved the real user-data directory was removed before execution.
The rotation unit test runs without installing a global panic hook or opening
a message dialog. No GUI was launched.

`game_form.rs:164` was a test helper rather than a production unwrap; it was
still changed to checked parent mapping as requested. Inspection found no
`unwrap()`/`expect()` in production source paths. Test assertions are distinct.
The unused `state.rs` placeholder and the unregistered duplicate `workflow.rs`
were removed; runtime uses `workflows.rs`.

## Legacy checkout data

`cervus-data/` remains untouched and already appears in `.gitignore`.
`AppDirs::resolve` uses `directories::BaseDirs` or `<exe>/data` with
`portable.txt`; it never falls back to the checkout directory. Recommended
follow-up: archive/move the legacy folder only with explicit user permission,
after checking its content against current user data. No deletion or migration
was performed.

## Verification

`cargo fmt --check`, `cargo build --locked`, `cargo test --locked` (75 passed),
and strict all-target Clippy all passed in the parent session. An initial
Clippy `items_after_test_module` failure in `dialogs.rs` was corrected by moving
the unit test module below implementation items, then all gates were rerun.
