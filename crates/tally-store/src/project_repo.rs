//! Projects and their sections.
//!
//! Names are unique case-insensitively across the Unicode range: each row
//! stores `name_folded`, computed in Rust with [`str::to_lowercase`], and the
//! unique indexes cover that column (`projects.name_folded`, and
//! `sections(project_id, name_folded)`). SQLite never folds names itself. This
//! is Unicode lowercase, not full Unicode case folding; the guarantee stops at
//! what `to_lowercase` produces.

use rusqlite::{Connection, Row, params};

use tally_core::{Project, Section, Timestamp};

use crate::error::StoreError;

/// All project columns, in the order [`RawProject::from_row`] expects them.
const PROJECT_COLUMNS: &str = "id, name, color, archived_at, created_at";

/// All section columns, in the order [`RawSection::from_row`] expects them.
const SECTION_COLUMNS: &str = "id, project_id, name, position";

/// Inserts `project` and its folded name in one transaction.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] when an active project already has the
/// name ignoring case, and [`StoreError::Sqlite`] for any other write failure.
pub fn insert_project(conn: &Connection, project: &Project) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    write_project(&tx, project)?;
    tx.commit()?;
    Ok(())
}

/// Writes `project` on `conn`, which must already be inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] when an active project already has the
/// name ignoring case, and [`StoreError::Sqlite`] for any other write failure.
pub(crate) fn write_project(conn: &Connection, project: &Project) -> Result<(), StoreError> {
    let folded = project.name.to_lowercase();
    if project_name_taken(conn, &folded, None)? {
        return Err(StoreError::DuplicateName { entity: "project" });
    }
    conn.execute(
        // A new project goes to the end of the sidebar order, as the
        // controller assumes (`next_project_position`).
        "INSERT INTO projects (id, name, name_folded, color, archived_at, created_at, position) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, (SELECT COALESCE(MAX(position), -1) + 1 FROM projects))",
        params![
            project.id.to_string(),
            project.name,
            folded,
            project.color,
            project.archived_at.map(|at| at.to_string()),
            project.created_at.to_string(),
        ],
    )
    .map_err(|error| write_error(error, "project", "projects.name_folded"))?;
    Ok(())
}

/// Rewrites every non-key column of `project` in one transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no row has the project's id,
/// [`StoreError::DuplicateName`] when another active project already holds the
/// name ignoring case, and [`StoreError::Sqlite`] for any other write failure.
pub fn update_project(conn: &Connection, project: &Project) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    rewrite_project(&tx, project)?;
    tx.commit()?;
    Ok(())
}

/// Writes `project`, inserting it when absent and rewriting it otherwise.
/// `conn` must already be inside a transaction.
///
/// # Errors
///
/// As [`write_project`] and [`rewrite_project`].
pub(crate) fn upsert_project(conn: &Connection, project: &Project) -> Result<(), StoreError> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM projects WHERE id = ?1",
        [project.id.to_string()],
        |row| row.get(0),
    )?;
    if exists == 0 {
        write_project(conn, project)
    } else {
        rewrite_project(conn, project)
    }
}

/// Rewrites `project` on `conn`, which must already be inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no row has the project's id,
/// [`StoreError::DuplicateName`] when another active project already holds the
/// name ignoring case, and [`StoreError::Sqlite`] for any other write failure.
pub(crate) fn rewrite_project(conn: &Connection, project: &Project) -> Result<(), StoreError> {
    let id = project.id.to_string();
    let folded = project.name.to_lowercase();
    if project_name_taken(conn, &folded, Some(&id))? {
        return Err(StoreError::DuplicateName { entity: "project" });
    }
    let changed = conn
        .execute(
            "UPDATE projects SET name = ?1, name_folded = ?2, color = ?3, archived_at = ?4, \
             created_at = ?5 WHERE id = ?6",
            params![
                project.name,
                folded,
                project.color,
                project.archived_at.map(|at| at.to_string()),
                project.created_at.to_string(),
                id,
            ],
        )
        .map_err(|error| write_error(error, "project", "projects.name_folded"))?;
    if changed == 0 {
        return Err(StoreError::NotFound { id });
    }
    Ok(())
}

