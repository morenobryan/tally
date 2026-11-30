//! Query filters for the in-memory task index.

use crate::task::State;
use crate::time::Timestamp;

/// A filter over [`TaskIndex`](crate::TaskIndex).
///
/// An empty [`Query::states`] list means every state, not no states.
#[derive(Clone, PartialEq, Eq)]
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

impl core::fmt::Debug for Query {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Query")
            .field("states", &self.states)
            .field("include_snoozed", &self.include_snoozed)
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}
