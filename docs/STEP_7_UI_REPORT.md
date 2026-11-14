# Step 7B presentation integration

Updated: 2026-11-11. The former partial report is superseded.

## Implemented

- Shared `models.slint` retains the Rust-facing `GameRow` contract.
- `GameGrid` computes columns from available width; list mode uses one column.
- `Spinner` presents the loading skeleton; `Toast` expires after six seconds
  without erasing controller errors. A separate retry-save action remains.
- `ModalShell` is hosted inside a `PopupWindow` with `no-auto-close` policy.
  Slint's active popup confines Tab/Backtab to its item tree. Popup creation
  focuses the form name or dismiss control; closing focuses the search field.
- A containing `FocusScope`, not an overlapping sibling, captures global
  shortcuts. `Key.Escape`, `Key.Delete` and Return's control character compile
  with Slint 1.18.1. The earlier claim that Key constants were unsupported was
  incorrect; `event.text`, not `event.key`, is compared to these constants.
- Native widget buttons/inputs provide keyboard focus and interaction states;
  cards retain a visible focus border and hover/pressed feedback. Candidates
  are keyboard-accessible buttons with selection state.
- Card/detail distinguish a missing file from a launch/Stop error. Detail has
  running state and edit-first executable replacement; its area scrolls.
- Form errors and busy/disabled reasons are visible. Import rows retain
  checkbox selection and manual executable resolution.
- Spanish presentation copy is centralized in `texts.slint`; Rust receives
  static generated constants without accessing Slint globals from workers.

## Verification

Parent integration: `cargo fmt --check`, `cargo build --locked`,
`cargo test --locked` (82 passed in the final tree), and
`cargo clippy --locked --all-targets -- -D warnings` all passed.
No GUI was launched. Popup geometry, focus behavior, screen-reader usability,
native pickers, colors and all Windows-only behavior require manual testing.
