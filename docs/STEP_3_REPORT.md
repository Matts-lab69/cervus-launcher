# Step 3 implementation report

## API and behavior

- Replaced `LibraryRepository` and `ConfigRepository` with `application::ports::LibraryStore`, supporting library/config load and save. Added thread-safe `MemoryLibraryStore` and `TomlLibraryStore` in `infra::library_store`; the two TOML documents remain separate.
- `AppDirs::resolve` locates roaming application data joined with `Cervus`; `AppDirs::from_executable` resolves portable `data` beside `portable.txt`/the executable. Removed current-directory fallback.
- TOML writes serialize before exclusive creation of the sibling `.toml.tmp`, write and sync, then use `std::fs::rename` without deleting the destination. Syntax, invalid UTF-8, and semantic library errors copy to an exclusive `.bak`/numbered backup and preserve the source. Missing library alone returns an empty library. Parse/I/O failures remain errors.
- Config now includes `Theme::{System, Light, Dark}`, `SortMode`, `ViewMode`, window size defaults (1000x650, minimum 800x500 on load), search and legacy-compatible selected-game string. Library selection resolves `Game::legacy_id`.
- Added UUID-named cover import under `covers/`, with extension and 10 MiB checks. No game-install files are removed.
- `ui::storage_worker::StorageWorker` serializes startup loads and all saves through one FIFO queue. Main starts immediately, polls worker results on a Slint timer, and routes load/save errors to UI status. Failed library/config loads independently block their writes. Shutdown queues stop after pending commands and drains worker before return. `--features demo` seeds three sample entries only when library file is absent.
- Startup verifies data-directory writability with an exclusive UUID probe and removes only that probe.
- Kept migration codec in `infra::library_toml`; removed standalone config/library repository implementations.

## Validation

Command: `CARGO_TARGET_DIR=<REPOSITORY_ROOT>/target TMPDIR=<REPOSITORY_ROOT>/target/tmp CARGO_BUILD_JOBS=2 bash scripts/check-step.sh step-3`

- fmt, build, tests and clippy: pass.
- 34 total tests passed (12 unit, 22 integration). Includes atomic replacement, rename failure/source preservation, stale temp, syntax/semantic/UTF-8 backup, deterministic backup failure, FIFO save ordering, missing library, legacy migration, portable path, cover import and config defaults.
- `cargo check --features demo`: pass.

## Remaining concerns

- Demo entries point to placeholder executables under the profile's `demo` directory; they are demonstration-only and do not represent a completed process launcher.
- `std::fs::rename` replacement and roaming-directory resolution have not been validated on Windows in this run.
