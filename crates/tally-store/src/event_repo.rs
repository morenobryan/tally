//! The append-only event log.
//!
//! Rows are read back in insertion order (`rowid`), not by their `at`
//! timestamp, because callers may record an event slightly after the change
//! happened. Nothing in this module updates or deletes an event.

use rusqlite::{Connection, Row, params};

use tally_core::{Event, EventKind, TaskId};

use crate::error::StoreError;

/// Appends `event` to the log.
///
/// The insert is a single statement, so it either lands whole or not at all.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the write fails, including a duplicate
/// event id.
pub fn append(conn: &Connection, event: &Event) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO events (id, task_id, kind, at, reason, before_json, after_json) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            event.id.to_string(),
            event.task_id.map(|id| id.to_string()),
            kind_str(event.kind),
            event.at.to_string(),
            event.reason,
            event.before.as_ref().map(ToString::to_string),
            event.after.as_ref().map(ToString::to_string),
        ],
    )?;
    Ok(())
}

/// Returns every event, newest last, in insertion order.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
pub fn read_all(conn: &Connection) -> Result<Vec<Event>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, task_id, kind, at, reason, before_json, after_json \
         FROM events ORDER BY rowid",
    )?;
    let rows = stmt.query_map([], RawEvent::from_row)?;
    let mut events = Vec::new();
    for row in rows {
        events.push(decode_event(row?)?);
    }
    Ok(events)
}

/// An event row before decoding, so type conversion happens outside rusqlite.
struct RawEvent {
    id: String,
    task_id: Option<String>,
    kind: String,
    at: String,
    reason: Option<String>,
    before_json: Option<String>,
    after_json: Option<String>,
}

impl RawEvent {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            task_id: row.get(1)?,
            kind: row.get(2)?,
            at: row.get(3)?,
            reason: row.get(4)?,
            before_json: row.get(5)?,
            after_json: row.get(6)?,
        })
    }
}

fn decode_event(raw: RawEvent) -> Result<Event, StoreError> {
    Ok(Event {
        id: raw.id.parse().map_err(|_| corrupt("id"))?,
        task_id: raw
            .task_id
            .map(|text| text.parse::<TaskId>().map_err(|_| corrupt("task_id")))
            .transpose()?,
        kind: decode_kind(&raw.kind)?,
        at: raw.at.parse().map_err(|_| corrupt("at"))?,
        reason: raw.reason,
        before: decode_json(raw.before_json, "before_json")?,
        after: decode_json(raw.after_json, "after_json")?,
    })
}

fn decode_kind(value: &str) -> Result<EventKind, StoreError> {
    match value {
        "captured" => Ok(EventKind::Captured),
        "completed" => Ok(EventKind::Completed),
        "dropped" => Ok(EventKind::Dropped),
        "snoozed" => Ok(EventKind::Snoozed),
        "woken" => Ok(EventKind::Woken),
        "triaged" => Ok(EventKind::Triaged),
        "started" => Ok(EventKind::Started),
        "assigned" => Ok(EventKind::Assigned),
        "delegated" => Ok(EventKind::Delegated),
        "resumed" => Ok(EventKind::Resumed),
        "chasepushed" => Ok(EventKind::ChasePushed),
        "prioritychanged" => Ok(EventKind::PriorityChanged),
        "duechanged" => Ok(EventKind::DueChanged),
        "task_edited" => Ok(EventKind::TaskEdited),
        "projectcreated" => Ok(EventKind::ProjectCreated),
        "projectarchived" => Ok(EventKind::ProjectArchived),
        "project_renamed" => Ok(EventKind::ProjectRenamed),
        "project_color_changed" => Ok(EventKind::ProjectColorChanged),
        "sectioncreated" => Ok(EventKind::SectionCreated),
        "personcreated" => Ok(EventKind::PersonCreated),
        "settingchanged" => Ok(EventKind::SettingChanged),
        "plan_accepted" => Ok(EventKind::PlanAccepted),
        "task_planned" => Ok(EventKind::TaskPlanned),
        "block_created" => Ok(EventKind::BlockCreated),
        "block_moved" => Ok(EventKind::BlockMoved),
        "block_changed" => Ok(EventKind::BlockChanged),
        "block_deleted" => Ok(EventKind::BlockDeleted),
        "held_arrived" => Ok(EventKind::HeldArrived),
        "held_resolved" => Ok(EventKind::HeldResolved),
        "undone" => Ok(EventKind::Undone),
        "redone" => Ok(EventKind::Redone),
        "folder_created" => Ok(EventKind::FolderCreated),
        "folder_renamed" => Ok(EventKind::FolderRenamed),
        "folder_deleted" => Ok(EventKind::FolderDeleted),
        "folder_moved" => Ok(EventKind::FolderMoved),
        "project_filed" => Ok(EventKind::ProjectFiled),
        "project_moved" => Ok(EventKind::ProjectMoved),
        "template_changed" => Ok(EventKind::TemplateChanged),
        "icon_changed" => Ok(EventKind::IconChanged),
        "person_renamed" => Ok(EventKind::PersonRenamed),
        "person_deleted" => Ok(EventKind::PersonDeleted),
        "section_renamed" => Ok(EventKind::SectionRenamed),
        "section_moved" => Ok(EventKind::SectionMoved),
        "section_deleted" => Ok(EventKind::SectionDeleted),
        _ => Err(corrupt("kind")),
    }
}

