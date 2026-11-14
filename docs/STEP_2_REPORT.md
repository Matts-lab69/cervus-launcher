# Step 2 implementation report

## API and behavior

- Added UUID-backed `GameId`, the requested `Game` fields, and `GameSource::{Manual, Folder, Steam { app_id }}`. Legacy platform/install status, artwork, original IDs, raw launch arguments, and unmodeled TOML fields remain serializable.
- `Library` now provides `add`, `update`, `remove` (entry only), `find`/`find_mut`, `toggle_favorite`, and filtered listing. Listing supports name, last-played, playtime, and added-at ordering plus case-insensitive Unicode lowercase name matching and favorites-only filtering.
- Executable identity uses canonical paths when available and lexical normalization otherwise; comparisons fold case on Windows only.
- TOML reader migrates schema v1 rows and unknown metadata into the v2 document while retaining original legacy row/root values. Legacy argument strings are tokenized with quote handling, and legacy IDs map to deterministic UUIDs that remain stable after save/reload. Versions above 2 are rejected without rewriting the source.
- Legacy versions/types, required root and row fields, optional legacy field types, and future schema versions are validated strictly. UUID or executable collisions reject migration without rewriting source data. V2 documents are checked for blank IDs/names/paths, nil or repeated UUIDs, and duplicate executable identities.
- Adjusted application service and launcher consumers for new fields; removed seeded fake games. Localized infrastructure/domain errors.

## Validation

Command: `cargo fmt && CARGO_TARGET_DIR=<REPOSITORY_ROOT>/target TMPDIR=<REPOSITORY_ROOT>/target/tmp CARGO_BUILD_JOBS=2 bash scripts/check-step.sh step-2`

- fmt: pass
- build: pass
- tests: pass, 21 integration tests (5 domain, 7 TOML repository, 9 compatibility tests); unit/doc test targets contain 0 tests
- clippy: pass

## Changed files

- `src/domain/{errors,game,ids,library,query}.rs`
- `src/application/library_service.rs`
- `src/infra/{errors,library_toml}.rs`
- `src/main.rs`
- `tests/{domain_tests,toml_repository,u2_tests}.rs`
- `docs/STEP_2_REPORT.md`

## Remaining concerns

- Linux validation does not prove Windows path canonicalization/case behavior; that policy is covered conditionally but needs Windows CI/manual validation.
- Legacy launch argument parsing handles quoted tokens and escaped quote/backslash characters, but intentionally retains original raw arguments for a later launcher-specific compatibility decision.
- Ambiguous legacy UUID mappings and executable duplicates fail closed rather than assigning replacement IDs; migration remains lossless because repository loading does not modify the source file.
