# Step 7 UI copy inventory

Centralized remaining presentation copy in `src/ui/engine.rs`, `game_form.rs`, `app.rs`, `dialogs.rs`, and `runtime.rs` through generated `crate::ui::copy` constants defined in `ui/texts.slint`. The 19 previously supplied additions were already present and were not duplicated.

## Centralized

- `view.rs`: library/config load labels, missing-executable and ready statuses, empty last-played value, game source labels, playtime and relative-time labels.
- `workflows.rs`: Steam discovery result count.
- The old unregistered `workflow.rs` duplicate was removed; the active workflow state is in `workflows.rs`.
- `engine.rs`: user-visible workflow/operation messages, import count template, and platform folder messages. Steam discovery on Linux now reports the friendly unsupported-platform message without invoking infra; Windows with no installed Steam games reports the dedicated friendly message.
- `game_form.rs`: validation copy.
- `app.rs`: callback/runtime and preference-save errors.
- `dialogs.rs`: native file-filter labels.
- `runtime.rs`: app-directory load error template.

## Intentionally not centralized

- Domain/infra-originated error details and error propagation remain unchanged.
- Runtime thread names, platform registry keys, filesystem names, demo data, workflow/dialog identifiers, generated IDs, and path/command strings are internal identifiers or data.
- `bridge.rs` has no user-facing literals. Tests/helpers are not copy sources.

Templates use `.replace` substitutions. Parent integration subsequently passed formatting, locked build, 75 tests and strict all-target Clippy; see the gate records for later reruns.
