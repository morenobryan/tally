//! The frontmost application, so the capture overlay can hand focus back.
//!
//! The overlay has to activate Tally for macOS input methods to compose.
//! Before doing that it records the frontmost application; closing the overlay
//! asks macOS to activate that application again. `objc2-app-kit` exposes
//! these methods as safe calls, so no `unsafe` is needed (and the workspace
//! forbids it).

use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol as _;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

/// A snapshot of the application that was frontmost before capture took focus.
#[derive(Debug, Clone)]
pub struct FrontmostApp {
    app: Retained<NSRunningApplication>,
}

impl FrontmostApp {
    /// Returns the application that currently owns the menu bar.
    ///
    /// `None` is a normal result (for example during loginwindow transitions);
    /// callers simply do not restore focus then.
    #[must_use]
    pub fn current() -> Option<Self> {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .map(|app| Self { app })
    }

    /// Whether this snapshot names the running Tally process itself.
    #[must_use]
    pub fn is_current_process(&self) -> bool {
        self.app
            .isEqual(Some(&NSRunningApplication::currentApplication()))
    }

    /// Asks macOS to activate this application again.
    ///
    /// Returns whether the activation request was accepted. The application
    /// may have quit in the meantime, in which case this is `false`.
    #[must_use]
    pub fn activate(&self) -> bool {
        self.app
            .activateWithOptions(NSApplicationActivationOptions(0))
    }
}
