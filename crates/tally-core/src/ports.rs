//! Ports the domain needs from the outside world.
//!
//! Persistence is injected through [`TaskSink`], so `tally-core` never depends
//! on a database driver. The store implements the port and reports its own
//! failures as [`SinkError::Backend`].
//!
//! A task write and its audit event are always one command: the sink must
//! commit both or neither, so the log can never disagree with the task rows.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use ulid::Ulid;

use crate::ids::TaskId;
use crate::task::Task;
use crate::time::Timestamp;

/// Something that went wrong while persisting a change.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SinkError {
    /// The backing store refused or failed the write.
    #[error("persistence backend error: {0}")]
    Backend(String),
}

/// The kind of change an [`Event`] records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    /// A task was captured.
    Captured,
    /// A task was completed.
    Completed,
    /// A task was dropped.
    Dropped,
    /// A task was snoozed.
    Snoozed,
}

/// One entry in the append-only audit log.
///
/// Events are written alongside the change they describe and are never edited
/// afterwards; later slices use them for undo and diagnostics.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Stable identifier of the event itself.
    pub id: Ulid,
    /// Task the event concerns, when it is about a single task.
    pub task_id: Option<TaskId>,
    /// What happened.
    pub kind: EventKind,
    /// When it happened, as supplied by the caller.
    pub at: Timestamp,
    /// Optional human-readable explanation.
    pub reason: Option<String>,
    /// Task snapshot before the change.
    pub before: Option<serde_json::Value>,
    /// Task snapshot after the change.
    pub after: Option<serde_json::Value>,
}

impl core::fmt::Debug for Event {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Event")
            .field("id", &self.id)
            .field("task_id", &self.task_id)
            .field("kind", &self.kind)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// The domain's write port to durable storage.
///
/// Both methods commit the task row and its event together. A partial write is
/// not observable to the caller: the implementation either makes both visible
/// or reports [`SinkError`] with neither visible.
pub trait TaskSink {
    /// Stores a task that does not exist yet together with its event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write the row or the
    /// event; neither is kept in that case.
    fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError>;

    /// Rewrites an existing task, including clearing optional fields, together
    /// with its event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot find or write the
    /// row or cannot append the event; neither change is kept.
    fn commit_update(&mut self, task: &Task, event: &Event) -> Result<(), SinkError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    #[test]
    fn event_kind_serializes_lowercase() {
        assert_eq!(
            serde_json::to_value(EventKind::Captured).unwrap(),
            json!("captured")
        );
        assert_eq!(
            serde_json::to_value(EventKind::Completed).unwrap(),
            json!("completed")
        );
        assert_eq!(
            serde_json::to_value(EventKind::Dropped).unwrap(),
            json!("dropped")
        );
        assert_eq!(
            serde_json::to_value(EventKind::Snoozed).unwrap(),
            json!("snoozed")
        );
    }
}
