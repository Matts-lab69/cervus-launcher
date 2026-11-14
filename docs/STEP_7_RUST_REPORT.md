# Step 7B Rust integration report

Updated: 2026-11-11. Parent integration supersedes partial dispatch reports.

## Changes

- `engine.rs`: workflow dispatch retained; per-game Stop errors, checked picker
  reservation and distinct friendly Steam absence/unavailability results.
- `dialogs.rs`: shared atomic reservation with RAII release, preventing a
  cancelled OS picker from silently queuing another picker.
- `app.rs`: edit-first executable replacement and centralized presentation copy.
- `view.rs`: retain the game model for identical rows; shared static labels.
- `runtime.rs`: worker-to-event-loop publication, changed-error diagnostics and
  missing exact Steam executable presentation without changing the controller.
- `controller_worker.rs`: typed Steam-not-installed task result.
- `copy.rs` and `build.rs`: generate worker-safe static copy from `texts.slint`.
- `tests/ui_workflows.rs`: memory-store/fake-launcher coverage for add/edit/remove,
  selected imports, launch/stop, failed Stop, preferences, retry and cancelled
  results; friendly missing Steam and unsupported Linux discovery coverage.
- `main.rs`: existing release-Windows subsystem attribute retained; diagnostics
  are integrated by step 8.

## Evidence

Parent and independent QA final runs pass all four gates with 82 Linux tests.
The intermediate missing-constant/Slint compilation errors were resolved.
`STEP_7_CALLBACKS.md` inventories all callbacks and concrete action routes.

No domain/application/infra source or dependency manifest/lockfile was changed.
Bulk import is serial on the controller worker and lacks intermediate progress.
Windows, native pickers and visual keyboard/accessibility behavior are not
validated by these Linux tests.
