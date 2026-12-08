//! Undo journal: typed inverse operations and the entry that groups them.
//!
//! The journal stores operations, not commands. A command that changed one or
//! more rows records the exact inverse rows, so undoing restores the previous
//! values rather than replaying a command against a world that may have moved
//! on. Redo stores the forward side of the same change.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use ulid::{DecodeError, Ulid};

use crate::day::{Block, BlockId, HeldId, HeldItem};
use crate::entities::{
    Folder, FolderId, IconTarget, Person, PersonId, Project, ProjectId, Section, SectionId,
};
use crate::ids::{TaskId, next_ulid};
use crate::task::Task;
use crate::time::Timestamp;

/// Number of journal entries kept in memory and in the store.
///
/// The controller keeps the same newest window the store prunes to, so a
/// restart cannot show a different undo depth than the running app.
pub const UNDO_LIMIT: usize = 50;

/// A stable, sortable identifier for one undo journal entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UndoId(pub Ulid);

impl UndoId {
    /// Generates a new identifier, monotonic within this process session.
    #[must_use]
    pub fn new() -> Self {
        Self(next_ulid())
    }
}

impl Default for UndoId {
    fn default() -> Self {
        Self::new()
    }
}

impl From<Ulid> for UndoId {
    fn from(ulid: Ulid) -> Self {
        Self(ulid)
    }
}

impl From<UndoId> for Ulid {
    fn from(id: UndoId) -> Self {
        id.0
    }
}

impl fmt::Display for UndoId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for UndoId {
    type Err = DecodeError;

    fn from_str(encoded: &str) -> Result<Self, Self::Err> {
        Ulid::from_string(encoded).map(Self)
    }
}

/// One journal entry: the inverse of a command and the command's forward side.
///
/// Entries are strictly ordered by [`UndoEntry::seq`], which the store assigns.
/// The entry itself is immutable after it is pushed; only [`UndoEntry::undone`]
/// changes when the manager moves between the undo and redo sides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoEntry {
    /// Stable identifier of this journal entry.
    pub id: UndoId,
    /// Journal order, assigned by the store; larger is newer.
    pub seq: i64,
    /// Audit instant for the command this entry reverses.
    pub at: Timestamp,
    /// Human-readable description shown when the command is undone.
    pub label: String,
    /// Operations that undo the command, applied in phase order.
    pub undo_ops: Vec<UndoOp>,
    /// Operations that redo the command, applied in phase order.
    pub redo_ops: Vec<UndoOp>,
    /// Whether this entry currently sits on the redo side.
    pub undone: bool,
}

