//! The window-scheme preference and its one-word file on disk.
//!
//! The preference is chrome, not data: it lives beside the vault as plain
//! text, a missing or unreadable file means "follow the system", and a failed
//! write still applies the choice to the running session.

use std::path::{Path, PathBuf};

use crate::i18n::t;

/// Which scheme the person asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    /// Follow the system appearance.
    #[default]
    System,
    /// Always paper.
    Light,
    /// Always lamp.
    Dark,
}

impl ThemeMode {
    /// The menu label for this mode, in the interface language.
    pub fn label(self) -> &'static str {
        match self {
            Self::System => t("Follow System"),
            Self::Light => t("Light"),
            Self::Dark => t("Dark"),
        }
    }

    /// The stored spelling. Stable: it is written to disk.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Parses a stored preference; anything else means "follow the system".
    pub fn parse(stored: &str) -> Self {
        match stored.trim() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// Resolves `~/Library/Application Support/Tally/appearance`, Tally's one-word
/// preference for the window scheme, or `None` without a home folder.
pub fn appearance_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(tally_platform::support_directory(Path::new(&home)).join("appearance"))
}

/// Reads the stored appearance at `path`, treating anything unreadable (or no
/// path at all) as "follow the system". A missing file must never keep the app
/// from starting.
pub fn load_theme_mode(path: Option<&Path>) -> ThemeMode {
    path.and_then(|path| std::fs::read_to_string(path).ok())
        .map_or(ThemeMode::System, |stored| ThemeMode::parse(&stored))
}

/// Writes the appearance preference to `path`. Failure is not fatal: the
/// choice still applies to this session. With no path nothing is written.
pub fn save_theme_mode(path: Option<&Path>, mode: ThemeMode) {
    let Some(path) = path else {
        return;
    };
    if let Err(error) = std::fs::write(path, mode.as_str()) {
        eprintln!("tally: could not save the appearance preference: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::{ThemeMode, load_theme_mode, save_theme_mode};

    #[test]
    fn stored_modes_round_trip() {
        for mode in [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark] {
            assert_eq!(ThemeMode::parse(mode.as_str()), mode);
        }
        assert_eq!(ThemeMode::parse("sepia"), ThemeMode::System);
        assert_eq!(ThemeMode::parse(""), ThemeMode::System);
    }

    #[test]
    fn the_preference_file_round_trips_and_falls_back_to_system() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appearance");
        assert_eq!(load_theme_mode(Some(&path)), ThemeMode::System);
        assert_eq!(load_theme_mode(None), ThemeMode::System);

        save_theme_mode(Some(&path), ThemeMode::Dark);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "dark");
        assert_eq!(load_theme_mode(Some(&path)), ThemeMode::Dark);

        std::fs::write(&path, " light\n").unwrap();
        assert_eq!(load_theme_mode(Some(&path)), ThemeMode::Light);

        // An unwritable location is reported, not fatal.
        save_theme_mode(
            Some(&dir.path().join("missing/appearance")),
            ThemeMode::Light,
        );
        save_theme_mode(None, ThemeMode::Light);
    }
}
