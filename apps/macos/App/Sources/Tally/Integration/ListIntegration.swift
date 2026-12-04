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
// `TallyCore.refreshCount`, which every screen can observe to reload;
// `.clearAppNotice` drops the shell notice. After any core refresh the model
// reloads and takes the shell notice as its `appNotice`. Everything is then
// forwarded to `onIntent`: the host handles `openDetails`, `toggleTriage`,
// `toggleShortcuts`, `openSectionEditor`, `requestArchive`, `renameProject`
// and `changeIcon`.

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
        model.appNotice = core.shell.notice
        model.onIntent = { [weak core] intent in
            guard let core else { return }
            switch intent {
            case .dataChanged:
                core.dataChanged()
            case .clearAppNotice:
                // Most list calls already drop it in Rust; this keeps the
                // published shell snapshot honest without a refresh per key.
                if core.shell.notice != nil {
                    core.session.shellClearNotice()
                    core.refresh()
                }
            default:
                break
            }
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

    private static let devScheme: ColorScheme? = switch ProcessInfo.processInfo.environment["TALLY_DEV_APPEARANCE"] {
    case "light": .light
    case "dark": .dark
    default: nil
    }

    var body: some View {
        TaskListScreen(model: model)
            // Development autopilot (TALLY_LIST_KEYS); inert otherwise.
            .onAppear {
                ListDevPilot.start(model: model, projectID: { [core] in
                    core.shell.sidebar.lazy.compactMap { item -> String? in
                        if case let .project(id) = item.kind { return id }
                        return nil
                    }.first ?? ""
                })
            }
            // Development screenshots: TALLY_DEV_APPEARANCE=light|dark. The
            // root applies the real theme preference.
            .preferredColorScheme(Self.devScheme)
            .onChange(of: core.refreshCount) { _, _ in
                model.reload()
                if model.appNotice != core.shell.notice { model.appNotice = core.shell.notice }
            }
    }
}
