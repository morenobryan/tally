// What the capture overlay needs from the app, mirroring TallyApp in
// crates/tally-app/src/app.rs: `capture(text, None)`, `can_undo`, `can_redo`,
// `undo_shortcut(repeat)`, `redo_shortcut(repeat)`.
//
// The real app adapts this over the Rust bridge in wave 2; `MockCaptureBackend`
// behaves like the Rust app for development and tests.

import Foundation

@MainActor
public protocol CaptureBackend: AnyObject {
    /// Files one line of capture text, exactly as typed (Rust trims and parses
    /// the tokens). Throws `BackendError` with the finished, translated message
    /// for the notice, e.g. `could not capture the task: a task title is required`.
    func capture(_ text: String) throws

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

/// An in-memory stand-in for the Rust app: files titles into a list with a
/// journal, refuses like tally-core (empty after trimming, over 500 graphemes),
/// and can be told to refuse the next capture (a full disk, a locked store).
@MainActor
public final class MockCaptureBackend: CaptureBackend, ObservableObject {
    /// Filed titles, oldest first, exactly as sent.
    @Published public private(set) var captured: [String] = []
    /// Undone captures waiting for redo, most recent last.
    @Published public private(set) var redoStack: [String] = []
    /// The app-level notice the last undo or redo would show in the list
    /// (`undid: …`), like `TallyApp.notice`. The overlay never shows it.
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
            throw BackendError(message: LF("could not capture the task: {}", reason))
        }
        let title = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty {
            throw BackendError(message: LF("could not capture the task: {}", L("a task title is required")))
        }
        if title.count > Self.maxTitleGraphemes {
            throw BackendError(message: LF(
                "could not capture the task: {}",
                LF("title is {} graphemes; the maximum is {}", String(title.count), String(Self.maxTitleGraphemes))
            ))
        }
        captured.append(text)
        redoStack.removeAll()
    }

    public var canUndo: Bool { !captured.isEmpty }
    public var canRedo: Bool { !redoStack.isEmpty }

    public func undoShortcut(isRepeat: Bool) -> Bool {
        shortcutCalls.append(("undo", isRepeat))
        guard !isRepeat, let last = captured.popLast() else { return false }
        redoStack.append(last)
        lastNotice = LF("undid: {}", "capture task")
        return true
    }

    public func redoShortcut(isRepeat: Bool) -> Bool {
        shortcutCalls.append(("redo", isRepeat))
        guard !isRepeat, let next = redoStack.popLast() else { return false }
        captured.append(next)
        lastNotice = LF("redid: {}", "capture task")
        return true
    }
}
