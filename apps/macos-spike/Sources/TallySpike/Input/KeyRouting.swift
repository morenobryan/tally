// Turns a keystroke into a list command, independent of how it arrived.
//
// Mirrors `on_key_down` in crates/tally-app/src/ui/task_list.rs for the list
// mode: arrows and j/k move, ↵ completes, space starts, s snoozes, x drops,
// n focuses the composer, esc clears the search. Only navigation accepts
// auto-repeat, like `ViewKey::accepts_repeat`.

import SwiftUI

/// What the list should do for one keystroke.
enum ListCommand: Equatable {
    case up, down
    case complete
    case start
    case snooze
    case drop
    case escape
    case focusComposer
    case focusSearch

    /// Whether a held key may fire this command again.
    var acceptsRepeat: Bool {
        switch self {
        case .up, .down: true
        default: false
        }
    }

    /// The backend key this command sends, when it maps to one directly.
    var listKey: ListKey? {
        switch self {
        case .up: .up
        case .down: .down
        case .start: .start
        case .snooze: .snooze
        case .drop: .drop
        case .escape: .escape
        case .complete: .enter
        case .focusComposer, .focusSearch: nil
        }
    }
}

/// The outcome of routing one keystroke while the list owns the keyboard.
enum KeyRoute: Equatable {
    /// Not a list key; let it continue to the rest of the app.
    case pass
    /// A list key whose auto-repeat is ignored; swallow it, do nothing.
    case swallow
    case run(ListCommand)
}

enum KeyRouting {
    /// Routes a key pressed while the list has focus.
    ///
    /// - Parameters:
    ///   - key: the key, as SwiftUI names it.
    ///   - characters: the characters it produced (for letter keys).
    ///   - modifiers: held modifiers.
    ///   - isRepeat: true for auto-repeat events of a held key.
    static func route(
        key: KeyEquivalent,
        characters: String,
        modifiers: EventModifiers,
        isRepeat: Bool
    ) -> KeyRoute {
        let command: ListCommand?
        if modifiers.contains(.command) {
            command = characters.lowercased() == "k" ? .focusSearch : nil
        } else if modifiers.contains(.control) || modifiers.contains(.option) {
            command = nil
        } else {
            command = plainCommand(key: key, characters: characters)
        }
        guard let command else { return .pass }
        if isRepeat && !command.acceptsRepeat { return .swallow }
        return .run(command)
    }

    private static func plainCommand(key: KeyEquivalent, characters: String) -> ListCommand? {
        switch key {
        case .upArrow: return .up
        case .downArrow: return .down
        case .return: return .complete
        case .escape: return .escape
        case .space: return .start
        default: break
        }
        switch characters {
        case "j": return .down
        case "k": return .up
        case "s": return .snooze
        case "x": return .drop
        case "n": return .focusComposer
        case " ": return .start
        default: return nil
        }
    }
}
