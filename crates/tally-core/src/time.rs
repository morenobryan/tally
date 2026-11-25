//! Shared instants and calendar dates.

/// An instant in UTC with nanosecond precision.
pub type Timestamp = jiff::Timestamp;

/// A local calendar date with no timezone attached.
pub type LocalDate = jiff::civil::Date;
