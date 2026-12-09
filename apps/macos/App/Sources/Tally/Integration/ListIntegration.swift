// Wires the List screen (TallyUI) to the Rust bridge.
//
// For the root (Shell) to host the list:
//
//     let model = ListIntegration.model(core: core)   // one per core, kept
//     ListIntegration.onIntent = { intent in … }      // host intents, below
//     ListIntegration.makeScreen(core: core)          // the column
//
// Model hooks the root uses (all on `TaskListScreenModel`):
// - `chooseFilter(_:)`: a sidebar filter row was clicked (folders and other
//   screens go through the shell as before).
// - `row.taskDropDestination(target, model: model)` on Inbox and project
//   sidebar rows (nil for the others); `model.draggingTaskID != nil` while a
//   row is dragged, to dim the sidebar.
// - `ProjectContextMenu(project:model:)` on sidebar project rows.
// - `flushCompletions()` before undo, redo, quit and every mode switch;
//   `closeDelegatePicker()` on a mode switch.
// - `editingText`: search, composer or picker owns the keyboard, so undo and
//   redo must stand aside.
// - `focus = nil` when a modal (details, management) takes the keyboard,
//   `focus = .list` to give it back.
//
// Handled here: `.dataChanged` re-reads the core (sidebar counts) and bumps
// `TallyCore.revision`, which every screen can observe to reload;
// `.clearAppNotice` drops the shell notice. After any core refresh the model
// reloads and takes the shell notice as its `appNotice`. Everything is then
// forwarded to `onIntent`: the host handles `openDetails`, `toggleTriage`,
// `toggleShortcuts`, `openSectionEditor`, `requestArchive`, `renameProject`
// and `changeIcon`.

import AppKit
import SwiftUI
import TallyFFI
import TallyUI

@MainActor
enum ListIntegration {
    /// Host intents (details, triage, shortcuts, management). Set by the root.
    static var onIntent: (TaskListIntent) -> Void = { _ in }

    private static var models: [ObjectIdentifier: TaskListScreenModel] = [:]

    /// The list model for this core, created once.
    static func model(core: TallyCore) -> TaskListScreenModel {
        let key = ObjectIdentifier(core)
        if let model = models[key] { return model }
        let model = TaskListScreenModel(backend: ListBackendAdapter(list: core.list))
        model.nowStrip = NowStrip(core.shell.nowStrip)
        model.appNotice = core.shell.notice
        model.appNoticeStyle = NoticeStyle(core.shell.noticeKind)
        // The root routes list intents (details, triage, shortcuts,
        // management, data changed, notice) through `core.handle`.
        core.registerList(model)
        model.onIntent = { [weak core] intent in
            guard let core else { return }
            // Most list calls already drop the notice in Rust; skip a refresh
            // per key when there is nothing to clear.
            if case .clearAppNotice = intent, core.shell.notice == nil { return }
            core.handle(intent)
            onIntent(intent)
        }
        models[key] = model
        return model
    }

    static func makeScreen(core: TallyCore) -> AnyView {
        AnyView(ListScreenHost(core: core, model: model(core: core)))
    }
}

/// The list column, reloading whenever the core re-reads Rust.
private struct ListScreenHost: View {
    let core: TallyCore
    let model: TaskListScreenModel

    /// TALLY_DEV_APPEARANCE=light|dark, for development screenshots.
    private static let devAppearance: NSAppearance? = switch ProcessInfo.processInfo.environment["TALLY_DEV_APPEARANCE"] {
    case "light": NSAppearance(named: .aqua)
    case "dark": NSAppearance(named: .darkAqua)
    default: nil
    }

    var body: some View {
        TaskListScreen(model: model)
            // Development autopilot (TALLY_LIST_KEYS); inert otherwise.
            .onAppear {
                // The core does not read the list while another screen shows
                // (`TallyCore.dataChanged`): catch up on coming back.
                syncWithCore()
                // Development screenshots only. Not `preferredColorScheme`:
                // even with nil it took the window's appearance from the
                // shell, so a saved Light or Dark choice was lost at launch.
                // AppKit: the app-wide appearance leaves the window's own alone.
                if let appearance = Self.devAppearance { NSApplication.shared.appearance = appearance }
                ListDevPilot.start(model: model, projectID: { [core] in
                    core.shell.sidebar.lazy.compactMap { item -> String? in
                        if case let .project(id) = item.kind { return id }
                        return nil
                    }.first ?? ""
                }, perform: { [core] action in
                    switch action {
                    case "list": core.show(.list)
                    case "day": core.show(.day)
                    case "focus": core.show(.focus)
                    case "waiting": core.show(.waiting)
                    case "triage": core.toggleTriage()
                    case "today": core.chooseSidebar(.today)
                    case "inbox": core.chooseSidebar(.inbox)
                    case "all": core.chooseSidebar(.all)
                    case "undo": core.undo()
                    case "redo": core.redo()
                    default: AppLaunch.log("list-pilot: unknown action \(action)")
                    }
                })
            }
            .onChange(of: core.revision) { _, _ in syncWithCore() }
    }

    /// Re-reads the list and takes the shell's strip and notice.
    private func syncWithCore() {
        model.reload()
        let strip = NowStrip(core.shell.nowStrip)
        if model.nowStrip != strip { model.nowStrip = strip }
        if model.appNotice != core.shell.notice { model.appNotice = core.shell.notice }
        // The kind travels with the text, so a drop confirmation stays info.
        let style = NoticeStyle(core.shell.noticeKind)
        if model.appNoticeStyle != style { model.appNoticeStyle = style }
    }
}
