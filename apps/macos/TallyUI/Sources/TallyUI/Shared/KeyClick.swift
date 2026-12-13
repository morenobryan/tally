// Clickable key labels: a click on a key the footer or the `?` reference
// shows sends that same keystroke to the key window, so the mouse runs the
// keyboard's own code path (routing, refusals, undo) and every action listed
// there has a mouse route without a second implementation per screen.

import AppKit
import SwiftUI

/// One keystroke a label names: a key ("j", "enter", "up") and its modifiers.
public struct KeyStroke: Hashable, Sendable {
    /// A named key ("enter", "escape", "tab", "space", "up", "down", "left",
    /// "right") or one lowercase character.
    public var key: String
    public var command = false
    public var option = false
    public var shift = false
    public var control = false

    public init(key: String, command: Bool = false, option: Bool = false, shift: Bool = false, control: Bool = false) {
        self.key = key
        self.command = command
        self.option = option
        self.shift = shift
        self.control = control
    }
}

/// A key label split into what a click can send: "j / ↓" is two keys and a
/// separator, "1–4" is four keys, "↑↓" is two.
public enum KeyLabel {
    public enum Segment: Hashable, Sendable {
        /// A key glyph; `stroke` is nil when a click cannot send it (the
        /// global ⌥Space hotkey lives outside the window).
        case key(String, KeyStroke?)
        /// Text between keys ("/").
        case text(String)
    }

    /// The segments of `label`, in reading order.
    public static func segments(_ label: String) -> [Segment] {
        var result: [Segment] = []
        for word in label.split(separator: " ", omittingEmptySubsequences: true).map(String.init) {
            if word == "/" {
                result.append(.text(word))
                continue
            }
            result += expand(word).map { .key($0, stroke($0)) }
        }
        return result
    }

    /// The keystrokes `label` names, in order; the first is what a click on
    /// the label as a whole sends.
    public static func strokes(_ label: String) -> [KeyStroke] {
        segments(label).compactMap {
            if case .key(_, let stroke?) = $0 { return stroke }
            return nil
        }
    }

    /// "1–4" -> 1 2 3 4; "↑↓" and "←→" -> each arrow; anything else as is.
    static func expand(_ word: String) -> [String] {
        let parts = word.split(separator: "–").map(String.init)
        if parts.count == 2, let low = Int(parts[0]), let high = Int(parts[1]), low < high, high - low < 10 {
            return (low...high).map(String.init)
        }
        let arrows: Set<Character> = ["←", "→", "↑", "↓"]
        if word.count > 1, word.allSatisfy({ arrows.contains($0) }) { return word.map(String.init) }
        return [word]
    }

    /// The keystroke one glyph names ("⇧⌥↑", "⌘K", "esc", "space"); nil when
    /// it is not a key a window can receive.
    public static func stroke(_ glyph: String) -> KeyStroke? {
        var rest = Substring(glyph)
        var stroke = KeyStroke(key: "")
        while let first = rest.first, rest.count > 1 {
            switch first {
            case "⌘": stroke.command = true
            case "⌥": stroke.option = true
            case "⇧": stroke.shift = true
            case "⌃": stroke.control = true
            default: break
            }
            guard "⌘⌥⇧⌃".contains(first) else { break }
            rest = rest.dropFirst()
        }
        let name = String(rest)
        switch name.lowercased() {
        case "↵", "return", "enter": stroke.key = "enter"
        case "esc", "escape": stroke.key = "escape"
        case "tab": stroke.key = "tab"
        case "space", L("space").lowercased():
            // ⌥Space is the global capture hotkey: the system takes it before any window.
            if stroke.option { return nil }
            stroke.key = "space"
        case "↑": stroke.key = "up"
        case "↓": stroke.key = "down"
        case "←": stroke.key = "left"
        case "→": stroke.key = "right"
        case "−": stroke.key = "-"
        default:
            guard name.count == 1, let character = name.first else { return nil }
            // "T" is ⇧T; "⌘K" is plain ⌘K, as menus spell it.
            if character.isUppercase, !stroke.command, !stroke.control { stroke.shift = true }
            stroke.key = name.lowercased()
        }
        return stroke
    }
}

