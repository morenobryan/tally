//! Pure domain logic for Tally: tasks, capture grammar, calendar math, the
//! in-memory index, and the command controller.
//!
//! This crate performs no IO. Time and persistence are injected through ports,
//! which keeps every rule testable without a clock, a database, or a display.