fn decode_json(
    value: Option<String>,
    column: &'static str,
) -> Result<Option<serde_json::Value>, StoreError> {
    value
        .map(|text| serde_json::from_str(&text).map_err(|_| corrupt(column)))
        .transpose()
}

const fn kind_str(kind: EventKind) -> &'static str {
    match kind {
        EventKind::Captured => "captured",
        EventKind::Completed => "completed",
        EventKind::Dropped => "dropped",
        EventKind::Snoozed => "snoozed",
        EventKind::Woken => "woken",
        EventKind::Triaged => "triaged",
        EventKind::Started => "started",
        EventKind::Assigned => "assigned",
        EventKind::Delegated => "delegated",
        EventKind::Resumed => "resumed",
        EventKind::ChasePushed => "chasepushed",
        EventKind::PriorityChanged => "prioritychanged",
        EventKind::DueChanged => "duechanged",
        EventKind::TaskEdited => "task_edited",
        EventKind::ProjectCreated => "projectcreated",
        EventKind::ProjectArchived => "projectarchived",
        EventKind::ProjectRenamed => "project_renamed",
        EventKind::ProjectColorChanged => "project_color_changed",
        EventKind::SectionCreated => "sectioncreated",
        EventKind::PersonCreated => "personcreated",
        EventKind::SettingChanged => "settingchanged",
        EventKind::PlanAccepted => "plan_accepted",
        EventKind::TaskPlanned => "task_planned",
        EventKind::BlockCreated => "block_created",
        EventKind::BlockMoved => "block_moved",
        EventKind::BlockChanged => "block_changed",
        EventKind::BlockDeleted => "block_deleted",
        EventKind::HeldArrived => "held_arrived",
        EventKind::HeldResolved => "held_resolved",
        EventKind::Undone => "undone",
        EventKind::Redone => "redone",
        EventKind::FolderCreated => "folder_created",
        EventKind::FolderRenamed => "folder_renamed",
        EventKind::FolderDeleted => "folder_deleted",
        EventKind::FolderMoved => "folder_moved",
        EventKind::ProjectFiled => "project_filed",
        EventKind::ProjectMoved => "project_moved",
        EventKind::TemplateChanged => "template_changed",
        EventKind::IconChanged => "icon_changed",
        EventKind::PersonRenamed => "person_renamed",
        EventKind::PersonDeleted => "person_deleted",
        EventKind::SectionRenamed => "section_renamed",
        EventKind::SectionMoved => "section_moved",
        EventKind::SectionDeleted => "section_deleted",
    }
}

const fn corrupt(column: &'static str) -> StoreError {
    StoreError::Corrupt { column }
}

#[cfg(test)]
mod tests {
    use super::*;

    use rusqlite::Connection;

    use tally_core::{Event, EventKind, TaskId, Timestamp};

