//! Helpers for tests in this crate and in crates that depend on it.

use jiff::tz::TimeZone;

use crate::capture::{NameResolver, Resolved};
use crate::controller::{Controller, ControllerSeed};
use crate::day::{Block, BlockId, HeldId, HeldItem, blocks_overlap};
use crate::entities::{
    Folder, FolderId, IconTarget, Person, PersonId, Project, ProjectId, Section, SectionId,
};
use crate::ids::TaskId;
use crate::ports::{Event, SinkError, TaskSink};
use crate::query::Query;
use crate::task::{Priority, State, Task};
pub use crate::time::FixedClock;
use crate::time::{LocalDate, Timestamp};
use crate::undo::{UNDO_LIMIT, UndoEntry, UndoId, UndoOp};
use crate::wip::WipCap;

/// Builds a calendar date from its year, month, and day.
#[must_use]
pub const fn date(y: i16, m: i8, d: i8) -> LocalDate {
    jiff::civil::date(y, m, d)
}

/// Builds an instant `millis` milliseconds after the UNIX epoch.
///
/// # Panics
///
/// Panics only when `millis` falls outside the range representable by
/// [`Timestamp`], which no test value does.
#[must_use]
#[allow(clippy::expect_used)]
pub fn ts(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).expect("test instants are representable")
}

