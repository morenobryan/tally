// The SwiftUI side of the management modal: holds the latest snapshot,
// forwards intent to the backend, and routes keys the way
// `TaskListView::{on_management_key, on_icon_picker_key}` do.

import Combine
import SwiftUI

/// A key the modal routes, after modifiers were checked by the view.
public enum ManagementKeyInput: Hashable, Sendable {
    case enter, escape, up, down, left, right, backspace
    /// ⌃Tab and ⌃⇧Tab: the next and previous tab.
    case nextTab, previousTab
    /// ⌥↑ and ⌥↓: move the selected row.
    case moveUp, moveDown
    /// Printable text typed without ⌘ or ⌃ (⌥ is allowed).
    case text(String)
}

@MainActor
public final class ManagementModel: ObservableObject {
    @Published public private(set) var snapshot: ManagementSnapshot
    public let backend: ManagementBackend
    public let catalog: ManagementIconCatalog
    /// Called after a key produced an action (select a created project, clear
    /// a filter on archive, refresh the list).
    public var onAction: ((ManagementAction) -> Void)?
    /// The grid's "No icon" cell holds the highlight (index 0 of the navigable
    /// grid, before the first result). Return on it clears the icon.
    @Published public private(set) var noIconSelected = false
    /// The row just created, highlighted for a moment.
    @Published public private(set) var flashedRow: String?
    /// The row the arrow keys are on (Folders, Projects, Sections, People);
    /// nil while the name field owns the keys.
    @Published public private(set) var selectedRow: String?
    /// The folder chooser's highlight: 0 is "No folder", then each folder.
    @Published public private(set) var folderChoice = 0
    /// "Created {name}", until it times out or the input changes.
    @Published public private(set) var notice: Notice?
    /// Set by the folder menu's "New project in folder…": projects created
    /// while the panel is open are filed in this folder.
    @Published public var newProjectFolder: String?
    /// How long a created row stays highlighted.
    public static let flashDuration: Duration = .milliseconds(600)
    /// Waits out the highlight; tests replace it so no real clock runs.
    public var sleep: (Duration) async -> Void = { try? await Task.sleep(for: $0) }
    private var flashTask: Task<Void, Never>?
    /// Whether an error has shown in this view (tab): the error slot reserves
    /// its two lines from then on, and not before.
    @Published public private(set) var errorSeen = false

    /// Cells per row in the icon grid; arrows move by this many on ↑/↓.
    public static let iconColumns = 13

    public init(backend: ManagementBackend, catalog: ManagementIconCatalog) {
        self.backend = backend
        self.catalog = catalog
        snapshot = backend.snapshot
        errorSeen = snapshot.error != nil
    }

    /// Runs one backend call and republishes the snapshot.
    public func perform(_ body: (ManagementBackend) -> Void) {
        body(backend)
        refresh()
    }

    public func refresh() {
        let next = backend.snapshot
        // A new view (tab, or closed) starts clean; an error keeps the slot.
        if next.mode != snapshot.mode || !next.isOpen { errorSeen = false }
        if next.error != nil { errorSeen = true }
        if next != snapshot { snapshot = next }
        if let row = selectedRow, !rowIDs(in: next).contains(row) { selectedRow = nil }
    }

    /// The height the error slot takes: nothing before the first error.
    public var errorSlotHeight: CGFloat { errorSeen || snapshot.error != nil ? ManagementErrorSlot.height : 0 }

    /// Whether the row is drawn selected: arrowed onto, just created, being
    /// renamed, or the project the folder chooser is open for.
    func isMarked(_ id: String) -> Bool {
        let snap = snapshot
        return flashedRow == id || selectedRow == id
            || snap.renamingFolder == id || snap.renamingProject == id
            || snap.renamingSection == id || snap.renamingPerson == id
            || snap.folderPicker == id
    }

    // MARK: Row selection

    /// The ids of the rows the arrow keys visit on the current tab.
    func rowIDs(in snap: ManagementSnapshot) -> [String] {
        switch snap.mode {
        case .folders: snap.folders.map(\.id)
        case .projects: snap.projects.map(\.id)
        case .sections: snap.sectionGroups.flatMap { $0.sections.map(\.id) }
        case .people: snap.people.map(\.id)
        case .closed: []
        }
    }

