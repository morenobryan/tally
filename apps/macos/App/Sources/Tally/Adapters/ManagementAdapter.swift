// TallyUI's ManagementBackend over the Rust bridge
// (crates/tally-ffi/src/screens/management.rs). Every call returns the whole
// panel snapshot, which this adapter maps to TallyUI's ManagementSnapshot.
// Validation, refusals and the list side effects of a key (select a created
// project, leave the filter of an archived one) all run in Rust; the
// adapter only reports, through `onDataChanged`, that vault data changed so
// the window re-reads its other snapshots.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class ManagementAdapter: ManagementBackend {
    let session: TallySession
    private(set) var snapshot: TallyUI.ManagementSnapshot
    /// Called after a call that changed vault data (created, renamed,
    /// archived, filed, moved, deleted, recoloured, re-iconed) or after any
    /// key outcome, since Rust rebuilt the list then.
    var onDataChanged: (() -> Void)?

    init(session: TallySession) {
        self.session = session
        snapshot = Self.map(session.managementSnapshot())
    }

    private func apply(_ next: ManagementPanelSnapshot) {
        snapshot = Self.map(next)
    }

    private func edited(_ next: ManagementPanelSnapshot) {
        apply(next)
        onDataChanged?()
    }

    // MARK: Tabs

    func openProjects() { apply(session.managementOpenProjects()) }
    func openSection(project: String) { apply(session.managementOpenSection(project: project)) }
    func openPeople() { apply(session.managementOpenPeople()) }
    func openFolders() { apply(session.managementOpenFolders()) }
    func openSections() { apply(session.managementOpenSections()) }
    func close() { apply(session.managementClose()) }

    // MARK: Renaming

    func openProjectRename(project: String) { apply(session.managementOpenProjectRename(project: project)) }
    func startRename(folder: String) { apply(session.managementStartRename(folder: folder)) }
    func startRename(person: String) { apply(session.managementStartPersonRename(person: person)) }
    func startRename(section: String) { apply(session.managementStartSectionRename(section: section)) }
    func cancelRename() { apply(session.managementCancelRename()) }

    func setInput(_ text: String) { apply(session.managementSetInput(text: text)) }

    func handleKey(_ key: TallyUI.ManagementKey) -> ManagementAction? {
        let bridgeKey: ManagementPanelKey = switch key {
        case .enter: .enter
        case .confirm: .confirm
        case .escape: .escape
        case .backspace: .backspace
        }
        let result = session.managementHandleKey(key: bridgeKey)
        apply(result.snapshot)
        guard let outcome = result.outcome else { return nil }
        // The list is refreshed after every outcome.
        onDataChanged?()
        return Self.map(outcome)
    }

    func requestArchive(project: String) { apply(session.managementRequestArchive(project: project)) }

    // MARK: Icon picker

    func openIconPicker(target: ManagementIconTarget) {
        apply(session.managementOpenIconPicker(target: Self.bridge(target)))
    }

    func closeIconPicker() { apply(session.managementCloseIconPicker()) }
    func iconQueryAppend(_ text: String) { apply(session.managementIconQueryAppend(text: text)) }
    func iconQueryBackspace() { apply(session.managementIconQueryBackspace()) }

    func iconMove(dx: Int, dy: Int, columns: Int, results: Int) {
        apply(session.managementIconMove(
            dx: Int32(clamping: dx), dy: Int32(clamping: dy),
            columns: UInt32(clamping: max(columns, 1)), results: UInt32(clamping: max(results, 0))
        ))
    }

    func setIconCategory(_ category: String?) { apply(session.managementSetIconCategory(category: category)) }

    func assignIcon(target: ManagementIconTarget, icon: String?) {
        edited(session.managementAssignIcon(target: Self.bridge(target), icon: icon))
    }

    // MARK: Folders

    func openFolderPicker(project: String) { apply(session.managementOpenFolderPicker(project: project)) }
    func closeFolderPicker() { apply(session.managementCloseFolderPicker()) }

    func fileProject(_ project: String, folder: String?) {
        edited(session.managementFileProject(project: project, folder: folder))
    }

    func moveFolder(_ folder: String, position: Int) {
        edited(session.managementMoveFolder(folder: folder, position: UInt32(clamping: max(position, 0))))
    }

    func requestFolderDelete(_ folder: String) { apply(session.managementRequestFolderDelete(folder: folder)) }
    func cancelFolderDelete() { apply(session.managementCancelFolderDelete()) }
    func deleteFolder(_ folder: String) { edited(session.managementDeleteFolder(folder: folder)) }

    // MARK: People and sections

    func requestPersonDelete(_ person: String) { apply(session.managementRequestPersonDelete(person: person)) }
    func requestSectionDelete(_ section: String) { apply(session.managementRequestSectionDelete(section: section)) }

    func moveSection(_ section: String, up: Bool) {
        edited(session.managementMoveSection(section: section, up: up))
    }

    func setProjectColor(_ project: String, color: String?) {
        edited(session.managementSetProjectColor(project: project, color: color))
    }

    // MARK: Mapping

    static func bridge(_ target: ManagementIconTarget) -> ManagementIconRef {
        switch target {
        case let .project(id): .project(id: id)
        case let .section(id): .section(id: id)
        case let .folder(id): .folder(id: id)
        }
    }

    static func map(_ target: ManagementIconRef) -> ManagementIconTarget {
        switch target {
        case let .project(id): .project(id)
        case let .section(id): .section(id)
        case let .folder(id): .folder(id)
        }
    }

    static func map(_ outcome: ManagementOutcome) -> ManagementAction {
        switch outcome {
        case let .createdProject(id): .created(.project(id))
        case let .createdSection(id): .created(.section(id))
        case let .createdPerson(id): .created(.person(id))
        case let .createdFolder(id): .created(.folder(id))
        case let .archived(id): .archived(id)
        case .closed: .closed
        case .cancelled: .cancelled
        case .changed: .changed
        }
    }

    static func map(_ bridge: ManagementPanelSnapshot) -> TallyUI.ManagementSnapshot {
        var snap = TallyUI.ManagementSnapshot()
        snap.mode = switch bridge.mode {
        case .closed: .closed
        case .projects: .projects
        case .people: .people
        case .folders: .folders
        case .sections: .sections
        }
        snap.input = bridge.input
        snap.error = bridge.error
        snap.confirm = bridge.confirm.map { ManagementArchiveConfirm(project: $0.project, name: $0.name, openTasks: Int($0.openTasks)) }
        snap.folderConfirm = bridge.folderConfirm
        snap.renamingFolder = bridge.renamingFolder
        snap.renamingProject = bridge.renamingProject
        snap.renamingPerson = bridge.renamingPerson
        snap.renamingSection = bridge.renamingSection
        snap.personConfirm = bridge.personConfirm
        snap.sectionConfirm = bridge.sectionConfirm
        snap.folderPicker = bridge.folderPicker
        snap.sectionTarget = bridge.sectionTarget
        snap.iconPicker = bridge.iconPicker.map {
            ManagementIconPicker(target: map($0.target), query: $0.query, selected: Int($0.selected), category: $0.category)
        }
        snap.recents = bridge.recents
        snap.folders = bridge.folders.map { ManagedFolder(id: $0.id, name: $0.name, icon: $0.icon) }
        snap.projects = bridge.projects.map {
            ManagedProject(id: $0.id, name: $0.name, icon: $0.icon, color: $0.color, folder: $0.folder, folderName: $0.folderName)
        }
        snap.sectionGroups = bridge.sectionGroups.map { group in
            ManagedSectionGroup(
                project: group.project,
                projectName: group.projectName,
                sections: group.sections.map { ManagedSection(id: $0.id, name: $0.name, icon: $0.icon, tasks: Int($0.tasks)) }
            )
        }
        snap.people = bridge.people.map { ManagedPerson(id: $0.id, name: $0.name, handle: $0.handle, waiting: Int($0.waiting)) }
        return snap
    }
}
