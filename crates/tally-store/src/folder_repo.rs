//! Folders, project metadata, and icons.
//!
//! A folder is one display level above projects. Names are display names, so
//! spaces are allowed; `name_folded` keeps them unique ignoring case, the same
//! convention projects use. Deleting a folder unfiles its projects in the same
//! transaction and never deletes a project.

use std::collections::HashMap;

use rusqlite::{Connection, Row, params};

use tally_core::{Folder, FolderId, IconTarget, ProjectId, ProjectMeta, SectionId};

use crate::error::StoreError;
use crate::project_repo::{corrupt, decode_required_timestamp, write_error};

/// All folder columns, in the order [`RawFolder::from_row`] expects them.
const FOLDER_COLUMNS: &str = "id, name, icon, position, created_at";

/// Returns every folder ordered by position, then folded name.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded.
pub fn all_folders(conn: &Connection) -> Result<Vec<Folder>, StoreError> {
    let sql = format!("SELECT {FOLDER_COLUMNS} FROM folders ORDER BY position, name_folded, id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], RawFolder::from_row)?;
    let mut folders = Vec::new();
    for row in rows {
        folders.push(decode_folder(row?)?);
    }
    Ok(folders)
}

/// Inserts `folder` and its folded name in one transaction.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] when a folder already has the name
/// ignoring case, and [`StoreError::Sqlite`] for any other write failure.
pub fn insert_folder(conn: &Connection, folder: &Folder) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    write_folder(&tx, folder)?;
    tx.commit()?;
    Ok(())
}

/// Writes `folder` on `conn`, which must already be inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] or [`StoreError::Sqlite`].
pub(crate) fn write_folder(conn: &Connection, folder: &Folder) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO folders (id, name, name_folded, icon, position, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            folder.id.to_string(),
            folder.name,
            folder.name.to_lowercase(),
            folder.icon,
            folder.position,
            folder.created_at.to_string(),
        ],
    )
    .map_err(|error| write_error(error, "folder", "folders.name_folded"))?;
    Ok(())
}

/// Writes or rewrites `folder` on `conn`, inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::DuplicateName`] or [`StoreError::Sqlite`].
pub(crate) fn upsert_folder(conn: &Connection, folder: &Folder) -> Result<(), StoreError> {
    let changed = conn
        .execute(
            "UPDATE folders SET name = ?1, name_folded = ?2, icon = ?3, position = ?4, \
             created_at = ?5 WHERE id = ?6",
            params![
                folder.name,
                folder.name.to_lowercase(),
                folder.icon,
                folder.position,
                folder.created_at.to_string(),
                folder.id.to_string(),
            ],
        )
        .map_err(|error| write_error(error, "folder", "folders.name_folded"))?;
    if changed == 0 {
        write_folder(conn, folder)?;
    }
    Ok(())
}

/// Rewrites every non-key column of `folder` in one transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`], [`StoreError::DuplicateName`], or
/// [`StoreError::Sqlite`].
pub fn update_folder(conn: &Connection, folder: &Folder) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    rewrite_folder(&tx, folder)?;
    tx.commit()?;
    Ok(())
}

/// Rewrites `folder` on `conn`, which must already be inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`], [`StoreError::DuplicateName`], or
/// [`StoreError::Sqlite`].
pub(crate) fn rewrite_folder(conn: &Connection, folder: &Folder) -> Result<(), StoreError> {
    let id = folder.id.to_string();
    let changed = conn
        .execute(
            "UPDATE folders SET name = ?1, name_folded = ?2, icon = ?3, position = ?4 \
             WHERE id = ?5",
            params![
                folder.name,
                folder.name.to_lowercase(),
                folder.icon,
                folder.position,
                id,
            ],
        )
        .map_err(|error| write_error(error, "folder", "folders.name_folded"))?;
    if changed == 0 {
        return Err(StoreError::NotFound { id });
    }
    Ok(())
}

/// Deletes `folder` and unfiles its projects in one transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no folder has the id, or
/// [`StoreError::Sqlite`].
pub fn delete_folder(conn: &Connection, id: FolderId) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    delete_folder_in(&tx, id)?;
    tx.commit()?;
    Ok(())
}

