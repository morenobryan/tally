// The SwiftUI side of the management modal: holds the latest snapshot,
// forwards intent to the backend, and routes keys the way
// `TaskListView::{on_management_key, on_icon_picker_key}` do.

import Combine
import SwiftUI

/// A key the modal routes, after modifiers were checked by the view.
public enum ManagementKeyInput: Hashable, Sendable {
    case enter, escape, up, down, left, right, backspace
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
    /// The row just created, highlighted for a moment.
    @Published public private(set) var flashedRow: String?
    /// "Created {name}", until it times out or the input changes.
    @Published public private(set) var notice: Notice?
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
        guard let picker = snapshot.iconPicker, !results.isEmpty else { return nil }
        return min(picker.selected, results.count - 1)
    }

    /// Chips after All: the first 14 categories.
    public var iconChips: [String] { Array(catalog.categories.prefix(14)) }

    // MARK: Keys

    /// Routes one key. Returns whether the modal consumed it.
    @discardableResult
    public func handle(_ key: ManagementKeyInput) -> Bool {
        guard snapshot.isOpen else { return false }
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
        switch key {
        case .escape:
            perform { $0.closeIconPicker() }
        case .enter:
            if let index = selectedIconIndex(in: results) {
                let slug = results[index].slug
                perform { $0.assignIcon(target: picker.target, icon: slug) }
            }
        case .up: perform { $0.iconMove(dx: 0, dy: -1, columns: columns, results: results.count) }
        case .down: perform { $0.iconMove(dx: 0, dy: 1, columns: columns, results: results.count) }
        case .left: perform { $0.iconMove(dx: -1, dy: 0, columns: columns, results: results.count) }
        case .right: perform { $0.iconMove(dx: 1, dy: 0, columns: columns, results: results.count) }
        case .backspace: perform { $0.iconQueryBackspace() }
        case let .text(text): perform { $0.iconQueryAppend(text) }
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
            case .project: backend.openProjects()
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

    /// The person or section delete confirm button. Rust deletes through the
    /// `.confirm` key and a return key only cancels, so a bare return never
    /// destroys. A refusal stays inline in the snapshot; a delete posts a notice.
    public func confirmDelete() {
        let gone = snapshot.personConfirm.flatMap { id in
            snapshot.people.first { $0.id == id }.map { (id: id, name: $0.name) }
        } ?? snapshot.sectionConfirm.flatMap { id in
            snapshot.sectionGroups.lazy.flatMap(\.sections).first { $0.id == id }.map { (id: id, name: $0.name) }
        }
        sendKey(.confirm)
        guard let gone else { return }
        let stillThere = snapshot.people.contains { $0.id == gone.id }
            || snapshot.sectionGroups.contains { $0.sections.contains { $0.id == gone.id } }
        if !stillThere { notice = Notice(LF("Deleted {}", gone.name), style: .info) }
    }

    /// Cancel on a person or section delete confirmation (same as esc).
    public func cancelDelete() { sendKey(.escape) }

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

    public func assignIcon(_ slug: String?) {
        guard let target = snapshot.iconPicker?.target else { return }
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
