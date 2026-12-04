// The menu bar (app.rs `install_menu`), as SwiftUI commands. The app adds
// `.commands { ShellCommands() }` to its main scene; the commands act on the
// key window's ShellView through the `tallyShell` focused value, falling back
// to the last shell shown (ShellRegistry); with no shell at all (the startup
// error window) they are disabled.
//
// Placement: Undo and Redo replace the Edit menu's pair so text fields keep
// native undo; everything else sits in the Tally menu in GPUI's order.

import AppKit
import SwiftUI

public struct ShellCommands: Commands {
    @FocusedValue(\.tallyShell) private var shell: ShellModel?
    @ObservedObject private var registry = ShellRegistry.shared

    public init() {}

    /// The key window's shell, else the last one shown.
    private var target: ShellModel? { shell ?? registry.active }
    /// The snapshot the menu's enabled and checked states follow.
    private var state: ShellSnapshot? { registry.snapshot }

    public var body: some Commands {
        CommandGroup(replacing: .undoRedo) {
            Button(L("Undo")) { journal(undo: true) }
                .keyboardShortcut("z", modifiers: .command)
                .disabled(!(state?.canUndo ?? false) && !Self.textFieldFocused)
            Button(L("Redo")) { journal(undo: false) }
                .keyboardShortcut("z", modifiers: [.command, .shift])
                .disabled(!(state?.canRedo ?? false) && !Self.textFieldFocused)
        }
        CommandGroup(after: .appInfo) {
            Divider()
            screen(L("Show List"), .list, key: "1")
            screen(L("Show Day"), .day, key: "2")
            screen(L("Show Calendar"), .calendar, key: "3")
            screen(L("Show Focus"), .focus, key: "4")
            screen(L("Show Overview"), .overview, key: "5")
            screen(L("Show Waiting"), .waiting, key: "6")
            screen(L("Show Triage"), .triage, key: nil)
            Button(L("Capture…")) { target?.backend.capture() }
                .keyboardShortcut("n", modifiers: [.command, .shift])
                .disabled(target == nil)
            Button(L("Back Up Vault")) { target?.backend.backUp(isRepeat: Self.isRepeat) }
                .keyboardShortcut("b", modifiers: [.command, .shift])
                .disabled(target == nil)
            Button(L("Keyboard Shortcuts")) { target?.toggleShortcuts() }
                .keyboardShortcut("/", modifiers: .command)
                .disabled(target == nil)
            Divider()
            Picker(L("Appearance"), selection: Binding(
                get: { state?.themeMode ?? .system },
                set: { target?.backend.setAppearance($0) }
            )) {
                ForEach(ThemeMode.allCases, id: \.self) { mode in
                    Text(mode.label).tag(mode)
                }
            }
            .disabled(target == nil)
        }
    }

    @ViewBuilder
    private func screen(_ title: String, _ mode: AppMode, key: KeyEquivalent?) -> some View {
        let button = Button(title) { target?.backend.showMode(mode) }.disabled(target == nil)
        if let key {
            button.keyboardShortcut(key, modifiers: .command)
        } else {
            button
        }
    }

    /// Undo / Redo: a focused text field undoes its own typing; otherwise the
    /// journal does, ignoring auto-repeat (`undo_action`, `undo_shortcut`).
    private func journal(undo: Bool) {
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
