#!/usr/bin/env bash
# Builds the SwiftUI spike's Rust bridge and its Swift bindings.
#
# Outputs, all in apps/macos-spike/Generated/ (git-ignored):
#   lib/libtally_ffi.a              the static library to link
#   Sources/tally_ffi.swift         UniFFI's generated Swift bindings
#   include/tally_ffiFFI.h          the C header the bindings call into
#   include/module.modulemap        exposes the header as module `tally_ffiFFI`
#
# Safe to run repeatedly: every output is regenerated from scratch.
#
# Usage: scripts/build-ffi.sh [--debug]
#   --debug  build the Rust library without optimisations (faster to compile,
#            not representative for timing).
set -euo pipefail

cd "$(dirname "$0")/.."
repo_root="$(pwd)"

profile="release"
cargo_profile_flag=(--release)
if [[ "${1:-}" == "--debug" ]]; then
    profile="debug"
    cargo_profile_flag=()
fi

crate="tally-ffi"
lib_name="tally_ffi"
out_dir="$repo_root/apps/macos-spike/Generated"
target_dir="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
static_lib="$target_dir/$profile/lib$lib_name.a"

# 1. Build the static library. `--locked` keeps Cargo.lock authoritative, as in
#    scripts/check.sh. The macOS deployment target matches the Swift package
#    (macOS 14) so the linker does not warn about newer object files.
echo "==> building $crate ($profile)"
MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}" \
    cargo build --locked -p "$crate" --lib "${cargo_profile_flag[@]}"

# 2. Build the bindgen CLI from the same crate, so its UniFFI version always
#    matches the scaffolding compiled into the library. A debug build is fine:
#    it only reads metadata.
echo "==> building uniffi-bindgen"
cargo build --locked -p "$crate" --bin uniffi-bindgen --features bindgen-cli
bindgen="$target_dir/debug/uniffi-bindgen"

# 3. Generate Swift in library mode: UniFFI reads the interface metadata that
#    the proc macros embedded in the static archive, so no UDL is needed.
staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT
echo "==> generating Swift bindings"
"$bindgen" generate --library "$static_lib" --language swift --out-dir "$staging" --no-format

# 4. Lay the outputs out for SwiftPM: Swift sources, a C module (header plus
#    modulemap) and the library, each in its own folder. Start clean so a
#    renamed or removed output never lingers.
rm -rf "$out_dir"
mkdir -p "$out_dir/lib" "$out_dir/include" "$out_dir/Sources"
cp "$static_lib" "$out_dir/lib/"
cp "$staging/${lib_name}.swift" "$out_dir/Sources/"
cp "$staging/${lib_name}FFI.h" "$out_dir/include/"
# UniFFI names its modulemap `<lib>FFI.modulemap`; Clang and SwiftPM look for
# `module.modulemap` in an include directory, so rename it.
cp "$staging/${lib_name}FFI.modulemap" "$out_dir/include/module.modulemap"

echo "==> wrote $out_dir"
( cd "$out_dir" && find . -type f | sort | sed 's/^\.\//    /' )
