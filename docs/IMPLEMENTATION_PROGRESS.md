# Implementation progress

Authority: the user's Windows end-to-end launcher requirements, steps 0–10.
Work directory: `<REPOSITORY_ROOT>`. No commits are authorized.

## Gates

Every stage must pass format, build, tests and all-target Clippy. Historical
output is retained in `target/validation/`; resumption evidence is recorded
below and in `RESUMPTION_LEDGER.md`, `STEP_9_REPORT.md` and `QA_REPORT.md`.

- [x] Step 0: baseline on the project disk; 12 tests pass. Rustup is unavailable.
- [x] Step 1: dependencies, Slint 1.18.1 pinned, no GTK features. All four gates pass; 12 tests.
- [x] Step 2: UUID domain, library operations and compatible legacy migration. Integrated gates pass; 21 tests.
- [x] Step 3: unified durable storage, paths, backup, covers, explicit demo feature. Integrated gates pass; 34 tests.
- [x] Step 4: scanner, native-dialog worker and validated form model. Integrated gates pass; 50 tests. Visual workflows integrate at Step 7.
- [x] Step 5: Windows launch/Stop adapter, controller and monotonic checkpoints. Integrated gates pass; 61 tests. Windows runtime remains unverified.
- [x] Step 6: read-only Steam detection/import, VDF parser and tracked external sessions. Integrated gates pass; 68 tests.
- [x] Step 7: Spanish Slint frontend, worker/event-loop wiring, dialogs/components, callback inventory and regression tests. Linux gates pass; visual/native Windows behavior remains unverified.
- [x] Step 8: minimal rotating logging, panic/fatal diagnostics, runtime unwrap audit and legacy-data review. Linux gates pass.
- [x] Step 9: Windows/Linux CI definition, English README/checklist and current state. Linux gates pass; local MSVC check blocked by missing target/toolchain manager.
- [x] Step 10: independent QA, security review, functional fix wave and final Linux gates. 82 tests pass; Windows/GUI validation remains explicitly outstanding.

## Decisions and boundaries

- Stay in this checkout: the repository has no commits, and the user explicitly requests changes inside the project only. No worktree or commit is created.
- Historical steps 0–6 used the checkout target. This resumption uses the user's `CARGO_TARGET_DIR=<AUDIT_TARGET>` and `TMPDIR=<AUDIT_TARGET>/tmp`; the disk had 13 GB free during final inspection. No legacy data or unrelated temporary directory was deleted.
- Preserve legacy metadata that does not fit the new domain rather than silently discard it.
- Keep Slint out of domain, application and infrastructure. Application events are framework-independent; only the UI adapter invokes the Slint event loop.
- Native executables can be supervised directly. Shell shortcuts and Steam URLs need independent process discovery; wrapper exit is not equivalent to game exit.
- Library corruption must inhibit all library writes until a successful explicit reload. A backup does not authorize replacing the corrupt original.
- Do not add a project license without asking the user. Do not copy CorkyTux code or assets.

## Baseline evidence

- `cargo fmt --check`: exit 0.
- `cargo build --locked --offline`: exit 0.
- `cargo test --locked --offline`: exit 0, 12 passed.
- `cargo clippy --locked --offline --all-targets -- -D warnings`: exit 0.
- `rustup target add x86_64-pc-windows-msvc`: exit 127, rustup not installed.
- Offline Windows check: exit 101, Windows dependency not cached. Online check recorded separately.
- Online Windows check: dependencies downloaded successfully, then exit 101 (`E0463`, Windows standard library is not installed). Windows validation is delegated to the requested CI; no toolchain installation is attempted beyond the requested rustup command.

## Interface review

| Producer / consumer | Contract | Decision |
| --- | --- | --- |
| Domain / store | UUID game IDs, versioned library, legacy metadata | Keep the user's `Vec<String>` arguments; preserve unconvertible legacy fields explicitly. |
| Store / controller | One store trait, library and config methods | Keep the requested `library.toml` and `config.toml`, not a combined replacement file. |
| Controller / UI | Commands and framework-independent snapshots | Worker owns mutable application state; no Slint outside UI/main. |
| Scanner / add/import dialogs | Ranked candidates, suggested name, ambiguity | Scanner stays in application as requested, with filesystem fixtures in tests. |
| Launcher / monitor | Process-tree handle, checkpoint deltas | Wrapper exits cannot be treated as game completion. |
| Step 2 / existing main/tests | New domain must leave the package buildable | Adapt existing consumers in the same stage, then gate. |

Architect review completed read-only. Architectural recommendations that conflict with explicit user requirements are not adopted (combined snapshot file, OsString arguments, scanner in infrastructure).

