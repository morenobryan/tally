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
    /// + or −: raise or lower the WIP cap (not a `DayKey`: the cap is a
    /// setting, not a plan edit).
    case adjustWip(Int8)
    /// g: open today (a Day-screen jump, not a plan edit; `t` is the block
    /// kind, so today has its own key).
    case today
    /// e: the block editor for the selected block.
    case editBlock
}

public enum DayKeyRouting {
    /// `day_key_for(held_focused, key)` with Rust key names
    /// (`"enter"`, `"escape"`, `"up"`, `"down"`, single characters).
    public static func dayKey(heldFocused: Bool, unplannedFocused: Bool = false, key: String) -> DayKey? {
        // The week strip's keys work in both modes: they change the day, never
        // the focus. `alt-left` / `alt-right` are the ⌥ chords.
        switch key {
        case "left": return .prevDay
        case "right": return .nextDay
        case "alt-left": return .prevWeek
        case "alt-right": return .nextWeek
        default: break
        }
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
        if unplannedFocused {
            // `day_key_for_unplanned`: the lane's cursor, ↵ place, p or esc back,
            // h for the held lane. The timeline's editing keys stay off.
            switch key {
            case "j", "down": return .nextUnplanned
            case "k", "up": return .prevUnplanned
            case "enter": return .placeTask
            case "p": return .focusUnplanned
            case "h": return .holdSelected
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
        case "alt-up": return .shiftEarlier
        case "alt-down": return .shiftLater
        case "shift-alt-up": return .endEarlier
        case "shift-alt-down": return .endLater
        case "p": return .focusUnplanned
        case "escape": return .escape
        default: return nil
        }
    }

    /// Routes a SwiftUI key press. Keys with ⌘ or ⌃ always pass, so the
    /// shell's menu shortcuts (⌘1 list, ⌘Z undo) keep working; so does ⌥ with
    /// anything but an arrow, since ⌥← and ⌥→ page the week strip.
    public static func route(
        key: KeyEquivalent,
        characters: String,
        modifiers: EventModifiers,
        isRepeat: Bool,
        heldFocused: Bool,
        unplannedFocused: Bool = false
    ) -> DayKeyRoute {
        if modifiers.contains(.command) || modifiers.contains(.control) { return .pass }
        if !modifiers.contains(.option), let delta = WipKeys.delta(characters) {
            return isRepeat ? .swallow : .adjustWip(delta)
        }
        guard var name = keyName(key: key, characters: characters) else { return .pass }
        if name == "g", !modifiers.contains(.option) { return isRepeat ? .swallow : .today }
        if name == "e", !modifiers.contains(.option), !heldFocused, !unplannedFocused {
            return isRepeat ? .swallow : .editBlock
        }
        if modifiers.contains(.option) {
            switch name {
            case "left", "right": name = "alt-" + name
            // ⌥↑ / ⌥↓ nudge the selected block; with ⇧ only its end moves.
            case "up", "down": name = (modifiers.contains(.shift) ? "shift-alt-" : "alt-") + name
            default: return .pass
            }
        }
        guard let dayKey = dayKey(heldFocused: heldFocused, unplannedFocused: unplannedFocused, key: name) else { return .pass }
        if isRepeat && !dayKey.acceptsRepeat { return .swallow }
        return .run(dayKey)
    }

    /// The Rust name of a key.
    static func keyName(key: KeyEquivalent, characters: String) -> String? {
        switch key {
        case .return: return "enter"
        case .escape: return "escape"
        case .upArrow: return "up"
        case .downArrow: return "down"
        case .leftArrow: return "left"
        case .rightArrow: return "right"
        default: break
        }
        let lower = characters.lowercased()
        return lower.count == 1 ? lower : nil
    }
}
