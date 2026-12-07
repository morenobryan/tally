//! Time blocks and the weekday day template.
//!
//! Blocks store their dates as `YYYY-MM-DD` and their bounds as minutes from
//! local midnight. `kind` and `flexibility` are Task 1's integer
//! discriminants. Insert and update run the overlap check inside the same
//! transaction as the write, so a refused block leaves no row behind.

use jiff::civil::Weekday;
use rusqlite::{Connection, OptionalExtension, Row, params};

use tally_core::{
    Block, BlockId, BlockKind, Flexibility, LocalDate, ProjectId, TemplateBlock, Timestamp,
    default_template,
};

use crate::error::StoreError;

/// The last representable minute in a day: one past 23:59.
const END_OF_DAY: u16 = 1440;

/// Inserts `block` when it overlaps no other block on its date.
///
/// # Errors
///
/// Returns [`StoreError::InvalidBlockTime`] when the block is not a half-open
/// interval ending by the end of the day, [`StoreError::BlockOverlap`] when it
/// shares a minute with an existing block on the same date,
/// [`StoreError::SectionProjectMismatch`] when its section does not belong to
/// its project, and [`StoreError::Sqlite`] for any other write failure.
pub fn insert_block(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    write_block(&tx, block)?;
    tx.commit()?;
    Ok(())
}

/// Inserts `block` on `conn`, which must already be inside a transaction.
pub(crate) fn write_block(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    validate_times(block)?;
    validate_section_owner(conn, block)?;
    reject_overlap(conn, block)?;
    insert_block_row(conn, block)
}

/// Inserts `block`'s row without the per-row overlap check.
fn insert_block_row(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO blocks (id, date, start_min, end_min, kind, project_id, section_id, \
         flexibility, note, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            block.id.to_string(),
            block.date.to_string(),
            i64::from(block.start_min),
            i64::from(block.end_min),
            block.kind.as_u8(),
            block.project_id.map(|id| id.to_string()),
            block.section_id.map(|id| id.to_string()),
            block.flexibility.as_u8(),
            block.note,
            block.created_at.to_string(),
        ],
    )?;
    Ok(())
}

/// Rewrites every non-key column of `block`.
///
/// # Errors
///
/// Returns [`StoreError::NotFound`] when the block does not exist,
/// [`StoreError::InvalidBlockTime`] when its times are invalid,
/// [`StoreError::BlockOverlap`] when the new times share a minute with another
/// block on the same date, [`StoreError::SectionProjectMismatch`] when its
/// section does not belong to its project, and [`StoreError::Sqlite`] for any
/// other write failure.
pub fn update_block(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    rewrite_block(&tx, block)?;
    tx.commit()?;
    Ok(())
}

/// Rewrites `block` on `conn`, which must already be inside a transaction.
pub(crate) fn rewrite_block(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    validate_times(block)?;
    validate_section_owner(conn, block)?;
    reject_overlap(conn, block)?;
    update_block_row(conn, block)
}

/// Writes `block`'s row without the per-row overlap check.
fn update_block_row(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    let changed = conn.execute(
        "UPDATE blocks SET date = ?1, start_min = ?2, end_min = ?3, kind = ?4, \
         project_id = ?5, section_id = ?6, flexibility = ?7, note = ?8, created_at = ?9 \
         WHERE id = ?10",
        params![
            block.date.to_string(),
            i64::from(block.start_min),
            i64::from(block.end_min),
            block.kind.as_u8(),
            block.project_id.map(|id| id.to_string()),
            block.section_id.map(|id| id.to_string()),
            block.flexibility.as_u8(),
            block.note,
            block.created_at.to_string(),
            block.id.to_string(),
        ],
    )?;
    if changed == 0 {
        return Err(StoreError::NotFound {
            id: block.id.to_string(),
        });
    }
    Ok(())
}

