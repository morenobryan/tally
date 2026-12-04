// Gallery entry for the details modal, on MockDetailsBackend.
//
//   TALLY_GALLERY=details swift run TallyGallery
//   TALLY_GALLERY_DETAILS_TASK=draft|blank|done   which task opens (default draft)
//   TALLY_GALLERY_DETAILS_PEOPLE=none             no people, to see the refusal
//   TALLY_DETAILS_SCRIPT=…                        drive it; see DetailsGalleryScript

import SwiftUI

enum DetailsGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(DetailsGalleryView())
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
        let id = ProcessInfo.processInfo.environment["TALLY_GALLERY_DETAILS_TASK"] ?? "draft"
        _backend = State(initialValue: backend)
        _editor = State(initialValue: DetailsEditor(backend: backend, taskID: id))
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
