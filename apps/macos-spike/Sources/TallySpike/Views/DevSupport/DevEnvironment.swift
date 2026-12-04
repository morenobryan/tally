// DEV ONLY. Environment switches for developing and measuring the views
// without touching App/ (owned by the app-shell agent).
//
//   TALLY_SPIKE_DEV_ROWS=N           use PreviewBackend with N tasks instead of
//                                    the app's backend
//   TALLY_SPIKE_DEV_APPEARANCE=dark  force dark (or `light`) via NSApp.appearance
//   TALLY_SPIKE_DEV_LIST=hosted|lazy draw rows as SwiftUI views in the table, or
//                                    use a LazyVStack (for comparison only)
//   TALLY_SPIKE_DEV_TIMING=1         print input-to-idle and frame timings
//   TALLY_SPIKE_DEV_KEYS=1           log each list command the keyboard runs
//   TALLY_SPIKE_DEV_AUTOPILOT=…      drive the window with synthesized events;
//                                    see DevProbe.swift for the script syntax
//
// When any dev switch is set, the fonts are registered and the window gets a
// transparent title bar here too, so screenshots look right before the app
// shell lands; both are idempotent next to the shell's own setup.

import AppKit
import CoreText
import SwiftUI

@MainActor
enum DevEnvironment {
    private static let env = ProcessInfo.processInfo.environment

    static let rowCount: Int? = env["TALLY_SPIKE_DEV_ROWS"].flatMap(Int.init)
    /// How the list draws its rows. `table` (the default) is the NSTableView
    /// with AppKit-layer cells; `hosted` is the same table with SwiftUI rows in
    /// NSHostingView cells; `lazy` is a SwiftUI LazyVStack.
    enum ListMode: String { case table, hosted, lazy }

    static let listMode = env["TALLY_SPIKE_DEV_LIST"].flatMap(ListMode.init) ?? .table
    static var useLazyList: Bool { listMode == .lazy }
    static let timing = env["TALLY_SPIKE_DEV_TIMING"] == "1"
    static let autopilot = env["TALLY_SPIKE_DEV_AUTOPILOT"]
    static let logKeys = env["TALLY_SPIKE_DEV_KEYS"] == "1"
    static let appearance = env["TALLY_SPIKE_DEV_APPEARANCE"]

    static var isActive: Bool {
        rowCount != nil || listMode != .table || timing || autopilot != nil || appearance != nil
    }

    /// The dev backend, created once, when TALLY_SPIKE_DEV_ROWS is set.
    static let backend: (any TallyBackend)? = {
        guard let rowCount else { return nil }
        let start = Date()
        let backend = PreviewBackend(count: rowCount)
        log(String(format: "preview backend: %d rows built in %.1f ms", rowCount, Date().timeIntervalSince(start) * 1000))
        return backend
    }()

    /// Runs once, when the root view first appears.
    static func prepare() {
        guard isActive else { return }
        registerFonts()
        switch appearance {
        case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApp.appearance = NSAppearance(named: .aqua)
        default: break
        }
    }

    /// Gives the window the shell's chrome, for dev runs only.
    static func configure(window: NSWindow) {
        guard isActive else { return }
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.styleMask.insert(.fullSizeContentView)
        window.isMovableByWindowBackground = false
        if window.frame.width < 1000 {
            window.setContentSize(NSSize(width: 1040, height: 720))
            window.center()
        }
        DevProbe.start(window: window)
    }

    private static var fontsRegistered = false

    private static func registerFonts() {
        guard !fontsRegistered else { return }
        fontsRegistered = true
        guard NSFont(name: PaperInk.sans, size: 12) == nil,
              let folder = Bundle.module.url(forResource: "Fonts", withExtension: nil),
              let urls = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
        else { return }
        let fonts = urls.filter { $0.pathExtension == "ttf" } as CFArray
        CTFontManagerRegisterFontURLs(fonts, .process, true, nil)
    }

    static func log(_ message: String) {
        FileHandle.standardError.write(Data("[dev] \(message)\n".utf8))
    }
}

/// Hands the hosting NSWindow to a callback once the view is in a window.
struct WindowReader: NSViewRepresentable {
    let onWindow: (NSWindow) -> Void

    func makeNSView(context: Context) -> NSView { Probe(onWindow: onWindow) }
    func updateNSView(_ nsView: NSView, context: Context) {}

    private final class Probe: NSView {
        let onWindow: (NSWindow) -> Void
        private var reported = false

        init(onWindow: @escaping (NSWindow) -> Void) {
            self.onWindow = onWindow
            super.init(frame: .zero)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("not used") }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window, !reported else { return }
            reported = true
            let callback = onWindow
            DispatchQueue.main.async { callback(window) }
        }
    }
}
