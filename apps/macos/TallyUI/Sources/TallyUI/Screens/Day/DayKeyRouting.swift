// Turns a keystroke into a Day key. Mirrors `day_key_for` in
// tally-viewmodel and the repeat filter in task_list.rs `on_day_key`.

import SwiftUI

/// The outcome of routing one keystroke while the Day screen owns the keys.
public enum DayKeyRoute: Equatable, Sendable {
    /// Not a Day key; let it continue (menus, ⌘1, other screens).
    case pass
    /// A Day key whose auto-repeat is ignored: swallow it.
    case swallow
    case run(DayKey)
}

public enum DayKeyRouting {
    /// `day_key_for(held_focused, key)` with Rust key names
    /// (`"enter"`, `"escape"`, `"up"`, `"down"`, single characters).
    public static func dayKey(heldFocused: Bool, key: String) -> DayKey? {
        if heldFocused {
            switch key {
            case "h": return .holdSelected
            case "j", "down": return .nextHeld
            case "k", "up": return .prevHeld
            case "s": return .resolveSwap
            case "f": return .resolveDefer
            case "x": return .resolveDismiss
            case "escape": return .escape
            default: return nil
            }
        }
        switch key {
        case "a": return .acceptAll
        case "enter": return .acceptBlock
        case "j": return .nextTask
        case "k": return .prevTask
        case "down", "]": return .nextBlock
        case "up", "[": return .prevBlock
        case "t": return .cycleKind
        case "u": return .unplanTask
        case "c": return .toggleFlexibility
        case "h": return .holdSelected
        case "n": return .newBlock
        case "d": return .deleteBlock
        case "escape": return .escape
        default: return nil
        }
    }

    /// Routes a SwiftUI key press. Keys with ⌘, ⌃ or ⌥ always pass, so the
    /// shell's menu shortcuts (⌘1 list, ⌘Z undo) keep working.
    public static func route(
        key: KeyEquivalent,
        characters: String,
        modifiers: EventModifiers,
        isRepeat: Bool,
        heldFocused: Bool
    ) -> DayKeyRoute {
        if modifiers.contains(.command) || modifiers.contains(.control) || modifiers.contains(.option) {
            return .pass
        }
        guard let name = keyName(key: key, characters: characters),
              let dayKey = dayKey(heldFocused: heldFocused, key: name) else { return .pass }
        if isRepeat && !dayKey.acceptsRepeat { return .swallow }
        return .run(dayKey)
    }

    /// The Rust (GPUI) name of a key.
    static func keyName(key: KeyEquivalent, characters: String) -> String? {
        switch key {
        case .return: return "enter"
        case .escape: return "escape"
        case .upArrow: return "up"
        case .downArrow: return "down"
        default: break
        }
        let lower = characters.lowercased()
        return lower.count == 1 ? lower : nil
    }
}
