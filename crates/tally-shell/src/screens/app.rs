//! Window-level preferences the app keeps beside the vault (wave 3, owned by
//! the App integration agent): the sidebar width.
//!
//! Moved from the former Rust UI's `task_list.rs` (`parse_sidebar_width`,
//! `sidebar_width_path`, `load_sidebar_width`, `save_sidebar_width`). The file
//! sits next to the appearance preference, so the real app keeps using
//! `~/Library/Application Support/Tally/sidebar-width` (the file earlier builds used)
//! and a dev session keeps it inside its dev folder.

use std::path::{Path, PathBuf};

use crate::Shell;

/// The sidebar width when nothing (valid) is stored, in points.
pub const SIDEBAR_WIDTH: f32 = 208.0;
/// The narrowest sidebar a drag or a stored value can produce.
pub const SIDEBAR_MIN: f32 = 150.0;
/// The widest sidebar a drag or a stored value can produce.
pub const SIDEBAR_MAX: f32 = 440.0;
/// The preference file's name, beside `appearance`.
pub const SIDEBAR_WIDTH_FILE: &str = "sidebar-width";

/// A stored width, clamped to [`SIDEBAR_MIN`]..=[`SIDEBAR_MAX`]; anything
/// unreadable (or not finite) falls back to [`SIDEBAR_WIDTH`].
pub fn parse_sidebar_width(value: &str) -> f32 {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|width| width.is_finite())
        .map_or(SIDEBAR_WIDTH, |width| width.clamp(SIDEBAR_MIN, SIDEBAR_MAX))
}

/// The sidebar-width file in the folder holding the appearance file.
pub fn sidebar_width_path(appearance: Option<&Path>) -> Option<PathBuf> {
    appearance?
        .parent()
        .map(|folder| folder.join(SIDEBAR_WIDTH_FILE))
}

/// Reads the width stored at `path`, or [`SIDEBAR_WIDTH`].
pub fn load_sidebar_width(path: Option<&Path>) -> f32 {
    path.and_then(|path| std::fs::read_to_string(path).ok())
        .map_or(SIDEBAR_WIDTH, |value| parse_sidebar_width(&value))
}

/// Writes `width` (one decimal) to `path`. Failure is not fatal: the width
/// simply is not remembered.
pub fn save_sidebar_width(path: Option<&Path>, width: f32) {
    let Some(path) = path else {
        return;
    };
    if let Err(error) = std::fs::write(path, format!("{width:.1}")) {
        eprintln!("tally: could not save sidebar width: {error}");
    }
}

impl Shell {
    /// The remembered sidebar width, parsed and clamped.
    pub fn sidebar_width(&self) -> f32 {
        load_sidebar_width(sidebar_width_path(self.appearance_path.as_deref()).as_deref())
    }

    /// Remembers the sidebar width after a resize. With no preference folder
    /// (tests) nothing is written.
    pub fn save_sidebar_width(&self, width: f32) {
        let width = if width.is_finite() {
            width.clamp(SIDEBAR_MIN, SIDEBAR_MAX)
        } else {
            SIDEBAR_WIDTH
        };
        save_sidebar_width(
            sidebar_width_path(self.appearance_path.as_deref()).as_deref(),
            width,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_width_is_bounded_and_invalid_preferences_fall_back() {
        assert_eq!(parse_sidebar_width(" 320.5 "), 320.5);
        assert_eq!(parse_sidebar_width("NaN"), SIDEBAR_WIDTH);
        assert_eq!(parse_sidebar_width("inf"), SIDEBAR_WIDTH);
        assert_eq!(parse_sidebar_width("bad"), SIDEBAR_WIDTH);
        assert_eq!(parse_sidebar_width("999"), SIDEBAR_MAX);
        assert_eq!(parse_sidebar_width("10"), SIDEBAR_MIN);
    }

    #[test]
    fn the_file_sits_beside_the_appearance_preference() {
        let appearance = Path::new("/tmp/tally-dev/appearance");
        assert_eq!(
            sidebar_width_path(Some(appearance)),
            Some(PathBuf::from("/tmp/tally-dev/sidebar-width"))
        );
        assert_eq!(sidebar_width_path(None), None);
    }

    #[test]
    fn a_saved_width_loads_back_and_a_missing_file_is_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SIDEBAR_WIDTH_FILE);
        assert_eq!(load_sidebar_width(Some(&path)), SIDEBAR_WIDTH);
        save_sidebar_width(Some(&path), 260.25);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "260.2");
        assert_eq!(load_sidebar_width(Some(&path)), 260.2);
        assert_eq!(load_sidebar_width(None), SIDEBAR_WIDTH);
    }
}
