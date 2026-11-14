# Step 6 report

## Implemented

- Added `infra::steam` fixture-testable Steam library discovery, bounded VDF parser (4 MiB / 64 nesting levels), old and new library folder formats, manifest filtering, executable candidate scan (depth 3), and `SteamGame::into_game` for selected frontend rows.
- Windows registry lookup composes `HKCU\Software\Valve\Steam` with individual `open_subkey` calls. Discovery reads Steam metadata only.
- Steam games bypass executable-presence validation in the controller; no-candidate imports receive a per-AppID sentinel path that intentionally requires later manual executable selection.
- Added `infra::steam_process` for Steam sessions. It snapshots pre-dispatch PIDs, dispatches only `steam://rungameid/<numeric AppID>`, and tracks only new processes whose image paths are inside the canonical install directory and are not `Steam.exe`.
- Lifecycle uses `CreateToolhelp32Snapshot`, `Process32FirstW`/`Process32NextW`, `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)`, `QueryFullProcessImageNameW`, `WaitForSingleObject`, and retained `OwnedHandle`s. The command wrapper is never treated as game completion. Stop invokes absolute `%SystemRoot%\System32\taskkill.exe` only for tracked game PIDs/trees and checks status; no tracked game means an error.
- Manifest `installdir` accepts only normal relative components; absolute, drive/ADS, dot and parent traversal components are rejected. Install roots are checked with `symlink_metadata`, reparse checks, and canonical containment inside that library's canonical `steamapps/common`. Executable scanning reuses `application::scanner::detect_executables`.
- Process elapsed freezes at the last observed live poll when debounce completes; the debounce interval is excluded. Stop refreshes the process list before choosing tracked PIDs to terminate.
- Controller starts elapsed accounting only when the lifecycle detects a game process. Timeout returns a tracking-lost status and contributes no playtime. A missing Steam registry key/value resolves to an empty discovery result; other registry errors remain errors.

## Validation

- `cargo fmt` completed.
- `bash scripts/check-step.sh step-6`: fmt, build, all 68 tests, and Clippy passed. Lifecycle tests cover pending/start/run/debounce/timeout, frozen elapsed, and preexisting PID exclusion. Steam fixture tests cover traversal, absolute path, and linked install-root rejection.
- Lockfile uses authorized `windows-sys 0.61.2`. Linux build does not compile the Windows-only path; attempted Windows cross-check could not run because `x86_64-pc-windows-gnu` target is not installed (`can't find crate for core`).

## Limitations

Windows generated API imports were checked against cached `windows-sys 0.61.2` sources. Windows target compilation and actual Steam/client process behavior remain unverified because the `x86_64-pc-windows-gnu` target is unavailable; run Windows CI/manual validation before release. No known lifecycle implementation gap remains from the assigned scope.
