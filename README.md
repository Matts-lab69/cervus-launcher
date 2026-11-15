# Cervus

Cervus is a desktop game-library launcher built with Rust and Slint 1.18.1. Its intended runtime target is Windows 10 version 1809 or later and Windows 11, x64; Windows runtime validation is still pending. The Windows adapter implements native executable and supported `.lnk`, `.bat`, and `.cmd` launching; Linux is a development/build target, and the production process launcher is unsupported there.

## Build and run

Install a Rust stable toolchain and the platform prerequisites for Slint. Linux builds require the Wayland, XKB, EGL/Mesa, fontconfig, and freetype development libraries used by Slint; package names vary by distribution. On Windows, install Visual Studio Build Tools with the C++ build tools and Windows SDK, and use Rust's x64 MSVC toolchain.

From the repository root on Windows (PowerShell or a developer terminal):

```sh
cargo build --release --locked
cargo run --release --locked
```

For the opt-in demo mode:

```sh
cargo run --release --locked --features demo
```

On Linux, build and test the native development version:

```sh
cargo build --locked
cargo test --locked
```

Native Windows output is `target/release/cervus-launcher.exe`; native Linux
development output is `target/debug/cervus-launcher`. `CARGO_TARGET_DIR`
overrides the target directory (this checkout's audit uses an external one).
Cross-compiling MSVC from Linux additionally needs the target standard library,
a compatible linker and Windows SDK; installing a Rust target alone is not
enough to link a release. No such setup was installed in this checkout.
Linux compilation does not provide Windows runtime validation.

To distribute a standalone Windows build, copy `assets/optibep` to
`assets/optibep` beside `cervus-launcher.exe`, preserving the four variant
directories. CI includes these files in the Windows artifact. No payload is
downloaded by the launcher. OptiBep installation changes files in the game's
directory; backups and a recovery journal support reversal. Antivirus or
anti-cheat software may prevent loading or prohibit modifications. Windows
installation and recovery are not yet runtime-tested.

Demo data is seeded only when no library file exists. Its three entries use
demonstration executable paths; they are not bundled playable games. Use a
separate portable data directory to avoid mixing demos with your real library.

## Data and portability

Normally, application data is stored in `%APPDATA%\Cervus`. Session diagnostics use `%LOCALAPPDATA%\Cervus\logs`, including in portable mode. Log segments rotate at 5 MiB, with best-effort retention of 14 days and 20 MiB. Settings provide a viewer, level selection, report copying and deletion; `CERVUS_LOG` overrides the configured level. The logger redacts known secrets and profile paths, but arbitrary unknown secrets cannot be guaranteed to be detected.

For portable storage, place an empty file named `portable.txt` beside `cervus-launcher.exe`. Cervus uses the adjacent `data/` directory for its library, configuration and cache; diagnostics remain in the local application data directory. Ensure the portable directory is writable and suitable for your backup policy.

## Runtime memory

The in-memory cover cache is bounded to 48 images and the prepared-image result
queue to 8. At maximum thumbnail dimensions these buffers account for roughly
56 MiB of RGBA pixels, excluding decoding, renderer, models and other allocations.
These are estimates, not measurements of the running process. Large libraries
also retain game models and UI items. Measure resident and peak memory on the
actual target before comparing renderer choices or claiming a memory reduction.

## Project structure

- `src/domain/`: game and library model.
- `src/application/`: library operations, configuration, scanning, and process-facing contracts.
- `src/infra/`: persistent storage, application paths, Windows process launch and Steam integration.
- `src/ui/` and `ui/`: Slint user interface and its Rust adapters.
- `tests/`: domain, storage, scanner, controller, Steam, and UI workflow tests.
- `.github/workflows/ci.yml`: Linux/Windows checks and Windows release artifact build.
- `docs/TESTING_WINDOWS.md`: manual Windows runtime checklist.

## Current limitations

Windows runtime behavior must be validated on Windows; CI build success alone does not establish it. Steam lifecycle tracking requires an exact game executable and AppID confirmation, and may not include unobserved or breakaway helper processes. Shortcut dispatch can lose tracking when its wrapper exits early. Closing Cervus checkpoints measured time without stopping the game; time after the launcher exits is not measured or recovered by a later launch. Linux is not a supported game-launch runtime. See [the Windows testing checklist](docs/TESTING_WINDOWS.md).
