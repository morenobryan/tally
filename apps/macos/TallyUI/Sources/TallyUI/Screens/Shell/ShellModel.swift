// The shell's own UI state on top of its backend: the shortcut sheet, the
// sidebar width and the task-drag session. Screens inside the shell read it
// with `@Environment(ShellModel.self)`; ShellCommands reads it as a focused
// scene value.

import AppKit
import CoreTransferable
import Observation
import SwiftUI
import UniformTypeIdentifiers

@MainActor
@Observable
public final class ShellModel {
    public let backend: any ShellBackend
    /// Whether the keyboard reference covers the window (`shortcuts_open`).
    public var shortcutsOpen = false
    /// The sidebar width in points, before the 55 % window cap.
    public internal(set) var sidebarWidth: Double
    /// Set by the List screen while one of its rows is being dragged, so the
    /// sidebar can show its drop targets (`cx.has_active_drag()`).
    public var taskDragActive = false

    public init(backend: any ShellBackend) {
        self.backend = backend
        sidebarWidth = backend.loadSidebarWidth()
    }

    public var snapshot: ShellSnapshot { backend.snapshot }

    /// The Now strip the List, Focus and Waiting headers draw (`ShellSnapshot.nowStrip`).
    public var nowStrip: NowStrip { backend.snapshot.nowStrip }

    /// ⌘/ and the menu item (`toggle_shortcuts`).
    public func toggleShortcuts() { shortcutsOpen.toggle() }

    /// Keys that reach the shell once the screen under it passed. Returns
    /// whether the shell consumed the key.
    ///
    /// - A plain key dismisses undo/redo feedback; menu chords (⌘, ⌃) keep it
    ///   (`clear_app_notice`).
    /// - While the reference is open, `?` or esc closes it and every other key
    ///   is swallowed.
    /// - tab toggles Triage; `?` opens the reference on every screen.
    @discardableResult
    public func keyDown(_ event: ListKeyEvent, textEditing: Bool = false) -> Bool {
        // A focused text field owns its typing: `?`, `+` and `-` are text there.
        if textEditing, !event.command, !event.control { return false }
        let chord = event.command || event.control
        if !chord { backend.clearNotice() }
        if shortcutsOpen {
            if event.name == .escape || event.characters == "?" { shortcutsOpen = false }
            return true
        }
        if event.name == .tab, !chord, !event.option, !event.shift {
            backend.toggleTriage()
            return true
        }
        if event.characters == "?", !chord {
            shortcutsOpen = true
            return true
        }
        return false
    }

    /// Call when a task drag starts (List screen) and when it ends.
    public func beginTaskDrag() { taskDragActive = true }
    public func endTaskDrag() { taskDragActive = false }

    func resizeSidebar(start: Double, delta: Double, windowWidth: Double) {
        sidebarWidth = SidebarWidth.forDrag(start: start, delta: delta, windowWidth: windowWidth)
    }

    func finishSidebarResize() { backend.saveSidebarWidth(sidebarWidth) }
}

/// Sidebar width bounds and persistence format (task_list.rs).
public enum SidebarWidth {
    public static let minimum = 150.0
    public static let maximum = 440.0
    public static let standard = Double(PaperInk.sidebarWidth)

    /// `sidebar_width_for_drag`: the new width for a drag of `delta` points.
    public static func forDrag(start: Double, delta: Double, windowWidth: Double) -> Double {
        let cap = min(max(windowWidth * 0.55, minimum), maximum)
        return min(max(start + delta, minimum), cap)
    }

    /// `parse_sidebar_width`: a stored preference, or 208 when unreadable.
    public static func parse(_ stored: String) -> Double {
        guard let value = Double(stored.trimmingCharacters(in: .whitespacesAndNewlines)), value.isFinite else {
            return standard
        }
        return min(max(value, minimum), maximum)
    }

    /// The width actually drawn: never more than 55 % of the window (`max_w(relative(0.55))`).
    public static func displayed(_ width: Double, windowWidth: Double) -> Double {
        min(width, windowWidth * 0.55)
    }
}

