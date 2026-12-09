// Gallery entry for the details modal, on MockDetailsBackend.
//
//   TALLY_GALLERY=details swift run TallyGallery
//   TALLY_GALLERY_DETAILS_TASK=draft|blank|done|chore  which task opens (default draft);
//                                                  chore repeats every 3 days into 15:00 Admin
//   TALLY_GALLERY_DETAILS_PEOPLE=none             no people, to see the refusal
//   TALLY_GALLERY_DETAILS_STATE=longtitle         the long task's title, idle: wraps to two lines
//   TALLY_GALLERY_DETAILS_STATE=discard           an unreadable date and one esc: the discard warning
//   TALLY_GALLERY_DETAILS_STATE=error             an invalid date typed and saved: the inline error
//   TALLY_GALLERY_DETAILS_STATE=repeat            Repeat focused, with its preview and the Block field
//   TALLY_GALLERY_DETAILS_STATE=badrepeat         Repeat holding text that is not a rule: the red line
//   TALLY_DETAILS_SCRIPT=…                        drive it; see DetailsGalleryScript

@testable import TallyUI
import SwiftUI

enum DetailsGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(DetailsGalleryView())
    }

    /// Details with the keyboard reference open above it, the way the app
    /// stacks them (⌘/ pressed from Details).
    @MainActor
    static func makeWithSheet() -> AnyView {
        let shell = ShellModel(backend: MockShellBackend())
        shell.shortcutsOpen = true
        ShellRegistry.shared.register(shell)
        return AnyView(ZStack {
            DetailsGalleryView()
            ShortcutSheetLayer()
        })
    }

    /// The editor for a gallery state: `error` has a date that cannot be read
    /// typed in and saved, so the refusal shows inline under the fields.
    @MainActor
    static func makeEditor(state: String, task: String = "draft", backend: MockDetailsBackend? = nil) -> DetailsEditor? {
        let backend = backend ?? MockDetailsBackend(today: DetailsDate(year: 2026, month: 12, day: 4))
        guard let editor = DetailsEditor(backend: backend, taskID: task) else { return nil }
        if state == "longtitle" {
            // Focus off the title, so it is drawn idle (wrapped, not edited).
            editor.focusField(.notes, clearError: true)
        }
        if state == "discard" {
            // An unreadable date and one esc: the footer warns the next esc discards.
            editor.setText(.due, "next blursday")
            editor.dismiss()
        }
        if state == "error" {
            editor.setText(.due, "next blursday")
            editor.save()
        }
        if state == "repeat" {
            if editor.repeatText.isEmpty { editor.setText(.repeat, "every mon thu") }
            editor.focusField(.repeat)
        }
        if state == "badrepeat" {
            editor.setText(.repeat, "every blue moon")
            editor.focusField(.repeat)
        }
        return editor
    }
}

/// A stand-in list behind the modal, the way the list screen hosts it.
struct DetailsGalleryView: View {
    @State private var backend: MockDetailsBackend
    @State private var editor: DetailsEditor?
    @State private var lastResult = ""

    init() {
        let backend = MockDetailsBackend(today: DetailsDate(year: 2026, month: 12, day: 4))
        if ProcessInfo.processInfo.environment["TALLY_GALLERY_DETAILS_PEOPLE"] == "none" {
            backend.persons = []
        }
        let env = ProcessInfo.processInfo.environment
        let id = env["TALLY_GALLERY_DETAILS_TASK"] ?? "draft"
        _backend = State(initialValue: backend)
        _editor = State(initialValue: DetailsGallery.makeEditor(state: env["TALLY_GALLERY_DETAILS_STATE"] ?? "", task: id, backend: backend))
    }

    var body: some View {
        ZStack {
            PaperInk.background.ignoresSafeArea()
            VStack(alignment: .leading, spacing: 0) {
                Text(L("Inbox"))
                    .font(TallyType.screenTitle)
                    .padding(.bottom, 16)
                ForEach(backend.tasks.values.sorted { $0.id > $1.id }, id: \.id) { task in
                    HStack {
                        Circle().strokeBorder(PaperInk.priority(task.priority), lineWidth: 1.5).frame(width: 14, height: 14)
                        Text(DetailsInline.attributed(backend.parseTitle(task.title), look: DetailsTextLook(size: 14)))
                        Spacer()
                        Text(task.state.label).font(TallyType.meta).foregroundStyle(PaperInk.muted)
                    }
                    .frame(height: PaperInk.rowHeight)
                    .contentShape(Rectangle())
                    .onTapGesture(count: 2) { editor = DetailsEditor(backend: backend, taskID: task.id) }
                }
                Text(lastResult)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
                    .padding(.top, 16)
                Spacer()
            }
            .foregroundStyle(PaperInk.text)
            .padding(PaperInk.gutter * 2)
            if let editor {
                DetailsOverlay(editor: editor, openLink: { url in
                    lastResult = "Would open \(url.absoluteString)"
                }) { outcome in
                    lastResult = "\(outcome) · dispatched: \(backend.dispatched.joined(separator: ", "))"
                    self.editor = nil
                }
            }
        }
        .task { await DetailsGalleryScript.runIfRequested(editor: { editor }) }
    }
}
