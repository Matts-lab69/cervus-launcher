# Step 7 UI integration report

Updated: 2026-11-11. This supersedes the obsolete intermediate handoff.

## Current implementation

The existing `UiEngine` workflow implementation was retained and completed.
All seven MainWindow callbacks have Rust bindings; the dedicated controller
worker handles validation/submission, pickers, scanners, folder/Steam import,
edit/remove, launch/stop and configuration. Native pickers/scans run on task
threads and return versioned results. `upgrade_in_event_loop` wraps
`invoke_from_event_loop` in Slint 1.18.1 and schedules model/property updates
on its UI thread. See `STEP_7_CALLBACKS.md` for the full routing inventory.

Late cancelled results are discarded. Native picker reservations reject a
second picker until the existing OS dialog closes instead of queuing silently.
Edits preserve identity/statistics. Removal affects the entry, never game
files. A dedicated edit-first action changes a detail's executable safely.
Stop failures are retained per game; identical game rows do not replace the
model. Imports select all rows initially and report additions, duplicates and
unresolved executables. Windows absence of Steam is distinct from an empty
Steam library; Linux reports unavailability without attempting registry I/O.

Reusable grid, modal, toast and skeleton components are wired to the root.
Popup item-tree navigation confines modal focus; shortcuts use actual Key
control characters and Return does not preempt focused native buttons.
Spanish presentation copy is shared through build-time generated constants.

## Evidence and remaining verification

Initial integrated gates passed with 74 tests; picker and Steam regression
and final workflow/model regression coverage bring the Linux suite to 82. Parent and independent QA runs
passed `cargo fmt --check`, `cargo build --locked`, `cargo test --locked` and
`cargo clippy --locked --all-targets -- -D warnings`.

No GUI was launched. Native visual interaction, accessibility, picker behavior
and Windows execution remain unverified. Bulk additions remain serial on the
dedicated controller worker without intermediate progress; large-library
performance is follow-up work, not a UI-thread blocking operation.