    /// Whether a rename, picker or confirmation holds the keyboard, so the
    /// row keys stand down.
    private var rowKeysBlocked: Bool {
        snapshot.isRenaming || snapshot.folderPicker != nil || snapshot.iconPicker != nil || snapshot.confirm != nil
            || snapshot.folderConfirm != nil || snapshot.personConfirm != nil || snapshot.sectionConfirm != nil
    }

    /// ↑ and ↓ move the selection; from the field, the first press selects a row.
    private func moveSelection(_ delta: Int) {
        let ids = rowIDs(in: snapshot)
        guard !ids.isEmpty else { return }
        let index = selectedRow.flatMap(ids.firstIndex(of:))
        let next = index.map { min(max($0 + delta, 0), ids.count - 1) } ?? (delta > 0 ? 0 : ids.count - 1)
        selectedRow = ids[next]
    }

    /// ⌥↑ and ⌥↓: the selected folder or section moves one place.
    private func moveSelectedRow(_ delta: Int) {
        guard let id = selectedRow else { return }
        switch snapshot.mode {
        case .folders:
            guard let index = snapshot.folders.firstIndex(where: { $0.id == id }) else { return }
            let target = index + delta
            guard snapshot.folders.indices.contains(target) else { return }
            perform { $0.moveFolder(id, position: target) }
        case .sections:
            perform { $0.moveSection(id, up: delta < 0) }
        default:
            break
        }
    }

    /// r, f and s on the selected row.
    private func rowAction(_ letter: String, on id: String) -> Bool {
        switch (letter.lowercased(), snapshot.mode) {
        case ("r", .folders): perform { $0.startRename(folder: id) }
        case ("r", .projects): perform { $0.openProjectRename(project: id) }
        case ("r", .sections): perform { $0.startRename(section: id) }
        case ("r", .people): perform { $0.startRename(person: id) }
        case ("f", .projects):
            openFolderChooser(project: id)
            return true
        case ("s", .projects): perform { $0.openSection(project: id) }
        default: return false
        }
        selectedRow = nil // the name field takes over
        return true
    }

    /// Opens the folder chooser on the project's current folder, so ↵ alone
    /// changes nothing and the current choice is where the highlight starts.
    public func openFolderChooser(project: String) {
        perform { $0.openFolderPicker(project: project) }
        folderChoice = chooserCurrent
    }

    /// The chooser's row for the project's current folder: 0 is "No folder".
    public var chooserCurrent: Int {
        guard let id = snapshot.folderPicker,
              let folder = snapshot.projects.first(where: { $0.id == id })?.folder,
              let index = snapshot.folders.firstIndex(where: { $0.id == folder }) else { return 0 }
        return index + 1
    }

    /// The folder chooser's own keys: ↑ ↓ move, ↵ files the project.
    private func handleFolderChooser(_ key: ManagementKeyInput, project: String) -> Bool {
        let folders = snapshot.folders
        switch key {
        case .up: folderChoice = max(folderChoice - 1, 0)
        case .down: folderChoice = min(folderChoice + 1, folders.count)
        case .enter:
            let folder = folderChoice == 0 ? nil : folders[folderChoice - 1].id
            perform { $0.fileProject(project, folder: folder) }
        case .escape: sendKey(.escape)
        default: return false
        }
        return true
    }

    /// Folders, Projects and People are tabs; they stand still while a name
    /// is being edited (the field has the rename).
    public var tabsEnabled: Bool { !snapshot.isRenaming }

    // MARK: Icon results

    /// The picker's current results (`icons::search` with `PICKER_LIMIT`).
    public var iconResults: [ManagementIconEntry] {
        guard let picker = snapshot.iconPicker else { return [] }
        return catalog.search(query: picker.query, category: picker.category, limit: 240)
    }

