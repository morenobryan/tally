//! Task identifiers.

use std::fmt;
use std::str::FromStr;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use ulid::{DecodeError, Generator, Ulid};

/// Process-wide generator so ids stay monotonically increasing within a session.
static GENERATOR: Mutex<Generator> = Mutex::new(Generator::new());

/// Generates the next process-wide monotonic identifier.
pub(crate) fn next_ulid() -> Ulid {
    GENERATOR
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .generate()
        .unwrap_or_else(|_| Ulid::generate())
}

/// A stable, sortable identifier for a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(Ulid);

impl TaskId {
    /// Generates a new identifier, monotonic within this process session.
    #[must_use]
    pub fn new() -> Self {
        Self(next_ulid())
    }
}

impl Default for TaskId {
    fn default() -> Self {
        Self::new()
    }
}

impl From<Ulid> for TaskId {
    fn from(ulid: Ulid) -> Self {
        Self(ulid)
    }
}

impl From<TaskId> for Ulid {
    fn from(id: TaskId) -> Self {
        id.0
    }
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for TaskId {
    type Err = DecodeError;

    fn from_str(encoded: &str) -> Result<Self, Self::Err> {
        Ulid::from_string(encoded).map(Self)
    }
}