/// Returns every project, archived or not, ordered by the Rust-computed
/// folded name, then id.
///
/// The UI decides whether archived projects are visible.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
pub fn all_projects(conn: &Connection) -> Result<Vec<Project>, StoreError> {
    let sql = format!("SELECT {PROJECT_COLUMNS} FROM projects ORDER BY name_folded, id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], RawProject::from_row)?;
    let mut projects = Vec::new();
    for row in rows {
        projects.push(decode_project(row?)?);
    }
    Ok(projects)
}

/// Inserts `section` and its folded name in one transaction.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] when the project already has a section
/// with the same name ignoring case, and [`StoreError::Sqlite`] for any other
/// write failure, including a missing project.
pub fn insert_section(conn: &Connection, section: &Section) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    write_section(&tx, section)?;
    tx.commit()?;
    Ok(())
}

/// Writes `section` on `conn`, which must already be inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] when the project already has a section
/// with the same name ignoring case, and [`StoreError::Sqlite`] for any other
/// write failure, including a missing project.
pub(crate) fn write_section(conn: &Connection, section: &Section) -> Result<(), StoreError> {
    let project_id = section.project_id.to_string();
    let folded = section.name.to_lowercase();
    if section_name_taken(conn, &project_id, &folded, None)? {
        return Err(StoreError::DuplicateName { entity: "section" });
    }
    conn.execute(
        "INSERT INTO sections (id, project_id, name, name_folded, position) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            section.id.to_string(),
            project_id,
            section.name,
            folded,
            i64::from(section.position),
        ],
    )
    .map_err(|error| write_error(error, "section", "sections.name_folded"))?;
    Ok(())
}

/// Rewrites every non-key column of `section` in one transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no row has the section's id,
/// [`StoreError::DuplicateName`] when the target project already has a section
/// with the name ignoring case, and [`StoreError::Sqlite`] for any other write
/// failure.
pub fn update_section(conn: &Connection, section: &Section) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    rewrite_section(&tx, section)?;
    tx.commit()?;
    Ok(())
}

/// Rewrites `section` on `conn`, which must already be inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no row has the section's id,
/// [`StoreError::DuplicateName`] when the target project already has a section
/// with the name ignoring case, and [`StoreError::Sqlite`] for any other write
/// failure.
pub(crate) fn rewrite_section(conn: &Connection, section: &Section) -> Result<(), StoreError> {
    let id = section.id.to_string();
    let project_id = section.project_id.to_string();
    let folded = section.name.to_lowercase();
    if section_name_taken(conn, &project_id, &folded, Some(&id))? {
        return Err(StoreError::DuplicateName { entity: "section" });
    }
    let changed = conn
        .execute(
            "UPDATE sections SET project_id = ?1, name = ?2, name_folded = ?3, position = ?4 \
             WHERE id = ?5",
            params![
                project_id,
                section.name,
                folded,
                i64::from(section.position),
                id,
            ],
        )
        .map_err(|error| write_error(error, "section", "sections.name_folded"))?;
    if changed == 0 {
        return Err(StoreError::NotFound { id });
    }
    Ok(())
}

/// Writes `section` and its `icon`, inserting the row when it does not exist
/// and rewriting it when it does. The undo journal goes through here.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] when another section of the project
/// holds the name ignoring case, and [`StoreError::Sqlite`] for any other write
/// failure.
pub(crate) fn upsert_section(
    conn: &Connection,
    section: &Section,
    icon: Option<&str>,
) -> Result<(), StoreError> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sections WHERE id = ?1",
        [section.id.to_string()],
        |row| row.get(0),
    )?;
    if exists == 0 {
        write_section(conn, section)?;
    } else {
        rewrite_section(conn, section)?;
    }
    conn.execute(
        "UPDATE sections SET icon = ?1 WHERE id = ?2",
        params![icon, section.id.to_string()],
    )?;
    Ok(())
}