/// Writes `block` without the per-row overlap check.
///
/// Only the undo journal uses this path. A batch can restore several blocks in
/// an order that transiently overlaps, so the caller must validate every
/// touched date with [`validate_day_layout`] in the same transaction before
/// committing; times and section ownership are still checked here.
pub(crate) fn restore_block_unchecked(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    validate_times(block)?;
    validate_section_owner(conn, block)?;
    if block_exists(conn, block.id)? {
        update_block_row(conn, block)
    } else {
        insert_block_row(conn, block)
    }
}

/// Validates the final block layout of `date` after a restore batch.
///
/// Restoring a batch is allowed to pass through a transient overlap, so the
/// caller runs this once after every operation. It refuses an invalid time and
/// the first pair of overlapping blocks; the enclosing transaction then rolls
/// the whole batch back.
///
/// # Errors
///
/// Returns [`StoreError::InvalidBlockTime`] when a stored block is not a
/// half-open interval ending by the end of the day, and
/// [`StoreError::BlockOverlap`] when two blocks on `date` share a minute.
pub(crate) fn validate_day_layout(conn: &Connection, date: LocalDate) -> Result<(), StoreError> {
    let blocks = blocks_for_date(conn, date)?;
    for (index, block) in blocks.iter().enumerate() {
        validate_times(block)?;
        if blocks
            .iter()
            .skip(index.saturating_add(1))
            .any(|other| tally_core::blocks_overlap(block, other))
        {
            return Err(StoreError::BlockOverlap);
        }
    }
    Ok(())
}

/// Returns whether a block row with `id` already exists.
pub(crate) fn block_exists(conn: &Connection, id: BlockId) -> Result<bool, StoreError> {
    let count: i64 = conn.query_row(
        "SELECT count(*) FROM blocks WHERE id = ?1",
        [id.to_string()],
        |row| row.get(0),
    )?;
    Ok(count > 0)
}

/// Deletes `id` when it holds no planned tasks.
///
/// # Errors
///
/// Returns [`StoreError::BlockNotEmpty`] when a task still references the
/// block, [`StoreError::NotFound`] when the block does not exist, and
/// [`StoreError::Sqlite`] when the write fails.
pub fn delete_block(conn: &Connection, id: BlockId) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    delete_block_in(&tx, id)?;
    tx.commit()?;
    Ok(())
}

/// Deletes `id` on `conn`, which must already be inside a transaction.
pub(crate) fn delete_block_in(conn: &Connection, id: BlockId) -> Result<(), StoreError> {
    let populated: i64 = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM tasks WHERE block_id = ?1)",
        [id.to_string()],
        |row| row.get(0),
    )?;
    if populated != 0 {
        return Err(StoreError::BlockNotEmpty);
    }
    let changed = conn.execute("DELETE FROM blocks WHERE id = ?1", [id.to_string()])?;
    if changed == 0 {
        return Err(StoreError::NotFound { id: id.to_string() });
    }
    Ok(())
}

/// Returns the blocks on `date`, ordered by start minute, then id.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded, and
/// [`StoreError::Sqlite`] when the query fails.
pub fn blocks_for_date(conn: &Connection, date: LocalDate) -> Result<Vec<Block>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {BLOCK_COLUMNS} FROM blocks WHERE date = ?1 ORDER BY start_min, id"
    ))?;
    let rows = stmt.query_map([date.to_string()], RawBlock::from_row)?;
    collect_blocks(rows)
}

/// Returns every block, ordered by date, start minute, then id.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded, and
/// [`StoreError::Sqlite`] when the query fails.
pub fn all_blocks(conn: &Connection) -> Result<Vec<Block>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {BLOCK_COLUMNS} FROM blocks ORDER BY date, start_min, id"
    ))?;
    let rows = stmt.query_map([], RawBlock::from_row)?;
    collect_blocks(rows)
}

