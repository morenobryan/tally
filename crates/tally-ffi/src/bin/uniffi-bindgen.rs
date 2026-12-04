//! The `UniFFI` bindgen CLI, pinned to the same `uniffi` version as the bridge.
//!
//! Run through `scripts/build-ffi.sh`, which passes `--features bindgen-cli`.

fn main() {
    uniffi::uniffi_bindgen_main();
}
