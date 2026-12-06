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

    /// Cells per row in the icon grid; arrows move by this many on ↑/↓.
    public static let iconColumns = 16

    public init(backend: ManagementBackend, catalog: ManagementIconCatalog) {
        self.backend = backend
        self.catalog = catalog
        snapshot = backend.snapshot
    }

    /// Runs one backend call and republishes the snapshot.
    public func perform(_ body: (ManagementBackend) -> Void) {
        body(backend)
        refresh()
    }

    public func refresh() {
        let next = backend.snapshot
        if next != snapshot { snapshot = next }
    }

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
        case .nextTab, .previousTab: true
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

    /// Chips after All: the first 14 categories.
    public var iconChips: [String] { Array(catalog.categories.prefix(14)) }

    // MARK: Keys

    /// Routes one key. Returns whether the modal consumed it.
    @discardableResult
    public func handle(_ key: ManagementKeyInput) -> Bool {
        guard snapshot.isOpen else { return false }
        if key == .nextTab || key == .previousTab {
            // The tab strip is hidden while a picker or a confirmation is open.
            guard snapshot.iconPicker == nil, snapshot.confirm == nil, snapshot.folderConfirm == nil,
                  snapshot.personConfirm == nil, snapshot.sectionConfirm == nil else { return true }
            cycleTab(forward: key == .nextTab)
            return true
        }
        if snapshot.iconPicker != nil {
            handleIconPicker(key)
            return true
        }
        switch key {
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
            case .left, .up, .nextTab, .previousTab: break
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
        case .nextTab, .previousTab: break // `handle` swallows these while the picker is open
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

    /// The Create / Rename button is live only with a name typed.
    public var canSubmit: Bool {
        !snapshot.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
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

    /// The heading under the segmented control: it adds what the selected
    /// segment cannot say, the count ("Projects · 4"). A rename names itself.
    static func heading(for snap: ManagementSnapshot) -> String {
        switch snap.mode {
        case .folders:
            return snap.renamingFolder != nil ? L("Rename folder") : "\(L("Folders")) · \(snap.folders.count)"
        case .projects:
            return snap.renamingProject != nil ? L("Rename project") : "\(L("Projects")) · \(snap.projects.count)"
        case .people:
            return snap.renamingPerson != nil ? L("Rename person") : "\(L("People")) · \(snap.people.count)"
        case .sections:
            return snap.renamingSection != nil ? L("Rename section") : L("Sections")
        case .closed: return ""
        }
    }

    /// The new-project field's placeholder: it names the folder a project from
    /// the folder menu will land in.
    var newProjectPlaceholder: String {
        guard let folder = newProjectFolder, let name = snapshot.folders.first(where: { $0.id == folder })?.name else {
            return L("New project name")
        }
        return LF("New project in {}", name)
    }

    /// What an empty list teaches, per tab: how things get here.
    static func emptyCopy(for mode: ManagementMode) -> String {
        switch mode {
        case .folders: L("No folders yet. Folders group projects in the sidebar: type a name above and press return.")
        case .projects: L("No projects yet. Type a name above and press return to create your first one.")
        case .people: L("No one here yet. Add the people you delegate to, then press d in Triage to hand them a task.")
        case .sections: L("No sections yet. Sections split a project into parts: choose Add section… on a project.")
        case .closed: ""
        }
    }

    /// The spelled-out add-section button.
    static var addSectionLabel: String { L("Add section…") }

    /// The folder chooser's heading and its control's tooltip.
    static var moveToFolderLabel: String { L("Move to folder") }

    public func openTab(_ mode: ManagementMode) {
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
        // Keep only the chord modifiers: arrows carry numericPad/function and
        // caps lock must not matter. (Intersecting avoids naming the
        // deprecated `.function` flag.)
        let mods = press.modifiers.intersection([.shift, .control, .option, .command])
        if mods.contains(.control), !mods.contains(.command), !mods.contains(.option), press.key == .tab {
            self = mods.contains(.shift) ? .previousTab : .nextTab
            return
        }
        if mods.contains(.command) || mods.contains(.control) { return nil }
        let bare = mods.subtracting(.shift).isEmpty
        switch press.key {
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
            let chars = press.characters
            guard !chars.isEmpty,
                  chars.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) && !(0xF700...0xF8FF).contains($0.value) })
            else { return nil }
            self = .text(chars)
        }
    }
}
