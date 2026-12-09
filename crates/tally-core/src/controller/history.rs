//! Undo and redo: the touched-row journal, recording, and replay.

use jiff::civil::Weekday;

use crate::day::{Block, BlockId, HeldId, HeldItem};
use crate::entities::{IconTarget, SectionId};
use crate::error::DomainError;
use crate::ids::TaskId;
use crate::journal::RowChange;
use crate::ports::{EventKind, TaskSink};
use crate::task::Task;
use crate::time::Timestamp;
use crate::undo::{UNDO_LIMIT, UndoEntry, UndoId, UndoOp};
use crate::wip::{self, WipCap};

use super::{Controller, UndoOutcome, audit_event};

impl<S: TaskSink> Controller<S> {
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
    pub(super) fn forget_section(&mut self, id: SectionId) {
        self.sections.retain(|section| section.id != id);
        self.section_icons.remove(&id);
        self.blocks.update_where(
            |block| block.section_id == Some(id),
            |block| block.section_id = None,
        );
        let named: Vec<Task> = self
            .index
            .iter()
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
                self.blocks.upsert(block.clone());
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
                self.held.upsert(item.clone());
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

    /// Starts journalling the task, block, and held writes of a command and
    /// returns the WIP cap it starts from.
    ///
    /// Each journalled collection records a row's value the first time the
    /// command writes it, so [`Self::record_undo`] compares only those rows.
    pub(super) fn begin_journal(&mut self) -> CapMark {
        self.index.begin_journal();
        self.blocks.begin_journal();
        self.held.begin_journal();
        CapMark {
            cap: self.cap,
            cap_persisted: self.cap_persisted,
        }
    }

    /// Stops journalling and returns the command's inverse and forward
    /// operations, for every row it changed and the WIP cap.
    pub(super) fn finish_journal(&mut self, before: CapMark) -> (Vec<UndoOp>, Vec<UndoOp>) {
        let after = CapMark {
            cap: self.cap,
            cap_persisted: self.cap_persisted,
        };
        journal_ops(
            self.index.take_changes(),
            self.blocks.take_changes(),
            self.held.take_changes(),
            before,
            after,
        )
    }

    /// Records one journal entry when the command begun at `before` changed
    /// any journalled state.
    ///
    /// A successful command always invalidates redo, even when it changed no
    /// journalled row (creating or archiving an entity); the redo side is
    /// cleared without adding an entry. A failed command with no effect leaves
    /// redo alone.
    pub(super) fn record_undo(
        &mut self,
        label: &'static str,
        now: Timestamp,
        before: CapMark,
        succeeded: bool,
    ) {
        let (mut undo_ops, mut redo_ops) = self.finish_journal(before);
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
    /// Folder and icon commands are not journalled rows, so they
    /// build their inverse operations directly. Recording is best-effort in the
    /// same way as task entries: the command is already durable.
    pub(super) fn record_entity_undo(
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
}

/// The WIP cap at one end of a command, which the undo journal compares.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CapMark {
    cap: WipCap,
    cap_persisted: bool,
}

impl CapMark {
    /// Returns the stored setting value, or [`None`] when it had no row.
    fn persisted(self) -> Option<String> {
        self.cap_persisted.then(|| self.cap.get().to_string())
    }
}

/// Computes the inverse and forward operation lists for one command from the
/// rows it changed.
///
/// Every row was compared by full struct equality, so a restore carries the
/// exact timestamps and plan fields the command replaced. Rows that appeared
/// get a delete on the undo side and a restore on redo; rows that disappeared
/// get the reverse. Operations list tasks, then blocks, then held items, each
/// by id, then the cap. The store applies each list in phase order, so listing
/// a task before its block is harmless.
fn journal_ops(
    tasks: Vec<RowChange<TaskId, Task>>,
    blocks: Vec<RowChange<BlockId, Block>>,
    held: Vec<RowChange<HeldId, HeldItem>>,
    before: CapMark,
    after: CapMark,
) -> (Vec<UndoOp>, Vec<UndoOp>) {
    let mut undo_ops = Vec::new();
    let mut redo_ops = Vec::new();
    push_row_ops(
        &mut undo_ops,
        &mut redo_ops,
        tasks,
        |task| UndoOp::RestoreTask(Box::new(task)),
        UndoOp::DeleteTask,
    );
    push_row_ops(
        &mut undo_ops,
        &mut redo_ops,
        blocks,
        UndoOp::RestoreBlock,
        UndoOp::DeleteBlock,
    );
    push_row_ops(
        &mut undo_ops,
        &mut redo_ops,
        held,
        UndoOp::RestoreHeld,
        UndoOp::DeleteHeld,
    );
    if before != after {
        undo_ops.push(UndoOp::RestoreSetting {
            key: wip::settings_key().to_owned(),
            value: before.persisted(),
        });
        redo_ops.push(UndoOp::RestoreSetting {
            key: wip::settings_key().to_owned(),
            value: after.persisted(),
        });
    }
    (undo_ops, redo_ops)
}

/// Appends the undo and redo operation for each changed row, in order.
fn push_row_ops<Id, T>(
    undo_ops: &mut Vec<UndoOp>,
    redo_ops: &mut Vec<UndoOp>,
    changes: Vec<RowChange<Id, T>>,
    restore: impl Fn(T) -> UndoOp,
    delete: impl Fn(Id) -> UndoOp,
) {
    for RowChange { id, before, after } in changes {
        match (before, after) {
            (Some(old), Some(new)) => {
                undo_ops.push(restore(old));
                redo_ops.push(restore(new));
            }
            (Some(old), None) => {
                undo_ops.push(restore(old));
                redo_ops.push(delete(id));
            }
            (None, Some(new)) => {
                undo_ops.push(delete(id));
                redo_ops.push(restore(new));
            }
            (None, None) => {}
        }
    }
}
