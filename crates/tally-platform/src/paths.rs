//! Locations Tally keeps its data in.

use std::path::{Path, PathBuf};

/// Returns `~/Library/Application Support/Tally`, the folder holding the vault
/// and its SQLite sidecars.
#[must_use]
pub fn support_directory(home: &Path) -> PathBuf {
    home.join("Library")
        .join("Application Support")
        .join("Tally")
}

/// Returns `~/Library/Application Support/Tally/tally.db`.
#[must_use]
pub fn vault_path(home: &Path) -> PathBuf {
    support_directory(home).join("tally.db")
}

/// Returns `~/Library/Application Support/Tally/Backups`, the folder holding
/// timestamped encrypted copies.
#[must_use]
pub fn backup_directory(home: &Path) -> PathBuf {
    support_directory(home).join("Backups")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{backup_directory, support_directory, vault_path};

    #[test]
    fn vault_lives_in_application_support() {
        let home = Path::new("/Users/example");
        assert_eq!(
            support_directory(home),
            Path::new("/Users/example/Library/Application Support/Tally")
        );
        assert_eq!(
            vault_path(home),
            Path::new("/Users/example/Library/Application Support/Tally/tally.db")
        );
    }

    #[test]
    fn backups_live_beside_the_vault() {
        let home = Path::new("/Users/example");
        assert_eq!(
            backup_directory(home),
            Path::new("/Users/example/Library/Application Support/Tally/Backups")
        );
    }
}
