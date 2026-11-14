# Steam security fix report

## Persisted changes

- `src/infra/steam.rs`: both `libraryfolders.vdf` and app manifests are read through `File::take(4 MiB + 1).read_to_end`. Oversized input is rejected before UTF-8 conversion or VDF parsing. Missing-library fallback still distinguishes `NotFound` from other I/O failures.
- `tests/steam.rs`: an oversized invalid-UTF-8 fixture checks both discovery input paths and confirms the size error precedes UTF-8 parsing.
- `src/infra/steam_process.rs`: tracking requires an existing, canonical exact executable. A read-only, individually opened HKCU / Software / Valve / Steam / Apps / AppID branch must report DWORD `Running == 1` before ownership discovery and stopping. Missing/unreadable registry evidence produces a descriptive unsupported-tracking result rather than assumed ownership.
- Only a new exact executable root and its Toolhelp parent-PID descendants can be claimed. Folder membership is no longer evidence. Prelaunch PIDs and `steam.exe` are excluded. Descendant discovery requires a live owned parent and non-earlier creation time. Owned process handles remain held through tracking and stopping.
- `taskkill` targets only individually held, live owned PIDs, without `/T`, preventing implicit termination of unverified descendants. Stop requires renewed AppID corroboration. Tracking errors end the session with `tracking_lost`, disable stopping and `is_started`, and expose no elapsed time. A root that cannot be corroborated times out without playtime.
- `src/infra/process_launcher.rs`: one argument passes the existing game executable, if present, to the Steam launcher. No other caller behavior changed.
- Linux-testable ownership predicate tests cover unrelated same-folder candidates, missing AppID corroboration, preexisting roots/children, Steam client exclusion, and eligible exact root/owned child.

## Actual validation

- `rustfmt --edition 2021` and subsequent `--check` succeeded for the three assigned Rust implementation/test files; the one-line caller adaptation was not reformatted.
- Scoped `git diff --check` completed successfully.
- `cargo test --test steam` was attempted twice; `cargo test --lib infra::steam_process::tests` was attempted once. Both targets were blocked before test execution by the existing concurrent UI build errors: `ui/components/HeaderBar.slint:21` (`changed root.focus-search-request`) and `ui/main.slint:70,230` (`header-bar` identifier). No test pass is claimed.
- Cached `windows-sys 0.61.2` ToolHelp definitions were inspected: `PROCESSENTRY32W.th32ParentProcessID` exists. The configured Windows features already include Foundation, Threading and ToolHelp; dependencies were not changed.
- Windows compilation/runtime validation was not performed. `rustup target list --installed` could not run because `rustup` is not available. Full project gates remain for the parent session after UI fixes.

## Remaining limitations

- AppID registry state plus exact executable identity is corroboration, not cryptographic provenance; local Steam metadata is still untrusted and directory membership alone never authorizes termination.
- Descendants whose parent exits before ownership can be observed are deliberately not claimed. This favors refusing incomplete tracking over expanding termination authority.
- If no exact executable exists, launch returns unsupported tracking before dispatch; users must select an executable in the existing UI workflow. Missing registry evidence after dispatch ends tracking without an authorized stop.
- No UI, controller, Cargo, documentation contracts, dependencies or commits were changed; this report is the explicitly requested documentation exception.
