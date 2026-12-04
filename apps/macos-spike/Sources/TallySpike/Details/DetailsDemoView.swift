// A standalone screen for trying the details modal with mock data. The app
// shows it when TALLY_SPIKE_DEMO=details (the hook lives in App/).
//
// Env:
//   TALLY_SPIKE_APPEARANCE=light|dark   force an appearance
//   TALLY_DETAILS_KEYS=appkit|swiftui   key delivery (see DetailsKeyRouting)
//   TALLY_DETAILS_SCRIPT=…              drive it (see DetailsScript)

import AppKit
import CoreText
import SwiftUI

public struct DetailsDemoView: View {
    @State private var backend: MockDetailsBackend
    @State private var editor: DetailsEditor?
    @State private var lastResult = ""

    public init() {
        Self.registerFonts()
        Self.applyAppearance()
        let backend = MockDetailsBackend()
        _backend = State(initialValue: backend)
        _editor = State(initialValue: DetailsEditor(backend: backend, draft: MockDetailsBackend.sampleDraft(today: backend.today)))
    }

    public var body: some View {
        ZStack {
            PaperInk.background.ignoresSafeArea()
            VStack(spacing: 12) {
                Text("Details modal demo").font(.custom(PaperInk.serif, size: 22))
                Text(lastResult).font(.custom(PaperInk.sans, size: 12)).foregroundStyle(PaperInk.muted)
                Button("Open details") { open() }
            }
            .foregroundStyle(PaperInk.text)
            if let editor, !editor.closed {
                DetailsOverlay(editor: editor)
            }
        }
        .frame(minWidth: 760, idealWidth: 1040, minHeight: 560, idealHeight: 720)
        .onChange(of: editor?.closed) { _, closed in
            guard closed == true, let editor else { return }
            lastResult = editor.saved ? "Saved: \(describe(editor.draft))" : "Closed without saving"
        }
        .task { await DetailsScript.runIfRequested(editor: { editor }) }
    }

    private func open() {
        let draft = backend.saved.last ?? MockDetailsBackend.sampleDraft(today: backend.today)
        editor = DetailsEditor(backend: backend, draft: draft)
    }

    private func describe(_ d: DetailsDraft) -> String {
        "\(d.title) · due \(d.due) · P\(d.priority) · \(d.projectID ?? "-")/\(d.sectionID ?? "-") · \(d.personID ?? "-")"
    }

    /// Registers the bundled faces. Harmless if the app shell already did.
    static func registerFonts() {
        guard let urls = Bundle.module.urls(forResourcesWithExtension: "ttf", subdirectory: "Fonts") else { return }
        CTFontManagerRegisterFontURLs(urls as CFArray, .process, true, nil)
    }

    static func applyAppearance() {
        switch ProcessInfo.processInfo.environment["TALLY_SPIKE_APPEARANCE"] {
        case "dark": NSApp?.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApp?.appearance = NSAppearance(named: .aqua)
        default: break
        }
    }
}
