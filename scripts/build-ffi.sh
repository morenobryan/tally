#!/usr/bin/env bash
# Builds the Rust bridge (crates/tally-ffi) and its Swift bindings.
#
# Also builds the tally-mcp binary (target/<profile>/tally-mcp) for
# scripts/package.sh. Outputs, all in apps/macos/App/Generated/ (git-ignored):
#   lib/libtally_ffi.a              the static library to link
#   Sources/tally_ffi.swift         UniFFI's generated Swift bindings
#   include/tally_ffiFFI.h          the C header the bindings call into
#   include/module.modulemap        exposes the header as module `tally_ffiFFI`
#
# Safe to run repeatedly: an output is rewritten only when its content changed,
# so an unchanged bridge leaves SwiftPM nothing to recompile or relink.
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
out_dir="$repo_root/apps/macos/App/Generated"
target_dir="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
static_lib="$target_dir/$profile/lib$lib_name.a"

# 1. Build the static library, and the tally-mcp server that scripts/package.sh
#    ships beside the app, in one invocation: Cargo unifies features per
#    invocation, so two separate builds would compile tally-core, tally-store
#    and SQLCipher twice with different feature sets. `--locked` keeps
#    Cargo.lock authoritative, as in scripts/check.sh. The macOS deployment
#    target matches the Swift package (macOS 14) so the linker does not warn
#    about newer object files.
echo "==> building $crate and tally-mcp ($profile)"
MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}" \
    cargo build --locked -p "$crate" -p tally-mcp "${cargo_profile_flag[@]}"

# 2. Build the bindgen CLI (crates/uniffi-bindgen, pinned to the same `uniffi`
#    version as the bridge). It is its own crate, so this compiles only
#    UniFFI's bindgen stack, not the Tally crates again. A debug build is
#    fine: it only reads metadata.
echo "==> building uniffi-bindgen"
cargo build --locked -p uniffi-bindgen
bindgen="$target_dir/debug/uniffi-bindgen"

# 3. Generate Swift in library mode: UniFFI reads the interface metadata that
#    the proc macros embedded in the static archive, so no UDL is needed.
staging="$(mktemp -d)"
trap 'rm -rf "$staging"' EXIT
echo "==> generating Swift bindings"
"$bindgen" generate --library "$static_lib" --language swift --out-dir "$staging" --no-format

# 4. Lay the outputs out for SwiftPM: Swift sources, a C module (header plus
#    modulemap) and the library, each in its own folder. SwiftPM rebuilds on
#    modification times, so copy a file only when its bytes changed, and
#    delete anything left over from an older layout.
#    UniFFI names its modulemap `<lib>FFI.modulemap`; Clang and SwiftPM look
#    for `module.modulemap` in an include directory, so it is renamed.
wanted=()
place() {
    local src="$1" rel="$2"
    wanted+=("$rel")
    mkdir -p "$(dirname "$out_dir/$rel")"
    if ! cmp -s "$src" "$out_dir/$rel"; then
        cp "$src" "$out_dir/$rel"
        echo "    updated $rel"
    fi
}
place "$static_lib" "lib/lib$lib_name.a"
place "$staging/${lib_name}.swift" "Sources/${lib_name}.swift"
place "$staging/${lib_name}FFI.h" "include/${lib_name}FFI.h"
place "$staging/${lib_name}FFI.modulemap" "include/module.modulemap"
while IFS= read -r -d '' file; do
    rel="${file#"$out_dir"/}"
    stale=true
    for keep in "${wanted[@]}"; do
        [[ $rel == "$keep" ]] && stale=false
    done
    if $stale; then
        rm -f "$file"
        echo "    removed $rel"
    fi
done < <(find "$out_dir" -type f -print0)
find "$out_dir" -mindepth 1 -type d -empty -delete

echo "==> wrote $out_dir"
( cd "$out_dir" && find . -type f | sort | sed 's/^\.\//    /' )