/// Builds an instant at `hour`:`minute` UTC on `date`.
///
/// # Panics
///
/// Panics only if the conversion to UTC fails, which cannot happen for a valid
/// date with an hour and minute in range.
#[must_use]
#[allow(clippy::expect_used)]
pub fn ts_within(date: LocalDate, hour: i8, minute: i8) -> Timestamp {
    date.at(hour, minute, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .expect("UTC civil datetimes are unambiguous")
        .timestamp()
}

/// Builds an unfiltered query at `now` that hides future snoozes.
#[must_use]
pub const fn q_at(now: Timestamp) -> Query {
    Query::new(now)
}

/// Returns the documented ordering key for `task`.
///
/// The third element is the raw due date. The index places `None` after every
/// date, so compare this key only where the due dates are uniform, as the
/// ordering property test does.
#[must_use]
pub const fn sort_key(task: &Task) -> (u8, u8, Option<LocalDate>, Timestamp, TaskId) {
    (
        state_rank(task.state),
        task.priority.as_u8(),
        task.due_on,
        task.created_at,
        task.id,
    )
}

const fn state_rank(state: State) -> u8 {
    match state {
        State::Inbox => 0,
        State::Active => 1,
        State::Waiting => 2,
        State::Done => 3,
        State::Dropped => 4,
    }
}

/// A [`TaskSink`] that keeps every write in memory.
///
/// A commit can be made to fail once, which lets a test prove the controller
/// reports a persistence failure without changing the index or the log.
#[derive(Debug, Clone, Default)]
pub struct MemSink {
    inserted: Vec<Task>,
    updated: Vec<Task>,
    projects: Vec<Project>,
    sections: Vec<Section>,
    folders: Vec<Folder>,
    project_folders: Vec<(ProjectId, Option<FolderId>)>,
    icons: Vec<(IconTarget, Option<String>)>,
    persons: Vec<Person>,
    blocks: Vec<Block>,
    held: Vec<HeldItem>,
    settings: Vec<(String, String)>,
    events: Vec<Event>,
    undo_log: Vec<UndoEntry>,
    fail_insert: bool,
    fail_entity: bool,
    fail_plan: bool,
    fail_held: Option<SinkError>,
    fail_undo: Option<SinkError>,
    fail_push_undo: Option<SinkError>,
    fail_block_after: Option<usize>,
}

impl MemSink {
    /// Builds a sink that already holds `tasks` and `blocks`, as a reloaded
    /// store would.
    #[must_use]
    pub fn seeded(tasks: Vec<Task>, blocks: Vec<Block>) -> Self {
        Self {
            inserted: tasks,
            blocks,
            ..Self::default()
        }
    }

    /// Adds the items a reloaded store would already hold in the held lane.
    #[must_use]
    pub fn with_held(mut self, held: Vec<HeldItem>) -> Self {
        self.held = held;
        self
    }

    /// Adds the journal a reloaded store would already hold.
    #[must_use]
    pub fn with_undo_entries(mut self, entries: Vec<UndoEntry>) -> Self {
        self.undo_log = entries;
        self
    }

    /// Returns the task with `id` as the sink last saw it.
    ///
    /// An update wins over the original insert.
    #[must_use]
    pub fn stored(&self, id: TaskId) -> Option<&Task> {
        self.updated
            .iter()
            .rev()
            .find(|task| task.id == id)
            .or_else(|| self.inserted.iter().rev().find(|task| task.id == id))
    }

    /// Returns the events appended so far, oldest first.
    #[must_use]
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Returns every entity write the sink has seen, newest last.
    #[must_use]
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// Returns every section write the sink has seen, newest last.
    #[must_use]
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Returns every person write the sink has seen, newest last.
    #[must_use]
    pub fn persons(&self) -> &[Person] {
        &self.persons
    }

    /// Returns the last value written for `key`, or `None` when unset.
    #[must_use]
    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings
            .iter()
            .rev()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, value)| value.as_str())
    }

    /// Returns the blocks the sink currently holds.
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Returns the held lane as the sink currently holds it.
    #[must_use]
    pub fn held(&self) -> &[HeldItem] {
        &self.held
    }

    /// Returns the journal newest first, as a reloaded store would.
    #[must_use]
    pub fn undo_entries(&self, limit: usize) -> Vec<UndoEntry> {
        let mut entries = self.undo_log.clone();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.seq));
        entries.truncate(limit);
        entries
    }

    /// Returns the journal in insertion order.
    #[must_use]
    pub fn journal(&self) -> &[UndoEntry] {
        &self.undo_log
    }

    /// Makes the next held write fail as a whole.
    pub fn fail_next_held(&mut self) {
        self.fail_held = Some(SinkError::Backend("injected held failure".into()));
    }

    /// Makes the next undo/redo operation fail as a whole.
    pub fn fail_next_undo(&mut self) {
        self.fail_undo = Some(SinkError::Backend("injected undo failure".into()));
    }

    /// Makes the next undo/redo operation fail with `error`.
    pub fn fail_next_undo_with(&mut self, error: SinkError) {
        self.fail_undo = Some(error);
    }

    /// Makes the next journal append fail as a whole.
    pub fn fail_next_push_undo(&mut self) {
        self.fail_push_undo = Some(SinkError::Backend("injected journal failure".into()));
    }

    /// Lets `successes` block writes through, then fails the next one.
    pub const fn fail_block_after(&mut self, successes: usize) {
        self.fail_block_after = Some(successes);
    }

    /// Returns whether a held failure is still armed.
    #[must_use]
    pub const fn held_failure_armed(&self) -> bool {
        self.fail_held.is_some()
    }

    /// Returns the block with `id`, or `None` when it is not stored.
    #[must_use]
    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    /// Makes the next [`TaskSink::commit_insert`] fail as a whole.
    pub const fn fail_next_insert(&mut self) {
        self.fail_insert = true;
    }

    /// Makes the next entity or setting write fail as a whole.
    pub const fn fail_next_entity(&mut self) {
        self.fail_entity = true;
    }

    /// Makes the next [`TaskSink::commit_plan`] fail as a whole.
    pub const fn fail_next_plan(&mut self) {
        self.fail_plan = true;
    }

    fn take_entity_failure(&mut self) -> Option<SinkError> {
        if self.fail_entity {
            self.fail_entity = false;
            return Some(SinkError::Backend("injected entity failure".into()));
        }
        None
    }

    /// Returns whether any current task is planned into `id`.
    fn block_has_tasks(&self, id: BlockId) -> bool {
        self.updated
            .iter()
            .map(|task| task.id)
            .chain(self.inserted.iter().map(|task| task.id))
            .any(|task_id| {
                self.stored(task_id)
                    .is_some_and(|task| task.block_id == Some(id))
            })
    }
}

