// Runs one screen against its mock backend, for development and screenshots.
//
//   TALLY_GALLERY=list swift run TallyGallery
//   TALLY_GALLERY_APPEARANCE=dark|light   force an appearance
//   TALLY_GALLERY_LANG=pt-BR TALLY_GALLERY_STRINGS=<json>   translate with a
//       {"English": "Portuguese"} map (the Rust catalogue, exported for a capture)
//
// Owned by the lead. Each screen agent owns its Screens/<Name>/<Name>Gallery.swift.

import AppKit
import SwiftUI
import TallyUI
import TallyUIMocks

@main
struct TallyGalleryApp: App {
    init() {
        TallyFonts.register()
        Self.installStrings()
        NSApplication.shared.setActivationPolicy(.regular)
        switch ProcessInfo.processInfo.environment["TALLY_GALLERY_APPEARANCE"] {
        case "dark": NSApplication.shared.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApplication.shared.appearance = NSAppearance(named: .aqua)
        default: break
        }
    }

    /// Installs a translation map for pt-BR captures; the gallery has no Rust core to ask.
    private static func installStrings() {
        let env = ProcessInfo.processInfo.environment
        guard let lang = env["TALLY_GALLERY_LANG"], let path = env["TALLY_GALLERY_STRINGS"],
              let data = FileManager.default.contents(atPath: path),
              let map = try? JSONDecoder().decode([String: String].self, from: data) else { return }
        Localization.languageTag = { lang }
        Localization.translator = { map[$0] ?? $0 }
        // Portuguese treats 0 and 1 as singular; a one-form key keeps its singular as "(singular)".
        Localization.pluralizer = { count, one, other in
            let singular = count <= 1
            let key = singular && one == other && map[one + " (singular)"] != nil ? one + " (singular)" : (singular ? one : other)
            return map[key] ?? key
        }
    }

    /// Built once: SwiftUI re-runs `body` when activation changes, and
    /// rebuilding would silently swap the screen's model mid-run.
    @MainActor private static let content = Gallery.view(
        named: ProcessInfo.processInfo.environment["TALLY_GALLERY"] ?? "shell"
    )

    /// TALLY_GALLERY_SIZE=760x560 opens at that size (the window minimum).
    private static var windowSize: CGSize {
        let parts = (ProcessInfo.processInfo.environment["TALLY_GALLERY_SIZE"] ?? "").split(separator: "x").compactMap { Double($0) }
        return parts.count == 2 ? CGSize(width: parts[0], height: parts[1]) : CGSize(width: 1040, height: 720)
    }

    var body: some Scene {
        Window("Tally Gallery", id: "gallery") {
            Self.content
                .frame(minWidth: 760, minHeight: 560)
                .onAppear {
                    // A restored window frame wins over `defaultSize`: when a size
                    // was asked for, set the content size outright (screenshots).
                    if ProcessInfo.processInfo.environment["TALLY_GALLERY_SIZE"] != nil {
                        DispatchQueue.main.async { NSApplication.shared.windows.first?.setContentSize(Self.windowSize) }
                    }
                    // TALLY_GALLERY_QUIET=1 (screenshots) never takes focus, so
                    // nothing the person types elsewhere lands in the frame.
                    if ProcessInfo.processInfo.environment["TALLY_GALLERY_QUIET"] != "1" {
                        NSApplication.shared.activate(ignoringOtherApps: true)
                    }
                }
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: Self.windowSize.width, height: Self.windowSize.height)
        .commands { ShellCommands() }
    }
}