    /// The highlighted cell, clamped to the results as the Rust view did.
    public func selectedIconIndex(in results: [ManagementIconEntry]) -> Int? {
        guard let picker = snapshot.iconPicker, !results.isEmpty, !noIconSelected else { return nil }
        return min(picker.selected, results.count - 1)
    }

    /// Opens the picker on `target` with the highlight on its current icon.
    public func openIconPicker(target: ManagementIconTarget) {
        noIconSelected = false
        perform { $0.openIconPicker(target: target) }
        guard let current = currentIcon,
              let index = iconResults.firstIndex(where: { $0.slug == current }), index > 0 else { return }
        let columns = Self.iconColumns
        perform { $0.iconMove(dx: index, dy: 0, columns: columns, results: iconResults.count) }
    }

    /// The icon the open picker's target has now, or nil for none.
    public var currentIcon: String? {
        guard let target = snapshot.iconPicker?.target else { return nil }
        switch target {
        case let .project(id): return snapshot.projects.first { $0.id == id }?.icon
        case let .folder(id): return snapshot.folders.first { $0.id == id }?.icon
        case let .section(id): return snapshot.sectionGroups.lazy.flatMap(\.sections).first { $0.id == id }?.icon
        }
    }

    /// The search field's edit, sent as the appends and backspaces the
    /// backend knows: a typed suffix appends, a shorter text deletes, anything
    /// else clears and types.
    public func setIconQuery(_ text: String) {
        guard let old = snapshot.iconPicker?.query, old != text else { return }
        noIconSelected = false
        if text.hasPrefix(old) {
            perform { $0.iconQueryAppend(String(text.dropFirst(old.count))) }
        } else if old.hasPrefix(text) {
            perform { backend in for _ in 0..<(old.count - text.count) { backend.iconQueryBackspace() } }
        } else {
            perform { backend in
                for _ in 0..<old.count { backend.iconQueryBackspace() }
                backend.iconQueryAppend(text)
            }
        }
    }

    /// Whether the focused search field handles `key` itself: text and
    /// backspace edit the field, everything else drives the grid.
    public func pickerFieldHandles(_ key: ManagementKeyInput) -> Bool {
        switch key {
        case .text, .backspace: false
        default: true
        }
    }

    /// Whether the name field hands `key` to the modal instead of its field
    /// editor. AppKit binds ⌃Tab to `insertTabIgnoringFieldEditor:`, which
    /// would type a tab, so the tab chords must be taken before it.
    public func nameFieldHandles(_ key: ManagementKeyInput) -> Bool {
        switch key {
        case .nextTab, .previousTab, .up, .down, .moveUp, .moveDown: true
        default: false
        }
    }

    /// The starter icons offered before anything is typed.
    static let suggestedIcons = [
        "tabler:briefcase", "tabler:home", "tabler:check", "tabler:folder", "tabler:star", "tabler:calendar",
    ]

    /// The Suggested row shows only while the grid is unfiltered.
    public var showsSuggested: Bool {
        guard let picker = snapshot.iconPicker else { return false }
        return picker.query.isEmpty && picker.category == nil
    }

    /// "12 of 68": the icons shown, then every icon in the set.
    public var iconCountLabel: String {
        LF("{} of {}", String(iconResults.count), String(catalog.count))
    }

    /// The count says something only while the grid is filtered.
    public var showsIconCount: Bool { !showsSuggested && snapshot.iconPicker != nil }

    /// "Icon for Work": the picker names what it is changing.
    public var iconPickerTitle: String {
        guard let target = snapshot.iconPicker?.target else { return L("Choose an icon") }
        let name: String? = switch target {
        case let .project(id): snapshot.projects.first { $0.id == id }?.name
        case let .folder(id): snapshot.folders.first { $0.id == id }?.name
        case let .section(id): snapshot.sectionGroups.lazy.flatMap(\.sections).first { $0.id == id }?.name
        }
        return name.map { LF("Icon for {}", $0) } ?? L("Choose an icon")
    }

    /// Chips after All: the first few categories, not the whole wall.
    public var iconChips: [String] { Array(catalog.categories.prefix(6)) }

    // MARK: Keys

