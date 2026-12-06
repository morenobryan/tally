// What the capture overlay needs from the app, mirroring TallyApp in
// tally-shell's `Shell`: `capture(text, None)`, `can_undo`, `can_redo`,
// `undo_shortcut(repeat)`, `redo_shortcut(repeat)`.
//
// The real app adapts this over the Rust bridge; `MockCaptureBackend`
// behaves like the Rust app for development and tests.

import Foundation

@MainActor
public protocol CaptureBackend: AnyObject {
    /// Files one line of capture text, exactly as typed (Rust trims and parses
    /// the tokens). Throws `BackendError` with the finished, translated message
    /// for the notice, e.g. `Too long: 612 characters, limit 500. Shorten it and press return.`.
    func capture(_ text: String) throws

    /// The one-line preview of what `text` would file ("P2 · due Fri · Work"),
    /// from the capture parser: only recognised tokens, nothing filed. Empty
    /// when the line names nothing.
    /// Runs on a worker thread (the capture panel keeps the main actor free).
    nonisolated func preview(_ text: String) -> String

    /// Whether the journal has an entry that can be undone.
    var canUndo: Bool { get }
    /// Whether the journal has an undone entry that can be redone.
    var canRedo: Bool { get }

    /// `undo_shortcut`: ignores an auto-repeated press or an open app-level
    /// text editor, otherwise undoes. Returns whether anything was undone.
    @discardableResult
    func undoShortcut(isRepeat: Bool) -> Bool

    /// `redo_shortcut`, the mirror of `undoShortcut`.
    @discardableResult
    func redoShortcut(isRepeat: Bool) -> Bool
}

public extension CaptureBackend {
    nonisolated func preview(_ text: String) -> String { "" }
}

/// An in-memory stand-in for the Rust app: files titles into a list with a
/// journal, refuses like tally-core (empty after trimming, over 500 characters),
/// and can be told to refuse the next capture (a full disk, a locked store).
@MainActor
public final class MockCaptureBackend: CaptureBackend, ObservableObject {
    /// Filed titles, oldest first, exactly as sent.
    @Published public private(set) var captured: [String] = []
    /// Undone captures waiting for redo, most recent last.
    @Published public private(set) var redoStack: [String] = []
    /// The app-level notice the last undo or redo would show in the list
    /// (`Undid: …`), like `TallyApp.notice`. The overlay never shows it.
    @Published public private(set) var lastNotice: String?
    /// When set, the next `capture` fails with this reason (then clears).
    public var refuseNext: String?
    /// Every undo/redo call, for tests: (`"undo"`|`"redo"`, isRepeat).
    public private(set) var shortcutCalls: [(String, Bool)] = []

    /// `MAX_TITLE_GRAPHEMES` in tally-core.
    public static let maxTitleGraphemes = 500

    public init(captured: [String] = []) {
        self.captured = captured
    }

    public func capture(_ text: String) throws {
        // Filing is a new mutation, so earlier undo feedback is stale.
        lastNotice = nil
        if let reason = refuseNext {
            refuseNext = nil
            throw BackendError(message: reason)
        }
        let title = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty {
            throw BackendError(message: L("Add a title, then try again."))
        }
        if title.count > Self.maxTitleGraphemes {
            throw BackendError(message: LF(
                "Too long: {} characters, limit {}. Shorten it and press return.",
                String(title.count), String(Self.maxTitleGraphemes)
            ))
        }
        captured.append(text)
        redoStack.removeAll()
    }

    /// A small stand-in for the parser's preview: `!p1`..`!p3`, `/deep`,
    /// `/reactive`, `~today|tomorrow|<weekday>` and `@project`; any other
    /// sigil word stays in the title and is not previewed.
    public nonisolated func preview(_ text: String) -> String {
        var parts: [String] = []
        var project: String?
        var titleWords = 0
        let weekdays = ["mon": "Mon", "tue": "Tue", "wed": "Wed", "thu": "Thu", "fri": "Fri", "sat": "Sat", "sun": "Sun"]
        for token in text.split(whereSeparator: \.isWhitespace).map(String.init) {
            let body = String(token.dropFirst()).lowercased()
            switch token.first {
            case "!" where ["p1", "p2", "p3"].contains(body): parts.append(body.uppercased())
            case "!" where body == "p4": break
            case "/" where body == "deep": parts.append(L("Deep"))
            case "/" where body == "reactive": parts.append(L("Reactive"))
            case "~" where body == "today": parts.append(LF("due {}", L("today")))
            case "~" where body == "tomorrow": parts.append(LF("due {}", L("tomorrow")))
            case "~" where weekdays[body] != nil: parts.append(LF("due {}", weekdays[body] ?? ""))
            case "@" where !body.isEmpty: project = String(token.dropFirst()).capitalized
            default: titleWords += 1
            }
        }
        guard titleWords > 0, !parts.isEmpty || project != nil else { return "" }
        parts.append(project ?? L("Inbox"))
        return parts.joined(separator: " · ")
    }

    public var canUndo: Bool { !captured.isEmpty }
    public var canRedo: Bool { !redoStack.isEmpty }

    public func undoShortcut(isRepeat: Bool) -> Bool {
        shortcutCalls.append(("undo", isRepeat))
        guard !isRepeat, let last = captured.popLast() else { return false }
        redoStack.append(last)
        lastNotice = LF("Undid: {}", "capture task")
        return true
    }

    public func redoShortcut(isRepeat: Bool) -> Bool {
        shortcutCalls.append(("redo", isRepeat))
        guard !isRepeat, let next = redoStack.popLast() else { return false }
        captured.append(next)
        lastNotice = LF("Redid: {}", "capture task")
        return true
    }
}
