# Independent visual QA report

## Scope and method

This consolidated report covers the 44 real-window screenshots listed in `<AUDIT_TARGET>/visual-audit/final/manifest.json`: 11 `MainWindow` scenarios, light and dark themes, at 820×650 and maximized 1920×1010. Separate light/dark review assignments opened the final 22 PNGs each and reported 22 PASS each, with no verified visual defects. The parent independently verifies their findings and performs owned-window native interaction checks; no screenshot reviewer claims those interactions as their own. Per-theme reports are retained in `visual-audit/final-validation/reviews/` under the external target.

The example uses the actual Slint `MainWindow`, but its rows, form values, and error/status states are static fixtures. It does not create an `AppController`, access the user's library, launch games, or perform Steam discovery. Therefore these captures verify visual rendering/layout only, not real library/controller workflows. The `import-steam` frame is a static presentation fixture, not proof of Steam integration; Windows and Steam runtime behavior were not tested.

## Capture-by-capture visual review

Each cell describes the matching PNG for that scenario/theme/size. The common shell keeps the header, sidebar, content panel, and status strip inside the captured width at both sizes. At 820×650, the three demo cards fit in one row; at 1920×1010, the body expands while cards retain a compact left-aligned cluster.

| Scenario | Dark 820×650 | Light 820×650 | Dark 1920×1010 | Light 1920×1010 |
|---|---|---|---|---|
| `empty` | `dark-820x650-empty.png`: dark empty panel with folder glyph now centered above Spanish guidance and three full-width actions; labels are readable. | `light-820x650-empty.png`: same centered hierarchy on pale surfaces; dark text and blue primary action remain legible. | `dark-maximized-empty.png`: wide panel; folder glyph is centered with heading/hint, and actions span the panel. | `light-maximized-empty.png`: same full-width layout with centered icon and copy on light surfaces. |
| `demo` | `dark-820x650-demo.png`: three cards in a compact row, with favorite/running/missing indicators and readable names/status. | `light-820x650-demo.png`: same three-card hierarchy; contrast remains clear and warning text is amber. | `dark-maximized-demo.png`: three cards remain clustered at the left of the expanded workspace, leaving substantial unused horizontal space. | `light-maximized-demo.png`: same compact card cluster and large open area. |
| `add` | `dark-820x650-add.png`: centered modal; title, visible input values, candidate button and footer actions are readable. Scrollbar indicates more form fields below the viewport. | `light-820x650-add.png`: same form layout and legible controls; lower fields are below the visible scroll region. | `dark-maximized-add.png`: modal remains centered and fixed-width against the wide shell; visible fields fit, with the scrollbar showing additional content. | `light-maximized-add.png`: same centered modal and scroll affordance; bottom fields are not shown in the captured scroll position. |
| `edit` | `dark-820x650-edit.png`: edit form and candidate row are readable; modal covers most of the selected detail context. | `light-820x650-edit.png`: same; visible input/candidate/action contrast is clear. | `dark-maximized-edit.png`: selected Ñandú card and detail panel are visible behind the overlay; edit modal stays centered with the same clipped-to-scroll form viewport. | `light-maximized-edit.png`: same selected context and centered edit modal on light theme. |
| `import-folder` | `dark-820x650-import-folder.png`: two import rows, selection checkbox, missing-executable warning and choice action are visible; footer actions fit. | `light-820x650-import-folder.png`: same rows and warning; checkbox state and button labels are legible. | `dark-maximized-import-folder.png`: modal remains centered; rows and footer fit without stretching excessively. | `light-maximized-import-folder.png`: same centered, readable import list. |
| `import-steam` | `dark-820x650-import-steam.png`: visually identical static two-row import fixture; no Steam-specific discovery result is shown. | `light-820x650-import-steam.png`: same static import rows and clear controls. | `dark-maximized-import-steam.png`: centered fixture modal with readable rows and actions; it does not evidence Steam runtime behavior. | `light-maximized-import-steam.png`: same static fixture presentation. |
| `remove` | `dark-820x650-remove.png`: confirmation title, retention explanation, cancel and red destructive action are readable. | `light-820x650-remove.png`: same hierarchy; destructive action is distinct from cancel. | `dark-maximized-remove.png`: selected item/detail context appears behind the dim overlay; confirmation modal remains centered and action is clear. | `light-maximized-remove.png`: same context and legible destructive confirmation. |
| `settings` | `dark-820x650-settings.png`: appearance, sort and view selectors show current values; labels and controls are readable, with one top-right Close action and no duplicate footer action. | `light-820x650-settings.png`: same; the modal fills most of the window but remains readable and has no duplicate footer. | `dark-maximized-settings.png`: centered settings modal has comfortable control width, one Close action and no duplicate footer. | `light-maximized-settings.png`: same centered layout and single close action. |
| `about` | `dark-820x650-about.png`: centered product copy/version and a single top-right Close action; no duplicate footer close. | `light-820x650-about.png`: same content and single close action with readable text. | `dark-maximized-about.png`: fixed-width centered About modal with generous surrounding space and single close action. | `light-maximized-about.png`: same centered composition and single close action. |
| `error` | `dark-820x650-error.png`: error banner has readable message and retry/open-data actions; empty state correctly reports zero games; persistent bottom status and retry-save are visible. | `light-820x650-error.png`: same; red banner text is legible and the count is zero. | `dark-maximized-error.png`: full-width banner and bottom status/actions remain within the expanded window; empty state is consistent with zero games. | `light-maximized-error.png`: same; message/action alignment remains clear at full width. |
| `toast` | `dark-820x650-toast.png`: success status is displayed in the bottom strip with the demo cards above. | `light-820x650-toast.png`: same status and card layout with readable text. | `dark-maximized-toast.png`: bottom status stretches across the body; demo cards remain compact at left. | `light-maximized-toast.png`: same at wide size. |