/// Deletes the section row and moves every task and block that named it to no
/// section, inside a transaction the caller owns.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no row has the id, and
/// [`StoreError::Sqlite`] when a write fails.
pub(crate) fn delete_section_in(
    conn: &Connection,
    id: tally_core::SectionId,
) -> Result<(), StoreError> {
    let id = id.to_string();
    conn.execute(
        "UPDATE tasks SET section_id = NULL WHERE section_id = ?1",
        params![id],
    )?;
    conn.execute(
        "UPDATE blocks SET section_id = NULL WHERE section_id = ?1",
        params![id],
    )?;
    let changed = conn.execute("DELETE FROM sections WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(StoreError::NotFound { id });
    }
    Ok(())
}

/// Returns every section ordered by project id, then position, then id.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
pub fn all_sections(conn: &Connection) -> Result<Vec<Section>, StoreError> {
    let sql = format!("SELECT {SECTION_COLUMNS} FROM sections ORDER BY project_id, position, id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], RawSection::from_row)?;
    let mut sections = Vec::new();
    for row in rows {
        sections.push(decode_section(row?)?);
    }
    Ok(sections)
}

/// Checks whether another active project already holds `folded`, ignoring
/// `exclude`. Archived projects do not reserve their names.
fn project_name_taken(
    conn: &Connection,
    folded: &str,
    exclude: Option<&str>,
) -> Result<bool, StoreError> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM projects \
         WHERE name_folded = ?1 AND archived_at IS NULL AND (?2 IS NULL OR id <> ?2)",
        params![folded, exclude],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// Checks whether another section in `project_id` holds `folded`, ignoring
/// `exclude`.
fn section_name_taken(
    conn: &Connection,
    project_id: &str,
    folded: &str,
    exclude: Option<&str>,
) -> Result<bool, StoreError> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM sections \
         WHERE project_id = ?1 AND name_folded = ?2 AND (?3 IS NULL OR id <> ?3)",
        params![project_id, folded, exclude],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// Maps a unique-index violation to [`StoreError::DuplicateName`].
///
/// Writes pre-check the folded name first, so this is a backstop for a
/// constraint violation that slips past that check. SQLite reports the indexed
/// columns (`projects.name_folded`, `sections.project_id,
/// sections.name_folded`), not the index name.
pub(crate) fn write_error(
    error: rusqlite::Error,
    entity: &'static str,
    columns: &str,
) -> StoreError {
    if let rusqlite::Error::SqliteFailure(failure, Some(message)) = &error
        && failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
        && message.contains(columns)
    {
        return StoreError::DuplicateName { entity };
    }
    StoreError::Sqlite(error)
}

/// A project row before decoding, so type conversion happens outside rusqlite.
struct RawProject {
    id: String,
    name: String,
    color: Option<String>,
    archived_at: Option<String>,
    created_at: String,
}

impl RawProject {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            color: row.get(2)?,
            archived_at: row.get(3)?,
            created_at: row.get(4)?,
        })
    }
}

fn decode_project(raw: RawProject) -> Result<Project, StoreError> {
    Ok(Project {
        id: raw.id.parse().map_err(|_| corrupt("id"))?,
        name: raw.name,
        color: raw.color,
        archived_at: decode_timestamp(raw.archived_at.as_deref(), "archived_at")?,
        created_at: decode_required_timestamp(&raw.created_at, "created_at")?,
    })
}

/// A section row before decoding, so type conversion happens outside rusqlite.
struct RawSection {
    id: String,
    project_id: String,
    name: String,
    position: i64,
}

impl RawSection {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            project_id: row.get(1)?,
            name: row.get(2)?,
            position: row.get(3)?,
        })
    }
}

fn decode_section(raw: RawSection) -> Result<Section, StoreError> {
    Ok(Section {
        id: raw.id.parse().map_err(|_| corrupt("id"))?,
        project_id: raw.project_id.parse().map_err(|_| corrupt("project_id"))?,
        name: raw.name,
        position: u32::try_from(raw.position).map_err(|_| corrupt("position"))?,
    })
}

