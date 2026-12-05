#!/usr/bin/env bash
# Everything CI runs: the Rust workspace, the Rust bridge, and the Swift
# packages. Stops at the first failure.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> rust: fmt, clippy, tests, deny"
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo nextest run --locked --workspace --no-tests=fail
cargo deny --locked check

echo "==> bridge: libtally_ffi.a and its Swift bindings"
scripts/build-ffi.sh

echo "==> swift: TallyUI build and tests"
swift build --package-path apps/macos/TallyUI
swift test --package-path apps/macos/TallyUI

echo "==> swift: the app"
swift build --package-path apps/macos/App

echo "==> check passed"