// MARK: - Task drags

// `UTType.tallyTask` ("dev.tally.task") is declared once, in
// Screens/List/ListDrag.swift, with the canonical payload `TaskList.DraggedTask`.

/// The shell's view of a dragged task. It decodes the same JSON as
/// `TaskList.DraggedTask` (`{"id": …, "title": …}`), so a row dragged from the
/// list drops on the sidebar with either type.
public struct TaskDragItem: Codable, Hashable, Sendable, Transferable {
    public let taskID: String

    public init(taskID: String) { self.taskID = taskID }

    private enum CodingKeys: String, CodingKey {
        case taskID = "id"
    }

    public static var transferRepresentation: some TransferRepresentation {
        CodableRepresentation(contentType: .tallyTask)
    }
}

// MARK: - Menu targets

/// The shell the menus act on and its latest snapshot. ShellView keeps it
/// current. It is an ObservableObject because Commands re-evaluate on
/// `@ObservedObject` changes but, in practice, not on Observation reads (and
/// `@FocusedValue` alone did not reach the menu in testing). It also lets the
/// menus reach the window when it is not key (the capture panel is key, or
/// the app is inactive), as the original Rust actions did.
@MainActor
public final class ShellRegistry: ObservableObject {
    public static let shared = ShellRegistry()
    @Published public private(set) var active: ShellModel?
    @Published public private(set) var snapshot: ShellSnapshot?
    /// Whether the menus' Undo / Redo can reach the journal (`ShellBackend.canUndo`).
    /// Followed here rather than through ShellView, so a text field taking the
    /// keyboard re-validates the menus without redrawing the window.
    @Published public private(set) var canUndo = false
    @Published public private(set) var canRedo = false
    /// The app's global capture panel, so Undo/Redo from the menu reach the
    /// journal while the panel is key and its draft is empty.
    public weak var capture: CaptureController?

    func register(_ model: ShellModel) {
        MenuRefresher.install()
        if active !== model {
            active = model
            followUndo(of: model)
        }
        publish(model)
    }

    func publish(_ model: ShellModel) {
        guard active === model else { return }
        let next = model.snapshot
        if snapshot != next { snapshot = next }
    }

    /// Publishes the active shell's undo availability now and after every
    /// change to what it depends on.
    private func followUndo(of model: ShellModel) {
        guard active === model else { return }
        let (undo, redo) = withObservationTracking {
            (model.backend.canUndo, model.backend.canRedo)
        } onChange: { [weak self, weak model] in
            // Called before the change lands: read again on the next turn.
            Task { @MainActor in
                guard let self, let model else { return }
                self.followUndo(of: model)
            }
        }
        if canUndo != undo { canUndo = undo }
        if canRedo != redo { canRedo = redo }
    }
}

// MARK: - Focused value for menus

public struct ShellFocusedKey: FocusedValueKey {
    public typealias Value = ShellModel
}

public extension FocusedValues {
    /// The shell of the key window, for ShellCommands.
    var tallyShell: ShellModel? {
        get { self[ShellFocusedKey.self] }
        set { self[ShellFocusedKey.self] = newValue }
    }
}

/// Brings the menu bar's enabled states up to date before AppKit matches a
/// command-key press against it.
// AppKit: SwiftUI pushes Commands changes into NSMenu only from the menu's
// `menuNeedsUpdate`, which a key equivalent does not trigger; without this,
// ⌘Z / ⇧⌘Z kept the enabled state from launch.
@MainActor
enum MenuRefresher {
    private static var monitor: Any?

    static func install() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            if event.modifierFlags.contains(.command) { refresh() }
            return event
        }
    }

    static func refresh() {
        for item in NSApp.mainMenu?.items ?? [] {
            guard let submenu = item.submenu else { continue }
            submenu.delegate?.menuNeedsUpdate?(submenu)
        }
    }
}
