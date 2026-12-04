//! Startup failures and their localized messages.

use std::fmt;
use std::path::Path;

use tally_store::StoreError;

/// A failure that prevents the task list from opening.
#[derive(Debug, Clone)]
pub struct StartupError {
    /// What went wrong, in one sentence.
    pub message: String,
    /// What the person can do about it.
    pub recovery: String,
    /// The English message and recovery, for stderr and bug reports.
    pub diagnostic: String,
}

impl StartupError {
    /// Builds an error whose diagnostic is the message and recovery joined.
    pub fn new(message: impl Into<String>, recovery: impl Into<String>) -> Self {
        let message = message.into();
        let recovery = recovery.into();
        Self {
            diagnostic: format!("{message}\n{recovery}"),
            message,
            recovery,
        }
    }

    /// Describes a store failure in the interface language, keeping an
    /// English diagnostic for stderr.
    pub fn from_store(error: &StoreError) -> Self {
        Self::from_store_in(crate::i18n::lang(), error)
    }

    /// Like [`from_store`](Self::from_store), in `language`.
    pub fn from_store_in(language: crate::i18n::Lang, error: &StoreError) -> Self {
        let mut result = Self::format_store_in(language, error);
        result.diagnostic = Self::format_store_in(crate::i18n::Lang::En, error).diagnostic;
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one flat arm per StoreError variant keeps the match exhaustive and easy to audit"
    )]
    fn format_store_in(language: crate::i18n::Lang, error: &StoreError) -> Self {
        match error {
            StoreError::AlreadyRunning => Self::new(
                crate::i18n::t_in(language, "Tally is already running for this database."),
                crate::i18n::t_in(
                    language,
                    "Switch to the running copy of Tally, or quit it with Command-Q before launching another copy. Do not delete the vault lock file.",
                ),
            ),
            StoreError::KeyMissing => Self::new(
                crate::i18n::t_in(
                    language,
                    "The task database exists, but its key is missing from your keychain.",
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the db-key keychain item (service dev.tally) from a backup. If you restored tally.db from a backup, restore its keychain item too. Tally will not create a new database over existing data.",
                ),
            ),
            StoreError::DanglingKey => Self::new(
                crate::i18n::t_in(
                    language,
                    "A database key exists, but the database file is missing.",
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the matching encrypted database from a backup. If you are certain the first launch was interrupted and no tasks were ever saved, quit Tally and remove the orphaned db-key item (service dev.tally) to retry first setup. Tally will not quietly replace missing data.",
                ),
            ),
            StoreError::BadKey => Self::new(
                crate::i18n::t_in(
                    language,
                    "The database key does not unlock the task database.",
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the matching keychain item from a backup. If you no longer have it, the encrypted data cannot be recovered.",
                ),
            ),
            StoreError::SchemaTooNew { found, supported } => Self::new(
                crate::i18n::tf_in(
                    language,
                    "The database was written by a newer Tally (schema {}; this build supports {}).",
                    &[found, supported],
                ),
                crate::i18n::t_in(
                    language,
                    "Update Tally to a version that understands this database, or restore an older database backup. Do not let an older build write to it.",
                ),
            ),
            StoreError::NotAVault => Self::new(
                crate::i18n::tf_in(
                    language,
                    "Tally found a file that is not a Tally vault: {}.",
                    &[error],
                ),
                crate::i18n::t_in(
                    language,
                    "Move the file aside and relaunch Tally to create a new vault.",
                ),
            ),
            StoreError::SchemaTooOld { .. } => Self::new(
                crate::i18n::tf_in(language, "Tally could not open its database: {}.", &[error]),
                crate::i18n::t_in(language, "Relaunch Tally to finish updating the database."),
            ),
            StoreError::NotEncrypted => Self::new(
                crate::i18n::t_in(language, "This copy of Tally cannot encrypt its database."),
                crate::i18n::t_in(
                    language,
                    "Install a Tally build that links SQLCipher. Tally refuses to store tasks in plaintext.",
                ),
            ),
            StoreError::PlaintextDatabase => Self::new(
                crate::i18n::t_in(
                    language,
                    "Tally found a plaintext SQLite database where its encrypted vault belongs.",
                ),
                crate::i18n::t_in(
                    language,
                    "Move the plaintext file aside and restore the encrypted vault and its matching key from a backup, or relaunch Tally to create a new vault.",
                ),
            ),
            StoreError::NoBackupSource
            | StoreError::BackupTargetIsLive
            | StoreError::BackupInvalidTarget
            | StoreError::BackupBusy
            | StoreError::BackupUnhealthy { .. } => Self::backup_error(language, error),
            StoreError::Corrupt { column } => Self::new(
                crate::i18n::tf_in(
                    language,
                    "A task row contains a value this version cannot read ({}).",
                    &[column],
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the database from a backup. If the problem persists, report it with the column name above.",
                ),
            ),
            StoreError::Keychain(_) => Self::new(
                crate::i18n::tf_in(
                    language,
                    "Tally could not read its database key from the keychain: {}",
                    &[error],
                ),
                crate::i18n::t_in(
                    language,
                    "Unlock your login keychain, allow Tally to use the db-key item (service dev.tally), and relaunch Tally.",
                ),
            ),
            StoreError::Io(_) | StoreError::Sqlite(_) => Self::new(
                crate::i18n::tf_in(language, "Tally could not open its database: {}", &[error]),
                crate::i18n::t_in(
                    language,
                    "Check that ~/Library/Application Support/Tally is readable and writable, then relaunch Tally.",
                ),
            ),
            StoreError::NotFound { .. } => Self::new(
                crate::i18n::tf_in(language, "Tally could not read its database: {}", &[error]),
                crate::i18n::t_in(
                    language,
                    "Restore the database from a backup and relaunch Tally.",
                ),
            ),
            StoreError::DuplicateName { entity } => Self::new(
                match *entity {
                    "folder" => crate::i18n::t_in(
                        language,
                        "Tally could not save the folder: that name is already in use.",
                    )
                    .to_owned(),
                    "person" => crate::i18n::t_in(
                        language,
                        "Tally could not save the person: that name is already in use.",
                    )
                    .to_owned(),
                    "project" => crate::i18n::t_in(
                        language,
                        "Tally could not save the project: that name is already in use.",
                    )
                    .to_owned(),
                    "section" => crate::i18n::t_in(
                        language,
                        "Tally could not save the section: that name is already in use.",
                    )
                    .to_owned(),
                    other => {
                        format!("Tally could not save the {other}: that name is already in use.")
                    }
                },
                crate::i18n::t_in(language, "Choose a different name and try again."),
            ),
            StoreError::SectionProjectMismatch => Self::new(
                crate::i18n::tf_in(language, "Tally could not save a task: {}.", &[error]),
                crate::i18n::t_in(
                    language,
                    "Reload Tally and choose a section inside the task's project. If the problem persists, restore the database from a backup.",
                ),
            ),
            StoreError::InvalidBlockTime
            | StoreError::BlockOverlap
            | StoreError::BlockNotEmpty
            | StoreError::BlockOrderRequiresBlock
            | StoreError::BlockOrderConflict => Self::new(
                crate::i18n::tf_in(language, "Tally could not read its day plan: {}.", &[error]),
                crate::i18n::t_in(
                    language,
                    "Reload Tally. If the problem persists, restore the database from a backup.",
                ),
            ),
        }
    }
}

