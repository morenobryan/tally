//! Persistence errors.

use thiserror::Error;

use crate::key::KeyError;

/// Something that went wrong while opening, migrating, or using the store.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Another process already holds the vault lock.
    #[error("Tally is already running for this database")]
    AlreadyRunning,

    /// The database file could not be created, opened, or written.
    #[error("database i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// SQLite rejected a statement.
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// The key does not decrypt the database.
    #[error("the database key is wrong")]
    BadKey,

    /// The database exists but its key is gone.
    #[error("the database exists but its key was not found in the keychain")]
    KeyMissing,

    /// A key exists but the database it belongs to does not.
    #[error("a database key exists but the database file is missing")]
    DanglingKey,

    /// The database was written by a newer version of Tally.
    #[error("database schema version {found} is newer than the supported version {supported}")]
    SchemaTooNew {
        /// Version stored in `PRAGMA user_version`.
        found: i64,
        /// Highest version this binary knows how to migrate to.
        supported: i64,
    },

    /// The file has no Tally schema at all.
    #[error("this file is not a Tally vault (schema version 0)")]
    NotAVault,

    /// The database was written by an older version of Tally.
    #[error("database schema version {found} is older than the supported version {supported}")]
    SchemaTooOld {
        /// Version stored in `PRAGMA user_version`.
        found: i64,
        /// Highest version this binary knows how to migrate to.
        supported: i64,
    },

    /// The linked SQLite was not `SQLCipher`, so writing would leak plaintext.
    #[error("SQLite was built without SQLCipher; refusing to store plaintext")]
    NotEncrypted,

    /// The file is an ordinary plaintext SQLite database, not an encrypted
    /// Tally vault.
    #[error("this is a plaintext SQLite database, not an encrypted Tally vault")]
    PlaintextDatabase,

    /// A key provider failed.
    #[error(transparent)]
    Keychain(#[from] KeyError),

    /// A read-only store has no database path it may copy.
    #[error("a read-only store has no database file to back up")]
    NoBackupSource,

    /// The database failed `PRAGMA integrity_check`.
    #[error("the database failed its integrity check: {result}")]
    BackupUnhealthy {
        /// The first row returned by `PRAGMA integrity_check`.
        result: String,
    },

    /// A backup was asked to write over the database it is reading.
    #[error("a backup cannot replace the live database")]
    BackupTargetIsLive,

    /// A backup destination cannot be resolved to a real folder.
    #[error("the backup destination could not be resolved")]
    BackupInvalidTarget,

    /// A write in the WAL prevented the checkpoint that makes a backup
    /// consistent.
    #[error("the database is busy; try the backup again")]
    BackupBusy,

    /// A stored value was not in the format this version of Tally expects.
    #[error("column {column} contains a value this version cannot read")]
    Corrupt {
        /// Name of the column whose value could not be decoded.
        column: &'static str,
    },

    /// A task's section does not exist or belongs to a different project.
    #[error("a task's section does not belong to its project")]
    SectionProjectMismatch,

    /// A block is not a half-open interval ending by the end of the day.
    #[error("A block must start before it ends and finish by midnight. Adjust its times.")]
    InvalidBlockTime,

    /// A block on the same date shares a minute with another block.
    #[error("Blocks on the same day cannot overlap. Move or shorten one.")]
    BlockOverlap,

    /// A block still holds planned tasks and cannot be deleted.
    #[error("This block has planned tasks. Unplan them, then delete the block.")]
    BlockNotEmpty,

    /// A task has a planned order but no block.
    #[error("a planned order requires a block")]
    BlockOrderRequiresBlock,

    /// A plan assigns two tasks to one slot, or lists a block's slots out of
    /// order.
    #[error("a plan assigns two tasks to the same block slot")]
    BlockOrderConflict,

    /// A write targeted a row that does not exist.
    #[error("no row with id {id} exists")]
    NotFound {
        /// Identifier that was looked up.
        id: String,
    },

    /// A name that must be unique is already taken by another row.
    #[error("a {entity} with that name already exists")]
    DuplicateName {
        /// Entity kind, such as `"project"`, `"section"`, or `"person"`.
        entity: &'static str,
    },
}
