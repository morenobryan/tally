//! The command and change vocabulary the controller speaks.

use std::fmt;

use jiff::civil::Weekday;

use crate::calendar_events::CalendarPrefs;
use crate::day::{BlockId, BlockKind, Flexibility, HeldId, TemplateBlock};
use crate::entities::{FolderId, IconTarget, PersonId, ProjectId, SectionId};
use crate::held::HeldResolution;
use crate::ids::TaskId;
use crate::recurrence::{PreferredBlock, Recurrence};
use crate::task::Priority;
use crate::time::{LocalDate, Timestamp};
use crate::wip::WipCap;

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
    /// planner's next-fit. Refuses with [`DomainError::NoRoom`](crate::DomainError::NoRoom) when none does.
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
    pub(super) const fn undo_label(&self) -> &'static str {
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
