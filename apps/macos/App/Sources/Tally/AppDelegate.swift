// AppKit: the SwiftUI lifecycle has no terminate hook, no dock-click reopen
// hook and no way to make a bare `swift run` executable a regular, frontmost
// app. The delegate does all three: activation for development runs,
// reopening the main window, and closing the vault on quit.

import AppKit

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        // A SwiftPM executable outside a bundle starts as a background
        // process: no Dock icon, no menu bar, keys go to the terminal.
        NSApp.setActivationPolicy(.regular)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate()
        MainActor.assumeIsolated { DockBadge.reapply() }
    }

    /// Tally keeps running with no window (Show List or a dock click reopens
    /// it), except on the startup error screen, which has nothing to reopen.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        MainActor.assumeIsolated { AppLaunch.app == nil }
    }

    /// A dock click shows the existing window, or reopens a closed one.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        MainActor.assumeIsolated {
            if !flag { AppLaunch.showMainWindow() }
        }
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        MainActor.assumeIsolated {
            guard let core = AppLaunch.core else { return }
            core.closeForQuit()
            AppLaunch.log("vault closed")
        }
    }
}