/// One typed row change that restores or re-applies part of a command.
///
/// Every variant carries the exact row values to write, including timestamps,
/// so a restore is byte-identical rather than recomputed from the current
/// clock.
///
/// A batch is not applied in vector order. Operations run in phase order —
/// block restores → task restores → block deletes → task deletes → held
/// restores/deletes → settings — so a restored block exists before a task that
/// names it is written, and an unplanned task is written before its block is
/// deleted. Callers may list operations in any order within a phase.
///
/// Person and section restores run before everything else, so a block or task
/// that names them finds the row; person and section deletes run after the
/// task and block restores, so nothing still names a row when it goes.
///
/// Block restores skip the per-row overlap check while the batch runs; the
/// store validates the final layout of every touched date before committing.
///
/// # Compatibility
///
/// Variant names are part of the persisted journal format and are never
/// renamed. New fields on a variant must carry `#[serde(default)]` so entries
/// written by an older build still decode; removing a variant or adding a
/// required field makes older entries undecodable. The store skips those rows
/// and reports them on stderr rather than failing the whole journal read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UndoOp {
    /// Writes `task`, creating the row when it does not exist.
    ///
    /// Boxed so a journal entry does not carry the whole task inline.
    RestoreTask(Box<Task>),
    /// Hard-deletes the task row, leaving its audit events in place.
    ///
    /// Any held-lane row for the task is deleted in the same operation, so a
    /// capture undo cannot strand an orphan. A redo side that brings back a
    /// captured task which was held must carry both `RestoreHeld` and
    /// `RestoreTask`.
    DeleteTask(TaskId),
    /// Writes the block, creating it when it does not exist.
    RestoreBlock(Block),
    /// Deletes the block row.
    DeleteBlock(BlockId),
    /// Writes the held item, creating it when it does not exist.
    RestoreHeld(HeldItem),
    /// Deletes the held item row.
    DeleteHeld(HeldId),
    /// Sets `key` to `value`, or clears it when `value` is [`None`].
    RestoreSetting {
        /// Settings key to write.
        key: String,
        /// Prior value, or [`None`] to forget the key.
        value: Option<String>,
    },
    /// Writes the folder, creating it when it does not exist.
    RestoreFolder(Box<Folder>),
    /// Deletes the folder row; its projects are unfiled by the same write.
    DeleteFolder(FolderId),
    /// Writes the project, creating it when it does not exist. Archive and
    /// unarchive both record this with the full before and after rows.
    RestoreProject(Box<Project>),
    /// Writes the person, creating it when it does not exist. Rename and
    /// delete-person undo both record this with the full row.
    RestorePerson(Box<Person>),
    /// Deletes the person row. The controller only records it for a person no
    /// task names, so nothing references the row.
    DeletePerson(PersonId),
    /// Writes the section and its icon, creating the row when it does not
    /// exist. Rename, move and delete-section undo all record this.
    RestoreSection {
        /// The section row to write.
        section: Box<Section>,
        /// The section's icon, written with the row so a restore after a
        /// delete brings the icon back too.
        #[serde(default)]
        icon: Option<String>,
    },
    /// Deletes the section row; every task and block that named it is moved to
    /// no section by the same write.
    DeleteSection(SectionId),
    /// Files `project` into `folder`, or unfiles it when `folder` is [`None`].
    SetProjectFolder {
        /// Project being filed.
        project: ProjectId,
        /// Destination folder, or [`None`] to unfile.
        folder: Option<FolderId>,
    },
    /// Writes `blocks` as the day template of `weekday` (Monday = 1), replacing
    /// whatever it held ([`crate::Command::SetTemplate`]).
    RestoreTemplate {
        /// Weekday number, Monday = 1 through Sunday = 7.
        weekday: u8,
        /// The template's blocks, in position order.
        blocks: Vec<crate::day::TemplateBlock>,
    },
    /// Writes sidebar positions for projects ([`crate::Command::MoveProject`]).
    SetProjectPositions(Vec<(ProjectId, u32)>),
    /// Sets or clears the icon on one entity.
    SetIcon {
        /// Entity whose icon changes.
        target: IconTarget,
        /// Icon value, or [`None`] to clear it.
        icon: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::day::{BlockKind, Flexibility, ProposedAction};
    use crate::entities::ProjectId;
    use crate::task::{Kind, Priority, State};
    use crate::test_support::{date, ts};

    fn task() -> Task {
        Task {
            id: TaskId::new(),
            title: "undo me 日本語".into(),
            notes: Some("line one\nline two".into()),
            state: State::Active,
            priority: Priority::P2,
            kind: Kind::Deep,
            project_id: Some(ProjectId::new()),
            section_id: None,
            block_id: None,
            planned_order: None,
            due_on: Some(date(2026, 12, 2)),
            deadline_on: Some(date(2026, 12, 3)),
            estimate_min: Some(45),
            snooze_until: Some(ts(40)),
            started_at: Some(ts(10)),
            activated_at: Some(ts(10)),
            completed_at: None,
            dropped_at: None,
            assignee_id: None,
            delegated_at: None,
            chase_on: None,
            recurrence: None,
            recur_anchor: None,
            series_id: None,
            pref_block: None,
            pref_block_offered_on: None,
            due_hold_checked_on: None,
            created_at: ts(1),
            updated_at: ts(20),
        }
    }

    fn block() -> Block {
        let mut block = Block::new(
            date(2026, 12, 2),
            540,
            660,
            BlockKind::Deep,
            Flexibility::Flexible,
            ts(1),
        )
        .unwrap();
        block.note = Some("focus".into());
        block
    }

    fn held() -> HeldItem {
        HeldItem {
            id: HeldId::new(),
            task_id: TaskId::new(),
            arrived_at: ts(1),
            expires_at: ts(2),
            proposed_action: ProposedAction::Defer,
            created_at: ts(1),
        }
    }

    #[test]
    fn every_op_variant_round_trips_through_json() {
        let ops = vec![
            UndoOp::RestoreTask(Box::new(task())),
            UndoOp::DeleteTask(TaskId::new()),
            UndoOp::RestoreBlock(block()),
            UndoOp::DeleteBlock(BlockId::new()),
            UndoOp::RestoreHeld(held()),
            UndoOp::DeleteHeld(HeldId::new()),
            UndoOp::RestoreSetting {
                key: "wip_cap".into(),
                value: Some("5".into()),
            },
            UndoOp::RestoreSetting {
                key: "wip_cap".into(),
                value: None,
            },
        ];

        for op in ops {
            let json = serde_json::to_string(&op).unwrap();
            assert_eq!(serde_json::from_str::<UndoOp>(&json).unwrap(), op);
        }
    }

    #[test]
    fn legacy_restore_task_json_defaults_delegation_fields() {
        let json = r#"{
            "RestoreTask": {
                "id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
                "title": "legacy restore",
                "notes": null,
                "state": "active",
                "priority": "P4",
                "kind": "admin",
                "due_on": null,
                "deadline_on": null,
                "estimate_min": null,
                "snooze_until": null,
                "started_at": null,
                "completed_at": null,
                "dropped_at": null,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:00:00Z"
            }
        }"#;
        let op: UndoOp = serde_json::from_str(json).unwrap();
        let UndoOp::RestoreTask(task) = op else {
            panic!("expected a RestoreTask operation");
        };
        assert_eq!(task.assignee_id, None);
        assert_eq!(task.delegated_at, None);
        assert_eq!(task.chase_on, None);
    }

    #[test]
    fn an_entry_round_trips_through_json_with_both_op_lists() {
        let entry = UndoEntry {
            id: UndoId::new(),
            seq: 7,
            at: ts(30),
            label: "complete task".into(),
            undo_ops: vec![UndoOp::RestoreTask(Box::new(task()))],
            redo_ops: vec![UndoOp::DeleteTask(TaskId::new())],
            undone: false,
        };

        let json = serde_json::to_string(&entry).unwrap();
        assert_eq!(serde_json::from_str::<UndoEntry>(&json).unwrap(), entry);
    }

    #[test]
    fn undo_ids_are_distinct_and_round_trip_through_text() {
        let a = UndoId::new();
        let b = UndoId::new();
        assert_ne!(a, b);
        assert_eq!(a.to_string().parse::<UndoId>().unwrap(), a);
    }
}
