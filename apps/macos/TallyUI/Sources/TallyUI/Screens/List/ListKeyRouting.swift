// Turns one keystroke into a list command, independent of how it arrived.
// Mirrors the list-mode branch of `TaskListView::on_key_down` in
// the original Rust task list, plus `on_delegate_picker_key`.
//
// The search field and the composer own their own typing (SwiftUI text
// fields); they forward only the keys the Rust view intercepted there (↑/↓, ↵, esc,
// ⌘K), through `routeSearch`.

import SwiftUI

/// What the list does for one keystroke.
public enum ListKeyCommand: Equatable, Sendable {
    /// Not a list key: let it continue to the rest of the app.
    case pass
    /// A list key whose auto-repeat is ignored: swallow it.
    case swallow
    /// Send this key to the view model (`TaskListView::apply`).
    case view(TaskList.ViewKey)
    /// n: focus the composer.
    case focusComposer
    /// + or −: raise or lower the WIP cap.
    case adjustWip(Int8)
    /// ?: the shortcuts sheet (Shell).
    case toggleShortcuts
    /// tab: triage (Shell).
    case toggleTriage
    /// A key for the open delegate picker.
    case picker(TaskList.DelegatePickerKey)
    /// Several characters typed into the delegate picker at once.
    case pickerText(String)
    /// t / ⇧T: the quick date picker for the selected task's due date or
    /// hard due date.
    case datePicker(QuickDateKind)
    /// b: the block picker for the selected task.
    case blockPicker
}

/// The keys the router distinguishes, decoupled from SwiftUI's `KeyEquivalent`
/// so tests can build them.
public enum ListKeyName: Equatable, Sendable {
    case up, down, left, right, returnKey, escape, space, tab, delete, other
}

public struct ListKeyEvent: Equatable, Sendable {
    public var name: ListKeyName
    /// The characters the key produced.
    public var characters: String
    public var command: Bool
    public var control: Bool
    public var option: Bool
    public var shift: Bool
    /// An auto-repeat of a held key.
    public var isRepeat: Bool

    public init(
        _ name: ListKeyName = .other,
        characters: String = "",
        command: Bool = false,
        control: Bool = false,
        option: Bool = false,
        shift: Bool = false,
        isRepeat: Bool = false
    ) {
        self.name = name
        self.characters = characters
        self.command = command
        self.control = control
        self.option = option
        self.shift = shift
        self.isRepeat = isRepeat
    }

    /// A plain character key, such as `ListKeyEvent.char("j")`.
    public static func char(_ text: String, isRepeat: Bool = false) -> ListKeyEvent {
        ListKeyEvent(.other, characters: text, isRepeat: isRepeat)
    }

    /// Builds the event from a SwiftUI key press.
    public init(_ press: KeyPress) {
        let name: ListKeyName = switch press.key {
        case .upArrow: .up
        case .downArrow: .down
        case .leftArrow: .left
        case .rightArrow: .right
        case .return: .returnKey
        case .escape: .escape
        case .space: .space
        case .tab: .tab
        case .delete: .delete
        default:
            switch press.characters {
            case " ": .space
            case "\t": .tab
            case "\r": .returnKey
            case "\u{7f}": .delete
            default: .other
            }
        }
        self.init(
            name,
            characters: press.characters,
            command: press.modifiers.contains(.command),
            control: press.modifiers.contains(.control),
            option: press.modifiers.contains(.option),
            shift: press.modifiers.contains(.shift),
            isRepeat: press.phase == .repeat
        )
    }
}

public enum ListKeyRouting {
    /// Routes a key pressed while the list itself owns the keyboard.
    public static func routeList(_ event: ListKeyEvent, pickerOpen: Bool) -> ListKeyCommand {
        if event.command {
            return event.characters.lowercased() == "k" ? .view(.cmdK) : .pass
        }
        if event.name == .tab {
            if event.control || event.option { return .pass }
            return event.isRepeat ? .swallow : .toggleTriage
        }
        if pickerOpen { return routePicker(event) }
        // The Rust view matched the bare key name, so ⌃S snoozed; letting modified
        // letters through keeps system and Shell shortcuts working.
        if event.control || event.option { return .pass }
        if event.characters == "?" { return .toggleShortcuts }
        if event.characters == "n" { return .focusComposer }
        if event.characters == "t" || event.characters == "T" {
            return event.isRepeat ? .swallow : .datePicker(event.characters == "T" ? .deadline : .due)
        }
        if event.characters == "b" {
            return event.isRepeat ? .swallow : .blockPicker
        }
        if let delta = WipKeys.delta(event.characters) {
            return event.isRepeat ? .swallow : .adjustWip(delta)
        }
        let key: TaskList.ViewKey? = switch event.name {
        case .up: .up
        case .down: .down
        case .returnKey: .enter
        case .escape: .escape
        case .space: .start
        default:
            switch event.characters {
            case "s": .snooze
            case "x": .drop
            case "d": .delegate
            case "1": .priority(1)
            case "2": .priority(2)
            case "3": .priority(3)
            case "4": .priority(4)
            case "j": .down
            case "k": .up
            default: nil
            }
        }
        guard let key else { return .pass }
        if event.isRepeat && !key.acceptsRepeat { return .swallow }
        return .view(key)
    }

    /// `on_delegate_picker_key`: the picker owns every key but ⌘ shortcuts.
    static func routePicker(_ event: ListKeyEvent) -> ListKeyCommand {
        if event.control || event.option { return .swallow }
        let key: TaskList.DelegatePickerKey? = switch event.name {
        case .escape: .cancel
        case .returnKey: .confirm
        case .up: .prev
        case .down: .next
        case .delete: .backspace
        default: nil
        }
        if let key {
            if event.isRepeat && (key == .confirm || key == .cancel) { return .swallow }
            return .picker(key)
        }
        // Drop control characters and AppKit's function-key code points
        // (U+F700–U+F8FF: arrows, Home, F-keys), like `ch.is_control()`.
        let text = event.characters.filter { ch in
            ch.unicodeScalars.allSatisfy { scalar in
                scalar.value >= 0x20 && scalar.value != 0x7F && !(0xF700...0xF8FF).contains(scalar.value)
            }
        }
        guard !text.isEmpty else { return .swallow }
        if text.count == 1, let ch = text.first { return .picker(.char(ch)) }
        return .pickerText(String(text))
    }

    /// Keys the composer keeps from everyone else (`on_composer_key` returns
    /// before the root handler): Tab neither toggles Triage nor moves focus,
    /// which would strand the caret's state behind the other screen.
    public static func composerSwallows(_ event: ListKeyEvent) -> Bool {
        event.name == .tab && !event.command
    }

    /// Routes a key the search field did not consume: arrows still move the
    /// list, ⌘K stays in search. ↵ and esc arrive through the field's submit
    /// and cancel actions instead, so IME composition is never interrupted.
    public static func routeSearch(_ event: ListKeyEvent) -> ListKeyCommand {
        if event.command { return event.characters.lowercased() == "k" ? .view(.cmdK) : .pass }
        if event.control || event.option || event.shift { return .pass }
        switch event.name {
        case .up: return .view(.up)
        case .down: return .view(.down)
        default: return .pass
        }
    }
}

/// The WIP cap keys, shared by List and Day: `+` raises, `−` lowers. The
/// unshifted keys count too (`=` is the `+` key, and a typed hyphen or the
/// true minus sign lowers).
enum WipKeys {
    static func delta(_ characters: String) -> Int8? {
        switch characters {
        case "+", "=": 1
        case "-", "−": -1
        default: nil
        }
    }
}
