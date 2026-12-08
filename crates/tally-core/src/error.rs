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
    #[error("Add a title, then try again.")]
    EmptyTitle,

    /// A title exceeded the grapheme limit after trimming.
    #[error("Too long: {graphemes} characters, limit {max}. Shorten it and press return.")]
    TitleTooLong {
        /// Number of grapheme clusters in the trimmed title.
        graphemes: usize,
        /// Maximum accepted grapheme clusters.
        max: usize,
    },

    /// Task notes exceeded the grapheme limit after trimming.
    #[error("Notes are too long: {graphemes} characters, limit {max}. Shorten them and try again.")]
    NotesTooLong {
        /// Number of grapheme clusters in the trimmed notes.
        graphemes: usize,
        /// Maximum accepted grapheme clusters.
        max: usize,
    },

    /// A project, section, or person name was empty after trimming.
    #[error("Add a name, then try again.")]
    EmptyName,

    /// A project, section, or person name exceeded the grapheme limit.
    #[error(
        "That name is too long: {graphemes} characters, limit {max}. Shorten it and try again."
    )]
    NameTooLong {
        /// Number of grapheme clusters in the trimmed name.
        graphemes: usize,
        /// Maximum accepted grapheme clusters.
        max: usize,
    },

    /// A project colour was not `#RRGGBB`.
    #[error("\"{color}\" is not a valid colour. Use a #RRGGBB value such as #3366CC.")]
    InvalidColor {
        /// The rejected value.
        color: String,
    },

    /// An icon reference was not `tabler:<slug>`.
    #[error("\"{icon}\" is not a valid icon. Use the form tabler:<slug>, for example tabler:star.")]
    InvalidIcon {
        /// The rejected value.
        icon: String,
    },

    /// An action was attempted in a state that does not allow it.
    #[error("Cannot {action} a task in the {state:?} state. Choose another task or action.")]
    InvalidTransition {
        /// Human-readable action, such as `complete`.
        action: &'static str,
        /// State the task was in when the action was refused.
        state: State,
    },

    /// A task that is already waiting was asked to wait again.
    #[error("That task is already waiting on someone. Pick another task.")]
    AlreadyWaiting,

    /// A resume or chase was asked for a task that is not waiting.
    #[error("That task is not waiting. Pick a task that is waiting.")]
    NotWaiting,

    /// A chase date earlier than the local today was rejected.
    #[error("The chase date {chase_on} is before today. Pick today or a later date.")]
    ChaseInPast {
        /// Rejected chase date.
        chase_on: LocalDate,
    },

    /// A due date later than the task's deadline was rejected.
    #[error(
        "The due date {due_on} is after the hard due date {deadline_on}. Pick an earlier due date or move the hard due date."
    )]
    DueAfterDeadline {
        /// Rejected due date.
        due_on: LocalDate,
        /// Deadline the due date would contradict.
        deadline_on: LocalDate,
    },

    /// A started task was asked to snooze; it must be finished first.
    #[error("A started task cannot be snoozed. Complete or drop it first.")]
    SnoozeStarted,

    /// A waiting task was asked to snooze; it must keep its chase date.
    #[error("Waiting tasks keep their chase date. Change the chase date instead.")]
    SnoozeWaiting,

    /// A task that is not snoozed was asked to wake.
    #[error("That task is not snoozed. Pick a snoozed task.")]
    NotSnoozed,

    /// Snooze was asked to wake a task at or before the last recorded instant.
    #[error("The snooze time {until} has already passed. Pick a later time.")]
    SnoozeNotInFuture {
        /// Rejected wake-up instant.
        until: Timestamp,
    },

    /// Tomorrow's local wake-up could not be represented.
    #[error("Could not work out tomorrow's snooze time. Try again, or pick a date yourself.")]
    SnoozeSchedule,

    /// A WIP cap outside the supported range was requested.
    #[error("A WIP cap of {value} is out of range. Choose a number from 1 to 32.")]
    WipCapOutOfRange {
        /// Rejected cap.
        value: u8,
    },

    /// A block did not satisfy `start < end <= 1440`.
    #[error("A block must start before it ends and finish by midnight. Adjust its times.")]
    InvalidBlockTime,

    /// "Save as template" on a day with no blocks.
    #[error("Add a block to this day before saving it as a template.")]
    EmptyTemplate,

    /// Two blocks on the same date shared a minute.
    #[error("Blocks on the same day cannot overlap. Move or shorten one.")]
    BlocksOverlap,

    /// A section was assigned without the project it belongs to.
    #[error("A section needs a project. Pick a project first.")]
    SectionRequiresProject,

    /// A section was assigned to a task in a different project.
    #[error("That section belongs to another project. Pick one from this project.")]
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
    #[error("This block has planned tasks. Unplan them, then delete the block.")]
    BlockNotEmpty,

    /// A block would shrink below the minutes already planned into it.
    #[error(
        "This block is too small for the work planned in it. Unplan a task or keep the block longer."
    )]
    BlockTooSmall,

    /// A block's new kind would exclude work already planned into it.
    #[error(
        "This block's kind would exclude work already planned in it. Unplan that work or keep the kind."
    )]
    BlockKindMismatch,

    /// The held lane already holds its maximum number of items.
    #[error("The held lane is full. Clear an item first.")]
    HeldFull,

    /// A command named a held item the controller does not know.
    #[error("no held item with id {0}")]
    HeldNotFound(crate::day::HeldId),

    /// A task cannot enter the held lane because it is finished or planned.
    #[error("Only unplanned, unfinished tasks can be held. Pick another task.")]
    NotUrgent,

    /// The proposal no longer fits the day's blocks and must be recomputed.
    #[error("The day plan changed. Recompute the proposal.")]
    PlanStale,

    /// No block on the chosen day has room for the task.
    #[error("No block has room for this task. Make a block longer or add one.")]
    NoRoom,

    /// The chosen block has no room left for the task.
    #[error("That block has no room for this task. Pick another block or make it longer.")]
    BlockFull,

    /// The chosen block is committed to another kind of work.
    #[error(
        "That block is committed to another kind of work. Pick another block or make it flexible."
    )]
    BlockWrongKind,

    /// A due date was cleared on a task that still has a repeat rule.
    #[error("A repeating task needs a due date. Clear Repeat first.")]
    RecurringNeedsDue,

    /// A preferred block names a Committed template block of another kind.
    #[error("That block is committed to another kind of work.")]
    PreferredBlockWrongKind,

    /// The task is finished, waiting on someone, or held, so it cannot be placed.
    #[error("Only active tasks that are not held can be placed. Pick another task.")]
    NotPlaceable,

    /// A task cannot be placed on a day that is over.
    #[error("Past days are read-only. Nothing was changed.")]
    PlacePastDay,

    /// A command tried to use an archived project.
    #[error("That project is archived. Restore it first.")]
    ArchivedProject,

    /// Undoing an archive would reuse a name another active project now has.
    #[error("Another project is named {name}. Rename it, then undo again.")]
    ProjectNameTaken {
        /// The name both projects want.
        name: String,
    },

    /// Undoing a rename or delete would reuse a name another person now has.
    #[error("Another person is named {name}. Rename them, then undo again.")]
    PersonNameTaken {
        /// The name both people want.
        name: String,
    },

    /// Undoing a rename or delete would reuse a name another section of the
    /// same project now has.
    #[error("Another section in this project is named {name}. Rename it, then undo again.")]
    SectionNameTaken {
        /// The name both sections want.
        name: String,
    },

    /// A person still has tasks waiting on them, so they cannot be deleted.
    #[error("{}", person_has_waiting_text(.name, *.count))]
    PersonHasWaiting {
        /// The person's name.
        name: String,
        /// How many waiting tasks name them.
        count: usize,
    },

    /// A name that must be unique is already taken.
    #[error("A {entity} with that name already exists. Pick another name.")]
    DuplicateName {
        /// Entity kind, such as `"project"`, `"section"`, or `"person"`.
        entity: &'static str,
    },

    /// Starting another task would reach or exceed the WIP cap.
    #[error("You already have {started} started and the cap is {cap}. Finish or drop one first.")]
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
    #[error("There is nothing to undo.")]
    NothingToUndo,

    /// There is no undone journal entry to redo.
    #[error("There is nothing to redo.")]
    NothingToRedo,

    /// The persistence port failed the write.
    #[error("Could not save the change: {0}. Try again.")]
    Persistence(#[from] SinkError),
}

/// The English refusal for deleting a person who still has waiting tasks.
fn person_has_waiting_text(name: &str, count: usize) -> String {
    if count == 1 {
        format!("{name} has 1 waiting task. Reassign it first.")
    } else {
        format!("{name} has {count} waiting tasks. Reassign them first.")
    }
}
