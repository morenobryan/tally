// AppKit lifecycle. A SwiftPM executable runs without an app bundle, so macOS
// starts it as a background-only process: no Dock icon, no menu bar, never
// frontmost, and keys keep going to the terminal that launched it. Making it a
// regular app and activating it explicitly fixes that.

import AppKit

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        LaunchTimer.note("willFinishLaunching")
        NSApp.setActivationPolicy(.regular)
        // Always open at the default size and position, not a restored frame.
        UserDefaults.standard.set(false, forKey: "NSQuitAlwaysKeepsWindows")
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        LaunchTimer.note("didFinishLaunching")
        KeyLatency.shared.install()
        Activation.bringToFront()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationWillTerminate(_ notification: Notification) {
        KeyLatency.shared.finalReport("on quit")
    }
}

@MainActor
enum Activation {
    /// Makes this process the active app, even when launched from a terminal.
    ///
    /// macOS 14's cooperative `activate()` only succeeds if the active app (the
    /// terminal) yields, which it does not, so this falls back to
    /// `activateIgnoringOtherApps:`. That selector is deprecated but still the
    /// only way to take focus from a terminal; it is called through the
    /// runtime so the build stays warning-free.
    /// Activates, then retries every 250 ms for up to 3 s: macOS 14+ may refuse
    /// activation while the user is busy in another app.
    static func bringToFront(window: NSWindow? = nil, attempt: Int = 0) {
        activateOnce()
        window?.makeKeyAndOrderFront(nil)
        guard window != nil else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
            guard let window, !window.isKeyWindow else { return }
            if attempt >= 12 {
                Trace.log("activation: refused by the system; the window is not key (click it to type)")
                return
            }
            bringToFront(window: window, attempt: attempt + 1)
        }
    }

    private static func activateOnce() {
        NSApp.activate()
        if NSApp.isActive { return }
        let selector = NSSelectorFromString("activateIgnoringOtherApps:")
        guard NSApp.responds(to: selector) else { return }
        typealias Activate = @convention(c) (AnyObject, Selector, Bool) -> Void
        let method = unsafeBitCast(NSApp.method(for: selector), to: Activate.self)
        method(NSApp, selector, true)
    }
}