    /// Routes one key. Returns whether the modal consumed it.
    @discardableResult
    public func handle(_ key: ManagementKeyInput) -> Bool {
        guard snapshot.isOpen else { return false }
        if key == .nextTab || key == .previousTab {
            // The tab strip is hidden while a picker or a confirmation is open,
            // and off while a name is being edited.
            guard snapshot.iconPicker == nil, snapshot.confirm == nil, snapshot.folderConfirm == nil,
                  snapshot.personConfirm == nil, snapshot.sectionConfirm == nil, tabsEnabled else { return true }
            cycleTab(forward: key == .nextTab)
            return true
        }
        if snapshot.iconPicker != nil {
            handleIconPicker(key)
            return true
        }
        if let project = snapshot.folderPicker, handleFolderChooser(key, project: project) { return true }
        if !rowKeysBlocked, let id = selectedRow {
            switch key {
            case .up: moveSelection(-1)
            case .down: moveSelection(1)
            case .moveUp: moveSelectedRow(-1)
            case .moveDown: moveSelectedRow(1)
            case .escape: selectedRow = nil // the first esc only leaves the rows
            case .enter: break // nothing typed: nothing to submit
            case let .text(letter): _ = rowAction(letter, on: id) // other letters do nothing here
            default: return false
            }
            return true
        }
        switch key {
        case .up where !rowKeysBlocked: moveSelection(-1)
        case .down where !rowKeysBlocked: moveSelection(1)
        case .enter: sendKey(.enter) // cancels while a confirmation is open
        case .escape: sendKey(.escape)
        default: return false // the name field edits text itself
        }
        return true
    }

    private func handleIconPicker(_ key: ManagementKeyInput) {
        guard let picker = snapshot.iconPicker else { return }
        let results = iconResults
        let columns = Self.iconColumns
        let first = min(picker.selected, max(results.count - 1, 0)) == 0
        if noIconSelected {
            switch key {
            case .enter: assignIcon(nil)
            case .escape: perform { $0.closeIconPicker() }
            case .right, .down: noIconSelected = false
            case .left, .up, .nextTab, .previousTab, .moveUp, .moveDown: break
            case .backspace, .text:
                noIconSelected = false
                handleIconPicker(key)
            }
            return
        }
        switch key {
        case .escape:
            perform { $0.closeIconPicker() }
        case .enter:
            if let index = selectedIconIndex(in: results) {
                let slug = results[index].slug
                perform { $0.assignIcon(target: picker.target, icon: slug) }
            }
        case .up where first, .left where first: noIconSelected = true
        case .up: perform { $0.iconMove(dx: 0, dy: -1, columns: columns, results: results.count) }
        case .down: perform { $0.iconMove(dx: 0, dy: 1, columns: columns, results: results.count) }
        case .left: perform { $0.iconMove(dx: -1, dy: 0, columns: columns, results: results.count) }
        case .right: perform { $0.iconMove(dx: 1, dy: 0, columns: columns, results: results.count) }
        case .backspace: perform { $0.iconQueryBackspace() }
        case let .text(text): perform { $0.iconQueryAppend(text) }
        case .nextTab, .previousTab, .moveUp, .moveDown: break // `handle` swallows tabs while the picker is open
        }
    }

    /// `apply_management`: one key through `handle_key`, then the host.
    public func sendKey(_ key: ManagementKey) {
        let name = snapshot.input.trimmingCharacters(in: .whitespacesAndNewlines)
        let action = backend.handleKey(key)
        if case let .created(created)? = action {
            // A create closes the panel in the backend; reopen the same tab so
            // the field keeps focus for the next name (sections have no field).
            switch created {
            case .folder: backend.openFolders()
            case .person: backend.openPeople()
            case let .project(id):
                backend.openProjects()
                if let folder = newProjectFolder { backend.fileProject(id, folder: folder) }
            case .section:
                // New sections list on the Sections tab, so land there to show
                // the highlighted row.
                backend.openSections()
            }
            flash(created, name: name)
        }
        refresh()
        if let action { onAction?(action) }
    }

