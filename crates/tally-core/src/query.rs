//! Query filters for the in-memory task index.

use crate::day::BlockId;
use crate::entities::{ProjectId, SectionId};
use crate::task::State;
use crate::time::{LocalDate, Timestamp};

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
    /// The local date used to decide whether a recurring copy is upcoming.
    ///
    /// [`None`] skips that check; the controller fills it from its clock.
    /// Upcoming copies are hidden unless [`Query::include_snoozed`] is set.
    pub today: Option<LocalDate>,
    /// Keep only tasks assigned to this project.
    pub project: Option<ProjectId>,
    /// Keep only tasks assigned to this section.
    ///
    /// When [`Query::project`] is also set, both fields must match.
    pub section: Option<SectionId>,
    /// Keep only tasks planned into this block.
    pub block: Option<BlockId>,
}

impl Query {
    /// Builds an unfiltered query at `now` that hides future snoozes.
    #[must_use]
    pub const fn new(now: Timestamp) -> Self {
        Self {
            states: Vec::new(),
            text: None,
            include_snoozed: false,
            now,
            today: None,
            project: None,
            section: None,
            block: None,
        }
    }
}

impl core::fmt::Debug for Query {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Query")
            .field("states", &self.states)
            .field("include_snoozed", &self.include_snoozed)
            .field("now", &self.now)
            .field("today", &self.today)
            .field("project", &self.project)
            .field("section", &self.section)
            .field("block", &self.block)
            .finish_non_exhaustive()
    }
}