/// Unfiles the folder's projects and deletes it, inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no folder has the id, or
/// [`StoreError::Sqlite`].
pub(crate) fn delete_folder_in(conn: &Connection, id: FolderId) -> Result<(), StoreError> {
    let id = id.to_string();
    conn.execute(
        "UPDATE projects SET folder_id = NULL WHERE folder_id = ?1",
        params![id],
    )?;
    let changed = conn.execute("DELETE FROM folders WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(StoreError::NotFound { id });
    }
    Ok(())
}

/// Returns folder and icon metadata for every project.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when an id cannot be decoded.
pub fn project_meta(conn: &Connection) -> Result<HashMap<ProjectId, ProjectMeta>, StoreError> {
    let mut stmt = conn.prepare("SELECT id, folder_id, icon, position FROM projects")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    let mut meta = HashMap::new();
    for row in rows {
        let (id, folder, icon, position) = row?;
        let id: ProjectId = id.parse().map_err(|_| corrupt("projects.id"))?;
        let folder = folder
            .map(|text| text.parse().map_err(|_| corrupt("projects.folder_id")))
            .transpose()?;
        let position = u32::try_from(position).map_err(|_| corrupt("projects.position"))?;
        meta.insert(
            id,
            ProjectMeta {
                folder,
                icon,
                position,
            },
        );
    }
    Ok(meta)
}

/// Returns every section icon.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when an id cannot be decoded.
pub fn section_icons(conn: &Connection) -> Result<HashMap<SectionId, String>, StoreError> {
    let mut stmt = conn.prepare("SELECT id, icon FROM sections WHERE icon IS NOT NULL")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut icons = HashMap::new();
    for row in rows {
        let (id, icon) = row?;
        icons.insert(id.parse().map_err(|_| corrupt("sections.id"))?, icon);
    }
    Ok(icons)
}

/// Moves `project` into `folder`, or unfiles it when `folder` is [`None`].
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when no project has the id, or
/// [`StoreError::Sqlite`].
pub(crate) fn set_project_folder(
    conn: &Connection,
    project: ProjectId,
    folder: Option<FolderId>,
) -> Result<(), StoreError> {
    let id = project.to_string();
    let changed = conn.execute(
        "UPDATE projects SET folder_id = ?1 WHERE id = ?2",
        params![folder.map(|folder| folder.to_string()), id],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound { id });
    }
    Ok(())
}

/// Writes sidebar positions for projects.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when a project is missing, or
/// [`StoreError::Sqlite`].
pub(crate) fn set_project_positions(
    conn: &Connection,
    positions: &[(ProjectId, u32)],
) -> Result<(), StoreError> {
    for (project, position) in positions {
        let id = project.to_string();
        let changed = conn.execute(
            "UPDATE projects SET position = ?1 WHERE id = ?2",
            params![i64::from(*position), id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound { id });
        }
    }
    Ok(())
}

/// Writes or clears the icon on `target`.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when the row is missing, or
/// [`StoreError::Sqlite`].
pub(crate) fn set_icon(
    conn: &Connection,
    target: IconTarget,
    icon: Option<&str>,
) -> Result<(), StoreError> {
    let (sql, id) = match target {
        IconTarget::Folder(id) => ("UPDATE folders SET icon = ?1 WHERE id = ?2", id.to_string()),
        IconTarget::Project(id) => (
            "UPDATE projects SET icon = ?1 WHERE id = ?2",
            id.to_string(),
        ),
        IconTarget::Section(id) => (
            "UPDATE sections SET icon = ?1 WHERE id = ?2",
            id.to_string(),
        ),
    };
    let changed = conn.execute(sql, params![icon, id])?;
    if changed == 0 {
        return Err(StoreError::NotFound { id });
    }
    Ok(())
}

/// A folder row before decoding, so type conversion happens outside rusqlite.
struct RawFolder {
    id: String,
    name: String,
    icon: Option<String>,
    position: i64,
    created_at: String,
}

impl RawFolder {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            icon: row.get(2)?,
            position: row.get(3)?,
            created_at: row.get(4)?,
        })
    }
}

