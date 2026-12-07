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

/// The ⌘ digits that open screens: ⌘1 List, ⌘2 Day, ⌘3 Focus, ⌘4 Waiting.
/// Triage has no key (it is Tab on the list), and ⌘5 and up are unbound.
public enum ShellShortcuts {
    /// Each bound digit and the screen it opens, in digit order.
    public static let screens: [(digit: Int, mode: AppMode)] = [
        (1, .list), (2, .day), (3, .focus), (4, .waiting),
    ]

    /// The screen a ⌘ digit opens; nil for an unbound digit.
    public static func mode(forDigit digit: Int) -> AppMode? {
        screens.first { $0.digit == digit }?.mode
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
            screen(L("Show List"), .list, key: "1")
            screen(L("Show Day"), .day, key: "2")
            screen(L("Show Focus"), .focus, key: "3")
            screen(L("Show Waiting"), .waiting, key: "4")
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
