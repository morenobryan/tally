use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventType};

/// Reads the repeat flag of the key down `AppKit` is currently dispatching.
///
/// Call only from a key-down callback. GPUI's macOS `doCommandBySelector`
/// fallback (used for non-printing keys such as Return) loses this flag.
#[must_use]
pub fn native_key_is_repeat() -> bool {
    MainThreadMarker::new().is_some_and(|thread| {
        NSApplication::sharedApplication(thread)
            .currentEvent()
            .is_some_and(|event| event.r#type() == NSEventType::KeyDown && event.isARepeat())
    })
}
