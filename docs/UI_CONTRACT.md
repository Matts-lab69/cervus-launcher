# Slint / Rust UI contract

This documents the current Slint/Rust UI interface. Slint owns markup and presentation; the Rust adapter owns background tasks and applies snapshots on the event loop. Preserve exported fields and callbacks unless explicitly extended.

## Exported models from main.slint

```slint
export struct GameRow {
    id: string, name: string, initial: string, tint: color, cover: image,
    playtime: string, last-played: string, favorite: bool, running: bool,
    missing: bool, error: string, source: string,
}
export struct CandidateRow { path: string, label: string, score: string, selected: bool }
export struct ImportRow { id: string, name: string, detail: string, selected: bool, enabled: bool, warning: string }
export struct FormData {
    name: string, install-dir: string, executable: string, arguments: string,
    working-dir: string, cover: string, notes: string,
}
```

## MainWindow properties

- `in property <[GameRow]> games;`
- `in property <[CandidateRow]> candidates;`
- `in property <[ImportRow]> imports;`
- `in property <GameRow> detail;`
- `in property <int> total-games;`
- `in property <bool> loading;`
- `in property <bool> busy;`
- `out property <bool> dark-mode;` (read-only derived from `Theme.dark`)
- `in property <string> load-error;`
- `in property <string> status;`
- `in property <string> form-error;`
- `in property <bool> form-valid;`
- `in property <string> import-summary;`
- `in property <string> data-path;`
- `in-out property <string> selected-id;`
- `in-out property <FormData> form-data;`
- `in-out property <string> dialog;` (`""`, `add`, `edit`, `folder-import`, `steam-import`, `remove`, `settings`, `about`)
- `in-out property <string> search;`
- `in-out property <int> section;` (0 all, 1 favorites, 2 recent, 3 most played)
- `in-out property <int> sort-index;` (0 name, 1 last played, 2 playtime, 3 added)
- `in-out property <bool> list-view;`
- `in-out property <int> theme-mode;` (0 system, 1 light, 2 dark)

## MainWindow callbacks

```slint
callback action(string, string);
callback form-changed(FormData);
callback submit-form();
callback candidate-selected(string);
callback import-toggled(string, bool);
callback confirm-import();
callback preferences-changed(int, int, bool, int);
```

`action` names: `select`, `play`, `stop`, `favorite`, `add`, `edit`, `remove`, `confirm-remove`, `cancel`, `pick-game-folder`, `pick-executable`, `pick-working-dir`, `pick-cover`, `import-folder`, `import-steam`, `open-game-folder`, `open-data-folder`, `retry-load`, `retry-save`, `settings`, `about`, `search`, `focus-search`. The second argument is the selected UUID or search text when applicable; otherwise empty.

Form changes emit the entire form record. Candidate selection emits its path. Import rows use opaque string IDs (Rust-owned indices/UUIDs), never file operations in Slint. Preferences callback arguments are section, sort-index, list-view, theme-mode. These are UI input, not validated business state.

## Presentation constraints

Window initial 1000x650, minimum800x500. Spanish static UI copy is centralized in `ui/texts.slint`, exporting `Texts` through main.slint for Rust access as well. Include picker title properties `pick-game-folder`, `pick-executable`, `pick-working-dir`, `pick-cover`, `pick-library-folder`; the Rust adapter passes these strings to native picker requests and retires duplicate Rust title constants. `Theme` in `ui/theme.slint` is the source of truth for light/dark colors and semantic states (accent/error hover/pressed, on-accent/on-error, borders and text). System mode reads `SystemPalette.color-scheme` without writing the OS preference. Geometry uses 12px/6px radii and 4/8/12/18/24 spacing. No external/copied assets.

Keep layout geometry, hover/focus states, dialog visibility and keyboard focus in Slint; filtering, ordering, validation, scanning, persistence and launching stay in Rust. No modal should allow library shortcuts to act behind it. Deletion requires explicit confirmation and explains that game files remain untouched.

The Rust adapter owns background tasks and is the only layer that invokes Slint's event loop to apply results. Startup load, filesystem checks, dialogs, scans and writes run off the UI thread. Model snapshots are plain Rust until applied at that boundary. Native dialog requests are serialized.