## Findings and follow-up

### Findings from the final screenshot review

The empty-state icon/copy/actions remain centered, and the error fixture consistently shows zero games. The main shell stays within bounds at both sizes; the 1920×1010 demo fixture intentionally leaves most of the workspace unused because it contains only three cards.

**Corrected regression — import list layout.** An intermediate correction showed only one clipped row. The final implementation bounds the viewport, content dimensions and checkbox width. The parent opened the new 820×650 dark capture and confirmed both complete rows, names, paths, warning and executable action. Scoped light/dark review then confirmed all eight folder/Steam import frames. This supersedes the intermediate one-row images.

**Error banner action contrast.** The light error capture places white text on dark-red retry/open-data buttons, which appears legible. In dark theme the buttons are pale salmon with dark labels and appear legible, but contrast is visibly weaker than the main dark-theme primary button; source contrast tests, not this visual judgment, provide the formal threshold evidence. Error status copy and banner text remain visually readable in both themes. Button placement is aligned to the right edge of the banner at both sizes.

### Observation — Add/edit form content requires scrolling

In the initial capture, the add/edit view shows fields only through Arguments and the next “Carpeta de trabajo” label. The parent-provided `<AUDIT_TARGET>/visual-audit/runtime/add-scrolled-bottom.png` shows the lower working-directory, cover, and notes inputs reachable by scrolling, plus the validation message and footer actions. This is parent interaction evidence; this reviewer did not operate the scroll view.

The parent repeated scrolling on the final production binary at 820×650;
`runtime/scroll-final/bottom.png` shows complete working-directory, cover and
notes controls and the visible footer, followed by normal exit 0.

### Parent-provided runtime interaction evidence

The parent confirmed default System/dark startup, Ctrl+F typing/filtering, Ctrl+N name typing, and lower-form scrolling. Source assertions in `tests/theme_contrast.rs` are structural safeguards, not interaction proof. Actual theme light/dark/system, sort and list/grid selections were verified in isolated config after conditionally waiting up to eight seconds for asynchronous persistence. Fresh source changes retain the selection callback order; these are parent test results, not screenshot-reviewer actions.

