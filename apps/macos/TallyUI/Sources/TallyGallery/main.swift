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

    var body: some Scene {
        Window("Tally Gallery", id: "gallery") {
            Gallery.view(named: ProcessInfo.processInfo.environment["TALLY_GALLERY"] ?? "shell")
                .frame(minWidth: 760, minHeight: 560)
                .onAppear { NSApplication.shared.activate(ignoringOtherApps: true) }
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 1040, height: 720)
        .commands { ShellCommands() }
    }
}