    private func flash(_ created: ManagementCreated, name: String) {
        switch created {
        case let .folder(id), let .person(id), let .project(id), let .section(id): flashedRow = id
        }
        notice = Notice(LF("Created {}", name), style: .info)
        flashTask?.cancel()
        let sleep = sleep
        flashTask = Task { [weak self] in
            await sleep(Self.flashDuration)
            guard !Task.isCancelled else { return }
            self?.flashedRow = nil
        }
    }

    /// The Create / Rename button is live only with a name typed, and not
    /// while the error for that very name is showing: editing clears the
    /// error and turns it back on.
    public var canSubmit: Bool {
        !snapshot.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && snapshot.error == nil
    }

    /// The notice timed out.
    public func dismissNotice() { notice = nil }

    /// Waits for the highlight to end (tests).
    func settleFlash() async { await flashTask?.value }

    // MARK: Intents (clicks)

    public func setInput(_ text: String) {
        guard text != snapshot.input else { return }
        notice = nil
        perform { $0.setInput(text) }
    }

    public func submit() { sendKey(.enter) }
    public func cancel() { sendKey(.escape) }
    /// The archive confirm button.
    public func confirmArchive() { sendKey(.confirm) }

    /// The folder, person or section delete confirm button. Rust deletes through
    /// the `.confirm` key and a return key only cancels, so a bare return never
    /// destroys. A refusal stays inline in the snapshot; a delete posts a notice.
    public func confirmDelete() {
        let gone = snapshot.folderConfirm.flatMap { id in
            snapshot.folders.first { $0.id == id }.map { (id: id, name: $0.name) }
        } ?? snapshot.personConfirm.flatMap { id in
            snapshot.people.first { $0.id == id }.map { (id: id, name: $0.name) }
        } ?? snapshot.sectionConfirm.flatMap { id in
            snapshot.sectionGroups.lazy.flatMap(\.sections).first { $0.id == id }.map { (id: id, name: $0.name) }
        }
        sendKey(.confirm)
        guard let gone else { return }
        let stillThere = snapshot.folders.contains { $0.id == gone.id }
            || snapshot.people.contains { $0.id == gone.id }
            || snapshot.sectionGroups.contains { $0.sections.contains { $0.id == gone.id } }
        if !stillThere { notice = Notice(LF("Deleted {}", gone.name), style: .info) }
    }

    /// Cancel on a folder, person or section delete confirmation (same as esc).
    public func cancelDelete() { sendKey(.escape) }

    /// The segments of the strip, in the order it draws them. Sections is not
    /// one of them: it is a sub-state of Projects.
    static let segments: [ManagementMode] = [.folders, .projects, .people]

    /// ⌃Tab visits the same stops, in the same order.
    static let tabOrder: [ManagementMode] = segments

    /// The segment a mode lives under: Sections lives under Projects.
    static func segment(for mode: ManagementMode) -> ManagementMode {
        mode == .sections ? .projects : mode
    }

    /// ⌃Tab / ⌃⇧Tab: moves to the next or previous segment, wrapping. The
    /// Sections sub-state counts as Projects.
    func cycleTab(forward: Bool) {
        let order = Self.tabOrder
        let current = order.firstIndex(of: Self.segment(for: snapshot.mode)) ?? 0
        let next = (current + (forward ? 1 : order.count - 1)) % order.count
        openTab(order[next])
    }

    /// Projects, then its Sections sub-state, and back.
    public func showSections() { openTab(.sections) }
    public func showProjects() { openTab(.projects) }

    /// The folder control on a project row: the folder and a chevron.
    static func folderControlLabel(for project: ManagedProject) -> String {
        (project.folderName ?? L("No folder")) + " ▾"
    }

    /// The folder delete confirmation's title, naming the folder.
    static func folderDeleteTitle(_ snap: ManagementSnapshot) -> String {
        guard let id = snap.folderConfirm, let folder = snap.folders.first(where: { $0.id == id }) else {
            return L("Delete this folder?")
        }
        return LF("Delete {}?", folder.name)
    }