UI preparation completed read-only. The implementation will centralize visible copy in `ui/texts.slint`, separate the palette from components, use explicit responsive grid geometry, and keep modal keyboard focus separate from library shortcuts. The generic design search returned a documentation-site layout, which is not suitable for this native launcher and is not adopted; the user's explicit Adwaita-inspired specification controls the design.

Security design consultation completed read-only. Enforce system-tool absolute paths, conservative cmd argument validation, no automatic execution during import, no recursive symlink/reparse traversal, internally generated cover names, exclusive temporary/backup creation, original preservation on load error, and owned-session process stopping. Do not infer a game's lifetime from a short-lived dispatch wrapper. Windows-specific API behavior remains subject to CI and manual tests.

Step 2 review caught malformed `games` and `version` fields being silently defaulted; both now reject safely, with regression tests and unchanged-source assertions. Legacy ID collisions also reject safely rather than alias rows. Minor deferred: `GameId::new` remains a compatibility constructor accepting legacy strings; live UI references must use strict `GameId::parse`. UUID case variants intentionally denote the same UUID; rejected colliding legacy rows remain preserved on disk. Rename/restrict the compatibility constructor during cleanup, not by silently assigning different identities to the same UUID.

Step 3 review caught synchronous joins during startup and unordered per-event save threads. Replaced them with one FIFO worker and UI-thread result polling; save errors are visible. Syntax, UTF-8 and semantic load failures now create verified backups without replacing originals. Scoped re-review found all three findings addressed. Atomic replacement now uses `std::fs::rename` on every platform; Windows execution remains unverified.

Step 4 implementation dispatch initially failed after writing partial scanner/argument files. Verified those files, reduced concurrency to one and resumed the same session rather than duplicating it. Completed worker/form/scanner files and validated all four gates independently. Reviewer specification/quality PASS. Native picker interaction and Windows reparse behavior remain unverified; visual dialogs are deliberately connected at Step 7 after controller integration.

Step 5 initially returned partial implementation. Completed shortcut dispatch via `cmd start /WAIT`, corrected cmd payload handling to Windows `raw_arg`, made the production Linux adapter return Unsupported, and added failure/checkpoint/shutdown tests. Reviewer found reloading could discard unsaved state or already-accounted session time; public load/retry now refuse dirty/active state and persistence methods enforce load-error guards. Scoped re-review PASS. `.lnk` activation into existing/breakaway apps cannot be guaranteed by the command wrapper; early wrapper exit is reported as lost tracking, not measured playtime. No Job Objects; Stop uses checked `taskkill /PID /T /F` for owned child sessions.

Step 6 initial implementation returned partial Steam dispatch without tracking. Completed a separate process-lifecycle adapter: wait for new processes under the canonical install directory, retain identity handles, exclude preexisting PIDs/Steam client, track elapsed after first game detection, and check targeted Stop. Reviewer caught incorrect Windows-sys imports and untrusted manifest path escape/root symlinks; corrected all with regression tests and a clean scoped re-review. Windows names are statically verified against cached 0.61.2 bindings, not cross-compiled. Steam anti-cheat/bootstrap processes outside the installation directory remain a runtime tracking limitation.

Historical step-7 handoff: the Slint UI implementer owned root `ui/`; the integration implementer owned Rust UI/controller wiring and `main.rs`. Shared interfaces were fixed in `docs/UI_CONTRACT.md`. That partial handoff is superseded by the resumption evidence below.

## Resumption, 2026-11-11

- Step 7A: formatting corrected; fmt/build/test/strict Clippy all passed, 71 tests.
- Step 7B: actual `UiEngine` wiring retained and completed; reusable grid/modal/toast/skeleton, keyboard and focus routing, copy generation, executable replacement and per-game Stop errors integrated. Initial integrated gates passed with 74 tests; final picker, Steam availability and reviewed workflow regressions bring the suite to 82.
- Step 8: minimal standard-library logging with rotation, panic/fatal notice, error deduplication, production unwrap review and unused UI module removal. Legacy `cervus-data/` is ignored, untouched and not a runtime fallback. Gates all passed, 75 tests.
- Step 9: CI/README/manual checklist and state updated. Linux gates passed, 75 tests. `rustup target add x86_64-pc-windows-msvc`: exit127 (not installed); target `cargo check --locked`: exit101 / E0463 (missing target core). CI definition is not a CI execution.
- Step 10 independent QA: four gates repeated after the fix wave, all exit0, 82 passed. Final functional review's three high-priority workflow findings were corrected and scoped re-review found no new critical/high issue. Windows atomic-replacement runtime remains a medium validation gap rather than a confirmed defect.
- Parent final run: fmt exit0, locked build exit0, 82 tests passed, strict all-target Clippy exit0. Full output: `<AUDIT_TARGET>/resumption-validation/`. Demo-feature compile check also passed.
- Steps 1–6 source, `Cargo.toml` and `Cargo.lock` were not changed. `build.rs` changed only to generate worker-safe static copy from `ui/texts.slint` and propagate build errors without unwrap.
- Known follow-up: native visual/keyboard/picker testing, Windows/MSVC CI and manual process tests, stronger shortcut/Steam containment, stale-temp recovery, directory-flush durability, and immutable CI action pins. No universal Steam/breakaway process-tree guarantee is claimed.
- No GUI, commit, push, package installation or legacy-data deletion was performed.

