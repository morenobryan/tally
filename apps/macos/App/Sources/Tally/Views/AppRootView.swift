// The main window's content: TallyUI's ShellView over the real backend, each
// mode's screen from its Integration, and the details / management overlay
// above everything.
//
// Dev hook: TALLY_DEV_SCREEN=<mode> (list, day, focus, waiting,
// triage) opens the window on that screen inside the real shell;
// add TALLY_DEV_SCREEN_ALONE=1 to show the screen alone, without the shell.

import SwiftUI
import TallyUI

struct AppRootView: View {
    let core: TallyCore
    let shell: ShellAdapter

    var body: some View {
        let environment = ProcessInfo.processInfo.environment
        if environment["TALLY_DEV_SCREEN_ALONE"] == "1",
           let name = environment["TALLY_DEV_SCREEN"], let mode = AppMode(rawValue: name) {
            core.screen(for: mode)
                .background(PaperInk.background)
        } else {
            ZStack {
                ShellView(
                    backend: shell,
                    content: { mode in core.screen(for: mode) },
                    projectMenu: { id in projectMenu(id) },
                    folderMenu: { id in folderMenu(id) }
                )
                .environment(\.shortcutSheetHostedByApp, true)
                if core.overlay != nil, let view = core.overlayView {
                    view
                }
                // The keyboard reference is topmost, so ⌘/ shows it above Details.
                ShortcutSheetLayer()
            }
        }
    }

    /// The sidebar's right-click menu for a folder: opens the management
    /// panel on the folders tab with the chosen action under way.
    private func folderMenu(_ id: String) -> AnyView {
        AnyView(FolderContextMenu(folder: id) { action, folder in
            core.openManagement(entry: .folder(folder, action))
        })
    }

    /// The sidebar's right-click menu for a project: the list's project menu,
    /// once the list screen registered its model.
    private func projectMenu(_ id: String) -> AnyView {
        guard let model = core.listModel,
              let item = core.shell.sidebar.first(where: { $0.kind == .project(id: id) })
        else { return AnyView(EmptyView()) }
        let header = TaskList.ProjectHeader(id: id, name: item.label, color: item.color, icon: item.icon)
        return AnyView(ProjectContextMenu(project: header, model: model))
    }
}
