//! Domain errors.

use thiserror::Error;

use crate::ids::TaskId;
use crate::ports::SinkError;
use crate::task::State;
use crate::time::{LocalDate, Timestamp};

/// Something the domain rules refused to do.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomainError {
    /// A title was empty after trimming.
    #[error("a task title is required")]
    EmptyTitle,

    /// A title exceeded the grapheme limit after trimming.
    #[error("title is {graphemes} graphemes; the maximum is {max}")]
    TitleTooLong {
        /// Number of grapheme clusters in the trimmed title.
        graphemes: usize,
        /// Maximum accepted grapheme clusters.
        max: usize,
    },

    /// Task notes exceeded the grapheme limit after trimming.
    #[error("notes are {graphemes} graphemes; the maximum is {max}")]
    NotesTooLong {
        /// Number of grapheme clusters in the trimmed notes.
        graphemes: usize,
        /// Maximum accepted grapheme clusters.
        max: usize,
    },

    /// A project, section, or person name was empty after trimming.
    #[error("a name is required")]
    EmptyName,

    /// A project, section, or person name exceeded the grapheme limit.
    #[error("name is {graphemes} graphemes; the maximum is {max}")]
    NameTooLong {
        /// Number of grapheme clusters in the trimmed name.
        graphemes: usize,
        /// Maximum accepted grapheme clusters.
        max: usize,
    },

    /// A project or section name contained internal whitespace.
    #[error("project and section names cannot contain spaces")]
    NameContainsWhitespace,

    /// A project colour was not `#RRGGBB`.
    #[error("\"{color}\" is not a #RRGGBB colour")]
    InvalidColor {
        /// The rejected value.
        color: String,
    },

    /// An icon reference was not `tabler:<slug>`.
    #[error("\"{icon}\" is not a tabler:<slug> icon")]
    InvalidIcon {
        /// The rejected value.
        icon: String,
    },

    /// An action was attempted in a state that does not allow it.
    #[error("cannot {action} a task in the {state:?} state")]
    InvalidTransition {
        /// Human-readable action, such as `complete`.
        action: &'static str,
        /// State the task was in when the action was refused.
        state: State,
    },

    /// A task that is already waiting was asked to wait again.
    #[error("that task is already waiting on someone")]
    AlreadyWaiting,

    /// A resume or chase was asked for a task that is not waiting.
    #[error("that task is not waiting")]
    NotWaiting,

    /// A chase date earlier than the local today was rejected.
    #[error("chase date {chase_on} is before today")]
    ChaseInPast {
        /// Rejected chase date.
        chase_on: LocalDate,
    },

    /// A due date later than the task's deadline was rejected.
    #[error("due date {due_on} is after the deadline {deadline_on}")]
    DueAfterDeadline {
        /// Rejected due date.
        due_on: LocalDate,
        /// Deadline the due date would contradict.
        deadline_on: LocalDate,
    },

    /// A started task was asked to snooze; it must be finished first.
    #[error("cannot snooze a started task: complete or drop it first")]
    SnoozeStarted,

    /// A waiting task was asked to snooze; it must keep its chase date.
    #[error("waiting tasks keep their chase date")]
    SnoozeWaiting,

    /// A task that is not snoozed was asked to wake.
    #[error("the task is not snoozed")]
    NotSnoozed,

    /// Snooze was asked to wake a task at or before the last recorded instant.
    #[error("snooze time {until} is not in the future")]
    SnoozeNotInFuture {
        /// Rejected wake-up instant.
        until: Timestamp,
    },

    /// Tomorrow's local wake-up could not be represented.
    #[error("could not work out tomorrow's local snooze time")]
    SnoozeSchedule,

    /// A WIP cap outside the supported range was requested.
    #[error("WIP cap {value} is outside 1..=32")]
    WipCapOutOfRange {
        /// Rejected cap.
        value: u8,
    },

    /// A block did not satisfy `start < end <= 1440`.
    #[error("a block must start before it ends and end by the end of the day")]
    InvalidBlockTime,

    /// Two blocks on the same date shared a minute.
    #[error("blocks on the same date cannot overlap")]
    BlocksOverlap,

    /// A section was assigned without the project it belongs to.
    #[error("a section requires a project")]
    SectionRequiresProject,

    /// A section was assigned to a task in a different project.
    #[error("that section belongs to another project")]
    SectionProjectMismatch,

    /// A command named a project the controller does not know.
    #[error("no project with id {0}")]
    ProjectNotFound(crate::entities::ProjectId),

    /// A command named a folder the controller does not know.
    #[error("no folder with id {0}")]
    FolderNotFound(crate::entities::FolderId),

    /// A command named a section the controller does not know.
    #[error("no section with id {0}")]
    SectionNotFound(crate::entities::SectionId),

    /// A command named a person the controller does not know.
    #[error("no person with id {0}")]
    PersonNotFound(crate::entities::PersonId),

    /// A command named a block the controller does not know.
    #[error("no block with id {0}")]
    BlockNotFound(crate::day::BlockId),

    /// A block still holds planned tasks and was not deleted.
    #[error("a block with planned tasks cannot be deleted")]
    BlockNotEmpty,

    /// A block would shrink below the minutes already planned into it.
    #[error("a block cannot be shrunk below the work already planned into it")]
    BlockTooSmall,

    /// A block's new kind would exclude work already planned into it.
    #[error("a block's kind cannot exclude work already planned into it")]
    BlockKindMismatch,

    /// The held lane already holds its maximum number of items.
    #[error("the held lane is full")]
    HeldFull,

    /// A command named a held item the controller does not know.
    #[error("no held item with id {0}")]
    HeldNotFound(crate::day::HeldId),

    /// A task cannot enter the held lane because it is finished or planned.
    #[error("only unplanned, unfinished tasks can be held")]
    NotUrgent,

    /// The proposal no longer fits the day's blocks and must be recomputed.
    #[error("the day plan changed; recompute the proposal")]
    PlanStale,

    /// A command tried to use an archived project.
    #[error("that project is archived")]
    ArchivedProject,

    /// A name that must be unique is already taken.
    #[error("a {entity} with that name already exists")]
    DuplicateName {
        /// Entity kind, such as `"project"`, `"section"`, or `"person"`.
        entity: &'static str,
    },

    /// Starting another task would reach or exceed the WIP cap.
    #[error("cannot start another task: {started} already started, cap is {cap}")]
    WipLimit {
        /// Configured cap.
        cap: u8,
        /// Number of active, started tasks.
        started: u32,
    },

    /// A command named a task the controller does not know.
    #[error("no task with id {0}")]
    NotFound(TaskId),

    /// There is no journal entry left to undo.
    #[error("there is nothing to undo")]
    NothingToUndo,

    /// There is no undone journal entry to redo.
    #[error("there is nothing to redo")]
    NothingToRedo,

    /// The persistence port failed the write.
    #[error("could not persist the change: {0}")]
    Persistence(#[from] SinkError),
}
