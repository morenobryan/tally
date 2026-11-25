#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Pure domain logic for Tally: tasks, capture grammar, calendar math, the
//! in-memory index, and the command controller.
//!
//! This crate performs no IO. Time and persistence are injected through ports,
//! which keeps every rule testable without a clock, a database, or a display.

pub mod error;
pub mod ids;
pub mod task;
pub mod time;

pub use error::DomainError;
pub use ids::TaskId;
pub use task::{Kind, MAX_TITLE_GRAPHEMES, Priority, State, Task};
pub use time::{LocalDate, Timestamp};
