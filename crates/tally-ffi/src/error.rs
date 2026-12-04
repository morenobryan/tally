//! The one error type that crosses the FFI boundary.

/// Why a bridge call failed. Swift sees this as a throwing `SpikeError` enum
/// whose cases carry a human-readable `message`.
///
/// Every exported fallible function returns this instead of panicking, so a
/// failure is always an ordinary Swift `throw`.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SpikeError {
    /// The spike directory or database could not be found, created, opened,
    /// or locked.
    #[error("spike vault: {message}")]
    Vault {
        /// What went wrong, for display.
        message: String,
    },
    /// Fixture data could not be generated or written.
    #[error("seeding: {message}")]
    Seed {
        /// What went wrong, for display.
        message: String,
    },
    /// The store opened but the controller could not be built from it.
    #[error("loading: {message}")]
    Load {
        /// What went wrong, for display.
        message: String,
    },
    /// The controller refused capture text. The message is the app's
    /// wording ("could not capture the task: …").
    #[error("{message}")]
    Capture {
        /// What went wrong, for display.
        message: String,
    },
}

impl SpikeError {
    pub(crate) fn vault(error: impl std::fmt::Display) -> Self {
        Self::Vault {
            message: error.to_string(),
        }
    }

    pub(crate) fn seed(error: impl std::fmt::Display) -> Self {
        Self::Seed {
            message: error.to_string(),
        }
    }

    pub(crate) fn load(error: impl std::fmt::Display) -> Self {
        Self::Load {
            message: error.to_string(),
        }
    }

    pub(crate) fn capture(error: impl std::fmt::Display) -> Self {
        Self::Capture {
            message: error.to_string(),
        }
    }
}
