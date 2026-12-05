//! The errors that cross the FFI boundary.

/// Why the session could not open.
///
/// Swift sees a throwing `StartupError` enum whose one case carries the three
/// texts of
/// [`tally_shell::error::StartupError`]; the app shows `message` and
/// `recovery`, and prints `diagnostic` (English) to stderr.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum StartupError {
    /// The vault could not be opened.
    #[error("{message}")]
    Failed {
        /// What went wrong, in one sentence, in the interface language.
        message: String,
        /// What the person can do about it, in the interface language.
        recovery: String,
        /// The English message and recovery, for stderr and bug reports.
        diagnostic: String,
    },
}

impl StartupError {
    /// Builds an error from a message and recovery, with an identical
    /// diagnostic. Used for dev-vault failures, which are English only.
    pub(crate) fn plain(message: impl Into<String>, recovery: impl Into<String>) -> Self {
        Self::from(tally_shell::error::StartupError::new(message, recovery))
    }
}

impl From<tally_shell::error::StartupError> for StartupError {
    fn from(error: tally_shell::error::StartupError) -> Self {
        Self::Failed {
            message: error.message,
            recovery: error.recovery,
            diagnostic: error.diagnostic,
        }
    }
}

/// A refusal from a call that changes data, such as capture text the
/// controller rejects. `message` is the app's localized wording ("could not
/// capture the task: …"), ready for a notice banner.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum BridgeError {
    /// The shell refused the request.
    #[error("{message}")]
    Refused {
        /// The localized notice text.
        message: String,
    },
}

impl BridgeError {
    pub(crate) fn refused(message: impl Into<String>) -> Self {
        Self::Refused {
            message: message.into(),
        }
    }
}

/// A failure preparing the development vault (seeding, creating the
/// directory). Internal: it reaches Swift as a [`StartupError`].
#[derive(Debug, thiserror::Error)]
pub enum DevError {
    /// The directory or database could not be found, created, opened or
    /// locked.
    #[error("dev vault: {0}")]
    Vault(String),
    /// Fixture data could not be generated or written.
    #[error("seeding: {0}")]
    Seed(String),
}

impl DevError {
    pub(crate) fn vault(error: impl std::fmt::Display) -> Self {
        Self::Vault(error.to_string())
    }

    pub(crate) fn seed(error: impl std::fmt::Display) -> Self {
        Self::Seed(error.to_string())
    }
}

impl From<DevError> for StartupError {
    fn from(error: DevError) -> Self {
        Self::plain(
            error.to_string(),
            "Check TALLY_DEV_VAULT_DIR, or point it at a new empty folder.",
        )
    }
}
