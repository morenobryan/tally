//! Encrypted vault backups: the private folder, timestamped names, and the
//! one notice each outcome posts.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use crate::i18n::{t, tf};

/// Resolves `~/Library/Application Support/Tally/Backups`, creating it private.
///
/// # Errors
///
/// Returns the notice text when there is no home folder or the folder cannot
/// be created.
pub fn backups_directory() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| t("Tally could not find your home folder").to_owned())?;
    let directory = tally_platform::backup_directory(Path::new(&home));
    ensure_private_directory(&directory)
        .map_err(|error| tf("Could not create {}. {}", &[&directory.display(), &error]))?;
    Ok(directory)
}

/// Creates `directory` if needed and makes it readable only by this user.
pub(crate) fn ensure_private_directory(directory: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(directory)?;
    std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))
}

/// Builds `tally-YYYYMMDD-HHMMSS.db` from local wall-clock time.
fn backup_stem(now: jiff::civil::DateTime) -> String {
    format!(
        "tally-{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        now.month(),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// Returns the first free backup path for `now`, adding `-1`, `-2`, and so on
/// when the timestamped name is already taken.
pub(crate) fn next_backup_path(directory: &Path, now: jiff::civil::DateTime) -> PathBuf {
    let stem = backup_stem(now);
    let mut suffix = 0_u32;
    loop {
        let name = if suffix == 0 {
            format!("{stem}.db")
        } else {
            format!("{stem}-{suffix}.db")
        };
        let candidate = directory.join(name);
        if !candidate.exists() {
            return candidate;
        }
        suffix += 1;
    }
}

/// Removes leftover `tally-*.db.tmp` files from an interrupted backup.
///
/// Only Tally's timestamped temp names are swept; unrelated files are left
/// alone and a failure to remove one is ignored.
pub(crate) fn sweep_stale_backup_temps(directory: &Path) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with("tally-") && name.ends_with(".db.tmp") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The one notice both backup outcomes post.
pub fn backup_notice(result: Result<PathBuf, String>) -> String {
    match result {
        Ok(path) => tf("Backed up to {}", &[&path.display()]),
        Err(error) => tf(
            "Could not back up: {}. Check the folder and try again.",
            &[&error],
        ),
    }
}
