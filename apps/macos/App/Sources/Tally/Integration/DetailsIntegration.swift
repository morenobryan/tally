// Wires the details modal (TallyUI) to the Rust bridge. Owned by the Details
// integration agent (wave 3).
//
// The window root hosts it: when the list raises `openDetails(id)`, call
// `makeOverlay` once, keep the returned view in a ZStack over the whole
// window, and drop it in `onClose`. While it is shown, list keys and
// undo/redo stand aside (the modal's fields hold the first responder).
//
// After a save or a delegation Rust has already rebuilt the list rows and
// Waiting and dropped the list notice; the overlay then calls
// `core.refresh()` (the app's "data changed": every snapshot is re-read, so
// the list, Waiting and the sidebar counts follow) before `onClose`.

import AppKit
import SwiftUI
import TallyUI

@MainActor
enum DetailsIntegration {
    /// The modal for `taskID`, or nil when the task no longer exists.
    /// Opening drops the app notice.
    static func makeOverlay(core: TallyCore, taskID: String, onClose: @escaping @MainActor () -> Void) -> AnyView? {
        let adapter = DetailsAdapter(session: core.session)
        guard let task = adapter.open(id: taskID) else { return nil }
        let editor = DetailsEditor(backend: adapter, task: task)
        return AnyView(DetailsHost(editor: editor) { outcome in
            switch outcome {
            case .saved, .delegated: core.refresh()
            case .discarded:
                if let notice = editor.notice { core.postNotice(notice.text) }
            case .closed: break
            }
            onClose()
        })
    }

    // MARK: Dev only

    /// TALLY_DEV_DETAILS=first (or a task ULID): a stand-in screen that opens
    /// the modal on the list's first task over the real backend, so the
    /// wiring can be checked before the window root hosts it. Debug builds
    /// only; TALLY_DETAILS_SCRIPT drives it (see DetailsGalleryScript).
    static func devScreen(core: TallyCore) -> AnyView? {
        #if DEBUG
        guard let which = ProcessInfo.processInfo.environment["TALLY_DEV_DETAILS"] else { return nil }
        return AnyView(DetailsDevScreen(core: core, which: which))
        #else
        return nil
        #endif
    }
}

/// Keeps one editor for the overlay's lifetime, however often the root
/// re-evaluates its body.
private struct DetailsHost: View {
    @State private var editor: DetailsEditor
    let onClose: (DetailsOutcome) -> Void

    init(editor: DetailsEditor, onClose: @escaping (DetailsOutcome) -> Void) {
        _editor = State(initialValue: editor)
        self.onClose = onClose
    }

    var body: some View {
        DetailsOverlay(editor: editor, openLink: { NSWorkspace.shared.open($0) }, onClose: onClose)
    }
}

#if DEBUG
/// The dev stand-in: the list's row titles behind the modal.
private struct DetailsDevScreen: View {
    let core: TallyCore
    let which: String
    @State private var overlay: AnyView?
    @State private var editor: DetailsEditor?
    @State private var last = ""

    var body: some View {
        ZStack {
            PaperInk.background.ignoresSafeArea()
            VStack(alignment: .leading, spacing: 4) {
                Text(L("All tasks")).font(TallyType.screenTitle).padding(.bottom, 12)
                ForEach(core.list.rows.prefix(14), id: \.id) { row in
                    Text(row.title).font(.custom(PaperInk.sans, size: 13))
                        .frame(height: PaperInk.rowHeight)
                        .contentShape(Rectangle())
                        .onTapGesture(count: 2) { open(row.id) }
                }
                Text(last).font(TallyType.meta).foregroundStyle(PaperInk.muted)
                Spacer()
            }
            .foregroundStyle(PaperInk.text)
            .padding(PaperInk.gutter * 2)
            .frame(maxWidth: .infinity, alignment: .leading)
            if let overlay { overlay }
        }
        .task {
            // TALLY_DEV_APPEARANCE=light|dark, for screenshots in both.
            switch ProcessInfo.processInfo.environment["TALLY_DEV_APPEARANCE"] {
            case "light": NSApp.appearance = NSAppearance(named: .aqua)
            case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
            default: break
            }
            open(which == "first" ? core.list.rows.first?.id ?? "" : which)
            await DetailsGalleryScript.runIfRequested { editor }
        }
    }

    private func open(_ id: String) {
        // The script reads the editor; build it the way makeOverlay does.
        let adapter = DetailsAdapter(session: core.session)
        guard let task = adapter.open(id: id) else {
            last = "no task \(id)"
            return
        }
        let editor = DetailsEditor(backend: adapter, task: task)
        self.editor = editor
        overlay = AnyView(DetailsOverlay(editor: editor) { outcome in
            if outcome != .closed { core.refresh() }
            last = "closed: \(outcome)"
            FileHandle.standardError.write(Data("details: closed \(outcome)\n".utf8))
            overlay = nil
            self.editor = nil
        })
    }
}
#endif
