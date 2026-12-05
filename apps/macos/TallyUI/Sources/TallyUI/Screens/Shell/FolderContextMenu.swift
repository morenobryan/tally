// The folder's right-click menu for sidebar folder rows. Folders have no
// colour and no sections, so it is the project menu's Rename…, Change icon…
// and Delete…. Each action goes through the management panel's own flows
// (the inline rename, the icon picker, the delete confirmation), so Delete…
// never deletes without asking.

import SwiftUI

public enum FolderMenuAction: Hashable, Sendable, CaseIterable {
    case rename
    case changeIcon
    case delete

    /// Runs the action on the management backend for `folder`.
    @MainActor
    public func apply(to backend: any ManagementBackend, folder: String) {
        switch self {
        case .rename: backend.startRename(folder: folder)
        case .changeIcon: backend.openIconPicker(target: .folder(folder))
        case .delete: backend.requestFolderDelete(folder)
        }
    }
}

/// `row.contextMenu { FolderContextMenu(folder: id, perform: …) }`. `perform`
/// opens the management panel on the folder and applies the action.
public struct FolderContextMenu: View {
    let folder: String
    let perform: (FolderMenuAction, String) -> Void

    public init(folder: String, perform: @escaping (FolderMenuAction, String) -> Void) {
        self.folder = folder
        self.perform = perform
    }

    public var body: some View {
        Button(L("Rename…")) { perform(.rename, folder) }
        Button(L("Change icon…")) { perform(.changeIcon, folder) }
        Divider()
        Button(L("Delete…")) { perform(.delete, folder) }
    }
}