impl TaskSink for MemSink {
    fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        if self.fail_insert {
            self.fail_insert = false;
            return Err(SinkError::Backend("injected insert failure".into()));
        }
        self.inserted.push(task.clone());
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_update(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        self.updated.push(task.clone());
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_update_unhold(
        &mut self,
        task: &Task,
        held: Option<HeldId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.updated.push(task.clone());
        if let Some(held) = held {
            self.held.retain(|item| item.id != held);
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_project(&mut self, project: &Project, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        self.projects.push(project.clone());
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_section(&mut self, section: &Section, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        self.sections.push(section.clone());
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_folders(&mut self, folders: &[Folder], event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        for folder in folders {
            if let Some(existing) = self.folders.iter_mut().find(|f| f.id == folder.id) {
                *existing = folder.clone();
            } else {
                self.folders.push(folder.clone());
            }
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn delete_folder(&mut self, id: FolderId, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        self.folders.retain(|folder| folder.id != id);
        for (_, folder) in &mut self.project_folders {
            if *folder == Some(id) {
                *folder = None;
            }
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn set_project_folder(
        &mut self,
        project: ProjectId,
        folder: Option<FolderId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        if let Some(existing) = self
            .project_folders
            .iter_mut()
            .find(|(id, _)| *id == project)
        {
            existing.1 = folder;
        } else {
            self.project_folders.push((project, folder));
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn set_icon(
        &mut self,
        target: IconTarget,
        icon: Option<&str>,
        event: &Event,
    ) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        let value = icon.map(str::to_owned);
        if let Some(existing) = self.icons.iter_mut().find(|(id, _)| *id == target) {
            existing.1 = value;
        } else {
            self.icons.push((target, value));
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_person(&mut self, person: &Person, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        self.persons.push(person.clone());
        self.events.push(event.clone());
        Ok(())
    }

    fn delete_person(&mut self, id: PersonId, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        self.persons.retain(|person| person.id != id);
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_sections(&mut self, sections: &[Section], event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        for section in sections {
            if let Some(existing) = self.sections.iter_mut().find(|s| s.id == section.id) {
                *existing = section.clone();
            } else {
                self.sections.push(section.clone());
            }
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn delete_section(&mut self, id: SectionId, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        self.sections.retain(|section| section.id != id);
        for task in self.inserted.iter_mut().chain(self.updated.iter_mut()) {
            if task.section_id == Some(id) {
                task.section_id = None;
            }
        }
        for block in &mut self.blocks {
            if block.section_id == Some(id) {
                block.section_id = None;
            }
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        self.settings.push((key.to_owned(), value.to_owned()));
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_plan(
        &mut self,
        assignments: &[(TaskId, BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        if self.fail_plan {
            self.fail_plan = false;
            return Err(SinkError::Backend("injected plan failure".into()));
        }
        let mut planned = Vec::with_capacity(assignments.len());
        for (task_id, block_id, order) in assignments {
            let Some(mut task) = self.stored(*task_id).cloned() else {
                return Err(SinkError::Backend(format!(
                    "no task with id {task_id} in the plan"
                )));
            };
            task.plan(Some(*block_id), Some(*order), event.at);
            planned.push(task);
        }
        self.updated.extend(planned);
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_block(&mut self, block: &Block, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        if let Some(remaining) = self.fail_block_after.as_mut() {
            if *remaining == 0 {
                self.fail_block_after = None;
                return Err(SinkError::Backend("injected block failure".into()));
            }
            *remaining -= 1;
        }
        if self
            .blocks
            .iter()
            .any(|other| other.id != block.id && blocks_overlap(other, block))
        {
            return Err(SinkError::BlockOverlap);
        }
        if let Some(slot) = self.blocks.iter_mut().find(|other| other.id == block.id) {
            *slot = block.clone();
        } else {
            self.blocks.push(block.clone());
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn delete_block(&mut self, id: BlockId, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.take_entity_failure() {
            return Err(error);
        }
        if self.block_has_tasks(id) {
            return Err(SinkError::BlockNotEmpty);
        }
        let before = self.blocks.len();
        self.blocks.retain(|block| block.id != id);
        if self.blocks.len() == before {
            return Err(SinkError::Backend(format!("no block with id {id}")));
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_hold(&mut self, item: &HeldItem, event: &Event) -> Result<(), SinkError> {
        if let Some(error) = self.fail_held.take() {
            return Err(error);
        }
        self.held.push(item.clone());
        self.events.push(event.clone());
        Ok(())
    }

    fn commit_held_resolution(
        &mut self,
        id: HeldId,
        unplan: &[TaskId],
        assignments: &[(TaskId, BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        if let Some(error) = self.fail_held.take() {
            return Err(error);
        }
        if !self.held.iter().any(|item| item.id == id) {
            return Err(SinkError::Backend(format!("no held item with id {id}")));
        }
        for task_id in unplan
            .iter()
            .chain(assignments.iter().map(|(task_id, _, _)| task_id))
        {
            if self.stored(*task_id).is_none() {
                return Err(SinkError::Backend(format!("no task with id {task_id}")));
            }
        }
        self.held.retain(|item| item.id != id);
        for task_id in unplan {
            if let Some(mut task) = self.stored(*task_id).cloned() {
                task.plan(None, None, event.at);
                self.updated.push(task);
            }
        }
        for (task_id, block_id, order) in assignments {
            if let Some(mut task) = self.stored(*task_id).cloned() {
                task.plan(Some(*block_id), Some(*order), event.at);
                self.updated.push(task);
            }
        }
        self.events.push(event.clone());
        Ok(())
    }

    fn push_undo(&mut self, entry: &UndoEntry) -> Result<UndoEntry, SinkError> {
        if let Some(error) = self.fail_push_undo.take() {
            return Err(error);
        }
        self.undo_log.retain(|stored| !stored.undone);
        let seq = self
            .undo_log
            .iter()
            .map(|stored| stored.seq)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let stored = UndoEntry {
            seq,
            ..entry.clone()
        };
        self.undo_log.push(stored.clone());
        self.undo_log
            .sort_by_key(|candidate| std::cmp::Reverse(candidate.seq));
        self.undo_log.truncate(UNDO_LIMIT);
        Ok(stored)
    }

    fn clear_redo(&mut self) -> Result<(), SinkError> {
        self.undo_log.retain(|stored| !stored.undone);
        Ok(())
    }

    fn commit_undo(&mut self, entry: &UndoEntry, event: &Event) -> Result<UndoEntry, SinkError> {
        let stored = self.push_undo(entry)?;
        self.events.push(event.clone());
        Ok(stored)
    }

    fn apply_undo(
        &mut self,
        id: UndoId,
        undone: bool,
        ops: &[UndoOp],
        event: &Event,
    ) -> Result<(), SinkError> {
        if let Some(error) = self.fail_undo.take() {
            return Err(error);
        }
        if !self.undo_log.iter().any(|entry| entry.id == id) {
            return Err(SinkError::Backend(format!("no undo entry with id {id}")));
        }
        // The store applies the batch in a transaction. Work on a copy so a
        // refused layout leaves every row, not only the journal flag, as it
        // was.
        let mut next = self.clone();
        apply_mem_ops(&mut next, ops)?;
        next.events.push(event.clone());
        *self = next;
        if let Some(entry) = self.undo_log.iter_mut().find(|entry| entry.id == id) {
            entry.undone = undone;
        }
        Ok(())
    }
}

/// Applies `ops` to a [`MemSink`] in the store's phase order.
///
/// Restores run before the matching deletes: a restored block must exist before
/// its task, and a task must be unplanned before its block can be deleted.
/// Block restores skip the per-row overlap check, like the store, but the final
/// layout must not overlap; `DeleteBlock` refuses a populated block exactly as
/// the store does.
#[allow(
    clippy::too_many_lines,
    reason = "the store applies phases in one place; the memory double mirrors that shape"
)]
fn apply_mem_ops(sink: &mut MemSink, ops: &[UndoOp]) -> Result<(), SinkError> {
    for op in ops {
        if let UndoOp::RestorePerson(person) = op {
            if let Some(slot) = sink.persons.iter_mut().find(|other| other.id == person.id) {
                *slot = person.as_ref().clone();
            } else {
                sink.persons.push(person.as_ref().clone());
            }
        }
        if let UndoOp::RestoreSection { section, .. } = op {
            if let Some(slot) = sink
                .sections
                .iter_mut()
                .find(|other| other.id == section.id)
            {
                *slot = section.as_ref().clone();
            } else {
                sink.sections.push(section.as_ref().clone());
            }
        }
    }
    for op in ops {
        if let UndoOp::RestoreBlock(block) = op {
            if let Some(slot) = sink.blocks.iter_mut().find(|other| other.id == block.id) {
                *slot = block.clone();
            } else {
                sink.blocks.push(block.clone());
            }
        }
    }
    for op in ops {
        if let UndoOp::RestoreTask(task) = op {
            sink.updated.push(task.as_ref().clone());
        }
    }
    for op in ops {
        if let UndoOp::DeleteBlock(id) = op {
            if sink.block_has_tasks(*id) {
                return Err(SinkError::BlockNotEmpty);
            }
            sink.blocks.retain(|block| block.id != *id);
        }
    }
    for op in ops {
        if let UndoOp::DeleteTask(id) = op {
            sink.inserted.retain(|task| task.id != *id);
            sink.updated.retain(|task| task.id != *id);
            sink.held.retain(|item| item.task_id != *id);
        }
    }
    for op in ops {
        if let UndoOp::DeletePerson(id) = op {
            sink.persons.retain(|person| person.id != *id);
        }
        if let UndoOp::DeleteSection(id) = op {
            sink.sections.retain(|section| section.id != *id);
            for task in sink.inserted.iter_mut().chain(sink.updated.iter_mut()) {
                if task.section_id == Some(*id) {
                    task.section_id = None;
                }
            }
            for block in &mut sink.blocks {
                if block.section_id == Some(*id) {
                    block.section_id = None;
                }
            }
        }
    }
    for op in ops {
        if let UndoOp::RestoreHeld(item) = op {
            if let Some(slot) = sink.held.iter_mut().find(|other| other.id == item.id) {
                *slot = item.clone();
            } else {
                sink.held.push(item.clone());
            }
        }
    }
    for op in ops {
        if let UndoOp::RestoreProject(project) = op {
            // Project writes are a history, newest last, like `commit_project`.
            sink.projects.push(project.as_ref().clone());
        }
    }
    for op in ops {
        if let UndoOp::RestoreFolder(folder) = op {
            if let Some(slot) = sink.folders.iter_mut().find(|other| other.id == folder.id) {
                *slot = folder.as_ref().clone();
            } else {
                sink.folders.push(folder.as_ref().clone());
            }
        }
    }
    for op in ops {
        if let UndoOp::SetProjectFolder { project, folder } = op {
            if let Some(existing) = sink
                .project_folders
                .iter_mut()
                .find(|(id, _)| id == project)
            {
                existing.1 = *folder;
            } else {
                sink.project_folders.push((*project, *folder));
            }
        }
        if let UndoOp::SetIcon { target, icon } = op {
            if let Some(existing) = sink.icons.iter_mut().find(|(id, _)| id == target) {
                existing.1.clone_from(icon);
            } else {
                sink.icons.push((*target, icon.clone()));
            }
        }
    }
    for op in ops {
        if let UndoOp::DeleteFolder(id) = op {
            sink.folders.retain(|folder| folder.id != *id);
            for (_, folder) in &mut sink.project_folders {
                if *folder == Some(*id) {
                    *folder = None;
                }
            }
        }
    }
    for op in ops {
        if let UndoOp::DeleteHeld(id) = op {
            sink.held.retain(|item| item.id != *id);
        }
    }
    for op in ops {
        if let UndoOp::RestoreSetting { key, value } = op {
            match value {
                Some(value) => sink.settings.push((key.clone(), value.clone())),
                None => sink.settings.retain(|(stored, _)| stored != key),
            }
        }
    }
    // The store validates each touched date after every phase. The in-memory
    // sink has no transaction to roll back, so it refuses before returning and
    // the caller's `apply_undo` arm leaves the journal untouched.
    for (index, block) in sink.blocks.iter().enumerate() {
        if sink
            .blocks
            .iter()
            .skip(index.saturating_add(1))
            .any(|other| blocks_overlap(block, other))
        {
            return Err(SinkError::BlockOverlap);
        }
    }
    Ok(())
}

/// Builds an active task that has already been started.
///
/// # Panics
///
/// Panics only if the fixed test title is rejected, which cannot happen.
#[must_use]
#[allow(clippy::expect_used)]
pub fn started_task() -> Task {
    let mut task = Task::new("started task", ts(10)).expect("the fixed test title is valid");
    task.state = State::Active;
    task.started_at = Some(ts(20));
    task
}

/// Builds a controller over `tasks` with an in-memory sink and `clock`.
///
/// The entity lists start empty and the WIP cap is the default.
#[must_use]
pub fn controller_with(tasks: Vec<Task>, clock: FixedClock) -> Controller<MemSink> {
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: crate::calendar_events::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(clock),
    )
}

/// Builds an inbox task whose priority is `p` counted from zero: 0 is
/// [`Priority::P1`], 1 is P2, 2 is P3, and anything else is P4.
///
/// # Panics
///
/// Panics only if the fixed test title is rejected, which cannot happen.
#[must_use]
#[allow(clippy::expect_used)]
pub fn task_with_priority(p: u8) -> Task {
    let priority = match p {
        0 => Priority::P1,
        1 => Priority::P2,
        2 => Priority::P3,
        _ => Priority::P4,
    };
    let mut task = Task::new("task", ts(10)).expect("the fixed test title is valid");
    task.priority = priority;
    task
}

/// An in-memory [`NameResolver`] for capture tests.
///
/// Names are folded with [`str::to_lowercase`], matching the store's
/// `name_folded` columns. [`FakeResolver::with`] registers one project and one
/// section; [`FakeResolver::ambiguous_section`] registers two projects that
/// share a section name.
#[derive(Debug, Clone)]
pub struct FakeResolver {
    /// Identifier of the project registered by [`FakeResolver::with`].
    pub project_id: ProjectId,
    /// Identifier of the section registered by [`FakeResolver::with`].
    pub section_id: SectionId,
    projects: Vec<(String, ProjectId)>,
    archived_projects: Vec<ProjectId>,
    sections: Vec<(String, SectionId, ProjectId)>,
    persons: Vec<(String, PersonId)>,
}

impl Default for FakeResolver {
    fn default() -> Self {
        Self::empty()
    }
}

impl FakeResolver {
    /// Builds a resolver that knows no names.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            project_id: ProjectId::new(),
            section_id: SectionId::new(),
            projects: Vec::new(),
            archived_projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
        }
    }

    /// Builds a resolver with one project named `project` containing one
    /// section named `section`.
    #[must_use]
    pub fn with(project: &str, section: &str) -> Self {
        let mut resolver = Self::empty();
        let project_id = resolver.add_project(project);
        let section_id = resolver.add_section(section, project_id);
        resolver.project_id = project_id;
        resolver.section_id = section_id;
        resolver
    }

    /// Builds a resolver where `section` belongs to two projects, named
    /// `Alpha` and `Beta`, so an unscoped lookup is ambiguous.
    #[must_use]
    pub fn ambiguous_section(section: &str) -> Self {
        let mut resolver = Self::empty();
        let alpha = resolver.add_project("Alpha");
        let beta = resolver.add_project("Beta");
        resolver.add_section(section, alpha);
        resolver.add_section(section, beta);
        resolver
    }

    /// Builds a resolver whose only project is archived.
    ///
    /// The project and its section are registered but hidden, so both resolve
    /// as absent and the section reports no owner.
    #[must_use]
    pub fn with_archived_project(project: &str, section: &str) -> Self {
        let mut resolver = Self::empty();
        let project_id = resolver.add_archived_project(project);
        let section_id = resolver.add_section(section, project_id);
        resolver.project_id = project_id;
        resolver.section_id = section_id;
        resolver
    }

    /// Registers a project and returns its identifier.
    pub fn add_project(&mut self, name: &str) -> ProjectId {
        let id = ProjectId::new();
        self.projects.push((name.to_lowercase(), id));
        id
    }

    /// Registers an archived project and returns its identifier.
    ///
    /// Its sections remain registered but resolve as absent, matching R7.
    pub fn add_archived_project(&mut self, name: &str) -> ProjectId {
        let id = self.add_project(name);
        self.archived_projects.push(id);
        id
    }

    /// Registers a section under `project` and returns its identifier.
    pub fn add_section(&mut self, name: &str, project: ProjectId) -> SectionId {
        let id = SectionId::new();
        self.sections.push((name.to_lowercase(), id, project));
        id
    }

    /// Registers a person and returns its identifier.
    pub fn add_person(&mut self, name: &str) -> PersonId {
        let id = PersonId::new();
        self.persons.push((name.to_lowercase(), id));
        id
    }
}

impl NameResolver for FakeResolver {
    fn project(&self, name: &str) -> Resolved<ProjectId> {
        let folded = name.to_lowercase();
        let mut matches = self
            .projects
            .iter()
            .filter(|(candidate, id)| candidate == &folded && !self.archived_projects.contains(id))
            .map(|(_, id)| *id);
        unique(&mut matches)
    }

    fn section(&self, name: &str, project: Option<ProjectId>) -> Resolved<SectionId> {
        let folded = name.to_lowercase();
        let mut matches = self
            .sections
            .iter()
            .filter(|(candidate, _, owner)| {
                candidate == &folded
                    && project.is_none_or(|wanted| *owner == wanted)
                    && !self.archived_projects.contains(owner)
            })
            .map(|(_, id, _)| *id);
        unique(&mut matches)
    }

    fn section_project(&self, id: SectionId) -> Option<ProjectId> {
        self.sections
            .iter()
            .find(|(_, candidate, _)| *candidate == id)
            .map(|(_, _, project)| *project)
            .filter(|project| !self.archived_projects.contains(project))
    }

    fn person(&self, name: &str) -> Resolved<PersonId> {
        let folded = name.to_lowercase();
        let mut matches = self
            .persons
            .iter()
            .filter(|(candidate, _)| candidate == &folded)
            .map(|(_, id)| *id);
        unique(&mut matches)
    }
}

/// Turns an iterator of matches into a [`Resolved`], flagging duplicates.
fn unique<T: Copy>(matches: &mut impl Iterator<Item = T>) -> Resolved<T> {
    let Some(first) = matches.next() else {
        return Resolved::NotFound;
    };
    if matches.next().is_some() {
        Resolved::Ambiguous
    } else {
        Resolved::Unique(first)
    }
}
