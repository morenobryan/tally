//! Global capture hotkey: parsing the spec, registering it, and the
//! Accessibility permission check.
//!
//! Registration uses Carbon's `RegisterEventHotKey` through
//! [`global_hotkey`]. Carbon hotkeys do not need the Accessibility
//! permission; only event taps (media keys, synthetic input) do. The
//! Accessibility helpers below are kept for future features, not as a
//! precondition for the capture hotkey.

use std::fmt;
use std::io;

use global_hotkey::hotkey::{Code, HotKey, Modifiers as GlobalModifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

/// The default capture hotkey, spelled the way [`HotkeySpec::parse`] reads it.
pub const DEFAULT_CAPTURE_HOTKEY: &str = "alt+space";

/// One modifier key, or a set of them, independent of any GUI toolkit.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers(u8);

impl Modifiers {
    /// `Option` on macOS.
    pub const ALT: Self = Self(0b0001);
    /// `Command` on macOS.
    pub const CMD: Self = Self(0b0010);
    /// `Control`.
    pub const CTRL: Self = Self(0b0100);
    /// `Shift`.
    pub const SHIFT: Self = Self(0b1000);

    /// Returns no modifiers.
    #[must_use]
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Returns whether every modifier in `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns whether no modifiers are in this set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        self.union(other)
    }
}

impl std::ops::BitOrAssign for Modifiers {
    fn bitor_assign(&mut self, other: Self) {
        *self = self.union(other);
    }
}

impl fmt::Debug for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut names = Vec::new();
        for (modifier, name) in [
            (Self::ALT, "alt"),
            (Self::CMD, "cmd"),
            (Self::CTRL, "ctrl"),
            (Self::SHIFT, "shift"),
        ] {
            if self.contains(modifier) {
                names.push(name);
            }
        }
        f.write_str(&names.join("+"))
    }
}

/// The non-modifier key of a capture hotkey.
///
/// v0 only needs `Space`; adding keys is one match arm in [`KeyCode::parse`]
/// and one in [`KeyCode::to_global`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCode {
    /// The space bar.
    Space,
}

impl KeyCode {
    fn parse(token: &str) -> Option<Self> {
        match token.to_ascii_lowercase().as_str() {
            "space" => Some(Self::Space),
            _ => None,
        }
    }

    const fn to_global(self) -> Code {
        match self {
            Self::Space => Code::Space,
        }
    }
}

/// A parsed global hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeySpec {
    /// Modifiers that must be held.
    pub modifiers: Modifiers,
    /// Key that must be pressed.
    pub key: KeyCode,
}

impl HotkeySpec {
    /// Parses a spec such as `"alt+space"`.
    ///
    /// Modifiers may appear in any order before the single key name, and are
    /// matched case-insensitively: `alt`/`option`, `cmd`/`command`, `ctrl`/
    /// `control`, and `shift`. At least one modifier is required.
    ///
    /// # Errors
    ///
    /// Returns [`HotkeyError::UnknownToken`] for a modifier or key this build
    /// does not know, [`HotkeyError::UnexpectedToken`] when a key is not the
    /// last token, [`HotkeyError::EmptySpec`] for an empty string or an empty
    /// `+` segment, and [`HotkeyError::MissingKey`] when no key name follows
    /// the modifiers.
    pub fn parse(spec: &str) -> Result<Self, HotkeyError> {
        if spec.trim().is_empty() {
            return Err(HotkeyError::EmptySpec);
        }

        let mut modifiers = Modifiers::empty();
        let mut key = None;
        for raw in spec.split('+') {
            let token = raw.trim();
            if token.is_empty() {
                return Err(HotkeyError::EmptySpec);
            }
            if key.is_some() {
                // A second key, or a modifier after the key, is malformed.
                return Err(HotkeyError::UnexpectedToken(token.to_owned()));
            }
            match token.to_ascii_lowercase().as_str() {
                "alt" | "option" => modifiers |= Modifiers::ALT,
                "cmd" | "command" => modifiers |= Modifiers::CMD,
                "ctrl" | "control" => modifiers |= Modifiers::CTRL,
                "shift" => modifiers |= Modifiers::SHIFT,
                _ => match KeyCode::parse(token) {
                    Some(parsed) => key = Some(parsed),
                    None => return Err(HotkeyError::UnknownToken(token.to_owned())),
                },
            }
        }

        if modifiers.is_empty() {
            return Err(HotkeyError::MissingModifier);
        }
        let key = key.ok_or(HotkeyError::MissingKey)?;
        Ok(Self { modifiers, key })
    }
}

/// Why a hotkey could not be parsed or registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    /// The spec was empty or contained an empty `+` segment.
    EmptySpec,
    /// A token was neither a known modifier nor a key this build supports.
    UnknownToken(String),
    /// A key was followed by another token, or the key was not last.
    UnexpectedToken(String),
    /// The spec named no key.
    MissingKey,
    /// The spec named no modifier.
    MissingModifier,
    /// The operating system refused to register the hotkey.
    Register(String),
}

impl fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptySpec => f.write_str("the hotkey is empty"),
            Self::UnknownToken(token) => write!(f, "unknown hotkey name: {token}"),
            Self::UnexpectedToken(token) => {
                write!(f, "unexpected token after the hotkey key: {token}")
            }
            Self::MissingKey => f.write_str("the hotkey names no key"),
            Self::MissingModifier => f.write_str("the hotkey needs at least one modifier"),
            Self::Register(message) => write!(f, "could not register the hotkey: {message}"),
        }
    }
}

impl std::error::Error for HotkeyError {}

/// Keeps a registered hotkey alive for as long as it is held.
///
/// Dropping the handle unregisters the hotkey. The listener thread waits on
/// the process-wide event channel and ends with the process; v0 registers one
/// hotkey, so there is nothing else competing for events.
pub struct HotkeyHandle {
    _manager: GlobalHotKeyManager,
}

impl fmt::Debug for HotkeyHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HotkeyHandle").finish_non_exhaustive()
    }
}

/// Registers `spec` and calls `on_press` from a background thread whenever it
/// is pressed.
///
/// Must be called on the main thread: `global-hotkey` installs its Carbon
/// handler on the application's main event target, and macOS requires the
/// application event loop to be running on that thread.
///
/// # Errors
///
/// Returns [`HotkeyError::Register`] when the OS rejects the combination
/// (commonly because another app already owns it) or the listener thread
/// cannot start. The caller may continue without a hotkey.
pub fn register(
    spec: HotkeySpec,
    on_press: impl Fn() + Send + 'static,
) -> Result<HotkeyHandle, HotkeyError> {
    let manager =
        GlobalHotKeyManager::new().map_err(|error| HotkeyError::Register(error.to_string()))?;
    let hotkey = HotKey::new(
        Some(to_global_modifiers(spec.modifiers)),
        spec.key.to_global(),
    );
    manager
        .register(hotkey)
        .map_err(|error| HotkeyError::Register(error.to_string()))?;

    let id = hotkey.id();
    std::thread::Builder::new()
        .name("tally-hotkey".to_owned())
        .spawn(move || {
            let receiver = GlobalHotKeyEvent::receiver();
            while let Ok(event) = receiver.recv() {
                if event.id() == id && event.state() == HotKeyState::Pressed {
                    on_press();
                }
            }
        })
        .map_err(|error| {
            HotkeyError::Register(format!("could not start the hotkey thread: {error}"))
        })?;

    Ok(HotkeyHandle { _manager: manager })
}

const fn to_global_modifiers(modifiers: Modifiers) -> GlobalModifiers {
    let mut bits = GlobalModifiers::empty();
    if modifiers.contains(Modifiers::ALT) {
        bits = bits.union(GlobalModifiers::ALT);
    }
    if modifiers.contains(Modifiers::CMD) {
        bits = bits.union(GlobalModifiers::META);
    }
    if modifiers.contains(Modifiers::CTRL) {
        bits = bits.union(GlobalModifiers::CONTROL);
    }
    if modifiers.contains(Modifiers::SHIFT) {
        bits = bits.union(GlobalModifiers::SHIFT);
    }
    bits
}

/// Returns whether Tally is a trusted Accessibility client.
///
/// Carbon hotkey registration does not need this; keep it for features that
/// use event taps or synthetic input.
#[must_use]
pub fn is_accessibility_trusted() -> bool {
    macos_accessibility_client::accessibility::application_is_trusted()
}

/// Opens System Settings at Privacy & Security → Accessibility.
///
/// # Errors
///
/// Returns the error from launching `open` (for example when it is missing).
pub fn open_accessibility_settings() -> io::Result<()> {
    let status = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "System Settings exited with {status}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_spec_parses_default() {
        let spec = HotkeySpec::parse("alt+space").unwrap();
        assert_eq!(
            spec,
            HotkeySpec {
                modifiers: Modifiers::ALT,
                key: KeyCode::Space
            }
        );
        assert!(HotkeySpec::parse("alt+nonsense").is_err());
    }

    #[test]
    fn hotkey_spec_accepts_aliases_and_is_case_insensitive() {
        let option = HotkeySpec::parse("OPTION+Space").unwrap();
        let alt = HotkeySpec::parse("alt+space").unwrap();
        assert_eq!(option, alt);

        let command = HotkeySpec::parse("Command+space").unwrap();
        let cmd = HotkeySpec::parse("cmd+space").unwrap();
        assert_eq!(command, cmd);
        assert_eq!(cmd.modifiers, Modifiers::CMD);

        let mixed = HotkeySpec::parse("ctrl+shift+space").unwrap();
        assert_eq!(mixed.modifiers, Modifiers::CTRL | Modifiers::SHIFT);
    }

    #[test]
    fn hotkey_spec_rejects_unknown_and_malformed_specs() {
        for spec in [
            "",
            "space",
            "alt",
            "alt+",
            "alt++space",
            "alt+space+space",
            "alt+space+shift",
            "hyper+space",
            "alt+enter",
        ] {
            assert!(
                HotkeySpec::parse(spec).is_err(),
                "{spec:?} should not parse"
            );
        }
    }

    #[test]
    fn the_default_capture_hotkey_is_alt_space() {
        let spec = HotkeySpec::parse(DEFAULT_CAPTURE_HOTKEY).unwrap();
        assert_eq!(
            spec,
            HotkeySpec {
                modifiers: Modifiers::ALT,
                key: KeyCode::Space
            }
        );
    }
}
