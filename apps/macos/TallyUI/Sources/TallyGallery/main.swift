// Runs one screen against its mock backend, for development and screenshots.
//
//   TALLY_GALLERY=list swift run TallyGallery
//   TALLY_GALLERY_APPEARANCE=dark|light   force an appearance
//
// Owned by the lead. Each screen agent owns its Screens/<Name>/<Name>Gallery.swift.

import AppKit
import SwiftUI
import TallyUI

@main
struct TallyGalleryApp: App {
    init() {
        TallyFonts.register()
        NSApplication.shared.setActivationPolicy(.regular)
        switch ProcessInfo.processInfo.environment["TALLY_GALLERY_APPEARANCE"] {
        case "dark": NSApplication.shared.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApplication.shared.appearance = NSAppearance(named: .aqua)
        default: break
        }
    }

    /// Built once: SwiftUI re-runs `body` when activation changes, and
    /// rebuilding would silently swap the screen's model mid-run.
    @MainActor private static let content = Gallery.view(
        named: ProcessInfo.processInfo.environment["TALLY_GALLERY"] ?? "shell"
    )

    var body: some Scene {
        Window("Tally Gallery", id: "gallery") {
            Self.content
                .frame(minWidth: 760, minHeight: 560)
                .onAppear {
                    // TALLY_GALLERY_QUIET=1 (screenshots) never takes focus, so
                    // nothing the person types elsewhere lands in the frame.
                    if ProcessInfo.processInfo.environment["TALLY_GALLERY_QUIET"] != "1" {
                        NSApplication.shared.activate(ignoringOtherApps: true)
                    }
                }
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 1040, height: 720)
        .commands { ShellCommands() }
    }
}
