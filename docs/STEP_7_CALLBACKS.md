# Step 7 Rust callback and command inventory

Source reviewed: `ui/main.slint`, `src/ui/app.rs`, `src/ui/controller_worker.rs`, `src/ui/engine.rs`, `src/ui/runtime.rs`, and `src/ui/view.rs`.

## MainWindow callback bindings

| Slint callback / source | Rust destination | Effect |
|---|---|---|
| `action` from HeaderBar, Sidebar, GameCard, GameDetail, dialog controls and keyboard | `app.rs` action dispatcher -> `ControllerCommand` | Routes select/play/stop/favorite/remove, retry load/save, workflow start/cancel, pickers/import, folder opening and dialogs. GameDetail `change-executable` dispatches `BeginEdit` followed by the executable picker with an empty target, preserving the selected game's identity and stats for explicit Save. Import-row `pick-executable` retains its opaque row target. `search` and `focus-search` are UI-local/no-op in Rust. Unknown action strings are ignored. |
| `preferences-changed` | `UpdatePreferences` | Persists section, sort, view and theme through the controller. |
| `form-changed` | `FormChanged(GameForm)` | Updates draft; engine retains existing ID/favorite from draft and validates against library. |
| `submit-form` | `SubmitForm` | Validates and adds/edits; changed covers are imported before persistence. |
| `candidate-selected` | `CandidateSelected` | Chooses scanner candidate and revalidates. |
| `import-toggled` | `ImportToggled` | Updates selected import row when enabled. |
| `confirm-import` | `ConfirmImport` | Adds selected viable rows and reports added/duplicate/no-executable totals. |
| Window close request | `PrepareClose` | Checkpoints and only closes when safe; geometry and search are sent first. |
| 100 ms UI timer | `Geometry`, debounced `Filter`, one-second `Tick` | Persists geometry, debounces search, ticks runtime. |

## Worker command routing

| `action` value | Engine/controller destination |
| --- | --- |
| `select` | `Select` -> `AppController::select` |
| `play`, `stop` | `Launch`, `Stop` -> controller launch/stop; errors retained per game |
| `favorite` | `ToggleFavorite` -> controller toggle_favorite |
| `add`, `edit` | `BeginAdd`, `BeginEdit` -> workflow draft/validation |
| `change-executable` | `BeginEdit`, then executable `RequestDialog` with empty import target; Save edits the same ID |
| `remove` | `ShowDialog("remove")`; no filesystem deletion |
| `confirm-remove` | `Remove` -> controller remove entry only |
| `settings`, `about` | `ShowDialog`; preferences have their own callback |
| `cancel` | `CancelWorkflow` -> generation invalidation |
| `pick-game-folder` | GameFolder picker -> scanner -> draft/candidate validation |
| `pick-executable` | Executable picker -> draft, or opaque import row target |
| `pick-working-dir`, `pick-cover` | Corresponding picker -> draft validation |
| `import-folder` | LibraryFolder picker -> scan -> selected import rows |
| `import-steam` | DiscoverSteam -> Windows task; friendly unavailable state on Linux |
| `open-game-folder`, `open-data-folder` | OpenFolder -> validated Windows Explorer dispatch |
| `retry-load`, `retry-save` | controller retry_load / checkpoint |
| `search` | UI-local edit plus debounced Filter command from timer |
| `focus-search` | UI-local focus-search-request; no controller mutation |

`UiRuntime::run_worker` owns `UiEngine` and serially dispatches every `ControllerCommand`: `RetryLoad`, `RetrySave`, `Select`, `Filter`, `Add`, `Edit`, `Remove`, `ToggleFavorite`, `UpdateConfig`, `UpdatePreferences`, `BeginAdd`, `BeginEdit`, `FormChanged`, `SubmitForm`, `CandidateSelected`, `RequestDialog`, `TaskCompleted`, `ImportToggled`, `ConfirmImport`, `DiscoverSteam`, `CancelWorkflow`, `ShowDialog`, `Launch`, `Stop`, `OpenFolder`, `Geometry`, `PrepareClose`, `Tick`, `Shutdown`.

Picker and scanner calls are run on named task threads; results return as `TaskCompleted(generation, result)`. The worker publishes snapshots and workflow state through `Weak<MainWindow>::upgrade_in_event_loop`, so Slint updates are scheduled onto its event loop. Results with stale workflow generations are discarded.

## Integrated presentation

- The Slint status area now exposes RetrySave, independently of the load-error retry banner.
- `ui/texts.slint` supplies static presentation copy to both Slint and generated worker-safe Rust constants.
- Per-game errors include launch and stop failures; row-model publication is skipped when row values compare equal.
- `main.rs` already has the requested release-Windows subsystem attribute.