    /// The row the open delete confirmation is about, so the list can mark it.
    static func confirmingRow(_ snap: ManagementSnapshot) -> String? {
        snap.folderConfirm ?? snap.personConfirm ?? snap.sectionConfirm
    }

    /// Whether the modal's own Cancel and Create buttons show. A delete
    /// confirmation has its own Cancel, so the pair would be two Cancels.
    static func showsFooterActions(_ snap: ManagementSnapshot) -> Bool {
        confirmingRow(snap) == nil
    }

    /// The heading under the tab strip, only where it says something the
    /// strip cannot: a rename names itself, and Sections is a sub-view of
    /// Projects. A plain list tab has none.
    static func heading(for snap: ManagementSnapshot) -> String? {
        switch snap.mode {
        case .folders: snap.renamingFolder != nil ? L("Rename folder") : nil
        case .projects: snap.renamingProject != nil ? L("Rename project") : nil
        case .people: snap.renamingPerson != nil ? L("Rename person") : nil
        case .sections: snap.renamingSection != nil ? L("Rename section") : L("Sections")
        case .closed: nil
        }
    }

    /// A tab's title with its count ("Projects 4"): the count the big heading
    /// used to carry.
    static func tabTitle(_ mode: ManagementMode, snapshot snap: ManagementSnapshot) -> String {
        let count: Int
        let title: String
        switch mode {
        case .folders: (title, count) = (L("Folders"), snap.folders.count)
        case .projects, .sections: (title, count) = (L("Projects"), snap.projects.count)
        case .people: (title, count) = (L("People"), snap.people.count)
        case .closed: return ""
        }
        return count > 0 ? "\(title) \(count)" : title
    }

    /// The new-project field's placeholder: it names the folder a project from
    /// the folder menu will land in.
    var newProjectPlaceholder: String {
        if let target = snapshot.sectionTarget, let name = snapshot.projects.first(where: { $0.id == target })?.name {
            return LF("New section in {}", name)
        }
        guard let folder = newProjectFolder, let name = snapshot.folders.first(where: { $0.id == folder })?.name else {
            return L("New project name")
        }
        return LF("New project in {}", name)
    }

    /// Whether "Add section" is a hover control on a row, not a button on every
    /// row. It was five visible entry points; the rows keep one quiet one.
    static let addSectionRevealsOnHover = true

    /// What an empty list teaches, per tab: how things get here. Sections
    /// with no project to hold them says to make a project first.
    static func emptyCopy(for mode: ManagementMode, hasProjects: Bool = true) -> String {
        switch mode {
        case .sections where !hasProjects: L("Create a project first, then add sections to it to split it into parts.")
        case .folders: L("No folders yet. Folders group projects in the sidebar: type a name above and press return.")
        case .projects: L("No projects yet. Type a name above and press return to create your first one.")
        case .people: L("No one here yet. Add the people you delegate to, then press d in Triage to hand them a task.")
        case .sections: L("No sections yet. Sections split a project into parts: on the Projects tab, hover a project and choose Add section (+), or select it with ↑ ↓ and press s.")
        case .closed: ""
        }
    }

    /// The modal's footer hints: the keys that work in the state it is in. Tabs
    /// and rows are named here because ⌃Tab and the arrows have no other cue.
    /// How the name field's outline reads: the accent while it owns the keys,
    /// dimmed while a row is selected (the row keys are active then), and the
    /// danger colour whenever an error is showing.
    enum NameOutline: Equatable { case accent, dim, danger }

    static func nameOutline(hasError: Bool, rowSelected: Bool) -> NameOutline {
        if hasError { return .danger }
        return rowSelected ? .dim : .accent
    }

