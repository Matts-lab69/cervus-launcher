#!/usr/bin/env bash
set -euo pipefail

root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
step=${1:?A step label is required}
if [[ ! "$step" =~ ^[a-zA-Z0-9_-]+$ ]]; then
    printf 'Invalid step label\n' >&2
    exit 2
fi
export CARGO_TARGET_DIR="$root/target"
export TMPDIR="$root/target/tmp"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}
mkdir -p "$TMPDIR" "$root/target/validation"
for check in fmt build test clippy; do
    printf '\n=== %s: %s ===\n' "$step" "$check"
    case "$check" in
        fmt) cargo fmt --check 2>&1 | tee "target/validation/$step-fmt.log" ;;
        build) cargo build --locked 2>&1 | tee "target/validation/$step-build.log" ;;
        test) cargo test --locked 2>&1 | tee "target/validation/$step-test.log" ;;
        clippy) cargo clippy --locked --all-targets -- -D warnings 2>&1 | tee "target/validation/$step-clippy.log" ;;
    esac
    printf '%s_%s_EXIT=0\n' "$step" "$check"
done
