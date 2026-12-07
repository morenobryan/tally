//! Ports the domain needs from the outside world.
//!
//! Persistence is injected through [`TaskSink`], so `tally-core` never depends
//! on a database driver. The store implements the port and reports its own
//! failures as [`SinkError::Backend`].
//!
//! A row write and its audit event are always one command: the sink must
//! commit both or neither, so the log can never disagree with the rows.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use ulid::Ulid;

use crate::day::{Block, BlockId, HeldId, HeldItem};
use crate::entities::{
    Folder, FolderId, IconTarget, Person, PersonId, Project, ProjectId, Section, SectionId,
};
use crate::ids::TaskId;
use crate::task::Task;
use crate::time::Timestamp;
use crate::undo::{UndoEntry, UndoId, UndoOp};

/// Something that went wrong while persisting a change.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SinkError {
    /// The backing store refused or failed the write.
    #[error("persistence backend error: {0}")]
    Backend(String),

    /// The block still holds planned tasks, so it was not deleted.
    #[error("This block has planned tasks. Unplan them, then delete the block.")]
    BlockNotEmpty,

    /// The block would share a minute with another block on its date.
    #[error("Blocks on the same day cannot overlap. Move or shorten one.")]
    BlockOverlap,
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
    /// A snoozed task was woken early.
    Woken,
    /// A task was accepted out of the inbox.
    Triaged,
    /// A task was explicitly started.
    Started,
    /// A task's project or section changed.
    Assigned,
    /// A task was delegated to a person and moved to waiting.
    Delegated,
    /// A waiting task was resumed by the manager.
    Resumed,
    /// A waiting task was moved to a new chase date.
    ChasePushed,
    /// A task's priority changed.
    PriorityChanged,
    /// A task's due date changed.
    DueChanged,
    /// A task's editable fields were rewritten.
    #[serde(rename = "task_edited")]
    TaskEdited,
    /// A project was created.
    ProjectCreated,
    /// A project was archived.
    ProjectArchived,
    /// A project was renamed.
    #[serde(rename = "project_renamed")]
    ProjectRenamed,
    /// A project's colour changed.
    #[serde(rename = "project_color_changed")]
    ProjectColorChanged,
    /// A section was created.
    SectionCreated,
    /// A person was created.
    PersonCreated,
    /// A persisted setting changed.
    SettingChanged,
    /// A day's proposal was accepted.
    #[serde(rename = "plan_accepted")]
    PlanAccepted,
    /// A task's block placement changed.
    #[serde(rename = "task_planned")]
    TaskPlanned,
    /// A block was created.
    #[serde(rename = "block_created")]
    BlockCreated,
    /// A block moved to a new interval.
    #[serde(rename = "block_moved")]
    BlockMoved,
    /// A block's kind or flexibility changed.
    #[serde(rename = "block_changed")]
    BlockChanged,
    /// A block was deleted.
    #[serde(rename = "block_deleted")]
    BlockDeleted,
    /// A task entered the held lane.
    #[serde(rename = "held_arrived")]
    HeldArrived,
    /// A held item was resolved.
    #[serde(rename = "held_resolved")]
    HeldResolved,
    /// An undo journal entry was undone.
    Undone,
    /// An undo journal entry was redone.
    Redone,
    /// A folder was created.
    #[serde(rename = "folder_created")]
    FolderCreated,
    /// A folder was renamed.
    #[serde(rename = "folder_renamed")]
    FolderRenamed,
    /// A folder was deleted.
    #[serde(rename = "folder_deleted")]
    FolderDeleted,
    /// A folder changed position.
    #[serde(rename = "folder_moved")]
    FolderMoved,
    /// A project was filed into a folder or unfiled.
    #[serde(rename = "project_filed")]
    ProjectFiled,
    /// A weekday's day template was replaced.
    #[serde(rename = "template_changed")]
    TemplateChanged,
    /// A project changed place in the sidebar order (and maybe folder).
    #[serde(rename = "project_moved")]
    ProjectMoved,
    /// An icon was set or cleared.
    #[serde(rename = "icon_changed")]
    IconChanged,
    /// A person was renamed.
    #[serde(rename = "person_renamed")]
    PersonRenamed,
    /// A person was deleted.
    #[serde(rename = "person_deleted")]
    PersonDeleted,
    /// A section was renamed.
    #[serde(rename = "section_renamed")]
    SectionRenamed,
    /// A section moved within its project.
    #[serde(rename = "section_moved")]
    SectionMoved,
    /// A section was deleted and its tasks left unsectioned.
    #[serde(rename = "section_deleted")]
    SectionDeleted,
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
/// Every method commits the row and its event together. A partial write is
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

    /// Rewrites `task`, deletes `held` when supplied, and appends `event`, all
    /// in one write.
    ///
    /// This is the terminal path: finishing or dropping a task removes any
    /// held-lane row for it in the same transaction as the task update.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the task row cannot be found or written, or
    /// the event cannot be appended; the held row is left intact on failure.
    fn commit_update_unhold(
        &mut self,
        task: &Task,
        held: Option<HeldId>,
        event: &Event,
    ) -> Result<(), SinkError>;

    /// Stores a new project together with its event.
    ///
    /// The same method records an archived project: the sink decides whether
    /// the row is new or already exists and writes it accordingly, all in one
    /// transaction with the event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write the row or the
    /// event; neither is kept in that case.
    fn commit_project(&mut self, project: &Project, event: &Event) -> Result<(), SinkError>;

    /// Stores a new section together with its event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write the row or the
    /// event; neither is kept in that case.
    fn commit_section(&mut self, section: &Section, event: &Event) -> Result<(), SinkError>;

    /// Stores a new section and the siblings it moved down, with its event
    /// ([`crate::Command::InsertSection`]).
    ///
    /// The default writes the siblings, then the section, as two commits;
    /// a durable store overrides it to write all of it in one transaction.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write a row or the
    /// event.
    fn insert_section(
        &mut self,
        section: &Section,
        shifted: &[Section],
        event: &Event,
    ) -> Result<(), SinkError> {
        if !shifted.is_empty() {
            self.commit_sections(shifted, event)?;
        }
        self.commit_section(section, event)
    }

    /// Stores a person together with its event.
    ///
    /// The same method records a rename: the sink decides whether the row is
    /// new or already exists and writes it accordingly, in one transaction
    /// with the event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write the row or the
    /// event; neither is kept in that case.
    fn commit_person(&mut self, person: &Person, event: &Event) -> Result<(), SinkError>;

    /// Deletes a person together with its event.
    ///
    /// The controller refuses the command while waiting tasks name the person,
    /// so no task row references them when this runs.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the person is missing or the write fails.
    fn delete_person(&mut self, id: PersonId, event: &Event) -> Result<(), SinkError>;

    /// Rewrites existing sections together with one event.
    ///
    /// Used by rename and reorder; a reorder writes every section whose
    /// position changed in the same transaction.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write a row or the
    /// event; neither is kept in that case.
    fn commit_sections(&mut self, sections: &[Section], event: &Event) -> Result<(), SinkError>;

    /// Deletes a section and moves every task and block that named it to no
    /// section, in one write.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the section is missing or the write fails.
    fn delete_section(&mut self, id: SectionId, event: &Event) -> Result<(), SinkError>;

    /// Stores one or more folders together with one event.
    ///
    /// Used by create, rename, and reorder; a reorder writes every folder whose
    /// position changed in the same transaction.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write a row or the
    /// event; neither is kept in that case.
    fn commit_folders(&mut self, folders: &[Folder], event: &Event) -> Result<(), SinkError>;

    /// Deletes a folder and unfiles its projects in one write.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the folder is missing or the write fails.
    fn delete_folder(&mut self, id: FolderId, event: &Event) -> Result<(), SinkError>;

    /// Files `project` into `folder`, or unfiles it when `folder` is [`None`].
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the project is missing or the write fails.
    fn set_project_folder(
        &mut self,
        project: ProjectId,
        folder: Option<FolderId>,
        event: &Event,
    ) -> Result<(), SinkError>;

    /// Replaces each listed weekday's day template ([`crate::Command::SetTemplate`]).
    ///
    /// The default keeps templates in memory only; a durable store overrides
    /// it to rewrite the rows and append the event in one transaction.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the write fails.
    fn replace_templates(
        &mut self,
        templates: &[(jiff::civil::Weekday, Vec<crate::day::TemplateBlock>)],
        event: &Event,
    ) -> Result<(), SinkError> {
        let _ = (templates, event);
        Ok(())
    }

    /// Moves a project in the sidebar order ([`crate::Command::MoveProject`]):
    /// files it when `refile` is set, and writes every changed position.
    ///
    /// The default files the project (writing the event) and keeps positions
    /// in memory only; a durable store overrides it to write all of it in one
    /// transaction.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when a project is missing or the write fails.
    fn place_project(
        &mut self,
        refile: Option<(ProjectId, Option<FolderId>)>,
        positions: &[(ProjectId, u32)],
        event: &Event,
    ) -> Result<(), SinkError> {
        let _ = positions;
        match refile {
            Some((project, folder)) => self.set_project_folder(project, folder, event),
            None => Ok(()),
        }
    }

    /// Sets or clears the icon on `target`.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the row is missing or the write fails.
    fn set_icon(
        &mut self,
        target: IconTarget,
        icon: Option<&str>,
        event: &Event,
    ) -> Result<(), SinkError>;

    /// Stores `value` under `key` together with its event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the backing store cannot write the setting or
    /// the event; neither is kept in that case.
    fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError>;

    /// Plans every task in `assignments` into its block at its order, together
    /// with one plan event.
    ///
    /// The whole plan is one atomic write: either every row and the event land
    /// or none do. Assignments must name unique tasks, and the orders within
    /// each block must be strictly increasing.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when a task or block is missing, an assignment
    /// conflicts, or the event cannot be appended; nothing is kept.
    fn commit_plan(
        &mut self,
        assignments: &[(TaskId, BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError>;

    /// Inserts or rewrites `block` together with its event.
    ///
    /// The sink decides whether the row is new or already exists and writes it
    /// accordingly, all in one transaction with the event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError::BlockOverlap`] when the block shares a minute with
    /// another block on its date, and [`SinkError`] when the row or event
    /// cannot be written; neither is kept.
    fn commit_block(&mut self, block: &Block, event: &Event) -> Result<(), SinkError>;

    /// Deletes `id` together with its event when no task is planned into it.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError::BlockNotEmpty`] when a task still references the
    /// block, and [`SinkError`] when the row or event cannot be written;
    /// nothing is kept.
    fn delete_block(&mut self, id: BlockId, event: &Event) -> Result<(), SinkError>;

    /// Stores a new held item together with its event.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the row or event cannot be written; neither
    /// is kept.
    fn commit_hold(&mut self, item: &HeldItem, event: &Event) -> Result<(), SinkError>;

    /// Resolves held item `id` in one atomic write.
    ///
    /// The tasks in `unplan` lose their block and order, the tasks in
    /// `assignments` are planned into their blocks at their orders, the held
    /// row is deleted, and `event` is appended. Every row and the event land
    /// together or not at all.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the held row is missing, a task is missing,
    /// an assignment conflicts, or the event cannot be appended; nothing is
    /// kept.
    fn commit_held_resolution(
        &mut self,
        id: HeldId,
        unplan: &[TaskId],
        assignments: &[(TaskId, BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError>;

    /// Appends `entry` to the undo journal as the newest entry.
    ///
    /// The store assigns the sequence, clears every entry on the redo side,
    /// and prunes the journal to its newest rows, all in one transaction. The
    /// returned entry carries the assigned sequence.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the journal cannot be written; no entry is
    /// kept in that case.
    fn push_undo(&mut self, entry: &UndoEntry) -> Result<UndoEntry, SinkError>;

    /// Deletes every entry on the redo side.
    ///
    /// The controller calls this best-effort when a new command's journal
    /// append fails. The command itself already committed, so it still
    /// invalidates redo even though its own entry could not be recorded.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the delete fails; the redo rows may remain.
    fn clear_redo(&mut self) -> Result<(), SinkError>;

    /// Appends `entry` and `event` as one transaction.
    ///
    /// This is the recording path for an undo or redo: the journal row and the
    /// `Undone`/`Redone` audit event land together or not at all.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the journal or event cannot be written;
    /// nothing is kept.
    fn commit_undo(&mut self, entry: &UndoEntry, event: &Event) -> Result<UndoEntry, SinkError>;

    /// Applies `ops`, flips `id` to `undone`, and appends `event` in one write.
    ///
    /// The batch runs in the store's documented phase order. A missing journal
    /// entry or any failing operation leaves the rows, the flag, and the event
    /// untouched.
    ///
    /// # Errors
    ///
    /// Returns [`SinkError`] when the entry is missing, an operation fails, or
    /// the event cannot be appended.
    fn apply_undo(
        &mut self,
        id: UndoId,
        undone: bool,
        ops: &[UndoOp],
        event: &Event,
    ) -> Result<(), SinkError>;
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

    #[test]
    fn v1_event_kinds_serialize_lowercase() {
        for (kind, stored) in [
            (EventKind::Triaged, "triaged"),
            (EventKind::Started, "started"),
            (EventKind::Assigned, "assigned"),
            (EventKind::PriorityChanged, "prioritychanged"),
            (EventKind::DueChanged, "duechanged"),
            (EventKind::ProjectCreated, "projectcreated"),
            (EventKind::ProjectArchived, "projectarchived"),
            (EventKind::SectionCreated, "sectioncreated"),
            (EventKind::PersonCreated, "personcreated"),
            (EventKind::SettingChanged, "settingchanged"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), json!(stored));
        }
    }

    #[test]
    fn undo_event_kinds_serialize_lowercase() {
        for (kind, stored) in [(EventKind::Undone, "undone"), (EventKind::Redone, "redone")] {
            assert_eq!(serde_json::to_value(kind).unwrap(), json!(stored));
            assert_eq!(
                serde_json::from_value::<EventKind>(json!(stored)).unwrap(),
                kind
            );
        }
    }

    #[test]
    fn delegation_event_kinds_serialize_lowercase() {
        for (kind, stored) in [
            (EventKind::Delegated, "delegated"),
            (EventKind::Resumed, "resumed"),
            (EventKind::ChasePushed, "chasepushed"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), json!(stored));
            assert_eq!(
                serde_json::from_value::<EventKind>(json!(stored)).unwrap(),
                kind
            );
        }
    }

    #[test]
    fn plan_event_kinds_serialize_with_underscores() {
        for (kind, stored) in [
            (EventKind::PlanAccepted, "plan_accepted"),
            (EventKind::TaskPlanned, "task_planned"),
            (EventKind::BlockCreated, "block_created"),
            (EventKind::BlockMoved, "block_moved"),
            (EventKind::BlockChanged, "block_changed"),
            (EventKind::BlockDeleted, "block_deleted"),
            (EventKind::HeldArrived, "held_arrived"),
            (EventKind::HeldResolved, "held_resolved"),
            (EventKind::TaskEdited, "task_edited"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), json!(stored));
            assert_eq!(
                serde_json::from_value::<EventKind>(json!(stored)).unwrap(),
                kind
            );
        }
    }
}
