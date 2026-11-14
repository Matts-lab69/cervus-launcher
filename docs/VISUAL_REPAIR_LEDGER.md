# Visual repair execution ledger

Date: 2026-11-12. User explicitly authorizes running the GUI for this repair.
Workspace: `<REPOSITORY_ROOT>`, unborn `main`; no commits.
Artifacts and isolated QA data:
`<AUDIT_TARGET>/visual-audit/`.

## Scope

Repair all eight observed UI defects: mixed theme contrast; inconsistent or
invisible inputs; truncated empty-state actions; clipped/overlapping modal
content; blank settings selectors; incomplete About; unused horizontal space;
and redundant Cancel/Close actions. Preserve steps 1–6 and controller logic.
Use one semantic theme-token source, real Slint rendering, and no copied
CorkyTux assets. Add token contrast regression coverage and rerun the four
ordered Cargo gates using the existing external target and `--locked`.

## Root cause evidence before implementation

- The desktop portal returned `(<<uint32 1>>,)` for appearance/color-scheme;
  `gsettings` returned `prefer-dark`. These are read-only observations.
- Historical baseline: `src/ui/runtime.rs` had a non-Windows `system_dark_mode()` returning false (removed by this repair).
  System mode therefore forced custom colors light while standard widgets
  independently chose dark system foregrounds.
- `ui/theme.slint` defines a custom Palette unrelated to the standard widget
  palette. Header/sidebar/form/select/check widgets use standard styling while
  their parent surfaces use custom colors.
- Real 820-wide capture shows nearly white header/sidebar text on pale
  surfaces, three elided empty-state actions and a 250px reserved blank region.
- Real Add capture reproduces a half-clipped title, blank dismiss/submit
  buttons, inconsistent inputs, and an empty candidates heading.
- Maximized capture confirms the hidden detail rectangle still reserves
  layout space. Replace hidden layout items with conditional content.
- Baselines: `before/empty-dark-system-820.png`, `before/add-820.png`,
  `before/empty-maximized.png` under the artifact directory.
- A live X11 display, ImageMagick, xdotool and image reading are available.
  This run can inspect actual Slint pixels; an HTML mockup is not evidence.

## Ownership and interfaces

| Unit | Owned files | Interface |
| --- | --- | --- |
| UI principal | `ui/`, visual implementation report | Preserve MainWindow callbacks/properties; add app-version input; custom Theme tokens. |
| Parent | Rust UI version/system-theme integration, ledger/progress | No controller/domain/infra changes. |
| QA | contrast tests, real Slint gallery example, visual QA report | Read literal light/dark tokens from actual theme source; render exported MainWindow. |
| Scout | read-only pinned Slint APIs | Confirm theme and capture APIs against 1.18.1 source. |

## Checklist

- [x] Reproduce and confirm root cause before code changes.
- [x] Unify Theme and controls; repair affected layouts/copy.
- [x] Verify actual semantic text/background pairs at >=4.5:1. Measured minimum
  text contrast is 5.00:1; minimum non-text indicator contrast is 3.93:1 (>=3).
- [x] Capture all 11 requested screens in both themes at 820x650 and maximized
  1920x1010: 44 actual Slint screenshots, with a dimension-checked manifest.
- [x] Parent/independent screenshot inspection and visual correction passes.
- [x] Independent QA, final review and ordered fmt/build/test/strict Clippy.
- [x] Update implementation progress and record remaining limitations honestly.

## Interactive evidence beyond fixtures

- The actual launcher was built with `--features demo`, started with isolated
  configuration, and displayed all three seeded entries in System/dark mode.
- Ctrl+F filtering and Ctrl+N name typing initially exposed a custom-input
  focus regression. `forward-focus`, the native-input focus output and removal
  of the overlay TouchArea corrected it; actual typed text and filtered rows
  were captured in `runtime/keyboard-search-fixed.png` and
  `runtime/keyboard-name-fixed.png`.
- Scrolling the actual Add form revealed the working-directory input, cover
  field and Notes: `runtime/add-scrolled-bottom.png`.
- The selector's mouse commit initially changed its value without dispatching
  preferences because its popup closed before the callback. Emitting selection
  before popup disposal corrected it. A real-application test waited for async
  persistence and confirmed `theme=light/dark/system`, `sort=last_played` and
  `view_mode=list/grid` in the isolated config. Captures: `runtime/verified-*.png`.