fn decode_folder(raw: RawFolder) -> Result<Folder, StoreError> {
    let position = u32::try_from(raw.position).map_err(|_| corrupt("folders.position"))?;
    Ok(Folder {
        id: raw.id.parse().map_err(|_| corrupt("folders.id"))?,
        name: raw.name,
        icon: raw.icon,
        position,
        created_at: decode_required_timestamp(&raw.created_at, "folders.created_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use tally_core::Timestamp;

    fn ts(millis: i64) -> Timestamp {
        Timestamp::from_millisecond(millis).unwrap()
    }

    fn open() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        (dir, conn)
    }

    fn folder(name: &str, position: u32) -> Folder {
        Folder::new(name, position, ts(1)).unwrap()
    }

    #[test]
    fn folders_round_trip_in_order_and_keep_icons() {
        let (_dir, conn) = open();
        let mut second = folder("Personal", 1);
        second.set_icon(Some("tabler:home")).unwrap();
        insert_folder(&conn, &second).unwrap();
        insert_folder(&conn, &folder("Work", 0)).unwrap();

        let stored = all_folders(&conn).unwrap();
        assert_eq!(
            stored.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["Work", "Personal"]
        );
        assert_eq!(stored[1].icon.as_deref(), Some("tabler:home"));

        let mut renamed = stored[0].clone();
        renamed.rename("Clients").unwrap();
        update_folder(&conn, &renamed).unwrap();
        assert_eq!(all_folders(&conn).unwrap()[0].name, "Clients");
    }

    #[test]
    fn duplicate_folder_names_are_refused_ignoring_case() {
        let (_dir, conn) = open();
        insert_folder(&conn, &folder("Work", 0)).unwrap();
        assert!(matches!(
            insert_folder(&conn, &folder("work", 1)),
            Err(StoreError::DuplicateName { entity: "folder" })
        ));
        insert_folder(&conn, &folder("Side Projects", 2)).unwrap();
    }

    #[test]
    fn deleting_a_folder_unfiles_projects_and_keeps_them() {
        let (_dir, conn) = open();
        let work = folder("Work", 0);
        insert_folder(&conn, &work).unwrap();
        let project = tally_core::Project::new("Website", ts(1)).unwrap();
        crate::project_repo::insert_project(&conn, &project).unwrap();
        set_project_folder(&conn, project.id, Some(work.id)).unwrap();

        delete_folder(&conn, work.id).unwrap();

        assert_eq!(all_folders(&conn).unwrap(), [] as [Folder; 0]);
        let meta = project_meta(&conn).unwrap();
        assert_eq!(meta[&project.id].folder, None);
        assert_eq!(
            crate::project_repo::all_projects(&conn).unwrap().len(),
            1,
            "the project survives"
        );
    }

    #[test]
    fn icons_set_and_clear_on_every_target() {
        let (_dir, conn) = open();
        let folder = folder("Work", 0);
        insert_folder(&conn, &folder).unwrap();
        let project = tally_core::Project::new("Website", ts(1)).unwrap();
        crate::project_repo::insert_project(&conn, &project).unwrap();
        let section = tally_core::Section::new(project.id, "Copy", 0).unwrap();
        crate::project_repo::insert_section(&conn, &section).unwrap();

        for target in [
            IconTarget::Folder(folder.id),
            IconTarget::Project(project.id),
            IconTarget::Section(section.id),
        ] {
            set_icon(&conn, target, Some("tabler:book")).unwrap();
            match target {
                IconTarget::Folder(id) => {
                    let found = all_folders(&conn)
                        .unwrap()
                        .into_iter()
                        .find(|f| f.id == id)
                        .unwrap();
                    assert_eq!(found.icon.as_deref(), Some("tabler:book"));
                }
                IconTarget::Project(id) => {
                    assert_eq!(
                        project_meta(&conn).unwrap()[&id].icon.as_deref(),
                        Some("tabler:book")
                    );
                }
                IconTarget::Section(id) => {
                    assert_eq!(section_icons(&conn).unwrap()[&id], "tabler:book");
                }
            }
            set_icon(&conn, target, None).unwrap();
        }
        assert_eq!(section_icons(&conn).unwrap().len(), 0);
    }
}
