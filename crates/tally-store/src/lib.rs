#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Persistence for Tally: an encrypted `SQLCipher` database, numbered schema
//! migrations, and the key that unlocks both.
//!
//! The database is the user's only copy of their tasks. Every failure path
//! here is deliberate: a wrong key is reported as such, a missing key never
//! causes a silent reset, and a schema from the future is refused instead of
//! being written over.

pub mod day_repo;
pub mod db;
pub mod error;
pub mod event_repo;
pub mod folder_repo;
pub mod held_repo;
pub mod key;
mod migrations;
pub mod person_repo;
pub mod project_repo;
pub mod settings_repo;
pub mod task_repo;
pub mod undo_repo;
mod vault;

pub use db::{ensure_schema, open, open_readonly};
pub use error::StoreError;
pub use key::{KeyError, KeyProvider, StaticKeyProvider, resolve_key};
pub use task_repo::TaskStore;
pub use vault::VaultLock;