/// Returns the template rows for `weekday`, ordered by position.
///
/// Weekdays are a [`Weekday`], so callers cannot pass an ambiguous numeric
/// value. Weekdays with no seeded rows, including weekends, return an empty
/// list.
///
/// # Errors
///
/// Returns [`StoreError::Corrupt`] when a stored column cannot be decoded, and
/// [`StoreError::Sqlite`] when the query fails.
pub fn template_for(conn: &Connection, weekday: Weekday) -> Result<Vec<TemplateBlock>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT start_min, end_min, kind, flexibility, position FROM day_templates \
         WHERE weekday = ?1 ORDER BY position",
    )?;
    let rows = stmt.query_map([weekday.to_monday_one_offset()], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
        ))
    })?;
    let mut templates = Vec::new();
    for row in rows {
        let (start_min, end_min, kind, flexibility, position) = row?;
        templates.push(TemplateBlock {
            start_min: decode_u16(start_min, "start_min")?,
            end_min: decode_u16(end_min, "end_min")?,
            kind: decode_block_kind(kind)?,
            flexibility: decode_flexibility(flexibility)?,
            position: decode_u16(position, "position")?,
        });
    }
    Ok(templates)
}

/// Replaces `weekday`'s template rows with `blocks`, in their given order.
/// `conn` must already be inside a transaction.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the delete or an insert fails.
pub(crate) fn replace_template(
    conn: &Connection,
    weekday: Weekday,
    blocks: &[TemplateBlock],
) -> Result<(), StoreError> {
    let day = weekday.to_monday_one_offset();
    conn.execute("DELETE FROM day_templates WHERE weekday = ?1", [day])?;
    for block in blocks {
        conn.execute(
            "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, \
             flexibility) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                day,
                i64::from(block.position),
                i64::from(block.start_min),
                i64::from(block.end_min),
                block.kind.as_u8(),
                block.flexibility.as_u8(),
            ],
        )?;
    }
    Ok(())
}

/// Inserts the default Monday-through-Friday template when the table is empty.
///
/// Existing rows are never changed or replaced, so calling this repeatedly is
/// a no-op after the first successful seed. Weekends stay empty.
///
/// # Errors
///
/// Returns [`StoreError::Sqlite`] when the count or insert fails.
pub fn seed_default_template_if_empty(conn: &Connection) -> Result<(), StoreError> {
    let tx = conn.unchecked_transaction()?;
    let existing: i64 = tx.query_row("SELECT count(*) FROM day_templates", [], |row| row.get(0))?;
    if existing > 0 {
        return Ok(());
    }
    let weekdays = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
    ];
    for weekday in weekdays {
        for template in default_template(weekday) {
            tx.execute(
                "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, \
                 flexibility) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    weekday.to_monday_one_offset(),
                    i64::from(template.position),
                    i64::from(template.start_min),
                    i64::from(template.end_min),
                    template.kind.as_u8(),
                    template.flexibility.as_u8(),
                ],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// All block columns, in the order [`RawBlock::from_row`] expects them.
const BLOCK_COLUMNS: &str = "id, date, start_min, end_min, kind, project_id, section_id, \
     flexibility, note, created_at";

/// A block row before decoding, so type conversion happens outside rusqlite.
struct RawBlock {
    id: String,
    date: String,
    start_min: i64,
    end_min: i64,
    kind: i64,
    project_id: Option<String>,
    section_id: Option<String>,
    flexibility: i64,
    note: Option<String>,
    created_at: String,
}

impl RawBlock {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            date: row.get(1)?,
            start_min: row.get(2)?,
            end_min: row.get(3)?,
            kind: row.get(4)?,
            project_id: row.get(5)?,
            section_id: row.get(6)?,
            flexibility: row.get(7)?,
            note: row.get(8)?,
            created_at: row.get(9)?,
        })
    }
}

fn collect_blocks(
    rows: rusqlite::MappedRows<'_, impl FnMut(&Row<'_>) -> rusqlite::Result<RawBlock>>,
) -> Result<Vec<Block>, StoreError> {
    let mut blocks = Vec::new();
    for row in rows {
        blocks.push(decode_block(row?)?);
    }
    Ok(blocks)
}

