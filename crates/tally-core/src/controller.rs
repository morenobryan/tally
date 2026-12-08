//! The command controller: the one seam between input and durable state.
//!
//! Every UI action funnels through [`Controller::dispatch`]. A command is
//! applied to a copy of the entity, and that entity plus its audit event are
//! committed to the [`TaskSink`] in one atomic write (R24). Only after that
//! succeeds is the in-memory index or entity list updated. A sink failure
//! therefore leaves memory exactly as it was and returns
//! [`DomainError::Persistence`].
//!
//! Journal recording is deliberately not part of that transaction (R16). A
//! command commits its row and audit event first, then the controller appends
//! its undo entry. If that second write fails, the command stays successful and
//! the loss is reported on stderr; the row is correct but that one command
//! cannot be undone. A crash between the two writes has the same outcome. The
//! window is bounded to one journal insert and is acceptable because the task
//! row is the user's data while the journal is a convenience. A failed append
//! still invalidates redo, so the controller clears the stored redo side
//! best-effort in the same failure path.
//!
//! Recording compares whole before and after snapshots of every task, block,
//! held row, and the WIP cap, so each dispatch is O(vault). That is deliberate
//! and simple rather than clever at current scale; the QA pass measures
//! interaction latency before anyone considers a narrower diff.

use std::fmt;

use jiff::ToSpan;
use jiff::civil::Weekday;
use serde::Serialize;
use serde_json::Value;

use std::collections::{HashMap, HashSet};

use crate::calendar_events::{CALENDAR_PREFS_KEY, CalendarPrefs};
use crate::capture::{CaptureDraft, NameResolver, Resolved, parse_capture_in};
use crate::day::{
    Block, BlockId, BlockKind, Flexibility, HeldId, HeldItem, PreferredBlockFit, ProposedAction,
    TemplateBlock,
};
use crate::entities::{
    Folder, FolderId, IconTarget, Person, PersonId, Project, ProjectId, ProjectMeta, Section,
    SectionId, validate_icon,
};
use crate::error::DomainError;
use crate::held::{self, ExpireHeldError, HeldResolution, SwapPreview, should_hold};
use crate::ids::TaskId;
use crate::index::TaskIndex;
use crate::planner::{self, DayProposal};
use crate::ports::{Event, EventKind, SinkError, TaskSink};
use crate::query::Query;
use crate::recurrence::{PreferredBlock, Recurrence};
use crate::task::{Kind, Priority, State, Task, default_chase_date};
use crate::time::{Clock, LocalDate, Timestamp};
use crate::undo::{UNDO_LIMIT, UndoEntry, UndoId, UndoOp};
use crate::wip::{self, WipCap};

/// One user intention, ready to be applied.
#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    /// Parse one line of capture text and add the task it describes.
    Capture(String),
    /// Parse one line of capture text and file the task in `project`, unless
    /// the text names a project of its own.
    CaptureIn {
        /// The capture text, in the same grammar as [`Command::Capture`].
        input: String,
        /// The project the composer is showing; it must be active.
        project: ProjectId,
    },
    /// Parse one line of capture text from the Today list: the task is due
    /// today unless the text gives its own due date (an earlier hard due date
    /// still wins, R17).
    CaptureToday(String),
    /// Mark the task with this id done.
    Complete(TaskId),
    /// Abandon the task with this id.
    Drop(TaskId),
    /// Hide the task with this id until `until`.
    Snooze {
        /// Task to snooze.
        id: TaskId,
        /// Instant at which the task becomes visible again.
        until: Timestamp,
    },
    /// Hide the task until tomorrow at 09:00 in the local calendar.
    SnoozeTomorrow(TaskId),
    /// Clear a task's snooze so it is visible again at once.
    Wake(TaskId),
    /// Accept an inbox task into the active list, without starting it.
    Accept(TaskId),
    /// Explicitly start a task, recording the instant work began.
    Start(TaskId),
    /// Move the task to a project, or out of every project.
    AssignProject {
        /// Task to reassign.
        id: TaskId,
        /// Destination project, or [`None`] to clear it.
        project: Option<ProjectId>,
    },
    /// Move the task into a section of its current project, or clear it.
    AssignSection {
        /// Task to reassign.
        id: TaskId,
        /// Destination section, or [`None`] to clear it.
        section: Option<SectionId>,
    },
    /// Delegate a task to a person and move it to waiting.
    Delegate {
        /// Task to delegate.
        id: TaskId,
        /// Person who now owns the work.
        person: PersonId,
        /// Chase date, or [`None`] for two working days from today.
        chase_on: Option<LocalDate>,
    },
    /// Resume a waiting task, returning it to active.
    ResumeWaiting(TaskId),
    /// Move a waiting task's chase date forward.
    PushChase {
        /// Task whose chase date changes.
        id: TaskId,
        /// New chase date, or [`None`] for two working days from today.
        chase_on: Option<LocalDate>,
    },
    /// Change the task's urgency and importance.
    SetPriority {
        /// Task to change.
        id: TaskId,
        /// New priority.
        priority: Priority,
    },
    /// Set the task's due date to today in the local calendar.
    SetDueToday(TaskId),
    /// Set or clear the task's soft due date (the quick date picker). A due
    /// date after the task's deadline is refused.
    SetDueOn {
        /// Task to change.
        id: TaskId,
        /// New due date, or [`None`] to clear it.
        due_on: Option<LocalDate>,
    },
    /// Set or clear the task's hard deadline (the quick date picker). R17: a
    /// deadline earlier than the due date clears the due date.
    SetDeadlineOn {
        /// Task to change.
        id: TaskId,
        /// New deadline, or [`None`] to clear it.
        deadline_on: Option<LocalDate>,
    },
    /// Rewrite a task's editable fields in one atomic edit.
    EditTask {
        /// Task to edit.
        id: TaskId,
        /// New title, trimmed by the domain.
        title: String,
        /// New notes, trimmed by the domain; empty becomes [`None`].
        notes: Option<String>,
        /// Destination project, or [`None`] to clear it.
        project: Option<ProjectId>,
        /// Destination section within `project`, or [`None`] to clear it.
        section: Option<SectionId>,
        /// New priority.
        priority: Priority,
        /// New soft due date, or [`None`] to clear it.
        due_on: Option<LocalDate>,
        /// New hard deadline, or [`None`] to clear it.
        deadline_on: Option<LocalDate>,
    },
    /// Set, change, or clear a task's repeat rule and preferred block. A new
    /// rule snaps the due date to the rule's grid and makes it the anchor; the
    /// same rule changes only the block.
    SetRecurrence {
        /// Task to change.
        id: TaskId,
        /// New rule, or [`None`] to stop the series.
        rule: Option<Recurrence>,
        /// Preferred block; ignored without a rule.
        block: Option<PreferredBlock>,
    },
    /// Put the task in the held lane explicitly.
    Hold(TaskId),
    /// Resolve a held item by swapping, deferring, or dismissing it.
    ResolveHeld {
        /// Item to resolve.
        id: HeldId,
        /// What resolving it should do to the plan.
        action: HeldResolution,
    },
    /// Accept the whole proposal for `date`.
    AcceptPlan {
        /// Day whose proposal is accepted.
        date: LocalDate,
    },
    /// Accept the proposal for one block.
    AcceptBlock(BlockId),
    /// Remove a task from its block.
    UnplanTask(TaskId),
    /// Put a task into the first block on `date` that has room for it, the
    /// planner's next-fit. Refuses with [`DomainError::NoRoom`] when none does.
    PlaceTask {
        /// Task to place.
        task: TaskId,
        /// Day whose blocks are tried.
        date: LocalDate,
    },
    /// Put a task into a block the person chose (the block picker, a drag
    /// onto a Day block). An inbox task is accepted in the same write. Refuses
    /// a block of another kind that is committed, and a block without room.
    PlanInto {
        /// Task to plan.
        task: TaskId,
        /// Block to plan it into.
        block: BlockId,
    },
    /// Create a time block.
    CreateBlock {
        /// Day the block belongs to.
        date: LocalDate,
        /// First minute, counted from local midnight.
        start_min: u16,
        /// One past the last minute, counted from local midnight.
        end_min: u16,
        /// Type of work the block is meant to hold.
        kind: BlockKind,
        /// Whether the planner may move the block.
        flexibility: Flexibility,
        /// Project the block focuses on, if any.
        project: Option<ProjectId>,
        /// Section within `project`, if any.
        section: Option<SectionId>,
    },
    /// Move a block to a new interval on its current date.
    MoveBlock {
        /// Block to move.
        block: BlockId,
        /// New first minute.
        start_min: u16,
        /// New one-past-last minute.
        end_min: u16,
    },
    /// Change the kind of work a block is meant to hold.
    SetBlockKind {
        /// Block to change.
        block: BlockId,
        /// New kind.
        kind: BlockKind,
    },
    /// Change whether the planner may move a block.
    SetBlockFlexibility {
        /// Block to change.
        block: BlockId,
        /// New flexibility.
        flexibility: Flexibility,
    },
    /// The block editor: new times, kind and flexibility for one block in
    /// one write and one undo entry. The same rules as [`Command::MoveBlock`]
    /// and [`Command::SetBlockKind`] apply.
    EditBlock {
        /// Block to change.
        block: BlockId,
        /// New first minute.
        start_min: u16,
        /// New one-past-last minute.
        end_min: u16,
        /// New kind.
        kind: BlockKind,
        /// New flexibility.
        flexibility: Flexibility,
    },
    /// Replace the stored day template of each of `weekdays` with `blocks`
    /// ("Save as template"). The blocks must not overlap; an empty list is
    /// refused, since an empty template table is reseeded with the defaults.
    SetTemplate {
        /// Weekdays whose template is replaced.
        weekdays: Vec<Weekday>,
        /// The new template, in any order; positions are renumbered by start.
        blocks: Vec<TemplateBlock>,
    },
    /// Delete a block that holds no planned tasks.
    DeleteBlock(BlockId),
    /// Move every flexible block on `date` into its earliest free slot.
    ReflowDay(LocalDate),
    /// Create a folder.
    CreateFolder {
        /// Display name; spaces are allowed.
        name: String,
    },
    /// Rename a folder.
    RenameFolder {
        /// Folder to rename.
        id: FolderId,
        /// New display name.
        name: String,
    },
    /// Delete a folder, unfiling its projects.
    DeleteFolder(FolderId),
    /// Rename a project. Spaces are allowed; capture matches them word by word.
    RenameProject {
        /// Project to rename.
        id: ProjectId,
        /// New name.
        name: String,
    },
    /// Set or clear a project's display colour.
    SetProjectColor {
        /// Project to change.
        id: ProjectId,
        /// `#RRGGBB`, or [`None`] to clear.
        color: Option<String>,
    },
    /// Move a folder to a new zero-based position.
    MoveFolder {
        /// Folder to move.
        id: FolderId,
        /// Destination index among folders.
        position: u32,
    },
    /// File a project into a folder, or unfile it.
    SetProjectFolder {
        /// Project to file.
        project: ProjectId,
        /// Destination folder, or [`None`] to unfile.
        folder: Option<FolderId>,
    },
    /// Move a project in the sidebar's manual order, into `folder` (which
    /// files it there): right before `before`, which must be in that folder,
    /// or after the folder's last project when `before` is [`None`].
    MoveProject {
        /// Project to move.
        id: ProjectId,
        /// The folder it ends up in, or [`None`] for no folder.
        folder: Option<FolderId>,
        /// The project it goes in front of, or [`None`] for the end.
        before: Option<ProjectId>,
    },
    /// Set or clear an icon on a folder, project, or section.
    SetIcon {
        /// Entity whose icon changes.
        target: IconTarget,
        /// `tabler:<slug>`, or [`None`] to clear.
        icon: Option<String>,
    },
    /// Create a project.
    CreateProject {
        /// Name, trimmed by the domain, inner whitespace collapsed to one space.
        name: String,
    },
    /// Archive a project, keeping its tasks attached.
    ArchiveProject(ProjectId),
    /// Create a section inside a project.
    CreateSection {
        /// Owning project.
        project: ProjectId,
        /// Name, trimmed by the domain, inner whitespace collapsed to one space.
        name: String,
    },
    /// Create a section at a place in its project's order: right after
    /// `after`, or first when `after` is [`None`]. Later siblings move down
    /// one place in the same write.
    InsertSection {
        /// Owning project.
        project: ProjectId,
        /// Name, trimmed by the domain, inner whitespace collapsed to one space.
        name: String,
        /// The section the new one follows, or [`None`] for the top.
        after: Option<SectionId>,
    },
    /// Create a person.
    CreatePerson {
        /// Name, trimmed by the domain.
        name: String,
        /// Optional handle, such as `@priya`.
        handle: Option<String>,
    },
    /// Rename a person. Names are unique ignoring case; spaces are allowed.
    RenamePerson {
        /// Person to rename.
        id: PersonId,
        /// New display name.
        name: String,
    },
    /// Delete a person. Refused while any task is waiting on them.
    DeletePerson(PersonId),
    /// Rename a section. Spaces are allowed; capture matches them word by word.
    RenameSection {
        /// Section to rename.
        id: SectionId,
        /// New name.
        name: String,
    },
    /// Move a section one place up or down within its project. At either end
    /// the move does nothing.
    MoveSection {
        /// Section to move.
        id: SectionId,
        /// `true` to move toward the start, `false` toward the end.
        up: bool,
    },
    /// Move a section to a zero-based place in its project's order; the
    /// controller clamps it to the last place.
    MoveSectionTo {
        /// Section to move.
        id: SectionId,
        /// Destination index among the project's sections.
        position: u32,
    },
    /// Delete a section. Its tasks stay in the project with no section, and
    /// one undo brings back the section and their placement together.
    DeleteSection(SectionId),
    /// Change and persist the WIP cap.
    SetWipCap(u8),
    /// Change and persist which calendars and event kinds the Day screen
    /// shows. Calendar settings are not task history, so this has no undo.
    SetCalendarPrefs(CalendarPrefs),
}

impl fmt::Debug for Command {
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per command is the clearest form for a redacted debug view"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capture(_) => f.write_str("Capture(<redacted>)"),
            Self::CaptureToday(_) => f.write_str("CaptureToday(<redacted>)"),
            Self::CaptureIn { project, .. } => f
                .debug_struct("CaptureIn")
                .field("input", &"<redacted>")
                .field("project", project)
                .finish(),
            Self::Complete(id) => f.debug_tuple("Complete").field(id).finish(),
            Self::Drop(id) => f.debug_tuple("Drop").field(id).finish(),
            Self::Snooze { id, until } => f
                .debug_struct("Snooze")
                .field("id", id)
                .field("until", until)
                .finish(),
            Self::SnoozeTomorrow(id) => f.debug_tuple("SnoozeTomorrow").field(id).finish(),
            Self::Wake(id) => f.debug_tuple("Wake").field(id).finish(),
            Self::Accept(id) => f.debug_tuple("Accept").field(id).finish(),
            Self::Start(id) => f.debug_tuple("Start").field(id).finish(),
            Self::AssignProject { id, project } => f
                .debug_struct("AssignProject")
                .field("id", id)
                .field("project", project)
                .finish(),
            Self::AssignSection { id, section } => f
                .debug_struct("AssignSection")
                .field("id", id)
                .field("section", section)
                .finish(),
            Self::Delegate { id, chase_on, .. } => f
                .debug_struct("Delegate")
                .field("id", id)
                .field("chase_on", chase_on)
                .finish(),
            Self::ResumeWaiting(id) => f.debug_tuple("ResumeWaiting").field(id).finish(),
            Self::PushChase { id, chase_on } => f
                .debug_struct("PushChase")
                .field("id", id)
                .field("chase_on", chase_on)
                .finish(),
            Self::SetPriority { id, priority } => f
                .debug_struct("SetPriority")
                .field("id", id)
                .field("priority", priority)
                .finish(),
            Self::SetDueToday(id) => f.debug_tuple("SetDueToday").field(id).finish(),
            Self::SetDueOn { id, due_on } => f
                .debug_struct("SetDueOn")
                .field("id", id)
                .field("due_on", due_on)
                .finish(),
            Self::SetDeadlineOn { id, deadline_on } => f
                .debug_struct("SetDeadlineOn")
                .field("id", id)
                .field("deadline_on", deadline_on)
                .finish(),
            Self::EditTask { id, .. } => f
                .debug_struct("EditTask")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::SetRecurrence { id, rule, block } => f
                .debug_struct("SetRecurrence")
                .field("id", id)
                .field("rule", rule)
                .field("block", block)
                .finish(),
            Self::Hold(id) => f.debug_tuple("Hold").field(id).finish(),
            Self::ResolveHeld { id, action } => f
                .debug_struct("ResolveHeld")
                .field("id", id)
                .field("action", action)
                .finish(),
            Self::AcceptPlan { date } => f.debug_struct("AcceptPlan").field("date", date).finish(),
            Self::AcceptBlock(block) => f.debug_tuple("AcceptBlock").field(block).finish(),
            Self::UnplanTask(id) => f.debug_tuple("UnplanTask").field(id).finish(),
            Self::PlanInto { task, block } => f
                .debug_struct("PlanInto")
                .field("task", task)
                .field("block", block)
                .finish(),
            Self::PlaceTask { task, date } => f
                .debug_struct("PlaceTask")
                .field("task", task)
                .field("date", date)
                .finish(),
            Self::CreateBlock {
                date,
                start_min,
                end_min,
                kind,
                flexibility,
                project,
                section,
            } => f
                .debug_struct("CreateBlock")
                .field("date", date)
                .field("start_min", start_min)
                .field("end_min", end_min)
                .field("kind", kind)
                .field("flexibility", flexibility)
                .field("project", project)
                .field("section", section)
                .finish(),
            Self::MoveBlock {
                block,
                start_min,
                end_min,
            } => f
                .debug_struct("MoveBlock")
                .field("block", block)
                .field("start_min", start_min)
                .field("end_min", end_min)
                .finish(),
            Self::SetBlockKind { block, kind } => f
                .debug_struct("SetBlockKind")
                .field("block", block)
                .field("kind", kind)
                .finish(),
            Self::SetBlockFlexibility { block, flexibility } => f
                .debug_struct("SetBlockFlexibility")
                .field("block", block)
                .field("flexibility", flexibility)
                .finish(),
            Self::DeleteBlock(block) => f.debug_tuple("DeleteBlock").field(block).finish(),
            Self::EditBlock {
                block,
                start_min,
                end_min,
                kind,
                flexibility,
            } => f
                .debug_struct("EditBlock")
                .field("block", block)
                .field("start_min", start_min)
                .field("end_min", end_min)
                .field("kind", kind)
                .field("flexibility", flexibility)
                .finish(),
            Self::SetTemplate { weekdays, blocks } => f
                .debug_struct("SetTemplate")
                .field("weekdays", weekdays)
                .field("blocks", blocks)
                .finish(),
            Self::ReflowDay(date) => f.debug_struct("ReflowDay").field("date", date).finish(),
            Self::CreateFolder { .. } => f.write_str("CreateFolder(<redacted>)"),
            Self::RenameFolder { id, .. } => f
                .debug_struct("RenameFolder")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::DeleteFolder(id) => f.debug_tuple("DeleteFolder").field(id).finish(),
            Self::RenameProject { id, .. } => f
                .debug_struct("RenameProject")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::SetProjectColor { id, .. } => f
                .debug_struct("SetProjectColor")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::MoveFolder { id, position } => f
                .debug_struct("MoveFolder")
                .field("id", id)
                .field("position", position)
                .finish(),
            Self::SetProjectFolder { project, folder } => f
                .debug_struct("SetProjectFolder")
                .field("project", project)
                .field("folder", folder)
                .finish(),
            Self::SetIcon { target, .. } => f
                .debug_struct("SetIcon")
                .field("target", target)
                .finish_non_exhaustive(),
            Self::CreateProject { .. } => f.write_str("CreateProject(<redacted>)"),
            Self::ArchiveProject(id) => f.debug_tuple("ArchiveProject").field(id).finish(),
            Self::CreateSection { project, .. } => f
                .debug_struct("CreateSection")
                .field("project", project)
                .finish_non_exhaustive(),
            Self::InsertSection { project, after, .. } => f
                .debug_struct("InsertSection")
                .field("project", project)
                .field("after", after)
                .finish_non_exhaustive(),
            Self::CreatePerson { .. } => f.write_str("CreatePerson(<redacted>)"),
            Self::RenamePerson { id, .. } => f
                .debug_struct("RenamePerson")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::DeletePerson(id) => f.debug_tuple("DeletePerson").field(id).finish(),
            Self::RenameSection { id, .. } => f
                .debug_struct("RenameSection")
                .field("id", id)
                .finish_non_exhaustive(),
            Self::MoveSection { id, up } => f
                .debug_struct("MoveSection")
                .field("id", id)
                .field("up", up)
                .finish(),
            Self::MoveSectionTo { id, position } => f
                .debug_struct("MoveSectionTo")
                .field("id", id)
                .field("position", position)
                .finish(),
            Self::MoveProject { id, folder, before } => f
                .debug_struct("MoveProject")
                .field("id", id)
                .field("folder", folder)
                .field("before", before)
                .finish(),
            Self::DeleteSection(id) => f.debug_tuple("DeleteSection").field(id).finish(),
            Self::SetWipCap(cap) => f.debug_tuple("SetWipCap").field(cap).finish(),
            Self::SetCalendarPrefs(prefs) => {
                f.debug_tuple("SetCalendarPrefs").field(prefs).finish()
            }
        }
    }
}

impl Command {
    /// Returns the label recorded with this command's undo entry.
    const fn undo_label(&self) -> &'static str {
        match self {
            Self::Capture(_) | Self::CaptureIn { .. } | Self::CaptureToday(_) => "capture task",
            Self::Complete(_) => "complete task",
            Self::Drop(_) => "drop task",
            Self::Snooze { .. } | Self::SnoozeTomorrow(_) => "snooze task",
            Self::Wake(_) => "wake task",
            Self::Accept(_) => "accept task",
            Self::Start(_) => "start task",
            Self::AssignProject { .. } => "assign project",
            Self::AssignSection { .. } => "assign section",
            Self::Delegate { .. } => "delegate task",
            Self::ResumeWaiting(_) => "resume task",
            Self::PushChase { .. } => "push chase",
            Self::SetPriority { .. } => "set priority",
            Self::SetDueToday(_) | Self::SetDueOn { .. } => "set due date",
            Self::SetDeadlineOn { .. } => "set hard due date",
            Self::EditTask { .. } | Self::SetRecurrence { .. } => "edit task",
            Self::Hold(_) => "hold task",
            Self::ResolveHeld { .. } => "resolve held item",
            Self::AcceptPlan { .. } => "accept plan",
            Self::AcceptBlock(_) => "accept block",
            Self::UnplanTask(_) => "unplan task",
            Self::PlaceTask { .. } | Self::PlanInto { .. } => "place task",
            Self::CreateBlock { .. } => "create block",
            Self::MoveBlock { .. } => "move block",
            Self::SetBlockKind { .. } => "set block kind",
            Self::SetBlockFlexibility { .. } => "set block flexibility",
            Self::DeleteBlock(_) => "delete block",
            Self::EditBlock { .. } => "edit block",
            Self::SetTemplate { .. } => "save day template",
            Self::ReflowDay(_) => "reflow day",
            Self::CreateFolder { .. } => "create folder",
            Self::RenameFolder { .. } => "rename folder",
            Self::DeleteFolder(_) => "delete folder",
            Self::RenameProject { .. } => "rename project",
            Self::SetProjectColor { .. } => "change project colour",
            Self::MoveFolder { .. } => "move folder",
            Self::SetProjectFolder { .. } => "file project",
            Self::SetIcon { .. } => "change icon",
            Self::CreateProject { .. } => "create project",
            Self::ArchiveProject(_) => "archive project",
            Self::CreateSection { .. } | Self::InsertSection { .. } => "create section",
            Self::CreatePerson { .. } => "create person",
            Self::RenamePerson { .. } => "rename person",
            Self::DeletePerson(_) => "delete person",
            Self::RenameSection { .. } => "rename section",
            Self::MoveSection { .. } | Self::MoveSectionTo { .. } => "move section",
            Self::MoveProject { .. } => "move project",
            Self::DeleteSection(_) => "delete section",
            Self::SetWipCap(_) => "set WIP cap",
            Self::SetCalendarPrefs(_) => "change calendar settings",
        }
    }
}

/// What actually changed, for the caller to repaint with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// A new task exists.
    Captured(TaskId),
    /// A task became done.
    Completed(TaskId),
    /// A task was abandoned.
    Dropped(TaskId),
    /// A recurring copy was completed or dropped and the next copy created.
    Recurred {
        /// The copy that was finished.
        id: TaskId,
        /// The new open copy.
        next: TaskId,
        /// Due date of the new copy.
        next_due: LocalDate,
        /// Whether at least one grid date was passed over because the finished
        /// copy was late.
        skipped: bool,
        /// Whether the finished copy was dropped rather than completed.
        dropped: bool,
    },
    /// A task was hidden until a later instant.
    Snoozed(TaskId),
    /// A snoozed task was made visible again.
    Woken(TaskId),
    /// A task left the inbox for the active list.
    Accepted(TaskId),
    /// A task was explicitly started.
    Started(TaskId),
    /// A task's fields were changed.
    Updated(TaskId),
    /// A new folder exists.
    FolderCreated(FolderId),
    /// A folder was renamed or moved.
    FolderChanged(FolderId),
    /// A folder was deleted and its projects unfiled.
    FolderDeleted(FolderId),
    /// A project was filed into a folder or unfiled.
    ProjectFiled(ProjectId),
    /// An icon was set or cleared.
    IconChanged(IconTarget),
    /// A project was renamed.
    ProjectRenamed(ProjectId),
    /// A project's colour changed.
    ProjectColorChanged(ProjectId),
    /// A new project exists.
    ProjectCreated(ProjectId),
    /// A project was archived.
    ProjectArchived(ProjectId),
    /// A new section exists.
    SectionCreated(SectionId),
    /// A new person exists.
    PersonCreated(PersonId),
    /// A person was renamed.
    PersonChanged(PersonId),
    /// A person was deleted.
    PersonDeleted(PersonId),
    /// A section was renamed or moved.
    SectionChanged(SectionId),
    /// A section was deleted and its tasks left unsectioned.
    SectionDeleted(SectionId),
    /// The WIP cap changed.
    WipCapSet(WipCap),
    /// The calendar preferences changed.
    CalendarPrefsSet,
    /// A day's proposal was accepted.
    PlanAccepted(LocalDate),
    /// A task's block placement changed.
    TaskPlanned(TaskId),
    /// A block was created.
    BlockCreated(BlockId),
    /// A block moved to a new interval.
    BlockMoved(BlockId),
    /// A block's kind or flexibility changed.
    BlockChanged(BlockId),
    /// A weekday day template was replaced.
    TemplateChanged,
    /// A block was deleted.
    BlockDeleted(BlockId),
    /// A day's flexible blocks were re-flowed into free time.
    DayReflowed {
        /// Day that was re-flowed.
        date: LocalDate,
        /// Explanation when at least one flexible block had no free slot and
        /// stayed where it was.
        notice: Option<&'static str>,
    },
    /// A task entered the held lane.
    Held(HeldId),
    /// A held item was resolved.
    HeldResolved {
        /// Item that was resolved.
        id: HeldId,
        /// Optional explanation when the task was left unplanned.
        notice: Option<&'static str>,
    },
}

/// Resolves `@`, `#`, and `/to:` names from the controller's own entity lists.
///
/// Names are folded with [`str::to_lowercase`], matching the store. Archived
/// projects, and sections owned by them, resolve as absent.
struct IndexResolver<'a> {
    projects: &'a [Project],
    sections: &'a [Section],
    persons: &'a [Person],
}

impl IndexResolver<'_> {
    fn active_project(&self, id: ProjectId) -> Option<&Project> {
        self.projects
            .iter()
            .find(|project| project.id == id && !project.is_archived())
    }
}

impl NameResolver for IndexResolver<'_> {
    fn project(&self, name: &str) -> Resolved<ProjectId> {
        let folded = name.to_lowercase();
        unique(
            self.projects
                .iter()
                .filter(|project| !project.is_archived() && project.name.to_lowercase() == folded)
                .map(|project| project.id),
        )
    }

    fn section(&self, name: &str, project: Option<ProjectId>) -> Resolved<SectionId> {
        let folded = name.to_lowercase();
        unique(
            self.sections
                .iter()
                .filter(|section| {
                    section.name.to_lowercase() == folded
                        && project.is_none_or(|wanted| section.project_id == wanted)
                        && self.active_project(section.project_id).is_some()
                })
                .map(|section| section.id),
        )
    }

    fn section_project(&self, id: SectionId) -> Option<ProjectId> {
        self.sections
            .iter()
            .find(|section| section.id == id)
            .map(|section| section.project_id)
            .filter(|project| self.active_project(*project).is_some())
    }

    fn person(&self, name: &str) -> Resolved<PersonId> {
        let folded = name.to_lowercase();
        unique(
            self.persons
                .iter()
                .filter(|person| person.name.to_lowercase() == folded)
                .map(|person| person.id),
        )
    }
}

/// Turns an iterator of matches into a [`Resolved`], flagging duplicates.
fn unique<T: Copy>(mut matches: impl Iterator<Item = T>) -> Resolved<T> {
    let Some(first) = matches.next() else {
        return Resolved::NotFound;
    };
    if matches.next().is_some() {
        Resolved::Ambiguous
    } else {
        Resolved::Unique(first)
    }
}

/// The initial state a [`Controller`] starts from.
#[derive(Debug)]
pub struct ControllerSeed {
    /// Tasks in the initial index.
    pub tasks: Vec<Task>,
    /// Projects available to capture and assignment.
    pub projects: Vec<Project>,
    /// Sections available to capture and assignment.
    pub sections: Vec<Section>,
    /// People known to the controller.
    pub persons: Vec<Person>,
    /// Time blocks, on any date.
    pub blocks: Vec<Block>,
    /// Items waiting in the held lane.
    pub held: Vec<HeldItem>,
    /// The WIP cap.
    pub cap: WipCap,
    /// Whether [`ControllerSeed::cap`] came from a stored `wip_cap` row.
    ///
    /// This lets undo remove the setting again instead of writing the default
    /// value the app synthesized when no row existed.
    pub cap_persisted: bool,
    /// Which calendars and event kinds the Day screen shows.
    pub calendar_prefs: CalendarPrefs,
    /// The durable undo journal, newest first as the store returns it.
    pub undo_entries: Vec<UndoEntry>,
    /// Stored default templates for all seven weekdays.
    pub templates: Vec<(Weekday, Vec<TemplateBlock>)>,
}

/// What an undo or redo applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoOutcome {
    /// Human-readable label of the journal entry.
    pub label: String,
    /// `true` when the entry was undone, `false` when it was redone.
    pub undone: bool,
}

/// Applies commands to the domain and persists them before the index moves.
pub struct Controller<S: TaskSink> {
    index: TaskIndex,
    projects: Vec<Project>,
    folders: Vec<Folder>,
    project_meta: HashMap<ProjectId, ProjectMeta>,
    section_icons: HashMap<SectionId, String>,
    sections: Vec<Section>,
    persons: Vec<Person>,
    blocks: Vec<Block>,
    held: Vec<HeldItem>,
    cap: WipCap,
    cap_persisted: bool,
    calendar_prefs: CalendarPrefs,
    undo: Vec<UndoEntry>,
    templates: Vec<(Weekday, Vec<TemplateBlock>)>,
    /// Entity operations the running command wants folded into the one journal
    /// entry [`Self::record_undo`] writes for it, as (undo, redo).
    pending_journal: (Vec<UndoOp>, Vec<UndoOp>),
    sink: S,
    clock: Box<dyn Clock>,
}

impl<S: TaskSink> fmt::Debug for Controller<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Controller").finish_non_exhaustive()
    }
}

impl<S: TaskSink> Controller<S> {
    /// Builds a controller from `seed`, with `sink` and `clock` injected.
    #[must_use]
    pub fn new(seed: ControllerSeed, sink: S, clock: Box<dyn Clock>) -> Self {
        let ControllerSeed {
            tasks,
            projects,
            sections,
            persons,
            blocks,
            mut held,
            cap,
            cap_persisted,
            calendar_prefs,
            mut undo_entries,
            templates,
        } = seed;
        undo_entries.sort_by_key(|entry| std::cmp::Reverse(entry.seq));
        undo_entries.truncate(UNDO_LIMIT);
        held.sort_by_key(|item| (item.arrived_at, item.id));
        // Keep every stale row for expiry cleanup, but clamp the live set. A
        // terminal or missing-task row must never push a live row out of
        // memory, or that live task would become plannable while still stored.
        let live_tasks: HashSet<TaskId> = tasks
            .iter()
            .filter(|task| !task.is_terminal())
            .map(|task| task.id)
            .collect();
        let mut live_seen = 0_usize;
        held.retain(|item| {
            if !live_tasks.contains(&item.task_id) {
                return true;
            }
            live_seen += 1;
            live_seen <= held::HELD_MAX
        });
        Self {
            index: TaskIndex::new(tasks),
            projects,
            folders: Vec::new(),
            project_meta: HashMap::new(),
            section_icons: HashMap::new(),
            sections,
            persons,
            blocks,
            held,
            cap,
            cap_persisted,
            calendar_prefs,
            undo: undo_entries,
            templates,
            pending_journal: (Vec::new(), Vec::new()),
            sink,
            clock,
        }
    }

    /// Loads folders and icon metadata that lived in the store at startup.
    ///
    /// Kept out of [`ControllerSeed`] so the seed stays the task graph's
    /// description; only the app and the folder tests need this metadata.
    pub fn load_entity_meta(
        &mut self,
        folders: Vec<Folder>,
        project_meta: HashMap<ProjectId, ProjectMeta>,
        section_icons: HashMap<SectionId, String>,
    ) {
        self.folders = folders;
        self.folders
            .sort_by_key(|folder| (folder.position, folder.id));
        self.project_meta = project_meta;
        self.section_icons = section_icons;
    }

    /// Returns every folder in sidebar order.
    #[must_use]
    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    /// Returns folder and icon metadata for every known project.
    #[must_use]
    pub const fn project_meta(&self) -> &HashMap<ProjectId, ProjectMeta> {
        &self.project_meta
    }

    /// Returns the folder a project is filed under, if any.
    #[must_use]
    pub fn project_folder(&self, project: ProjectId) -> Option<FolderId> {
        self.project_meta.get(&project).and_then(|meta| meta.folder)
    }

    /// Returns a project's icon reference, if any.
    #[must_use]
    pub fn project_icon(&self, project: ProjectId) -> Option<&str> {
        self.project_meta
            .get(&project)
            .and_then(|meta| meta.icon.as_deref())
    }

    /// Returns a section's icon reference, if any.
    #[must_use]
    pub fn section_icon(&self, section: SectionId) -> Option<&str> {
        self.section_icons.get(&section).map(String::as_str)
    }

    /// Consumes the controller and returns the persistence backend for shutdown.
    pub fn into_sink(self) -> S {
        self.sink
    }

    /// Borrows the persistence backend for read-only work that is not a
    /// command, such as writing a backup copy of the vault.
    #[must_use]
    pub const fn sink(&self) -> &S {
        &self.sink
    }

    /// Applies `cmd`, durably, and reports what changed.
    ///
    /// The change and its event are committed to the sink in one atomic write
    /// before any in-memory state is updated. On a sink failure nothing in
    /// memory moves and the error is [`DomainError::Persistence`].
    ///
    /// Every successful command that changed task, block, held-lane, or WIP cap
    /// state records one undo entry from the exact before and after rows.
    /// Project, section, and person creation write no journal entry because the
    /// journal has no entity operation for them. [`Command::ArchiveProject`] is
    /// undoable: it journals the project's rows before and after. So are the
    /// person and section commands: [`Command::RenamePerson`],
    /// [`Command::DeletePerson`], [`Command::RenameSection`],
    /// [`Command::MoveSection`] and [`Command::DeleteSection`], the last as one
    /// entry that also restores the placement of the tasks it unsectioned. Commands
    /// without an entry still clear the redo side, because a successful command
    /// invalidates redo even when it adds no entry.
    /// Automatic rollover, held expiry, and template materialisation do not
    /// journal either.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyTitle`] or [`DomainError::TitleTooLong`]
    /// when a capture does not produce a valid task,
    /// [`DomainError::InvalidTransition`] when a task cannot make the change,
    /// [`DomainError::SnoozeStarted`] when a started task is asked to snooze,
    /// [`DomainError::SnoozeWaiting`] when a waiting task is asked to snooze,
    /// [`DomainError::SnoozeNotInFuture`] when a snooze is not later than now,
    /// [`DomainError::SnoozeSchedule`] when the local wake time is unavailable,
    /// [`DomainError::NotFound`] when the task is not in the index,
    /// [`DomainError::PersonNotFound`] when a delegation names an unknown
    /// person, [`DomainError::AlreadyWaiting`] when a waiting task is delegated
    /// again, [`DomainError::NotWaiting`] when resume or chase targets a task
    /// that is not waiting, [`DomainError::ChaseInPast`] when a chase date is
    /// before today,
    /// [`DomainError::WipLimit`] when starting or resuming started work would
    /// reach the cap,
    /// [`DomainError::EmptyName`] or [`DomainError::NameTooLong`] when an
    /// entity name is invalid,
    /// [`DomainError::DuplicateName`] when it is already used,
    /// [`DomainError::PersonHasWaiting`] when a person with waiting tasks is
    /// deleted,
    /// [`DomainError::ProjectNotFound`], [`DomainError::SectionNotFound`], or
    /// [`DomainError::BlockNotFound`] when an assignment names an unknown
    /// entity, [`DomainError::ArchivedProject`] when a command targets an
    /// archived project, [`DomainError::SectionProjectMismatch`] when a section
    /// belongs to another project, [`DomainError::BlockNotEmpty`] when a
    /// populated block is deleted, [`DomainError::BlockTooSmall`] when a move
    /// would shrink a block below its planned minutes,
    /// [`DomainError::InvalidBlockTime`] or [`DomainError::BlocksOverlap`] when
    /// a block interval is refused, [`DomainError::PlanStale`] when a proposal
    /// no longer fits, [`DomainError::HeldFull`] when the held lane is full,
    /// [`DomainError::HeldNotFound`] when a held item is unknown,
    /// [`DomainError::NotUrgent`] when a finished or planned task is held, and
    /// [`DomainError::Persistence`] when the sink fails.
    pub fn dispatch(&mut self, cmd: Command) -> Result<Change, DomainError> {
        let now = self.now();
        if matches!(cmd, Command::SetCalendarPrefs(_)) {
            // Settings are not task history: leave both undo and redo as they
            // were, so toggling a calendar never costs the user their redo.
            return self.dispatch_inner(cmd, now);
        }
        let before = self.journal_snapshot(now);
        let label = cmd.undo_label();
        let result = self.dispatch_inner(cmd, now);
        let succeeded = result.is_ok();
        // Record even a partial effect: re-flow can move some blocks and then
        // fail on a later write, and those moves must remain undoable.
        self.record_undo(label, now, &before, succeeded);
        result
    }

    /// Dispatches `commands` in order as one user action, recording a single
    /// journal entry, so one undo reverses all of them.
    ///
    /// Stops at the first refusal and returns its error; whatever the earlier
    /// commands already committed stays and remains undoable as one entry,
    /// like a partial effect of [`Self::dispatch`]. The entry carries the last
    /// command's label.
    ///
    /// # Errors
    ///
    /// The first command's refusal, as [`Self::dispatch`] returns it.
    pub fn dispatch_group(&mut self, commands: Vec<Command>) -> Result<Vec<Change>, DomainError> {
        let now = self.now();
        let before = self.journal_snapshot(now);
        let mut label = "edit task";
        let mut changes = Vec::with_capacity(commands.len());
        let mut failure = None;
        for cmd in commands {
            label = cmd.undo_label();
            match self.dispatch_inner(cmd, now) {
                Ok(change) => changes.push(change),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        self.record_undo(label, now, &before, failure.is_none());
        failure.map_or(Ok(changes), Err)
    }

    /// Dispatches `first`, then the commands `follow_up` builds from its
    /// [`Change`], as one user action with a single journal entry.
    ///
    /// For a capture whose follow-up needs the new task's id. Stops at the
    /// first refusal like [`Self::dispatch_group`]; the entry carries the last
    /// dispatched command's label.
    ///
    /// # Errors
    ///
    /// The first refused command's error.
    pub fn dispatch_then(
        &mut self,
        first: Command,
        follow_up: impl FnOnce(&Change) -> Vec<Command>,
    ) -> Result<Vec<Change>, DomainError> {
        let now = self.now();
        let before = self.journal_snapshot(now);
        let mut label = first.undo_label();
        let mut changes = Vec::new();
        let mut failure = None;
        match self.dispatch_inner(first, now) {
            Ok(change) => {
                let rest = follow_up(&change);
                changes.push(change);
                for cmd in rest {
                    label = cmd.undo_label();
                    match self.dispatch_inner(cmd, now) {
                        Ok(change) => changes.push(change),
                        Err(error) => {
                            failure = Some(error);
                            break;
                        }
                    }
                }
            }
            Err(error) => failure = Some(error),
        }
        self.record_undo(label, now, &before, failure.is_none());
        failure.map_or(Ok(changes), Err)
    }

    /// Applies `cmd` at the already-sampled `now`.
    #[allow(
        clippy::too_many_lines,
        reason = "the match is the command table; splitting it would hide the surface"
    )]
    fn dispatch_inner(&mut self, cmd: Command, now: Timestamp) -> Result<Change, DomainError> {
        match cmd {
            Command::Capture(input) => self.capture(&input, None, false, now),
            Command::CaptureIn { input, project } => {
                self.require_active_project(project)?;
                self.capture(&input, Some(project), false, now)
            }
            Command::CaptureToday(input) => self.capture(&input, None, true, now),
            Command::Complete(id) => {
                let day = self.block_date(id);
                let change = self.transition(
                    id,
                    now,
                    EventKind::Completed,
                    Change::Completed(id),
                    Task::complete,
                )?;
                let next = self.continue_series(id, now);
                // Completing a planned task can free room. Re-flowing is a
                // convenience after the completion is already durable, so a
                // block failure here never turns a completed task into an error.
                if let Some(date) = day {
                    let _ = self.reflow_day(date);
                }
                Ok(next?.map_or(change, |next| recurred(id, next, false)))
            }
            Command::Drop(id) => {
                let change = self.transition(
                    id,
                    now,
                    EventKind::Dropped,
                    Change::Dropped(id),
                    Task::drop_task,
                )?;
                let next = self.continue_series(id, now)?;
                Ok(next.map_or(change, |next| recurred(id, next, true)))
            }
            Command::Snooze { id, until } => self.snooze(id, now, until),
            Command::SnoozeTomorrow(id) => {
                let (today, zone) = self.clock.local_calendar(now);
                let until = today
                    .tomorrow()
                    .and_then(|tomorrow| tomorrow.at(9, 0, 0, 0).to_zoned_datetime(zone))
                    .map_err(|_| DomainError::SnoozeSchedule)?
                    .timestamp();
                self.snooze(id, now, until)
            }
            Command::Wake(id) => {
                self.transition(id, now, EventKind::Woken, Change::Woken(id), |task, now| {
                    task.wake(now)
                })
            }
            Command::Accept(id) => self.accept(id, now),
            Command::Start(id) => self.start(id, now),
            Command::AssignProject { id, project } => self.assign_project(id, project, now),
            Command::AssignSection { id, section } => self.assign_section(id, section, now),
            Command::Delegate {
                id,
                person,
                chase_on,
            } => self.delegate(id, person, chase_on, now),
            Command::ResumeWaiting(id) => self.resume_waiting(id, now),
            Command::PushChase { id, chase_on } => self.push_chase(id, chase_on, now),
            Command::SetPriority { id, priority } => self.set_priority(id, priority, now),
            Command::SetDueToday(id) => self.set_due_today(id, now),
            Command::SetDueOn { id, due_on } => self.set_due_on(id, due_on, now),
            Command::SetDeadlineOn { id, deadline_on } => {
                self.set_deadline_on(id, deadline_on, now)
            }
            Command::EditTask {
                id,
                title,
                notes,
                project,
                section,
                priority,
                due_on,
                deadline_on,
            } => self.edit_task(
                id,
                title,
                notes,
                project,
                section,
                priority,
                due_on,
                deadline_on,
                now,
            ),
            Command::SetRecurrence { id, rule, block } => self.set_recurrence(id, rule, block, now),
            Command::Hold(id) => self.hold(id, now),
            Command::ResolveHeld { id, action } => self.resolve_held(id, action, now),
            Command::AcceptPlan { date } => self.accept_plan(date, now),
            Command::AcceptBlock(block) => self.accept_block(block, now),
            Command::UnplanTask(id) => self.unplan_task(id, now),
            Command::PlaceTask { task, date } => self.place_task(task, date, now),
            Command::PlanInto { task, block } => self.plan_into(task, block, now),
            Command::CreateBlock {
                date,
                start_min,
                end_min,
                kind,
                flexibility,
                project,
                section,
            } => self.create_block(
                NewBlock {
                    date,
                    start_min,
                    end_min,
                    kind,
                    flexibility,
                    project,
                    section,
                },
                now,
            ),
            Command::MoveBlock {
                block,
                start_min,
                end_min,
            } => self.move_block(block, start_min, end_min, now),
            Command::SetBlockKind { block, kind } => self.set_block_kind(block, kind, now),
            Command::SetBlockFlexibility { block, flexibility } => {
                self.set_block_flexibility(block, flexibility, now)
            }
            Command::EditBlock {
                block,
                start_min,
                end_min,
                kind,
                flexibility,
            } => self.edit_block(block, start_min, end_min, kind, flexibility, now),
            Command::SetTemplate { weekdays, blocks } => self.set_template(&weekdays, blocks, now),
            Command::DeleteBlock(block) => self.delete_block(block, now),
            Command::ReflowDay(date) => {
                let (_, stranded) = self.reflow_day_report(date)?;
                Ok(Change::DayReflowed {
                    date,
                    notice: stranded.then_some(REFLOW_NOTICE),
                })
            }
            Command::CreateFolder { name } => self.create_folder(&name, now),
            Command::RenameFolder { id, name } => self.rename_folder(id, &name, now),
            Command::DeleteFolder(id) => self.delete_folder(id, now),
            Command::RenameProject { id, name } => self.rename_project(id, &name, now),
            Command::SetProjectColor { id, color } => {
                self.set_project_color(id, color.as_deref(), now)
            }
            Command::MoveFolder { id, position } => self.move_folder(id, position, now),
            Command::SetProjectFolder { project, folder } => {
                self.set_project_folder(project, folder, now)
            }
            Command::SetIcon { target, icon } => self.set_icon(target, icon.as_deref(), now),
            Command::CreateProject { name } => self.create_project(&name, now),
            Command::ArchiveProject(id) => self.archive_project(id, now),
            Command::CreateSection { project, name } => self.create_section(project, &name, now),
            Command::InsertSection {
                project,
                name,
                after,
            } => self.insert_section(project, &name, after, now),
            Command::CreatePerson { name, handle } => self.create_person(&name, handle, now),
            Command::RenamePerson { id, name } => self.rename_person(id, &name, now),
            Command::DeletePerson(id) => self.delete_person(id, now),
            Command::RenameSection { id, name } => self.rename_section(id, &name, now),
            Command::MoveSection { id, up } => self.move_section(
                id,
                |index, len| {
                    if up {
                        index.checked_sub(1)
                    } else {
                        Some(index.saturating_add(1)).filter(|next| *next < len)
                    }
                },
                now,
            ),
            Command::MoveSectionTo { id, position } => self.move_section(
                id,
                |_, len| {
                    Some(
                        usize::try_from(position)
                            .unwrap_or(usize::MAX)
                            .min(len.saturating_sub(1)),
                    )
                },
                now,
            ),
            Command::MoveProject { id, folder, before } => {
                self.move_project(id, folder, before, now)
            }
            Command::DeleteSection(id) => self.delete_section(id, now),
            Command::SetWipCap(value) => self.set_wip_cap(value, now),
            Command::SetCalendarPrefs(prefs) => self.set_calendar_prefs(prefs, now),
        }
    }

    /// Returns a copy of the task with `id`, or `None` when it is unknown.
    #[must_use]
    pub fn get(&self, id: TaskId) -> Option<Task> {
        self.index.get(id).cloned()
    }

    /// Returns the tasks matching `q`, in the index's documented order.
    #[must_use]
    ///
    /// A query without [`Query::today`] is given the clock's local date, so
    /// upcoming recurring copies are hidden unless snoozed work is included.
    pub fn tasks(&self, q: &Query) -> Vec<&Task> {
        self.index.query(&self.dated(q))
    }

    /// Returns the matching tasks and the next snooze visibility change.
    ///
    /// [`Query::today`] is filled as in [`tasks`](Self::tasks).
    #[must_use]
    pub fn tasks_with_next_wake(&self, q: &Query) -> (Vec<&Task>, Option<Timestamp>) {
        self.index.query_with_next_wake(&self.dated(q))
    }

    /// `q` with [`Query::today`] defaulted to the clock's local date.
    fn dated(&self, q: &Query) -> Query {
        Query {
            today: q.today.or_else(|| Some(self.today())),
            ..q.clone()
        }
    }

    /// Returns the non-terminal tasks planned into `id`, in plan order.
    #[must_use]
    pub fn tasks_in_block(&self, id: BlockId) -> Vec<&Task> {
        self.index.tasks_in_block(id)
    }

    /// Returns the active tasks that have no block, hiding future snoozes and
    /// upcoming recurring copies.
    #[must_use]
    pub fn unscheduled_active(&self) -> Vec<&Task> {
        self.index.unscheduled_active(self.now(), self.today())
    }

    /// Returns the inbox tasks, oldest first, hiding future snoozes.
    #[must_use]
    pub fn inbox_queue(&self) -> Vec<&Task> {
        self.index.inbox_queue(self.now())
    }

    /// Returns every project, archived or not, in load order.
    #[must_use]
    pub fn projects(&self) -> Vec<&Project> {
        self.projects.iter().collect()
    }

    /// Returns every section, including sections of archived projects.
    #[must_use]
    pub fn sections(&self) -> Vec<&Section> {
        self.sections.iter().collect()
    }

    /// Returns every person, in load order.
    #[must_use]
    pub fn persons(&self) -> Vec<&Person> {
        self.persons.iter().collect()
    }

    /// Returns how many tasks are waiting on `person`.
    #[must_use]
    pub fn waiting_on(&self, person: PersonId) -> usize {
        self.index
            .iter()
            .filter(|task| task.state == State::Waiting && task.assignee_id == Some(person))
            .count()
    }

    /// Counts, in one pass over the tasks, how many sit in each section
    /// (finished ones included) and how many wait on each person. Sections and
    /// people with none are absent.
    #[must_use]
    pub fn section_and_waiting_counts(
        &self,
    ) -> (HashMap<SectionId, usize>, HashMap<PersonId, usize>) {
        let mut sections: HashMap<SectionId, usize> = HashMap::new();
        let mut waiting: HashMap<PersonId, usize> = HashMap::new();
        for task in self.index.iter() {
            if let Some(section) = task.section_id {
                *sections.entry(section).or_default() += 1;
            }
            if task.state == State::Waiting
                && let Some(person) = task.assignee_id
            {
                *waiting.entry(person).or_default() += 1;
            }
        }
        (sections, waiting)
    }

    /// Returns how many tasks, finished ones included, sit in `section`.
    #[must_use]
    pub fn tasks_in_section(&self, section: SectionId) -> usize {
        self.index
            .iter()
            .filter(|task| task.section_id == Some(section))
            .count()
    }

    /// Returns the stored default template for `weekday`, if one was seeded.
    #[must_use]
    pub fn template(&self, weekday: Weekday) -> Option<&[TemplateBlock]> {
        self.templates
            .iter()
            .find(|(day, _)| *day == weekday)
            .map(|(_, blocks)| blocks.as_slice())
    }

    /// Returns the blocks on `date`, ordered by start, end, then id.
    #[must_use]
    pub fn blocks(&self, date: LocalDate) -> Vec<&Block> {
        let mut blocks: Vec<&Block> = self
            .blocks
            .iter()
            .filter(|block| block.date == date)
            .collect();
        blocks.sort_by_key(|block| (block.start_min, block.end_min, block.id));
        blocks
    }

    /// Returns the block with this id, on any date.
    #[must_use]
    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    /// Returns the minutes accepted work already takes in `block`.
    #[must_use]
    pub fn block_used_min(&self, block: BlockId) -> u16 {
        self.planned_minutes().get(&block).copied().unwrap_or(0)
    }

    /// Returns the blocks on `first` through `last` inclusive, ordered by
    /// date, start, end, then id: one pass over the stored blocks, for a
    /// screen that shows several days at once.
    #[must_use]
    pub fn blocks_between(&self, first: LocalDate, last: LocalDate) -> Vec<&Block> {
        let mut blocks: Vec<&Block> = self
            .blocks
            .iter()
            .filter(|block| block.date >= first && block.date <= last)
            .collect();
        blocks.sort_by_key(|block| (block.date, block.start_min, block.end_min, block.id));
        blocks
    }

    /// Returns the held lane, oldest arrival first.
    ///
    /// Rows for tasks that are finished, dropped, or gone are not shown; they
    /// do not occupy a slot and wait only for cleanup.
    #[must_use]
    pub fn held(&self) -> Vec<&HeldItem> {
        self.live_held().collect()
    }

    /// Returns the cost of swapping `id` into today's plan.
    ///
    /// Returns [`None`] when the item is unknown, its task is terminal or
    /// already planned, or no block today can take the task. In that last case
    /// the only viable resolution is [`HeldResolution::Defer`].
    #[must_use]
    pub fn hold_preview(&self, id: HeldId) -> Option<SwapPreview> {
        let item = self.held.iter().find(|item| item.id == id)?;
        let task = self.index.get(item.task_id)?;
        let now = self.now();
        let (today, zone) = self.clock.local_calendar(now);
        self.swap_preview(task, today, now, &zone)
    }

    /// Resolves every held item whose expiry is at or before `now` as
    /// [`HeldResolution::Defer`].
    ///
    /// Expired items are never deleted outright: deferring plans the task when
    /// a block has room and otherwise leaves it active and unplanned. A row
    /// whose task no longer exists is dismissed and skipped.
    ///
    /// # Errors
    ///
    /// Returns [`ExpireHeldError::error`] when the sink rejects a resolution,
    /// together with the ids resolved before the failure.
    pub fn expire_held(&mut self, now: Timestamp) -> Result<Vec<HeldId>, ExpireHeldError> {
        let mut expired: Vec<HeldItem> = self
            .held
            .iter()
            .filter(|item| item.expires_at <= now)
            .cloned()
            .collect();
        expired.sort_by_key(|item| (item.arrived_at, item.id));
        let mut resolved = Vec::with_capacity(expired.len());
        for item in expired {
            let action = if self.index.get(item.task_id).is_some() {
                HeldResolution::Defer
            } else {
                HeldResolution::Dismiss
            };
            match self.resolve_held(item.id, action, now) {
                Ok(_) => resolved.push(item.id),
                Err(error) => return Err(ExpireHeldError { resolved, error }),
            }
        }
        Ok(resolved)
    }

    /// Builds a swap preview for `task` from the current index.
    fn swap_preview(
        &self,
        task: &Task,
        today: LocalDate,
        now: Timestamp,
        zone: &jiff::tz::TimeZone,
    ) -> Option<SwapPreview> {
        let blocks: Vec<Block> = self.blocks(today).into_iter().cloned().collect();
        let planned: Vec<Task> = self
            .index
            .query(&all_tasks_query(now))
            .into_iter()
            .filter(|candidate| !candidate.is_terminal() && candidate.block_id.is_some())
            .cloned()
            .collect();
        let idle_days = self.project_idle_days(today);
        let minute = held::minute_of_day(now, zone);
        held::swap_preview(task, &blocks, &planned, minute, today, now, &idle_days)
    }

    /// Builds the planner's proposal for `date` from the current state.
    ///
    /// Only active tasks that have no block and are not snoozed into the
    /// future are candidates. Inbox and waiting tasks are never proposed.
    /// Blocks start with the minutes already committed by planned tasks, so the
    /// proposal never overfills a partially planned block.
    ///
    /// Project starvation is measured from the most recent block for the
    /// task's project on or before `date`. A project that has never had a block
    /// receives no starvation bonus.
    #[must_use]
    pub fn proposal(&self, date: LocalDate) -> DayProposal {
        let now = self.now();
        let candidates = self.planning_candidates(now);
        let idle_days = self.project_idle_days(date);
        let used_min = self.planned_minutes();
        planner::propose(&candidates, &self.blocks, date, now, &idle_days, &used_min)
    }

    /// Returns the calendar preferences.
    #[must_use]
    pub const fn calendar_prefs(&self) -> &CalendarPrefs {
        &self.calendar_prefs
    }

    /// Returns the number of started active tasks and the configured cap.
    #[must_use]
    pub fn wip(&self) -> (u32, WipCap) {
        (self.started_count(), self.cap)
    }

    /// Replaces the project and section lists the capture resolver reads from.
    ///
    /// The controller is normally seeded through [`Controller::new`]; this
    /// exists so a reloaded vault can refresh the resolver without replaying
    /// commands. Persons are tracked by [`Command::CreatePerson`] here, but a
    /// whole-vault reload still needs a new controller.
    pub fn set_resolver_source(&mut self, projects: Vec<Project>, sections: Vec<Section>) {
        self.projects = projects;
        self.sections = sections;
    }

    /// Returns the current instant from the injected clock.
    #[must_use]
    pub fn now(&self) -> Timestamp {
        self.clock.now_utc()
    }

    /// Returns the current local civil date from the injected clock.
    #[must_use]
    pub fn today(&self) -> LocalDate {
        self.clock.today()
    }

    /// Returns the current local minute, counted from local midnight.
    ///
    /// The date and timezone come from the same clock sample, so a view can
    /// find the block containing "now" without reading the system timezone.
    #[must_use]
    pub fn local_minute_of_day(&self) -> u16 {
        let now = self.now();
        let (_, zone) = self.clock.local_calendar(now);
        held::minute_of_day(now, &zone)
    }

    /// Returns the instant at `minute` local time on `date`, if representable.
    ///
    /// Used by a cached view to schedule one wake at the next block boundary
    /// without re-reading the clock's timezone every tick.
    #[must_use]
    pub fn local_instant_at(&self, date: LocalDate, minute: u16) -> Option<Timestamp> {
        let now = self.now();
        let (_, zone) = self.clock.local_calendar(now);
        let minute = minute.min(1439);
        let hour = i8::try_from(minute / 60).ok()?;
        let minute = i8::try_from(minute % 60).ok()?;
        date.at(hour, minute, 0, 0)
            .to_zoned_datetime(zone)
            .ok()
            .map(|zoned| zoned.timestamp())
    }

    /// Returns `at` as a civil date and time in the clock's local zone.
    #[must_use]
    pub fn local_datetime(&self, at: Timestamp) -> jiff::civil::DateTime {
        let (_, zone) = self.clock.local_calendar(at);
        at.to_zoned_datetime(zone).datetime()
    }

    /// Returns whether an entry can be undone.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.undo.iter().any(|entry| !entry.undone)
    }

    /// Returns whether an undone entry can be redone.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.undo.iter().any(|entry| entry.undone)
    }

    /// Undoes the newest journal entry.
    ///
    /// The inverse operations, the journal flag, and one [`EventKind::Undone`]
    /// event are committed in one write. In-memory state changes only after
    /// that write succeeds, so a failure leaves every row and the redo side
    /// exactly as they were.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::NothingToUndo`] when the undo side is empty, and
    /// [`DomainError::Persistence`] when the sink rejects the batch.
    pub fn undo(&mut self) -> Result<UndoOutcome, DomainError> {
        let entry = self
            .undo
            .iter()
            .find(|entry| !entry.undone)
            .cloned()
            .ok_or(DomainError::NothingToUndo)?;
        self.apply_journal(entry, true)
    }

    /// Redoes the oldest undone journal entry.
    ///
    /// Redo is the exact mirror of undo. When commands A, B, and C were
    /// recorded in that order, undo applies C, then B, then A; redo applies A,
    /// then B, then C, restoring command order. The oldest undone entry
    /// therefore comes next. The forward operations, the journal flag, and one
    /// [`EventKind::Redone`] event commit together before memory changes.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::NothingToRedo`] when the redo side is empty, and
    /// [`DomainError::Persistence`] when the sink rejects the batch.
    pub fn redo(&mut self) -> Result<UndoOutcome, DomainError> {
        // Undo ran C then B then A, so redo must restart at A: the oldest
        // undone entry comes next, which restores command order.
        let entry = self
            .undo
            .iter()
            .filter(|entry| entry.undone)
            .min_by_key(|entry| entry.seq)
            .cloned()
            .ok_or(DomainError::NothingToRedo)?;
        self.apply_journal(entry, false)
    }

    /// Refuses a restore that would put an active project back under a name
    /// another active project now holds. Nothing has been written yet, so the
    /// entry stays on its stack and memory and the journal are untouched.
    ///
    /// The same rule covers people and the sections of one project: a restore
    /// that would collide with a name taken since is refused.
    fn check_restore_names(&self, ops: &[UndoOp]) -> Result<(), DomainError> {
        for op in ops {
            match op {
                UndoOp::RestoreProject(project) if !project.is_archived() => {
                    let folded = project.name.to_lowercase();
                    if self.projects.iter().any(|other| {
                        other.id != project.id
                            && !other.is_archived()
                            && other.name.to_lowercase() == folded
                    }) {
                        return Err(DomainError::ProjectNameTaken {
                            name: project.name.clone(),
                        });
                    }
                }
                UndoOp::RestorePerson(person) => {
                    let folded = person.name.to_lowercase();
                    if self
                        .persons
                        .iter()
                        .any(|other| other.id != person.id && other.name.to_lowercase() == folded)
                    {
                        return Err(DomainError::PersonNameTaken {
                            name: person.name.clone(),
                        });
                    }
                }
                UndoOp::RestoreSection { section, .. } => {
                    let folded = section.name.to_lowercase();
                    if self.sections.iter().any(|other| {
                        other.id != section.id
                            && other.project_id == section.project_id
                            && other.name.to_lowercase() == folded
                    }) {
                        return Err(DomainError::SectionNameTaken {
                            name: section.name.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Applies one journal entry in the requested direction.
    ///
    /// Once the row batch and the journal flag commit, the day is normalised:
    /// [`Controller::rollover`] clears a plan restored for a past date and
    /// [`Controller::expire_held`] resolves a held row restored after its
    /// expiry. Both are automatic and unjournaled, so an undo never leaves a
    /// task stranded in an old block or an expired held row behind.
    fn apply_journal(
        &mut self,
        entry: UndoEntry,
        undone: bool,
    ) -> Result<UndoOutcome, DomainError> {
        let now = self.now();
        let mut ops = if undone {
            entry.undo_ops.clone()
        } else {
            entry.redo_ops.clone()
        };
        Self::normalize_restore_tasks(&mut ops);
        self.check_restore_names(&ops)?;
        let kind = if undone {
            EventKind::Undone
        } else {
            EventKind::Redone
        };
        let event = audit_event(
            None,
            kind,
            now,
            None,
            Some(serde_json::json!({
                "entry_id": entry.id.to_string(),
                "label": entry.label,
                "undone": undone,
            })),
        );
        // Undo is a row-restore operation: a block name or full lane has no
        // meaning to the caller here, so every sink failure stays Persistence.
        self.sink
            .apply_undo(entry.id, undone, &ops, &event)
            .map_err(DomainError::Persistence)?;
        self.apply_memory_ops(&ops);
        if let Some(slot) = self
            .undo
            .iter_mut()
            .find(|candidate| candidate.id == entry.id)
        {
            slot.undone = undone;
        }
        self.normalize_after_journal(now);
        Ok(UndoOutcome {
            label: entry.label,
            undone,
        })
    }

    /// Applies the automatic day rules after an undo or redo commits.
    ///
    /// This is deliberately best-effort: the journal entry and its rows have
    /// already been written, so a rollover or expiry failure must not turn a
    /// successful undo into an error. The failure is reported on stderr and the
    /// next wake tick retries the same automatic work.
    fn normalize_after_journal(&mut self, now: Timestamp) {
        let today = self.clock.local_calendar(now).0;
        if let Err(error) = self.rollover(today) {
            eprintln!("tally: could not roll over after undo: {error}");
        }
        if let Err(error) = self.expire_held(now) {
            eprintln!("tally: could not expire held items after undo: {error}");
        }
    }

    /// Writes every `RestorePerson` and `RestoreSection` row into memory.
    fn restore_people_and_sections(&mut self, ops: &[UndoOp]) {
        for op in ops {
            match op {
                UndoOp::RestorePerson(person) => {
                    if let Some(slot) = self.persons.iter_mut().find(|other| other.id == person.id)
                    {
                        *slot = person.as_ref().clone();
                    } else {
                        self.persons.push(person.as_ref().clone());
                    }
                }
                UndoOp::RestoreSection { section, icon } => {
                    if let Some(slot) = self
                        .sections
                        .iter_mut()
                        .find(|other| other.id == section.id)
                    {
                        *slot = section.as_ref().clone();
                    } else {
                        self.sections.push(section.as_ref().clone());
                    }
                    if let Some(icon) = icon {
                        self.section_icons.insert(section.id, icon.clone());
                    } else {
                        self.section_icons.remove(&section.id);
                    }
                }
                _ => {}
            }
        }
    }

    /// Applies every `DeletePerson` and `DeleteSection` to memory. A deleted
    /// section leaves no task or block naming it, as the store's delete does.
    fn delete_people_and_sections(&mut self, ops: &[UndoOp]) {
        for op in ops {
            match op {
                UndoOp::DeletePerson(id) => self.persons.retain(|person| person.id != *id),
                UndoOp::DeleteSection(id) => self.forget_section(*id),
                _ => {}
            }
        }
    }

    /// Removes a section from memory and clears it from every task and block.
    fn forget_section(&mut self, id: SectionId) {
        self.sections.retain(|section| section.id != id);
        self.section_icons.remove(&id);
        for block in &mut self.blocks {
            if block.section_id == Some(id) {
                block.section_id = None;
            }
        }
        let now = self.now();
        let named: Vec<Task> = self
            .index
            .query(&all_tasks_query(now))
            .into_iter()
            .filter(|task| task.section_id == Some(id))
            .cloned()
            .collect();
        for mut task in named {
            task.section_id = None;
            self.index.upsert(task);
        }
    }

    /// Writes every `RestoreProject` row into the in-memory project list.
    fn restore_projects(&mut self, ops: &[UndoOp]) {
        for op in ops {
            if let UndoOp::RestoreProject(project) = op {
                if let Some(slot) = self
                    .projects
                    .iter_mut()
                    .find(|other| other.id == project.id)
                {
                    *slot = project.as_ref().clone();
                } else {
                    self.projects.push(project.as_ref().clone());
                }
            }
        }
    }

    /// Applies journal operations to the in-memory state.
    ///
    /// The order mirrors the store's phases. Only the memory that a command can
    /// read is touched: the task index, blocks, the held lane, and the WIP cap.
    #[allow(
        clippy::too_many_lines,
        reason = "one pass per operation kind mirrors the store's phases"
    )]
    fn apply_memory_ops(&mut self, ops: &[UndoOp]) {
        self.restore_projects(ops);
        self.restore_people_and_sections(ops);
        for op in ops {
            if let UndoOp::RestoreBlock(block) = op {
                if let Some(slot) = self.blocks.iter_mut().find(|other| other.id == block.id) {
                    *slot = block.clone();
                } else {
                    self.blocks.push(block.clone());
                }
            }
        }
        for op in ops {
            if let UndoOp::RestoreTask(task) = op {
                self.index.upsert(task.as_ref().clone());
            }
        }
        for op in ops {
            if let UndoOp::DeleteBlock(id) = op {
                self.blocks.retain(|block| block.id != *id);
            }
        }
        for op in ops {
            if let UndoOp::DeleteTask(id) = op {
                self.index.remove(*id);
                self.held.retain(|item| item.task_id != *id);
            }
        }
        for op in ops {
            if let UndoOp::RestoreHeld(item) = op {
                if let Some(slot) = self.held.iter_mut().find(|other| other.id == item.id) {
                    *slot = item.clone();
                } else {
                    self.held.push(item.clone());
                }
            }
        }
        for op in ops {
            if let UndoOp::DeleteHeld(id) = op {
                self.held.retain(|item| item.id != *id);
            }
        }
        self.delete_people_and_sections(ops);
        for op in ops {
            if let UndoOp::RestoreFolder(folder) = op {
                if let Some(slot) = self.folders.iter_mut().find(|other| other.id == folder.id) {
                    *slot = folder.as_ref().clone();
                } else {
                    self.folders.push(folder.as_ref().clone());
                }
            }
        }
        self.folders
            .sort_by_key(|folder| (folder.position, folder.id));
        for op in ops {
            if let UndoOp::SetProjectFolder { project, folder } = op {
                self.project_meta.entry(*project).or_default().folder = *folder;
            }
            if let UndoOp::RestoreTemplate { weekday, blocks } = op
                && let Ok(day) =
                    Weekday::from_monday_one_offset(i8::try_from(*weekday).unwrap_or(1))
            {
                self.store_templates(&[(day, blocks.clone())]);
            }
            if let UndoOp::SetProjectPositions(positions) = op {
                for (project, position) in positions {
                    self.project_meta.entry(*project).or_default().position = *position;
                }
            }
            if let UndoOp::SetIcon { target, icon } = op {
                match target {
                    IconTarget::Folder(id) => {
                        if let Some(folder) = self.folders.iter_mut().find(|f| f.id == *id) {
                            folder.icon.clone_from(icon);
                        }
                    }
                    IconTarget::Project(id) => {
                        self.project_meta
                            .entry(*id)
                            .or_default()
                            .icon
                            .clone_from(icon);
                    }
                    IconTarget::Section(id) => {
                        if let Some(icon) = icon {
                            self.section_icons.insert(*id, icon.clone());
                        } else {
                            self.section_icons.remove(id);
                        }
                    }
                }
            }
        }
        for op in ops {
            if let UndoOp::DeleteFolder(id) = op {
                self.folders.retain(|folder| folder.id != *id);
                for meta in self.project_meta.values_mut() {
                    if meta.folder == Some(*id) {
                        meta.folder = None;
                    }
                }
            }
        }
        self.held.sort_by_key(|item| (item.arrived_at, item.id));
        for op in ops {
            if let UndoOp::RestoreSetting { key, value } = op
                && key == wip::settings_key()
            {
                self.cap = wip::parse_stored_cap(value.as_deref());
                self.cap_persisted = value.is_some();
            }
        }
    }

    /// Normalizes legacy waiting snapshots before any restore is applied.
    fn normalize_restore_tasks(ops: &mut [UndoOp]) {
        for op in ops {
            if let UndoOp::RestoreTask(task) = op {
                task.normalize_legacy_waiting();
            }
        }
    }

    /// Captures the mutable state an undo entry compares before and after.
    fn journal_snapshot(&self, now: Timestamp) -> JournalSnapshot {
        let tasks = self
            .index
            .query(&all_tasks_query(now))
            .into_iter()
            .map(|task| (task.id, task.clone()))
            .collect();
        JournalSnapshot {
            tasks,
            blocks: self.blocks.clone(),
            held: self.held.clone(),
            cap: self.cap,
            cap_persisted: self.cap_persisted,
        }
    }

    /// Records one journal entry when `before` differs from the current state.
    ///
    /// A successful command always invalidates redo, even when it changed no
    /// journalled row (creating or archiving an entity); the redo side is
    /// cleared without adding an entry. A failed command with no effect leaves
    /// redo alone.
    fn record_undo(
        &mut self,
        label: &'static str,
        now: Timestamp,
        before: &JournalSnapshot,
        succeeded: bool,
    ) {
        let after = self.journal_snapshot(now);
        let (mut undo_ops, mut redo_ops) = journal_ops(before, &after);
        let (pending_undo, pending_redo) = std::mem::take(&mut self.pending_journal);
        undo_ops.extend(pending_undo);
        redo_ops.extend(pending_redo);
        if undo_ops.is_empty() && redo_ops.is_empty() {
            if succeeded {
                self.clear_redo_side(label);
            }
            return;
        }
        let entry = UndoEntry {
            id: UndoId::new(),
            seq: 0,
            at: now,
            label: label.to_owned(),
            undo_ops,
            redo_ops,
            undone: false,
        };
        let stored = match self.sink.push_undo(&entry) {
            Ok(stored) => stored,
            Err(error) => {
                // R16: the command is already durable, so its success must not
                // turn into a failure because the journal write lost a race.
                eprintln!(
                    "tally: command \"{label}\" committed but its undo entry could not be recorded: {error}"
                );
                // The new command still invalidates redo. Clear the in-memory
                // side and make the same cleanup in the store best-effort; if
                // the store also fails, a restart may still expose stale redo.
                self.clear_redo_side(label);
                return;
            }
        };
        // A successful push clears the store's redo side; memory must match.
        self.undo.retain(|candidate| !candidate.undone);
        self.undo.insert(0, stored);
        self.undo.truncate(UNDO_LIMIT);
    }

    /// Records a targeted journal entry for a non-task command.
    ///
    /// Folder and icon commands do not appear in [`JournalSnapshot`], so they
    /// build their inverse operations directly. Recording is best-effort in the
    /// same way as task entries: the command is already durable.
    fn record_entity_undo(
        &mut self,
        label: &'static str,
        undo_ops: Vec<UndoOp>,
        redo_ops: Vec<UndoOp>,
    ) {
        let now = self.now();
        let entry = UndoEntry {
            id: UndoId::new(),
            seq: 0,
            at: now,
            label: label.to_owned(),
            undo_ops,
            redo_ops,
            undone: false,
        };
        let stored = match self.sink.push_undo(&entry) {
            Ok(stored) => stored,
            Err(error) => {
                eprintln!(
                    "tally: command \"{label}\" committed but its undo entry could not be recorded: {error}"
                );
                self.clear_redo_side(label);
                return;
            }
        };
        self.undo.retain(|candidate| !candidate.undone);
        self.undo.insert(0, stored);
        self.undo.truncate(UNDO_LIMIT);
    }

    /// Drops the redo side in memory and best-effort in the store.
    fn clear_redo_side(&mut self, label: &'static str) {
        if let Err(clear_error) = self.sink.clear_redo() {
            eprintln!(
                "tally: command \"{label}\" could not clear the stored redo side: {clear_error}"
            );
        }
        self.undo.retain(|candidate| !candidate.undone);
    }

    /// Clears every plan whose block is missing or dated before `today`.
    ///
    /// A task is stale when its `block_id` names a block that no longer exists
    /// or a block on an earlier date. A plan made for a later date, such as a
    /// next-day defer, survives until that date arrives; when the rollover runs
    /// on the block's own date the plan is kept. Each stale task is unplanned
    /// with one [`EventKind::TaskPlanned`] event carrying its before and after
    /// snapshot, and the index is updated after every write.
    ///
    /// Startup and every local-date change call this before materialising the
    /// new day, so an earlier day's plan never leaks into today's proposal or
    /// WIP calculations. It is safe to call when nothing is stale: no writes
    /// and no events happen then. The caller may repeat the call; a task
    /// already unplanned is not touched.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::Persistence`] when the sink rejects a write. Tasks
    /// cleared before the failure stay cleared in the store and in memory.
    pub fn rollover(&mut self, today: LocalDate) -> Result<Vec<TaskId>, DomainError> {
        let now = self.now();
        let stale: Vec<Task> = self
            .index
            .query(&Query {
                include_snoozed: true,
                ..all_tasks_query(now)
            })
            .into_iter()
            .filter(|task| {
                task.block_id
                    .is_some_and(|block| self.block_date_of(block).is_none_or(|date| date < today))
            })
            .cloned()
            .collect();
        let mut unplanned = Vec::with_capacity(stale.len());
        for task in stale {
            let before = snapshot(&task);
            let mut updated = task.clone();
            updated.plan(None, None, now);
            let event = audit_event(
                Some(task.id),
                EventKind::TaskPlanned,
                now,
                Some(before),
                Some(snapshot(&updated)),
            );
            self.sink.commit_update(&updated, &event)?;
            self.index.upsert(updated);
            unplanned.push(task.id);
        }
        Ok(unplanned)
    }

    /// Offers recurring copies their preferred block on `date`, returning the
    /// ids that were planned.
    ///
    /// A candidate is an active, unplanned, non-held copy with a preferred
    /// block that has not been offered one on `date` yet, due on `date`; on
    /// today an overdue copy is a candidate too, so a missed chore is offered
    /// today's block again. Every candidate gets `date` as its offered marker,
    /// whether or not it is planned, so each copy is offered at most once per
    /// date. A candidate is planned when `date` has a block with the preferred
    /// start minute and kind that admits the task's kind and still has room
    /// for its minutes. A past date plans nothing.
    ///
    /// The writes are not journalled: outside a command they are automatic,
    /// and inside one they belong to that command's entry.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::Persistence`] when the sink rejects a write.
    /// Copies handled before the failure stay as written.
    pub fn plan_recurring(&mut self, date: LocalDate) -> Result<Vec<TaskId>, DomainError> {
        let now = self.now();
        let today = self.clock.local_calendar(now).0;
        if date < today {
            return Ok(Vec::new());
        }
        let mut candidates: Vec<(LocalDate, TaskId)> = self
            .index
            .query(&all_tasks_query(now))
            .into_iter()
            .filter(|task| self.offers_preferred_block(task, date))
            .filter_map(|task| {
                let due = task.due_on?;
                (due == date || (due < date && date == today)).then_some((due, task.id))
            })
            .collect();
        candidates.sort_unstable();
        let mut planned = Vec::new();
        for (_, id) in candidates {
            if self.offer_preferred_block(id, date, now)? {
                planned.push(id);
            }
        }
        Ok(planned)
    }

    /// Returns whether `task` may be offered its preferred block on `date`:
    /// active, unplanned, not held, with a preferred block not yet offered on
    /// `date`.
    fn offers_preferred_block(&self, task: &Task, date: LocalDate) -> bool {
        task.state == State::Active
            && task.pref_block.is_some()
            && task.block_id.is_none()
            && task.pref_block_offered_on != Some(date)
            && !self.is_held(task.id)
    }

    /// Marks `id` as offered on `date` and plans it into its preferred block
    /// there when that block exists and can take it. Returns whether it was
    /// planned. The caller has checked [`Self::offers_preferred_block`].
    fn offer_preferred_block(
        &mut self,
        id: TaskId,
        date: LocalDate,
        now: Timestamp,
    ) -> Result<bool, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Ok(false);
        };
        let target = match self.preferred_block_fit(&task, date) {
            Some(PreferredBlockFit::Takes(block)) => Some(block),
            Some(_) => None,
            None => return Ok(false),
        };
        let before = snapshot(&task);
        let mut updated = task;
        updated.pref_block_offered_on = Some(date);
        let kind = if let Some(block) = target {
            let order = self.next_order(block, now, &[id]);
            updated.plan(Some(block), Some(order), now);
            EventKind::TaskPlanned
        } else {
            updated.updated_at = now;
            EventKind::TaskEdited
        };
        let event = audit_event(Some(id), kind, now, Some(before), Some(snapshot(&updated)));
        self.sink.commit_update(&updated, &event)?;
        self.index.upsert(updated);
        Ok(target.is_some())
    }

    /// Returns whether `task`'s preferred block on `date` can take it, or
    /// `None` when the task has no preferred block.
    ///
    /// The block is the one starting at the preferred minute, preferring one
    /// of the preferred kind when several start there. A block of the
    /// preferred kind that [`planner::task_fits`] refuses says so first, since
    /// that holds on every day; then, on today, a block that ends at or before
    /// the current local minute has ended. Otherwise it takes the task when
    /// its planned minutes plus the task's estimate fit its length.
    #[must_use]
    pub fn preferred_block_fit(&self, task: &Task, date: LocalDate) -> Option<PreferredBlockFit> {
        let pref = task.pref_block?;
        let blocks = self.blocks(date);
        let at_start = || {
            blocks
                .iter()
                .filter(|block| block.start_min == pref.start_min)
        };
        let Some(block) = at_start()
            .find(|block| block.kind == pref.kind)
            .or_else(|| at_start().next())
        else {
            return Some(PreferredBlockFit::Missing);
        };
        if block.kind != pref.kind {
            return Some(PreferredBlockFit::OtherKind(block.kind));
        }
        if !planner::task_fits(task, block) {
            return Some(PreferredBlockFit::Refuses);
        }
        let now = self.now();
        let (today, zone) = self.clock.local_calendar(now);
        if date == today && block.end_min <= held::minute_of_day(now, &zone) {
            return Some(PreferredBlockFit::Ended);
        }
        let minutes = task
            .estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min());
        if self.block_used_min(block.id).saturating_add(minutes) > block.duration_min() {
            return Some(PreferredBlockFit::Full);
        }
        Some(PreferredBlockFit::Takes(block.id))
    }

    /// Applies the auto-hold rule once to each recurring copy that has fallen
    /// due, returning the ids it held.
    ///
    /// An upcoming copy is never held, and nothing re-checks it when its due
    /// date arrives, so startup and every date change call this after
    /// [`Self::plan_recurring`]. A candidate is a recurring task due on or
    /// before today that is unplanned, not snoozed, not already held, and not
    /// yet checked. Each candidate is marked checked today
    /// ([`Task::due_hold_checked_on`]) and then held when [`should_hold`] says
    /// so, exactly as after a command; a full lane or a rejected held write
    /// leaves it out. A checked copy is never checked again, so a dismissed
    /// copy stays dismissed across launches and midnights. A day without
    /// blocks holds nothing, so it checks nothing either.
    ///
    /// The writes are not journalled: they are automatic, like the offer.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::Persistence`] when the sink rejects a marker
    /// write. Copies handled before the failure stay as written.
    pub fn hold_due_recurring(&mut self) -> Result<Vec<TaskId>, DomainError> {
        let now = self.now();
        let today = self.clock.local_calendar(now).0;
        if self.blocks(today).is_empty() {
            return Ok(Vec::new());
        }
        let mut due: Vec<(LocalDate, TaskId)> = self
            .index
            .query(&all_tasks_query(now))
            .into_iter()
            .filter(|task| {
                task.recurrence.is_some()
                    && task.block_id.is_none()
                    && task.due_hold_checked_on.is_none()
                    && task.snooze_until.is_none_or(|until| until <= now)
                    && !self.is_held(task.id)
            })
            .filter_map(|task| {
                let due = task.due_on.filter(|due| *due <= today)?;
                Some((due, task.id))
            })
            .collect();
        due.sort_unstable();
        let mut held = Vec::new();
        for (_, id) in due {
            let Some(task) = self.index.get(id).cloned() else {
                continue;
            };
            let before = snapshot(&task);
            let mut updated = task;
            updated.due_hold_checked_on = Some(today);
            updated.updated_at = now;
            let event = audit_event(
                Some(id),
                EventKind::TaskEdited,
                now,
                Some(before),
                Some(snapshot(&updated)),
            );
            self.sink.commit_update(&updated, &event)?;
            self.index.upsert(updated);
            self.maybe_auto_hold(id, now);
            if self.is_held(id) {
                held.push(id);
            }
        }
        Ok(held)
    }

    /// Test-only write access to the sink.
    #[cfg(test)]
    pub(crate) const fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }

    fn started_count(&self) -> u32 {
        wip::started_count(self.index.query(&all_tasks_query(self.now())))
    }

    /// Returns held rows whose task still exists and is not terminal.
    fn live_held(&self) -> impl Iterator<Item = &HeldItem> + '_ {
        self.held.iter().filter(|item| {
            self.index
                .get(item.task_id)
                .is_some_and(|task| !task.is_terminal())
        })
    }

    /// Returns the held row for `id`, if any.
    fn held_for_task(&self, id: TaskId) -> Option<HeldId> {
        self.held
            .iter()
            .find(|item| item.task_id == id)
            .map(|item| item.id)
    }

    /// Returns whether `id` currently has a held row.
    fn is_held(&self, id: TaskId) -> bool {
        self.held.iter().any(|item| item.task_id == id)
    }

    /// Returns the tasks the planner may place: active, unplanned, visible, and
    /// not waiting in the held lane.
    fn planning_candidates(&self, now: Timestamp) -> Vec<&Task> {
        let query = Query {
            states: vec![State::Active],
            today: Some(self.today()),
            ..Query::new(now)
        };
        self.index
            .query(&query)
            .into_iter()
            .filter(|task| task.block_id.is_none() && !self.is_held(task.id))
            .collect()
    }

    /// Returns the minutes already committed to each block by planned tasks.
    fn planned_minutes(&self) -> HashMap<BlockId, u16> {
        let mut used: HashMap<BlockId, u16> = HashMap::new();
        for task in self.index.query(&all_tasks_query(self.now())) {
            if task.is_terminal() {
                continue;
            }
            let Some(block_id) = task.block_id else {
                continue;
            };
            let minutes = task
                .estimate_min
                .unwrap_or_else(|| task.kind.default_estimate_min());
            let entry = used.entry(block_id).or_insert(0);
            *entry = entry.saturating_add(minutes);
        }
        used
    }

    /// Returns whole days since each project last had a block on or before
    /// `date`, for every project that has at least one such block.
    ///
    /// A project that has never had a block is absent from the map and receives
    /// no starvation bonus.
    fn project_idle_days(&self, date: LocalDate) -> HashMap<ProjectId, u32> {
        let mut latest: HashMap<ProjectId, LocalDate> = HashMap::new();
        for block in &self.blocks {
            let Some(project) = block.project_id else {
                continue;
            };
            if block.date > date {
                continue;
            }
            latest
                .entry(project)
                .and_modify(|current| *current = (*current).max(block.date))
                .or_insert(block.date);
        }
        latest
            .into_iter()
            .map(|(project, last)| {
                let days = (date - last).get_days().max(0);
                (project, u32::try_from(days).unwrap_or(0))
            })
            .collect()
    }

    /// Builds the assignments and orders for one day's proposal.
    ///
    /// Tasks already planned into a block keep their slots and minutes. If a
    /// proposal item no longer fits after recomputation, the plan is stale and
    /// nothing is written.
    fn plan_assignments(
        &self,
        date: LocalDate,
    ) -> Result<Vec<(TaskId, BlockId, u16)>, DomainError> {
        let proposal = self.proposal(date);
        let mut assignments = Vec::new();
        for block in &proposal.blocks {
            assignments.extend(self.assignments_for(block)?);
        }
        Ok(assignments)
    }

    /// Returns the proposal items in `block` ordered after any tasks already
    /// planned into it.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::PlanStale`] when the proposal items no longer fit
    /// the block's remaining capacity.
    fn assignments_for(
        &self,
        block: &crate::planner::BlockProposal,
    ) -> Result<Vec<(TaskId, BlockId, u16)>, DomainError> {
        let mut used_min: u16 = 0;
        let mut next_order: u16 = 0;
        for task in self.index.query(&all_tasks_query(self.now())) {
            if task.is_terminal() || task.block_id != Some(block.block_id) {
                continue;
            }
            let minutes = task
                .estimate_min
                .unwrap_or_else(|| task.kind.default_estimate_min());
            used_min = used_min.saturating_add(minutes);
            if let Some(order) = task.planned_order {
                next_order = next_order.max(order.saturating_add(1));
            }
        }
        let proposed_min = block
            .items
            .iter()
            .try_fold(0_u16, |total, item| total.checked_add(item.minutes))
            .ok_or(DomainError::PlanStale)?;
        let total = used_min
            .checked_add(proposed_min)
            .ok_or(DomainError::PlanStale)?;
        if total > block.capacity_min {
            return Err(DomainError::PlanStale);
        }
        let mut assignments = Vec::with_capacity(block.items.len());
        for item in &block.items {
            assignments.push((item.task_id, block.block_id, next_order));
            next_order = next_order.saturating_add(1);
        }
        Ok(assignments)
    }

    /// Writes every assignment and the plan event in one sink call, then
    /// updates the index.
    fn commit_plan(
        &mut self,
        date: LocalDate,
        assignments: &[(TaskId, BlockId, u16)],
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        // A held task is never planned. The candidate set already excludes the
        // lane; this filter is the last line of defence for direct callers.
        let assignments: Vec<(TaskId, BlockId, u16)> = assignments
            .iter()
            .copied()
            .filter(|(task_id, _, _)| !self.is_held(*task_id))
            .collect();
        if assignments.is_empty() {
            return Ok(Change::PlanAccepted(date));
        }
        let items: Vec<Value> = assignments
            .iter()
            .map(|(task, block, order)| {
                serde_json::json!({
                    "task_id": task.to_string(),
                    "block_id": block.to_string(),
                    "planned_order": order,
                })
            })
            .collect();
        let event = entity_event(
            EventKind::PlanAccepted,
            now,
            None,
            Some(serde_json::json!({
                "date": date.to_string(),
                "assignments": items,
            })),
        );
        self.sink
            .commit_plan(&assignments, &event)
            .map_err(block_failure)?;
        for (task_id, block_id, order) in &assignments {
            if let Some(mut task) = self.index.get(*task_id).cloned() {
                task.plan(Some(*block_id), Some(*order), now);
                self.index.upsert(task);
            }
        }
        Ok(Change::PlanAccepted(date))
    }

    fn accept_plan(&mut self, date: LocalDate, now: Timestamp) -> Result<Change, DomainError> {
        let assignments = self.plan_assignments(date)?;
        self.commit_plan(date, &assignments, now)
    }

    fn accept_block(&mut self, block_id: BlockId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(block) = self.blocks.iter().find(|block| block.id == block_id) else {
            return Err(DomainError::BlockNotFound(block_id));
        };
        let date = block.date;
        let proposal = self.proposal(date);
        let assignments = match proposal
            .blocks
            .iter()
            .find(|candidate| candidate.block_id == block_id)
        {
            Some(candidate) => self.assignments_for(candidate)?,
            None => Vec::new(),
        };
        self.commit_plan(date, &assignments, now)
    }

    /// Plans `id` into a block on `date` (the planner's next-fit, so kind,
    /// flexibility and room all count). Free room comes first: a block whose
    /// accepted work and proposal still leave space. Only when no block has
    /// such room does it take the first block with room for accepted work,
    /// which re-flows the proposal there. On today the clock applies: a block
    /// that is already over is skipped.
    fn place_task(
        &mut self,
        id: TaskId,
        date: LocalDate,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        if task.is_terminal() || task.state == State::Waiting || self.is_held(id) {
            return Err(DomainError::NotPlaceable);
        }
        let (today, zone) = self.clock.local_calendar(now);
        if date < today {
            return Err(DomainError::PlacePastDay);
        }
        let after_min = (date == today).then(|| held::minute_of_day(now, &zone));
        let minutes = task
            .estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min());
        // The task's own minutes leave its current block before the fit.
        let mut accepted = self.planned_minutes();
        if let Some(current) = task.block_id
            && let Some(used) = accepted.get_mut(&current)
        {
            *used = used.saturating_sub(minutes);
        }
        let mut with_proposal = accepted.clone();
        for block in self.proposal(date).blocks {
            let proposed: u16 = block
                .items
                .iter()
                .filter(|item| item.task_id != id)
                .map(|item| item.minutes)
                .fold(0, u16::saturating_add);
            let entry = with_proposal.entry(block.block_id).or_insert(0);
            *entry = entry.saturating_add(proposed);
        }
        let fit = planner::next_fit(&self.blocks, &task, date, &with_proposal, after_min)
            .or_else(|| planner::next_fit(&self.blocks, &task, date, &accepted, after_min));
        let Some((block, _)) = fit else {
            return Err(DomainError::NoRoom);
        };
        let order = self.next_order(block, now, &[id]);
        self.commit_plan(date, &[(id, block, order)], now)?;
        Ok(Change::TaskPlanned(id))
    }

    /// Plans `id` into the chosen `block`. The same rules as the planner's
    /// fit, minus the choice: the kind must suit a committed block and the
    /// accepted work must leave room. An inbox task is accepted on the way
    /// (one write, one undo), and a task moves out of any block it was in.
    fn plan_into(
        &mut self,
        id: TaskId,
        block_id: BlockId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        if task.is_terminal() || task.state == State::Waiting || self.is_held(id) {
            return Err(DomainError::NotPlaceable);
        }
        let Some(block) = self.block(block_id).cloned() else {
            return Err(DomainError::BlockNotFound(block_id));
        };
        if block.date < self.clock.local_calendar(now).0 {
            return Err(DomainError::PlacePastDay);
        }
        if task.block_id == Some(block_id) && task.state != State::Inbox {
            return Ok(Change::TaskPlanned(id));
        }
        if !planner::task_fits(&task, &block) {
            return Err(DomainError::BlockWrongKind);
        }
        let minutes = task
            .estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min());
        let mut used = self.block_used_min(block_id);
        if task.block_id == Some(block_id) {
            used = used.saturating_sub(minutes);
        }
        if used.saturating_add(minutes) > block.duration_min() {
            return Err(DomainError::BlockFull);
        }
        let order = self.next_order(block_id, now, &[id]);
        let before = snapshot(&task);
        let mut updated = task;
        if updated.state == State::Inbox {
            updated.state = State::Active;
            updated.activated_at.get_or_insert(now);
        }
        updated.plan(Some(block_id), Some(order), now);
        let event = audit_event(
            Some(id),
            EventKind::TaskPlanned,
            now,
            Some(before),
            Some(snapshot(&updated)),
        );
        self.sink.commit_update(&updated, &event)?;
        self.index.upsert(updated);
        Ok(Change::TaskPlanned(id))
    }

    fn unplan_task(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if current.block_id.is_none() && current.planned_order.is_none() {
            return Ok(Change::TaskPlanned(id));
        }
        let before = snapshot(current);
        let mut updated = current.clone();
        updated.plan(None, None, now);
        let event = audit_event(
            Some(id),
            EventKind::TaskPlanned,
            now,
            Some(before),
            Some(snapshot(&updated)),
        );
        self.sink.commit_update(&updated, &event)?;
        self.index.upsert(updated);
        Ok(Change::TaskPlanned(id))
    }

    fn create_block(&mut self, new: NewBlock, now: Timestamp) -> Result<Change, DomainError> {
        let NewBlock {
            date,
            start_min,
            end_min,
            kind,
            flexibility,
            project,
            section,
        } = new;
        let mut block = Block::new(date, start_min, end_min, kind, flexibility, now)?;
        if let Some(section_id) = section {
            let Some(found) = self
                .sections
                .iter()
                .find(|candidate| candidate.id == section_id)
            else {
                return Err(DomainError::SectionNotFound(section_id));
            };
            let owner = found.project_id;
            self.require_active_project(owner)?;
            if project != Some(owner) {
                return Err(DomainError::SectionProjectMismatch);
            }
        }
        if let Some(project_id) = project {
            self.require_active_project(project_id)?;
        }
        block.project_id = project;
        block.section_id = section;
        let event = entity_event(
            EventKind::BlockCreated,
            now,
            None,
            Some(entity_snapshot(&block)),
        );
        self.sink
            .commit_block(&block, &event)
            .map_err(block_failure)?;
        let id = block.id;
        self.blocks.push(block);
        Ok(Change::BlockCreated(id))
    }

    fn move_block(
        &mut self,
        id: BlockId,
        start_min: u16,
        end_min: u16,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let mut moved = current.clone();
        moved.set_times(start_min, end_min)?;
        let committed = self.planned_minutes().get(&id).copied().unwrap_or(0);
        if moved.duration_min() < committed {
            return Err(DomainError::BlockTooSmall);
        }
        let event = entity_event(
            EventKind::BlockMoved,
            now,
            Some(before),
            Some(entity_snapshot(&moved)),
        );
        self.sink
            .commit_block(&moved, &event)
            .map_err(block_failure)?;
        if let Some(slot) = self.blocks.iter_mut().find(|block| block.id == id) {
            *slot = moved;
        }
        Ok(Change::BlockMoved(id))
    }

    /// [`Command::EditBlock`]: times, kind and flexibility in one write. The
    /// block must keep room for its planned minutes and still fit their kind.
    fn edit_block(
        &mut self,
        id: BlockId,
        start_min: u16,
        end_min: u16,
        kind: BlockKind,
        flexibility: Flexibility,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let mut edited = current.clone();
        edited.set_times(start_min, end_min)?;
        edited.kind = kind;
        edited.flexibility = flexibility;
        if edited == *current {
            return Ok(Change::BlockChanged(id));
        }
        if self
            .blocks
            .iter()
            .any(|other| other.id != id && crate::day::blocks_overlap(&edited, other))
        {
            return Err(DomainError::BlocksOverlap);
        }
        let committed = self.planned_minutes().get(&id).copied().unwrap_or(0);
        if edited.duration_min() < committed {
            return Err(DomainError::BlockTooSmall);
        }
        if self
            .tasks_in_block(id)
            .into_iter()
            .any(|task| !planner::task_fits(task, &edited))
        {
            return Err(DomainError::BlockKindMismatch);
        }
        let event = entity_event(
            EventKind::BlockChanged,
            now,
            Some(before),
            Some(entity_snapshot(&edited)),
        );
        self.sink
            .commit_block(&edited, &event)
            .map_err(block_failure)?;
        if let Some(slot) = self.blocks.iter_mut().find(|block| block.id == id) {
            *slot = edited;
        }
        Ok(Change::BlockChanged(id))
    }

    /// [`Command::SetTemplate`]: validates the blocks once, replaces each
    /// weekday's template in one write, and journals the old templates.
    fn set_template(
        &mut self,
        weekdays: &[Weekday],
        mut blocks: Vec<TemplateBlock>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if blocks.is_empty() {
            return Err(DomainError::EmptyTemplate);
        }
        blocks.sort_by_key(|block| (block.start_min, block.end_min));
        for block in &blocks {
            if block.start_min >= block.end_min || block.end_min > crate::day::END_OF_DAY {
                return Err(DomainError::InvalidBlockTime);
            }
        }
        if blocks
            .windows(2)
            .any(|pair| matches!(pair, [earlier, later] if later.start_min < earlier.end_min))
        {
            return Err(DomainError::BlocksOverlap);
        }
        for (position, block) in blocks.iter_mut().enumerate() {
            block.position = u16::try_from(position).unwrap_or(u16::MAX);
        }
        let mut weekdays = weekdays.to_vec();
        weekdays.sort_by_key(|day| day.to_monday_one_offset());
        weekdays.dedup();
        let previous: Vec<(Weekday, Vec<TemplateBlock>)> = weekdays
            .iter()
            .map(|day| {
                (
                    *day,
                    self.template(*day).map_or_else(Vec::new, <[_]>::to_vec),
                )
            })
            .collect();
        let next: Vec<(Weekday, Vec<TemplateBlock>)> =
            weekdays.iter().map(|day| (*day, blocks.clone())).collect();
        if previous == next {
            return Ok(Change::TemplateChanged);
        }
        let event = entity_event(
            EventKind::TemplateChanged,
            now,
            Some(template_snapshot(&previous)),
            Some(template_snapshot(&next)),
        );
        self.sink.replace_templates(&next, &event)?;
        self.store_templates(&next);
        self.record_entity_undo(
            "save day template",
            previous.into_iter().map(template_op).collect(),
            next.into_iter().map(template_op).collect(),
        );
        Ok(Change::TemplateChanged)
    }

    /// Replaces the in-memory templates of the given weekdays.
    fn store_templates(&mut self, templates: &[(Weekday, Vec<TemplateBlock>)]) {
        for (weekday, blocks) in templates {
            if let Some(slot) = self.templates.iter_mut().find(|(day, _)| day == weekday) {
                slot.1.clone_from(blocks);
            } else {
                self.templates.push((*weekday, blocks.clone()));
            }
        }
    }

    /// Changes the selected block's kind, writing one [`EventKind::BlockChanged`].
    ///
    /// A block that already holds planned work cannot change to a kind that
    /// would exclude it. Flexible blocks accept every kind, so they always
    /// change; this mirrors the capacity rule for resizing.
    fn set_block_kind(
        &mut self,
        id: BlockId,
        kind: BlockKind,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let mut changed = current.clone();
        changed.kind = kind;
        if self
            .tasks_in_block(id)
            .into_iter()
            .any(|task| !planner::task_fits(task, &changed))
        {
            return Err(DomainError::BlockKindMismatch);
        }
        self.update_block(id, now, |block| block.kind = kind)
    }

    /// Changes whether the planner may move `id`, writing one
    /// [`EventKind::BlockChanged`].
    fn set_block_flexibility(
        &mut self,
        id: BlockId,
        flexibility: Flexibility,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        self.update_block(id, now, |block| block.flexibility = flexibility)
    }

    /// Applies `update` to block `id` and commits it with its audit event.
    ///
    /// An update that leaves the block unchanged writes nothing and returns
    /// [`Change::BlockChanged`] without an event.
    fn update_block(
        &mut self,
        id: BlockId,
        now: Timestamp,
        update: impl FnOnce(&mut Block),
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let mut updated = current.clone();
        update(&mut updated);
        if updated == *current {
            return Ok(Change::BlockChanged(id));
        }
        let event = entity_event(
            EventKind::BlockChanged,
            now,
            Some(before),
            Some(entity_snapshot(&updated)),
        );
        self.sink
            .commit_block(&updated, &event)
            .map_err(block_failure)?;
        if let Some(slot) = self.blocks.iter_mut().find(|block| block.id == id) {
            *slot = updated;
        }
        Ok(Change::BlockChanged(id))
    }

    /// Materialises `date`'s stored weekday template when the date has no
    /// blocks yet.
    ///
    /// This is the controller-owned form of
    /// [`Controller::materialise_template`]: the weekday is taken from `date`
    /// and the rows come from the templates seeded in
    /// [`ControllerSeed::templates`], so next-day defer works without the app
    /// supplying a template. A missing or empty template, such as a weekend's,
    /// returns an empty list. Every block is created through
    /// [`Command::CreateBlock`], so it writes one [`EventKind::BlockCreated`],
    /// but the block is not journalled: materialisation is automatic, so it
    /// must not enable undo, evict history, or clear a persisted redo side.
    ///
    /// This is the empty-day path: a date with any block is left alone. Defer
    /// uses [`Controller::materialise_day_repair`] instead so a partially
    /// materialised day is completed.
    ///
    /// # Errors
    ///
    /// Returns the first error from creating a block. Blocks created before the
    /// failure stay in the store and in memory.
    pub fn materialise_day(&mut self, date: LocalDate) -> Result<Vec<BlockId>, DomainError> {
        self.materialise_day_with(date, false, false)
    }

    /// Materialises only the stored weekday template intervals missing from
    /// `date`.
    ///
    /// Unlike [`Controller::materialise_day`], an existing block only suppresses
    /// the template entry with the same start and end minutes; every other
    /// entry is still created. This repairs a day whose template was
    /// interrupted partway through, and it is the path next-day defer uses even
    /// when a custom block already occupies part of tomorrow.
    ///
    /// Every created block is a normal [`Command::CreateBlock`] with its own
    /// event but no journal entry: the repair belongs to the enclosing held
    /// resolution or automatic day open.
    ///
    /// # Errors
    ///
    /// Returns the first error from creating a block. Blocks created before the
    /// failure stay in the store and in memory.
    pub fn materialise_day_repair(&mut self, date: LocalDate) -> Result<Vec<BlockId>, DomainError> {
        self.materialise_day_with(date, true, false)
    }

    fn materialise_day_with(
        &mut self,
        date: LocalDate,
        repair: bool,
        journal: bool,
    ) -> Result<Vec<BlockId>, DomainError> {
        let template: Vec<TemplateBlock> = self
            .template(date.weekday())
            .map_or_else(Vec::new, <[TemplateBlock]>::to_vec);
        self.materialise_template_with(date, &template, repair, journal)
    }

    /// Materialises `template` into `date` when the date has no blocks yet.
    ///
    /// Every entry becomes one block through the normal command path, so each
    /// writes one [`EventKind::BlockCreated`], but nothing is journalled. This
    /// is the automatic path used at startup, when the Day view opens, and
    /// after a midnight rollover: undo does not restore a materialised
    /// template, existing history is not evicted, and a persisted redo side
    /// survives. A date that already has any block is left untouched, which
    /// makes this safe to call whenever the Day view opens. An empty template,
    /// such as a weekend's, creates nothing. When blocks are created,
    /// recurring copies due that date are offered their preferred block; see
    /// [`Controller::plan_recurring`].
    ///
    /// # Errors
    ///
    /// Returns the first error from creating a block. Blocks created before the
    /// failure stay in the store and in memory: blocks are independent, so a
    /// partial template is still a usable day.
    pub fn materialise_template(
        &mut self,
        date: LocalDate,
        template: &[TemplateBlock],
    ) -> Result<Vec<BlockId>, DomainError> {
        self.materialise_template_with(date, template, false, false)
    }

    /// Materialises `template` with explicit repair and journaling policy.
    ///
    /// `journal == false` runs each [`Command::CreateBlock`] through
    /// `dispatch_inner`, so the enclosing command records the block changes in
    /// its own entry instead of pushing one entry per block. Held defer uses
    /// that so one user action has one undo unit; the resolution's before/after
    /// diff already includes the new blocks.
    fn materialise_template_with(
        &mut self,
        date: LocalDate,
        template: &[TemplateBlock],
        repair: bool,
        journal: bool,
    ) -> Result<Vec<BlockId>, DomainError> {
        if template.is_empty() {
            return Ok(Vec::new());
        }
        let mut present: Vec<(u16, u16)> = self
            .blocks(date)
            .iter()
            .map(|block| (block.start_min, block.end_min))
            .collect();
        if !repair && !present.is_empty() {
            return Ok(Vec::new());
        }
        let mut created = Vec::with_capacity(template.len());
        for entry in template {
            let interval = (entry.start_min, entry.end_min);
            if present.contains(&interval) {
                continue;
            }
            let command = Command::CreateBlock {
                date,
                start_min: entry.start_min,
                end_min: entry.end_min,
                kind: entry.kind,
                flexibility: entry.flexibility,
                project: None,
                section: None,
            };
            let change = if journal {
                self.dispatch(command)?
            } else {
                let now = self.now();
                self.dispatch_inner(command, now)?
            };
            if let Change::BlockCreated(id) = change {
                created.push(id);
                present.push(interval);
            }
        }
        if !created.is_empty() {
            self.plan_recurring(date)?;
        }
        Ok(created)
    }

    /// Re-flows the flexible blocks on `date` into their earliest free slots.
    ///
    /// Flexible blocks are visited in start, end, and id order. Each one moves
    /// to the first 07:00–21:00 gap of its own length that overlaps neither a
    /// committed block, nor a flexible block already moved by this pass, nor a
    /// flexible block still waiting to move. A block already in that slot stays
    /// put. When no slot exists the block stays where it is and the command's
    /// [`Change::DayReflowed`] carries a notice.
    ///
    /// Moving a block never touches the tasks planned into it: `block_id` and
    /// `planned_order` are unchanged, and proposals are recomputed on read.
    /// Every move is one atomic block write plus one [`EventKind::BlockMoved`].
    /// A day with no moves writes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::BlocksOverlap`] when the precomputed target layout
    /// would overlap, before any write happens, and [`DomainError::Persistence`]
    /// when the sink rejects a move. A failure partway through leaves the moves
    /// already written applied, both in the store and in memory.
    pub fn reflow_day(&mut self, date: LocalDate) -> Result<Vec<BlockId>, DomainError> {
        let (moved, _) = self.reflow_day_report(date)?;
        Ok(moved)
    }

    /// Re-flows `date` and also reports whether any block was stranded.
    fn reflow_day_report(&mut self, date: LocalDate) -> Result<(Vec<BlockId>, bool), DomainError> {
        let now = self.now();
        let mut flexible: Vec<Block> = self
            .blocks
            .iter()
            .filter(|block| block.date == date && block.flexibility == Flexibility::Flexible)
            .cloned()
            .collect();
        if flexible.is_empty() {
            return Ok((Vec::new(), false));
        }
        flexible.sort_by_key(|block| (block.start_min, block.end_min, block.id));

        // The working layout starts at every block's current interval. As each
        // flexible block is placed, its entry moves to the target slot, so later
        // blocks see the earlier moves and cannot land on top of them.
        let mut layout: Vec<Block> = self
            .blocks
            .iter()
            .filter(|block| block.date == date)
            .cloned()
            .collect();
        let mut plans: Vec<(BlockId, u16, u16)> = Vec::new();
        let mut stranded = false;
        for block in &flexible {
            let others: Vec<Block> = layout
                .iter()
                .filter(|other| other.id != block.id)
                .cloned()
                .collect();
            let Some((start, end)) = planner::find_slot(&others, block.duration_min(), date) else {
                stranded = true;
                continue;
            };
            if (start, end) == (block.start_min, block.end_min) {
                continue;
            }
            let Some(slot) = layout.iter_mut().find(|other| other.id == block.id) else {
                continue;
            };
            slot.set_times(start, end)?;
            plans.push((block.id, start, end));
        }

        // Precomputed targets must not collide anywhere in the day. Block writes
        // are sequential, so this is the only point where a partial re-flow can
        // be avoided on a layout error.
        for (index, block) in layout.iter().enumerate() {
            if layout
                .iter()
                .skip(index + 1)
                .any(|other| crate::day::blocks_overlap(block, other))
            {
                return Err(DomainError::BlocksOverlap);
            }
        }

        let mut moved = Vec::with_capacity(plans.len());
        for (id, start, end) in plans {
            let current = self
                .blocks
                .iter()
                .find(|block| block.id == id)
                .cloned()
                .ok_or(DomainError::BlockNotFound(id))?;
            let before = entity_snapshot(&current);
            let mut updated = current;
            updated.set_times(start, end)?;
            let event = entity_event(
                EventKind::BlockMoved,
                now,
                Some(before),
                Some(entity_snapshot(&updated)),
            );
            self.sink
                .commit_block(&updated, &event)
                .map_err(block_failure)?;
            if let Some(slot) = self.blocks.iter_mut().find(|block| block.id == id) {
                *slot = updated;
            }
            moved.push(id);
        }
        Ok((moved, stranded))
    }

    /// Returns the date of the block `task_id` is planned into, if any.
    fn block_date(&self, task_id: TaskId) -> Option<LocalDate> {
        let block_id = self.index.get(task_id)?.block_id?;
        self.block_date_of(block_id)
    }

    /// Returns the date of block `block_id`, or [`None`] when it is missing.
    fn block_date_of(&self, block_id: BlockId) -> Option<LocalDate> {
        self.blocks
            .iter()
            .find(|block| block.id == block_id)
            .map(|block| block.date)
    }

    fn delete_block(&mut self, id: BlockId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let event = entity_event(EventKind::BlockDeleted, now, Some(before), None);
        self.sink.delete_block(id, &event).map_err(block_failure)?;
        self.blocks.retain(|block| block.id != id);
        Ok(Change::BlockDeleted(id))
    }

    /// Parses capture text against the live names without filing anything:
    /// the draft a capture would file, for a preview while the line is typed.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyTitle`] when nothing is left after
    /// recognized tokens are removed.
    pub fn capture_preview(
        &self,
        input: &str,
        default_project: Option<ProjectId>,
    ) -> Result<CaptureDraft, DomainError> {
        let resolver = IndexResolver {
            projects: &self.projects,
            sections: &self.sections,
            persons: &self.persons,
        };
        Ok(parse_capture_in(input, self.today(), &resolver, default_project)?.draft)
    }

    /// `due_today_by_default`: a task whose text names no due date is due
    /// today ([`Command::CaptureToday`]), unless its hard due date is earlier.
    fn capture(
        &mut self,
        input: &str,
        default_project: Option<ProjectId>,
        due_today_by_default: bool,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let today = self.clock.local_calendar(now).0;
        let draft = {
            let resolver = IndexResolver {
                projects: &self.projects,
                sections: &self.sections,
                persons: &self.persons,
            };
            parse_capture_in(input, today, &resolver, default_project)?.draft
        };

        let mut task = Task::new(&draft.title, now)?;
        task.priority = draft.priority;
        task.kind = draft.kind;
        task.assign_section(draft.section_id, draft.project_id, now)?;
        task.due_on = draft.due_on.or_else(|| {
            // R17: an earlier hard due date wins over the default.
            (due_today_by_default && draft.deadline_on.is_none_or(|deadline| deadline >= today))
                .then_some(today)
        });
        task.deadline_on = draft.deadline_on;
        if let Some(person) = draft.assignee_id {
            task.delegate(person, default_chase_date(today), today, now)?;
        }
        apply_rule(&mut task, draft.recurrence, None, today);

        let event = audit_event(
            Some(task.id),
            EventKind::Captured,
            now,
            None,
            Some(snapshot(&task)),
        );
        self.sink.commit_insert(&task, &event)?;
        let id = task.id;
        self.index.upsert(task);
        self.maybe_auto_hold(id, now);
        Ok(Change::Captured(id))
    }

    fn snooze(
        &mut self,
        id: TaskId,
        now: Timestamp,
        until: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        // R18: hiding a waiting task would remove it from the derived chase
        // lane, so it keeps its chase date instead.
        if current.state == State::Waiting {
            return Err(DomainError::SnoozeWaiting);
        }
        // R17: hiding started work would strand it outside the list with no
        // reminder, so the person must complete or drop it first.
        if current.started_at.is_some() {
            return Err(DomainError::SnoozeStarted);
        }
        self.transition(
            id,
            now,
            EventKind::Snoozed,
            Change::Snoozed(id),
            |task, now| task.snooze(now, until),
        )
    }

    fn accept(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let change = self.transition(
            id,
            now,
            EventKind::Triaged,
            Change::Accepted(id),
            |task, now| {
                if task.state != State::Inbox {
                    return Err(DomainError::InvalidTransition {
                        action: "accept",
                        state: task.state,
                    });
                }
                task.state = State::Active;
                task.activated_at.get_or_insert(now);
                task.updated_at = now;
                Ok(())
            },
        )?;
        self.maybe_auto_hold(id, now);
        Ok(change)
    }

    fn start(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if current.state == State::Waiting {
            return Err(DomainError::InvalidTransition {
                action: "start",
                state: State::Waiting,
            });
        }
        if current.is_terminal() {
            return Err(DomainError::InvalidTransition {
                action: "start",
                state: current.state,
            });
        }
        wip::can_start(self.index.query(&all_tasks_query(now)), self.cap)?;
        self.transition(
            id,
            now,
            EventKind::Started,
            Change::Started(id),
            |task, now| {
                if task.is_terminal() {
                    return Err(DomainError::InvalidTransition {
                        action: "start",
                        state: task.state,
                    });
                }
                task.state = State::Active;
                task.started_at.get_or_insert(now);
                task.activated_at.get_or_insert(now);
                // Starting is working on it now: a pending snooze no longer applies.
                task.snooze_until = None;
                task.updated_at = now;
                Ok(())
            },
        )
    }

    fn assign_project(
        &mut self,
        id: TaskId,
        project: Option<ProjectId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if self.index.get(id).is_none() {
            return Err(DomainError::NotFound(id));
        }
        if let Some(project_id) = project {
            self.require_active_project(project_id)?;
        }
        self.transition(
            id,
            now,
            EventKind::Assigned,
            Change::Updated(id),
            move |task, now| task.assign_project(project, now),
        )
    }

    fn assign_section(
        &mut self,
        id: TaskId,
        section: Option<SectionId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        let project = current.project_id;
        if let Some(section_id) = section {
            let Some(found) = self
                .sections
                .iter()
                .find(|candidate| candidate.id == section_id)
            else {
                return Err(DomainError::SectionNotFound(section_id));
            };
            let owner = found.project_id;
            self.require_active_project(owner)?;
            if project != Some(owner) {
                return Err(DomainError::SectionProjectMismatch);
            }
        }
        self.transition(
            id,
            now,
            EventKind::Assigned,
            Change::Updated(id),
            move |task, now| task.assign_section(section, project, now),
        )
    }

    fn delegate(
        &mut self,
        id: TaskId,
        person: PersonId,
        chase_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if !self.persons.iter().any(|candidate| candidate.id == person) {
            return Err(DomainError::PersonNotFound(person));
        }
        let today = self.clock.local_calendar(now).0;
        let chase_on = chase_on.unwrap_or_else(|| default_chase_date(today));
        self.transition(
            id,
            now,
            EventKind::Delegated,
            Change::Updated(id),
            move |task, now| task.delegate(person, chase_on, today, now),
        )
    }

    fn resume_waiting(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        // R14: returning started work to the active list consumes a WIP slot.
        // Waiting work is excluded from the count, so this check sees the other
        // started tasks at their real cap usage. An unstarted waiting task does
        // not consume a slot and resumes without the check.
        let needs_slot = self
            .index
            .get(id)
            .is_some_and(|task| task.state == State::Waiting && task.started_at.is_some());
        if needs_slot {
            wip::can_start(self.index.query(&all_tasks_query(now)), self.cap)?;
        }
        self.transition(
            id,
            now,
            EventKind::Resumed,
            Change::Updated(id),
            Task::resume,
        )
    }

    fn push_chase(
        &mut self,
        id: TaskId,
        chase_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let today = self.clock.local_calendar(now).0;
        let chase_on = chase_on.unwrap_or_else(|| default_chase_date(today));
        self.transition(
            id,
            now,
            EventKind::ChasePushed,
            Change::Updated(id),
            move |task, now| task.push_chase(chase_on, today, now),
        )
    }

    fn set_priority(
        &mut self,
        id: TaskId,
        priority: Priority,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let change = self.transition(
            id,
            now,
            EventKind::PriorityChanged,
            Change::Updated(id),
            move |task, now| {
                task.priority = priority;
                task.updated_at = now;
                Ok(())
            },
        )?;
        self.maybe_auto_hold(id, now);
        Ok(change)
    }

    fn set_due_today(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let today = self.clock.local_calendar(now).0;
        self.transition(
            id,
            now,
            EventKind::DueChanged,
            Change::Updated(id),
            move |task, now| {
                // R17: an earlier deadline wins, so a contradictory due date is
                // cleared rather than written behind the deadline. A recurring
                // copy must keep its due date, so it refuses instead.
                task.due_on = if task.deadline_on.is_some_and(|deadline| deadline < today) {
                    if task.recurrence.is_some() {
                        return Err(DomainError::RecurringNeedsDue);
                    }
                    None
                } else {
                    Some(today)
                };
                task.updated_at = now;
                Ok(())
            },
        )
    }

    /// [`Command::SetRecurrence`]: a new rule snaps the due date onto its grid
    /// and anchors there; the same rule changes only the preferred block.
    fn set_recurrence(
        &mut self,
        id: TaskId,
        rule: Option<Recurrence>,
        block: Option<PreferredBlock>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        // A block only means something within a series.
        let block = rule.and(block);
        if let Some(block) = block {
            self.check_preferred_block(current.kind, block)?;
        }
        let today = self.clock.local_calendar(now).0;
        let mut candidate = current.clone();
        apply_rule(&mut candidate, rule, block, today);
        if let (Some(due), Some(deadline)) = (candidate.due_on, candidate.deadline_on)
            && due > deadline
        {
            return Err(DomainError::DueAfterDeadline {
                due_on: due,
                deadline_on: deadline,
            });
        }
        if candidate == current {
            return Ok(Change::Updated(id));
        }
        self.transition(
            id,
            now,
            EventKind::TaskEdited,
            Change::Updated(id),
            move |task, now| {
                apply_rule(task, rule, block, today);
                task.updated_at = now;
                Ok(())
            },
        )
    }

    /// Refuses a preferred block that a stored template commits to a kind of
    /// work other than `kind`. A pair absent from every template is accepted:
    /// templates can change later, and it then simply does not match.
    fn check_preferred_block(&self, kind: Kind, block: PreferredBlock) -> Result<(), DomainError> {
        let committed_to_other_kind =
            self.templates
                .iter()
                .flat_map(|(_, entries)| entries)
                .any(|entry| {
                    entry.start_min == block.start_min
                        && entry.kind == block.kind
                        && entry.flexibility == Flexibility::Committed
                        && entry.kind.as_u8() != kind.as_u8()
                });
        if committed_to_other_kind {
            return Err(DomainError::PreferredBlockWrongKind);
        }
        Ok(())
    }

    /// [`Command::SetDueOn`]: one date, refused after the deadline.
    fn set_due_on(
        &mut self,
        id: TaskId,
        due_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if due_on.is_none() && current.recurrence.is_some() {
            return Err(DomainError::RecurringNeedsDue);
        }
        if let (Some(due), Some(deadline)) = (due_on, current.deadline_on)
            && due > deadline
        {
            return Err(DomainError::DueAfterDeadline {
                due_on: due,
                deadline_on: deadline,
            });
        }
        if current.due_on == due_on {
            return Ok(Change::Updated(id));
        }
        self.transition(
            id,
            now,
            EventKind::DueChanged,
            Change::Updated(id),
            move |task, now| {
                task.due_on = due_on;
                task.updated_at = now;
                Ok(())
            },
        )
    }

    /// [`Command::SetDeadlineOn`]: one date; an earlier deadline wins over the
    /// due date (R17), as capture and "due today" already do.
    fn set_deadline_on(
        &mut self,
        id: TaskId,
        deadline_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if current.deadline_on == deadline_on {
            return Ok(Change::Updated(id));
        }
        self.transition(
            id,
            now,
            EventKind::TaskEdited,
            Change::Updated(id),
            move |task, now| {
                task.deadline_on = deadline_on;
                if let (Some(due), Some(deadline)) = (task.due_on, deadline_on)
                    && deadline < due
                {
                    // A recurring copy must keep its due date (R17 would clear it).
                    if task.recurrence.is_some() {
                        return Err(DomainError::RecurringNeedsDue);
                    }
                    task.due_on = None;
                }
                task.updated_at = now;
                Ok(())
            },
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one field per editable task column is the clearest command shape"
    )]
    fn edit_task(
        &mut self,
        id: TaskId,
        title: String,
        notes: Option<String>,
        project: Option<ProjectId>,
        section: Option<SectionId>,
        priority: Priority,
        due_on: Option<LocalDate>,
        deadline_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if due_on.is_none() && current.recurrence.is_some() {
            return Err(DomainError::RecurringNeedsDue);
        }
        if let Some(project_id) = project {
            self.require_active_project(project_id)?;
        }
        if let Some(section_id) = section {
            let Some(found) = self
                .sections
                .iter()
                .find(|candidate| candidate.id == section_id)
            else {
                return Err(DomainError::SectionNotFound(section_id));
            };
            let owner = found.project_id;
            self.require_active_project(owner)?;
            if project != Some(owner) {
                return Err(DomainError::SectionProjectMismatch);
            }
        }
        if let (Some(due), Some(deadline)) = (due_on, deadline_on)
            && due > deadline
        {
            return Err(DomainError::DueAfterDeadline {
                due_on: due,
                deadline_on: deadline,
            });
        }

        // Build the candidate first so a no-op edit writes nothing and the
        // stored `updated_at` is left alone. The candidate has already been
        // stamped with `now`, so compare only the editable fields, never the
        // audit timestamps.
        let mut candidate = current.clone();
        candidate.edit(&title, notes.as_deref(), priority, due_on, deadline_on, now)?;
        candidate.assign_section(section, project, now)?;
        if candidate.title == current.title
            && candidate.notes == current.notes
            && candidate.priority == current.priority
            && candidate.due_on == current.due_on
            && candidate.deadline_on == current.deadline_on
            && candidate.project_id == current.project_id
            && candidate.section_id == current.section_id
        {
            return Ok(Change::Updated(id));
        }

        let change = self.transition(
            id,
            now,
            EventKind::TaskEdited,
            Change::Updated(id),
            move |task, now| {
                task.edit(&title, notes.as_deref(), priority, due_on, deadline_on, now)?;
                task.assign_section(section, project, now)
            },
        )?;
        self.maybe_auto_hold(id, now);
        Ok(change)
    }

    fn hold(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        if task.is_terminal() {
            return Err(DomainError::NotUrgent);
        }
        // Waiting work belongs to the chase lane. This is also the defensive
        // guard for a stale held row: no new item is created for it.
        if task.state == State::Waiting {
            return Err(DomainError::NotUrgent);
        }
        // R5: one item per task. A repeated hold keeps the original entry.
        if let Some(existing) = self.held_for_task(id) {
            return Ok(Change::Held(existing));
        }
        if task.block_id.is_some() {
            return Err(DomainError::NotUrgent);
        }
        if self.live_held().count() >= held::HELD_MAX {
            return Err(DomainError::HeldFull);
        }

        let (today, zone) = self.clock.local_calendar(now);
        let blocks: Vec<Block> = self.blocks(today).into_iter().cloned().collect();
        let expires_at = held::expires_at(&blocks, today, now, &zone);
        let proposed_action = if self.swap_preview(&task, today, now, &zone).is_some() {
            ProposedAction::Swap
        } else {
            ProposedAction::Defer
        };
        let item = HeldItem {
            id: HeldId::new(),
            task_id: id,
            arrived_at: now,
            expires_at,
            proposed_action,
            created_at: now,
        };
        let event = audit_event(
            Some(id),
            EventKind::HeldArrived,
            now,
            None,
            Some(snapshot(&task)),
        );
        self.sink.commit_hold(&item, &event)?;
        self.held.push(item.clone());
        self.held.sort_by_key(|entry| (entry.arrived_at, entry.id));
        Ok(Change::Held(item.id))
    }

    /// Adds a newly urgent task to the lane without failing its command.
    ///
    /// Capture, triage, and a priority change have already committed when this
    /// runs. A full lane or a rejected held write leaves the task out of the
    /// lane; the primary command still succeeds.
    fn maybe_auto_hold(&mut self, id: TaskId, now: Timestamp) {
        let today = self.clock.local_calendar(now).0;
        let qualifies = self
            .index
            .get(id)
            .is_some_and(|task| should_hold(task, today))
            && !self.blocks(today).is_empty();
        if qualifies && self.hold(id, now).is_ok() {
            self.mark_due_hold_checked(id, today, now);
        }
    }

    /// Records that a recurring copy due by `today` met the held lane, so the
    /// launch and midnight check ([`Self::hold_due_recurring`]) does not hold
    /// it again after a dismissal. Inside a command the write belongs to that
    /// command's journal entry. A rejected write leaves the copy unmarked.
    fn mark_due_hold_checked(&mut self, id: TaskId, today: LocalDate, now: Timestamp) {
        let Some(task) = self.index.get(id).cloned() else {
            return;
        };
        if task.recurrence.is_none()
            || task.due_on.is_none_or(|due| due > today)
            || task.due_hold_checked_on == Some(today)
        {
            return;
        }
        let before = snapshot(&task);
        let mut updated = task;
        updated.due_hold_checked_on = Some(today);
        let event = audit_event(
            Some(id),
            EventKind::TaskEdited,
            now,
            Some(before),
            Some(snapshot(&updated)),
        );
        if self.sink.commit_update(&updated, &event).is_ok() {
            self.index.upsert(updated);
        }
    }

    /// Resolves one held row by swapping, deferring, or dismissing it.
    ///
    /// Defer tries today first, respecting the current local minute. When no
    /// block today fits, it repairs tomorrow's stored weekday template
    /// (creating only missing intervals) and retries against tomorrow from the
    /// start of the day. The materialised blocks are written without their own
    /// journal entries so the whole resolution remains one undo unit.
    ///
    /// Defer and Swap also re-flow today's flexible blocks here, after the
    /// resolution commits, rather than as a second command from the UI. The
    /// re-flow writes its own block events but no journal entry, so the one
    /// entry recorded by `dispatch` covers the held row, the tasks, and every
    /// moved block; one undo restores the pre-resolution day.
    ///
    /// A no-fit result still leaves tomorrow's repaired template in place: the
    /// held row is removed and the task stays unplanned with a notice. The
    /// blocks are not rolled back because they are useful on their own and a
    /// retry would otherwise repeat the same work.
    fn resolve_held(
        &mut self,
        id: HeldId,
        action: HeldResolution,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(item) = self.held.iter().find(|item| item.id == id).cloned() else {
            return Err(DomainError::HeldNotFound(id));
        };
        let task = self.index.get(item.task_id).cloned();
        if task.is_none() && action != HeldResolution::Dismiss {
            return Err(DomainError::NotFound(item.task_id));
        }
        let (today, zone) = self.clock.local_calendar(now);

        let mut unplan: Vec<TaskId> = Vec::new();
        let mut assignments: Vec<(TaskId, BlockId, u16)> = Vec::new();
        let mut notice = None;
        let mut skip_reflow = false;

        if let Some(task) = task.as_ref() {
            if task.is_terminal() {
                if action != HeldResolution::Dismiss {
                    notice = Some("the task is already finished; nothing was planned");
                }
            } else if task.state == State::Waiting {
                // A waiting task belongs to the chase lane, so a stale held
                // row must never plan it or re-flow the day. Dismiss still
                // removes the row.
                if action != HeldResolution::Dismiss {
                    notice = Some("the task is waiting on its assignee; nothing was planned");
                }
                skip_reflow = true;
            } else {
                match action {
                    HeldResolution::Swap => {
                        let Some(preview) = self.swap_preview(task, today, now, &zone) else {
                            return Err(DomainError::PlanStale);
                        };
                        unplan = preview
                            .displaced
                            .iter()
                            .map(|(task_id, _)| *task_id)
                            .collect();
                        let order = self.next_order(preview.block_id, now, &unplan);
                        assignments.push((task.id, preview.block_id, order));
                    }
                    HeldResolution::Defer => {
                        let tomorrow = today.saturating_add(1.day());
                        let minute = held::minute_of_day(now, &zone);
                        let mut used_min = self.planned_minutes();
                        let fit =
                            planner::next_fit(&self.blocks, task, today, &used_min, Some(minute));
                        let fit = if let Some(fit) = fit {
                            Some(fit)
                        } else {
                            // No fit today leaves only tomorrow. Repair its
                            // template first: missing intervals only, so a
                            // partial or customised day is completed. The
                            // blocks are written through dispatch_inner, not
                            // dispatch, so this user action records one journal
                            // entry whose diff includes them; the held
                            // resolution transaction stays the only commit.
                            self.materialise_day_with(tomorrow, true, false)?;
                            used_min = self.planned_minutes();
                            planner::next_fit(&self.blocks, task, tomorrow, &used_min, None)
                        };
                        if let Some((block, _)) = fit {
                            let order = self.next_order(block, now, &[]);
                            assignments.push((task.id, block, order));
                        } else {
                            notice = Some("no compatible block today or tomorrow; left unplanned");
                        }
                    }
                    HeldResolution::Dismiss => {}
                }
            }
        } else {
            notice = Some("the task no longer exists; removed from the held lane");
        }

        let event =
            self.held_resolved_event(&item, task.as_ref(), action, &unplan, &assignments, now);
        self.sink
            .commit_held_resolution(id, &unplan, &assignments, &event)?;

        self.held.retain(|entry| entry.id != id);
        for task_id in &unplan {
            if let Some(mut displaced) = self.index.get(*task_id).cloned() {
                displaced.plan(None, None, now);
                self.index.upsert(displaced);
            }
        }
        for (task_id, block, order) in &assignments {
            if let Some(mut planned) = self.index.get(*task_id).cloned() {
                planned.plan(Some(*block), Some(*order), now);
                self.index.upsert(planned);
            }
        }
        // A defer or swap changes the plan enough that flexible blocks should
        // return to their earliest free slots. This runs inside the command's
        // before/after snapshot, so one journal entry covers it. A re-flow
        // failure does not undo the resolution that already committed.
        if !skip_reflow && matches!(action, HeldResolution::Defer | HeldResolution::Swap) {
            match self.reflow_day_report(today) {
                Ok((_, true)) if notice.is_none() => notice = Some(REFLOW_NOTICE),
                Ok(_) => {}
                Err(error) => {
                    eprintln!("tally: could not re-flow the day: {error}");
                    notice.get_or_insert(REFLOW_FAILED_NOTICE);
                }
            }
        }
        Ok(Change::HeldResolved { id, notice })
    }

    /// Builds the held-resolution event with enough detail to reconstruct the
    /// decision.
    fn held_resolved_event(
        &self,
        item: &HeldItem,
        task: Option<&Task>,
        action: HeldResolution,
        unplan: &[TaskId],
        assignments: &[(TaskId, BlockId, u16)],
        now: Timestamp,
    ) -> Event {
        let after_task = task.cloned().map(|mut planned| {
            if let Some((_, block, order)) = assignments.first() {
                planned.plan(Some(*block), Some(*order), now);
            }
            planned
        });
        let action = match action {
            HeldResolution::Swap => "swap",
            HeldResolution::Defer => "defer",
            HeldResolution::Dismiss => "dismiss",
        };
        let displaced: Vec<Value> = unplan
            .iter()
            .filter_map(|task_id| {
                self.index.get(*task_id).map(|displaced| {
                    serde_json::json!({
                        "task_id": task_id.to_string(),
                        "block_id": displaced.block_id.map(|block| block.to_string()),
                        "planned_order": displaced.planned_order,
                    })
                })
            })
            .collect();
        let assigned: Vec<Value> = assignments
            .iter()
            .map(|(task_id, block, order)| {
                serde_json::json!({
                    "task_id": task_id.to_string(),
                    "block_id": block.to_string(),
                    "planned_order": order,
                })
            })
            .collect();
        let before = serde_json::json!({
            "held_id": item.id.to_string(),
            "action": action,
            "task": task.map_or(Value::Null, snapshot),
            "displaced": displaced,
            "assignments": Vec::<Value>::new(),
        });
        let after = serde_json::json!({
            "held_id": item.id.to_string(),
            "action": action,
            "task": after_task.as_ref().map_or(Value::Null, snapshot),
            "displaced": displaced,
            "assignments": assigned,
        });
        audit_event(
            Some(item.task_id),
            EventKind::HeldResolved,
            now,
            Some(before),
            Some(after),
        )
    }

    /// Returns the next free order in `block`, ignoring `excluded` tasks.
    fn next_order(&self, block: BlockId, now: Timestamp, excluded: &[TaskId]) -> u16 {
        let mut next = 0_u16;
        for task in self.index.query(&all_tasks_query(now)) {
            if task.is_terminal() || task.block_id != Some(block) || excluded.contains(&task.id) {
                continue;
            }
            if let Some(order) = task.planned_order {
                next = next.max(order.saturating_add(1));
            }
        }
        next
    }

    fn create_project(&mut self, name: &str, now: Timestamp) -> Result<Change, DomainError> {
        let project = Project::new(name, now)?;
        let folded = project.name.to_lowercase();
        if self
            .projects
            .iter()
            .any(|other| !other.is_archived() && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "project" });
        }
        let event = entity_event(
            EventKind::ProjectCreated,
            now,
            None,
            Some(entity_snapshot(&project)),
        );
        self.sink.commit_project(&project, &event)?;
        let id = project.id;
        // The store appends a new project to the sidebar order the same way.
        let position = self.next_project_position();
        self.projects.push(project);
        self.project_meta.entry(id).or_default().position = position;
        Ok(Change::ProjectCreated(id))
    }

    fn rename_project(
        &mut self,
        id: ProjectId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
        else {
            return Err(DomainError::ProjectNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name)?;
        let folded = renamed.name.to_lowercase();
        if self.projects.iter().any(|other| {
            other.id != id && !other.is_archived() && other.name.to_lowercase() == folded
        }) {
            return Err(DomainError::DuplicateName { entity: "project" });
        }
        if renamed.name == current.name {
            return Ok(Change::ProjectRenamed(id));
        }
        let event = entity_event(
            EventKind::ProjectRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink.commit_project(&renamed, &event)?;
        if let Some(slot) = self.projects.iter_mut().find(|project| project.id == id) {
            *slot = renamed;
        }
        Ok(Change::ProjectRenamed(id))
    }

    fn set_project_color(
        &mut self,
        id: ProjectId,
        color: Option<&str>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
        else {
            return Err(DomainError::ProjectNotFound(id));
        };
        let mut updated = current.clone();
        updated.set_color(color)?;
        if updated.color == current.color {
            return Ok(Change::ProjectColorChanged(id));
        }
        let event = entity_event(
            EventKind::ProjectColorChanged,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&updated)),
        );
        self.sink.commit_project(&updated, &event)?;
        if let Some(slot) = self.projects.iter_mut().find(|project| project.id == id) {
            *slot = updated;
        }
        Ok(Change::ProjectColorChanged(id))
    }

    fn archive_project(&mut self, id: ProjectId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(current) = self.projects.iter().find(|project| project.id == id) else {
            return Err(DomainError::ProjectNotFound(id));
        };
        if current.is_archived() {
            return Ok(Change::ProjectArchived(id));
        }
        let before = entity_snapshot(current);
        let current_clone = current.clone();
        let mut archived = current.clone();
        archived.archive(now);
        let event = entity_event(
            EventKind::ProjectArchived,
            now,
            Some(before),
            Some(entity_snapshot(&archived)),
        );
        self.sink.commit_project(&archived, &event)?;
        if let Some(slot) = self.projects.iter_mut().find(|project| project.id == id) {
            *slot = archived.clone();
        }
        let before_project = current_clone;
        self.record_entity_undo(
            "archive project",
            vec![UndoOp::RestoreProject(Box::new(before_project))],
            vec![UndoOp::RestoreProject(Box::new(archived))],
        );
        Ok(Change::ProjectArchived(id))
    }

    fn create_section(
        &mut self,
        project: ProjectId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        self.require_active_project(project)?;
        let position = self
            .sections
            .iter()
            .filter(|section| section.project_id == project)
            .map(|section| section.position)
            .max()
            .map_or(0, |highest| highest.saturating_add(1));
        let section = Section::new(project, name, position)?;
        let folded = section.name.to_lowercase();
        if self
            .sections
            .iter()
            .any(|other| other.project_id == project && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "section" });
        }
        let event = entity_event(
            EventKind::SectionCreated,
            now,
            None,
            Some(entity_snapshot(&section)),
        );
        self.sink.commit_section(&section, &event)?;
        let id = section.id;
        self.sections.push(section);
        Ok(Change::SectionCreated(id))
    }

    /// [`Command::InsertSection`]: the new section takes the place after
    /// `after` (or the top) and every sibling is renumbered densely, so the
    /// order holds whatever gaps or ties the positions had before.
    fn insert_section(
        &mut self,
        project: ProjectId,
        name: &str,
        after: Option<SectionId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        self.require_active_project(project)?;
        let mut siblings: Vec<Section> = self
            .sections
            .iter()
            .filter(|section| section.project_id == project)
            .cloned()
            .collect();
        siblings.sort_by_key(|section| (section.position, section.id));
        let index = match after {
            None => 0,
            Some(after) => siblings
                .iter()
                .position(|section| section.id == after)
                .map(|found| found.saturating_add(1))
                .ok_or(DomainError::SectionNotFound(after))?,
        };
        let section = Section::new(project, name, u32::try_from(index).unwrap_or(u32::MAX))?;
        let folded = section.name.to_lowercase();
        if siblings
            .iter()
            .any(|other| other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "section" });
        }
        let mut shifted = Vec::new();
        for (offset, sibling) in siblings.iter_mut().enumerate() {
            let place = if offset < index {
                offset
            } else {
                offset.saturating_add(1)
            };
            let next = u32::try_from(place).unwrap_or(u32::MAX);
            if sibling.position != next {
                sibling.position = next;
                shifted.push(sibling.clone());
            }
        }
        let event = entity_event(
            EventKind::SectionCreated,
            now,
            None,
            Some(entity_snapshot(&section)),
        );
        self.sink.insert_section(&section, &shifted, &event)?;
        for moved in shifted {
            if let Some(slot) = self.sections.iter_mut().find(|other| other.id == moved.id) {
                *slot = moved;
            }
        }
        let id = section.id;
        self.sections.push(section);
        Ok(Change::SectionCreated(id))
    }

    fn create_person(
        &mut self,
        name: &str,
        handle: Option<String>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let person = Person::new(name, handle, now)?;
        let folded = person.name.to_lowercase();
        if self
            .persons
            .iter()
            .any(|other| other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "person" });
        }
        let event = entity_event(
            EventKind::PersonCreated,
            now,
            None,
            Some(entity_snapshot(&person)),
        );
        self.sink.commit_person(&person, &event)?;
        let id = person.id;
        self.persons.push(person);
        Ok(Change::PersonCreated(id))
    }

    fn rename_person(
        &mut self,
        id: PersonId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.persons.iter().find(|person| person.id == id).cloned() else {
            return Err(DomainError::PersonNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name, now)?;
        let folded = renamed.name.to_lowercase();
        if self
            .persons
            .iter()
            .any(|other| other.id != id && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "person" });
        }
        if renamed.name == current.name {
            return Ok(Change::PersonChanged(id));
        }
        let event = entity_event(
            EventKind::PersonRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink.commit_person(&renamed, &event)?;
        if let Some(slot) = self.persons.iter_mut().find(|person| person.id == id) {
            *slot = renamed.clone();
        }
        self.record_entity_undo(
            "rename person",
            vec![UndoOp::RestorePerson(Box::new(current))],
            vec![UndoOp::RestorePerson(Box::new(renamed))],
        );
        Ok(Change::PersonChanged(id))
    }

    fn delete_person(&mut self, id: PersonId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(person) = self.persons.iter().find(|person| person.id == id).cloned() else {
            return Err(DomainError::PersonNotFound(id));
        };
        let waiting = self.waiting_on(id);
        if waiting > 0 {
            return Err(DomainError::PersonHasWaiting {
                name: person.name,
                count: waiting,
            });
        }
        let event = entity_event(
            EventKind::PersonDeleted,
            now,
            Some(entity_snapshot(&person)),
            None,
        );
        self.sink.delete_person(id, &event)?;
        self.persons.retain(|known| known.id != id);
        self.record_entity_undo(
            "delete person",
            vec![UndoOp::RestorePerson(Box::new(person))],
            vec![UndoOp::DeletePerson(id)],
        );
        Ok(Change::PersonDeleted(id))
    }

    fn rename_section(
        &mut self,
        id: SectionId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self
            .sections
            .iter()
            .find(|section| section.id == id)
            .cloned()
        else {
            return Err(DomainError::SectionNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name)?;
        let folded = renamed.name.to_lowercase();
        if self.sections.iter().any(|other| {
            other.id != id
                && other.project_id == current.project_id
                && other.name.to_lowercase() == folded
        }) {
            return Err(DomainError::DuplicateName { entity: "section" });
        }
        if renamed.name == current.name {
            return Ok(Change::SectionChanged(id));
        }
        let event = entity_event(
            EventKind::SectionRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink
            .commit_sections(std::slice::from_ref(&renamed), &event)?;
        if let Some(slot) = self.sections.iter_mut().find(|section| section.id == id) {
            *slot = renamed.clone();
        }
        let icon = self.section_icons.get(&id).cloned();
        self.record_entity_undo(
            "rename section",
            vec![UndoOp::RestoreSection {
                section: Box::new(current),
                icon: icon.clone(),
            }],
            vec![UndoOp::RestoreSection {
                section: Box::new(renamed),
                icon,
            }],
        );
        Ok(Change::SectionChanged(id))
    }

    /// Moves a section within its project: `target(index, len)` names the
    /// place it should take, or [`None`] to stay. Positions are renumbered
    /// densely and the move is one undo entry.
    fn move_section(
        &mut self,
        id: SectionId,
        target: impl FnOnce(usize, usize) -> Option<usize>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(project) = self
            .sections
            .iter()
            .find(|section| section.id == id)
            .map(|section| section.project_id)
        else {
            return Err(DomainError::SectionNotFound(id));
        };
        let mut siblings: Vec<Section> = self
            .sections
            .iter()
            .filter(|section| section.project_id == project)
            .cloned()
            .collect();
        siblings.sort_by_key(|section| (section.position, section.id));
        let Some(index) = siblings.iter().position(|section| section.id == id) else {
            return Ok(Change::SectionChanged(id));
        };
        let Some(target) = target(index, siblings.len()) else {
            return Ok(Change::SectionChanged(id));
        };
        let mut reordered = siblings.clone();
        let moved = reordered.remove(index);
        reordered.insert(target.min(reordered.len()), moved);
        let mut changed = Vec::new();
        let mut undo_ops = Vec::new();
        let mut redo_ops = Vec::new();
        for (position, section) in reordered.iter_mut().enumerate() {
            let next = u32::try_from(position).unwrap_or(u32::MAX);
            let Some(previous) = siblings.iter().find(|other| other.id == section.id) else {
                continue;
            };
            if previous.position == next {
                continue;
            }
            section.position = next;
            let icon = self.section_icons.get(&section.id).cloned();
            undo_ops.push(UndoOp::RestoreSection {
                section: Box::new(previous.clone()),
                icon: icon.clone(),
            });
            redo_ops.push(UndoOp::RestoreSection {
                section: Box::new(section.clone()),
                icon,
            });
            changed.push(section.clone());
        }
        if changed.is_empty() {
            return Ok(Change::SectionChanged(id));
        }
        let event = entity_event(
            EventKind::SectionMoved,
            now,
            Some(entity_snapshot(&siblings)),
            Some(entity_snapshot(&reordered)),
        );
        self.sink.commit_sections(&changed, &event)?;
        for section in changed {
            if let Some(slot) = self
                .sections
                .iter_mut()
                .find(|other| other.id == section.id)
            {
                *slot = section;
            }
        }
        self.record_entity_undo("move section", undo_ops, redo_ops);
        Ok(Change::SectionChanged(id))
    }

    fn delete_section(&mut self, id: SectionId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(section) = self
            .sections
            .iter()
            .find(|section| section.id == id)
            .cloned()
        else {
            return Err(DomainError::SectionNotFound(id));
        };
        let icon = self.section_icons.get(&id).cloned();
        let affected = self
            .index
            .query(&all_tasks_query(now))
            .into_iter()
            .filter(|task| task.section_id == Some(id))
            .map(|task| task.id.to_string())
            .collect::<Vec<_>>();
        let event = entity_event(
            EventKind::SectionDeleted,
            now,
            Some(entity_snapshot(&section)),
            Some(serde_json::json!({ "unsectioned": affected })),
        );
        self.sink.delete_section(id, &event)?;
        self.forget_section(id);
        // The tasks and blocks the section held are journalled by the task
        // and block diff `record_undo` takes around this command, so one entry
        // restores the section and their placement together.
        self.pending_journal.0.push(UndoOp::RestoreSection {
            section: Box::new(section),
            icon,
        });
        self.pending_journal.1.push(UndoOp::DeleteSection(id));
        Ok(Change::SectionDeleted(id))
    }

    fn create_folder(&mut self, name: &str, now: Timestamp) -> Result<Change, DomainError> {
        let position = self
            .folders
            .iter()
            .map(|known| known.position)
            .max()
            .map_or(0, |highest| highest.saturating_add(1));
        let folder = Folder::new(name, position, now)?;
        let name_folded = folder.name.to_lowercase();
        if self
            .folders
            .iter()
            .any(|other| other.name.to_lowercase() == name_folded)
        {
            return Err(DomainError::DuplicateName { entity: "folder" });
        }
        let event = entity_event(
            EventKind::FolderCreated,
            now,
            None,
            Some(entity_snapshot(&folder)),
        );
        self.sink
            .commit_folders(std::slice::from_ref(&folder), &event)?;
        let id = folder.id;
        self.folders.push(folder.clone());
        self.record_entity_undo(
            "create folder",
            vec![UndoOp::DeleteFolder(id)],
            vec![UndoOp::RestoreFolder(Box::new(folder))],
        );
        Ok(Change::FolderCreated(id))
    }

    fn rename_folder(
        &mut self,
        id: FolderId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.folders.iter().find(|folder| folder.id == id).cloned() else {
            return Err(DomainError::FolderNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name)?;
        let folded = renamed.name.to_lowercase();
        if self
            .folders
            .iter()
            .any(|other| other.id != id && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "folder" });
        }
        if renamed.name == current.name {
            return Ok(Change::FolderChanged(id));
        }
        let event = entity_event(
            EventKind::FolderRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink
            .commit_folders(std::slice::from_ref(&renamed), &event)?;
        if let Some(slot) = self.folders.iter_mut().find(|folder| folder.id == id) {
            *slot = renamed.clone();
        }
        self.record_entity_undo(
            "rename folder",
            vec![UndoOp::RestoreFolder(Box::new(current))],
            vec![UndoOp::RestoreFolder(Box::new(renamed))],
        );
        Ok(Change::FolderChanged(id))
    }

    fn delete_folder(&mut self, id: FolderId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(folder) = self.folders.iter().find(|folder| folder.id == id).cloned() else {
            return Err(DomainError::FolderNotFound(id));
        };
        let affected: Vec<ProjectId> = self
            .project_meta
            .iter()
            .filter(|(_, meta)| meta.folder == Some(id))
            .map(|(project, _)| *project)
            .collect();
        let event = entity_event(
            EventKind::FolderDeleted,
            now,
            Some(entity_snapshot(&folder)),
            Some(serde_json::json!({
                "unfiled": affected.iter().map(ToString::to_string).collect::<Vec<_>>(),
            })),
        );
        self.sink.delete_folder(id, &event)?;
        self.folders.retain(|folder| folder.id != id);
        for project in &affected {
            if let Some(meta) = self.project_meta.get_mut(project) {
                meta.folder = None;
            }
        }
        let mut undo = vec![UndoOp::RestoreFolder(Box::new(folder))];
        undo.extend(
            affected
                .into_iter()
                .map(|project| UndoOp::SetProjectFolder {
                    project,
                    folder: Some(id),
                }),
        );
        self.record_entity_undo("delete folder", undo, vec![UndoOp::DeleteFolder(id)]);
        Ok(Change::FolderDeleted(id))
    }

    fn move_folder(
        &mut self,
        id: FolderId,
        position: u32,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(index) = self.folders.iter().position(|folder| folder.id == id) else {
            return Err(DomainError::FolderNotFound(id));
        };
        let mut reordered = self.folders.clone();
        let folder = reordered.remove(index);
        let target = usize::try_from(position)
            .unwrap_or(usize::MAX)
            .min(reordered.len());
        reordered.insert(target, folder);
        if reordered
            .iter()
            .enumerate()
            .all(|(index, folder)| u32::try_from(index).unwrap_or(u32::MAX) == folder.position)
        {
            return Ok(Change::FolderChanged(id));
        }
        let mut changed = Vec::new();
        let mut undo_ops = Vec::new();
        let mut redo_ops = Vec::new();
        for (index, folder) in reordered.iter_mut().enumerate() {
            let next = u32::try_from(index).unwrap_or(u32::MAX);
            if folder.position == next {
                continue;
            }
            let Some(previous) = self.folders.iter().find(|other| other.id == folder.id) else {
                continue;
            };
            folder.position = next;
            undo_ops.push(UndoOp::RestoreFolder(Box::new(previous.clone())));
            redo_ops.push(UndoOp::RestoreFolder(Box::new(folder.clone())));
            changed.push(folder.clone());
        }
        if changed.is_empty() {
            return Ok(Change::FolderChanged(id));
        }
        let event = entity_event(
            EventKind::FolderMoved,
            now,
            Some(entity_snapshot(&self.folders)),
            Some(entity_snapshot(&reordered)),
        );
        self.sink.commit_folders(&changed, &event)?;
        self.folders = reordered;
        self.record_entity_undo("move folder", undo_ops, redo_ops);
        Ok(Change::FolderChanged(id))
    }

    fn set_project_folder(
        &mut self,
        project: ProjectId,
        folder: Option<FolderId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if !self.projects.iter().any(|known| known.id == project) {
            return Err(DomainError::ProjectNotFound(project));
        }
        if let Some(folder) = folder
            && !self.folders.iter().any(|known| known.id == folder)
        {
            return Err(DomainError::FolderNotFound(folder));
        }
        let previous = self.project_folder(project);
        if previous == folder {
            return Ok(Change::ProjectFiled(project));
        }
        let event = entity_event(
            EventKind::ProjectFiled,
            now,
            Some(serde_json::json!({ "project": project, "folder": previous })),
            Some(serde_json::json!({ "project": project, "folder": folder })),
        );
        self.sink.set_project_folder(project, folder, &event)?;
        self.project_meta.entry(project).or_default().folder = folder;
        self.record_entity_undo(
            "file project",
            vec![UndoOp::SetProjectFolder {
                project,
                folder: previous,
            }],
            vec![UndoOp::SetProjectFolder { project, folder }],
        );
        Ok(Change::ProjectFiled(project))
    }

    /// One past the highest sidebar position, or 0 with no projects.
    fn next_project_position(&self) -> u32 {
        self.projects
            .iter()
            .map(|project| self.project_position(project.id))
            .max()
            .map_or(0, |highest| highest.saturating_add(1))
    }

    fn project_position(&self, project: ProjectId) -> u32 {
        self.project_meta
            .get(&project)
            .map_or(0, |meta| meta.position)
    }

    /// [`Command::MoveProject`]: refiles the project when its folder changes
    /// and renumbers the whole sidebar order densely, as one undo entry.
    fn move_project(
        &mut self,
        id: ProjectId,
        folder: Option<FolderId>,
        before: Option<ProjectId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if !self.projects.iter().any(|known| known.id == id) {
            return Err(DomainError::ProjectNotFound(id));
        }
        if let Some(folder) = folder
            && !self.folders.iter().any(|known| known.id == folder)
        {
            return Err(DomainError::FolderNotFound(folder));
        }
        if let Some(before) = before {
            if !self.projects.iter().any(|known| known.id == before) {
                return Err(DomainError::ProjectNotFound(before));
            }
            if before == id || self.project_folder(before) != folder {
                return Ok(Change::ProjectFiled(id));
            }
        }
        let mut order: Vec<ProjectId> = self.projects.iter().map(|project| project.id).collect();
        order.sort_by_key(|project| (self.project_position(*project), *project));
        order.retain(|project| *project != id);
        let index = before.map_or_else(
            || {
                order
                    .iter()
                    .rposition(|project| self.project_folder(*project) == folder)
                    .map_or(order.len(), |last| last.saturating_add(1))
            },
            |before| {
                order
                    .iter()
                    .position(|project| *project == before)
                    .unwrap_or(order.len())
            },
        );
        order.insert(index, id);
        let mut previous = Vec::new();
        let mut next = Vec::new();
        for (place, project) in order.iter().enumerate() {
            let place = u32::try_from(place).unwrap_or(u32::MAX);
            let was = self.project_position(*project);
            if was != place {
                previous.push((*project, was));
                next.push((*project, place));
            }
        }
        let was_in = self.project_folder(id);
        let refile = (was_in != folder).then_some((id, folder));
        if refile.is_none() && next.is_empty() {
            return Ok(Change::ProjectFiled(id));
        }
        let event = entity_event(
            EventKind::ProjectMoved,
            now,
            Some(serde_json::json!({ "project": id, "folder": was_in, "positions": previous })),
            Some(serde_json::json!({ "project": id, "folder": folder, "positions": next })),
        );
        self.sink.place_project(refile, &next, &event)?;
        let mut undo_ops = Vec::new();
        let mut redo_ops = Vec::new();
        if refile.is_some() {
            self.project_meta.entry(id).or_default().folder = folder;
            undo_ops.push(UndoOp::SetProjectFolder {
                project: id,
                folder: was_in,
            });
            redo_ops.push(UndoOp::SetProjectFolder {
                project: id,
                folder,
            });
        }
        for (project, place) in &next {
            self.project_meta.entry(*project).or_default().position = *place;
        }
        if !next.is_empty() {
            undo_ops.push(UndoOp::SetProjectPositions(previous));
            redo_ops.push(UndoOp::SetProjectPositions(next));
        }
        self.record_entity_undo("move project", undo_ops, redo_ops);
        Ok(Change::ProjectFiled(id))
    }

    fn set_icon(
        &mut self,
        target: IconTarget,
        icon: Option<&str>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let icon = validate_icon(icon)?;
        let previous = match target {
            IconTarget::Folder(id) => self
                .folders
                .iter()
                .find(|folder| folder.id == id)
                .ok_or(DomainError::FolderNotFound(id))?
                .icon
                .clone(),
            IconTarget::Project(id) => {
                if !self.projects.iter().any(|project| project.id == id) {
                    return Err(DomainError::ProjectNotFound(id));
                }
                self.project_meta
                    .get(&id)
                    .and_then(|meta| meta.icon.clone())
            }
            IconTarget::Section(id) => self.section_icons.get(&id).cloned(),
        };
        if previous == icon {
            return Ok(Change::IconChanged(target));
        }
        let event = entity_event(
            EventKind::IconChanged,
            now,
            Some(serde_json::json!({ "target": target, "icon": previous })),
            Some(serde_json::json!({ "target": target, "icon": icon })),
        );
        self.sink.set_icon(target, icon.as_deref(), &event)?;
        match target {
            IconTarget::Folder(id) => {
                if let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) {
                    folder.icon.clone_from(&icon);
                }
            }
            IconTarget::Project(id) => {
                self.project_meta
                    .entry(id)
                    .or_default()
                    .icon
                    .clone_from(&icon);
            }
            IconTarget::Section(id) => {
                if let Some(icon) = &icon {
                    self.section_icons.insert(id, icon.clone());
                } else {
                    self.section_icons.remove(&id);
                }
            }
        }
        self.record_entity_undo(
            "change icon",
            vec![UndoOp::SetIcon {
                target,
                icon: previous,
            }],
            vec![UndoOp::SetIcon { target, icon }],
        );
        Ok(Change::IconChanged(target))
    }

    fn set_wip_cap(&mut self, value: u8, now: Timestamp) -> Result<Change, DomainError> {
        let cap = WipCap::new(value)?;
        let key = wip::settings_key();
        let event = entity_event(
            EventKind::SettingChanged,
            now,
            Some(serde_json::json!({ "key": key, "value": self.cap.get() })),
            Some(serde_json::json!({ "key": key, "value": cap.get() })),
        );
        self.sink.set_setting(key, &cap.get().to_string(), &event)?;
        self.cap = cap;
        self.cap_persisted = true;
        Ok(Change::WipCapSet(cap))
    }

    /// Persists the calendar preferences. They are not in the journal
    /// snapshot, so the command adds no undo entry.
    fn set_calendar_prefs(
        &mut self,
        prefs: CalendarPrefs,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let stored = prefs.to_stored();
        let event = entity_event(
            EventKind::SettingChanged,
            now,
            Some(
                serde_json::json!({ "key": CALENDAR_PREFS_KEY, "value": self.calendar_prefs.to_stored() }),
            ),
            Some(serde_json::json!({ "key": CALENDAR_PREFS_KEY, "value": stored })),
        );
        self.sink.set_setting(CALENDAR_PREFS_KEY, &stored, &event)?;
        self.calendar_prefs = prefs;
        Ok(Change::CalendarPrefsSet)
    }

    fn require_active_project(&self, id: ProjectId) -> Result<&Project, DomainError> {
        let Some(project) = self.projects.iter().find(|project| project.id == id) else {
            return Err(DomainError::ProjectNotFound(id));
        };
        if project.is_archived() {
            return Err(DomainError::ArchivedProject);
        }
        Ok(project)
    }

    /// Creates the next copy of the series `id` belongs to, if it repeats.
    ///
    /// Runs after `id`'s completion or drop is committed; see
    /// [`Self::spawn_next_copy`].
    fn continue_series(
        &mut self,
        id: TaskId,
        now: Timestamp,
    ) -> Result<Option<(TaskId, LocalDate, bool)>, DomainError> {
        let Some(finished) = self.index.get(id).cloned() else {
            return Ok(None);
        };
        self.spawn_next_copy(&finished, now)
    }

    /// Inserts the open copy that follows `finished`, returning its id, due
    /// date, and whether grid dates were skipped because `finished` was late.
    ///
    /// The next due date is the first grid date strictly after the later of
    /// `finished`'s due date and today. The copy keeps the series' content,
    /// rule, anchor and preferred block, and the deadline's day offset from the
    /// due date; it starts active and unstarted with no plan, snooze or
    /// delegation. It is inserted only after `finished` is committed, so a
    /// failed insert leaves the completion standing rather than two open
    /// copies. Returns `Ok(None)` when `finished` does not repeat.
    fn spawn_next_copy(
        &mut self,
        finished: &Task,
        now: Timestamp,
    ) -> Result<Option<(TaskId, LocalDate, bool)>, DomainError> {
        let (Some(rule), Some(anchor), Some(due)) =
            (finished.recurrence, finished.recur_anchor, finished.due_on)
        else {
            return Ok(None);
        };
        let today = self.clock.local_calendar(now).0;
        let next_due = rule.next_after(anchor, due.max(today));
        let skipped = next_due != rule.next_after(anchor, due);

        let mut next = Task::new(&finished.title, now)?;
        next.notes.clone_from(&finished.notes);
        next.priority = finished.priority;
        next.kind = finished.kind;
        next.project_id = finished.project_id;
        next.section_id = finished.section_id;
        next.estimate_min = finished.estimate_min;
        next.recurrence = finished.recurrence;
        next.recur_anchor = finished.recur_anchor;
        next.series_id = finished.series_id;
        next.pref_block = finished.pref_block;
        next.state = State::Active;
        next.activated_at = Some(now);
        next.due_on = Some(next_due);
        next.deadline_on = finished
            .deadline_on
            .map(|deadline| next_due.saturating_add(deadline - due));

        let event = audit_event(
            Some(next.id),
            EventKind::Captured,
            now,
            None,
            Some(snapshot(&next)),
        );
        self.sink.commit_insert(&next, &event)?;
        let id = next.id;
        self.index.upsert(next);
        // `should_hold` keeps an upcoming copy out of the held lane.
        self.maybe_auto_hold(id, now);
        // A due date whose blocks already exist will not be materialised
        // again, so the copy is offered its preferred block now. The plan is a
        // convenience after the copy is durable: a failed write leaves it
        // unplanned rather than failing the completion.
        if !self.blocks(next_due).is_empty()
            && self
                .index
                .get(id)
                .is_some_and(|copy| self.offers_preferred_block(copy, next_due))
        {
            let _ = self.offer_preferred_block(id, next_due, now);
        }
        Ok(Some((id, next_due, skipped)))
    }

    fn transition(
        &mut self,
        id: TaskId,
        now: Timestamp,
        kind: EventKind,
        change: Change,
        apply: impl FnOnce(&mut Task, Timestamp) -> Result<(), DomainError>,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        let before = snapshot(current);
        let mut updated = current.clone();
        apply(&mut updated, now)?;
        // A copy moved to another day falls due afresh, so it is checked
        // against the held lane again on that day.
        if updated.due_on != current.due_on {
            updated.due_hold_checked_on = None;
        }

        let event = audit_event(Some(id), kind, now, Some(before), Some(snapshot(&updated)));
        // Terminal work and delegated work leave the held lane: neither may
        // keep a row that offers swaps or deferrals for work that is no longer
        // in the plan. The unhold is committed with the task in one batch.
        let held = if updated.is_terminal() || updated.state == State::Waiting {
            self.held_for_task(id)
        } else {
            None
        };
        if let Some(held) = held {
            self.sink
                .commit_update_unhold(&updated, Some(held), &event)?;
            self.held.retain(|item| item.id != held);
        } else {
            self.sink.commit_update(&updated, &event)?;
        }
        self.index.upsert(updated);
        Ok(change)
    }
}

/// The [`Change::Recurred`] for finishing `id` and creating `next`.
const fn recurred(id: TaskId, next: (TaskId, LocalDate, bool), dropped: bool) -> Change {
    let (next, next_due, skipped) = next;
    Change::Recurred {
        id,
        next,
        next_due,
        skipped,
        dropped,
    }
}

/// Sets, changes or clears `task`'s repeat rule and preferred block.
///
/// A rule that differs from the stored one snaps the due date (or `today` when
/// there is none) onto the rule's grid and anchors the series there; the same
/// rule leaves the due date and anchor alone, so only the block changes.
/// Clearing the rule clears the anchor and block but keeps the series id for
/// history. A different block (including none) clears the auto-plan marker so
/// the new block is offered afresh. The state is never touched. `block` must
/// already be validated.
fn apply_rule(
    task: &mut Task,
    rule: Option<Recurrence>,
    block: Option<PreferredBlock>,
    today: LocalDate,
) {
    let block = rule.and(block);
    if task.pref_block != block {
        task.pref_block_offered_on = None;
    }
    let Some(rule) = rule else {
        task.recurrence = None;
        task.recur_anchor = None;
        task.pref_block = None;
        return;
    };
    if task.recurrence != Some(rule) {
        let anchor = rule.snap(task.due_on.unwrap_or(today));
        task.recurrence = Some(rule);
        task.recur_anchor = Some(anchor);
        task.due_on = Some(anchor);
        task.series_id.get_or_insert(task.id);
    }
    task.pref_block = block;
}

/// Notice returned when a flexible block had no free slot during re-flow.
const REFLOW_NOTICE: &str = "a flexible block had no free slot and stayed put";

/// Notice returned when a re-flow after a held resolution failed outright.
const REFLOW_FAILED_NOTICE: &str = "the day could not be re-flowed";

/// The mutable state an undo entry compares before and after a command.
struct JournalSnapshot {
    tasks: HashMap<TaskId, Task>,
    blocks: Vec<Block>,
    held: Vec<HeldItem>,
    cap: WipCap,
    cap_persisted: bool,
}

/// Computes the inverse and forward operation lists for one state transition.
///
/// Every row is compared by full struct equality, so a restore carries the
/// exact timestamps and plan fields the command replaced. Tasks and blocks that
/// appeared get a delete on the undo side and a restore on redo; rows that
/// disappeared get the reverse. The store applies each list in phase order, so
/// listing a task before its block is harmless.
fn journal_ops(before: &JournalSnapshot, after: &JournalSnapshot) -> (Vec<UndoOp>, Vec<UndoOp>) {
    let mut undo_ops = Vec::new();
    let mut redo_ops = Vec::new();

    let mut task_ids: Vec<TaskId> = before
        .tasks
        .keys()
        .chain(after.tasks.keys())
        .copied()
        .collect();
    task_ids.sort_unstable();
    task_ids.dedup();
    for id in task_ids {
        match (before.tasks.get(&id), after.tasks.get(&id)) {
            (Some(old), Some(new)) if old != new => {
                undo_ops.push(UndoOp::RestoreTask(Box::new(old.clone())));
                redo_ops.push(UndoOp::RestoreTask(Box::new(new.clone())));
            }
            (Some(old), None) => {
                undo_ops.push(UndoOp::RestoreTask(Box::new(old.clone())));
                redo_ops.push(UndoOp::DeleteTask(id));
            }
            (None, Some(new)) => {
                undo_ops.push(UndoOp::DeleteTask(id));
                redo_ops.push(UndoOp::RestoreTask(Box::new(new.clone())));
            }
            _ => {}
        }
    }

    let before_blocks: HashMap<BlockId, &Block> = before
        .blocks
        .iter()
        .map(|block| (block.id, block))
        .collect();
    let after_blocks: HashMap<BlockId, &Block> =
        after.blocks.iter().map(|block| (block.id, block)).collect();
    let mut block_ids: Vec<BlockId> = before_blocks
        .keys()
        .chain(after_blocks.keys())
        .copied()
        .collect();
    block_ids.sort_unstable();
    block_ids.dedup();
    for id in block_ids {
        match (before_blocks.get(&id), after_blocks.get(&id)) {
            (Some(old), Some(new)) if old != new => {
                undo_ops.push(UndoOp::RestoreBlock((*old).clone()));
                redo_ops.push(UndoOp::RestoreBlock((*new).clone()));
            }
            (Some(old), None) => {
                undo_ops.push(UndoOp::RestoreBlock((*old).clone()));
                redo_ops.push(UndoOp::DeleteBlock(id));
            }
            (None, Some(new)) => {
                undo_ops.push(UndoOp::DeleteBlock(id));
                redo_ops.push(UndoOp::RestoreBlock((*new).clone()));
            }
            _ => {}
        }
    }

    let before_held: HashMap<HeldId, &HeldItem> =
        before.held.iter().map(|item| (item.id, item)).collect();
    let after_held: HashMap<HeldId, &HeldItem> =
        after.held.iter().map(|item| (item.id, item)).collect();
    let mut held_ids: Vec<HeldId> = before_held
        .keys()
        .chain(after_held.keys())
        .copied()
        .collect();
    held_ids.sort_unstable();
    held_ids.dedup();
    for id in held_ids {
        match (before_held.get(&id), after_held.get(&id)) {
            (Some(old), Some(new)) if old != new => {
                undo_ops.push(UndoOp::RestoreHeld((*old).clone()));
                redo_ops.push(UndoOp::RestoreHeld((*new).clone()));
            }
            (Some(old), None) => {
                undo_ops.push(UndoOp::RestoreHeld((*old).clone()));
                redo_ops.push(UndoOp::DeleteHeld(id));
            }
            (None, Some(new)) => {
                undo_ops.push(UndoOp::DeleteHeld(id));
                redo_ops.push(UndoOp::RestoreHeld((*new).clone()));
            }
            _ => {}
        }
    }

    if before.cap != after.cap || before.cap_persisted != after.cap_persisted {
        undo_ops.push(UndoOp::RestoreSetting {
            key: wip::settings_key().to_owned(),
            value: persisted_cap(before),
        });
        redo_ops.push(UndoOp::RestoreSetting {
            key: wip::settings_key().to_owned(),
            value: persisted_cap(after),
        });
    }

    (undo_ops, redo_ops)
}

/// Returns the setting value for `snapshot`, or [`None`] when it had no row.
fn persisted_cap(snapshot: &JournalSnapshot) -> Option<String> {
    snapshot
        .cap_persisted
        .then(|| snapshot.cap.get().to_string())
}

/// The fields [`Command::CreateBlock`] carries, grouped for the handler.
#[derive(Clone, Copy)]
struct NewBlock {
    date: LocalDate,
    start_min: u16,
    end_min: u16,
    kind: BlockKind,
    flexibility: Flexibility,
    project: Option<ProjectId>,
    section: Option<SectionId>,
}

/// A templates snapshot for an audit event: weekday number (Monday = 1) and
/// its blocks.
fn template_snapshot(templates: &[(Weekday, Vec<TemplateBlock>)]) -> serde_json::Value {
    serde_json::json!(templates
        .iter()
        .map(|(day, blocks)| serde_json::json!({ "weekday": day.to_monday_one_offset(), "blocks": blocks }))
        .collect::<Vec<_>>())
}

/// The undo op that writes `blocks` back as `weekday`'s template.
fn template_op((weekday, blocks): (Weekday, Vec<TemplateBlock>)) -> UndoOp {
    UndoOp::RestoreTemplate {
        weekday: u8::try_from(weekday.to_monday_one_offset()).unwrap_or(1),
        blocks,
    }
}

/// Maps a sink failure caused by a block write to the matching domain error.
fn block_failure(error: SinkError) -> DomainError {
    match error {
        SinkError::BlockNotEmpty => DomainError::BlockNotEmpty,
        SinkError::BlockOverlap => DomainError::BlocksOverlap,
        other @ SinkError::Backend(_) => DomainError::Persistence(other),
    }
}

/// An unfiltered query at `now` that includes snoozed tasks, so the WIP count
/// sees started work that is temporarily hidden.
const fn all_tasks_query(now: Timestamp) -> Query {
    Query {
        states: Vec::new(),
        text: None,
        include_snoozed: true,
        now,
        today: None,
        project: None,
        section: None,
        block: None,
    }
}

/// Builds one audit entry, with a fresh monotonic id.
fn audit_event(
    task_id: Option<TaskId>,
    kind: EventKind,
    at: Timestamp,
    before: Option<Value>,
    after: Option<Value>,
) -> Event {
    Event {
        id: TaskId::new().into(),
        task_id,
        kind,
        at,
        reason: None,
        before,
        after,
    }
}

/// Builds an audit entry for an entity that is not a task.
fn entity_event(
    kind: EventKind,
    at: Timestamp,
    before: Option<Value>,
    after: Option<Value>,
) -> Event {
    audit_event(None, kind, at, before, after)
}

/// Snapshots `task` for the audit log. A snapshot is diagnostic only, so a
/// serialization failure degrades to JSON null instead of failing the command.
fn snapshot(task: &Task) -> Value {
    serde_json::to_value(task).unwrap_or(Value::Null)
}

/// Snapshots a project, section, or person for the audit log.
fn entity_snapshot<T: Serialize>(entity: &T) -> Value {
    serde_json::to_value(entity).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use crate::calendar_events::{CALENDAR_PREFS_KEY, CalendarPrefs};
    use std::sync::{Arc, Mutex};

    use jiff::ToSpan;
    use jiff::civil::Weekday;
    use jiff::tz::TimeZone;

    use crate::ports::{Event, SinkError, TaskSink};
    use crate::test_support::*;
    use crate::time::{Clock, LocalDate, Timestamp};
    use crate::{
        Block, BlockId, BlockKind, Change, Command, Controller, ControllerSeed, DomainError,
        EventKind, Flexibility, HeldId, HeldItem, HeldResolution, Kind, Person, PersonId, Priority,
        Project, ProjectId, ProposedAction, Query, Section, SectionId, State, Task, TaskId,
        UndoEntry, UndoId, UndoOp, WipCap, blocks_overlap, settings_key,
    };
    use proptest::prelude::*;

    /// A fake clock whose instant can be moved while a controller borrows it.
    #[derive(Debug, Clone)]
    struct SharedClock(Arc<Mutex<FixedClock>>);

    impl SharedClock {
        fn at(date: LocalDate) -> Self {
            Self(Arc::new(Mutex::new(FixedClock::at(date))))
        }

        fn advance(&self, to: Timestamp, date: LocalDate) {
            *self.0.lock().unwrap() = FixedClock { now: to, date };
        }
    }

    impl Clock for SharedClock {
        fn now_utc(&self) -> Timestamp {
            self.0.lock().unwrap().now_utc()
        }

        fn local_calendar(&self, instant: Timestamp) -> (LocalDate, TimeZone) {
            self.0.lock().unwrap().local_calendar(instant)
        }
    }

    /// A sink whose task writes succeed but whose updates always fail.
    #[derive(Debug, Default)]
    struct UpdateFails {
        inner: MemSink,
    }

    impl UpdateFails {
        const fn inner(&self) -> &MemSink {
            &self.inner
        }
    }

    impl TaskSink for UpdateFails {
        fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_insert(task, event)
        }

        fn commit_update(&mut self, _task: &Task, _event: &Event) -> Result<(), SinkError> {
            Err(SinkError::Backend("injected update failure".into()))
        }

        fn commit_update_unhold(
            &mut self,
            _task: &Task,
            _held: Option<crate::day::HeldId>,
            _event: &Event,
        ) -> Result<(), SinkError> {
            Err(SinkError::Backend("injected update failure".into()))
        }

        fn commit_project(&mut self, project: &Project, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_project(project, event)
        }

        fn commit_section(&mut self, section: &Section, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_section(section, event)
        }

        fn commit_person(&mut self, person: &Person, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_person(person, event)
        }

        fn delete_person(
            &mut self,
            id: crate::entities::PersonId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_person(id, event)
        }

        fn commit_sections(
            &mut self,
            sections: &[Section],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_sections(sections, event)
        }

        fn delete_section(
            &mut self,
            id: crate::entities::SectionId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_section(id, event)
        }

        fn commit_folders(
            &mut self,
            folders: &[crate::entities::Folder],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_folders(folders, event)
        }

        fn delete_folder(
            &mut self,
            id: crate::entities::FolderId,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.delete_folder(id, event)
        }

        fn set_project_folder(
            &mut self,
            project: ProjectId,
            folder: Option<crate::entities::FolderId>,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.set_project_folder(project, folder, event)
        }

        fn set_icon(
            &mut self,
            target: crate::entities::IconTarget,
            icon: Option<&str>,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.set_icon(target, icon, event)
        }

        fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
            self.inner.set_setting(key, value, event)
        }

        fn commit_plan(
            &mut self,
            _assignments: &[(TaskId, BlockId, u16)],
            _event: &Event,
        ) -> Result<(), SinkError> {
            Err(SinkError::Backend("injected plan failure".into()))
        }

        fn commit_block(&mut self, block: &Block, event: &Event) -> Result<(), SinkError> {
            self.inner.commit_block(block, event)
        }

        fn delete_block(&mut self, id: BlockId, event: &Event) -> Result<(), SinkError> {
            self.inner.delete_block(id, event)
        }

        fn commit_hold(
            &mut self,
            item: &crate::day::HeldItem,
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.commit_hold(item, event)
        }

        fn commit_held_resolution(
            &mut self,
            id: crate::day::HeldId,
            unplan: &[TaskId],
            assignments: &[(TaskId, BlockId, u16)],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner
                .commit_held_resolution(id, unplan, assignments, event)
        }

        fn push_undo(&mut self, entry: &UndoEntry) -> Result<UndoEntry, SinkError> {
            self.inner.push_undo(entry)
        }

        fn clear_redo(&mut self) -> Result<(), SinkError> {
            self.inner.clear_redo()
        }

        fn commit_undo(
            &mut self,
            entry: &UndoEntry,
            event: &Event,
        ) -> Result<UndoEntry, SinkError> {
            self.inner.commit_undo(entry, event)
        }

        fn apply_undo(
            &mut self,
            id: UndoId,
            undone: bool,
            ops: &[UndoOp],
            event: &Event,
        ) -> Result<(), SinkError> {
            self.inner.apply_undo(id, undone, ops, event)
        }
    }

    fn test_clock() -> FixedClock {
        FixedClock::at(date(2026, 11, 25))
    }

    fn empty_controller() -> Controller<MemSink> {
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        )
    }

    fn one_inbox_task() -> (Controller<MemSink>, TaskId) {
        let mut controller = empty_controller();
        let Change::Captured(id) = controller
            .dispatch(Command::Capture("triage me".into()))
            .unwrap()
        else {
            unreachable!()
        };
        (controller, id)
    }

    fn add_project(controller: &mut Controller<MemSink>, name: &str) -> ProjectId {
        let Change::ProjectCreated(id) = controller
            .dispatch(Command::CreateProject { name: name.into() })
            .unwrap()
        else {
            unreachable!()
        };
        id
    }

    fn add_section(
        controller: &mut Controller<MemSink>,
        project: ProjectId,
        name: &str,
    ) -> SectionId {
        let Change::SectionCreated(id) = controller
            .dispatch(Command::CreateSection {
                project,
                name: name.into(),
            })
            .unwrap()
        else {
            unreachable!()
        };
        id
    }

    fn started_tasks(count: usize) -> Vec<Task> {
        (0..count).map(|_| started_task()).collect()
    }

    fn active_candidate(title: &str, priority: Priority, kind: Kind) -> Task {
        let now = test_clock().now;
        let mut task = Task::new(title, now).unwrap();
        task.state = State::Active;
        task.activated_at = Some(now);
        task.priority = priority;
        task.kind = kind;
        task.estimate_min = Some(30);
        task
    }

    fn candidate_with_estimate(title: &str, kind: Kind, estimate: u16) -> Task {
        let mut task = active_candidate(title, Priority::P2, kind);
        task.estimate_min = Some(estimate);
        task
    }

    fn held_item(task: &Task, arrived_at: Timestamp, expires_at: Timestamp) -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id: task.id,
            arrived_at,
            expires_at,
            proposed_action: ProposedAction::Defer,
            created_at: arrived_at,
        }
    }

    fn controller_with_templates(
        tasks: Vec<Task>,
        blocks: Vec<Block>,
        held: Vec<HeldItem>,
        templates: Vec<(Weekday, Vec<crate::day::TemplateBlock>)>,
        clock: SharedClock,
    ) -> Controller<MemSink> {
        let sink = MemSink::seeded(tasks.clone(), blocks.clone()).with_held(held.clone());
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks,
                held,
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            sink,
            Box::new(clock),
        )
    }

    fn block_on(day: LocalDate, start_min: u16, end_min: u16, kind: BlockKind) -> Block {
        Block::new(
            day,
            start_min,
            end_min,
            kind,
            Flexibility::Committed,
            test_clock().now,
        )
        .unwrap()
    }

    fn flexible_block_on(day: LocalDate, start_min: u16, end_min: u16, kind: BlockKind) -> Block {
        Block::new(
            day,
            start_min,
            end_min,
            kind,
            Flexibility::Flexible,
            test_clock().now,
        )
        .unwrap()
    }

    fn controller_with_people(persons: Vec<Person>, clock: FixedClock) -> Controller<MemSink> {
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons,
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(clock),
        )
    }

    fn controller_with_blocks(tasks: Vec<Task>, blocks: Vec<Block>) -> Controller<MemSink> {
        let sink = MemSink::seeded(tasks.clone(), blocks.clone());
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks,
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            sink,
            Box::new(test_clock()),
        )
    }

    #[test]
    fn capture_parses_persists_and_indexes() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let change = c
            .dispatch(Command::Capture("fix bug !p2 ~tomorrow".into()))
            .unwrap();
        let Change::Captured(id) = change else {
            panic!("wrong change")
        };
        let t = c.get(id).unwrap();
        assert_eq!(t.priority, Priority::P2);
        assert_eq!(t.due_on, Some(date(2026, 11, 26)));
        assert_eq!(c.sink().events().len(), 1);
    }

    #[test]
    fn captured_rule_sets_anchor_and_stays_in_inbox() {
        // 2026-11-25 is a Wednesday; the weekly Monday rule snaps forward.
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::Captured(id) = c
            .dispatch(Command::Capture("Review *every mon".into()))
            .unwrap()
        else {
            panic!("wrong change")
        };
        let t = c.get(id).unwrap();
        assert_eq!(t.title, "Review");
        assert_eq!(t.state, State::Inbox);
        assert!(t.recurrence.is_some());
        assert_eq!(t.recur_anchor, Some(date(2026, 11, 30)));
        assert_eq!(t.due_on, Some(date(2026, 11, 30)));
        assert_eq!(t.series_id, Some(id));
    }

    #[test]
    fn routine_debug_never_prints_task_text_or_event_snapshots() {
        let private = "PRIVATE_TALLY_CANARY";
        let clock = FixedClock::at(date(2026, 11, 25));
        let command = Command::Capture(private.to_owned());
        let mut c = controller_with(vec![], clock);
        let command_debug = format!("{command:?}");
        let Change::Captured(id) = c.dispatch(command).unwrap() else {
            panic!("expected capture");
        };
        let mut task = c.get(id).unwrap();
        task.notes = Some(private.to_owned());
        let query = Query {
            text: Some(private.to_owned()),
            ..q_at(clock.now)
        };
        let parse = crate::parse_capture(
            &format!("title @{private}"),
            clock.date,
            &crate::test_support::FakeResolver::empty(),
        )
        .unwrap();
        let event = &c.sink().events()[0];
        let edit_command = Command::EditTask {
            id,
            title: private.to_owned(),
            notes: Some(private.to_owned()),
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        };
        let edit_debug = format!("{edit_command:?}");
        for output in [
            command_debug,
            edit_debug,
            format!("{c:?}"),
            format!("{task:?}"),
            format!("{event:?}"),
            format!("{query:?}"),
            format!("{parse:?}"),
        ] {
            assert!(!output.contains(private), "Debug printed private text");
        }
    }

    #[test]
    fn capture_and_tomorrow_snooze_use_the_same_command_instant_and_local_calendar() {
        use crate::{Clock, LocalDate, Timestamp};
        use jiff::tz::TimeZone;
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 23:30 in New York, on the eve of a DST change. Every second sample
        // crosses midnight, so a command must not use two independent reads.
        struct MidnightClock(AtomicUsize);
        impl Clock for MidnightClock {
            fn now_utc(&self) -> Timestamp {
                let sample = self.0.fetch_add(1, Ordering::Relaxed);
                ts_within(
                    date(2026, 3, 8),
                    if sample.is_multiple_of(2) { 4 } else { 5 },
                    30,
                )
            }

            fn local_calendar(&self, instant: Timestamp) -> (LocalDate, TimeZone) {
                let zone = TimeZone::get("America/New_York").unwrap();
                (instant.to_zoned_datetime(zone.clone()).date(), zone)
            }
        }
        let fresh_clock = || Box::new(MidnightClock(AtomicUsize::new(0)));
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            fresh_clock(),
        );
        let Change::Captured(id) = controller
            .dispatch(Command::Capture("local ~today".into()))
            .unwrap()
        else {
            panic!("expected capture");
        };
        let task = controller.get(id).unwrap();
        let instant = ts_within(date(2026, 3, 8), 4, 30);
        assert_eq!(task.created_at, instant);
        assert_eq!(task.due_on, Some(date(2026, 3, 7)));

        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            fresh_clock(),
        );
        assert_eq!(
            controller.dispatch(Command::SnoozeTomorrow(id)).unwrap(),
            Change::Snoozed(id)
        );
        let task = controller.get(id).unwrap();
        assert_eq!(task.updated_at, instant);
        assert_eq!(task.snooze_until, Some(ts_within(date(2026, 3, 8), 13, 0)));
    }

    #[test]
    fn completion_persists_before_returning() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::Complete(id)).unwrap();
        assert_eq!(c.sink().stored(id).unwrap().state, State::Done);
    }

    #[test]
    fn persistence_failure_surfaces_and_does_not_mutate_the_index() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        c.sink_mut().fail_next_insert();
        let err = c.dispatch(Command::Capture("x".into()));
        assert!(matches!(err, Err(DomainError::Persistence(_))));
        assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn capture_records_one_event_with_a_post_change_snapshot() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("fix bug !p2".into())).unwrap()
        else {
            unreachable!()
        };

        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        let event = &events[0];
        assert_eq!(event.task_id, Some(id));
        assert_eq!(event.kind, EventKind::Captured);
        assert_eq!(event.at, clock.now);
        assert_eq!(event.before, None);
        let after = event.after.as_ref().unwrap();
        assert_eq!(after["title"], "fix bug");
        assert_eq!(after["priority"], "P2");
    }

    #[test]
    fn completion_records_one_event_with_before_and_after_snapshots() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };

        let change = c.dispatch(Command::Complete(id)).unwrap();
        assert_eq!(change, Change::Completed(id));

        let events = c.sink().events();
        assert_eq!(events.len(), 2);
        let event = &events[1];
        assert_eq!(event.task_id, Some(id));
        assert_eq!(event.kind, EventKind::Completed);
        assert_eq!(event.before.as_ref().unwrap()["state"], "inbox");
        assert_eq!(event.after.as_ref().unwrap()["state"], "done");
        assert_eq!(c.get(id).unwrap().state, State::Done);
    }

    #[test]
    fn drop_persists_and_records_one_event() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };

        let change = c.dispatch(Command::Drop(id)).unwrap();
        assert_eq!(change, Change::Dropped(id));
        assert_eq!(c.sink().stored(id).unwrap().state, State::Dropped);

        let events = c.sink().events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].kind, EventKind::Dropped);
        assert!(events[1].before.is_some());
        assert!(events[1].after.is_some());
    }

    #[test]
    fn snooze_uses_the_clock_instant_and_hides_the_task_until_then() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        let until = ts_within(date(2026, 11, 26), 9, 0);

        let change = c.dispatch(Command::Snooze { id, until }).unwrap();
        assert_eq!(change, Change::Snoozed(id));

        let stored = c.sink().stored(id).unwrap();
        assert_eq!(stored.snooze_until, Some(until));
        assert_eq!(stored.state, State::Inbox);
        assert_eq!(stored.updated_at, clock.now);
        assert_eq!(c.tasks(&q_at(clock.now)).len(), 0);
        assert_eq!(c.get(id).unwrap().snooze_until, Some(until));

        let events = c.sink().events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].kind, EventKind::Snoozed);
    }

    #[test]
    fn wake_clears_the_snooze_and_undo_restores_it() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::Accept(id)).unwrap();
        c.dispatch(Command::SnoozeTomorrow(id)).unwrap();
        let until = c.get(id).unwrap().snooze_until;
        assert!(until.is_some());
        assert_eq!(c.tasks(&q_at(clock.now)).len(), 0);

        assert_eq!(c.dispatch(Command::Wake(id)).unwrap(), Change::Woken(id));
        assert_eq!(c.get(id).unwrap().snooze_until, None);
        assert_eq!(c.tasks(&q_at(clock.now)).len(), 1);
        assert_eq!(c.sink().events().last().unwrap().kind, EventKind::Woken);

        c.undo().unwrap();
        assert_eq!(c.get(id).unwrap().snooze_until, until);
        assert_eq!(c.tasks(&q_at(clock.now)).len(), 0);
    }

    #[test]
    fn start_clears_a_pending_snooze_and_one_undo_restores_both() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::Accept(id)).unwrap();
        c.dispatch(Command::SnoozeTomorrow(id)).unwrap();
        let until = c.get(id).unwrap().snooze_until;
        assert!(until.is_some());

        c.dispatch(Command::Start(id)).unwrap();
        let started = c.get(id).unwrap();
        assert!(started.started_at.is_some());
        assert_eq!(started.snooze_until, None);

        c.undo().unwrap();
        let undone = c.get(id).unwrap();
        assert_eq!(undone.started_at, None);
        assert_eq!(undone.snooze_until, until);
    }

    #[test]
    fn wake_on_a_task_that_is_not_snoozed_is_an_error() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        let events = c.sink().events().len();
        assert_eq!(c.dispatch(Command::Wake(id)), Err(DomainError::NotSnoozed));
        assert_eq!(c.sink().events().len(), events);
        let ghost = TaskId::new();
        assert_eq!(
            c.dispatch(Command::Wake(ghost)),
            Err(DomainError::NotFound(ghost))
        );
    }

    #[test]
    fn a_waiting_task_cannot_be_snoozed_and_keeps_its_chase() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("waiting work".into())).unwrap()
        else {
            unreachable!()
        };
        let Change::PersonCreated(person) = c
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .unwrap()
        else {
            unreachable!()
        };
        c.dispatch(Command::Delegate {
            id,
            person,
            chase_on: None,
        })
        .unwrap();
        let before = c.get(id).unwrap();
        let events_before = c.sink().events().len();

        let err = c.dispatch(Command::Snooze {
            id,
            until: ts_within(date(2026, 11, 26), 9, 0),
        });

        assert_eq!(err, Err(DomainError::SnoozeWaiting));
        assert_eq!(c.get(id).unwrap(), before, "the chase row is unchanged");
        assert_eq!(c.sink().events().len(), events_before);
        assert_eq!(
            DomainError::SnoozeWaiting.to_string(),
            "Waiting tasks keep their chase date. Change the chase date instead."
        );
    }

    #[test]
    fn a_started_task_cannot_be_snoozed_and_keeps_its_wip_and_rows() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("started work".into())).unwrap()
        else {
            unreachable!()
        };
        c.dispatch(Command::Start(id)).unwrap();
        let wip_before = c.wip();
        let rows_before = c.tasks(&q_at(clock.now)).len();
        let events_before = c.sink().events().len();
        let before = c.get(id).unwrap();

        let err = c.dispatch(Command::Snooze {
            id,
            until: ts_within(date(2026, 11, 26), 9, 0),
        });

        assert_eq!(err, Err(DomainError::SnoozeStarted));
        assert_eq!(c.wip(), wip_before);
        assert_eq!(c.tasks(&q_at(clock.now)).len(), rows_before);
        assert_eq!(c.get(id).unwrap(), before);
        assert_eq!(c.sink().events().len(), events_before);
    }

    #[test]
    fn create_project_and_section_accept_names_with_spaces() {
        let mut c = empty_controller();
        c.dispatch(Command::CreateProject {
            name: "Deep  Work".into(),
        })
        .unwrap();
        let project = c.projects()[0].id;
        assert_eq!(c.projects()[0].name, "Deep Work", "inner runs collapse");
        add_section(&mut c, project, "In Progress");
        assert_eq!(c.sections()[0].name, "In Progress");
        assert_eq!(
            c.dispatch(Command::CreateSection {
                project,
                name: "in  progress".into(),
            }),
            Err(DomainError::DuplicateName { entity: "section" }),
            "duplicates compare after collapsing"
        );
        c.dispatch(Command::RenameProject {
            id: project,
            name: "Deep Work 2027".into(),
        })
        .unwrap();
        assert_eq!(c.projects()[0].name, "Deep Work 2027");
    }

    fn sidebar_order(c: &Controller<MemSink>, folder: Option<crate::FolderId>) -> Vec<String> {
        let meta = c.project_meta();
        let mut projects: Vec<_> = c
            .projects()
            .into_iter()
            .filter(|project| meta.get(&project.id).and_then(|meta| meta.folder) == folder)
            .collect();
        projects
            .sort_by_key(|project| (meta.get(&project.id).map_or(0, |m| m.position), project.id));
        projects
            .iter()
            .map(|project| project.name.clone())
            .collect()
    }

    #[test]
    fn new_projects_go_to_the_end_and_move_project_reorders_with_undo() {
        let mut c = empty_controller();
        let a = add_project(&mut c, "A");
        let b = add_project(&mut c, "B");
        let d = add_project(&mut c, "D");
        assert_eq!(sidebar_order(&c, None), ["A", "B", "D"]);

        c.dispatch(Command::MoveProject {
            id: d,
            folder: None,
            before: Some(a),
        })
        .unwrap();
        assert_eq!(sidebar_order(&c, None), ["D", "A", "B"]);
        c.dispatch(Command::MoveProject {
            id: d,
            folder: None,
            before: None,
        })
        .unwrap();
        assert_eq!(sidebar_order(&c, None), ["A", "B", "D"], "None goes last");

        c.dispatch(Command::MoveProject {
            id: b,
            folder: None,
            before: Some(a),
        })
        .unwrap();
        assert_eq!(sidebar_order(&c, None), ["B", "A", "D"]);
        assert_eq!(c.undo().unwrap().label, "move project");
        assert_eq!(sidebar_order(&c, None), ["A", "B", "D"]);
        c.redo().unwrap();
        assert_eq!(sidebar_order(&c, None), ["B", "A", "D"]);

        let before = c.sink().events().len();
        c.dispatch(Command::MoveProject {
            id: b,
            folder: None,
            before: Some(a),
        })
        .unwrap();
        assert_eq!(c.sink().events().len(), before, "no move, no event");
    }

    #[test]
    fn move_project_into_a_folder_files_it_in_place_and_undo_unfiles() {
        let mut c = empty_controller();
        let Change::FolderCreated(work) = c
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap()
        else {
            panic!("expected a folder");
        };
        let hiring = add_project(&mut c, "Hiring");
        let launch = add_project(&mut c, "Launch");
        let garden = add_project(&mut c, "Garden");
        for project in [hiring, launch] {
            c.dispatch(Command::SetProjectFolder {
                project,
                folder: Some(work),
            })
            .unwrap();
        }
        c.dispatch(Command::MoveProject {
            id: garden,
            folder: Some(work),
            before: Some(launch),
        })
        .unwrap();
        assert_eq!(
            sidebar_order(&c, Some(work)),
            ["Hiring", "Garden", "Launch"]
        );
        assert_eq!(sidebar_order(&c, None), Vec::<String>::new());

        c.undo().unwrap();
        assert_eq!(sidebar_order(&c, Some(work)), ["Hiring", "Launch"]);
        assert_eq!(sidebar_order(&c, None), ["Garden"]);

        assert_eq!(
            c.dispatch(Command::MoveProject {
                id: garden,
                folder: None,
                before: Some(hiring),
            }),
            Ok(Change::ProjectFiled(garden)),
            "a neighbour in another folder is ignored"
        );
        assert_eq!(sidebar_order(&c, None), ["Garden"]);
    }

    #[test]
    fn move_section_to_places_it_and_clamps() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let a = add_section(&mut c, project, "A");
        add_section(&mut c, project, "B");
        let d = add_section(&mut c, project, "D");
        c.dispatch(Command::MoveSectionTo { id: d, position: 0 })
            .unwrap();
        assert_eq!(section_names(&c, project), ["D", "A", "B"]);
        c.dispatch(Command::MoveSectionTo {
            id: a,
            position: 99,
        })
        .unwrap();
        assert_eq!(section_names(&c, project), ["D", "B", "A"]);
        assert_eq!(c.undo().unwrap().label, "move section");
        assert_eq!(section_names(&c, project), ["D", "A", "B"]);
    }

    #[test]
    fn capture_files_into_spaced_project_and_section_names() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Deep work");
        let section = add_section(&mut c, project, "Next week");
        let Change::Captured(id) = c
            .dispatch(Command::Capture(
                "@deep work outline the talk #next week".into(),
            ))
            .unwrap()
        else {
            panic!("expected a capture");
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "outline the talk");
        assert_eq!(task.project_id, Some(project));
        assert_eq!(task.section_id, Some(section));
    }

    #[test]
    fn a_failed_update_leaves_the_index_and_the_event_log_untouched() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            UpdateFails::default(),
            Box::new(clock),
        );
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };

        let err = c.dispatch(Command::Complete(id));
        assert!(matches!(err, Err(DomainError::Persistence(_))));
        assert_eq!(c.get(id).unwrap().state, State::Inbox);
        assert_eq!(c.sink().inner().stored(id).unwrap().state, State::Inbox);
        assert_eq!(c.sink().inner().events().len(), 1);
    }

    #[test]
    fn commands_naming_an_unknown_task_are_not_found() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let ghost = TaskId::new();

        assert_eq!(
            c.dispatch(Command::Complete(ghost)),
            Err(DomainError::NotFound(ghost))
        );
        assert_eq!(
            c.dispatch(Command::Drop(ghost)),
            Err(DomainError::NotFound(ghost))
        );
        assert_eq!(
            c.dispatch(Command::Snooze {
                id: ghost,
                until: ts(100)
            }),
            Err(DomainError::NotFound(ghost))
        );
        assert_eq!(c.sink().events().len(), 0);
        assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
    }

    #[test]
    fn an_invalid_transition_changes_nothing() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::Complete(id)).unwrap();

        let err = c.dispatch(Command::Complete(id));
        assert!(matches!(err, Err(DomainError::InvalidTransition { .. })));
        assert_eq!(c.sink().stored(id).unwrap().state, State::Done);
        assert_eq!(c.sink().events().len(), 2);
    }

    #[test]
    fn a_rejected_capture_persists_nothing() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));

        let err = c.dispatch(Command::Capture(" !p1 ".into()));
        assert_eq!(err, Err(DomainError::EmptyTitle));
        assert_eq!(c.sink().events().len(), 0);
        assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
    }

    #[test]
    fn new_seeds_the_index_and_tasks_delegates_to_the_index() {
        let mut done = Task::new("done", ts(1)).unwrap();
        done.complete(ts(2)).unwrap();
        let inbox = Task::new("inbox", ts(1)).unwrap();
        let c = controller_with(
            vec![done.clone(), inbox.clone()],
            FixedClock::at(date(2026, 11, 25)),
        );

        assert_eq!(c.get(inbox.id), Some(inbox));
        assert_eq!(c.get(TaskId::new()), None);

        let q = Query {
            states: vec![State::Done],
            ..q_at(ts(10))
        };
        let titles: Vec<&str> = c.tasks(&q).iter().map(|task| task.title.as_str()).collect();
        assert_eq!(titles, ["done"]);
    }

    #[test]
    fn today_delegates_to_the_injected_clock() {
        let c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        assert_eq!(c.today(), date(2026, 11, 25));
    }

    #[test]
    fn local_minute_of_day_uses_the_clock_zone() {
        let day = date(2026, 11, 25);
        let c = controller_with(
            vec![],
            FixedClock {
                now: ts_within(day, 13, 45),
                date: day,
            },
        );
        assert_eq!(c.local_minute_of_day(), 13 * 60 + 45);
        assert_eq!(
            c.local_instant_at(day, 13 * 60 + 45),
            Some(ts_within(day, 13, 45))
        );
        assert_eq!(
            c.local_instant_at(day, u16::MAX),
            Some(ts_within(day, 23, 59))
        );
    }

    #[test]
    fn inbox_queue_is_oldest_first_and_hides_future_snoozes() {
        let clock = SharedClock::at(date(2026, 11, 25));
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(clock.clone()),
        );

        let Change::Captured(_) = c.dispatch(Command::Capture("oldest".into())).unwrap() else {
            panic!("expected capture");
        };

        clock.advance(ts_within(date(2026, 11, 26), 9, 0), date(2026, 11, 26));
        let Change::Captured(snoozed) = c.dispatch(Command::Capture("snoozed".into())).unwrap()
        else {
            panic!("expected capture");
        };

        clock.advance(ts_within(date(2026, 11, 27), 9, 0), date(2026, 11, 27));
        let Change::Captured(_) = c.dispatch(Command::Capture("newest".into())).unwrap() else {
            panic!("expected capture");
        };

        c.dispatch(Command::Snooze {
            id: snoozed,
            until: ts_within(date(2026, 11, 28), 9, 0),
        })
        .unwrap();

        let titles: Vec<&str> = c
            .inbox_queue()
            .iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, ["oldest", "newest"]);

        clock.advance(ts_within(date(2026, 11, 28), 9, 0), date(2026, 11, 28));
        let titles: Vec<&str> = c
            .inbox_queue()
            .iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, ["oldest", "snoozed", "newest"]);
    }

    #[test]
    fn accept_moves_inbox_to_active_without_starting() {
        let (mut c, id) = one_inbox_task();
        assert_eq!(
            c.dispatch(Command::Accept(id)).unwrap(),
            Change::Accepted(id)
        );

        let task = c.get(id).unwrap();
        assert_eq!(task.state, State::Active);
        assert_eq!(task.started_at, None);
        assert_eq!(task.updated_at, test_clock().now);

        let events = c.sink().events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].kind, EventKind::Triaged);
        assert_eq!(events[1].before.as_ref().unwrap()["state"], "inbox");
        assert_eq!(events[1].after.as_ref().unwrap()["state"], "active");
    }

    #[test]
    fn accept_rejects_a_task_that_is_not_in_the_inbox() {
        let (mut c, id) = one_inbox_task();
        c.dispatch(Command::Accept(id)).unwrap();
        let before = c.get(id).unwrap();

        let err = c.dispatch(Command::Accept(id));
        assert!(matches!(
            err,
            Err(DomainError::InvalidTransition {
                action: "accept",
                ..
            })
        ));
        assert_eq!(c.get(id).unwrap(), before);
        assert_eq!(c.sink().events().len(), 2);
    }

    #[test]
    fn start_activates_and_records_the_first_start() {
        let (mut c, id) = one_inbox_task();
        assert_eq!(c.dispatch(Command::Start(id)).unwrap(), Change::Started(id));

        let task = c.get(id).unwrap();
        assert_eq!(task.state, State::Active);
        assert_eq!(task.started_at, Some(test_clock().now));
        assert_eq!(task.updated_at, test_clock().now);
        assert_eq!(c.sink().events()[1].kind, EventKind::Started);
        assert_eq!(c.wip(), (1, WipCap::default()));
    }

    #[test]
    fn start_at_cap_writes_nothing() {
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: started_tasks(8),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::new(8).unwrap(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );
        let Change::Captured(id) = c.dispatch(Command::Capture("next".into())).unwrap() else {
            unreachable!()
        };
        let before = c.get(id).unwrap();
        let events_before = c.sink().events().len();

        assert!(matches!(
            c.dispatch(Command::Start(id)),
            Err(DomainError::WipLimit { cap: 8, started: 8 })
        ));
        assert_eq!(c.get(id).unwrap(), before);
        assert_eq!(c.sink().events().len(), events_before);
    }

    #[test]
    fn start_below_the_cap_is_allowed() {
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: started_tasks(7),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::new(8).unwrap(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );
        let Change::Captured(id) = c.dispatch(Command::Capture("next".into())).unwrap() else {
            unreachable!()
        };

        assert_eq!(c.dispatch(Command::Start(id)).unwrap(), Change::Started(id));
        assert_eq!(c.wip(), (8, WipCap::new(8).unwrap()));
    }

    #[test]
    fn start_reports_a_terminal_state_before_the_cap() {
        let mut done = started_task();
        done.complete(ts(30)).unwrap();
        let done_id = done.id;
        let mut tasks = started_tasks(8);
        tasks.push(done);
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::new(8).unwrap(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );

        assert_eq!(
            c.dispatch(Command::Start(done_id)),
            Err(DomainError::InvalidTransition {
                action: "start",
                state: State::Done
            })
        );
        assert_eq!(c.sink().events().len(), 0);
        assert_eq!(c.get(done_id).unwrap().state, State::Done);
    }

    #[test]
    fn wip_ignores_unstarted_and_finished_tasks() {
        let mut unstarted = Task::new("active but unstarted", ts(10)).unwrap();
        unstarted.state = State::Active;
        let mut done = started_task();
        done.complete(ts(30)).unwrap();
        let c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![started_task(), started_task(), unstarted, done],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::new(4).unwrap(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );
        assert_eq!(c.wip(), (2, WipCap::new(4).unwrap()));
    }

    #[test]
    fn section_from_another_project_is_rejected() {
        let mut c = empty_controller();
        let alpha = add_project(&mut c, "Alpha");
        let beta = add_project(&mut c, "Beta");
        let alpha_ops = add_section(&mut c, alpha, "Ops");
        let beta_ops = add_section(&mut c, beta, "Ops");
        let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::AssignProject {
            id,
            project: Some(alpha),
        })
        .unwrap();
        let before = c.get(id).unwrap();
        let events_before = c.sink().events().len();

        assert_eq!(
            c.dispatch(Command::AssignSection {
                id,
                section: Some(beta_ops)
            }),
            Err(DomainError::SectionProjectMismatch)
        );
        assert_eq!(c.get(id).unwrap(), before);
        assert_eq!(c.sink().events().len(), events_before);

        c.dispatch(Command::AssignSection {
            id,
            section: Some(alpha_ops),
        })
        .unwrap();
        let task = c.get(id).unwrap();
        assert_eq!(task.project_id, Some(alpha));
        assert_eq!(task.section_id, Some(alpha_ops));
    }

    #[test]
    fn assigning_a_section_needs_the_task_in_that_project() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let section = add_section(&mut c, project, "Ops");
        let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
            unreachable!()
        };

        assert_eq!(
            c.dispatch(Command::AssignSection {
                id,
                section: Some(section)
            }),
            Err(DomainError::SectionProjectMismatch)
        );
        assert_eq!(c.get(id).unwrap().project_id, None);
    }

    #[test]
    fn assigning_an_unknown_section_is_reported() {
        let (mut c, id) = one_inbox_task();
        let ghost = SectionId::new();
        assert_eq!(
            c.dispatch(Command::AssignSection {
                id,
                section: Some(ghost)
            }),
            Err(DomainError::SectionNotFound(ghost))
        );
    }

    #[test]
    fn clearing_a_section_keeps_the_project() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let section = add_section(&mut c, project, "Ops");
        let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::AssignProject {
            id,
            project: Some(project),
        })
        .unwrap();
        c.dispatch(Command::AssignSection {
            id,
            section: Some(section),
        })
        .unwrap();

        c.dispatch(Command::AssignSection { id, section: None })
            .unwrap();
        let task = c.get(id).unwrap();
        assert_eq!(task.project_id, Some(project));
        assert_eq!(task.section_id, None);
    }

    #[test]
    fn capture_today_dates_the_task_today_unless_the_text_dates_it() {
        let mut c = empty_controller();
        let capture = |c: &mut Controller<MemSink>, text: &str| {
            let Change::Captured(id) = c.dispatch(Command::CaptureToday(text.into())).unwrap()
            else {
                unreachable!()
            };
            c.get(id).unwrap()
        };
        let plain = capture(&mut c, "call the bank");
        assert_eq!(plain.due_on, Some(date(2026, 11, 25)), "today by default");
        assert_eq!(plain.title, "call the bank");
        let dated = capture(&mut c, "call the bank ~fri");
        assert_eq!(
            dated.due_on,
            Some(date(2026, 11, 27)),
            "the text's own date wins"
        );
        let late = capture(&mut c, "file taxes ^2026-11-24");
        assert_eq!(late.due_on, None, "an earlier hard due date wins (R17)");
        let ahead = capture(&mut c, "file taxes again ^2026-12-01");
        assert_eq!(ahead.due_on, Some(date(2026, 11, 25)));

        let Change::Captured(id) = c.dispatch(Command::Capture("no default".into())).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(
            c.get(id).unwrap().due_on,
            None,
            "plain capture stays undated"
        );
    }

    #[test]
    fn capture_in_files_the_task_in_the_composer_s_project_and_keeps_it_in_triage() {
        let mut c = empty_controller();
        let work = add_project(&mut c, "Work");
        let Change::Captured(id) = c
            .dispatch(Command::CaptureIn {
                input: "write plan !p2".into(),
                project: work,
            })
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "write plan");
        assert_eq!(task.project_id, Some(work));
        assert_eq!(task.state, State::Inbox);
    }

    #[test]
    fn capture_in_lets_an_explicit_project_token_win() {
        let mut c = empty_controller();
        let work = add_project(&mut c, "Work");
        let home = add_project(&mut c, "Home");
        let Change::Captured(id) = c
            .dispatch(Command::CaptureIn {
                input: "buy milk @home".into(),
                project: work,
            })
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(c.get(id).unwrap().project_id, Some(home));
    }

    #[test]
    fn capture_in_resolves_sections_inside_the_default_project() {
        let mut c = empty_controller();
        let work = add_project(&mut c, "Work");
        let home = add_project(&mut c, "Home");
        let ops = add_section(&mut c, work, "Ops");
        add_section(&mut c, home, "Ops");
        let Change::Captured(id) = c
            .dispatch(Command::CaptureIn {
                input: "rotate keys #ops".into(),
                project: work,
            })
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "rotate keys");
        assert_eq!(task.project_id, Some(work));
        assert_eq!(task.section_id, Some(ops));
    }

    #[test]
    fn capture_in_refuses_archived_and_unknown_projects() {
        let mut c = empty_controller();
        let work = add_project(&mut c, "Work");
        c.dispatch(Command::ArchiveProject(work)).unwrap();
        assert_eq!(
            c.dispatch(Command::CaptureIn {
                input: "x".into(),
                project: work,
            }),
            Err(DomainError::ArchivedProject)
        );
        let ghost = ProjectId::new();
        assert_eq!(
            c.dispatch(Command::CaptureIn {
                input: "x".into(),
                project: ghost,
            }),
            Err(DomainError::ProjectNotFound(ghost))
        );
    }

    #[test]
    fn capture_in_redacts_its_text_in_debug_output() {
        let project = ProjectId::new();
        let shown = format!(
            "{:?}",
            Command::CaptureIn {
                input: "private salary review".into(),
                project,
            }
        );
        assert!(!shown.contains("salary"), "{shown}");
    }

    #[test]
    fn assign_project_clears_the_section_and_archived_projects_are_refused() {
        let mut c = empty_controller();
        let work = add_project(&mut c, "Work");
        let home = add_project(&mut c, "Home");
        let ops = add_section(&mut c, work, "Ops");
        let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::AssignProject {
            id,
            project: Some(work),
        })
        .unwrap();
        c.dispatch(Command::AssignSection {
            id,
            section: Some(ops),
        })
        .unwrap();
        c.dispatch(Command::AssignProject {
            id,
            project: Some(home),
        })
        .unwrap();
        let task = c.get(id).unwrap();
        assert_eq!(task.project_id, Some(home));
        assert_eq!(task.section_id, None);

        c.dispatch(Command::ArchiveProject(home)).unwrap();
        let before = c.get(id).unwrap();
        assert_eq!(
            c.dispatch(Command::AssignProject {
                id,
                project: Some(home)
            }),
            Err(DomainError::ArchivedProject)
        );
        assert_eq!(c.get(id).unwrap(), before);
    }

    #[test]
    fn assigning_a_project_that_does_not_exist_is_reported() {
        let (mut c, id) = one_inbox_task();
        let ghost = ProjectId::new();
        assert_eq!(
            c.dispatch(Command::AssignProject {
                id,
                project: Some(ghost)
            }),
            Err(DomainError::ProjectNotFound(ghost))
        );
    }

    #[test]
    fn clearing_the_project_clears_the_section() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let section = add_section(&mut c, project, "Ops");
        let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::AssignProject {
            id,
            project: Some(project),
        })
        .unwrap();
        c.dispatch(Command::AssignSection {
            id,
            section: Some(section),
        })
        .unwrap();

        c.dispatch(Command::AssignProject { id, project: None })
            .unwrap();
        let task = c.get(id).unwrap();
        assert_eq!(task.project_id, None);
        assert_eq!(task.section_id, None);
    }

    #[test]
    fn set_priority_persists_a_priority_changed_event() {
        let (mut c, id) = one_inbox_task();
        assert_eq!(
            c.dispatch(Command::SetPriority {
                id,
                priority: Priority::P1
            })
            .unwrap(),
            Change::Updated(id)
        );
        assert_eq!(c.get(id).unwrap().priority, Priority::P1);
        assert_eq!(c.sink().stored(id).unwrap().priority, Priority::P1);

        let events = c.sink().events();
        assert_eq!(events[1].kind, EventKind::PriorityChanged);
        assert_eq!(events[1].before.as_ref().unwrap()["priority"], "P4");
        assert_eq!(events[1].after.as_ref().unwrap()["priority"], "P1");
    }

    #[test]
    fn set_due_today_uses_the_same_local_calendar_as_the_command_instant() {
        let (mut c, id) = one_inbox_task();
        assert_eq!(
            c.dispatch(Command::SetDueToday(id)).unwrap(),
            Change::Updated(id)
        );
        let task = c.get(id).unwrap();
        assert_eq!(task.due_on, Some(date(2026, 11, 25)));
        assert_eq!(task.updated_at, test_clock().now);
        assert_eq!(c.sink().events()[1].kind, EventKind::DueChanged);
    }

    #[test]
    fn set_due_today_yields_to_an_earlier_deadline() {
        let mut c = empty_controller();
        let Change::Captured(overdue) = c
            .dispatch(Command::Capture("overdue ^2026-11-24".into()))
            .unwrap()
        else {
            unreachable!()
        };
        c.dispatch(Command::SetDueToday(overdue)).unwrap();
        let task = c.get(overdue).unwrap();
        assert_eq!(task.due_on, None, "an earlier deadline wins (R17)");
        assert_eq!(task.deadline_on, Some(date(2026, 11, 24)));
        assert_eq!(
            c.sink().events().last().unwrap().after.as_ref().unwrap()["due_on"],
            serde_json::Value::Null
        );

        let Change::Captured(future) = c
            .dispatch(Command::Capture("future ^2026-12-01".into()))
            .unwrap()
        else {
            unreachable!()
        };
        c.dispatch(Command::SetDueToday(future)).unwrap();
        let task = c.get(future).unwrap();
        assert_eq!(task.due_on, Some(date(2026, 11, 25)));
        assert_eq!(task.deadline_on, Some(date(2026, 12, 1)));
    }

    #[test]
    fn set_due_on_sets_clears_refuses_past_the_deadline_and_undoes() {
        let mut c = empty_controller();
        let Change::Captured(id) = c
            .dispatch(Command::Capture("pay rent ^2026-12-05".into()))
            .unwrap()
        else {
            unreachable!()
        };
        c.dispatch(Command::SetDueOn {
            id,
            due_on: Some(date(2026, 12, 3)),
        })
        .unwrap();
        assert_eq!(c.get(id).unwrap().due_on, Some(date(2026, 12, 3)));
        assert_eq!(
            c.dispatch(Command::SetDueOn {
                id,
                due_on: Some(date(2026, 12, 9)),
            }),
            Err(DomainError::DueAfterDeadline {
                due_on: date(2026, 12, 9),
                deadline_on: date(2026, 12, 5),
            })
        );
        assert_eq!(
            c.get(id).unwrap().due_on,
            Some(date(2026, 12, 3)),
            "a refusal changes nothing"
        );
        c.dispatch(Command::SetDueOn { id, due_on: None }).unwrap();
        assert_eq!(c.get(id).unwrap().due_on, None);
        assert_eq!(c.undo().unwrap().label, "set due date");
        assert_eq!(c.get(id).unwrap().due_on, Some(date(2026, 12, 3)));

        let events = c.sink().events().len();
        c.dispatch(Command::SetDueOn {
            id,
            due_on: Some(date(2026, 12, 3)),
        })
        .unwrap();
        assert_eq!(
            c.sink().events().len(),
            events,
            "the same date writes nothing"
        );
    }

    #[test]
    fn set_deadline_on_clears_a_later_due_date_and_can_be_cleared() {
        let mut c = empty_controller();
        let Change::Captured(id) = c
            .dispatch(Command::Capture("ship ~2026-12-10".into()))
            .unwrap()
        else {
            unreachable!()
        };
        c.dispatch(Command::SetDeadlineOn {
            id,
            deadline_on: Some(date(2026, 12, 20)),
        })
        .unwrap();
        let task = c.get(id).unwrap();
        assert_eq!(
            (task.due_on, task.deadline_on),
            (Some(date(2026, 12, 10)), Some(date(2026, 12, 20)))
        );
        c.dispatch(Command::SetDeadlineOn {
            id,
            deadline_on: Some(date(2026, 12, 4)),
        })
        .unwrap();
        let task = c.get(id).unwrap();
        assert_eq!(
            (task.due_on, task.deadline_on),
            (None, Some(date(2026, 12, 4))),
            "an earlier deadline wins (R17)"
        );
        c.dispatch(Command::SetDeadlineOn {
            id,
            deadline_on: None,
        })
        .unwrap();
        assert_eq!(c.get(id).unwrap().deadline_on, None);
        assert_eq!(c.undo().unwrap().label, "set hard due date");
        assert_eq!(c.get(id).unwrap().deadline_on, Some(date(2026, 12, 4)));
    }

    #[test]
    fn edit_task_writes_one_event_and_one_undo_entry() {
        let task = active_candidate("draft", Priority::P4, Kind::Admin);
        let original = task.clone();
        let id = task.id;
        let mut c = controller_with(vec![task], test_clock());
        let project = add_project(&mut c, "Home");
        let section = add_section(&mut c, project, "Kitchen");
        let events_before = c.sink().events().len();

        c.dispatch(Command::EditTask {
            id,
            title: "  rewrite the draft  ".into(),
            notes: Some("  two paragraphs\n\nwith detail  ".into()),
            project: Some(project),
            section: Some(section),
            priority: Priority::P1,
            due_on: Some(date(2026, 12, 2)),
            deadline_on: Some(date(2026, 12, 4)),
        })
        .unwrap();

        let edited = c.get(id).unwrap();
        assert_eq!(edited.title, "rewrite the draft");
        assert_eq!(
            edited.notes.as_deref(),
            Some("two paragraphs\n\nwith detail")
        );
        assert_eq!(edited.project_id, Some(project));
        assert_eq!(edited.section_id, Some(section));
        assert_eq!(edited.priority, Priority::P1);
        assert_eq!(edited.due_on, Some(date(2026, 12, 2)));
        assert_eq!(edited.deadline_on, Some(date(2026, 12, 4)));
        assert_eq!(c.sink().events().len(), events_before + 1);
        assert_eq!(
            c.sink().events().last().unwrap().kind,
            EventKind::TaskEdited
        );
        assert_eq!(c.sink().undo_entries(10).len(), 1);
        c.undo().unwrap();
        assert_eq!(c.get(id).unwrap(), original);
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "one refusal case per block reads clearest as a single table of the command's guards"
    )]
    fn edit_task_refuses_invalid_input_and_writes_nothing() {
        fn fresh() -> (Controller<MemSink>, TaskId, Task) {
            let task = active_candidate("draft", Priority::P4, Kind::Admin);
            let id = task.id;
            let original = task.clone();
            (controller_with(vec![task], test_clock()), id, original)
        }

        // Empty or whitespace-only title.
        let (mut c, id, original) = fresh();
        assert_eq!(
            c.dispatch(Command::EditTask {
                id,
                title: "   ".into(),
                notes: None,
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            }),
            Err(DomainError::EmptyTitle)
        );
        assert_eq!(c.get(id).unwrap(), original);

        // A 501-grapheme title.
        let (mut c, id, original) = fresh();
        assert!(matches!(
            c.dispatch(Command::EditTask {
                id,
                title: "x".repeat(501),
                notes: None,
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            }),
            Err(DomainError::TitleTooLong { .. })
        ));
        assert_eq!(c.get(id).unwrap(), original);

        // 10_001-grapheme notes.
        let (mut c, id, original) = fresh();
        assert!(matches!(
            c.dispatch(Command::EditTask {
                id,
                title: "draft".into(),
                notes: Some("x".repeat(10_001)),
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            }),
            Err(DomainError::NotesTooLong { .. })
        ));
        assert_eq!(c.get(id).unwrap(), original);

        // A 500-emoji title is accepted; a 501-emoji title is refused. The
        // family emoji is one grapheme cluster but many bytes, proving the
        // count is graphemes, not bytes.
        let (mut c, id, _) = fresh();
        c.dispatch(Command::EditTask {
            id,
            title: "👨‍👩‍👧‍👦".repeat(500),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        })
        .unwrap();
        let (mut c, id, original) = fresh();
        assert!(matches!(
            c.dispatch(Command::EditTask {
                id,
                title: "👨‍👩‍👧‍👦".repeat(501),
                notes: None,
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            }),
            Err(DomainError::TitleTooLong { .. })
        ));
        assert_eq!(c.get(id).unwrap(), original);

        // An archived project.
        let (mut c, id, original) = fresh();
        let project = add_project(&mut c, "Old");
        c.dispatch(Command::ArchiveProject(project)).unwrap();
        assert_eq!(
            c.dispatch(Command::EditTask {
                id,
                title: "draft".into(),
                notes: None,
                project: Some(project),
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            }),
            Err(DomainError::ArchivedProject)
        );
        assert_eq!(c.get(id).unwrap(), original);

        // A section belonging to another project.
        let (mut c, id, original) = fresh();
        let alpha = add_project(&mut c, "Alpha");
        let beta = add_project(&mut c, "Beta");
        let section = add_section(&mut c, alpha, "Ops");
        assert_eq!(
            c.dispatch(Command::EditTask {
                id,
                title: "draft".into(),
                notes: None,
                project: Some(beta),
                section: Some(section),
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            }),
            Err(DomainError::SectionProjectMismatch)
        );
        assert_eq!(c.get(id).unwrap(), original);

        // A due date after the deadline.
        let (mut c, id, original) = fresh();
        assert_eq!(
            c.dispatch(Command::EditTask {
                id,
                title: "draft".into(),
                notes: None,
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: Some(date(2026, 12, 5)),
                deadline_on: Some(date(2026, 12, 4)),
            }),
            Err(DomainError::DueAfterDeadline {
                due_on: date(2026, 12, 5),
                deadline_on: date(2026, 12, 4),
            })
        );
        assert_eq!(c.get(id).unwrap(), original);

        // An unknown task id.
        let mut c = empty_controller();
        assert!(matches!(
            c.dispatch(Command::EditTask {
                id: TaskId::new(),
                title: "draft".into(),
                notes: None,
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            }),
            Err(DomainError::NotFound(_))
        ));
    }

    #[test]
    fn edit_task_auto_holds_an_urgent_edit_like_set_priority() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 660, BlockKind::Admin);
        let task = active_candidate("urgent", Priority::P2, Kind::Admin);
        let mut c = controller_with_templates(
            vec![task.clone()],
            vec![block],
            Vec::new(),
            Vec::new(),
            SharedClock::at(day),
        );

        c.dispatch(Command::EditTask {
            id: task.id,
            title: "urgent".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P1,
            due_on: None,
            deadline_on: None,
        })
        .unwrap();

        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].task_id, task.id);
        let kinds: Vec<EventKind> = c.sink().events().iter().map(|event| event.kind).collect();
        assert!(kinds.contains(&EventKind::TaskEdited));
        assert!(kinds.contains(&EventKind::HeldArrived));

        c.undo().unwrap();
        assert_eq!(c.get(task.id).unwrap().priority, Priority::P2);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);

        c.redo().unwrap();
        assert_eq!(c.get(task.id).unwrap().priority, Priority::P1);
        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].task_id, task.id);
    }

    #[test]
    fn saving_an_unchanged_edit_writes_nothing() {
        let task = active_candidate("draft", Priority::P4, Kind::Admin);
        let id = task.id;
        let mut c = controller_with(vec![task], test_clock());
        let events_before = c.sink().events().len();
        let journal_before = c.sink().journal().len();
        let updated_before = c.get(id).unwrap().updated_at;

        assert_eq!(
            c.dispatch(Command::EditTask {
                id,
                title: "draft".into(),
                notes: None,
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            })
            .unwrap(),
            Change::Updated(id)
        );
        assert_eq!(c.sink().events().len(), events_before);
        assert_eq!(c.sink().journal().len(), journal_before);
        assert_eq!(c.get(id).unwrap().updated_at, updated_before);
    }

    #[test]
    fn saving_an_unchanged_edit_after_the_clock_moves_writes_nothing() {
        let task = active_candidate("draft", Priority::P4, Kind::Admin);
        let id = task.id;
        // The task's `updated_at` is 09:00 (from `active_candidate`); make the
        // controller's now later so a timestamp-blind comparison would wrongly
        // report a change and write a spurious event and undo entry.
        let clock = FixedClock {
            now: ts_within(date(2026, 11, 25), 11, 0),
            date: date(2026, 11, 25),
        };
        let mut c = controller_with(vec![task], clock);
        let events_before = c.sink().events().len();
        let journal_before = c.sink().journal().len();
        let updated_before = c.get(id).unwrap().updated_at;

        assert_eq!(
            c.dispatch(Command::EditTask {
                id,
                title: "draft".into(),
                notes: None,
                project: None,
                section: None,
                priority: Priority::P4,
                due_on: None,
                deadline_on: None,
            })
            .unwrap(),
            Change::Updated(id)
        );
        assert_eq!(c.sink().events().len(), events_before);
        assert_eq!(c.sink().journal().len(), journal_before);
        assert_eq!(c.get(id).unwrap().updated_at, updated_before);
    }

    #[test]
    fn edit_task_clears_project_and_section_with_none() {
        let task = active_candidate("draft", Priority::P4, Kind::Admin);
        let id = task.id;
        let mut c = controller_with(vec![task], test_clock());
        let project = add_project(&mut c, "Home");
        let section = add_section(&mut c, project, "Kitchen");

        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: None,
            project: Some(project),
            section: Some(section),
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        })
        .unwrap();
        assert_eq!(c.get(id).unwrap().project_id, Some(project));
        assert_eq!(c.get(id).unwrap().section_id, Some(section));

        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        })
        .unwrap();
        assert_eq!(c.get(id).unwrap().project_id, None);
        assert_eq!(c.get(id).unwrap().section_id, None);
    }

    #[test]
    fn create_project_trims_the_name_and_persists_it() {
        let mut c = empty_controller();
        let id = add_project(&mut c, "  Work  ");
        let projects = c.projects();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "Work");
        assert_eq!(projects[0].id, id);
        assert_eq!(c.sink().projects()[0].name, "Work");
        assert_eq!(c.sink().events()[0].kind, EventKind::ProjectCreated);
        assert_eq!(c.sink().events()[0].task_id, None);
    }

    #[test]
    fn project_names_are_unique_ignoring_case_but_archived_names_are_reusable() {
        let mut c = empty_controller();
        let work = add_project(&mut c, "Work");
        assert_eq!(
            c.dispatch(Command::CreateProject {
                name: "wOrK".into()
            }),
            Err(DomainError::DuplicateName { entity: "project" })
        );

        c.dispatch(Command::ArchiveProject(work)).unwrap();
        let replacement = add_project(&mut c, "work");
        assert_ne!(replacement, work);
        assert_eq!(c.projects().len(), 2);
    }

    #[test]
    fn create_project_rejects_blank_and_overlong_names() {
        let mut c = empty_controller();
        assert_eq!(
            c.dispatch(Command::CreateProject { name: "   ".into() }),
            Err(DomainError::EmptyName)
        );
        assert!(matches!(
            c.dispatch(Command::CreateProject {
                name: "é".repeat(101)
            }),
            Err(DomainError::NameTooLong { .. })
        ));
        assert_eq!(c.projects().len(), 0);
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn create_section_requires_an_active_project_and_a_unique_name() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let first = add_section(&mut c, project, "Now");
        let second = add_section(&mut c, project, "Later");
        let sections = c.sections();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].position, 0);
        assert_eq!(sections[1].position, 1);
        assert_eq!(sections[0].id, first);
        assert_eq!(sections[1].id, second);

        assert_eq!(
            c.dispatch(Command::CreateSection {
                project,
                name: "nOW".into()
            }),
            Err(DomainError::DuplicateName { entity: "section" })
        );

        let ghost = ProjectId::new();
        assert_eq!(
            c.dispatch(Command::CreateSection {
                project: ghost,
                name: "Now".into()
            }),
            Err(DomainError::ProjectNotFound(ghost))
        );

        c.dispatch(Command::ArchiveProject(project)).unwrap();
        assert_eq!(
            c.dispatch(Command::CreateSection {
                project,
                name: "Now".into()
            }),
            Err(DomainError::ArchivedProject)
        );
    }

    fn section_names(c: &Controller<MemSink>, project: ProjectId) -> Vec<String> {
        let mut sections: Vec<&Section> = c
            .sections()
            .into_iter()
            .filter(|section| section.project_id == project)
            .collect();
        sections.sort_by_key(|section| (section.position, section.id));
        sections
            .iter()
            .map(|section| section.name.clone())
            .collect()
    }

    #[test]
    fn insert_section_places_the_new_section_after_its_neighbour() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let now = add_section(&mut c, project, "Now");
        let later = add_section(&mut c, project, "Later");

        c.dispatch(Command::InsertSection {
            project,
            name: "Soon".into(),
            after: Some(now),
        })
        .unwrap();
        assert_eq!(section_names(&c, project), ["Now", "Soon", "Later"]);

        c.dispatch(Command::InsertSection {
            project,
            name: "Inbox".into(),
            after: None,
        })
        .unwrap();
        c.dispatch(Command::InsertSection {
            project,
            name: "Someday".into(),
            after: Some(later),
        })
        .unwrap();
        assert_eq!(
            section_names(&c, project),
            ["Inbox", "Now", "Soon", "Later", "Someday"]
        );
        let mut positions: Vec<u32> = c
            .sections()
            .into_iter()
            .map(|section| section.position)
            .collect();
        positions.sort_unstable();
        assert_eq!(positions, [0, 1, 2, 3, 4], "renumbered densely");
    }

    #[test]
    fn insert_section_refuses_duplicates_and_a_missing_neighbour() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        add_section(&mut c, project, "Now");
        assert_eq!(
            c.dispatch(Command::InsertSection {
                project,
                name: "now".into(),
                after: None,
            }),
            Err(DomainError::DuplicateName { entity: "section" })
        );
        let ghost = SectionId::new();
        assert_eq!(
            c.dispatch(Command::InsertSection {
                project,
                name: "Later".into(),
                after: Some(ghost),
            }),
            Err(DomainError::SectionNotFound(ghost))
        );
        assert_eq!(section_names(&c, project), ["Now"]);
    }

    #[test]
    fn the_same_section_name_is_allowed_in_another_project() {
        let mut c = empty_controller();
        let alpha = add_project(&mut c, "Alpha");
        let beta = add_project(&mut c, "Beta");
        add_section(&mut c, alpha, "Ops");
        add_section(&mut c, beta, "ops");
        assert_eq!(c.sections().len(), 2);
    }

    #[test]
    fn create_person_persists_the_handle_and_rejects_duplicates() {
        let mut c = empty_controller();
        let Change::PersonCreated(id) = c
            .dispatch(Command::CreatePerson {
                name: "  Priya  ".into(),
                handle: Some("@priya".into()),
            })
            .unwrap()
        else {
            unreachable!()
        };
        let persons = c.persons();
        assert_eq!(persons.len(), 1);
        assert_eq!(persons[0].id, id);
        assert_eq!(persons[0].name, "Priya");
        assert_eq!(persons[0].handle.as_deref(), Some("@priya"));
        assert_eq!(c.sink().persons()[0].name, "Priya");
        assert_eq!(c.sink().events()[0].kind, EventKind::PersonCreated);

        assert_eq!(
            c.dispatch(Command::CreatePerson {
                name: "PRIYA".into(),
                handle: None
            }),
            Err(DomainError::DuplicateName { entity: "person" })
        );
        assert_eq!(c.persons().len(), 1);
    }

    #[test]
    fn archive_project_marks_it_archived_and_keeps_tasks_attached() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::AssignProject {
            id,
            project: Some(project),
        })
        .unwrap();

        assert_eq!(
            c.dispatch(Command::ArchiveProject(project)).unwrap(),
            Change::ProjectArchived(project)
        );
        assert_eq!(c.projects()[0].archived_at, Some(test_clock().now));
        assert_eq!(c.get(id).unwrap().project_id, Some(project));
        assert_eq!(
            c.sink().projects().last().unwrap().archived_at,
            Some(test_clock().now)
        );

        let events = c.sink().events();
        assert_eq!(events.last().unwrap().kind, EventKind::ProjectArchived);
        assert!(events.last().unwrap().before.is_some());
        assert!(events.last().unwrap().after.is_some());
    }

    #[test]
    fn archive_project_is_undoable() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::AssignProject {
            id,
            project: Some(project),
        })
        .unwrap();
        c.dispatch(Command::ArchiveProject(project)).unwrap();
        assert!(c.projects()[0].is_archived());

        assert_eq!(c.undo().unwrap().label, "archive project");
        assert!(!c.projects()[0].is_archived());
        assert_eq!(c.get(id).unwrap().project_id, Some(project));
        assert!(!c.sink().projects().last().unwrap().is_archived());

        c.redo().unwrap();
        assert!(c.projects()[0].is_archived());
    }

    #[test]
    fn undoing_an_archive_after_the_name_was_reused_is_refused_then_succeeds() {
        let mut c = empty_controller();
        let work = add_project(&mut c, "Work");
        c.dispatch(Command::ArchiveProject(work)).unwrap();
        let other = add_project(&mut c, "work");
        let journal_before = c.undo.clone();
        let events_before = c.sink().events().len();

        let error = c.undo().unwrap_err();
        assert_eq!(
            error,
            DomainError::ProjectNameTaken {
                name: "Work".into()
            }
        );
        assert!(error.to_string().contains("Rename it, then undo again"));
        // Nothing moved: the project stays archived, the entry stays undoable.
        assert!(
            c.projects()
                .iter()
                .find(|p| p.id == work)
                .unwrap()
                .is_archived()
        );
        assert_eq!(c.undo, journal_before);
        assert_eq!(c.sink().events().len(), events_before);

        c.dispatch(Command::RenameProject {
            id: other,
            name: "Home".into(),
        })
        .unwrap();
        assert_eq!(c.undo().unwrap().label, "archive project");
        assert!(
            !c.projects()
                .iter()
                .find(|p| p.id == work)
                .unwrap()
                .is_archived()
        );
    }

    #[test]
    fn archiving_an_unknown_or_already_archived_project_is_safe() {
        let mut c = empty_controller();
        let ghost = ProjectId::new();
        assert_eq!(
            c.dispatch(Command::ArchiveProject(ghost)),
            Err(DomainError::ProjectNotFound(ghost))
        );

        let project = add_project(&mut c, "Work");
        c.dispatch(Command::ArchiveProject(project)).unwrap();
        let events = c.sink().events().len();
        assert_eq!(
            c.dispatch(Command::ArchiveProject(project)).unwrap(),
            Change::ProjectArchived(project)
        );
        assert_eq!(c.sink().events().len(), events);
        assert_eq!(c.projects()[0].archived_at, Some(test_clock().now));
    }

    #[test]
    fn set_wip_cap_validates_persists_and_takes_effect_immediately() {
        let mut c = empty_controller();
        assert_eq!(
            c.dispatch(Command::SetWipCap(0)),
            Err(DomainError::WipCapOutOfRange { value: 0 })
        );
        assert_eq!(
            c.dispatch(Command::SetWipCap(33)),
            Err(DomainError::WipCapOutOfRange { value: 33 })
        );
        assert_eq!(c.sink().events().len(), 0);

        assert_eq!(
            c.dispatch(Command::SetWipCap(1)).unwrap(),
            Change::WipCapSet(WipCap::new(1).unwrap())
        );
        assert_eq!(c.wip().1, WipCap::new(1).unwrap());
        assert_eq!(c.sink().setting(settings_key()), Some("1"));
        let event = &c.sink().events()[0];
        assert_eq!(event.kind, EventKind::SettingChanged);
        assert_eq!(event.before.as_ref().unwrap()["key"], settings_key());
        assert_eq!(
            event.before.as_ref().unwrap()["value"],
            WipCap::default().get()
        );
        assert_eq!(event.after.as_ref().unwrap()["key"], settings_key());
        assert_eq!(event.after.as_ref().unwrap()["value"], 1);

        let Change::Captured(first) = c.dispatch(Command::Capture("first".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::Start(first)).unwrap();
        let Change::Captured(second) = c.dispatch(Command::Capture("second".into())).unwrap()
        else {
            unreachable!()
        };
        assert!(matches!(
            c.dispatch(Command::Start(second)),
            Err(DomainError::WipLimit { cap: 1, started: 1 })
        ));
    }

    fn sample_calendar_prefs() -> CalendarPrefs {
        CalendarPrefs {
            enabled: vec![crate::calendar_events::CalendarRef {
                id: "a".into(),
                account: "G".into(),
                title: "Work".into(),
            }],
            known: Vec::new(),
            show_all_day: true,
            show_declined: false,
        }
    }

    #[test]
    fn set_calendar_prefs_persists_and_takes_effect() {
        let mut c = empty_controller();
        let prefs = sample_calendar_prefs();
        assert_eq!(
            c.dispatch(Command::SetCalendarPrefs(prefs.clone()))
                .unwrap(),
            Change::CalendarPrefsSet
        );
        assert_eq!(c.calendar_prefs(), &prefs);
        assert_eq!(
            c.sink().setting(CALENDAR_PREFS_KEY),
            Some(prefs.to_stored().as_str())
        );
        let event = &c.sink().events()[0];
        assert_eq!(event.kind, EventKind::SettingChanged);
        assert_eq!(event.after.as_ref().unwrap()["key"], CALENDAR_PREFS_KEY);
    }

    #[test]
    fn set_calendar_prefs_adds_no_undo_entry() {
        let mut c = empty_controller();
        c.dispatch(Command::Capture("first".into())).unwrap();
        let journal = c.sink().undo_entries(crate::undo::UNDO_LIMIT).len();
        let prefs = sample_calendar_prefs();
        c.dispatch(Command::SetCalendarPrefs(prefs.clone()))
            .unwrap();
        assert_eq!(
            c.sink().undo_entries(crate::undo::UNDO_LIMIT).len(),
            journal
        );
        c.undo().unwrap();
        assert_eq!(c.calendar_prefs(), &prefs);
    }

    #[test]
    fn set_calendar_prefs_keeps_redo() {
        let mut c = empty_controller();
        let Change::Captured(id) = c.dispatch(Command::Capture("first".into())).unwrap() else {
            unreachable!()
        };
        c.undo().unwrap();
        assert!(c.get(id).is_none());
        c.dispatch(Command::SetCalendarPrefs(sample_calendar_prefs()))
            .unwrap();
        c.redo().unwrap();
        assert!(c.get(id).is_some());
    }

    #[test]
    fn a_failed_entity_write_leaves_the_controller_lists_unchanged() {
        let mut c = empty_controller();
        c.sink_mut().fail_next_entity();
        assert!(matches!(
            c.dispatch(Command::CreateProject {
                name: "Work".into()
            }),
            Err(DomainError::Persistence(_))
        ));
        assert_eq!(c.projects().len(), 0);
        assert_eq!(c.sink().events().len(), 0);

        c.sink_mut().fail_next_entity();
        assert!(matches!(
            c.dispatch(Command::SetWipCap(3)),
            Err(DomainError::Persistence(_))
        ));
        assert_eq!(c.wip().1, WipCap::default());
        assert_eq!(c.sink().setting(settings_key()), None);
    }

    #[test]
    fn capture_resolves_project_and_section_names_from_the_controller() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        let section = add_section(&mut c, project, "Ops");
        let Change::Captured(id) = c
            .dispatch(Command::Capture("plan @WORK #oPs".into()))
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "plan");
        assert_eq!(task.project_id, Some(project));
        assert_eq!(task.section_id, Some(section));
    }

    #[test]
    fn capture_keeps_unknown_and_ambiguous_names_in_the_title() {
        let mut c = empty_controller();
        let Change::Captured(unknown) = c.dispatch(Command::Capture("mail @ghost".into())).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(c.get(unknown).unwrap().title, "mail @ghost");
        assert_eq!(c.get(unknown).unwrap().project_id, None);

        let mut ambiguous = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: vec![
                    Project::new("Work", ts(1)).unwrap(),
                    Project::new("work", ts(1)).unwrap(),
                ],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );
        let Change::Captured(id) = ambiguous
            .dispatch(Command::Capture("plan @work".into()))
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(ambiguous.get(id).unwrap().title, "plan @work");
        assert_eq!(ambiguous.get(id).unwrap().project_id, None);
    }

    #[test]
    fn capture_with_a_person_delegates_on_the_default_chase_date() {
        let person = Person::new("Élodie", None, ts(1)).unwrap();
        let clock = FixedClock::at(date(2026, 11, 27)); // Friday.
        let now = clock.now;
        let mut c = controller_with_people(vec![person.clone()], clock);

        let Change::Captured(id) = c
            .dispatch(Command::Capture("send the deck /to:ÉLODIE".into()))
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "send the deck");
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.assignee_id, Some(person.id));
        assert_eq!(task.delegated_at, Some(now));
        assert_eq!(task.chase_on, Some(date(2026, 12, 1)));

        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::Captured);
        assert_eq!(
            events[0]
                .after
                .as_ref()
                .and_then(|snapshot| snapshot.get("state")),
            Some(&serde_json::json!("waiting"))
        );
    }

    #[test]
    fn capture_keeps_an_unknown_person_token_in_the_title() {
        let mut c = empty_controller();
        let Change::Captured(id) = c
            .dispatch(Command::Capture("mail /to:ghost".into()))
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "mail /to:ghost");
        assert_eq!(task.state, State::Inbox);
        assert_eq!(task.assignee_id, None);
        assert_eq!(c.sink().events().len(), 1);
    }

    #[test]
    fn capture_rejects_a_person_name_shared_by_two_records() {
        let mut persons = vec![
            Person::new("Priya", None, ts(1)).unwrap(),
            Person::new("PRIYA", None, ts(1)).unwrap(),
        ];
        // Distinct records with names that fold to the same key: the resolver
        // must report ambiguity rather than pick one.
        persons[1].name = "priya".into();
        let mut c = controller_with_people(persons, test_clock());

        let Change::Captured(id) = c
            .dispatch(Command::Capture("mail /to:priya".into()))
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "mail /to:priya");
        assert_eq!(task.state, State::Inbox);
        assert_eq!(task.assignee_id, None);
    }

    #[test]
    fn capture_ignores_archived_projects_and_their_sections() {
        let mut c = empty_controller();
        let project = add_project(&mut c, "Work");
        add_section(&mut c, project, "Ops");
        c.dispatch(Command::ArchiveProject(project)).unwrap();

        let Change::Captured(id) = c
            .dispatch(Command::Capture("plan @work #ops".into()))
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.title, "plan @work #ops");
        assert_eq!(task.project_id, None);
        assert_eq!(task.section_id, None);
    }

    #[test]
    fn set_resolver_source_replaces_the_entities_capture_resolves() {
        let mut c = empty_controller();
        let project = Project::new("Work", ts(1)).unwrap();
        let section = Section::new(project.id, "Ops", 0).unwrap();
        c.set_resolver_source(vec![project.clone()], vec![section.clone()]);

        let Change::Captured(id) = c
            .dispatch(Command::Capture("plan @work #ops".into()))
            .unwrap()
        else {
            unreachable!()
        };
        let task = c.get(id).unwrap();
        assert_eq!(task.project_id, Some(project.id));
        assert_eq!(task.section_id, Some(section.id));
    }

    #[test]
    fn new_task_commands_on_an_unknown_task_are_not_found() {
        let mut c = empty_controller();
        let ghost = TaskId::new();
        for command in [
            Command::Accept(ghost),
            Command::Start(ghost),
            Command::AssignProject {
                id: ghost,
                project: None,
            },
            Command::AssignSection {
                id: ghost,
                section: None,
            },
            Command::SetPriority {
                id: ghost,
                priority: Priority::P2,
            },
            Command::SetDueToday(ghost),
        ] {
            assert_eq!(
                c.dispatch(command),
                Err(DomainError::NotFound(ghost)),
                "command should report the unknown task"
            );
        }
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn accept_plan_writes_block_and_order_for_every_item() {
        let day = date(2026, 11, 25);
        let deep = block_on(day, 540, 600, BlockKind::Deep);
        let admin = block_on(day, 660, 720, BlockKind::Admin);
        let first = active_candidate("first", Priority::P1, Kind::Deep);
        let second = active_candidate("second", Priority::P2, Kind::Deep);
        let third = active_candidate("third", Priority::P1, Kind::Admin);
        let mut c = controller_with_blocks(
            vec![first.clone(), second.clone(), third.clone()],
            vec![admin.clone(), deep.clone()],
        );

        assert_eq!(
            c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
            Change::PlanAccepted(day)
        );

        let planned = c.get(first.id).unwrap();
        assert_eq!(planned.block_id, Some(deep.id));
        assert_eq!(planned.planned_order, Some(0));
        let planned = c.get(second.id).unwrap();
        assert_eq!(planned.block_id, Some(deep.id));
        assert_eq!(planned.planned_order, Some(1));
        let planned = c.get(third.id).unwrap();
        assert_eq!(planned.block_id, Some(admin.id));
        assert_eq!(planned.planned_order, Some(0));

        assert_eq!(c.sink().stored(first.id).unwrap().block_id, Some(deep.id));
        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::PlanAccepted);
        assert_eq!(events[0].task_id, None);
        assert_eq!(events[0].after.as_ref().unwrap()["date"], "2026-11-25");
        assert_eq!(
            events[0].after.as_ref().unwrap()["assignments"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn accept_plan_places_work_in_an_empty_block_instead_of_dropping_it() {
        let day = date(2026, 11, 25);
        let first_block = block_on(day, 540, 600, BlockKind::Deep);
        let empty_block = block_on(day, 660, 720, BlockKind::Deep);
        let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
        planned.estimate_min = Some(45);
        planned.block_id = Some(first_block.id);
        planned.planned_order = Some(0);
        let loose = active_candidate("loose", Priority::P1, Kind::Deep);
        let mut c = controller_with_blocks(
            vec![planned.clone(), loose.clone()],
            vec![first_block.clone(), empty_block.clone()],
        );

        let proposal = c.proposal(day);
        assert_eq!(proposal.blocks.len(), 2);
        assert_eq!(proposal.blocks[0].used_min, 45);
        assert_eq!(proposal.blocks[0].items.len(), 0);
        assert_eq!(proposal.blocks[1].items.len(), 1);
        assert_eq!(proposal.blocks[1].items[0].task_id, loose.id);
        assert_eq!(proposal.unplanned.len(), 0);

        assert_eq!(
            c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
            Change::PlanAccepted(day)
        );
        assert_eq!(c.get(loose.id).unwrap().block_id, Some(empty_block.id));
        assert_eq!(c.get(loose.id).unwrap().planned_order, Some(0));
        assert_eq!(c.get(planned.id).unwrap().block_id, Some(first_block.id));
        assert_eq!(c.sink().events().len(), 1);
    }

    #[test]
    fn a_proposal_item_that_no_longer_fits_is_stale() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let c = controller_with_blocks(Vec::new(), vec![block.clone()]);
        let stale = crate::planner::BlockProposal {
            block_id: block.id,
            items: vec![crate::planner::ProposalItem {
                task_id: TaskId::new(),
                minutes: 60,
                explanation: String::new(),
            }],
            used_min: 0,
            capacity_min: 30,
            oversized: Vec::new(),
        };

        assert_eq!(c.assignments_for(&stale), Err(DomainError::PlanStale));
    }

    #[test]
    fn accept_plan_fills_only_the_remaining_room_and_never_reuses_a_slot() {
        let day = date(2026, 11, 25);
        let deep = block_on(day, 540, 600, BlockKind::Deep);
        let first = active_candidate("first", Priority::P1, Kind::Deep);
        let second = active_candidate("second", Priority::P2, Kind::Deep);
        let third = active_candidate("third", Priority::P3, Kind::Deep);
        let mut c = controller_with_blocks(
            vec![first.clone(), second.clone(), third.clone()],
            vec![deep],
        );
        c.dispatch(Command::AcceptPlan { date: day }).unwrap();
        assert_eq!(c.get(first.id).unwrap().planned_order, Some(0));
        assert_eq!(c.get(second.id).unwrap().planned_order, Some(1));
        assert_eq!(c.get(third.id).unwrap().block_id, None);
        let events = c.sink().events().len();

        assert_eq!(
            c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
            Change::PlanAccepted(day)
        );
        assert_eq!(c.get(third.id).unwrap().block_id, None);
        assert_eq!(c.sink().events().len(), events);
    }

    #[test]
    fn accept_plan_is_atomic_when_one_task_fails() {
        let day = date(2026, 11, 25);
        let deep = block_on(day, 540, 600, BlockKind::Deep);
        let first = active_candidate("first", Priority::P1, Kind::Deep);
        let second = active_candidate("second", Priority::P2, Kind::Deep);
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![first.clone(), second.clone()],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![deep],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            UpdateFails::default(),
            Box::new(test_clock()),
        );
        let proposal = c.proposal(day);

        let err = c.dispatch(Command::AcceptPlan { date: day });
        assert!(matches!(err, Err(DomainError::Persistence(_))));
        assert_eq!(c.get(first.id).unwrap().block_id, None);
        assert_eq!(c.get(second.id).unwrap().block_id, None);
        assert_eq!(c.sink().inner().events().len(), 0);
        assert_eq!(c.proposal(day), proposal);
    }

    #[test]
    fn blocks_between_is_one_ordered_range() {
        let day = date(2026, 11, 25);
        let next = date(2026, 11, 26);
        let late = block_on(day, 780, 840, BlockKind::Deep);
        let early = block_on(day, 540, 600, BlockKind::Deep);
        let tomorrow = block_on(next, 540, 600, BlockKind::Admin);
        let outside = block_on(date(2026, 11, 30), 540, 600, BlockKind::Deep);
        let c = controller_with_blocks(
            Vec::new(),
            vec![outside, tomorrow.clone(), late.clone(), early.clone()],
        );

        let ids: Vec<_> = c.blocks_between(day, next).iter().map(|b| b.id).collect();
        assert_eq!(ids, [early.id, late.id, tomorrow.id]);
        assert_eq!(c.blocks_between(day, day).len(), 2);
        assert_eq!(c.blocks_between(next, day).len(), 0);
    }

    #[test]
    fn deleting_a_block_with_tasks_is_refused() {
        let day = date(2026, 11, 25);
        let deep = block_on(day, 540, 600, BlockKind::Deep);
        let task = active_candidate("planned", Priority::P1, Kind::Deep);
        let mut c = controller_with_blocks(vec![task], vec![deep.clone()]);
        c.dispatch(Command::AcceptPlan { date: day }).unwrap();
        let events = c.sink().events().len();

        assert_eq!(
            c.dispatch(Command::DeleteBlock(deep.id)),
            Err(DomainError::BlockNotEmpty)
        );
        assert_eq!(c.blocks(day).len(), 1);
        assert_eq!(c.sink().events().len(), events);
    }

    #[test]
    fn accepting_an_empty_proposal_writes_nothing() {
        let day = date(2026, 11, 25);
        let mut c = controller_with_blocks(Vec::new(), Vec::new());
        assert_eq!(
            c.dispatch(Command::AcceptPlan { date: day }).unwrap(),
            Change::PlanAccepted(day)
        );
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn accept_block_plans_only_that_blocks_items() {
        let day = date(2026, 11, 25);
        let deep = block_on(day, 540, 600, BlockKind::Deep);
        let admin = block_on(day, 660, 720, BlockKind::Admin);
        let deep_task = active_candidate("deep", Priority::P1, Kind::Deep);
        let admin_task = active_candidate("admin", Priority::P1, Kind::Admin);
        let mut c = controller_with_blocks(
            vec![deep_task.clone(), admin_task.clone()],
            vec![deep.clone(), admin],
        );

        assert_eq!(
            c.dispatch(Command::AcceptBlock(deep.id)).unwrap(),
            Change::PlanAccepted(day)
        );
        assert_eq!(c.get(deep_task.id).unwrap().block_id, Some(deep.id));
        assert_eq!(c.get(admin_task.id).unwrap().block_id, None);
        assert_eq!(c.sink().events().len(), 1);
        assert_eq!(c.sink().events()[0].kind, EventKind::PlanAccepted);
    }

    #[test]
    fn unplan_task_clears_the_plan_and_records_before_and_after() {
        let day = date(2026, 11, 25);
        let deep = block_on(day, 540, 600, BlockKind::Deep);
        let task = active_candidate("planned", Priority::P1, Kind::Deep);
        let mut c = controller_with_blocks(vec![task.clone()], vec![deep.clone()]);
        c.dispatch(Command::AcceptPlan { date: day }).unwrap();

        assert_eq!(
            c.dispatch(Command::UnplanTask(task.id)).unwrap(),
            Change::TaskPlanned(task.id)
        );
        let unplanned = c.get(task.id).unwrap();
        assert_eq!(unplanned.block_id, None);
        assert_eq!(unplanned.planned_order, None);
        let events = c.sink().events();
        let event = events.last().unwrap();
        assert_eq!(event.kind, EventKind::TaskPlanned);
        assert_eq!(
            event.before.as_ref().unwrap()["block_id"],
            deep.id.to_string()
        );
        assert_eq!(
            event.after.as_ref().unwrap()["block_id"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn place_task_puts_the_task_in_the_first_block_that_fits_and_undoes() {
        let day = date(2026, 11, 25);
        let reactive = block_on(day, 540, 600, BlockKind::Reactive);
        let full = block_on(day, 600, 630, BlockKind::Deep);
        let open = block_on(day, 660, 720, BlockKind::Deep);
        let planned = active_candidate("fills the block", Priority::P1, Kind::Deep);
        let task = active_candidate("place me", Priority::P3, Kind::Deep);
        let mut c = controller_with_blocks(
            vec![planned.clone(), task.clone()],
            vec![reactive, full.clone(), open.clone()],
        );
        c.dispatch(Command::AcceptBlock(full.id)).unwrap();
        assert_eq!(c.get(planned.id).unwrap().block_id, Some(full.id));
        assert_eq!(c.get(task.id).unwrap().block_id, None);

        assert_eq!(
            c.dispatch(Command::PlaceTask {
                task: task.id,
                date: day
            })
            .unwrap(),
            Change::TaskPlanned(task.id)
        );
        let placed = c.get(task.id).unwrap();
        assert_eq!(
            placed.block_id,
            Some(open.id),
            "skips the wrong kind and the full block"
        );
        assert_eq!(placed.planned_order, Some(0));

        let outcome = c.undo().unwrap();
        assert_eq!(outcome.label, "place task");
        assert_eq!(
            c.get(task.id).unwrap().block_id,
            None,
            "one undo reverses it"
        );
        assert_eq!(
            c.get(planned.id).unwrap().block_id,
            Some(full.id),
            "earlier work stays planned"
        );
        c.redo().unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, Some(open.id));
    }

    #[test]
    fn place_task_with_no_room_refuses_and_records_nothing() {
        let day = date(2026, 11, 25);
        let reactive = block_on(day, 540, 600, BlockKind::Reactive);
        let task = active_candidate("deep work", Priority::P2, Kind::Deep);
        let mut c = controller_with_blocks(vec![task.clone()], vec![reactive]);
        let error = c
            .dispatch(Command::PlaceTask {
                task: task.id,
                date: day,
            })
            .unwrap_err();
        assert!(matches!(error, DomainError::NoRoom), "{error:?}");
        assert_eq!(c.get(task.id).unwrap().block_id, None);
        assert!(!c.can_undo(), "a refusal leaves the journal alone");
    }

    #[test]
    fn place_task_uses_free_room_before_evicting_a_proposal() {
        let day = date(2026, 11, 25);
        let roomy = block_on(day, 600, 660, BlockKind::Deep);
        let proposed = active_candidate("proposed", Priority::P1, Kind::Deep);
        let task = active_candidate("place me", Priority::P4, Kind::Deep);
        let mut c =
            controller_with_blocks(vec![proposed.clone(), task.clone()], vec![roomy.clone()]);
        assert!(
            c.proposal(day).blocks[0]
                .items
                .iter()
                .any(|item| item.task_id == proposed.id)
        );
        c.dispatch(Command::PlaceTask {
            task: task.id,
            date: day,
        })
        .unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, Some(roomy.id));
        let proposal = c.proposal(day);
        assert!(
            proposal.blocks[0]
                .items
                .iter()
                .any(|item| item.task_id == proposed.id),
            "the proposal keeps its place"
        );
        assert_eq!(proposal.unplanned, []);
    }

    #[test]
    fn place_task_evicts_only_when_nothing_has_free_room_and_undo_restores_it() {
        let day = date(2026, 11, 25);
        let tight = block_on(day, 600, 630, BlockKind::Deep);
        let proposed = active_candidate("proposed", Priority::P1, Kind::Deep);
        let task = active_candidate("place me", Priority::P4, Kind::Deep);
        let mut c =
            controller_with_blocks(vec![proposed.clone(), task.clone()], vec![tight.clone()]);
        assert_eq!(c.proposal(day).unplanned.len(), 1, "place me is left out");
        c.dispatch(Command::PlaceTask {
            task: task.id,
            date: day,
        })
        .unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, Some(tight.id));
        let after = c.proposal(day);
        assert!(
            after
                .unplanned
                .iter()
                .any(|item| item.task_id == proposed.id)
        );

        c.undo().unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, None);
        assert!(
            c.proposal(day).blocks[0]
                .items
                .iter()
                .any(|item| item.task_id == proposed.id),
            "the proposal returns"
        );
        c.redo().unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, Some(tight.id));
    }

    #[test]
    fn place_task_rejects_finished_waiting_and_held_tasks_and_past_days() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 600, 660, BlockKind::Deep);
        let mut done = active_candidate("done", Priority::P2, Kind::Deep);
        done.state = State::Done;
        let mut waiting = active_candidate("waiting", Priority::P2, Kind::Deep);
        waiting.state = State::Waiting;
        let held = active_candidate("held", Priority::P2, Kind::Deep);
        let fine = active_candidate("fine", Priority::P2, Kind::Deep);
        let mut c = controller_with_blocks(
            vec![done.clone(), waiting.clone(), held.clone(), fine.clone()],
            vec![block],
        );
        c.dispatch(Command::Hold(held.id)).unwrap();
        for id in [done.id, waiting.id, held.id] {
            let error = c
                .dispatch(Command::PlaceTask {
                    task: id,
                    date: day,
                })
                .unwrap_err();
            assert!(matches!(error, DomainError::NotPlaceable), "{error:?}");
        }
        let error = c
            .dispatch(Command::PlaceTask {
                task: fine.id,
                date: date(2026, 11, 24),
            })
            .unwrap_err();
        assert!(matches!(error, DomainError::PlacePastDay), "{error:?}");
    }

    #[test]
    fn plan_into_puts_the_task_in_the_chosen_block_moves_it_and_undoes() {
        let day = date(2026, 11, 25);
        let first = block_on(day, 600, 660, BlockKind::Deep);
        let second = flexible_block_on(date(2026, 11, 26), 540, 600, BlockKind::Admin);
        let task = active_candidate("plan me", Priority::P3, Kind::Deep);
        let mut c = controller_with_blocks(vec![task.clone()], vec![first.clone(), second.clone()]);

        c.dispatch(Command::PlanInto {
            task: task.id,
            block: first.id,
        })
        .unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, Some(first.id));
        assert_eq!(c.block_used_min(first.id), 30);

        // A flexible block of another kind takes it; it leaves the first.
        c.dispatch(Command::PlanInto {
            task: task.id,
            block: second.id,
        })
        .unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, Some(second.id));
        assert_eq!(c.block_used_min(first.id), 0);

        assert_eq!(c.undo().unwrap().label, "place task");
        assert_eq!(c.get(task.id).unwrap().block_id, Some(first.id));
        c.undo().unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, None);
    }

    #[test]
    fn plan_into_accepts_an_inbox_task_in_one_undoable_write() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 600, 660, BlockKind::Deep);
        let mut task = active_candidate("from triage", Priority::P3, Kind::Deep);
        task.state = State::Inbox;
        task.activated_at = None;
        let mut c = controller_with_blocks(vec![task.clone()], vec![block.clone()]);

        c.dispatch(Command::PlanInto {
            task: task.id,
            block: block.id,
        })
        .unwrap();
        let planned = c.get(task.id).unwrap();
        assert_eq!(planned.state, State::Active);
        assert_eq!(planned.block_id, Some(block.id));
        assert_eq!(c.inbox_queue().len(), 0);

        c.undo().unwrap();
        let back = c.get(task.id).unwrap();
        assert_eq!(back.state, State::Inbox, "one undo reverses both");
        assert_eq!(back.block_id, None);
    }

    #[test]
    fn plan_into_refuses_a_wrong_kind_a_full_block_a_past_day_and_held_work() {
        let day = date(2026, 11, 25);
        let reactive = block_on(day, 540, 600, BlockKind::Reactive);
        let small = block_on(day, 600, 630, BlockKind::Deep);
        let past = block_on(date(2026, 11, 24), 600, 660, BlockKind::Deep);
        let filler = active_candidate("filler", Priority::P1, Kind::Deep);
        let task = active_candidate("task", Priority::P3, Kind::Deep);
        let held = active_candidate("held", Priority::P2, Kind::Deep);
        let mut c = controller_with_blocks(
            vec![filler.clone(), task.clone(), held.clone()],
            vec![reactive.clone(), small.clone(), past.clone()],
        );
        c.dispatch(Command::PlanInto {
            task: filler.id,
            block: small.id,
        })
        .unwrap();
        c.dispatch(Command::Hold(held.id)).unwrap();
        let refusal = |c: &mut Controller<MemSink>, task, block| {
            c.dispatch(Command::PlanInto { task, block }).unwrap_err()
        };
        assert!(matches!(
            refusal(&mut c, task.id, reactive.id),
            DomainError::BlockWrongKind
        ));
        assert!(matches!(
            refusal(&mut c, task.id, small.id),
            DomainError::BlockFull
        ));
        assert!(matches!(
            refusal(&mut c, task.id, past.id),
            DomainError::PlacePastDay
        ));
        assert!(matches!(
            refusal(&mut c, held.id, small.id),
            DomainError::NotPlaceable
        ));
        assert_eq!(c.get(task.id).unwrap().block_id, None);
    }

    #[test]
    fn place_task_on_a_future_day_ignores_the_clock() {
        let tomorrow = date(2026, 11, 26);
        let early = block_on(tomorrow, 420, 480, BlockKind::Deep);
        let task = active_candidate("later", Priority::P2, Kind::Deep);
        let mut c = controller_with_blocks(vec![task.clone()], vec![early.clone()]);
        c.dispatch(Command::PlaceTask {
            task: task.id,
            date: tomorrow,
        })
        .unwrap();
        assert_eq!(c.get(task.id).unwrap().block_id, Some(early.id));
    }

    #[test]
    fn create_block_persists_and_rejects_invalid_or_overlapping_times() {
        let day = date(2026, 11, 25);
        let mut c = empty_controller();
        let Change::BlockCreated(id) = c
            .dispatch(Command::CreateBlock {
                date: day,
                start_min: 540,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            })
            .unwrap()
        else {
            unreachable!()
        };
        assert_eq!(c.blocks(day).len(), 1);
        assert_eq!(c.blocks(day)[0].id, id);
        assert_eq!(c.sink().block(id).unwrap().start_min, 540);
        assert_eq!(c.sink().events()[0].kind, EventKind::BlockCreated);

        assert_eq!(
            c.dispatch(Command::CreateBlock {
                date: day,
                start_min: 600,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            }),
            Err(DomainError::InvalidBlockTime)
        );
        assert_eq!(
            c.dispatch(Command::CreateBlock {
                date: day,
                start_min: 570,
                end_min: 630,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            }),
            Err(DomainError::BlocksOverlap)
        );
        assert_eq!(c.blocks(day).len(), 1);
        assert_eq!(c.sink().events().len(), 1);
    }

    #[test]
    fn move_block_persists_and_rejects_invalid_or_overlapping_times() {
        let day = date(2026, 11, 25);
        let morning = block_on(day, 540, 600, BlockKind::Deep);
        let evening = block_on(day, 900, 960, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![morning.clone(), evening]);
        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: morning.id,
                start_min: 600,
                end_min: 660,
            })
            .unwrap(),
            Change::BlockMoved(morning.id)
        );
        let moved = c.blocks(day);
        assert_eq!((moved[0].start_min, moved[0].end_min), (600, 660));
        assert_eq!(
            c.sink().block(morning.id).map(|block| block.start_min),
            Some(600)
        );
        assert_eq!(
            c.sink().events().last().unwrap().kind,
            EventKind::BlockMoved
        );

        let events = c.sink().events().len();
        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: morning.id,
                start_min: 0,
                end_min: 1441,
            }),
            Err(DomainError::InvalidBlockTime)
        );
        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: morning.id,
                start_min: 900,
                end_min: 960,
            }),
            Err(DomainError::BlocksOverlap)
        );
        let unchanged = c.blocks(day);
        assert_eq!((unchanged[0].start_min, unchanged[0].end_min), (600, 660));
        assert_eq!(c.sink().events().len(), events);
    }

    #[test]
    fn move_block_cannot_shrink_below_planned_minutes() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
        planned.estimate_min = Some(45);
        planned.block_id = Some(block.id);
        planned.planned_order = Some(0);
        let mut c = controller_with_blocks(vec![planned], vec![block.clone()]);
        let events = c.sink().events().len();

        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: block.id,
                start_min: 540,
                end_min: 570,
            }),
            Err(DomainError::BlockTooSmall)
        );
        let unchanged = c.blocks(day);
        assert_eq!((unchanged[0].start_min, unchanged[0].end_min), (540, 600));
        assert_eq!(c.sink().events().len(), events);

        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: block.id,
                start_min: 600,
                end_min: 660,
            })
            .unwrap(),
            Change::BlockMoved(block.id)
        );
    }

    #[test]
    fn completing_a_planned_task_clears_its_block_and_frees_the_minutes() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
        planned.estimate_min = Some(45);
        planned.block_id = Some(block.id);
        planned.planned_order = Some(0);
        let loose = active_candidate("loose", Priority::P2, Kind::Deep);
        let mut c =
            controller_with_blocks(vec![planned.clone(), loose.clone()], vec![block.clone()]);
        assert_eq!(c.proposal(day).blocks[0].used_min, 45);

        c.dispatch(Command::Complete(planned.id)).unwrap();

        let done = c.get(planned.id).unwrap();
        assert_eq!(done.state, State::Done);
        assert_eq!(done.block_id, None);
        assert_eq!(done.planned_order, None);
        let event = c.sink().events().last().unwrap();
        assert_eq!(event.kind, EventKind::Completed);
        assert_eq!(
            event.before.as_ref().unwrap()["block_id"],
            block.id.to_string()
        );
        assert_eq!(
            event.after.as_ref().unwrap()["block_id"],
            serde_json::Value::Null
        );

        let proposal = c.proposal(day);
        assert_eq!(proposal.blocks[0].used_min, 30);
        assert_eq!(proposal.blocks[0].items[0].task_id, loose.id);
        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: block.id,
                start_min: 540,
                end_min: 570,
            })
            .unwrap(),
            Change::BlockMoved(block.id)
        );
    }

    #[test]
    fn day_reads_delegate_to_the_index_and_clock() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 660, BlockKind::Deep);

        let mut planned = active_candidate("planned", Priority::P2, Kind::Deep);
        planned.block_id = Some(block.id);
        planned.planned_order = Some(0);
        let loose = active_candidate("loose", Priority::P1, Kind::Deep);

        let mut snoozed = active_candidate("snoozed", Priority::P1, Kind::Deep);
        snoozed
            .snooze(test_clock().now, ts_within(date(2026, 11, 26), 9, 0))
            .unwrap();

        let c = controller_with_blocks(
            vec![planned.clone(), loose.clone(), snoozed],
            vec![block.clone()],
        );

        let ids: Vec<_> = c
            .tasks_in_block(block.id)
            .iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [planned.id]);

        let ids: Vec<_> = c.unscheduled_active().iter().map(|task| task.id).collect();
        assert_eq!(ids, [loose.id]);
    }

    #[test]
    fn dropping_a_planned_task_clears_its_block_and_frees_the_minutes() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
        planned.estimate_min = Some(45);
        planned.block_id = Some(block.id);
        planned.planned_order = Some(0);
        let loose = active_candidate("loose", Priority::P2, Kind::Deep);
        let mut c =
            controller_with_blocks(vec![planned.clone(), loose.clone()], vec![block.clone()]);

        c.dispatch(Command::Drop(planned.id)).unwrap();

        let dropped = c.get(planned.id).unwrap();
        assert_eq!(dropped.state, State::Dropped);
        assert_eq!(dropped.block_id, None);
        assert_eq!(dropped.planned_order, None);
        let event = c.sink().events().last().unwrap();
        assert_eq!(event.kind, EventKind::Dropped);
        assert_eq!(
            event.before.as_ref().unwrap()["block_id"],
            block.id.to_string()
        );
        assert_eq!(
            event.after.as_ref().unwrap()["block_id"],
            serde_json::Value::Null
        );

        let proposal = c.proposal(day);
        assert_eq!(proposal.blocks[0].used_min, 30);
        assert_eq!(proposal.blocks[0].items[0].task_id, loose.id);
        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: block.id,
                start_min: 540,
                end_min: 570,
            })
            .unwrap(),
            Change::BlockMoved(block.id)
        );
    }

    #[test]
    fn delete_block_removes_an_empty_block_and_reports_unknown_ones() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);
        assert_eq!(
            c.dispatch(Command::DeleteBlock(block.id)).unwrap(),
            Change::BlockDeleted(block.id)
        );
        assert_eq!(c.blocks(day).len(), 0);
        assert!(c.sink().block(block.id).is_none());
        assert_eq!(
            c.sink().events().last().unwrap().kind,
            EventKind::BlockDeleted
        );

        let ghost = BlockId::new();
        assert_eq!(
            c.dispatch(Command::DeleteBlock(ghost)),
            Err(DomainError::BlockNotFound(ghost))
        );
        assert_eq!(
            c.dispatch(Command::MoveBlock {
                block: ghost,
                start_min: 540,
                end_min: 600,
            }),
            Err(DomainError::BlockNotFound(ghost))
        );
        assert_eq!(
            c.dispatch(Command::AcceptBlock(ghost)),
            Err(DomainError::BlockNotFound(ghost))
        );
    }

    #[test]
    fn set_block_kind_and_flexibility_persist_and_log_before_and_after() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

        assert_eq!(
            c.dispatch(Command::SetBlockKind {
                block: block.id,
                kind: BlockKind::Reactive,
            })
            .unwrap(),
            Change::BlockChanged(block.id)
        );
        let changed = c.blocks(day)[0];
        assert_eq!(changed.kind, BlockKind::Reactive);
        assert_eq!(c.sink().block(block.id).unwrap().kind, BlockKind::Reactive);
        let event = c.sink().events().last().unwrap();
        assert_eq!(event.kind, EventKind::BlockChanged);
        assert_eq!(event.before.as_ref().unwrap()["kind"], "deep");
        assert_eq!(event.after.as_ref().unwrap()["kind"], "reactive");

        assert_eq!(
            c.dispatch(Command::SetBlockFlexibility {
                block: block.id,
                flexibility: Flexibility::Flexible,
            })
            .unwrap(),
            Change::BlockChanged(block.id)
        );
        let changed = c.blocks(day)[0];
        assert_eq!(changed.flexibility, Flexibility::Flexible);
        assert_eq!(
            c.sink().block(block.id).unwrap().flexibility,
            Flexibility::Flexible
        );
        let event = c.sink().events().last().unwrap();
        assert_eq!(event.kind, EventKind::BlockChanged);
        assert_eq!(event.before.as_ref().unwrap()["flexibility"], "committed");
        assert_eq!(event.after.as_ref().unwrap()["flexibility"], "flexible");

        let ghost = BlockId::new();
        assert_eq!(
            c.dispatch(Command::SetBlockKind {
                block: ghost,
                kind: BlockKind::Admin,
            }),
            Err(DomainError::BlockNotFound(ghost))
        );
        assert_eq!(
            c.dispatch(Command::SetBlockFlexibility {
                block: ghost,
                flexibility: Flexibility::Flexible,
            }),
            Err(DomainError::BlockNotFound(ghost))
        );
    }

    #[test]
    fn changing_kind_is_refused_when_planned_work_would_no_longer_fit() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut task = active_candidate("deep planned", Priority::P3, Kind::Deep);
        task.block_id = Some(block.id);
        task.planned_order = Some(0);
        let task_id = task.id;
        let mut c = controller_with_blocks(vec![task], vec![block.clone()]);
        let events_before = c.sink().events().len();

        assert_eq!(
            c.dispatch(Command::SetBlockKind {
                block: block.id,
                kind: BlockKind::Reactive,
            }),
            Err(DomainError::BlockKindMismatch)
        );
        assert_eq!(c.blocks(day)[0].kind, BlockKind::Deep);
        assert_eq!(c.sink().events().len(), events_before);

        assert_eq!(
            c.dispatch(Command::SetBlockFlexibility {
                block: block.id,
                flexibility: Flexibility::Flexible,
            })
            .unwrap(),
            Change::BlockChanged(block.id)
        );
        assert_eq!(
            c.dispatch(Command::SetBlockKind {
                block: block.id,
                kind: BlockKind::Reactive,
            })
            .unwrap(),
            Change::BlockChanged(block.id)
        );
        assert_eq!(c.blocks(day)[0].kind, BlockKind::Reactive);
        assert_eq!(c.get(task_id).unwrap().block_id, Some(block.id));
    }

    #[test]
    fn a_no_op_block_change_writes_no_event() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

        assert_eq!(
            c.dispatch(Command::SetBlockKind {
                block: block.id,
                kind: BlockKind::Deep,
            })
            .unwrap(),
            Change::BlockChanged(block.id)
        );

        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn committing_a_planned_block_leaves_its_tasks_and_reflow_alone() {
        let day = date(2026, 11, 25);
        let block = flexible_block_on(day, 900, 960, BlockKind::Admin);
        let mut task = active_candidate("planned", Priority::P3, Kind::Admin);
        task.block_id = Some(block.id);
        task.planned_order = Some(0);
        let mut c = controller_with_blocks(vec![task.clone()], vec![block.clone()]);

        c.dispatch(Command::SetBlockFlexibility {
            block: block.id,
            flexibility: Flexibility::Committed,
        })
        .unwrap();
        assert_eq!(c.reflow_day(day).unwrap(), Vec::new());

        let after = c.blocks(day)[0];
        assert_eq!((after.start_min, after.end_min), (900, 960));
        assert_eq!(after.flexibility, Flexibility::Committed);
        assert_eq!(c.get(task.id).unwrap().block_id, Some(block.id));
    }

    #[test]
    fn materialise_template_creates_one_event_per_block_and_skips_an_occupied_date() {
        let day = date(2026, 11, 25);
        let template = crate::day::default_template(jiff::civil::Weekday::Wednesday);
        let mut c = empty_controller();

        let created = c.materialise_template(day, &template).unwrap();

        assert_eq!(created.len(), 4);
        let blocks = c.blocks(day);
        assert_eq!(blocks.len(), 4);
        let kinds: Vec<(u16, u16, BlockKind, Flexibility)> = blocks
            .iter()
            .map(|block| {
                (
                    block.start_min,
                    block.end_min,
                    block.kind,
                    block.flexibility,
                )
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                (540, 660, BlockKind::Deep, Flexibility::Committed),
                (660, 720, BlockKind::Reactive, Flexibility::Flexible),
                (780, 900, BlockKind::Deep, Flexibility::Committed),
                (900, 1020, BlockKind::Admin, Flexibility::Flexible),
            ]
        );
        assert_eq!(
            c.sink()
                .events()
                .iter()
                .map(|event| event.kind)
                .collect::<Vec<_>>(),
            vec![EventKind::BlockCreated; 4]
        );

        assert_eq!(c.materialise_template(day, &template).unwrap(), Vec::new());
        assert_eq!(c.blocks(day).len(), 4);
        assert_eq!(c.sink().events().len(), 4, "reopening must not duplicate");

        let weekend = crate::day::default_template(jiff::civil::Weekday::Saturday);
        assert_eq!(
            c.materialise_template(date(2026, 11, 28), &weekend),
            Ok(Vec::new())
        );
        assert_eq!(c.blocks(date(2026, 11, 28)).len(), 0);
        assert_eq!(c.sink().events().len(), 4);
    }

    #[test]
    fn materialise_template_keeps_the_blocks_created_before_a_failure() {
        let day = date(2026, 11, 25);
        let template = [
            crate::day::TemplateBlock {
                start_min: 540,
                end_min: 660,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                position: 0,
            },
            crate::day::TemplateBlock {
                start_min: 600,
                end_min: 660,
                kind: BlockKind::Admin,
                flexibility: Flexibility::Flexible,
                position: 1,
            },
        ];
        let mut c = empty_controller();

        assert_eq!(
            c.materialise_template(day, &template),
            Err(DomainError::BlocksOverlap)
        );

        let blocks = c.blocks(day);
        assert_eq!(blocks.len(), 1, "the first block is independent and stays");
        assert_eq!((blocks[0].start_min, blocks[0].end_min), (540, 660));
        assert_eq!(c.sink().blocks().len(), 1);
        assert_eq!(
            c.sink().events().last().unwrap().kind,
            EventKind::BlockCreated
        );
    }

    #[test]
    fn edit_block_changes_times_kind_and_flexibility_in_one_undo_step() {
        let day = date(2026, 11, 25);
        let morning = block_on(day, 540, 660, BlockKind::Deep);
        let lunch = block_on(day, 720, 780, BlockKind::Admin);
        let mut c = controller_with_blocks(Vec::new(), vec![morning.clone(), lunch]);
        let events = c.sink().events().len();
        c.dispatch(Command::EditBlock {
            block: morning.id,
            start_min: 510,
            end_min: 690,
            kind: BlockKind::Reactive,
            flexibility: Flexibility::Flexible,
        })
        .unwrap();
        let edited = c
            .blocks(day)
            .into_iter()
            .find(|b| b.id == morning.id)
            .unwrap()
            .clone();
        assert_eq!(
            (
                edited.start_min,
                edited.end_min,
                edited.kind,
                edited.flexibility
            ),
            (510, 690, BlockKind::Reactive, Flexibility::Flexible)
        );
        assert_eq!(c.sink().events().len(), events + 1, "one write");
        assert_eq!(
            c.dispatch(Command::EditBlock {
                block: morning.id,
                start_min: 600,
                end_min: 750,
                kind: BlockKind::Reactive,
                flexibility: Flexibility::Flexible,
            }),
            Err(DomainError::BlocksOverlap)
        );
        assert_eq!(
            c.dispatch(Command::EditBlock {
                block: morning.id,
                start_min: 700,
                end_min: 690,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
            }),
            Err(DomainError::InvalidBlockTime)
        );
        assert_eq!(c.undo().unwrap().label, "edit block");
        let restored = c
            .blocks(day)
            .into_iter()
            .find(|b| b.id == morning.id)
            .unwrap()
            .clone();
        assert_eq!(restored, morning);
    }

    #[test]
    fn set_template_replaces_weekdays_refuses_bad_blocks_and_undoes() {
        let day = date(2026, 11, 25); // Wednesday
        let mut c = controller_with_templates(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![(
                Weekday::Wednesday,
                crate::day::default_template(Weekday::Wednesday),
            )],
            SharedClock::at(day),
        );
        let template = |start: u16, end: u16, kind: BlockKind| crate::day::TemplateBlock {
            start_min: start,
            end_min: end,
            kind,
            flexibility: Flexibility::Flexible,
            position: 9,
        };
        assert_eq!(
            c.dispatch(Command::SetTemplate {
                weekdays: vec![Weekday::Wednesday],
                blocks: Vec::new(),
            }),
            Err(DomainError::EmptyTemplate)
        );
        assert_eq!(
            c.dispatch(Command::SetTemplate {
                weekdays: vec![Weekday::Wednesday],
                blocks: vec![
                    template(540, 660, BlockKind::Deep),
                    template(600, 700, BlockKind::Admin)
                ],
            }),
            Err(DomainError::BlocksOverlap)
        );
        c.dispatch(Command::SetTemplate {
            weekdays: vec![Weekday::Wednesday, Weekday::Thursday],
            blocks: vec![
                template(840, 960, BlockKind::Admin),
                template(480, 600, BlockKind::Deep),
            ],
        })
        .unwrap();
        let saved = c.template(Weekday::Thursday).unwrap().to_vec();
        assert_eq!(
            saved
                .iter()
                .map(|b| (b.start_min, b.end_min, b.position))
                .collect::<Vec<_>>(),
            [(480, 600, 0), (840, 960, 1)],
            "sorted by start and renumbered"
        );
        assert_eq!(c.template(Weekday::Wednesday).unwrap().to_vec(), saved);
        let created = c.materialise_day(day).unwrap();
        assert_eq!(created.len(), 2, "an empty day takes the new template");

        assert_eq!(c.undo().unwrap().label, "save day template");
        assert_eq!(
            c.template(Weekday::Wednesday).unwrap().to_vec(),
            crate::day::default_template(Weekday::Wednesday)
        );
        assert_eq!(c.template(Weekday::Thursday).unwrap().to_vec(), Vec::new());
    }

    #[test]
    fn materialise_day_creates_the_stored_weekday_template_once() {
        let day = date(2026, 11, 25); // Wednesday
        let saturday = date(2026, 11, 28);
        let templates = vec![
            (
                Weekday::Wednesday,
                crate::day::default_template(Weekday::Wednesday),
            ),
            (Weekday::Saturday, Vec::new()),
        ];
        let mut c = controller_with_templates(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            templates,
            SharedClock::at(day),
        );

        let created = c.materialise_day(day).unwrap();

        assert_eq!(created.len(), 4);
        let blocks = c.blocks(day);
        assert_eq!(blocks.len(), 4);
        let intervals: Vec<(u16, u16)> = blocks
            .iter()
            .map(|block| (block.start_min, block.end_min))
            .collect();
        assert_eq!(
            intervals,
            vec![(540, 660), (660, 720), (780, 900), (900, 1020)]
        );
        assert_eq!(
            c.sink()
                .events()
                .iter()
                .map(|event| event.kind)
                .collect::<Vec<_>>(),
            vec![EventKind::BlockCreated; 4]
        );

        assert_eq!(c.materialise_day(day).unwrap(), Vec::new());
        assert_eq!(c.blocks(day).len(), 4);
        assert_eq!(
            c.sink().events().len(),
            4,
            "materialising an occupied date must not duplicate blocks"
        );

        assert_eq!(c.materialise_day(saturday).unwrap(), Vec::new());
        assert_eq!(c.blocks(saturday).len(), 0);
        assert_eq!(c.sink().events().len(), 4, "a weekend template is empty");
    }

    #[test]
    fn defer_with_a_full_today_materialises_tomorrow_and_plans_a_deep_task() {
        let today = date(2026, 11, 26); // Thursday
        let tomorrow = today.saturating_add(1_i32.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 18, 0), today);
        let full = block_on(today, 540, 660, BlockKind::Deep);
        let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
        blocker.plan(Some(full.id), Some(0), ts(1));
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
        let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
        let second = candidate_with_estimate("second", Kind::Deep, 30);
        let second_item = held_item(&second, ts_within(today, 17, 30), ts_within(today, 23, 0));
        let templates = vec![
            (
                Weekday::Thursday,
                crate::day::default_template(Weekday::Thursday),
            ),
            (
                Weekday::Friday,
                crate::day::default_template(Weekday::Friday),
            ),
        ];
        let mut c = controller_with_templates(
            vec![blocker, incoming.clone(), second.clone()],
            vec![full],
            vec![item.clone(), second_item.clone()],
            templates,
            clock,
        );

        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            })
            .unwrap(),
            Change::HeldResolved {
                id: item.id,
                notice: None,
            }
        );

        let blocks = c.blocks(tomorrow);
        assert_eq!(blocks.len(), 4, "tomorrow's template is materialised");
        assert_eq!(
            c.sink()
                .events()
                .iter()
                .filter(|event| event.kind == EventKind::BlockCreated)
                .count(),
            4,
            "one event per materialised block"
        );
        let morning = blocks
            .iter()
            .find(|block| (block.start_min, block.end_min) == (540, 660))
            .unwrap();
        let planned = c.get(incoming.id).unwrap();
        assert_eq!(planned.block_id, Some(morning.id));
        assert_eq!(planned.planned_order, Some(0));
        assert!(!c.held().iter().any(|held| held.id == item.id));

        // A second defer into the same morning must reuse the blocks rather
        // than materialise Friday a second time.
        c.dispatch(Command::ResolveHeld {
            id: second_item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();

        assert_eq!(c.blocks(tomorrow).len(), 4);
        assert_eq!(
            c.sink()
                .events()
                .iter()
                .filter(|event| event.kind == EventKind::BlockCreated)
                .count(),
            4,
            "deferring again must not create duplicate blocks"
        );
        assert!(c.get(second.id).unwrap().block_id.is_some());
        assert_eq!(c.materialise_day(tomorrow).unwrap(), Vec::new());
        assert_eq!(c.blocks(tomorrow).len(), 4);
    }

    #[test]
    fn defer_that_fits_today_does_not_materialise_tomorrow() {
        let today = date(2026, 11, 26);
        let tomorrow = today.saturating_add(1.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 9, 30), today);
        let block = block_on(today, 540, 660, BlockKind::Deep);
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 30);
        let item = held_item(&incoming, ts_within(today, 9, 0), ts_within(today, 23, 0));
        let templates = vec![
            (
                Weekday::Thursday,
                crate::day::default_template(Weekday::Thursday),
            ),
            (
                Weekday::Friday,
                crate::day::default_template(Weekday::Friday),
            ),
        ];
        let mut c = controller_with_templates(
            vec![incoming.clone()],
            vec![block.clone()],
            vec![item.clone()],
            templates,
            clock,
        );

        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();

        assert_eq!(c.get(incoming.id).unwrap().block_id, Some(block.id));
        assert_eq!(c.blocks(tomorrow).len(), 0);
        assert!(
            c.sink()
                .events()
                .iter()
                .all(|event| event.kind != EventKind::BlockCreated),
            "tomorrow is only materialised when today has no fit"
        );
    }

    #[test]
    fn defer_on_a_weekend_leaves_the_task_unplanned_with_a_notice() {
        let saturday = date(2026, 11, 28);
        let clock = SharedClock::at(saturday);
        clock.advance(ts_within(saturday, 10, 0), saturday);
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
        let item = held_item(
            &incoming,
            ts_within(saturday, 9, 0),
            ts_within(saturday, 23, 0),
        );
        let templates = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
            Weekday::Saturday,
            Weekday::Sunday,
        ]
        .into_iter()
        .map(|weekday| (weekday, crate::day::default_template(weekday)))
        .collect();
        let mut c = controller_with_templates(
            vec![incoming.clone()],
            Vec::new(),
            vec![item.clone()],
            templates,
            clock,
        );

        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            })
            .unwrap(),
            Change::HeldResolved {
                id: item.id,
                notice: Some("no compatible block today or tomorrow; left unplanned"),
            }
        );

        assert_eq!(c.get(incoming.id).unwrap().block_id, None);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.blocks(saturday.saturating_add(1_i32.day())).len(), 0);
        assert!(
            c.sink()
                .events()
                .iter()
                .all(|event| event.kind != EventKind::BlockCreated),
            "an empty weekend template creates no blocks"
        );
    }

    #[test]
    fn defer_at_six_with_a_full_five_to_seven_block_uses_tomorrow_morning() {
        let today = date(2026, 11, 26);
        let tomorrow = today.saturating_add(1_i32.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 18, 0), today);
        let full = block_on(today, 17 * 60, 19 * 60, BlockKind::Deep);
        let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
        blocker.plan(Some(full.id), Some(0), ts(1));
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
        let item = held_item(&incoming, ts_within(today, 17, 30), ts_within(today, 23, 0));
        let templates = vec![
            (
                Weekday::Thursday,
                crate::day::default_template(Weekday::Thursday),
            ),
            (
                Weekday::Friday,
                crate::day::default_template(Weekday::Friday),
            ),
        ];
        let mut c = controller_with_templates(
            vec![blocker, incoming.clone()],
            vec![full],
            vec![item.clone()],
            templates,
            clock,
        );

        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            })
            .unwrap(),
            Change::HeldResolved {
                id: item.id,
                notice: None,
            }
        );

        let morning = c
            .blocks(tomorrow)
            .into_iter()
            .find(|block| (block.start_min, block.end_min) == (540, 660))
            .expect("tomorrow's morning deep block");
        assert_eq!(c.get(incoming.id).unwrap().block_id, Some(morning.id));
        assert_eq!(c.blocks(tomorrow).len(), 4);
        assert!(!c.held().iter().any(|held| held.id == item.id));
    }

    #[test]
    fn defer_with_a_non_empty_no_fit_template_keeps_the_blocks_and_reports_a_notice() {
        let today = date(2026, 11, 26);
        let tomorrow = today.saturating_add(1_i32.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 18, 0), today);
        let full = block_on(today, 540, 660, BlockKind::Deep);
        let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
        blocker.plan(Some(full.id), Some(0), ts(1));
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
        let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
        let small_tomorrow = vec![crate::day::TemplateBlock {
            start_min: 540,
            end_min: 570,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 0,
        }];
        let templates = vec![
            (
                Weekday::Thursday,
                crate::day::default_template(Weekday::Thursday),
            ),
            (Weekday::Friday, small_tomorrow),
        ];
        let mut c = controller_with_templates(
            vec![blocker, incoming.clone()],
            vec![full],
            vec![item.clone()],
            templates,
            clock,
        );

        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            })
            .unwrap(),
            Change::HeldResolved {
                id: item.id,
                notice: Some("no compatible block today or tomorrow; left unplanned"),
            }
        );

        assert_eq!(c.get(incoming.id).unwrap().block_id, None);
        assert_eq!(c.blocks(tomorrow).len(), 1, "the template still exists");
        assert!(!c.held().iter().any(|held| held.id == item.id));
        assert_eq!(
            c.sink()
                .events()
                .iter()
                .filter(|event| event.kind == EventKind::BlockCreated)
                .count(),
            1
        );
    }

    #[test]
    fn defer_repairs_a_partially_materialised_tomorrow_after_a_block_failure() {
        let today = date(2026, 11, 26);
        let tomorrow = today.saturating_add(1_i32.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 18, 0), today);
        let full = block_on(today, 540, 660, BlockKind::Deep);
        let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
        blocker.plan(Some(full.id), Some(0), ts(1));
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
        let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
        let templates = vec![
            (
                Weekday::Thursday,
                crate::day::default_template(Weekday::Thursday),
            ),
            (
                Weekday::Friday,
                crate::day::default_template(Weekday::Friday),
            ),
        ];
        let mut c = controller_with_templates(
            vec![blocker, incoming.clone()],
            vec![full],
            vec![item.clone()],
            templates,
            clock,
        );

        // The first block commits, the second is rejected.
        c.sink_mut().fail_block_after(1);
        assert!(matches!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            }),
            Err(DomainError::Persistence(_))
        ));
        assert_eq!(c.blocks(tomorrow).len(), 1);
        assert_eq!(c.get(incoming.id).unwrap().block_id, None);
        assert_eq!(c.held().len(), 1);

        assert_eq!(
            c.dispatch(Command::ResolveHeld {
                id: item.id,
                action: HeldResolution::Defer,
            })
            .unwrap(),
            Change::HeldResolved {
                id: item.id,
                notice: None,
            }
        );

        let blocks = c.blocks(tomorrow);
        assert_eq!(blocks.len(), 4, "the retry completes the template");
        let morning = blocks
            .iter()
            .find(|block| (block.start_min, block.end_min) == (540, 660))
            .expect("tomorrow's morning deep block");
        assert_eq!(c.get(incoming.id).unwrap().block_id, Some(morning.id));
        assert_eq!(c.held().len(), 0);
    }

    #[test]
    fn defer_undo_is_one_action_and_leaves_no_orphan_block_entries() {
        let today = date(2026, 11, 26);
        let tomorrow = today.saturating_add(1_i32.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 18, 0), today);
        let full = block_on(today, 540, 660, BlockKind::Deep);
        let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
        blocker.plan(Some(full.id), Some(0), ts(1));
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
        let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
        let templates = vec![
            (
                Weekday::Thursday,
                crate::day::default_template(Weekday::Thursday),
            ),
            (
                Weekday::Friday,
                crate::day::default_template(Weekday::Friday),
            ),
        ];
        let mut c = controller_with_templates(
            vec![blocker.clone(), incoming.clone()],
            vec![full],
            vec![item.clone()],
            templates,
            clock,
        );
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();
        assert_eq!(c.blocks(tomorrow).len(), 4);

        // Materialising inside the defer is journal-suppressed: the whole user
        // action is one entry whose diff includes the blocks.
        assert_eq!(c.sink().journal().len(), 1);
        assert_eq!(c.sink().journal()[0].label, "resolve held item");
        assert_eq!(
            c.sink().journal()[0]
                .undo_ops
                .iter()
                .filter(|op| matches!(op, UndoOp::DeleteBlock(_)))
                .count(),
            4
        );

        let outcome = c.undo().unwrap();
        assert_eq!(outcome.label, "resolve held item");
        assert!(outcome.undone);
        let restored = c.get(incoming.id).unwrap();
        assert_eq!(restored.block_id, None);
        assert_eq!(restored.planned_order, None);
        assert_eq!(c.held().len(), 1);
        assert_eq!(c.held()[0].id, item.id);
        assert_eq!(c.blocks(tomorrow), [] as [&Block; 0]);
        assert_eq!(c.sink().blocks().len(), 1, "today's block stays");
        assert!(!c.can_undo(), "the defer was one undo unit");

        // A new command clears the undone entry; no create-block no-ops remain.
        c.dispatch(Command::Complete(blocker.id)).unwrap();
        let journal = c.sink().journal();
        assert_eq!(journal.len(), 1);
        assert!(journal.iter().all(|entry| !entry.undone));
        assert!(journal.iter().all(|entry| entry.label != "create block"));
        assert!(c.can_undo());
        assert!(!c.can_redo());
        assert_eq!(c.redo(), Err(DomainError::NothingToRedo));
    }

    #[test]
    fn a_next_day_defer_undo_survives_a_restart() {
        let today = date(2026, 11, 26);
        let tomorrow = today.saturating_add(1_i32.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 18, 0), today);
        let full = block_on(today, 540, 660, BlockKind::Deep);
        let mut blocker = candidate_with_estimate("blocker", Kind::Deep, 120);
        blocker.plan(Some(full.id), Some(0), ts(1));
        let incoming = candidate_with_estimate("incoming", Kind::Deep, 120);
        let item = held_item(&incoming, ts_within(today, 17, 0), ts_within(today, 23, 0));
        let templates = vec![
            (
                Weekday::Thursday,
                crate::day::default_template(Weekday::Thursday),
            ),
            (
                Weekday::Friday,
                crate::day::default_template(Weekday::Friday),
            ),
        ];
        let mut c = controller_with_templates(
            vec![blocker, incoming.clone()],
            vec![full],
            vec![item.clone()],
            templates.clone(),
            clock,
        );
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Defer,
        })
        .unwrap();

        let entries = c.sink().undo_entries(50);
        assert_eq!(entries.len(), 1);
        let planned = c.get(incoming.id).unwrap();
        let blocks = c.sink().blocks().to_vec();
        let sink = MemSink::seeded(Vec::new(), blocks.clone()).with_undo_entries(entries.clone());
        let restarted_clock = SharedClock::at(today);
        restarted_clock.advance(ts_within(today, 18, 0), today);
        let mut restarted = Controller::new(
            ControllerSeed {
                undo_entries: entries,
                templates,
                tasks: vec![planned],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks,
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            sink,
            Box::new(restarted_clock),
        );

        let outcome = restarted.undo().unwrap();
        assert_eq!(outcome.label, "resolve held item");
        assert_eq!(restarted.blocks(tomorrow), [] as [&Block; 0]);
        assert_eq!(restarted.get(incoming.id).unwrap().block_id, None);
        assert_eq!(restarted.held().len(), 1);
        assert_eq!(restarted.held()[0].id, item.id);
    }

    #[test]
    fn automatic_expiry_records_no_journal_entry() {
        let today = date(2026, 11, 25);
        let clock = test_clock();
        let block = block_on(today, 540, 660, BlockKind::Deep);
        let task = candidate_with_estimate("expiring", Kind::Deep, 30);
        let item = held_item(&task, ts(1), ts(2));
        let sink =
            MemSink::seeded(vec![task.clone()], vec![block.clone()]).with_held(vec![item.clone()]);
        let mut c = Controller::new(
            ControllerSeed {
                tasks: vec![task.clone()],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![block],
                held: vec![item.clone()],
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            sink,
            Box::new(clock),
        );

        assert_eq!(c.expire_held(clock.now).unwrap(), vec![item.id]);
        assert_eq!(c.sink().journal(), [] as [UndoEntry; 0]);
        assert!(!c.can_undo());
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert!(c.get(task.id).unwrap().block_id.is_some());
    }

    #[test]
    fn reflow_moves_only_flexible_blocks_and_logs_one_event() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 540, 600, BlockKind::Deep);
        let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
        let mut c = controller_with_blocks(Vec::new(), vec![committed.clone(), flexible.clone()]);

        assert_eq!(
            c.dispatch(Command::ReflowDay(day)).unwrap(),
            Change::DayReflowed {
                date: day,
                notice: None
            }
        );

        let blocks = c.blocks(day);
        assert_eq!(blocks.len(), 2);
        let committed_after = blocks
            .iter()
            .find(|block| block.id == committed.id)
            .unwrap();
        assert_eq!(
            (committed_after.start_min, committed_after.end_min),
            (540, 600)
        );
        let moved = blocks.iter().find(|block| block.id == flexible.id).unwrap();
        assert_eq!((moved.start_min, moved.end_min), (420, 480));
        assert_eq!(c.sink().block(flexible.id).unwrap().start_min, 420);
        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::BlockMoved);
        assert_eq!(events[0].before.as_ref().unwrap()["start_min"], 660);
        assert_eq!(events[0].after.as_ref().unwrap()["start_min"], 420);
    }

    #[test]
    fn reflow_processes_blocks_in_start_order_without_overlapping_them() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 600, 660, BlockKind::Deep);
        let first = flexible_block_on(day, 720, 780, BlockKind::Admin);
        let second = flexible_block_on(day, 900, 960, BlockKind::Reactive);
        let mut c =
            controller_with_blocks(Vec::new(), vec![committed, first.clone(), second.clone()]);

        let moved = c.reflow_day(day).unwrap();
        assert_eq!(moved, vec![first.id, second.id]);

        let blocks = c.blocks(day);
        let first_after = blocks.iter().find(|block| block.id == first.id).unwrap();
        assert_eq!((first_after.start_min, first_after.end_min), (420, 480));
        let second_after = blocks.iter().find(|block| block.id == second.id).unwrap();
        assert_eq!((second_after.start_min, second_after.end_min), (480, 540));
        for (index, block) in blocks.iter().enumerate() {
            for other in blocks.iter().skip(index + 1) {
                assert!(!blocks_overlap(block, other));
            }
        }
        assert_eq!(c.sink().events().len(), 2);
    }

    #[test]
    fn reflow_day_returns_only_the_ids_it_moved() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 540, 600, BlockKind::Deep);
        let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
        let mut c = controller_with_blocks(Vec::new(), vec![committed, flexible.clone()]);

        assert_eq!(c.reflow_day(day).unwrap(), vec![flexible.id]);
        assert_eq!(c.reflow_day(day).unwrap(), Vec::new());
    }

    #[test]
    fn reflow_keeps_a_moved_blocks_tasks_in_place() {
        let day = date(2026, 11, 25);
        let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
        let mut planned = active_candidate("planned", Priority::P1, Kind::Admin);
        planned.block_id = Some(flexible.id);
        planned.planned_order = Some(3);
        let mut c = controller_with_blocks(vec![planned.clone()], vec![flexible.clone()]);

        c.dispatch(Command::ReflowDay(day)).unwrap();

        let task = c.get(planned.id).unwrap();
        assert_eq!(task.block_id, Some(flexible.id));
        assert_eq!(task.planned_order, Some(3));
        assert_eq!(
            c.sink().stored(planned.id).unwrap().block_id,
            Some(flexible.id)
        );
        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::BlockMoved);
    }

    #[test]
    fn reflow_leaves_a_block_without_a_free_slot_and_reports_it() {
        let day = date(2026, 11, 25);
        let full = block_on(day, 420, 1260, BlockKind::Admin);
        let stranded = flexible_block_on(day, 0, 60, BlockKind::Admin);
        let mut c = controller_with_blocks(Vec::new(), vec![full, stranded.clone()]);

        let change = c.dispatch(Command::ReflowDay(day)).unwrap();
        assert!(matches!(
            change,
            Change::DayReflowed {
                date,
                notice: Some(_)
            } if date == day
        ));
        let after = c.blocks(day);
        let stranded_after = after.iter().find(|block| block.id == stranded.id).unwrap();
        assert_eq!((stranded_after.start_min, stranded_after.end_min), (0, 60));
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn reflow_without_flexible_blocks_is_a_no_op() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 660, 720, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![committed.clone()]);

        assert_eq!(
            c.dispatch(Command::ReflowDay(day)).unwrap(),
            Change::DayReflowed {
                date: day,
                notice: None
            }
        );
        let after = c.blocks(day);
        assert_eq!(
            (after[0].start_min, after[0].end_min),
            (committed.start_min, committed.end_min)
        );
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn completing_a_planned_task_reflows_the_days_flexible_blocks() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 540, 600, BlockKind::Deep);
        let flexible = flexible_block_on(day, 660, 720, BlockKind::Admin);
        let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
        planned.estimate_min = Some(45);
        planned.block_id = Some(committed.id);
        planned.planned_order = Some(0);
        let mut c = controller_with_blocks(
            vec![planned.clone()],
            vec![committed.clone(), flexible.clone()],
        );

        c.dispatch(Command::Complete(planned.id)).unwrap();

        let blocks = c.blocks(day);
        let committed_after = blocks
            .iter()
            .find(|block| block.id == committed.id)
            .unwrap();
        assert_eq!(
            (committed_after.start_min, committed_after.end_min),
            (540, 600)
        );
        let flexible_after = blocks.iter().find(|block| block.id == flexible.id).unwrap();
        assert_eq!(
            (flexible_after.start_min, flexible_after.end_min),
            (420, 480)
        );
        let kinds: Vec<EventKind> = c.sink().events().iter().map(|event| event.kind).collect();
        assert_eq!(kinds, vec![EventKind::Completed, EventKind::BlockMoved]);
    }

    fn reflow_block_strategy() -> impl Strategy<Value = Vec<Block>> {
        prop::collection::vec(
            (0_u16..1400, 1_u16..40, any::<bool>()).prop_map(|(start_min, length, flexible)| {
                let flexibility = if flexible {
                    Flexibility::Flexible
                } else {
                    Flexibility::Committed
                };
                Block::new(
                    test_clock().date,
                    start_min,
                    start_min + length,
                    BlockKind::Admin,
                    flexibility,
                    test_clock().now,
                )
                .unwrap()
            }),
            0..6,
        )
        .prop_filter("blocks must not overlap", |blocks| {
            blocks.iter().enumerate().all(|(index, block)| {
                blocks
                    .iter()
                    .skip(index + 1)
                    .all(|other| !blocks_overlap(block, other))
            })
        })
    }

    proptest! {
        #[test]
        fn reflow_never_overlaps_or_moves_committed(blocks in reflow_block_strategy()) {
            let day = test_clock().date;
            let committed: Vec<(BlockId, u16, u16)> = blocks
                .iter()
                .filter(|block| block.flexibility == Flexibility::Committed)
                .map(|block| (block.id, block.start_min, block.end_min))
                .collect();
            let flexible: Vec<BlockId> = blocks
                .iter()
                .filter(|block| block.flexibility == Flexibility::Flexible)
                .map(|block| block.id)
                .collect();
            let durations: Vec<(BlockId, u16)> = blocks
                .iter()
                .map(|block| (block.id, block.duration_min()))
                .collect();

            let mut c = controller_with_blocks(Vec::new(), blocks);
            let moved = c.reflow_day(day).unwrap();
            prop_assert!(moved.iter().all(|id| flexible.contains(id)));

            let after = c.blocks(day);
            for (index, block) in after.iter().enumerate() {
                for other in after.iter().skip(index + 1) {
                    prop_assert!(!blocks_overlap(block, other));
                }
            }
            for (id, start, end) in committed {
                let block = after.iter().find(|block| block.id == id).unwrap();
                prop_assert_eq!((block.start_min, block.end_min), (start, end));
            }
            for (id, duration) in durations {
                let block = after.iter().find(|block| block.id == id).unwrap();
                prop_assert_eq!(block.duration_min(), duration);
            }
        }
    }

    #[test]
    fn proposal_skips_inbox_waiting_planned_and_future_snoozed_tasks() {
        let day = date(2026, 11, 25);
        let active = active_candidate("active", Priority::P1, Kind::Deep);
        let mut inbox = active_candidate("inbox", Priority::P1, Kind::Deep);
        inbox.state = State::Inbox;
        let mut waiting = active_candidate("waiting", Priority::P1, Kind::Deep);
        waiting.state = State::Waiting;
        let mut planned = active_candidate("planned", Priority::P1, Kind::Deep);
        planned.block_id = Some(BlockId::new());
        planned.planned_order = Some(0);
        let mut snoozed = active_candidate("snoozed", Priority::P1, Kind::Deep);
        snoozed.snooze_until = Some(ts_within(date(2026, 11, 26), 9, 0));
        let c = controller_with_blocks(
            vec![active.clone(), inbox, waiting, planned, snoozed],
            vec![],
        );

        let proposal = c.proposal(day);
        assert_eq!(proposal.blocks.len(), 0);
        let unplanned: Vec<TaskId> = proposal.unplanned.iter().map(|item| item.task_id).collect();
        assert_eq!(unplanned, vec![active.id]);
    }

    #[test]
    fn blocks_are_sorted_by_start_for_the_requested_date() {
        let day = date(2026, 11, 25);
        let evening = block_on(day, 900, 960, BlockKind::Deep);
        let morning = block_on(day, 540, 600, BlockKind::Deep);
        let other_day = block_on(date(2026, 11, 26), 540, 600, BlockKind::Deep);
        let c = controller_with_blocks(
            Vec::new(),
            vec![evening.clone(), other_day, morning.clone()],
        );

        let ids: Vec<BlockId> = c.blocks(day).iter().map(|block| block.id).collect();
        assert_eq!(ids, vec![morning.id, evening.id]);
    }

    #[test]
    fn proposal_uses_the_last_block_date_for_project_starvation() {
        let day = date(2026, 11, 25);
        let project = ProjectId::new();
        let mut task = active_candidate("starved", Priority::P4, Kind::Deep);
        task.project_id = Some(project);
        let mut yesterday = block_on(date(2026, 11, 24), 540, 600, BlockKind::Deep);
        yesterday.project_id = Some(project);
        let c = controller_with_blocks(vec![task], vec![yesterday]);

        let proposal = c.proposal(day);
        assert_eq!(proposal.unplanned.len(), 1);
        assert!(
            proposal.unplanned[0]
                .explanation
                .contains("project idle for 1 day"),
            "unexpected explanation: {}",
            proposal.unplanned[0].explanation
        );
    }

    #[test]
    fn start_from_none_stamps_activation() {
        let (mut c, id) = one_inbox_task();
        assert_eq!(c.get(id).unwrap().activated_at, None);

        c.dispatch(Command::Start(id)).unwrap();
        assert_eq!(c.get(id).unwrap().activated_at, Some(test_clock().now));
    }

    #[test]
    fn accept_and_start_stamp_activation_only_when_absent() {
        let (mut c, id) = one_inbox_task();
        c.dispatch(Command::Accept(id)).unwrap();
        assert_eq!(c.get(id).unwrap().activated_at, Some(test_clock().now));

        let mut already = active_candidate("already", Priority::P4, Kind::Admin);
        already.activated_at = Some(ts(5));
        let mut c = controller_with(vec![already.clone()], test_clock());
        c.dispatch(Command::Start(already.id)).unwrap();
        let task = c.get(already.id).unwrap();
        assert_eq!(task.activated_at, Some(ts(5)));
        assert_eq!(task.started_at, Some(test_clock().now));
    }

    #[test]
    fn routine_debug_redacts_entity_names() {
        let private = "PRIVATE_TALLY_CANARY";
        for command in [
            Command::CreateProject {
                name: private.into(),
            },
            Command::CreateSection {
                project: ProjectId::new(),
                name: private.into(),
            },
            Command::CreatePerson {
                name: private.into(),
                handle: Some(private.into()),
            },
        ] {
            assert!(!format!("{command:?}").contains(private));
        }
    }

    #[test]
    fn rollover_clears_another_days_plan_and_reproposes_the_task() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let clock = SharedClock::at(day1);
        let block1 = block_on(day1, 540, 660, BlockKind::Admin);
        let block2 = block_on(day2, 540, 660, BlockKind::Admin);
        let mut carried = active_candidate("carried", Priority::P2, Kind::Admin);
        carried.plan(Some(block1.id), Some(0), ts(1));
        let sink = MemSink::seeded(vec![carried.clone()], vec![block1.clone(), block2.clone()]);
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![carried.clone()],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![block1.clone(), block2],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            sink,
            Box::new(clock.clone()),
        );
        clock.advance(ts_within(day2, 0, 1), day2);

        assert_eq!(c.rollover(day2), Ok(vec![carried.id]));

        let task = c.get(carried.id).unwrap();
        assert_eq!(task.block_id, None, "yesterday's block must be cleared");
        assert_eq!(task.planned_order, None);
        let proposal = c.proposal(day2);
        assert!(
            proposal
                .blocks
                .iter()
                .any(|block| block.items.iter().any(|item| item.task_id == carried.id)),
            "the carried task is proposed into today's block"
        );
        let events = c.sink().events();
        assert_eq!(events.len(), 1, "one TaskPlanned event per cleared task");
        assert_eq!(events[0].kind, EventKind::TaskPlanned);
        let before = events[0].before.as_ref().unwrap();
        assert_eq!(before["block_id"], block1.id.to_string());
        assert_eq!(before["planned_order"], 0);
        let after = events[0].after.as_ref().unwrap();
        assert_eq!(after["block_id"], serde_json::Value::Null);
        assert_eq!(after["planned_order"], serde_json::Value::Null);

        assert_eq!(c.rollover(day2), Ok(Vec::new()), "rollover is repeatable");
        assert_eq!(c.sink().events().len(), 1, "nothing stale means no writes");
    }

    #[test]
    fn rollover_keeps_a_plan_made_for_tomorrow_until_its_date_arrives() {
        let today = date(2026, 11, 25);
        let tomorrow = today.saturating_add(1_i32.day());
        let clock = SharedClock::at(today);
        clock.advance(ts_within(today, 23, 0), today);
        let todays_block = block_on(today, 540, 660, BlockKind::Admin);
        let tomorrows_block = block_on(tomorrow, 540, 660, BlockKind::Admin);
        let mut yesterday_plan = active_candidate("yesterday", Priority::P2, Kind::Admin);
        yesterday_plan.plan(Some(todays_block.id), Some(0), ts(1));
        let mut tomorrow_plan = active_candidate("tomorrow", Priority::P2, Kind::Admin);
        tomorrow_plan.plan(Some(tomorrows_block.id), Some(0), ts(1));
        let mut ghost_plan = active_candidate("ghost", Priority::P2, Kind::Admin);
        ghost_plan.plan(Some(BlockId::new()), Some(0), ts(1));
        let mut c = controller_with_templates(
            vec![
                yesterday_plan.clone(),
                tomorrow_plan.clone(),
                ghost_plan.clone(),
            ],
            vec![todays_block, tomorrows_block.clone()],
            Vec::new(),
            Vec::new(),
            clock.clone(),
        );
        clock.advance(ts_within(tomorrow, 0, 1), tomorrow);

        let cleared = c.rollover(tomorrow).unwrap();
        assert_eq!(cleared.len(), 2);
        assert!(cleared.contains(&yesterday_plan.id));
        assert!(cleared.contains(&ghost_plan.id));

        assert_eq!(c.get(yesterday_plan.id).unwrap().block_id, None);
        assert_eq!(c.get(ghost_plan.id).unwrap().block_id, None);
        let kept = c.get(tomorrow_plan.id).unwrap();
        assert_eq!(kept.block_id, Some(tomorrows_block.id));
        assert_eq!(kept.planned_order, Some(0));
        assert_eq!(c.sink().events().len(), 2, "only stale plans moved");
        assert_eq!(
            c.rollover(tomorrow),
            Ok(Vec::new()),
            "the kept plan is not stale on its own date"
        );
    }

    #[test]
    fn a_p1_task_carried_across_the_rollover_can_enter_the_held_lane() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let clock = SharedClock::at(day1);
        let block1 = block_on(day1, 540, 660, BlockKind::Admin);
        let block2 = block_on(day2, 540, 660, BlockKind::Admin);
        let mut urgent = active_candidate("urgent", Priority::P1, Kind::Admin);
        urgent.plan(Some(block1.id), Some(0), ts(1));
        let sink = MemSink::seeded(vec![urgent.clone()], vec![block1.clone(), block2.clone()]);
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![urgent.clone()],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![block1, block2],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            sink,
            Box::new(clock.clone()),
        );
        clock.advance(ts_within(day2, 0, 1), day2);

        assert_eq!(
            c.dispatch(Command::Hold(urgent.id)),
            Err(DomainError::NotUrgent)
        );
        c.rollover(day2).unwrap();
        assert!(matches!(
            c.dispatch(Command::Hold(urgent.id)),
            Ok(Change::Held(_))
        ));
        assert_eq!(c.held().len(), 1);
    }

    fn capture_one(c: &mut Controller<MemSink>, text: &str) -> TaskId {
        let Change::Captured(id) = c.dispatch(Command::Capture(text.into())).unwrap() else {
            panic!("expected a captured task");
        };
        id
    }

    #[test]
    fn undoing_a_completion_restores_the_exact_task_and_one_event() {
        let mut task = active_candidate("finish the report", Priority::P2, Kind::Deep);
        task.due_on = Some(date(2026, 11, 26));
        task.deadline_on = Some(date(2026, 11, 27));
        task.notes = Some("exact fields matter".into());
        let before = task.clone();
        let id = task.id;
        let mut c = controller_with(vec![task], test_clock());
        c.dispatch(Command::Complete(id)).unwrap();
        let done = c.get(id).unwrap();
        assert_eq!(done.state, State::Done);
        let events_before_undo = c.sink().events().len();

        let outcome = c.undo().unwrap();
        assert_eq!(outcome.label, "complete task");
        assert!(outcome.undone);
        assert_eq!(c.get(id).unwrap(), before, "undo restores every field");
        assert_eq!(c.sink().stored(id).unwrap(), &before);
        assert!(!c.can_undo());
        assert!(c.can_redo());

        let events = c.sink().events();
        assert_eq!(events.len(), events_before_undo + 1, "one Undone event");
        assert_eq!(events.last().unwrap().kind, EventKind::Undone);
        assert_eq!(
            events.last().unwrap().after.as_ref().unwrap()["label"],
            "complete task"
        );

        let outcome = c.redo().unwrap();
        assert_eq!(outcome.label, "complete task");
        assert!(!outcome.undone);
        assert_eq!(
            c.get(id).unwrap(),
            done,
            "redo restores the post-command row"
        );
        assert_eq!(c.sink().stored(id).unwrap(), &done);
        assert!(c.can_undo());
        assert!(!c.can_redo());
        assert_eq!(
            c.sink().events().last().unwrap().kind,
            EventKind::Redone,
            "redo adds only its own event"
        );
    }

    #[test]
    fn a_new_command_drops_the_redo_side() {
        let mut c = controller_with(vec![], test_clock());
        let id = capture_one(&mut c, "first");
        c.dispatch(Command::Complete(id)).unwrap();
        c.undo().unwrap();
        assert!(c.can_redo());

        capture_one(&mut c, "second");

        assert!(c.can_undo());
        assert!(!c.can_redo(), "a new command clears redo in memory");
        assert_eq!(c.redo(), Err(DomainError::NothingToRedo));
        assert!(
            c.sink().undo_entries(50).iter().all(|entry| !entry.undone),
            "the store's redo side is cleared too"
        );
    }

    #[test]
    fn undoing_a_capture_removes_its_task_and_held_row_and_redo_restores_both() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 660, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block]);
        let id = capture_one(&mut c, "urgent request !p1");
        let captured = c.get(id).unwrap();
        let held = c
            .held()
            .first()
            .map(|item| (*item).clone())
            .expect("auto-hold created a row");

        let outcome = c.undo().unwrap();
        assert_eq!(outcome.label, "capture task");
        assert!(c.get(id).is_none());
        assert!(c.sink().stored(id).is_none());
        assert!(c.sink().held().is_empty(), "the held row is gone");
        assert_eq!(c.held().len(), 0);

        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), captured);
        assert_eq!(c.sink().stored(id).unwrap(), &captured);
        assert_eq!(c.sink().held(), std::slice::from_ref(&held));
        assert_eq!(c.held(), vec![&held]);
    }

    #[test]
    fn a_failed_journal_push_clears_the_stored_redo_side_across_restart() {
        let mut c = controller_with(vec![], test_clock());
        let first = capture_one(&mut c, "first");
        c.dispatch(Command::Complete(first)).unwrap();
        c.undo().unwrap();
        assert!(c.can_redo(), "the completion is on the redo side");

        c.sink_mut().fail_next_push_undo();
        let second = capture_one(&mut c, "second");
        assert!(c.get(second).is_some(), "the command still succeeded");
        assert!(!c.can_redo(), "memory drops the stale redo side");
        assert!(
            c.sink().undo_entries(50).iter().all(|entry| !entry.undone),
            "the store's redo rows are cleared too"
        );

        let tasks: Vec<Task> = [first, second]
            .into_iter()
            .filter_map(|id| c.get(id))
            .collect();
        let sink = c.into_sink();
        let journal = sink.undo_entries(50);
        let restarted = Controller::new(
            ControllerSeed {
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: journal,
                templates: Vec::new(),
            },
            sink,
            Box::new(test_clock()),
        );
        assert!(
            !restarted.can_redo(),
            "a restart cannot redo a stale, unjournaled change"
        );
    }

    #[test]
    fn three_undone_entries_redo_back_in_command_order() {
        let mut c = controller_with(vec![], test_clock());
        let first = capture_one(&mut c, "first");
        let first_captured = c.get(first).unwrap();
        let second = capture_one(&mut c, "second");
        let second_captured = c.get(second).unwrap();
        c.dispatch(Command::Complete(first)).unwrap();
        let first_done = c.get(first).unwrap();

        c.undo().unwrap();
        c.undo().unwrap();
        c.undo().unwrap();
        assert!(c.get(first).is_none());
        assert!(c.get(second).is_none());
        assert!(!c.can_undo());
        assert!(c.can_redo());

        c.redo().unwrap();
        assert_eq!(c.get(first).unwrap(), first_captured, "A is redone first");
        assert!(c.can_redo());
        c.redo().unwrap();
        assert_eq!(
            c.get(second).unwrap(),
            second_captured,
            "B is redone second"
        );
        assert!(c.can_redo());
        c.redo().unwrap();
        assert_eq!(c.get(first).unwrap(), first_done, "C is redone last");
        assert!(!c.can_redo());
        assert!(c.can_undo());
        assert_eq!(c.sink().stored(first).unwrap(), &first_done);
        assert_eq!(c.sink().stored(second).unwrap(), &second_captured);
    }

    #[test]
    fn an_undo_sink_block_error_surfaces_as_persistence() {
        let mut c = controller_with(vec![], test_clock());
        let id = capture_one(&mut c, "keep the exact error");
        c.dispatch(Command::Complete(id)).unwrap();
        let done = c.get(id).unwrap();
        let events = c.sink().events().len();

        c.sink_mut().fail_next_undo_with(SinkError::BlockNotEmpty);
        assert_eq!(
            c.undo(),
            Err(DomainError::Persistence(SinkError::BlockNotEmpty)),
            "an undo never surfaces a command-level block error"
        );
        assert_eq!(c.get(id).unwrap(), done, "memory did not move");
        assert!(c.can_undo());
        assert!(!c.can_redo());
        assert_eq!(c.sink().events().len(), events, "no event was appended");
    }

    #[test]
    fn undoing_a_drop_restores_the_task_and_its_held_row() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 660, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block]);
        let id = capture_one(&mut c, "urgent !p1");
        let captured = c.get(id).unwrap();
        let held = c.held()[0].clone();
        assert_eq!(held.task_id, id);
        c.dispatch(Command::Drop(id)).unwrap();
        let dropped = c.get(id).unwrap();
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);

        c.undo().unwrap();
        assert_eq!(c.get(id).unwrap(), captured);
        assert_eq!(c.sink().stored(id).unwrap(), &captured);
        assert_eq!(c.held(), vec![&held]);
        assert_eq!(c.sink().held(), std::slice::from_ref(&held));

        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), dropped);
        assert_eq!(c.sink().stored(id).unwrap(), &dropped);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
    }

    #[test]
    fn undoing_unplan_restores_the_exact_planned_row() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut task = active_candidate("planned", Priority::P1, Kind::Deep);
        task.plan(Some(block.id), Some(3), ts(7));
        let before = task.clone();
        let id = task.id;
        let mut c = controller_with_blocks(vec![task], vec![block]);

        c.dispatch(Command::UnplanTask(id)).unwrap();
        let unplanned = c.get(id).unwrap();
        assert_eq!(unplanned.block_id, None);
        assert_eq!(unplanned.planned_order, None);

        c.undo().unwrap();
        assert_eq!(c.get(id).unwrap(), before, "undo restores the plan exactly");
        assert_eq!(c.sink().stored(id).unwrap(), &before);

        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), unplanned);
        assert_eq!(c.sink().stored(id).unwrap(), &unplanned);
    }

    #[test]
    fn undoing_a_held_swap_restores_both_tasks_and_the_held_row() {
        let day = date(2026, 11, 25);
        let target = block_on(day, 540, 615, BlockKind::Deep);
        let mut low = active_candidate("low", Priority::P4, Kind::Deep);
        low.estimate_min = Some(45);
        low.plan(Some(target.id), Some(0), ts(1));
        let mut high = active_candidate("high", Priority::P3, Kind::Deep);
        high.estimate_min = Some(30);
        high.plan(Some(target.id), Some(1), ts(1));
        let mut incoming = active_candidate("incoming", Priority::P1, Kind::Deep);
        incoming.estimate_min = Some(60);
        let item = HeldItem {
            id: HeldId::new(),
            task_id: incoming.id,
            arrived_at: ts(1),
            // Later than the test clock, so undo's automatic expiry leaves the
            // restored held row in place for this test to observe.
            expires_at: ts_within(date(2026, 11, 25), 23, 0),
            proposed_action: ProposedAction::Swap,
            created_at: ts(1),
        };
        let before_low = low.clone();
        let before_high = high.clone();
        let before_incoming = incoming.clone();
        let tasks = vec![incoming, low, high];
        let sink =
            MemSink::seeded(tasks.clone(), vec![target.clone()]).with_held(vec![item.clone()]);
        let mut c = Controller::new(
            ControllerSeed {
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![target.clone()],
                held: vec![item.clone()],
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            sink,
            Box::new(test_clock()),
        );

        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Swap,
        })
        .unwrap();
        let after_low = c.get(before_low.id).unwrap();
        let after_high = c.get(before_high.id).unwrap();
        let after_incoming = c.get(before_incoming.id).unwrap();
        assert_eq!(after_low.block_id, None);
        assert_eq!(after_high.block_id, None);
        assert_eq!(after_incoming.block_id, Some(target.id));
        assert_eq!(c.held(), [] as [&HeldItem; 0]);

        c.undo().unwrap();
        assert_eq!(c.get(before_low.id).unwrap(), before_low);
        assert_eq!(c.get(before_high.id).unwrap(), before_high);
        assert_eq!(c.get(before_incoming.id).unwrap(), before_incoming);
        assert_eq!(c.sink().stored(before_low.id).unwrap(), &before_low);
        assert_eq!(c.sink().stored(before_high.id).unwrap(), &before_high);
        assert_eq!(
            c.sink().stored(before_incoming.id).unwrap(),
            &before_incoming
        );
        assert_eq!(c.held(), vec![&item]);
        assert_eq!(c.sink().held(), std::slice::from_ref(&item));

        c.redo().unwrap();
        assert_eq!(c.get(before_low.id).unwrap(), after_low);
        assert_eq!(c.get(before_high.id).unwrap(), after_high);
        assert_eq!(c.get(before_incoming.id).unwrap(), after_incoming);
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);
    }

    #[test]
    fn undoing_a_multi_block_reflow_restores_every_block_and_leaves_the_unmoved_one() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 600, 660, BlockKind::Deep);
        let first = flexible_block_on(day, 720, 780, BlockKind::Admin);
        let second = flexible_block_on(day, 900, 960, BlockKind::Reactive);
        let mut c = controller_with_blocks(
            Vec::new(),
            vec![committed.clone(), first.clone(), second.clone()],
        );

        c.dispatch(Command::ReflowDay(day)).unwrap();
        let moved_first = c.sink().block(first.id).unwrap().clone();
        let moved_second = c.sink().block(second.id).unwrap().clone();
        assert_ne!(moved_first, first, "the first flexible block moved");
        assert_ne!(moved_second, second, "the second flexible block moved");
        assert_eq!(c.sink().block(committed.id).unwrap(), &committed);

        c.undo().unwrap();
        assert_eq!(c.sink().block(first.id).unwrap(), &first);
        assert_eq!(c.sink().block(second.id).unwrap(), &second);
        assert_eq!(c.sink().block(committed.id).unwrap(), &committed);
        assert_eq!(
            c.blocks(day)
                .into_iter()
                .find(|block| block.id == first.id)
                .unwrap(),
            &first,
            "memory is restored too"
        );
        assert_eq!(
            c.blocks(day)
                .into_iter()
                .find(|block| block.id == second.id)
                .unwrap(),
            &second
        );

        c.redo().unwrap();
        assert_eq!(c.sink().block(first.id).unwrap(), &moved_first);
        assert_eq!(c.sink().block(second.id).unwrap(), &moved_second);
        assert_eq!(c.sink().block(committed.id).unwrap(), &committed);
    }

    #[test]
    fn undoing_a_completion_that_reflows_the_template_restores_every_block() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 540, 660, BlockKind::Deep);
        let first = flexible_block_on(day, 660, 720, BlockKind::Reactive);
        let committed_late = block_on(day, 780, 900, BlockKind::Deep);
        let second = flexible_block_on(day, 900, 1020, BlockKind::Admin);
        let mut planned = candidate_with_estimate("planned", Kind::Deep, 30);
        planned.plan(Some(committed.id), Some(0), test_clock().now);
        let originals = vec![committed, first, committed_late, second];
        let mut c = controller_with_blocks(vec![planned.clone()], originals.clone());

        c.dispatch(Command::Complete(planned.id)).unwrap();
        let moved: Vec<(u16, u16)> = c
            .blocks(day)
            .iter()
            .map(|block| (block.start_min, block.end_min))
            .collect();
        assert!(
            moved.contains(&(420, 480)) && moved.contains(&(660, 780)),
            "the completion reflows both flexible blocks: {moved:?}"
        );

        // The restored order briefly names a slot the other block still
        // occupies; the batch may pass through it but must end non-overlapping.
        c.undo().unwrap();
        let restored: Vec<Block> = c.blocks(day).into_iter().cloned().collect();
        assert_eq!(restored, originals);
        for (index, block) in restored.iter().enumerate() {
            assert!(
                restored
                    .iter()
                    .skip(index.saturating_add(1))
                    .all(|other| !blocks_overlap(block, other)),
                "the restored day has no overlap"
            );
        }
    }

    #[test]
    fn undo_after_rollover_does_not_leave_a_task_in_a_past_block() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let block = block_on(day1, 540, 660, BlockKind::Deep);
        let mut task = active_candidate("planned", Priority::P2, Kind::Deep);
        task.plan(Some(block.id), Some(0), ts(1));
        let clock = SharedClock::at(day1);
        let sink = MemSink::seeded(vec![task.clone()], vec![block.clone()]);
        let mut c = Controller::new(
            ControllerSeed {
                tasks: vec![task.clone()],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![block],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            sink,
            Box::new(clock.clone()),
        );
        c.dispatch(Command::SetPriority {
            id: task.id,
            priority: Priority::P3,
        })
        .unwrap();

        clock.advance(ts_within(day2, 9, 0), day2);
        assert_eq!(c.rollover(day2).unwrap(), vec![task.id]);
        assert_eq!(
            c.get(task.id).unwrap().block_id,
            None,
            "the rollover unplans it"
        );

        c.undo().unwrap();

        let restored = c.get(task.id).unwrap();
        assert_eq!(restored.priority, Priority::P2);
        assert_eq!(
            restored.block_id, None,
            "undo's normalisation must not leave the plan in a past block"
        );
        assert_eq!(c.sink().stored(task.id).unwrap().block_id, None);
    }

    #[test]
    fn undo_after_held_expiry_does_not_leave_a_stale_held_row() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 780, 900, BlockKind::Deep);
        let task = active_candidate("urgent", Priority::P1, Kind::Deep);
        let item = held_item(&task, ts_within(day, 8, 0), ts_within(day, 10, 0));
        let clock = SharedClock::at(day);
        let sink =
            MemSink::seeded(vec![task.clone()], vec![block.clone()]).with_held(vec![item.clone()]);
        let mut c = Controller::new(
            ControllerSeed {
                tasks: vec![task.clone()],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![block.clone()],
                held: vec![item.clone()],
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            sink,
            Box::new(clock.clone()),
        );
        c.dispatch(Command::ResolveHeld {
            id: item.id,
            action: HeldResolution::Dismiss,
        })
        .unwrap();
        assert_eq!(c.held(), [] as [&HeldItem; 0]);

        // Undo runs after the row's expiry, so restoring it must not leave an
        // expired item in the lane.
        clock.advance(ts_within(day, 12, 0), day);
        c.undo().unwrap();

        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert!(
            c.sink().held().is_empty(),
            "no stale held row survives the undo"
        );
        assert_eq!(
            c.get(task.id).unwrap().block_id,
            Some(block.id),
            "expiry defers the restored row into a live block"
        );
    }

    #[test]
    fn a_successful_entity_command_clears_the_redo_side_without_a_journal_entry() {
        let mut c = empty_controller();
        let Change::Captured(id) = c.dispatch(Command::Capture("first".into())).unwrap() else {
            panic!("expected a capture");
        };
        c.dispatch(Command::Accept(id)).unwrap();
        c.undo().unwrap();
        assert!(c.can_redo());

        c.dispatch(Command::CreateProject {
            name: "Work".into(),
        })
        .unwrap();

        assert!(!c.can_redo(), "a successful entity command clears redo");
        assert!(matches!(c.redo(), Err(DomainError::NothingToRedo)));
        assert!(
            c.sink().journal().iter().all(|entry| !entry.undone),
            "the store's redo side is cleared too"
        );
    }

    #[test]
    fn undoing_a_created_block_deletes_it_and_redo_restores_it() {
        let day = date(2026, 11, 25);
        let mut c = empty_controller();
        let Change::BlockCreated(id) = c
            .dispatch(Command::CreateBlock {
                date: day,
                start_min: 540,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            })
            .unwrap()
        else {
            panic!("expected a created block");
        };
        let created = c.sink().block(id).unwrap().clone();

        c.undo().unwrap();
        assert_eq!(c.blocks(day), [] as [&Block; 0]);
        assert!(c.sink().block(id).is_none());

        c.redo().unwrap();
        assert_eq!(c.blocks(day), vec![&created]);
        assert_eq!(c.sink().block(id).unwrap(), &created);
    }

    #[test]
    fn undoing_a_block_move_restores_the_original_interval() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

        c.dispatch(Command::MoveBlock {
            block: block.id,
            start_min: 600,
            end_min: 660,
        })
        .unwrap();
        let moved = c.sink().block(block.id).unwrap().clone();
        assert_eq!((moved.start_min, moved.end_min), (600, 660));

        c.undo().unwrap();
        assert_eq!(c.sink().block(block.id).unwrap(), &block);
        assert_eq!(
            (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
            (540, 600)
        );

        c.redo().unwrap();
        assert_eq!(c.sink().block(block.id).unwrap(), &moved);
        assert_eq!(
            (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
            (600, 660)
        );
    }

    #[test]
    fn undoing_a_block_delete_recreates_the_same_block() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

        c.dispatch(Command::DeleteBlock(block.id)).unwrap();
        assert_eq!(c.blocks(day), [] as [&Block; 0]);
        assert!(c.sink().block(block.id).is_none());

        c.undo().unwrap();
        assert_eq!(c.blocks(day), vec![&block], "same id and timestamps");
        assert_eq!(c.sink().block(block.id).unwrap(), &block);

        c.redo().unwrap();
        assert_eq!(c.blocks(day), [] as [&Block; 0]);
        assert!(c.sink().block(block.id).is_none());
    }

    #[test]
    fn undoing_block_kind_and_flexibility_restores_prior_values() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 600, BlockKind::Deep);
        let mut c = controller_with_blocks(Vec::new(), vec![block.clone()]);

        c.dispatch(Command::SetBlockKind {
            block: block.id,
            kind: BlockKind::Reactive,
        })
        .unwrap();
        let kind_changed = c.sink().block(block.id).unwrap().clone();
        assert_eq!(kind_changed.kind, BlockKind::Reactive);

        c.undo().unwrap();
        assert_eq!(c.sink().block(block.id).unwrap(), &block);
        c.redo().unwrap();
        assert_eq!(c.sink().block(block.id).unwrap(), &kind_changed);

        c.dispatch(Command::SetBlockFlexibility {
            block: block.id,
            flexibility: Flexibility::Flexible,
        })
        .unwrap();
        let flexibility_changed = c.sink().block(block.id).unwrap().clone();
        assert_eq!(flexibility_changed.flexibility, Flexibility::Flexible);

        c.undo().unwrap();
        assert_eq!(c.sink().block(block.id).unwrap(), &kind_changed);
        c.redo().unwrap();
        assert_eq!(c.sink().block(block.id).unwrap(), &flexibility_changed);
    }

    #[test]
    fn undoing_a_hold_deletes_the_held_row_and_redo_restores_it() {
        let day = date(2026, 11, 25);
        let block = block_on(day, 540, 660, BlockKind::Deep);
        let task = active_candidate("hold me", Priority::P4, Kind::Admin);
        let mut c = controller_with_blocks(vec![task.clone()], vec![block]);

        let Change::Held(held_id) = c.dispatch(Command::Hold(task.id)).unwrap() else {
            panic!("expected a held item");
        };
        let held = c.held()[0].clone();
        assert_eq!(held.id, held_id);
        assert_eq!(c.get(task.id).unwrap(), task, "holding changes no task");

        c.undo().unwrap();
        assert_eq!(c.held(), [] as [&HeldItem; 0]);
        assert_eq!(c.sink().held(), [] as [HeldItem; 0]);

        c.redo().unwrap();
        assert_eq!(c.held(), vec![&held]);
        assert_eq!(c.sink().held(), std::slice::from_ref(&held));
    }

    #[test]
    fn entity_creation_records_no_undo_entry() {
        let mut c = empty_controller();
        let Change::ProjectCreated(project) = c
            .dispatch(Command::CreateProject {
                name: "Work".into(),
            })
            .unwrap()
        else {
            panic!("expected a project");
        };
        c.dispatch(Command::CreateSection {
            project,
            name: "Admin".into(),
        })
        .unwrap();
        c.dispatch(Command::CreatePerson {
            name: "Priya".into(),
            handle: Some("@priya".into()),
        })
        .unwrap();

        assert!(!c.can_undo());
        assert!(!c.can_redo());
        assert_eq!(c.sink().journal(), [] as [UndoEntry; 0]);
    }

    #[test]
    fn template_returns_the_seeded_weekday_blocks() {
        let monday = crate::default_template(Weekday::Monday);
        let c = Controller::new(
            ControllerSeed {
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: vec![(Weekday::Monday, monday.clone())],
            },
            MemSink::default(),
            Box::new(test_clock()),
        );

        assert_eq!(c.template(Weekday::Monday), Some(monday.as_slice()));
        assert_eq!(c.template(Weekday::Tuesday), None);
    }

    #[test]
    fn accepting_a_plan_of_three_tasks_undoes_and_redoes_in_one_action() {
        let day = date(2026, 11, 25);
        let deep = block_on(day, 540, 600, BlockKind::Deep);
        let admin = block_on(day, 660, 720, BlockKind::Admin);
        let first = active_candidate("first", Priority::P1, Kind::Deep);
        let second = active_candidate("second", Priority::P2, Kind::Deep);
        let third = active_candidate("third", Priority::P1, Kind::Admin);
        let before = [first.clone(), second.clone(), third.clone()];
        let mut c = controller_with_blocks(before.to_vec(), vec![admin.clone(), deep.clone()]);

        c.dispatch(Command::AcceptPlan { date: day }).unwrap();
        assert!(c.can_undo());
        assert!(!c.can_redo());
        let events_before_undo = c.sink().events().len();

        c.undo().unwrap();
        for task in &before {
            assert_eq!(c.get(task.id).unwrap(), *task, "one action restored all");
        }
        assert_eq!(c.sink().events().len(), events_before_undo + 1);

        c.redo().unwrap();
        assert_eq!(c.get(first.id).unwrap().block_id, Some(deep.id));
        assert_eq!(c.get(second.id).unwrap().block_id, Some(deep.id));
        assert_eq!(c.get(third.id).unwrap().block_id, Some(admin.id));
    }

    #[test]
    fn redo_applies_the_oldest_undone_entry_first() {
        let day = date(2026, 11, 25);
        let mut c = controller_with_blocks(Vec::new(), Vec::new());
        let Change::BlockCreated(id) = c
            .dispatch(Command::CreateBlock {
                date: day,
                start_min: 540,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            })
            .unwrap()
        else {
            panic!("expected a created block");
        };
        c.dispatch(Command::MoveBlock {
            block: id,
            start_min: 600,
            end_min: 660,
        })
        .unwrap();
        assert_eq!(
            (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
            (600, 660)
        );

        c.undo().unwrap();
        assert_eq!(
            (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
            (540, 600),
            "the move is undone first"
        );
        assert!(c.can_redo());
        c.undo().unwrap();
        assert!(c.blocks(day).is_empty(), "the creation is undone second");
        assert!(!c.can_undo());
        assert!(c.can_redo());

        c.redo().unwrap();
        assert_eq!(
            (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
            (540, 600),
            "the creation is redone first"
        );
        assert!(c.can_redo());
        c.redo().unwrap();
        assert_eq!(
            (c.blocks(day)[0].start_min, c.blocks(day)[0].end_min),
            (600, 660),
            "the move is redone last"
        );
        assert!(!c.can_redo());
    }

    #[test]
    fn redo_replays_capture_then_complete_in_command_order() {
        let mut c = controller_with(vec![], test_clock());
        let id = capture_one(&mut c, "two levels");
        let captured = c.get(id).unwrap();
        c.dispatch(Command::Complete(id)).unwrap();
        let done = c.get(id).unwrap();

        c.undo().unwrap();
        c.undo().unwrap();
        assert!(c.get(id).is_none());
        assert!(c.can_redo());

        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), captured, "capture is redone first");
        assert!(c.can_redo());
        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), done, "completion is redone last");
        assert!(!c.can_redo());
    }

    #[test]
    fn undoing_a_wip_cap_change_removes_a_row_that_did_not_exist() {
        let mut c = controller_with(vec![], test_clock());
        assert_eq!(c.wip().1, WipCap::default());
        c.dispatch(Command::SetWipCap(3)).unwrap();
        assert_eq!(c.wip().1.get(), 3);
        assert_eq!(c.sink().setting("wip_cap"), Some("3"));

        c.undo().unwrap();
        assert_eq!(c.wip().1, WipCap::default());
        assert_eq!(
            c.sink().setting("wip_cap"),
            None,
            "undo removes the row instead of writing the default"
        );

        c.redo().unwrap();
        assert_eq!(c.wip().1.get(), 3);
        assert_eq!(c.sink().setting("wip_cap"), Some("3"));
    }

    #[test]
    fn undoing_a_wip_cap_change_restores_a_prior_stored_value() {
        let mut c = Controller::new(
            ControllerSeed {
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::new(5).unwrap(),
                cap_persisted: true,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );

        c.dispatch(Command::SetWipCap(3)).unwrap();
        c.undo().unwrap();
        assert_eq!(c.wip().1.get(), 5);
        assert_eq!(c.sink().setting("wip_cap"), Some("5"));
    }

    #[test]
    fn a_failed_journal_write_keeps_the_command_successful() {
        let mut c = controller_with(vec![], test_clock());
        c.sink_mut().fail_next_push_undo();

        let Change::Captured(id) = c
            .dispatch(Command::Capture("still durable".into()))
            .unwrap()
        else {
            panic!("expected the command to succeed");
        };
        let stored = c.sink().stored(id).unwrap();
        assert_eq!(stored.title, "still durable");
        assert_eq!(c.get(id).unwrap(), *stored);
        assert_eq!(c.sink().events().len(), 1, "the command event landed");
        assert!(!c.can_undo(), "no journal entry was recorded");
        assert_eq!(c.sink().undo_entries(1).len(), 0);
    }

    #[test]
    fn a_partial_reflow_failure_records_the_blocks_that_moved() {
        let day = date(2026, 11, 25);
        let committed = block_on(day, 600, 660, BlockKind::Deep);
        let first = flexible_block_on(day, 720, 780, BlockKind::Admin);
        let second = flexible_block_on(day, 900, 960, BlockKind::Reactive);
        let mut c =
            controller_with_blocks(Vec::new(), vec![committed, first.clone(), second.clone()]);
        c.sink_mut().fail_block_after(1);

        assert!(matches!(
            c.dispatch(Command::ReflowDay(day)),
            Err(DomainError::Persistence(SinkError::Backend(_)))
        ));
        let first_after = c.sink().block(first.id).unwrap();
        assert_eq!(
            (first_after.start_min, first_after.end_min),
            (420, 480),
            "the first move is durable"
        );
        assert_eq!(
            (
                c.sink().block(second.id).unwrap().start_min,
                c.sink().block(second.id).unwrap().end_min
            ),
            (900, 960),
            "the failed second move did not land"
        );
        assert!(c.can_undo(), "the partial effect was journaled");

        c.undo().unwrap();
        let restored = c.sink().block(first.id).unwrap();
        assert_eq!((restored.start_min, restored.end_min), (720, 780));
    }

    #[test]
    fn a_failed_undo_leaves_memory_and_the_journal_flag_untouched() {
        let mut c = controller_with(vec![], test_clock());
        let id = capture_one(&mut c, "keep me");
        c.dispatch(Command::Complete(id)).unwrap();
        let done = c.get(id).unwrap();
        let events = c.sink().events().len();
        c.sink_mut().fail_next_undo();

        assert!(matches!(
            c.undo(),
            Err(DomainError::Persistence(SinkError::Backend(_)))
        ));
        assert_eq!(c.get(id).unwrap(), done, "memory did not move");
        assert!(c.can_undo());
        assert!(!c.can_redo());
        assert_eq!(c.sink().events().len(), events, "no event was appended");
        assert!(
            c.sink()
                .undo_entries(1)
                .first()
                .is_some_and(|entry| !entry.undone),
            "the entry stays on the undo side"
        );

        // The injected failure is consumed, so the retry behaves normally.
        c.undo().unwrap();
        assert_ne!(c.get(id).unwrap(), done);
        assert!(c.can_redo());
    }

    #[test]
    fn a_restart_seeds_the_journal_and_can_undo() {
        let mut c = controller_with(vec![], test_clock());
        let id = capture_one(&mut c, "survive restart");
        let before = c.get(id).unwrap();
        c.dispatch(Command::Complete(id)).unwrap();
        let done = c.get(id).unwrap();

        let sink = c.into_sink();
        let journal = sink.undo_entries(50);
        assert_eq!(journal.len(), 2, "capture and completion");
        let mut restarted = Controller::new(
            ControllerSeed {
                tasks: vec![done],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: journal,
                templates: Vec::new(),
            },
            sink,
            Box::new(test_clock()),
        );
        assert!(restarted.can_undo());
        restarted.undo().unwrap();
        assert_eq!(restarted.get(id).unwrap(), before);
    }

    fn person(name: &str) -> Person {
        Person::new(name, None, ts(1)).unwrap()
    }

    #[test]
    fn delegating_a_held_task_removes_the_held_row() {
        let day = date(2026, 11, 25);
        let mut c = controller_with(vec![], FixedClock::at(day));
        c.dispatch(Command::CreateBlock {
            date: day,
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Admin,
            flexibility: Flexibility::Flexible,
            project: None,
            section: None,
        })
        .unwrap();
        let Change::Captured(id) = c.dispatch(Command::Capture("urgent !p1".into())).unwrap()
        else {
            unreachable!()
        };
        assert_eq!(c.held().len(), 1, "P1 capture enters the held lane");

        let Change::PersonCreated(person) = c
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .unwrap()
        else {
            unreachable!()
        };
        c.dispatch(Command::Delegate {
            id,
            person,
            chase_on: None,
        })
        .unwrap();

        assert!(
            c.held().is_empty(),
            "delegation frees the held slot in the same transaction"
        );
        assert_eq!(c.get(id).unwrap().state, State::Waiting);
    }

    #[test]
    fn delegate_defaults_the_chase_and_writes_one_event() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        let events_before = c.sink().events().len();

        let change = c
            .dispatch(Command::Delegate {
                id,
                person: person_id,
                chase_on: None,
            })
            .unwrap();

        assert_eq!(change, Change::Updated(id));
        let task = c.get(id).unwrap();
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.assignee_id, Some(person_id));
        assert_eq!(task.chase_on, Some(crate::default_chase_date(day)));
        assert_eq!(task.delegated_at, Some(test_clock().now));
        assert_eq!(c.sink().stored(id).unwrap(), &task);

        let events = c.sink().events();
        assert_eq!(events.len(), events_before + 1);
        let event = events.last().unwrap();
        assert_eq!(event.kind, EventKind::Delegated);
        assert_eq!(event.before.as_ref().unwrap()["state"], "inbox");
        assert_eq!(event.after.as_ref().unwrap()["state"], "waiting");
        assert_eq!(
            event.after.as_ref().unwrap()["chase_on"],
            task.chase_on.unwrap().to_string()
        );
    }

    #[test]
    fn delegate_accepts_an_explicit_chase_and_rejects_an_unknown_person() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        let before = c.get(id).unwrap();
        let events_before = c.sink().events().len();
        let missing = PersonId::new();

        assert_eq!(
            c.dispatch(Command::Delegate {
                id,
                person: missing,
                chase_on: None,
            }),
            Err(DomainError::PersonNotFound(missing))
        );
        assert_eq!(c.get(id).unwrap(), before);
        assert_eq!(c.sink().events().len(), events_before);

        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: Some(date(2026, 12, 9)),
        })
        .unwrap();
        assert_eq!(c.get(id).unwrap().chase_on, Some(date(2026, 12, 9)));
    }

    #[test]
    fn starting_a_waiting_task_is_refused_and_keeps_its_delegation() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        let waiting = c.get(id).unwrap();
        let events_before = c.sink().events().len();
        let wip_before = c.wip();

        assert_eq!(
            c.dispatch(Command::Start(id)),
            Err(DomainError::InvalidTransition {
                action: "start",
                state: State::Waiting,
            })
        );
        assert_eq!(c.get(id).unwrap(), waiting);
        assert_eq!(c.get(id).unwrap().assignee_id, Some(person_id));
        assert_eq!(c.sink().events().len(), events_before);
        assert_eq!(c.wip(), wip_before);
    }

    #[test]
    fn delegating_started_work_keeps_started_at_but_frees_wip_and_resume_restores_it() {
        let person = person("Sam");
        let person_id = person.id;
        let task = started_task();
        let id = task.id;
        let started_at = task.started_at;
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![person],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );
        assert_eq!(c.wip().0, 1);

        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        let waiting = c.get(id).unwrap();
        assert_eq!(waiting.state, State::Waiting);
        assert_eq!(waiting.started_at, started_at);
        assert_eq!(c.wip().0, 0, "waiting work never counts against WIP");

        c.dispatch(Command::ResumeWaiting(id)).unwrap();
        let resumed = c.get(id).unwrap();
        assert_eq!(resumed.state, State::Active);
        assert_eq!(resumed.started_at, started_at);
        assert_eq!(resumed.assignee_id, None);
        assert_eq!(c.wip().0, 1, "resuming restores WIP counting");
    }

    #[test]
    fn resuming_started_work_at_the_wip_cap_is_refused_until_a_slot_frees() {
        let person = person("Priya");
        let person_id = person.id;
        let first = started_task();
        let first_id = first.id;
        let started_at = first.started_at;
        let mut second = Task::new("second", ts(10)).unwrap();
        second.state = State::Active;
        second.activated_at = Some(ts(10));
        let second_id = second.id;
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![first, second],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![person],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::new(1).unwrap(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            MemSink::default(),
            Box::new(test_clock()),
        );
        c.dispatch(Command::Delegate {
            id: first_id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        c.dispatch(Command::Start(second_id)).unwrap();
        assert_eq!(c.wip().0, 1);
        let waiting = c.get(first_id).unwrap();
        let events_before = c.sink().events().len();

        assert_eq!(
            c.dispatch(Command::ResumeWaiting(first_id)),
            Err(DomainError::WipLimit { cap: 1, started: 1 })
        );
        assert_eq!(c.get(first_id).unwrap(), waiting);
        assert_eq!(c.get(first_id).unwrap().state, State::Waiting);
        assert_eq!(c.sink().stored(first_id).unwrap(), &waiting);
        assert_eq!(c.sink().events().len(), events_before, "no write happened");

        c.dispatch(Command::Complete(second_id)).unwrap();
        assert_eq!(c.wip().0, 0);
        c.dispatch(Command::ResumeWaiting(first_id)).unwrap();
        let resumed = c.get(first_id).unwrap();
        assert_eq!(resumed.state, State::Active);
        assert_eq!(resumed.started_at, started_at);
        assert_eq!(c.wip().0, 1);
    }

    #[test]
    fn resume_returns_to_active_clears_delegation_and_writes_one_event() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        let waiting = c.get(id).unwrap();
        let events_before = c.sink().events().len();

        let change = c.dispatch(Command::ResumeWaiting(id)).unwrap();

        assert_eq!(change, Change::Updated(id));
        let task = c.get(id).unwrap();
        assert_eq!(task.state, State::Active);
        assert_eq!(task.assignee_id, None);
        assert_eq!(task.delegated_at, None);
        assert_eq!(task.chase_on, None);
        assert_eq!(c.sink().stored(id).unwrap(), &task);
        let events = c.sink().events();
        assert_eq!(events.len(), events_before + 1);
        let event = events.last().unwrap();
        assert_eq!(event.kind, EventKind::Resumed);
        assert_eq!(event.before.as_ref().unwrap()["state"], "waiting");
        assert_eq!(event.after.as_ref().unwrap()["state"], "active");
        assert_eq!(waiting.state, State::Waiting);
    }

    #[test]
    fn push_chase_updates_only_a_waiting_task_and_writes_one_event() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        let waiting = c.get(id).unwrap();
        let events_before = c.sink().events().len();

        let change = c
            .dispatch(Command::PushChase { id, chase_on: None })
            .unwrap();

        assert_eq!(change, Change::Updated(id));
        let task = c.get(id).unwrap();
        assert_eq!(task.state, State::Waiting);
        assert_eq!(task.chase_on, Some(crate::default_chase_date(day)));
        assert_eq!(c.sink().stored(id).unwrap(), &task);
        let events = c.sink().events();
        assert_eq!(events.len(), events_before + 1);
        let event = events.last().unwrap();
        assert_eq!(event.kind, EventKind::ChasePushed);
        assert_eq!(
            event.before.as_ref().unwrap()["chase_on"],
            waiting.chase_on.unwrap().to_string()
        );
        assert_eq!(
            event.after.as_ref().unwrap()["chase_on"],
            task.chase_on.unwrap().to_string()
        );

        c.dispatch(Command::PushChase {
            id,
            chase_on: Some(date(2026, 12, 10)),
        })
        .unwrap();
        assert_eq!(c.get(id).unwrap().chase_on, Some(date(2026, 12, 10)));

        c.dispatch(Command::ResumeWaiting(id)).unwrap();
        let events_before = c.sink().events().len();
        assert_eq!(
            c.dispatch(Command::PushChase { id, chase_on: None }),
            Err(DomainError::NotWaiting)
        );
        assert_eq!(c.sink().events().len(), events_before);
    }

    #[test]
    fn undoing_a_delegation_restores_the_inbox_row_and_redo_reapplies_it() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        let before = c.get(id).unwrap();
        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        let delegated = c.get(id).unwrap();

        let outcome = c.undo().unwrap();
        assert_eq!(outcome.label, "delegate task");
        assert_eq!(c.get(id).unwrap(), before);
        assert_eq!(c.sink().stored(id).unwrap(), &before);

        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), delegated);
        assert_eq!(c.sink().stored(id).unwrap(), &delegated);
    }

    #[test]
    fn undoing_a_resume_restores_the_waiting_row_and_redo_reapplies_it() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        let waiting = c.get(id).unwrap();
        c.dispatch(Command::ResumeWaiting(id)).unwrap();
        let resumed = c.get(id).unwrap();

        let outcome = c.undo().unwrap();
        assert_eq!(outcome.label, "resume task");
        assert_eq!(c.get(id).unwrap(), waiting);
        assert_eq!(c.sink().stored(id).unwrap(), &waiting);

        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), resumed);
        assert_eq!(c.sink().stored(id).unwrap(), &resumed);
    }

    #[test]
    fn undoing_a_push_chase_restores_the_previous_date_and_redo_reapplies_it() {
        let day = date(2026, 11, 25);
        let person = person("Priya");
        let person_id = person.id;
        let mut c = controller_with_people(vec![person], FixedClock::at(day));
        let id = capture_one(&mut c, "hand off the deck");
        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();
        let waiting = c.get(id).unwrap();
        c.dispatch(Command::PushChase {
            id,
            chase_on: Some(date(2026, 12, 10)),
        })
        .unwrap();
        let pushed = c.get(id).unwrap();

        let outcome = c.undo().unwrap();
        assert_eq!(outcome.label, "push chase");
        assert_eq!(c.get(id).unwrap(), waiting);
        assert_eq!(c.sink().stored(id).unwrap(), &waiting);

        c.redo().unwrap();
        assert_eq!(c.get(id).unwrap(), pushed);
        assert_eq!(c.sink().stored(id).unwrap(), &pushed);
    }

    #[test]
    fn a_failed_delegation_write_leaves_the_index_and_log_untouched() {
        let person = person("Priya");
        let person_id = person.id;
        let mut c = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![person],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
            },
            UpdateFails::default(),
            Box::new(test_clock()),
        );
        let Change::Captured(id) = c
            .dispatch(Command::Capture("hand off the deck".into()))
            .unwrap()
        else {
            unreachable!()
        };
        let before = c.get(id).unwrap();
        let events_before = c.sink().inner().events().len();

        assert!(matches!(
            c.dispatch(Command::Delegate {
                id,
                person: person_id,
                chase_on: None,
            }),
            Err(DomainError::Persistence(SinkError::Backend(_)))
        ));
        assert_eq!(c.get(id).unwrap(), before);
        assert_eq!(c.sink().inner().stored(id).unwrap(), &before);
        assert_eq!(c.sink().inner().events().len(), events_before);
    }
}

#[cfg(test)]
#[path = "controller_people_tests.rs"]
mod people_sections_tests;

#[cfg(test)]
mod folder_tests {
    use super::*;
    use crate::entities::{Project, Section};
    use crate::test_support::*;

    fn controller() -> (Controller<MemSink>, ProjectId, SectionId) {
        let project = Project::new("Website", ts(1)).unwrap();
        let project_id = project.id;
        let section = Section::new(project_id, "Copy", 0).unwrap();
        let section_id = section.id;
        let controller = Controller::new(
            ControllerSeed {
                tasks: Vec::new(),
                projects: vec![project],
                sections: vec![section],
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: CalendarPrefs::default(),
                undo_entries: Vec::new(),
                templates: Vec::new(),
            },
            MemSink::default(),
            Box::new(FixedClock::at(date(2026, 11, 25))),
        );
        (controller, project_id, section_id)
    }

    fn names(controller: &Controller<MemSink>) -> Vec<String> {
        controller
            .folders()
            .iter()
            .map(|folder| folder.name.clone())
            .collect()
    }

    #[test]
    fn folders_are_created_in_order_and_reject_duplicate_names() {
        let (mut controller, _, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        controller
            .dispatch(Command::CreateFolder {
                name: "Side Projects".into(),
            })
            .unwrap();
        assert_eq!(names(&controller), ["Work", "Side Projects"]);
        assert_eq!(controller.folders()[1].position, 1);

        assert!(matches!(
            controller.dispatch(Command::CreateFolder {
                name: "work".into()
            }),
            Err(DomainError::DuplicateName { entity: "folder" })
        ));
        assert!(matches!(
            controller.dispatch(Command::CreateFolder { name: "  ".into() }),
            Err(DomainError::EmptyName)
        ));
    }

    #[test]
    fn create_folder_undoes_and_redoes() {
        let (mut controller, _, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let id = controller.folders()[0].id;
        assert_eq!(controller.undo().unwrap().label, "create folder");
        assert_eq!(controller.folders(), [] as [Folder; 0]);
        controller.redo().unwrap();
        assert_eq!(controller.folders()[0].id, id);
    }

    #[test]
    fn move_folder_reorders_densely_and_undo_restores_the_old_order() {
        let (mut controller, _, _) = controller();
        for name in ["Work", "Personal", "Later"] {
            controller
                .dispatch(Command::CreateFolder { name: name.into() })
                .unwrap();
        }
        let later = controller.folders()[2].id;
        controller
            .dispatch(Command::MoveFolder {
                id: later,
                position: 0,
            })
            .unwrap();
        assert_eq!(names(&controller), ["Later", "Work", "Personal"]);
        assert_eq!(
            controller
                .folders()
                .iter()
                .map(|folder| folder.position)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );

        controller.undo().unwrap();
        assert_eq!(names(&controller), ["Work", "Personal", "Later"]);
    }

    #[test]
    fn rename_folder_rejects_duplicates_and_undoes() {
        let (mut controller, _, _) = controller();
        for name in ["Work", "Personal"] {
            controller
                .dispatch(Command::CreateFolder { name: name.into() })
                .unwrap();
        }
        let work = controller.folders()[0].id;
        assert!(matches!(
            controller.dispatch(Command::RenameFolder {
                id: work,
                name: "personal".into()
            }),
            Err(DomainError::DuplicateName { entity: "folder" })
        ));
        controller
            .dispatch(Command::RenameFolder {
                id: work,
                name: "Clients".into(),
            })
            .unwrap();
        assert_eq!(names(&controller), ["Clients", "Personal"]);
        controller.undo().unwrap();
        assert_eq!(names(&controller), ["Work", "Personal"]);
    }

    #[test]
    fn deleting_a_folder_unfiles_projects_and_undo_restores_them() {
        let (mut controller, project, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let folder = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project,
                folder: Some(folder),
            })
            .unwrap();
        assert_eq!(controller.project_folder(project), Some(folder));

        controller.dispatch(Command::DeleteFolder(folder)).unwrap();
        assert_eq!(controller.folders(), [] as [Folder; 0]);
        assert_eq!(controller.project_folder(project), None);
        assert_eq!(controller.projects.len(), 1, "the project survives");

        controller.undo().unwrap();
        assert_eq!(controller.folders().len(), 1);
        assert_eq!(controller.project_folder(project), Some(folder));
    }

    #[test]
    fn projects_file_and_unfile_with_undo() {
        let (mut controller, project, _) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let folder = controller.folders()[0].id;
        controller
            .dispatch(Command::SetProjectFolder {
                project,
                folder: Some(folder),
            })
            .unwrap();
        controller
            .dispatch(Command::SetProjectFolder {
                project,
                folder: None,
            })
            .unwrap();
        assert_eq!(controller.project_folder(project), None);
        controller.undo().unwrap();
        assert_eq!(controller.project_folder(project), Some(folder));
        assert!(matches!(
            controller.dispatch(Command::SetProjectFolder {
                project,
                folder: Some(FolderId::new())
            }),
            Err(DomainError::FolderNotFound(_))
        ));
    }

    #[test]
    fn icons_set_and_clear_on_every_target_with_undo() {
        let (mut controller, project, section) = controller();
        controller
            .dispatch(Command::CreateFolder {
                name: "Work".into(),
            })
            .unwrap();
        let folder = controller.folders()[0].id;
        let targets = [
            IconTarget::Folder(folder),
            IconTarget::Project(project),
            IconTarget::Section(section),
        ];
        for target in targets {
            controller
                .dispatch(Command::SetIcon {
                    target,
                    icon: Some("tabler:book".into()),
                })
                .unwrap();
            let stored = match target {
                IconTarget::Folder(id) => controller
                    .folders()
                    .iter()
                    .find(|folder| folder.id == id)
                    .and_then(|folder| folder.icon.clone()),
                IconTarget::Project(id) => controller.project_icon(id).map(str::to_owned),
                IconTarget::Section(id) => controller.section_icon(id).map(str::to_owned),
            };
            assert_eq!(stored.as_deref(), Some("tabler:book"));
        }

        controller.undo().unwrap();
        assert_eq!(controller.section_icon(section), None);
        controller.redo().unwrap();
        assert_eq!(controller.section_icon(section), Some("tabler:book"));

        assert!(matches!(
            controller.dispatch(Command::SetIcon {
                target: IconTarget::Project(project),
                icon: Some("home".into())
            }),
            Err(DomainError::InvalidIcon { .. })
        ));
    }

    #[test]
    fn existing_entity_commands_still_record_no_undo_entry() {
        let (mut controller, _, _) = controller();
        controller
            .dispatch(Command::CreateProject {
                name: "Second".into(),
            })
            .unwrap();
        assert!(matches!(controller.undo(), Err(DomainError::NothingToUndo)));
    }
}

#[cfg(test)]
#[path = "controller_recurrence_tests.rs"]
mod recurrence_tests;