pub(crate) fn decode_timestamp(
    value: Option<&str>,
    column: &'static str,
) -> Result<Option<Timestamp>, StoreError> {
    value
        .map(|text| text.parse().map_err(|_| corrupt(column)))
        .transpose()
}

pub(crate) fn decode_required_timestamp(
    value: &str,
    column: &'static str,
) -> Result<Timestamp, StoreError> {
    value.parse().map_err(|_| corrupt(column))
}

pub(crate) const fn corrupt(column: &'static str) -> StoreError {
    StoreError::Corrupt { column }
}

#[cfg(test)]
mod tests {
    use super::*;

    use rusqlite::Connection;

    use tally_core::{Project, Section, Timestamp};

    use crate::error::StoreError;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    fn open() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        (dir, conn)
    }

    fn project(name: &str, millis: i64) -> Project {
        Project::new(name, ts(millis)).unwrap()
    }

    fn unique_failure(message: &str) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code: rusqlite::ErrorCode::ConstraintViolation,
                extended_code: rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE,
            },
            Some(message.into()),
        )
    }

    #[test]
    fn unique_constraint_column_text_maps_to_duplicate_name() {
        let project = write_error(
            unique_failure("UNIQUE constraint failed: projects.name_folded"),
            "project",
            "projects.name_folded",
        );
        assert!(matches!(
            project,
            StoreError::DuplicateName { entity: "project" }
        ));

        let section = write_error(
            unique_failure("UNIQUE constraint failed: sections.project_id, sections.name_folded"),
            "section",
            "sections.name_folded",
        );
        assert!(matches!(
            section,
            StoreError::DuplicateName { entity: "section" }
        ));
    }

    #[test]
    fn another_unique_violation_is_not_a_duplicate_name() {
        let error = write_error(
            unique_failure("UNIQUE constraint failed: projects.id"),
            "project",
            "projects.name_folded",
        );
        assert!(matches!(error, StoreError::Sqlite(_)));
    }

    #[test]
    fn a_real_project_unique_violation_maps_to_duplicate_name() {
        let (_dir, conn) = open();
        insert_project(&conn, &project("Work", 1)).unwrap();
        let error = conn
            .execute(
                "INSERT INTO projects (id, name, name_folded, created_at) \
                 VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', 'work', 'work', \
                         '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap_err();
        assert!(matches!(
            write_error(error, "project", "projects.name_folded"),
            StoreError::DuplicateName { entity: "project" }
        ));
    }

    #[test]
    fn a_real_section_unique_violation_maps_to_duplicate_name() {
        let (_dir, conn) = open();
        let p = project("Work", 1);
        insert_project(&conn, &p).unwrap();
        insert_section(&conn, &Section::new(p.id, "Ops", 0).unwrap()).unwrap();
        let error = conn
            .execute(
                "INSERT INTO sections (id, project_id, name, name_folded, position) \
                 VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', ?1, 'ops', 'ops', 1)",
                [p.id.to_string()],
            )
            .unwrap_err();
        assert!(matches!(
            write_error(error, "section", "sections.name_folded"),
            StoreError::DuplicateName { entity: "section" }
        ));
    }

    #[test]
    fn project_round_trips_every_field() {
        let (_dir, conn) = open();
        let mut p = project("Work", 1);
        p.color = Some("#336699".into());
        p.archive(ts(2));
        insert_project(&conn, &p).unwrap();
        assert_eq!(all_projects(&conn).unwrap(), vec![p]);
    }

    #[test]
    fn projects_are_ordered_case_insensitively_and_include_archived() {
        let (_dir, conn) = open();
        let beta = project("beta", 1);
        let alpha = project("Alpha", 2);
        let gamma = project("Gamma", 3);
        for p in [&beta, &alpha, &gamma] {
            insert_project(&conn, p).unwrap();
        }
        let mut archived = project("Delta", 4);
        archived.archive(ts(5));
        insert_project(&conn, &archived).unwrap();

        assert_eq!(
            all_projects(&conn).unwrap(),
            vec![alpha, beta, archived, gamma]
        );
    }

    #[test]
    fn duplicate_project_names_are_case_insensitive() {
        let (_dir, conn) = open();
        insert_project(&conn, &project("Work", 1)).unwrap();
        assert!(matches!(
            insert_project(&conn, &project("wOrK", 2)),
            Err(StoreError::DuplicateName { entity: "project" })
        ));
    }

    #[test]
    fn duplicate_project_names_are_case_insensitive_across_unicode() {
        let (_dir, conn) = open();
        insert_project(&conn, &project("Équipe", 1)).unwrap();
        assert!(matches!(
            insert_project(&conn, &project("équipe", 2)),
            Err(StoreError::DuplicateName { entity: "project" })
        ));
    }

    #[test]
    fn the_folded_name_is_computed_in_rust() {
        let (_dir, conn) = open();
        insert_project(&conn, &project("ÉQUIPE", 1)).unwrap();
        let (name, folded): (String, String) = conn
            .query_row("SELECT name, name_folded FROM projects", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(name, "ÉQUIPE");
        assert_eq!(folded, "équipe");
    }

    #[test]
    fn renaming_a_project_to_a_taken_folded_name_is_rejected() {
        let (_dir, conn) = open();
        insert_project(&conn, &project("Équipe", 1)).unwrap();
        let mut other = project("Other", 2);
        insert_project(&conn, &other).unwrap();
        other.name = "ÉQUIPE".into();
        assert!(matches!(
            update_project(&conn, &other),
            Err(StoreError::DuplicateName { entity: "project" })
        ));
    }

    #[test]
    fn archived_project_names_are_reusable() {
        let (_dir, conn) = open();
        let mut archived = project("Work", 1);
        archived.archive(ts(2));
        insert_project(&conn, &archived).unwrap();

        let replacement = project("work", 3);
        insert_project(&conn, &replacement).unwrap();
        assert_eq!(all_projects(&conn).unwrap(), vec![archived, replacement]);

        assert!(matches!(
            insert_project(&conn, &project("WORK", 4)),
            Err(StoreError::DuplicateName { entity: "project" })
        ));
    }

    #[test]
    fn update_project_rewrites_every_column_and_clears_options() {
        let (_dir, conn) = open();
        let mut p = project("before", 1);
        p.color = Some("#111111".into());
        p.archive(ts(2));
        insert_project(&conn, &p).unwrap();

        let mut changed = p;
        changed.name = "after".into();
        changed.color = None;
        changed.archived_at = None;
        changed.created_at = ts(3);
        update_project(&conn, &changed).unwrap();
        assert_eq!(all_projects(&conn).unwrap(), vec![changed]);
    }

    #[test]
    fn updating_a_missing_project_is_not_found() {
        let (_dir, conn) = open();
        let err = update_project(&conn, &project("ghost", 1)).unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[test]
    fn a_malformed_project_id_is_a_corrupt_column_error() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO projects (id, name, name_folded, created_at) \
             VALUES ('not-a-ulid', 'x', 'x', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(matches!(
            all_projects(&conn),
            Err(StoreError::Corrupt { column: "id" })
        ));
    }

    #[test]
    fn a_malformed_archived_timestamp_is_a_corrupt_column_error() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO projects (id, name, name_folded, archived_at, created_at) \
             VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', 'x', 'x', 'yesterday', \
                     '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(matches!(
            all_projects(&conn),
            Err(StoreError::Corrupt {
                column: "archived_at"
            })
        ));
    }

    #[test]
    fn sections_round_trip_and_order_by_project_then_position() {
        let (_dir, conn) = open();
        let first = project("Alpha", 1);
        let second = project("Beta", 2);
        insert_project(&conn, &first).unwrap();
        insert_project(&conn, &second).unwrap();

        let later = Section::new(first.id, "Later", 2).unwrap();
        let other = Section::new(second.id, "Only", 0).unwrap();
        let now = Section::new(first.id, "Now", 1).unwrap();
        for s in [&later, &other, &now] {
            insert_section(&conn, s).unwrap();
        }

        assert_eq!(all_sections(&conn).unwrap(), vec![now, later, other]);
    }

    #[test]
    fn sections_with_equal_position_are_ordered_by_id() {
        let (_dir, conn) = open();
        let p = project("Work", 1);
        insert_project(&conn, &p).unwrap();
        let first = Section::new(p.id, "First", 0).unwrap();
        let second = Section::new(p.id, "Second", 0).unwrap();
        insert_section(&conn, &second).unwrap();
        insert_section(&conn, &first).unwrap();

        assert_eq!(all_sections(&conn).unwrap(), vec![first, second]);
    }

    #[test]
    fn duplicate_section_names_within_a_project_are_rejected() {
        let (_dir, conn) = open();
        let p = project("Work", 1);
        insert_project(&conn, &p).unwrap();
        insert_section(&conn, &Section::new(p.id, "Now", 0).unwrap()).unwrap();
        assert!(matches!(
            insert_section(&conn, &Section::new(p.id, "nOW", 1).unwrap()),
            Err(StoreError::DuplicateName { entity: "section" })
        ));
    }

    #[test]
    fn duplicate_section_names_are_case_insensitive_across_unicode() {
        let (_dir, conn) = open();
        let p = project("Work", 1);
        insert_project(&conn, &p).unwrap();
        insert_section(&conn, &Section::new(p.id, "Ops", 0).unwrap()).unwrap();
        assert!(matches!(
            insert_section(&conn, &Section::new(p.id, "ops", 1).unwrap()),
            Err(StoreError::DuplicateName { entity: "section" })
        ));
        insert_section(&conn, &Section::new(p.id, "Équipe", 2).unwrap()).unwrap();
        assert!(matches!(
            insert_section(&conn, &Section::new(p.id, "équipe", 3).unwrap()),
            Err(StoreError::DuplicateName { entity: "section" })
        ));
    }

    #[test]
    fn the_same_section_name_is_allowed_in_another_project() {
        let (_dir, conn) = open();
        let first = project("First", 1);
        let second = project("Second", 2);
        insert_project(&conn, &first).unwrap();
        insert_project(&conn, &second).unwrap();
        let a = Section::new(first.id, "Ops", 0).unwrap();
        let b = Section::new(second.id, "ops", 0).unwrap();
        insert_section(&conn, &a).unwrap();
        insert_section(&conn, &b).unwrap();
        assert_eq!(all_sections(&conn).unwrap(), vec![a, b]);
    }

    #[test]
    fn update_section_rewrites_every_column() {
        let (_dir, conn) = open();
        let first = project("First", 1);
        let second = project("Second", 2);
        insert_project(&conn, &first).unwrap();
        insert_project(&conn, &second).unwrap();
        let mut s = Section::new(first.id, "Now", 0).unwrap();
        insert_section(&conn, &s).unwrap();

        s.project_id = second.id;
        s.name = "Later".into();
        s.position = 7;
        update_section(&conn, &s).unwrap();
        assert_eq!(all_sections(&conn).unwrap(), vec![s]);
    }

    #[test]
    fn updating_a_missing_section_is_not_found() {
        let (_dir, conn) = open();
        let p = project("Work", 1);
        insert_project(&conn, &p).unwrap();
        let err = update_section(&conn, &Section::new(p.id, "ghost", 0).unwrap()).unwrap_err();
        assert!(matches!(err, StoreError::NotFound { .. }), "{err:?}");
    }

    #[test]
    fn a_malformed_section_position_is_a_corrupt_column_error() {
        let (_dir, conn) = open();
        let p = project("Work", 1);
        insert_project(&conn, &p).unwrap();
        conn.execute(
            "INSERT INTO sections (id, project_id, name, name_folded, position) \
             VALUES ('01ARZ3NDEKTSV4RRFFQ69G5FAV', ?1, 'Now', 'now', -1)",
            [p.id.to_string()],
        )
        .unwrap();
        assert!(matches!(
            all_sections(&conn),
            Err(StoreError::Corrupt { column: "position" })
        ));
    }
}