- Escape closed the actual Add modal; normal Alt+F4 shutdown returned exit 0.
  An earlier automation-only `XDestroyWindow`/windowclose probe triggered winit
  BadWindow during input-context cleanup. The capture helper no longer destroys
  native windows directly; it terminates only its side-effect-free fixture child.
  This is not reported as a reproduced normal Settings or normal-close crash.

## Boundaries

- Gallery import/Steam/error screens are fixtures rendered by the real
  MainWindow, not Windows/Steam workflow execution. No games were launched.
- SystemPalette is read-only input for the selected System mode; no OS theme
  setting was changed. The previous Linux false fallback and Rust dark-mode
  writes were removed from the UI adapter, not the controller.
- The selector closes by choosing an option or Escape, not by clicking outside
  (explicit no-auto-close policy keeps its open state synchronized).
- Slint 1.18.1's native TextInput does not expose a cursor-color property; its
  caret is renderer-controlled. All available foreground/background/selection/
  border properties use Theme tokens.
- Settings/About each have one Cerrar action, no Cancelar and no redundant footer.

## Final review correction round

The final functional review identified uncovered error-banner button contrast,
missing input/selector accessible names, stretched short-modal content, selected
card indicator contrast, and retry-load search synchronization. The correction
round, scoped re-review and fresh native validation addressed these findings.
The reported duplicate Settings/About close was already removed before the
review arrived; the current screenshots show one header close action.

- The independent read-only security review found no confirmed or suspected
  security vulnerability in the UI adapter, custom inputs or capture harness.
- A parent SHA-256 baseline for application/domain/infrastructure sources and
  Cargo manifests is stored under `/tmp/opencode/cervus-final-check/` to verify
  that this final correction round preserves those files.
- Native desktop QA uses owned X11 fixture windows; this is not browser QA.
  The fixture logs action callbacks so keyboard activation can be checked
  without launching any game or invoking the controller.
- Ruling: fix native long-error containment and expose configuration-load
  failures through the existing retry banner — the isolated reload test exposed
  diagnostic text painting outside its Toast and no retry action for config-only
  failures. This is a UI-adapter correction, not a controller redesign; if wrong,
  it costs a small presentation rollback and repeated visual validation.
- Native fixture keyboard activation passed: Tab reaches all three cards;
  Enter and Space each emit select followed by play (idle cards) or stop
  (the running fixture card). Six select, four play and two stop callbacks
  were logged without executing those actions. Shift+Tab moves focus back
  from the third card to the second (`runtime/keyboard-final/`).
- The import viewport correction initially regressed to one clipped row.
  This was caught in fresh native captures, not accepted as a pass; explicit
  ScrollView content/viewport dimensions and a bounded checkbox column now
  show two complete rows. Final 22-light/22-dark review reported no verified
  visual defects; per-file reports are retained with final validation logs.
- Ruling: a form field below the scroll viewport is not a clipped-control
  defect when the owned native scroll probe reaches it in full — Add/Edit
  intentionally scroll within a bounded modal. Keep this layout rather than
  expanding the modal beyond 650px; if wrong, the cost is another scroll-layout
  refinement. The reported black Steam frame was not reproduced by parent
  image reading or RGB extrema; it showed the known import-row regression.
- Final parent ordered gates passed: fmt, locked build, 93 tests, and strict
  all-target Clippy. Theme checks pass 8/8, minimum text 5.00:1 and indicator
  3.93:1. All 24 preserved-source hashes match. No fixture processes remain.
- Final actual preference repeat passed six persistence assertions and exit 0.
  The initial attempt used obsolete control coordinates; the current-layout
  repeat passed. Native keyboard retry restored the persisted `Bosque` filter.
- Final functional reviewer: SPEC PASS / QUALITY PASS; all blocking and
  worth-fixing findings addressed. Final read-only security review: no new
  confirmed or suspected security findings.
- Minor (deferred): expand the source-contract test to assert checkbox
  accessibility metadata and exactly one native text-input role. The current
  implementation was independently verified correct; this is extra regression
  coverage, not a known runtime defect. No screen-reader execution is claimed.
- The opt-in demo feature also passes locked check and the full test suite.
- Work is retained in `<REPOSITORY_ROOT>` without commits, as requested.

## Safety

Baseline GUI used isolated `XDG_CONFIG_HOME` under the authorized target,
not the user's library. The baseline process was closed via its own window.
Do not close, move or type into unrelated desktop applications. Do not change
the user's system theme. No package installation or dependency update is
authorized. Keep visual-fixture data separate from live game data.