fn decode_block(raw: RawBlock) -> Result<Block, StoreError> {
    let start_min = decode_u16(raw.start_min, "start_min")?;
    let end_min = decode_u16(raw.end_min, "end_min")?;
    validate_decoded_times(start_min, end_min)?;
    Ok(Block {
        id: raw.id.parse().map_err(|_| corrupt("id"))?,
        date: raw.date.parse().map_err(|_| corrupt("date"))?,
        start_min,
        end_min,
        kind: decode_block_kind(raw.kind)?,
        project_id: decode_optional(raw.project_id.as_deref(), "project_id")?,
        section_id: decode_optional(raw.section_id.as_deref(), "section_id")?,
        flexibility: decode_flexibility(raw.flexibility)?,
        note: raw.note,
        created_at: raw
            .created_at
            .parse::<Timestamp>()
            .map_err(|_| corrupt("created_at"))?,
    })
}

/// Refuses a stored block whose times are not `start < end <= 1440`.
const fn validate_decoded_times(start_min: u16, end_min: u16) -> Result<(), StoreError> {
    if start_min >= end_min {
        return Err(corrupt("start_min"));
    }
    if end_min > END_OF_DAY {
        return Err(corrupt("end_min"));
    }
    Ok(())
}

/// Refuses a block whose section is missing or belongs to another project.
fn validate_section_owner(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    let Some(section) = block.section_id else {
        return Ok(());
    };
    let owner: Option<String> = conn
        .query_row(
            "SELECT project_id FROM sections WHERE id = ?1",
            [section.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(owner) = owner else {
        return Err(StoreError::SectionProjectMismatch);
    };
    let owner: ProjectId = owner.parse().map_err(|_| corrupt("project_id"))?;
    if block.project_id != Some(owner) {
        return Err(StoreError::SectionProjectMismatch);
    }
    Ok(())
}

/// Refuses a block whose times are not `start < end <= 1440`.
///
/// [`Block`] validates this on construction, but deserialization can produce
/// any values, so the store checks again before writing.
const fn validate_times(block: &Block) -> Result<(), StoreError> {
    if block.start_min >= block.end_min || block.end_min > END_OF_DAY {
        return Err(StoreError::InvalidBlockTime);
    }
    Ok(())
}

/// Returns [`StoreError::BlockOverlap`] when another block on the same date
/// shares a minute with `block`.
fn reject_overlap(conn: &Connection, block: &Block) -> Result<(), StoreError> {
    let overlap: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM blocks WHERE date = ?1 AND id <> ?2 AND start_min < ?3 \
             AND end_min > ?4 LIMIT 1",
            params![
                block.date.to_string(),
                block.id.to_string(),
                i64::from(block.end_min),
                i64::from(block.start_min),
            ],
            |row| row.get(0),
        )
        .optional()?;
    match overlap {
        Some(_) => Err(StoreError::BlockOverlap),
        None => Ok(()),
    }
}

fn decode_u16(value: i64, column: &'static str) -> Result<u16, StoreError> {
    u16::try_from(value).map_err(|_| corrupt(column))
}

fn decode_block_kind(value: i64) -> Result<BlockKind, StoreError> {
    u8::try_from(value)
        .ok()
        .and_then(BlockKind::from_u8)
        .ok_or_else(|| corrupt("kind"))
}

fn decode_flexibility(value: i64) -> Result<Flexibility, StoreError> {
    u8::try_from(value)
        .ok()
        .and_then(Flexibility::from_u8)
        .ok_or_else(|| corrupt("flexibility"))
}

fn decode_optional<T>(value: Option<&str>, column: &'static str) -> Result<Option<T>, StoreError>
where
    T: std::str::FromStr,
{
    value
        .map(|text| text.parse().map_err(|_| corrupt(column)))
        .transpose()
}

const fn corrupt(column: &'static str) -> StoreError {
    StoreError::Corrupt { column }
}

#[cfg(test)]
mod tests {
    use super::*;

    use jiff::civil::Weekday;
    use rusqlite::params;

    use tally_core::test_support::{date, ts};
    use tally_core::{BlockId, BlockKind, Flexibility, Project, Section, TaskId, default_template};

    use crate::error::StoreError;

    fn open() -> (tempfile::TempDir, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::db::open(&dir.path().join("t.db"), &[5u8; 32]).unwrap();
        (dir, conn)
    }

    fn block(day: LocalDate, start_min: u16, end_min: u16) -> Block {
        Block::new(
            day,
            start_min,
            end_min,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap()
    }

    #[test]
    fn blocks_round_trip_every_field() {
        let (_dir, conn) = open();
        let project = Project::new("Work", ts(1)).unwrap();
        crate::project_repo::insert_project(&conn, &project).unwrap();
        let section = Section::new(project.id, "Now", 0).unwrap();
        crate::project_repo::insert_section(&conn, &section).unwrap();

        let mut b = block(date(2026, 12, 1), 540, 660);
        b.kind = BlockKind::Reactive;
        b.flexibility = Flexibility::Flexible;
        b.project_id = Some(project.id);
        b.section_id = Some(section.id);
        b.note = Some("deep 日本語".into());
        insert_block(&conn, &b).unwrap();

        assert_eq!(all_blocks(&conn).unwrap(), vec![b.clone()]);
        assert_eq!(blocks_for_date(&conn, b.date).unwrap(), vec![b]);
    }

    #[test]
    fn blocks_for_date_filters_and_orders_by_start_then_id() {
        let (_dir, conn) = open();
        let day = date(2026, 12, 1);
        let later = block(day, 600, 660);
        let mut first = block(day, 540, 600);
        let mut same_start = block(day, 540, 570);
        let other_day = block(date(2026, 12, 2), 540, 600);
        for b in [&later, &first, &other_day] {
            insert_block(&conn, b).unwrap();
        }
        // A valid block can never share a start minute without overlapping, so
        // write the tie directly to pin the id tie-break.
        conn.execute(
            "INSERT INTO blocks (id, date, start_min, end_min, kind, flexibility, created_at) \
             VALUES (?1, ?2, 540, 570, 0, 0, ?3)",
            params![
                same_start.id.to_string(),
                day.to_string(),
                same_start.created_at.to_string()
            ],
        )
        .unwrap();
        // Ids break ties on the same start minute.
        if same_start.id < first.id {
            std::mem::swap(&mut first, &mut same_start);
        }
        let expected = vec![first, same_start, later];
        assert_eq!(blocks_for_date(&conn, day).unwrap(), expected);
        assert_eq!(all_blocks(&conn).unwrap().len(), 4);
        let dates: Vec<_> = all_blocks(&conn).unwrap().iter().map(|b| b.date).collect();
        assert_eq!(dates, vec![day, day, day, other_day.date]);
    }

    #[test]
    fn update_block_rewrites_every_column_and_clears_options() {
        let (_dir, conn) = open();
        let project = Project::new("Work", ts(1)).unwrap();
        crate::project_repo::insert_project(&conn, &project).unwrap();
        let mut b = block(date(2026, 12, 1), 540, 600);
        b.project_id = Some(project.id);
        b.note = Some("before".into());
        insert_block(&conn, &b).unwrap();

        b.date = date(2026, 12, 2);
        b.start_min = 660;
        b.end_min = 720;
        b.kind = BlockKind::Admin;
        b.flexibility = Flexibility::Flexible;
        b.project_id = None;
        b.note = None;
        b.created_at = ts(9);
        update_block(&conn, &b).unwrap();

        assert_eq!(all_blocks(&conn).unwrap(), vec![b]);
    }

    #[test]
    fn updating_a_missing_block_is_not_found() {
        let (_dir, conn) = open();
        let b = block(date(2026, 12, 1), 540, 600);
        assert!(matches!(
            update_block(&conn, &b),
            Err(StoreError::NotFound { .. })
        ));
    }

    #[test]
    fn overlapping_inserts_are_refused_and_leave_no_row() {
        let (_dir, conn) = open();
        let day = date(2026, 12, 1);
        let first = block(day, 540, 600);
        insert_block(&conn, &first).unwrap();
        let overlapping = block(day, 570, 630);
        assert!(matches!(
            insert_block(&conn, &overlapping),
            Err(StoreError::BlockOverlap)
        ));
        assert_eq!(blocks_for_date(&conn, day).unwrap(), vec![first]);
    }

    #[test]
    fn touching_blocks_and_blocks_on_other_dates_are_allowed() {
        let (_dir, conn) = open();
        let day = date(2026, 12, 1);
        let first = block(day, 540, 600);
        let touching = block(day, 600, 660);
        let other_day = block(date(2026, 12, 2), 540, 600);
        for b in [&first, &touching, &other_day] {
            insert_block(&conn, b).unwrap();
        }
        assert_eq!(all_blocks(&conn).unwrap().len(), 3);
    }

    #[test]
    fn updating_into_an_overlap_is_refused_and_keeps_the_row() {
        let (_dir, conn) = open();
        let day = date(2026, 12, 1);
        let first = block(day, 540, 600);
        let second = block(day, 660, 720);
        insert_block(&conn, &first).unwrap();
        insert_block(&conn, &second).unwrap();

        let mut moved = second.clone();
        moved.start_min = 570;
        moved.end_min = 630;
        assert!(matches!(
            update_block(&conn, &moved),
            Err(StoreError::BlockOverlap)
        ));
        assert_eq!(blocks_for_date(&conn, day).unwrap(), vec![first, second]);
    }

    #[test]
    fn updating_a_block_against_itself_is_allowed() {
        let (_dir, conn) = open();
        let mut b = block(date(2026, 12, 1), 540, 600);
        insert_block(&conn, &b).unwrap();
        b.note = Some("still here".into());
        update_block(&conn, &b).unwrap();
        assert_eq!(all_blocks(&conn).unwrap(), vec![b]);
    }

    #[test]
    fn invalid_block_times_are_refused_on_insert_and_update() {
        let (_dir, conn) = open();
        let mut zero = block(date(2026, 12, 1), 540, 600);
        zero.end_min = zero.start_min;
        assert!(matches!(
            insert_block(&conn, &zero),
            Err(StoreError::InvalidBlockTime)
        ));

        let mut past_midnight = block(date(2026, 12, 1), 540, 600);
        past_midnight.end_min = 1441;
        assert!(matches!(
            insert_block(&conn, &past_midnight),
            Err(StoreError::InvalidBlockTime)
        ));

        let stored = block(date(2026, 12, 1), 540, 600);
        insert_block(&conn, &stored).unwrap();
        let mut invalid_update = stored.clone();
        invalid_update.start_min = 600;
        invalid_update.end_min = 600;
        assert!(matches!(
            update_block(&conn, &invalid_update),
            Err(StoreError::InvalidBlockTime)
        ));
        assert_eq!(all_blocks(&conn).unwrap(), vec![stored]);
    }

    #[test]
    fn deleting_a_populated_block_is_refused_and_keeps_its_tasks() {
        let (_dir, conn) = open();
        let b = block(date(2026, 12, 1), 540, 600);
        insert_block(&conn, &b).unwrap();
        let task = TaskId::new();
        conn.execute(
            "INSERT INTO tasks (id, title, state, priority, kind, created_at, updated_at, \
             block_id, planned_order) \
             VALUES (?1, 'in block', 'inbox', 4, 2, '2026-01-01T00:00:00Z', \
             '2026-01-01T00:00:00Z', ?2, 1)",
            params![task.to_string(), b.id.to_string()],
        )
        .unwrap();

        assert!(matches!(
            delete_block(&conn, b.id),
            Err(StoreError::BlockNotEmpty)
        ));
        assert_eq!(all_blocks(&conn).unwrap(), vec![b.clone()]);
        let (block_id, planned_order): (Option<String>, Option<i64>) = conn
            .query_row(
                "SELECT block_id, planned_order FROM tasks WHERE id = ?1",
                [task.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((block_id, planned_order), (Some(b.id.to_string()), Some(1)));
    }

    #[test]
    fn deleting_a_missing_block_is_not_found() {
        let (_dir, conn) = open();
        assert!(matches!(
            delete_block(&conn, BlockId::new()),
            Err(StoreError::NotFound { .. })
        ));
    }

    #[test]
    fn a_row_with_a_bad_kind_or_flexibility_is_corrupt() {
        let (_dir, conn) = open();
        let id = BlockId::new();
        conn.execute(
            "INSERT INTO blocks (id, date, start_min, end_min, kind, flexibility, created_at) \
             VALUES (?1, '2026-12-01', 540, 600, 9, 0, '2026-01-01T00:00:00Z')",
            [id.to_string()],
        )
        .unwrap();
        assert!(matches!(
            all_blocks(&conn),
            Err(StoreError::Corrupt { column: "kind" })
        ));

        conn.execute("DELETE FROM blocks", []).unwrap();
        conn.execute(
            "INSERT INTO blocks (id, date, start_min, end_min, kind, flexibility, created_at) \
             VALUES (?1, '2026-12-01', 540, 600, 0, 9, '2026-01-01T00:00:00Z')",
            [id.to_string()],
        )
        .unwrap();
        assert!(matches!(
            all_blocks(&conn),
            Err(StoreError::Corrupt {
                column: "flexibility"
            })
        ));
    }

    #[test]
    fn a_row_with_bad_block_times_is_corrupt() {
        let (_dir, conn) = open();
        let id = BlockId::new();
        conn.execute(
            "INSERT INTO blocks (id, date, start_min, end_min, kind, flexibility, created_at) \
             VALUES (?1, '2026-12-01', 600, 600, 0, 0, '2026-01-01T00:00:00Z')",
            [id.to_string()],
        )
        .unwrap();
        assert!(matches!(
            all_blocks(&conn),
            Err(StoreError::Corrupt {
                column: "start_min"
            })
        ));

        conn.execute("DELETE FROM blocks", []).unwrap();
        conn.execute(
            "INSERT INTO blocks (id, date, start_min, end_min, kind, flexibility, created_at) \
             VALUES (?1, '2026-12-01', 540, 1441, 0, 0, '2026-01-01T00:00:00Z')",
            [id.to_string()],
        )
        .unwrap();
        assert!(matches!(
            all_blocks(&conn),
            Err(StoreError::Corrupt { column: "end_min" })
        ));
    }

    #[test]
    fn a_block_section_must_belong_to_its_project() {
        let (_dir, conn) = open();
        let owner = Project::new("Work", ts(1)).unwrap();
        let stranger = Project::new("Home", ts(1)).unwrap();
        crate::project_repo::insert_project(&conn, &owner).unwrap();
        crate::project_repo::insert_project(&conn, &stranger).unwrap();
        let section = Section::new(owner.id, "Now", 0).unwrap();
        crate::project_repo::insert_section(&conn, &section).unwrap();

        let mut b = block(date(2026, 12, 1), 540, 600);
        b.project_id = Some(stranger.id);
        b.section_id = Some(section.id);
        assert!(matches!(
            insert_block(&conn, &b),
            Err(StoreError::SectionProjectMismatch)
        ));
        assert_eq!(all_blocks(&conn).unwrap(), Vec::new());

        let mut without_project = b.clone();
        without_project.project_id = None;
        assert!(matches!(
            insert_block(&conn, &without_project),
            Err(StoreError::SectionProjectMismatch)
        ));
        assert_eq!(all_blocks(&conn).unwrap(), Vec::new());

        b.project_id = Some(owner.id);
        insert_block(&conn, &b).unwrap();
        let mut foreign = b.clone();
        foreign.project_id = Some(stranger.id);
        assert!(matches!(
            update_block(&conn, &foreign),
            Err(StoreError::SectionProjectMismatch)
        ));
        assert_eq!(all_blocks(&conn).unwrap(), vec![b]);
    }

    #[test]
    fn a_block_section_that_does_not_exist_is_refused() {
        let (_dir, conn) = open();
        let mut b = block(date(2026, 12, 1), 540, 600);
        b.section_id = Some(tally_core::SectionId::new());
        assert!(matches!(
            insert_block(&conn, &b),
            Err(StoreError::SectionProjectMismatch)
        ));
        assert_eq!(all_blocks(&conn).unwrap(), Vec::new());
    }

    #[test]
    fn seeding_the_default_template_inserts_four_blocks_on_each_weekday() {
        let (_dir, conn) = open();
        seed_default_template_if_empty(&conn).unwrap();

        for weekday in weekdays() {
            let rows = template_for(&conn, weekday).unwrap();
            assert_eq!(rows, default_template(Weekday::Monday), "{weekday:?}");
        }
        assert_eq!(template_for(&conn, Weekday::Saturday).unwrap(), Vec::new());
        assert_eq!(template_for(&conn, Weekday::Sunday).unwrap(), Vec::new());
    }

    fn weekdays() -> [Weekday; 5] {
        [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
        ]
    }

    #[test]
    fn seeding_is_idempotent_and_never_overwrites_existing_rows() {
        let (_dir, conn) = open();
        seed_default_template_if_empty(&conn).unwrap();
        seed_default_template_if_empty(&conn).unwrap();
        for weekday in weekdays() {
            assert_eq!(template_for(&conn, weekday).unwrap().len(), 4);
        }

        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, flexibility) \
             VALUES (1, 0, 60, 120, 2, 1)",
            [],
        )
        .unwrap();
        seed_default_template_if_empty(&conn).unwrap();
        let rows = template_for(&conn, Weekday::Monday).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].start_min, rows[0].end_min), (60, 120));
    }

    #[test]
    fn template_rows_are_ordered_by_position() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, flexibility) \
             VALUES (1, 2, 780, 840, 0, 0), (1, 0, 540, 600, 0, 0), (1, 1, 660, 720, 1, 1)",
            [],
        )
        .unwrap();
        let rows = template_for(&conn, Weekday::Monday).unwrap();
        let positions: Vec<_> = rows.iter().map(|row| row.position).collect();
        assert_eq!(positions, vec![0, 1, 2]);
    }

    #[test]
    fn a_row_with_a_bad_template_value_is_corrupt() {
        let (_dir, conn) = open();
        conn.execute(
            "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, flexibility) \
             VALUES (1, 0, 540, 600, 9, 0)",
            [],
        )
        .unwrap();
        assert!(matches!(
            template_for(&conn, Weekday::Monday),
            Err(StoreError::Corrupt { column: "kind" })
        ));

        conn.execute("DELETE FROM day_templates", []).unwrap();
        conn.execute(
            "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, flexibility) \
             VALUES (1, 0, 540, 70000, 0, 0)",
            [],
        )
        .unwrap();
        assert!(matches!(
            template_for(&conn, Weekday::Monday),
            Err(StoreError::Corrupt { column: "end_min" })
        ));
    }

    #[test]
    fn template_weekday_and_position_are_read_as_unsigned_values() {
        let (_dir, conn) = open();
        let template = TemplateBlock {
            start_min: 540,
            end_min: 600,
            kind: BlockKind::Deep,
            flexibility: Flexibility::Committed,
            position: 7,
        };
        conn.execute(
            "INSERT INTO day_templates (weekday, position, start_min, end_min, kind, flexibility) \
             VALUES (1, 7, ?1, ?2, ?3, ?4)",
            params![
                template.start_min,
                template.end_min,
                template.kind.as_u8(),
                template.flexibility.as_u8()
            ],
        )
        .unwrap();
        assert_eq!(
            template_for(&conn, Weekday::Monday).unwrap(),
            vec![template]
        );
    }
}
