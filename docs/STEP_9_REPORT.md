# Step 9 integration evidence

Updated: 2026-11-11.

## Files

- `.github/workflows/ci.yml`: Ubuntu/Windows format, strict all-target Clippy,
  locked tests/build; Windows x64 MSVC release executable artifact.
- `README.md`: project, build/run commands, layout, portable/demo data and limits.
- `docs/TESTING_WINDOWS.md`: unexecuted manual Windows validation checklist.
- `CERVUS_STATE.md`: replaces the stale U1/U2-only snapshot with actual state.

No CI run, push or commit was performed. The workflow's Linux package commands
are YAML instructions for the CI runner, not commands executed on this host.

## Target attempt (actual output)

```text
$ rustup target add x86_64-pc-windows-msvc
/bin/bash: rustup: command not found
exit 127

$ cargo check --locked --target x86_64-pc-windows-msvc
error[E0463]: can't find crate for `core`
the `x86_64-pc-windows-msvc` target may not be installed
exit 101
```

No package manager/toolchain installation was attempted. Windows build/runtime
remains unverified locally and is explicitly delegated to CI/manual testing.

## Linux gate evidence

With `CARGO_TARGET_DIR=<AUDIT_TARGET>` and
`TMPDIR=<AUDIT_TARGET>/tmp`:

- `cargo fmt --check`: exit 0, no output.
- `cargo build --locked`: exit 0, finished dev profile in 0.50 s.
- `cargo test --locked`: exit 0, 75 passed, 0 failed.
- `cargo clippy --locked --all-targets -- -D warnings`: exit 0,
  finished dev profile in 0.41 s.

The Windows-only test binary reports zero tests on Linux by `cfg(windows)`;
this is not a Windows process-tree runtime test.