## Visual repair, 2026-11-12

- Scope: repair the observed Linux dark-system presentation without changing
  the controller or steps 1–6. Work remains in the authorized unborn checkout;
  no commits or package installations.
- Real MainWindow gallery: 11 scenarios × two themes × two window sizes, with
  44 captures under the external target's `visual-audit/final/` directory.
- Actual isolated demo runtime evidence covers system-dark startup, search/name
  input focus, lower-form scrolling, and asynchronous theme/sort/view persistence.
  The gallery itself does not execute controller, Steam or Windows workflows.
- Final native correction round passes the four ordered parent gates: fmt,
  locked build, 93 tests (31 library + 62 integration), strict all-target Clippy.
  Theme coverage passes 8 tests; minimum text contrast 5.00:1 and non-text
  indicator contrast 3.93:1. Logs: external target `visual-audit/final-validation/`.
- Final light/dark review assignments reopened 22 screenshots each and reported
  no verified visual defects. The import viewport regression was corrected and
  rechecked with two complete rows, names, paths and executable choice action.
- Current native fixture checks pass Tab/Shift+Tab and Enter/Space dispatch;
  actual isolated application retry restores the persisted search text after
  repairing invalid config. Long diagnostics stay inside banner/status bounds.
- SHA-256 comparison confirms application/domain/infrastructure sources and
  Cargo manifests remain unchanged throughout this final correction round.
  Complete evidence and boundaries: `VISUAL_REPAIR_LEDGER.md` and
  `VISUAL_QA_REPORT.md`.
- Native Windows/MSVC process, picker and Steam behavior remain unverified.

## Aurora/glass redesign, 2026-11-12

- Approved execution plan: OpenChamber plan
  `dfd68826-5525-493f-86a5-272d618a5b7e`.
- Scope: native Slint visual redesign, visual-only configuration extension and
  background cover processing. Controller, domain, scanner, launch logic and
  existing functional tests remain protected; no commits.
- Initial ordered Linux gates pass: fmt, locked build, 93 tests, strict
  all-target Clippy. Logs: external target `aurora-redesign/baseline/`.
- Block1 integration is implemented and reviewed. Foundation and launcher
  composition are integrated, but final independent review/visual acceptance is
  incomplete. Latest parent gates pass: fmt, locked build,123tests and strict
  all-target Clippy; protected source/test hashes match.
- A native benchmark smoke exits0 through an owned finish handshake. The actual
  app's latest Alt+F4 close probe timed out and needs diagnosis. No final matrix
  or final rendering performance result is claimed.
- The foundation reviewer returned a service usage-limit error, not an approval.
  Detailed current state and outstanding acceptance work are in
  `AURORA_REDESIGN_REPORT.md`.
- Required final matrix: 16 states x 8 accents x 2 themes x 3 sizes = 768
  screenshots, plus native interaction and 0/50/500 first-frame measurements.
- Native Windows font/DPI/system-accent verification remains pending; expanded
  checklist is in `TESTING_WINDOWS.md`.

## Delegation

- Architect: read-only interface and risk consultation.
- Dependency scout: published crate versions/features and platform API sources.
- Rust: domain, storage and application implementation in scoped assignments.
- UI: Slint components and UI adapters in scoped assignments.
- Integration: Windows workflow and documentation.
- QA: independent verification without contributing implementation.

## Step 1 dependency review

- `directories 6.0.0`: resolve the roaming application data folder with the platform API; use `BaseDirs` to avoid unwanted extra path components.
- `rfd 0.18.0`: native file/folder selection on Windows; disable defaults and select only `xdg-portal` for GTK-free Linux development.
- `uuid 1.29.0`, features `v4,serde`: persistent randomly generated game identifiers; retain the existing lock resolution instead of updating Slint's shared transitive UUID dependency.
- `winreg 0.56.0`, Windows-only: read Steam installation information without modifying registry keys.
- Pin `slint` and `slint-build` exactly to `1.18.1`. Declare an opt-in empty `demo` feature before adding its implementation.
- Manifest reviewer: specification PASS and quality PASS. Cargo added eight packages and removed none; existing locked package versions were preserved. No GTK packages were introduced.
- Source verification: published crate manifests and API sources, as reported by the dependency scout; relevant sources include docs.rs for directories 6.0.0/rfd 0.18.0/winreg 0.56.0 and Rust 1.96 rename documentation.
