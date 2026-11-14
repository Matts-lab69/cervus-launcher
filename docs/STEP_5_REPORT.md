# Stage 5 report

## Delivered

- `application::AppController` owns library/config state, process sessions, guarded load/retry, CRUD/favorites/selection/filter, persistence, monotonic runtime accounting, snapshots, tick/checkpoint/shutdown.
- Reload/retry refuses while either store is dirty or any session is active; blocked attempts retain state/errors and surface save/stop guidance. Persistence boundaries independently guard library/config load-error state, including checkpoint paths.
- `GameLauncher` now returns an owned `RunningProcess`; native Windows launch uses `Command` with separate arguments, while `.bat`/`.cmd` and `.lnk` dispatch through absolute `SystemRoot/System32/cmd.exe` using `raw_arg` and conservative metacharacter rejection. Shortcut launch uses `start "" /WAIT`; early wrapper exit is surfaced as unreliable tracking and not counted as game time. Stop uses absolute `taskkill.exe /PID <pid> /T /F` with exit-status validation. Non-Windows launcher always reports unsupported operation.
- UI worker owns controller and processes commands off the UI thread. `main.rs` routes selection/play/stop and snapshots; Slint remains in the UI boundary. Release executable uses `windows_subsystem = "windows"`.
- Added Linux actual-child tests, injected storage failure/retry tests, short-interval checkpoint/shutdown tests, FIFO controller-worker coverage, and Windows-only timeout/stop tests.

## API and boundaries

- Application APIs: `AppController::{load,retry_load,snapshot,games,add,edit,remove,toggle_favorite,select,set_filter,update_config,launch,stop,tick,checkpoint,shutdown}`.
- Process APIs: `GameLauncher::launch` returns `Box<dyn RunningProcess>`; the process handle supports `try_wait` and `stop`.
- The UI worker publishes plain `ControllerSnapshot` values. It does not move Slint types across worker boundary.

## Verification

- `cargo fmt`: passed.
- `bash scripts/check-step.sh step-5`: passed (format, build, tests, Clippy).
- All 61 executed tests passed (23 library, 8 injected failure/lifecycle, 3 Linux actual-child, 5 domain, 5 scanner, 7 TOML, 10 prior UI/domain integration). Windows-only tests are cfg-gated and were not executed on this Linux host.
- Linux actual-child tests use system `sh`; Windows-specific tests are cfg-gated and were not executed on this Linux host.

## Limitations / follow-up

- `.lnk` dispatch waits for the shell's `/WAIT` lifetime. Windows shell activation may still detach or break away; if dispatcher exits in under two seconds, controller reports unsupported timing and omits elapsed time. Steam dispatch remains deferred to stage 6.
- Windows behavior remains unverified on this Linux host. Windows Job Objects are not used; tree termination uses `taskkill` against the retained child PID and returns failure if the command fails.
- Injected load/save failure tests cover mutation guards, config preservation, dirty retry, and non-duplicated accounting. The controller worker replaces the duplicate storage worker; its FIFO test moved to the controller-worker test module.
