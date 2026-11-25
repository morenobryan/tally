//! Query filters for the in-memory task index.

use crate::task::State;
use crate::time::Timestamp;

/// A filter over [`TaskIndex`](crate::TaskIndex).
///
/// An empty [`Query::states`] list means every state, not no states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// States to include; an empty list includes all of them.
    pub states: Vec<State>,
    /// Case-insensitive substring matched against the title and notes.
    pub text: Option<String>,
    /// Whether tasks snoozed into the future remain visible.
    pub include_snoozed: bool,
    /// The instant used to decide whether a snooze has expired.
    pub now: Timestamp,
}
