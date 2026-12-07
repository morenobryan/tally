// The menu bar (app.rs `install_menu`), as SwiftUI commands. The app adds
// `.commands { ShellCommands() }` to its main scene; the commands act on the
// key window's ShellView through the `tallyShell` focused value, falling back
// to the last shell shown (ShellRegistry), resolved when the command runs.
//
// Refresh: SwiftUI applies a changed Commands body to the NSMenu lazily, when
// the menu next opens; key equivalents in between used the stale enabled
// state (⌘Z stayed disabled after the first undoable change). ShellRegistry
// refreshes the menus before each command-key press (`MenuRefresher`).
//
// Placement: Undo and Redo replace the Edit menu's pair so text fields keep
// native undo; everything else sits in the Tally menu in the original order.

import AppKit
import SwiftUI

/// The ⌘ digits follow the sidebar's fixed rows top to bottom: ⌘1 Today,
/// ⌘2 Inbox, ⌘3 All tasks, ⌘4 Day, ⌘5 Focus, ⌘6 Waiting. Triage has no key
/// (it is Tab on the list), and ⌘7 and up are unbound.
public enum ShellShortcuts {
    /// What a digit opens: a list filter or a screen.
    public enum Target: Equatable, Sendable {
        case filter(SidebarKind)
        case mode(AppMode)
    }

    /// Each bound digit and what it opens, in digit order.
    public static let targets: [(digit: Int, target: Target)] = [
        (1, .filter(.today)), (2, .filter(.inbox)), (3, .filter(.all)),
        (4, .mode(.day)), (5, .mode(.focus)), (6, .mode(.waiting)),
    ]

    /// What a ⌘ digit opens; nil for an unbound digit.
    public static func target(forDigit digit: Int) -> Target? {
        targets.first { $0.digit == digit }?.target
    }

    /// "⌘4" for what `target` opens, or nil when it has no digit.
    public static func label(for target: Target) -> String? {
        targets.first { $0.target == target }.map { "⌘\($0.digit)" }
    }
}

public struct ShellCommands: Commands {
    @FocusedValue(\.tallyShell) private var shell: ShellModel?
    @ObservedObject private var registry = ShellRegistry.shared
    /// The Focus picker is filtering: its text owns ⌘Z.
    @FocusedValue(\.focusPickerFiltering) private var focusPickerFiltering: Bool?
    @AppStorage(CompletionSound.defaultsKey) private var completionSound = true

    public init() {}

    /// The key window's shell, else the last one shown.
    private var target: ShellModel? { shell ?? ShellRegistry.shared.active }
    /// The snapshot the menu's enabled and checked states follow.
    private var state: ShellSnapshot? { registry.snapshot }

    public var body: some Commands {
        CommandGroup(replacing: .undoRedo) {
            Button(L("Undo")) { journal(undo: true) }
                .keyboardShortcut("z", modifiers: .command)
                .disabled(!(state?.canUndo ?? false) && !Self.textFieldFocused || focusPickerFiltering == true)
            Button(L("Redo")) { journal(undo: false) }
                .keyboardShortcut("z", modifiers: [.command, .shift])
                .disabled(!(state?.canRedo ?? false) && !Self.textFieldFocused || focusPickerFiltering == true)
        }
        CommandGroup(before: .toolbar) {
            Toggle(L("Show Snoozed"), isOn: Binding(
                get: { state?.showSnoozed ?? false },
                set: { _ in target?.backend.toggleShowSnoozed() }
            ))
            .keyboardShortcut("s", modifiers: [.command, .shift])
        }
        CommandGroup(after: .appInfo) {
            Divider()
            filter(L("Show Today"), .today, key: "1")
            filter(L("Show Inbox"), .inbox, key: "2")
            filter(L("Show All Tasks"), .all, key: "3")
            screen(L("Show Day"), .day, key: "4")
            screen(L("Show Focus"), .focus, key: "5")
            screen(L("Show Waiting"), .waiting, key: "6")
            screen(L("Show Triage"), .triage, key: nil)
            Button(L("Capture…")) { target?.backend.capture() }
                .keyboardShortcut("n", modifiers: [.command, .shift])
            Button(L("Back Up Vault")) { target?.backend.backUp(isRepeat: Self.isRepeat) }
                .keyboardShortcut("b", modifiers: [.command, .shift])
            Button(L("Keyboard Shortcuts")) { target?.toggleShortcuts() }
                .keyboardShortcut("/", modifiers: .command)
            Divider()
            Picker(L("Appearance"), selection: Binding(
                get: { state?.themeMode ?? .system },
                set: { target?.backend.setAppearance($0) }
            )) {
                ForEach(ThemeMode.allCases, id: \.self) { mode in
                    Text(mode.label).tag(mode)
                }
            }
            Toggle(L("Sound on Complete"), isOn: $completionSound)
        }
    }

    private func filter(_ title: String, _ kind: SidebarKind, key: KeyEquivalent) -> some View {
        Button(title) { target?.backend.chooseSidebar(kind) }
            .keyboardShortcut(key, modifiers: .command)
    }

    @ViewBuilder
    private func screen(_ title: String, _ mode: AppMode, key: KeyEquivalent?) -> some View {
        let button = Button(title) { target?.backend.showMode(mode) }
        if let key {
            button.keyboardShortcut(key, modifiers: .command)
        } else {
            button
        }
    }

    /// Undo / Redo: a focused text field undoes its own typing; otherwise the
    /// journal does, ignoring auto-repeat (`undo_action`, `undo_shortcut`).
    private func journal(undo: Bool) {
        // The capture panel is key: an empty draft forwards to the journal
        // (`undo_keys_available`); otherwise the field undoes its typing.
        if let capture = registry.capture, capture.isKey, capture.undoKeysAvailable {
            if undo { capture.undo(isRepeat: Self.isRepeat) } else { capture.redo(isRepeat: Self.isRepeat) }
            return
        }
        if Self.textFieldFocused {
            // AppKit: SwiftUI has no way to send Undo to the focused field's own
            // undo manager once the Edit menu's pair is replaced.
            NSApp.sendAction(Selector((undo ? "undo:" : "redo:")), to: nil, from: nil)
            return
        }
        guard let shell = target else { return }
        if undo { shell.backend.undo(isRepeat: Self.isRepeat) } else { shell.backend.redo(isRepeat: Self.isRepeat) }
    }

    /// Whether the key event that triggered a command is an auto-repeat
    /// (`native_key_is_repeat`).
    // AppKit: SwiftUI command actions do not expose the triggering key event.
    static var isRepeat: Bool {
        guard let event = NSApp.currentEvent, event.type == .keyDown else { return false }
        return event.isARepeat
    }

    // AppKit: SwiftUI cannot tell a command which control is first responder.
    static var textFieldFocused: Bool {
        NSApp.keyWindow?.firstResponder is NSText
    }
}