impl StartupError {
    /// Describes a backup refusal truthfully; these are menu-time errors that
    /// only reach the startup window in unusual reopens.
    fn backup_error(language: crate::i18n::Lang, error: &StoreError) -> Self {
        match error {
            StoreError::NoBackupSource => Self::new(
                crate::i18n::t_in(
                    language,
                    "This Tally session opened the vault read-only, so it cannot back it up.",
                ),
                crate::i18n::t_in(
                    language,
                    "Quit and relaunch Tally to open the vault for writing, then try the backup again.",
                ),
            ),
            StoreError::BackupTargetIsLive => Self::new(
                crate::i18n::t_in(
                    language,
                    "A backup was asked to overwrite the live database or one of its files.",
                ),
                crate::i18n::t_in(language, "Choose a different backup folder and try again."),
            ),
            StoreError::BackupInvalidTarget => Self::new(
                crate::i18n::t_in(
                    language,
                    "The backup destination could not be resolved to a regular file.",
                ),
                crate::i18n::t_in(language, "Choose a different backup folder and try again."),
            ),
            StoreError::BackupBusy => Self::new(
                crate::i18n::t_in(language, "The database was busy, so Tally did not copy it."),
                crate::i18n::t_in(
                    language,
                    "Try the backup again once any reader, such as the MCP server, or writer has finished.",
                ),
            ),
            StoreError::BackupUnhealthy { .. } => Self::new(
                crate::i18n::tf_in(
                    language,
                    "Tally refused to back up the vault: {}.",
                    &[error],
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the database from an earlier backup instead of continuing with a damaged vault.",
                ),
            ),
            other => Self::new(
                crate::i18n::tf_in(language, "Tally could not run a backup: {}.", &[other]),
                crate::i18n::t_in(language, "Try Tally → Back Up Vault again."),
            ),
        }
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

pub(crate) fn database_home_error(language: crate::i18n::Lang) -> StartupError {
    let format = |language| {
        StartupError::new(
            crate::i18n::t_in(language, "Tally could not find your home folder."),
            crate::i18n::t_in(
                language,
                "Set the HOME environment variable and relaunch Tally.",
            ),
        )
    };
    let mut result = format(language);
    result.diagnostic = format(crate::i18n::Lang::En).diagnostic;
    result
}

pub(crate) fn database_directory_error(
    language: crate::i18n::Lang,
    directory: &Path,
    error: &std::io::Error,
) -> StartupError {
    let format = |language| {
        StartupError::new(
            crate::i18n::tf_in(
                language,
                "Tally could not create {}: {}",
                &[&directory.display(), error],
            ),
            crate::i18n::t_in(
                language,
                "Check that your home folder is writable and has room for the database.",
            ),
        )
    };
    let mut result = format(language);
    result.diagnostic = format(crate::i18n::Lang::En).diagnostic;
    result
}

/// Returns the English diagnostic and the localized notice for a template
/// materialisation failure.
pub fn template_failure_in(
    language: crate::i18n::Lang,
    error: &tally_core::DomainError,
) -> (String, String) {
    (
        format!("could not create today's template blocks: {error}"),
        crate::i18n::tf_in(
            language,
            "could not create today's template blocks: {}",
            &[&crate::i18n::localized_error_in(language, error)],
        ),
    )
}
