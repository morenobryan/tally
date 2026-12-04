// AppKit: the SwiftUI lifecycle has no terminate hook and no way to make a
// bare `swift run` executable a regular, frontmost app. The delegate does
// both: activation for development runs, and closing the vault on quit.

import AppKit

final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        // A SwiftPM executable outside a bundle starts as a background
        // process: no Dock icon, no menu bar, keys go to the terminal.
        NSApp.setActivationPolicy(.regular)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func applicationWillTerminate(_ notification: Notification) {
        MainActor.assumeIsolated {
            guard let core = AppLaunch.core else { return }
            core.closeForQuit()
            AppLaunch.log("vault closed")
        }
    }
}
