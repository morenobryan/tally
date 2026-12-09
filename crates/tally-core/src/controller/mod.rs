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

mod blocks;
mod command;
mod folders;
mod held_lane;
mod history;
mod planning;
mod projects;
mod reads;
mod recurring;
mod settings;
mod tasks;

pub use command::{Change, Command};

use std::fmt;

use jiff::civil::Weekday;
use serde::Serialize;
use serde_json::Value;

use std::collections::{HashMap, HashSet};

use crate::calendar_events::CalendarPrefs;
use crate::day::{Block, BlockKind, Flexibility, HeldItem, TemplateBlock};
use crate::entities::{
    Folder, FolderId, Person, Project, ProjectId, ProjectMeta, Section, SectionId,
};
use crate::error::DomainError;
use crate::held;
use crate::ids::TaskId;
use crate::index::TaskIndex;
use crate::journal::Rows;
use crate::ports::{Event, EventKind, SinkError, TaskSink};
use crate::task::Task;
use crate::time::{Clock, LocalDate, Timestamp};
use crate::undo::{UNDO_LIMIT, UndoEntry, UndoOp};
use crate::wip::WipCap;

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
    /// Every block, on any date; writes are journalled for undo.
    blocks: Rows<Block>,
    /// The held lane, oldest arrival first; writes are journalled for undo.
    held: Rows<HeldItem>,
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
            blocks: blocks.into(),
            held: held.into(),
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
        let before = self.begin_journal();
        let label = cmd.undo_label();
        let result = self.dispatch_inner(cmd, now);
        let succeeded = result.is_ok();
        // Record even a partial effect: re-flow can move some blocks and then
        // fail on a later write, and those moves must remain undoable.
        self.record_undo(label, now, before, succeeded);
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
        let before = self.begin_journal();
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
        self.record_undo(label, now, before, failure.is_none());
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
        let before = self.begin_journal();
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
        self.record_undo(label, now, before, failure.is_none());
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

    /// Test-only write access to the sink.
    #[cfg(test)]
    pub(crate) const fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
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

/// Notice returned when a flexible block had no free slot during re-flow.
const REFLOW_NOTICE: &str = "a flexible block had no free slot and stayed put";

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

/// Maps a sink failure caused by a block write to the matching domain error.
fn block_failure(error: SinkError) -> DomainError {
    match error {
        SinkError::BlockNotEmpty => DomainError::BlockNotEmpty,
        SinkError::BlockOverlap => DomainError::BlocksOverlap,
        other @ SinkError::Backend(_) => DomainError::Persistence(other),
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
mod tests;
