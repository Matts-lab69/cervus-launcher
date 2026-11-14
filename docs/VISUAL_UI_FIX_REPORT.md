# Visual UI fix report

## Scope

The UI is now themed by the exported `Theme` global in `ui/theme.slint`. It reads Slint's standard `Palette.color-scheme` without writing to that property. Theme mode `0` follows the current system scheme, `1` forces light, and `2` forces dark. `MainWindow.dark-mode` is a read-only derived property for display and QA.

The custom controls replace standard buttons, line edits, combo boxes, and checkboxes in the application UI. Standard layout boxes and scroll views remain in use. The game tint remains available as model data, but thumbnail initials now use neutral themed thumbnail colors rather than text over arbitrary Rust-generated tints.

## Theme inspection contract

`Theme` is an exported Slint global and its color properties are public/readable. Every semantic color has literal `light-*` and `dark-*` definitions and an effective property selected by `Theme.dark`. QA can set `MainWindow.theme-mode` to `1` or `2`; system mode is `0`. `MainWindow.dark-mode` is read-only.

Requested contrast-test roles map to these exact properties:

| Role | Light literal | Dark literal | Surface/background partner |
| --- | --- | --- | --- |
| text | `light-text` | `dark-text` | `light-background` / `dark-background`, and `surface` |
| secondary | `light-secondary` | `dark-secondary` | background and surface |
| accent text | `light-accent-text` | `dark-accent-text` | `light-accent` / `dark-accent` |
| destructive text | `light-destructive-text` | `dark-destructive-text` | `light-red` / `dark-red` |
| disabled text | `light-disabled-text` | `dark-disabled-text` | `light-disabled` / `dark-disabled` |
| button text | `light-button-text` | `dark-button-text` | `light-button` / `dark-button` |
| input text | `light-input-text` | `dark-input-text` | `light-input` / `dark-input` |
| focus border | `light-border-focus` | `dark-border-focus` | surface |
| focus border on accent | `light-focus-on-accent` | `dark-focus-on-accent` | accent, accent-hover, accent-pressed |
| focus border on destructive | `light-focus-on-error` | `dark-focus-on-error` | error, error-hover, error-pressed |

Additional literal pairs are available for neutral/accent/destructive hover and pressed button states, disabled buttons, input placeholder and selection, success/error/warning foregrounds, error foreground-on-error, and thumbnail foreground/background. Effective focus role names are `focus-on-accent` and `focus-on-error`; both select the matching light/dark literal. Accent/error destructive button focus borders use these state-specific tokens, rather than the neutral focus color. Neutral focus is `light-focus` / `dark-focus`. Dark neutral border is `dark-border` (`#a3a3a3`), increased for contrast against both dark surfaces. Dark error pressed is `dark-error-pressed` (`#dc626a`), providing readable dark destructive text. Accent was darkened for the dark theme so white foreground remains readable.

## Public UI API

- `MainWindow.app-version: string` is an input property, set by the UI adapter from `env!("CARGO_PKG_VERSION")`.
- `MainWindow.dark-mode: bool` is an output derived from `Theme.dark`; no Rust setter remains.
- `MainWindow.theme-mode` retains its existing persisted `0/1/2` meanings and callbacks.
- Existing exported structures, callbacks, and workflow properties are retained.
- Custom controls: `StyledButton` (`text`, `accent`, `destructive`, `selected`, `on-error`, `clicked`); `TheTextInput` (`text`, `placeholder-text`, `accessible-name`, `edited`, `accepted`, with accessibility role/label on its native input); `StyledSelector` (`model`, `current-index`, `accessible-name`, `is-open`, `selected`); `StyledCheckBox` (`text`, `accessible-name`, `checked`, `enabled`, `toggled`, with checkbox role/state/default action).

## Known validation boundary

`TextInput`'s built-in Slint text primitive in 1.18.1 exposes explicit foreground and selection colors, but does not expose a `cursor-color` property. The requested caret color therefore cannot be set via the supported primitive API; it follows the renderer/theme. Input surface, border, text, placeholder and selection colors are explicit.

`TextInput` and `StyledSelector` expose accessible names and use Slint 1.18.1 `text-input` and `combobox` roles, paired to form/settings labels. Search and settings controls pass their visible labels as accessible names.

## First-pass layout follow-up

The parent-provided `first-pass` captures exposed a composition-scope size leak: modal children inherited the popup host size instead of the centered panel size. `ModalShell.content-width` and `content-height` now expose the internal panel dimensions, and the modal body binds to those dimensions so its 24px padding, 48px header, scroll body, and footer stay within the panel. Buttons, selectors, and text inputs have explicit 40px preferred/max heights and no implicit stretch; contexts that require full-width buttons opt into horizontal stretch. The header is 64px and the toolbar 44px to accommodate controls. Settings selectors fill their row without growing vertically.

The empty state includes a drawn folder mark and centered explanatory copy. About includes a short description. Import rows are fixed at 60px. Load-error banner buttons use the on-error semantic variant with tokenized hover/pressed backgrounds.

Add/edit fields are grouped into 64px-minimum label/control rows. Fields scroll when the form exceeds available body height. No known width limitation remains outstanding.

## Keyboard focus regression

`TheTextInput` now forwards focus to its inner native `TextInput`, exposes read-only `input-has-focus`, and disables wrapper click focus. The overlay `TouchArea` was removed so native pointer placement, selection, and drag behavior are not intercepted. `HeaderBar.search-has-focus` now reads the inner input focus state, which also feeds the existing Delete/Enter guards through the header API. The wrapper retains the placeholder visibility condition based on empty text and inner focus; the native input vertically centers its text.

`StyledSelector` exposes `is-open` from its popup state, focuses the wrapper on click, and forwards popup focus to a dedicated `FocusScope`. Up/Down update the highlighted index inside the popup, Enter/Space commits, and Escape closes the popup and restores selector focus. A production/pure-gallery interaction trace found that closing the popup before emitting `selected()` could destroy the popup callback context, dropping the preference event. Commit and Escape paths now emit/restore focus before closing the popup, with close last. Slint 1.18.1's `PopupWindow` has no readable visibility property or closed callback, so it uses `no-auto-close` and supported close paths explicitly synchronize open state; outside-click auto-close is disabled to prevent stale state. The parent confirmed actual asynchronous theme/sort/view persistence after this correction.

## Final native correction evidence

- Import uses a bounded 260px viewport, explicit content dimensions, fixed 60px
  rows, and a 28px checkbox column. Both fixture rows, names, paths, warning and
  executable action are visible in the corrected 820x650 capture.
- Configuration errors use the existing retry banner. Long/multiline diagnostic
  presentation is normalized to one line and elided inside bounded banner/Toast
  surfaces; original diagnostic logging is unchanged.
- Native retry recovered the persisted `Bosque` query and the matching row.
  Native fixture Tab/Shift+Tab and Enter/Space checks emitted the expected
  selection/play/stop callbacks without running any game.
