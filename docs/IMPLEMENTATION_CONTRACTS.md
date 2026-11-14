# Implementation contracts

These contracts record integration decisions for the approved Windows launcher work. The original numbered requirements remain authoritative.

## Constraints

- One Cargo package, Rust 2021, Slint and slint-build exactly 1.18.1.
- Windows 10 1809+/11 x86_64 MSVC is the production target. Platform-specific code has conditional compilation and Linux alternatives.
- No GTK, libadwaita, Wine, Proton, prefixes, Unix permissions, AppImage or Flatpak integrations.
- Paths are `PathBuf`, composed with path operations rather than separators in strings.
- Slint imports only in `src/ui` and `src/main.rs`.
- Spanish user interface and user-facing errors. English source identifiers, comments and project documentation.
- No commits, no unrelated deletions, no project license without permission.
- No production `unwrap`/`expect` calls; no silent persistence failures.

## Stages and integration

Stages follow the user's numbering. Each stage ends with `bash scripts/check-step.sh step-N` and raw logs under `target/validation/`. Do not mark a stage complete when a gate fails. Dependent frontend workflows can only be fully exercised after their Rust and Slint adapters are integrated; record this explicitly, not as an earlier verification claim.

## Domain

`GameId` wraps UUID. `Game` has name, install_dir, executable, args (`Vec<String>`), working_dir, cover, source, added_at, last_played, playtime_secs, favorite and notes. Time values are Unix seconds, with monotonic `Instant` used for elapsed playtime. `GameSource` is Manual, Folder or Steam with numeric app_id. Optional legacy metadata preserves old fields without an equivalent in the new model.

Library operations add/update/remove/get/toggle_favorite/list; removal never touches game files. Executable identity normalizes paths and is case-insensitive on Windows. Library documents carry `version`; the legacy reader accepts the existing schema and preserves unknown-to-new-domain metadata.

## Storage

One `LibraryStore` trait and one TOML implementation own both `library.toml` and `config.toml`; an in-memory implementation is available for controller tests. These remain separate files as explicitly requested. Data path is roaming application data joined with `Cervus`, unless `portable.txt` is beside the executable, in which case use its sibling `data` folder. No current-directory fallback.

Before replacement, serialize, write a sibling temporary file, synchronize it, and rename over the destination. Never delete the destination before rename. Corrupt data is backed up by copying, never moved or overwritten; a failed backup is surfaced. The controller disables library writes while load has failed. Cover copies are stored under the data folder by UUID filename.

## Controller boundary

The controller exclusively owns application state and process sessions. UI callbacks send commands to a worker. The worker publishes plain Rust snapshots/events; the UI adapter translates them into Slint models and invokes the event loop. Slow dialogs, disk I/O, scans and process operations must not execute on the UI thread.

Only persist time deltas not already checkpointed. Checkpoint every 60 seconds, at natural exit, after Stop and at launcher close. Errors preserve dirty in-memory state and are visible; retries must not double-count time. Prevent duplicate launches per game.

## Security and lifecycle

Native executable arguments are separate values, not shell concatenation. Batch files, shortcuts and Steam URL dispatch need explicit shell escaping and lifetime handling. A command wrapper PID is not the game PID. Never report a successful stop on a failed taskkill. Treat imported names, paths, arguments and Steam metadata as untrusted input.

## QA

QA must be independent of implementation. Run format/build/test/all-target Clippy, inspect production stubs, persistence replacement, process-tree stop, platform cfg boundaries, path construction and Slint layer boundaries. Distinguish Linux evidence from Windows behavior that remains unverified until CI/manual execution.

For local GUI evidence, use an isolated portable profile under `target`, not the user's real application-data directory. A display and desktop automation utilities were detected, but GUI execution has not yet been validated for the new interface.
