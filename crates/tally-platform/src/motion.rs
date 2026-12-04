//! The system's Reduce Motion preference.
//!
//! `objc2-app-kit` exposes the workspace accessibility flags as safe calls,
//! so no `unsafe` is needed (and the workspace forbids it).

use objc2_app_kit::NSWorkspace;

/// Whether the person turned on Reduce Motion in System Settings.
///
/// Animations that only decorate a change should be skipped when this is
/// `true`. The flag is read on each call, so a change in System Settings
/// applies to the next animation without a relaunch.
#[must_use]
pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}
