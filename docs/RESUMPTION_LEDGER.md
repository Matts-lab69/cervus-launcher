# Steps 7–10 execution ledger

Authority: the user's approved resumption request, 2026-11-11.
Workspace: `<REPOSITORY_ROOT>`; unborn `main`, no commits authorized.
Build artifacts: `<AUDIT_TARGET>`.

## Scope and constraints

Preserve steps 1–6; change earlier modules only for an evidenced requirement.
Linux development, Windows 10 1809+/11 x86_64 MSVC target. No GUI launch,
package installation, commits, or unrelated external writes. All Cargo gates
use `--locked` (except formatting). No Slint in domain/application/infra.
No Wine, Proton, GTK, libadwaita, Unix permissions or Linux packaging.

## Interfaces and ownership

| Units | Boundary | Decision |
| --- | --- | --- |
| Architecture / Rust / UI | Current code vs old reports | Inspect real code first; old integration report is stale. |
| Rust / Slint presentation | Existing exported structs, properties and callbacks | Preserve names; coordinate additive contracts explicitly. |
| Robustness / runtime | Logger initialization and panic notification | Integrate after step 7 gates; no new dependency required. |
| Integration / QA | Documentation and CI vs executed evidence | Distinguish Linux checks from unexecuted Windows checks. |
| All tasks | Repository without commits | Work in the authorized checkout; review files directly. |

## Progress

- [x] 7A: `cargo fmt`, `cargo fmt --check`, `cargo build --locked`,
  `cargo test --locked`, `cargo clippy --locked --all-targets -- -D warnings`
  all exit 0; 71 tests passed. Formatting affected engine/runtime/workflows.
- [x] 7B: Real UI gaps, callback inventory and components integrated. Four gates
  passed with 74 tests at the first integrated checkpoint; final regressions
  bring the passing suite to 82. Native visual behavior is unverified.
- [x] 8: Rotating logging, panic/fatal notification, production panic-path
  audit and legacy data review. Four gates pass, 75 tests. Initial Clippy
  test-module ordering failure corrected and all gates rerun successfully.
- [x] 9: Windows/Linux CI, manual checklist, README, real state and target
  attempt. Four Linux gates pass, 75 tests. `rustup` exit127; MSVC check E0463
  exit101 because the target standard library is absent. CI not executed.
- [x] 10: Independent QA, code/security review, correction wave and final gates;
  82 tests pass. No critical/high finding remains open. Windows/GUI tests are
  explicitly outside the demonstrated Linux evidence.

## Findings verified before implementation

The previous audit's claim that `game_form.rs:164` was a production unwrap was
incorrect: that helper is inside `#[cfg(test)]`. Review real runtime paths.

`docs/STEP_7_INTEGRATION_REPORT.md` predates `UiEngine` workflow handling and
the three tests in `tests/ui_workflows.rs`. It is not evidence that those
implementations are absent. Native visual behavior remains untested.

## Delegation

- Architecture: read-only current-flow and gap inspection.
- Rust: UI adapter/worker/workflow integration and memory-store/fake-launcher tests.
- UI: Slint presentation, components, focus and keyboard behavior.
- Integration: Windows CI and English testing/project documentation.
- QA: independent verification after implementation, no implementation authorship.

## Evidence policy

Run all four gates after each step; do not mark a failed gate complete.
Windows runtime, native pickers and visual accessibility are not verified by
Linux build/tests. Preserve that distinction in all final reports.

## Parent verification and review decisions

- Final parent gates (including the Enter routing fix): fmt exit0; build
  exit0; test exit0, 82 passed; strict all-target Clippy exit0. Full output lives under
  `<AUDIT_TARGET>/resumption-validation/`.
- Additional `cargo check --locked --features demo`: exit0.
- Independent QA repeated all four gates on the integrated tree: exit0,
  82 passed. `docs/QA_REPORT.md` records one medium validation gap: Windows
  replacement has not been exercised, not a demonstrated replacement bug.
- Security review found no critical/high issue. See `SECURITY_REVIEW.md`.
- Ruling: preserve steps 1–6 rather than redesign process ownership/storage
  for low-severity hardening observations. Cost: known shortcut/Steam tracking,
  fixed-name stale temporary recovery, directory-flush durability and CI action
  pinning remain explicit backlog rather than claimed guarantees.
- Ruling: native PID reuse was not accepted as a verified vulnerability:
  retained Child/OwnedHandle prevents object/PID reuse while handles remain
  open, verified against Microsoft's PROCESS_INFORMATION documentation.
  Cost: future refactors must preserve handle lifetime; tree-stop behavior is
  still not established on Windows.
- Ruling: native popup item-tree confinement replaces ad-hoc Tab interception;
  Key.Escape/Delete compare against event.text and compile on pinned Slint.
  Cost: actual desktop focus/geometry still requires manual Windows QA.
- The unused state placeholder and unregistered duplicate workflow module
  were removed. No domain/application/infra source, manifest or lockfile was
  changed during this resumption. Build-script changes share static UI copy.
- User's integration decision is already explicit: preserve checkout and make
  no commits/pushes. No integration menu or worktree cleanup is appropriate.
- Final functional reviewer findings R1–R8 were addressed: failed removal no
  longer reopens its modal, native picker cancel restores workflow state,
  candidate/import models retain identity during same-length changes, explicit
  status/pending flags drive feedback/retry, styled button states are real,
  selection gates import, empty scans explain the result and unused API is
  removed. Scoped re-review found no new critical/high defect. The remaining
  low-severity empty-scan observation was then fixed with an additional test;
  independent QA repeated all gates (82 passed).
- Ruling: backend diagnostic literals (R9) are retained under the explicit
  steps 1–6 preservation requirement, avoiding an application-to-UI dependency.
  Cost: a later framework-neutral error-code/localization boundary is needed
  for complete backend-message localization. Presentation strings are shared.