    use crate::error::StoreError;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    fn open() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        (dir, conn)
    }

    fn event(kind: EventKind, at: i64) -> Event {
        Event {
            id: TaskId::new().into(),
            task_id: None,
            kind,
            at: ts(at),
            reason: None,
            before: None,
            after: None,
        }
    }

    #[test]
    fn appends_events_newest_last_by_insertion_not_time() {
        let (_dir, conn) = open();
        let first = event(EventKind::Captured, 30);
        let second = event(EventKind::Completed, 20);
        let third = event(EventKind::Snoozed, 10);
        append(&conn, &first).unwrap();
        append(&conn, &second).unwrap();
        append(&conn, &third).unwrap();
        assert_eq!(read_all(&conn).unwrap(), vec![first, second, third]);
    }

    #[test]
    fn round_trips_every_event_field() {
        let (_dir, conn) = open();
        let event = Event {
            id: TaskId::new().into(),
            task_id: Some(TaskId::new()),
            kind: EventKind::Dropped,
            at: ts(1_700_000_000_123),
            reason: Some("changed my mind".into()),
            before: Some(serde_json::json!({"state": "active", "n": [1, 2, 3]})),
            after: Some(serde_json::json!({"state": "dropped"})),
        };
        append(&conn, &event).unwrap();
        assert_eq!(read_all(&conn).unwrap(), vec![event]);
    }

    #[test]
    fn stores_event_kind_in_lowercase() {
        let (_dir, conn) = open();
        let event = event(EventKind::Captured, 1);
        append(&conn, &event).unwrap();
        let kind: String = conn
            .query_row(
                "SELECT kind FROM events WHERE id = ?1",
                [event.id.to_string()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(kind, "captured");
    }

    #[test]
    fn every_event_kind_round_trips_through_storage() {
        let (_dir, conn) = open();
        let kinds = [
            EventKind::Captured,
            EventKind::Completed,
            EventKind::Dropped,
            EventKind::Snoozed,
            EventKind::Woken,
            EventKind::Triaged,
            EventKind::Started,
            EventKind::Assigned,
            EventKind::PriorityChanged,
            EventKind::DueChanged,
            EventKind::ProjectCreated,
            EventKind::ProjectArchived,
            EventKind::SectionCreated,
            EventKind::PersonCreated,
            EventKind::SettingChanged,
            EventKind::PlanAccepted,
            EventKind::TaskPlanned,
            EventKind::BlockCreated,
            EventKind::BlockMoved,
            EventKind::BlockChanged,
            EventKind::BlockDeleted,
            EventKind::HeldArrived,
            EventKind::HeldResolved,
            EventKind::Delegated,
            EventKind::Resumed,
            EventKind::ChasePushed,
            EventKind::Undone,
            EventKind::Redone,
        ];
        for (index, kind) in kinds.into_iter().enumerate() {
            append(&conn, &event(kind, i64::try_from(index).unwrap())).unwrap();
        }
        let stored: Vec<EventKind> = read_all(&conn)
            .unwrap()
            .iter()
            .map(|event| event.kind)
            .collect();
        assert_eq!(stored, kinds);
    }

    #[test]
    fn a_malformed_kind_is_a_corrupt_column_error() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO events (id,task_id,kind,at,reason,before_json,after_json) \
             VALUES (?1,NULL,'bogus','1970-01-01T00:00:00Z',NULL,NULL,NULL)",
            [TaskId::new().to_string()],
        )
        .unwrap();
        assert!(matches!(
            read_all(&conn),
            Err(StoreError::Corrupt { column: "kind" })
        ));
    }

    #[test]
    fn a_malformed_json_column_is_a_corrupt_column_error() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO events (id,task_id,kind,at,reason,before_json,after_json) \
             VALUES (?1,NULL,'captured','1970-01-01T00:00:00Z',NULL,'{not json',NULL)",
            [TaskId::new().to_string()],
        )
        .unwrap();
        assert!(matches!(
            read_all(&conn),
            Err(StoreError::Corrupt {
                column: "before_json"
            })
        ));
    }
}
