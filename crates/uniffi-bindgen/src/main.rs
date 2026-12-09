//! The `UniFFI` bindgen CLI, pinned to the same `uniffi` version as the bridge.
//!
//! `scripts/build-ffi.sh` runs it to generate the Swift bindings from
//! `libtally_ffi.a`.

fn main() {
    uniffi::uniffi_bindgen_main();
}