/// Sends a keystroke to the key window as a key down and up, like a press.
@MainActor
public enum KeySender {
    /// Tests swap this to see what a click would send.
    public static var deliver: (KeyStroke) -> Void = send(_:)

    public static func send(_ stroke: KeyStroke) {
        guard let window = NSApp.keyWindow ?? NSApp.mainWindow else { return }
        var flags: NSEvent.ModifierFlags = []
        if stroke.command { flags.insert(.command) }
        if stroke.option { flags.insert(.option) }
        if stroke.shift { flags.insert(.shift) }
        if stroke.control { flags.insert(.control) }
        let (typed, code) = spelling(stroke.key)
        var characters = stroke.shift ? shifted(typed) : typed
        // ⌥ leaves plain letters as typed here; the screens read the key, not a dead-key glyph.
        if stroke.key == "+" { characters = "+" }
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            guard let event = NSEvent.keyEvent(
                with: type, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: characters,
                charactersIgnoringModifiers: typed, isARepeat: false, keyCode: code
            ) else { continue }
            NSApp.sendEvent(event)
        }
    }

    private static func shifted(_ typed: String) -> String {
        switch typed {
        case "/": "?"
        case "=": "+"
        default: typed.uppercased()
        }
    }

    /// The characters and virtual key code for a key name.
    static func spelling(_ key: String) -> (String, UInt16) {
        func function(_ value: Int) -> String { String(Character(UnicodeScalar(UInt16(value))!)) }
        switch key {
        case "enter": return ("\r", 36)
        case "escape": return ("\u{1b}", 53)
        case "tab": return ("\t", 48)
        case "space": return (" ", 49)
        case "up": return (function(NSUpArrowFunctionKey), 126)
        case "down": return (function(NSDownArrowFunctionKey), 125)
        case "left": return (function(NSLeftArrowFunctionKey), 123)
        case "right": return (function(NSRightArrowFunctionKey), 124)
        default:
            let codes: [Character: UInt16] = [
                "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11,
                "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21,
                "6": 22, "5": 23, "=": 24, "+": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29, "]": 30,
                "o": 31, "u": 32, "[": 33, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46,
                "/": 44, "?": 44, ".": 47, ",": 43,
            ]
            return (key, key.count == 1 ? codes[Character(key)] ?? 0 : 0)
        }
    }
}

/// A key glyph that sends its keystroke on click, with a hover cue. Glyphs a
/// window cannot receive draw the same and do nothing.
struct ClickableKeyGlyph: View {
    let glyph: String
    let stroke: KeyStroke?
    /// Runs before the keystroke (the `?` sheet closes first).
    var before: () -> Void = {}
    @State private var hovered = false

    var body: some View {
        if stroke == nil {
            // Inert: leave the click to whatever is under it.
            Text(verbatim: glyph).padding(.horizontal, 1)
        } else {
            clickable
        }
    }

    private var clickable: some View {
        Text(verbatim: glyph)
            .padding(.horizontal, 1)
            .background(RoundedRectangle(cornerRadius: 3, style: .continuous)
                .fill(hovered ? PaperInk.hover : .clear))
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .onTapGesture { KeyClick.run(stroke, before: before) }
    }
}

@MainActor
enum KeyClick {
    /// How long the visible screen gets to take the keyboard back before the
    /// key is sent: a focus change lands on SwiftUI's next update, not at once.
    static let settle: TimeInterval = 0.05

    /// Sends `stroke` after `before`. A closed sheet hands the keyboard to the
    /// shell, not the screen, and a click can leave it elsewhere too, so the
    /// visible screen reclaims it first (`ScreenFocus`), then the key goes.
    static func run(_ stroke: KeyStroke?, before: () -> Void = {}) {
        guard let stroke else { return }
        before()
        DispatchQueue.main.async {
            ScreenFocus.reclaim()
            DispatchQueue.main.asyncAfter(deadline: .now() + settle) { KeySender.deliver(stroke) }
        }
    }
}
