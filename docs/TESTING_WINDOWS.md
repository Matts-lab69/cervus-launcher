# Windows manual testing checklist

Run this checklist on Windows 10 version 1809 or later, or Windows 11, x64. CI compilation is not a substitute for this runtime validation. Record the OS build and result for each item; do not mark an item passed without performing it.

- [ ] First launch creates and opens a usable library and configuration.
- [ ] Add a game by selecting its folder and executable; launch a native executable.
- [ ] For a native `.exe`, change per-game process priority among Normal, Low
  (below-normal) and High; confirm autosave acknowledgement and persistence after
  restart. Verify legacy entries without the field use Normal. Confirm Steam,
  `.bat`, `.cmd` and `.lnk` launches do not receive a per-game priority setting.
  Confirm this changes only the Windows process scheduling class; it does not
  raise privileges, guarantee performance, or change CPU affinity/boost policy.
- [ ] Import a folder/library and confirm duplicate handling and metadata.
- [ ] Import installed Steam games when Steam is installed; verify graceful empty/error behavior when it is absent or unavailable.
- [ ] Launch a long-running game, verify elapsed time advances, then Stop and confirm the owned process tree is stopped.
- [ ] Reset one stopped game's statistics, cancel once and confirm once; restart
  and verify persistence. Verify reset is blocked while the game runs or its
  Steam launch is pending, and a selection change clears confirmation.
- [ ] Close Cervus while a game is open; confirm the game remains open and persisted state is usable on next launch. Only time measured before launcher exit is checkpointed; no later session reattachment is currently promised.
- [ ] Corrupt `library.toml`; confirm Cervus reports the load problem, preserves the original, and creates a backup rather than overwriting it.
- [ ] Place an empty `portable.txt` next to the executable; verify app data is stored in the adjacent `data` folder. Remove the marker and confirm normal per-user data location is used.
- [ ] Change theme among System, Light, and Dark and restart to check persistence.
- [ ] Use paths and game names containing `Ñ`, other Unicode characters, and spaces.
- [ ] Remove or rename a previously registered executable; confirm launch reports the missing file without damaging the library.
- [ ] Test `.lnk` and `.bat` entries, including tracking behavior and rejected unsafe arguments; do not assume wrapper exit means the game exited.
- [ ] Verify keyboard focus, navigation, and activation without a mouse, including dialogs.
- [ ] Change configuration preferences, restart, and confirm they persist in `config.toml`.
- [ ] Open per-game settings in wide and narrow windows; navigate each section
  with keyboard, close with Escape and verify that all controls remain reachable.
  Scroll through the manual optimizer guidance and change sections after scrolling; verify
  the navigation stays accessible and the new section starts at the top.
- [ ] Edit notes and working directory, save, restart and verify persistence;
  test invalid paths, malformed arguments and Cancel without losing prior data.
- [ ] Verify Optimization is manual guidance only for every selected game.
  No OptiBep install, uninstall, journal recovery, or Unreal INI apply/restore
  control should be available. Verify using synthetic entries; do not modify
  real game installations or old backups.

## Aurora/glass redesign acceptance

These checks are pending native Windows execution. A Linux screenshot or a
successful Windows compilation must not be recorded as a pass here.

- [ ] Confirm Segoe UI Variable is used when installed, with Segoe UI fallback
  on Windows 10 systems without that variable family; record the actual family.
- [ ] Verify the native system title bar remains present and there are no
  custom window buttons or left-hand close/minimize controls.
- [ ] Repeat at display scaling 100%, 125%, 150% and 200%. Record resolution,
  scale and window logical size; inspect titles, inputs, candidate rows, dialog
  validation strips, footers, tooltips and focus outlines for clipping.
- [ ] Enable the system accent option and compare Cervus with the current
  Windows accent. The requested registry value is
  `HKCU\Software\Microsoft\Windows\DWM\AccentColor`; verify ABGR component
  interpretation rather than assuming the ARGB format of the separate DWM API.
- [ ] Test missing/unreadable system accent data: keep the saved custom color,
  present a recoverable status, and do not modify the registry.
- [ ] Select every preset and a custom color; restart and verify preservation
  of color, system-accent choice, reduced effects and card size, without losing
  unrelated library/configuration data.
- [ ] Check Todos is the initial navigation section even when the previous
  session selected another section; favorite/recent/most-played filters still
  retain their established meanings after manual selection.
- [ ] Check Ctrl+B collapses/expands the sidebar and icon controls retain names
  and tooltips. Verify Ctrl+N, Ctrl+F, Enter, Delete, Escape and Tab/Shift+Tab.
- [ ] At 820x650, 1280x800 and maximized, inspect cover aspect ratio 2:3,
  selected-game detail/back navigation, empty state, plus menu and all dialogs.
- [ ] With white, dark, missing and corrupt covers, check banner/card overlay
  readability and asynchronous fallback; moving selection rapidly must not
  display an older game's prepared banner.
- [ ] Verify reduced effects uses a flat background and disables decorative
  movement without removing statuses, data or actions.
- [ ] Check 0/50/500-game library first-render and visible-frame observations
  on the actual Windows renderer; record cold/warm cache state and distinguish
  render completion from presentation to the display.

Steam tracking requires an exact selected executable and corroboration that the AppID is running. Steam startup may time out; helper processes outside the game installation tree may not be tracked. `.lnk` launch tracking can be lost when the dispatch wrapper exits early. Stop targets only processes Cervus can safely identify; these limitations should be recorded rather than treated as a successful game-lifecycle test.

No Windows runtime result is claimed by this checklist or by CI build success.
# Runtime checklist: per-game launch environment

- Add/edit a native Windows executable with `NAME=value` entries and launch it; verify the child sees the configured variables.
- Verify an empty value is accepted, malformed names and case-insensitive duplicates are rejected, and editing/restarting retains values.
- Verify variables are not applied to Steam launches or `.bat`, `.cmd`, and `.lnk` shell-dispatched launches.
- Inspect logs during successful and failed launches; environment names and values must not be logged.
