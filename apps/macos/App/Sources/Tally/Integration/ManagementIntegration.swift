// Wires the management modal (TallyUI) to the Rust bridge. Owned by the
// Management integration agent (wave 3).
//
// Hosting (for the window root):
// - Sidebar "+ Project" / "+ Folder" / "People": show
//   `makeOverlay(core:tab:onClose:)` above the whole window content.
// - Project menu / project header: `makeOverlay(core:entry:onClose:)` with
//   `.section(project:)`, `.rename(project:)`, `.archive(project:)` or
//   `.icon(.project(id))`; a section header icon uses `.icon(.section(id))`.
// - Project menu colour row: `setProjectColor(core:project:color:)` (no
//   overlay); draw it with TallyUI's `ManagementProjectColourRow`.
// - `onClose` fires once the panel, the confirmation and the picker have all
//   closed (esc, a create, an archive, a cancel); drop the overlay then.
//
// Data changes: the overlay calls `core.refresh()` after every edit and every
// key outcome. The list side effects already ran in Rust
// (`Shell::finish_management`): a created project became the list filter,
// archiving the filtered project returned the list to All, and the sidebar
// and rows were rebuilt. So the root needs nothing more than that refresh;
// pass `onAction` only to react in the UI (for example scroll the list to
// its selection after `.created(.project)`).
//
// Mode switches: `Shell::show_*` (Day, Focus, Waiting)
// and `toggle_triage` already close the panel in Rust; the root should also
// drop the overlay view when it leaves the list.

import AppKit
import SwiftUI
import TallyUI

/// How the overlay opens.
enum ManagementEntry: Equatable {
    /// A sidebar action's tab.
    case tab(ManagementTab)
    /// Section creation for a project (header "+", "Add section…").
    case section(project: String)
    /// "Rename…": the Projects tab with the name loaded.
    case rename(project: String)
    /// Header archive / "Archive…": the confirmation.
    case archive(project: String)
    /// "Change icon…" / a section icon: the picker straight away.
    case icon(ManagementIconTarget)
    /// A folder row's menu: the Folders tab with rename, the icon picker or
    /// the delete confirmation open on that folder.
    case folder(String, FolderMenuAction)
}

@MainActor
enum ManagementIntegration {
    static func makeOverlay(core: TallyCore, tab: ManagementTab, onClose: @escaping @MainActor () -> Void) -> AnyView {
        makeOverlay(core: core, entry: .tab(tab), onClose: onClose)
    }

    static func makeOverlay(
        core: TallyCore,
        entry: ManagementEntry,
        onAction: ((ManagementAction) -> Void)? = nil,
        onClose: @escaping @MainActor () -> Void
    ) -> AnyView {
        AnyView(ManagementOverlayHost(core: core, entry: entry, onAction: onAction, onClose: onClose))
    }

    /// The project menu's colour row (`SetProjectColor`; nil clears). Returns
    /// the refusal, if any, for the list notice.
    @discardableResult
    static func setProjectColor(core: TallyCore, project: String, color: String?) -> String? {
        let snap = core.session.managementSetProjectColor(project: project, color: color)
        core.refresh()
        return snap.error
    }

    /// Opens the adapter on `entry`.
    static func open(_ backend: ManagementBackend, _ entry: ManagementEntry) {
        switch entry {
        case .tab(.projects): backend.openProjects()
        case .tab(.folders): backend.openFolders()
        case .tab(.people): backend.openPeople()
        case let .section(project): backend.openSection(project: project)
        case let .rename(project): backend.openProjectRename(project: project)
        case let .archive(project): backend.requestArchive(project: project)
        case let .icon(target): backend.openIconPicker(target: target)
        case let .folder(folder, action):
            // New project lands on the Projects tab (the action opens it).
            if action != .newProject { backend.openFolders() }
            action.apply(to: backend, folder: folder)
        }
    }

    // MARK: Dev hook

    /// DEV ONLY: `TALLY_DEV_MANAGEMENT=projects|folders|people|sections|
    /// section|rename|archive|icons` shows the overlay over the temporary
    /// root on a dev vault, before the real root hosts it. Project-targeted
    /// entries use the first project in the panel.
    static func devOverlay(core: TallyCore) -> AnyView {
        guard core.devVaultPath != nil,
              let name = ProcessInfo.processInfo.environment["TALLY_DEV_MANAGEMENT"] else {
            return AnyView(EmptyView())
        }
        // DEV ONLY: TALLY_DEV_APPEARANCE=light|dark pins the appearance for
        // screenshots without touching system settings.
        // AppKit: SwiftUI has no app-wide appearance override for a window
        // scene other than per-view preferredColorScheme.
        switch ProcessInfo.processInfo.environment["TALLY_DEV_APPEARANCE"] {
        case "light": NSApplication.shared.appearance = NSAppearance(named: .aqua)
        case "dark": NSApplication.shared.appearance = NSAppearance(named: .darkAqua)
        default: break
        }
        let first = core.session.managementSnapshot().projects.first?.id ?? ""
        let entry: ManagementEntry
        switch name {
        case "folders": entry = .tab(.folders)
        case "people": entry = .tab(.people)
        case "section": entry = .section(project: first)
        case "rename": entry = .rename(project: first)
        case "archive": entry = .archive(project: first)
        case "icons": entry = .icon(.project(first))
        case "sections": entry = .tab(.projects)
        default: entry = .tab(.projects)
        }
        return AnyView(DevManagementHost(core: core, entry: entry, sectionsTab: name == "sections"))
    }
}

/// Owns the adapter and model for one showing of the panel.
private struct ManagementOverlayHost: View {
    let core: TallyCore
    let onAction: ((ManagementAction) -> Void)?
    let onClose: @MainActor () -> Void
    @StateObject private var model: ManagementModel

    init(
        core: TallyCore,
        entry: ManagementEntry,
        onAction: ((ManagementAction) -> Void)?,
        onClose: @escaping @MainActor () -> Void,
        prepare: ((ManagementBackend) -> Void)? = nil
    ) {
        self.core = core
        self.onAction = onAction
        self.onClose = onClose
        _model = StateObject(wrappedValue: {
            let adapter = ManagementAdapter(session: core.session)
            adapter.onDataChanged = { [weak core] in core?.refresh() }
            ManagementIntegration.open(adapter, entry)
            prepare?(adapter)
            let model = ManagementModel(backend: adapter, catalog: TablerManagementIconCatalog())
            // "New project in folder…": what the panel creates is filed there.
            if case let .folder(folder, .newProject) = entry { model.newProjectFolder = folder }
            return model
        }())
    }

    var body: some View {
        ManagementModal(model: model)
            .onAppear {
                model.onAction = onAction
                // An entry for an unknown id opens nothing.
                if !model.snapshot.isOpen { onClose() }
            }
            .onChange(of: model.snapshot.isOpen) { _, open in
                if !open { onClose() }
            }
    }
}

/// DEV ONLY: re-opens on each launch; closing hides it until the next run.
private struct DevManagementHost: View {
    let core: TallyCore
    let entry: ManagementEntry
    let sectionsTab: Bool
    @State private var showing = true

    var body: some View {
        if showing {
            ManagementOverlayHost(
                core: core, entry: entry,
                onAction: { action in
                    FileHandle.standardError.write(Data("tally: management action \(action)\n".utf8))
                },
                onClose: { showing = false },
                prepare: sectionsTab ? { $0.openSections() } : nil
            )
        }
    }
}
