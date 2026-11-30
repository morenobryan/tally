//! People a task can be delegated to or wait on.
//!
//! Names are unique case-insensitively through the `persons_name_unique`
//! expression index added by migration 2.

use rusqlite::{Connection, Row, params};

use tally_core::{Person, Timestamp};

use crate::error::StoreError;

/// All person columns, in the order [`RawPerson::from_row`] expects them.
const PERSON_COLUMNS: &str = "id, name, handle, notes, created_at, updated_at";

/// Inserts `person`.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] when a person name already exists
/// ignoring case, and [`StoreError::Sqlite`] for any other write failure.
pub fn insert_person(conn: &Connection, person: &Person) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO persons (id, name, handle, notes, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            person.id.to_string(),
            person.name,
            person.handle,
            person.notes,
            person.created_at.to_string(),
            person.updated_at.to_string(),
        ],
    )
    .map_err(|error| write_error(error, "person", "persons_name_unique"))?;
    Ok(())
}

/// Rewrites every non-key column of `person`, clearing absent options.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no row has the person's id,
/// [`StoreError::DuplicateName`] when another person already holds the name
/// ignoring case, and [`StoreError::Sqlite`] for any other write failure.
pub fn update_person(conn: &Connection, person: &Person) -> Result<(), StoreError> {
    let changed = conn
        .execute(
            "UPDATE persons SET name = ?1, handle = ?2, notes = ?3, created_at = ?4, \
             updated_at = ?5 WHERE id = ?6",
            params![
                person.name,
                person.handle,
                person.notes,
                person.created_at.to_string(),
                person.updated_at.to_string(),
                person.id.to_string(),
            ],
        )
        .map_err(|error| write_error(error, "person", "persons_name_unique"))?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            id: person.id.to_string(),
        });
    }
    Ok(())
}

/// Returns every person ordered by `lower(name)`, then id.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
pub fn all_persons(conn: &Connection) -> Result<Vec<Person>, StoreError> {
    let sql = format!("SELECT {PERSON_COLUMNS} FROM persons ORDER BY lower(name), id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], RawPerson::from_row)?;
    let mut persons = Vec::new();
    for row in rows {
        persons.push(decode_person(row?)?);
    }
    Ok(persons)
}

/// Maps a unique expression-index violation to [`StoreError::DuplicateName`].
fn write_error(error: rusqlite::Error, entity: &'static str, index: &str) -> StoreError {
    if let rusqlite::Error::SqliteFailure(_, Some(message)) = &error
        && message.contains(index)
    {
        return StoreError::DuplicateName { entity };
    }
    StoreError::Sqlite(error)
}

/// A person row before decoding, so type conversion happens outside rusqlite.
struct RawPerson {
    id: String,
    name: String,
    handle: Option<String>,
    notes: Option<String>,
    created_at: String,
    updated_at: String,
}

impl RawPerson {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            handle: row.get(2)?,
            notes: row.get(3)?,
            created_at: row.get(4)?,
            updated_at: row.get(5)?,
        })
    }
}

fn decode_person(raw: RawPerson) -> Result<Person, StoreError> {
    Ok(Person {
        id: raw.id.parse().map_err(|_| corrupt("id"))?,
        name: raw.name,
        handle: raw.handle,
        notes: raw.notes,
        created_at: decode_required_timestamp(&raw.created_at, "created_at")?,
        updated_at: decode_required_timestamp(&raw.updated_at, "updated_at")?,
    })
}

fn decode_required_timestamp(value: &str, column: &'static str) -> Result<Timestamp, StoreError> {
    value.parse().map_err(|_| corrupt(column))
}

const fn corrupt(column: &'static str) -> StoreError {
    StoreError::Corrupt { column }
}

#[cfg(test)]
mod tests {
    use super::*;

    use rusqlite::Connection;

    use tally_core::{Person, Timestamp};

    use crate::error::StoreError;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    fn open() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        (dir, conn)
    }

    fn person(name: &str, millis: i64) -> Person {
        Person::new(name, None, ts(millis)).unwrap()
    }

    #[test]
    fn person_round_trips_every_field() {
        let (_dir, conn) = open();
        let mut p = Person::new("Priya", Some("@priya".into()), ts(1)).unwrap();
        p.notes = Some("design lead\nworks late".into());
        p.rename("Priya Patel", ts(2)).unwrap();
        insert_person(&conn, &p).unwrap();
        assert_eq!(all_persons(&conn).unwrap(), vec![p]);
    }

    #[test]
    fn persons_are_ordered_case_insensitively() {
        let (_dir, conn) = open();
        let zoe = person("zoe", 1);
        let ada = person("Ada", 2);
        let bob = person("BOB", 3);
        for p in [&zoe, &ada, &bob] {
            insert_person(&conn, p).unwrap();
        }
        assert_eq!(all_persons(&conn).unwrap(), vec![ada, bob, zoe]);
    }

    #[test]
    fn duplicate_person_names_are_case_insensitive() {
        let (_dir, conn) = open();
        insert_person(&conn, &person("Priya", 1)).unwrap();
        assert!(matches!(
            insert_person(&conn, &person("pRiYa", 2)),
            Err(StoreError::DuplicateName { entity: "person" })
        ));
    }

    #[test]
    fn update_person_rewrites_every_column_and_clears_options() {
        let (_dir, conn) = open();
        let mut p = Person::new("before", Some("@before".into()), ts(1)).unwrap();
        p.notes = Some("note".into());
        insert_person(&conn, &p).unwrap();

        let mut changed = p;
        changed.name = "after".into();
        changed.handle = None;
        changed.notes = None;
        changed.created_at = ts(2);
        changed.updated_at = ts(3);
        update_person(&conn, &changed).unwrap();
        assert_eq!(all_persons(&conn).unwrap(), vec![changed]);
    }

    #[test]
    fn updating_a_missing_person_is_not_found() {
        let (_dir, conn) = open();
        let err = update_person(&conn, &person("ghost", 1)).unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[test]
    fn a_malformed_id_is_a_corrupt_column_error() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO persons (id, name, created_at, updated_at) \
             VALUES ('not-a-ulid', 'x', 'now', 'now')",
            [],
        )
        .unwrap();
        assert!(matches!(
            all_persons(&conn),
            Err(StoreError::Corrupt { column: "id" })
        ));
    }

    #[test]
    fn a_malformed_updated_timestamp_is_a_corrupt_column_error() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO persons (id, name, created_at, updated_at) \
             VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', 'x', \
                     '2026-01-01T00:00:00Z', 'yesterday')",
            [],
        )
        .unwrap();
        assert!(matches!(
            all_persons(&conn),
            Err(StoreError::Corrupt {
                column: "updated_at"
            })
        ));
    }
}