    static func footerHints(_ snap: ManagementSnapshot, selectedRow: String?) -> [String] {
        if snap.isRenaming { return [L("↵ rename"), L("esc cancel")] }
        if snap.folderPicker != nil { return [L("↑ ↓ choose"), L("↵ move here"), L("esc cancel")] }
        if selectedRow != nil {
            var hints = [L("↑ ↓ rows"), L("r rename")]
            switch snap.mode {
            case .projects: hints += [L("f folder"), L("s add section")]
            case .folders, .sections: hints.append(L("⌥↑ ⌥↓ reorder"))
            default: break
            }
            return hints + [L("esc back")]
        }
        var hints: [String] = []
        let hasField = snap.mode != .sections
        if hasField, snap.error == nil, !snap.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            hints.append(snap.sectionTarget != nil ? L("↵ add section") : L("↵ create"))
        }
        let hasRows: Bool = switch snap.mode {
        case .folders: !snap.folders.isEmpty
        case .projects: !snap.projects.isEmpty
        case .sections: !snap.sectionGroups.allSatisfy { $0.sections.isEmpty }
        case .people: !snap.people.isEmpty
        case .closed: false
        }
        if hasRows { hints.append(L("↑ ↓ rows")) }
        return hints + [L("⌃Tab next tab"), L("esc close")]
    }

    /// The footer as styled hints. The last one (esc) is never dropped; the
    /// earlier ones drop from the end when the modal is narrow.
    static func footerHintItems(_ snap: ManagementSnapshot, selectedRow: String?) -> [FooterHint] {
        let texts = footerHints(snap, selectedRow: selectedRow)
        return texts.enumerated().map { index, text in
            FooterHint(text, drop: index == texts.count - 1 ? 0 : index + 1)
        }
    }

    /// The modal's dismiss button: Close, or Cancel while a name is being edited.
    static func dismissLabel(_ snap: ManagementSnapshot) -> String {
        snap.isRenaming ? L("Cancel") : L("Close")
    }

    /// The spelled-out add-section button.
    static var addSectionLabel: String { L("Add section…") }

    /// The folder chooser's heading and its control's tooltip.
    static var moveToFolderLabel: String { L("Move to folder") }

    public func openTab(_ mode: ManagementMode) {
        guard tabsEnabled else { return }
        selectedRow = nil
        perform { backend in
            switch mode {
            case .folders: backend.openFolders()
            case .sections: backend.openSections()
            case .people: backend.openPeople()
            case .projects, .closed: backend.openProjects()
            }
        }
    }

    public func setIconCategory(_ category: String?) {
        noIconSelected = false
        perform { $0.setIconCategory(category) }
    }

    public func assignIcon(_ slug: String?) {
        guard let target = snapshot.iconPicker?.target else { return }
        noIconSelected = false
        perform { $0.assignIcon(target: target, icon: slug) }
    }
}

extension ManagementKeyInput {
    /// Maps a SwiftUI key press; nil for keys the modal ignores (⌘/⌃ chords).
    init?(_ press: KeyPress) {
        self.init(key: press.key, characters: press.characters, modifiers: press.modifiers)
    }

    /// The key and chord behind a press, so tests can map one without a `KeyPress`.
    init?(key: KeyEquivalent, characters chars: String, modifiers: EventModifiers) {
        // Keep only the chord modifiers: arrows carry numericPad/function and
        // caps lock must not matter. (Intersecting avoids naming the
        // deprecated `.function` flag.)
        let mods = modifiers.intersection([.shift, .control, .option, .command])
        if mods.contains(.control), !mods.contains(.command), !mods.contains(.option), key == .tab {
            self = mods.contains(.shift) ? .previousTab : .nextTab
            return
        }
        if mods.contains(.command) || mods.contains(.control) { return nil }
        if mods == .option {
            if key == .upArrow { self = .moveUp; return }
            if key == .downArrow { self = .moveDown; return }
        }
        let bare = mods.subtracting(.shift).isEmpty
        switch key {
        case .return: self = .enter
        case .escape: self = .escape
        case .upArrow where bare: self = .up
        case .downArrow where bare: self = .down
        case .leftArrow where bare: self = .left
        case .rightArrow where bare: self = .right
        case .delete where bare: self = .backspace
        // The Backspace key arrives as DEL (U+007F); `.delete` is BS (U+0008).
        case KeyEquivalent("\u{7F}") where bare: self = .backspace
        default:
            guard !chars.isEmpty,
                  chars.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) && !(0xF700...0xF8FF).contains($0.value) })
            else { return nil }
            self = .text(chars)
        }
    }
}
