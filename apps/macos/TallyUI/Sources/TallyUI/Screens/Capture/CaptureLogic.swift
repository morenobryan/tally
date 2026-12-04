// The overlay's UI-side rules, free of windows so they can be unit tested.
// Ported from the original Rust app: `CaptureRequests` and `should_prewarm`
// (app.rs), `CaptureState::submit`, `single_line`, `on_key_down` and
// `undo_keys_available` (ui/capture_overlay.rs). No domain rules live here:
// filing, parsing and the journal are the backend's.

import Foundation

/// One request to show the overlay (`CaptureEvent::Hotkey` / `::Local`).
public enum CaptureRequest: Equatable, Sendable {
    /// The global hotkey; `eventTime` is the Carbon event time, for latency probes.
    case hotkey(eventTime: TimeInterval)
    /// ⌘⇧N or the `Capture…` menu item.
    case local

    var isLocal: Bool { self == .local }
}

/// Coalesces global wakes only: a queued hotkey wake absorbs further presses
/// until it is processed, while local requests are always delivered
/// (`CaptureRequests` in app.rs).
@MainActor
final class CaptureRequestQueue {
    private var hotkeyPending = false
    private let schedule: (@escaping @MainActor () -> Void) -> Void
    private let deliver: (CaptureRequest) -> Void

    /// `schedule` defers delivery (the main queue in the app; manual in tests).
    init(
        schedule: @escaping (@escaping @MainActor () -> Void) -> Void = { work in
            DispatchQueue.main.async { MainActor.assumeIsolated { work() } }
        },
        deliver: @escaping (CaptureRequest) -> Void
    ) {
        self.schedule = schedule
        self.deliver = deliver
    }

    func hotkey(eventTime: TimeInterval) {
        guard !hotkeyPending else { return }
        hotkeyPending = true
        let deliver = deliver
        schedule { deliver(.hotkey(eventTime: eventTime)) }
    }

    func local() {
        let deliver = deliver
        schedule { deliver(.local) }
    }

    /// Called when a hotkey request is taken off the queue.
    func acknowledgeHotkey() {
        hotkeyPending = false
    }
}

/// `should_prewarm`: only when no panel is ready and none is on screen.
func shouldPrewarm(ready: AnyObject?, visible: AnyObject?) -> Bool {
    ready == nil && visible == nil
}

/// Replaces line and paragraph separators and tabs with spaces, so pasted
/// text stays one line with its words apart (`single_line`).
func singleLine(_ text: String) -> String {
    let separators: Set<Character> = ["\r", "\n", "\r\n", "\u{0B}", "\u{0C}", "\u{85}", "\u{2028}", "\u{2029}", "\t"]
    guard text.contains(where: { separators.contains($0) }) else { return text }
    // Swift treats "\r\n" as one Character, so CRLF becomes one space like Rust.
    return String(text.map { separators.contains($0) ? " " : $0 })
}

/// Result of `CaptureState::submit`.
enum CaptureSubmitOutcome: Equatable {
    /// Nothing filed: composing, or blank. The draft is untouched.
    case ignored
    /// Filed durably: clear the draft and close.
    case filed
    /// The backend refused; keep the exact draft and show the message.
    case refused(String)
}

/// The single gate through which text can become a task.
@MainActor
func submitCapture(text: String, isComposing: Bool, backend: CaptureBackend) -> CaptureSubmitOutcome {
    if isComposing || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        return .ignored
    }
    do {
        try backend.capture(text)
        return .filed
    } catch let error as BackendError {
        return .refused(error.message)
    } catch {
        return .refused(String(describing: error))
    }
}

/// A key press, reduced to what the overlay's routing looks at.
struct CaptureKey: Equatable {
    enum Name: Equatable { case returnKey, escape, character(String), other }
    var name: Name
    var command = false
    var shift = false
    var option = false
    var control = false
    var isRepeat = false
}

/// What the overlay does with a key press.
enum CaptureKeyAction: Equatable {
    /// File the draft (`submit`).
    case submit
    /// Close without filing (`finish`).
    case cancel
    /// Forward ⌘Z / ⌘⇧Z to the shared app's journal.
    case undo(isRepeat: Bool)
    case redo(isRepeat: Bool)
    /// Consume the key and do nothing.
    case swallow
    /// Not the overlay's: let the field editor (or the menu) handle it.
    case passThrough
}

/// The overlay's own key routing, consulted before the field editor's
/// default handling. Typing, arrows, word moves and ⌫ stay native.
enum CaptureKeyRouter {
    /// `undo_keys_available`: an empty draft with no composition hands
    /// ⌘Z/⌘⇧Z to Tally's journal; otherwise they belong to the editor.
    static func undoKeysAvailable(text: String, isComposing: Bool) -> Bool {
        text.isEmpty && !isComposing
    }

    static func route(
        _ key: CaptureKey, text: String, isComposing: Bool, canUndo: Bool, canRedo: Bool
    ) -> CaptureKeyAction {
        // An input method owns every key while composing.
        if isComposing { return .passThrough }
        if key.command, !key.option, !key.control, case .character(let c) = key.name, c.lowercased() == "z" {
            guard undoKeysAvailable(text: text, isComposing: isComposing) else { return .passThrough }
            if key.shift {
                return canRedo ? .redo(isRepeat: key.isRepeat) : .passThrough
            }
            return canUndo ? .undo(isRepeat: key.isRepeat) : .passThrough
        }
        let modified = key.command || key.option || key.control
        switch key.name {
        case .returnKey:
            // A modified ↵ is ignored; swallowing it also stops ⌥↵/⌃↵ from
            // inserting a line break into the single-line field.
            if modified || key.isRepeat { return .swallow }
            return .submit
        case .escape:
            return modified ? .passThrough : .cancel
        default:
            return .passThrough
        }
    }
}
