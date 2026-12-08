#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
#![allow(
    clippy::must_use_candidate,
    reason = "extracted from the binary, where these were `pub(crate)` and the lint did not apply; callers drive state changes and read results selectively"
)]

//! Tally's view-model layer: everything the desktop shell decides without a
//! window. Filtering, selection and commands for the task list, the details
//! draft, drag-and-drop targets, inline markdown and the interface language.
//!
//! No UI toolkit is linked here, so every shell (such as the `SwiftUI` app
//! through the FFI bridge) shares the same behaviour.

pub mod block_plan;
pub mod day_events;
pub mod details;
pub mod drag;
pub mod explain;
pub mod i18n;
pub mod markdown;
pub mod now_strip;
pub mod view_model;