Parent runtime screenshots reviewed: `system-demo-820.png` shows a dark system-themed three-game demo; `appearance-options.png`, `sort-options.png`, and `view-options.png` show the option labels for those selectors; `add-scrolled-bottom.png` shows the lower add-form controls. The `appearance-options.png` and earlier `runtime-theme-options.png` show the System/Claro/Oscuro choices, with System selected in the latter. Captures evidence visible state; persistence confirmation is attributed to the parent’s interactive test.

### Interaction note — Selector popup dismissal

The custom selector popup uses `close-policy: no-auto-close` and handles keyboard navigation/activation/cancel inside the popup. Its policy does not provide outside-click dismissal. The parent reports verified option selection and commit-before-close behavior; outside-click dismissal itself was not reported as tested.

### Fixture limitation — Error state uses a zero-game fixture

The four `error` fixtures show a load-failure banner and consistently report zero games in the count and empty state, as confirmed by the manifest and captures. The fixture remains static and is not evidence of the runtime application's load-error behavior; do not use it as a production-flow assertion.

### Interaction and accessibility boundaries

Contrast thresholds are measured by the theme-contrast tests, not by screenshot inspection alone. Static role/name metadata was not validated with a screen reader. TextInput has one native accessible node; the import checkbox exposes role, name, checked/enabled state and default action.

### Parent native keyboard and retry checks

The current fixture binary passed Tab traversal to all three cards, Shift+Tab back to the second card, and Enter/Space activation: six selection callbacks, four play callbacks and two stop callbacks were logged. Fixture callbacks do not execute the controller or games. Evidence: `runtime/keyboard-final/actions.log` and focus captures.

The actual application was separately started with disposable isolated config and library data. A multiline configuration parse failure remained inside its banner/Toast, with Retry available. After repairing that config and activating Retry by keyboard, the search field showed persisted `Bosque`, the list showed its matching game, and normal Alt+F4 shutdown returned 0. Evidence: `runtime/retry-final/before.png`, `retry-focused.png`, `after.png`. No game was launched. The adapter's retry publication synchronizes search without resizing the window.

The parent repeated actual preference persistence on the final binary: light,
dark and system themes, `last_played` sort, and list/grid views all matched the
isolated `config.toml` after conditional waits, followed by normal exit 0.
Evidence: `runtime/preferences-final/`. One automation attempt used obsolete
selector coordinates after layout corrections; the corrected-coordinate repeat
passed all six assertions. This was a probe error, not an application defect.

### Visual note — Sparse demo fixture at maximized size

The four `demo` captures contain only three cards. Their left alignment and large unused area at 1920×1010 are observations of this deliberately small fixture; they do not establish how a full library fills the grid.

## Validation

The four repository gates ran in the requested order with `CARGO_TARGET_DIR=<AUDIT_TARGET>` and `TMPDIR=<AUDIT_TARGET>/tmp`:

| Gate | Result |
|---|---|
| `cargo fmt --check` | Passed (exit 0). |
| `cargo build --locked` | Passed (exit 0). |
| `cargo test --locked` | Passed (exit 0): **93 tests passed** (31 library + 62 integration); platform-specific Windows execution was not tested. |
| `cargo clippy --locked --all-targets -- -D warnings` | Passed (exit 0). |

The theme suite passed 8/8 tests. Measured minimum text contrast is 5.00:1 (threshold 4.5), and non-text indicator contrast is 3.93:1 (threshold 3). Logs are under `<AUDIT_TARGET>/visual-audit/final-validation/`. All four gates used the absolute target/TMPDIR paths above and passed in order. Settings/About each have one Close action. No Windows, Steam-runtime or screen-reader validation is claimed.

## Final review verdict

Independent functional re-review: SPEC PASS / QUALITY PASS; import and all
previous blocking/worth-fixing findings addressed. Independent security delta
review: no confirmed or suspected new vulnerabilities. Additional locked
demo-feature check/tests also pass.

Minor deferred test coverage: the source-contract accessibility test does not
yet assert checkbox metadata or exactly one native text-input role. The reviewer
verified both implementations correct; this is a regression-coverage follow-up,
not a known functional defect.
