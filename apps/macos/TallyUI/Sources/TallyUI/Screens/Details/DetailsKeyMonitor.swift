// How keys reach `DetailsEditor.handle(_:isRepeat:)`.
//
// AppKit: SwiftUI's `onKeyPress` only sees keys the focused text field leaves
// alone, and the field editor consumes Tab, ↵, esc and the arrows before
// SwiftUI is asked. The original Rust modal took every key first (`on_key_down` on the
// modal), so this uses an `NSEvent` local monitor, which sees each keyDown for
// the window before the responder chain. It steps aside while a text view holds
// IME marked text, so composition keys (↵, esc, arrows) reach the input method.

import AppKit
import SwiftUI

// AppKit: SwiftUI exposes no IME composition state; the field editor
// (an NSTextView) does.
/// Whether the window's first responder is a text view holding marked text.
@MainActor
func detailsIsComposing(_ window: NSWindow?) -> Bool {
    (window?.firstResponder as? NSTextView)?.hasMarkedText() ?? false
}

// AppKit: SwiftUI cannot tell whether a TextField really holds the first
// responder; @FocusState can keep a value AppKit has already dropped.
/// Whether the window's first responder is a text view (a field editor or
/// the notes editor), so typing lands in a control.
@MainActor
func detailsHasTextResponder(_ window: NSWindow?) -> Bool {
    window?.firstResponder is NSTextView
}

extension DetailsKey {
    /// Maps a keyDown to a modal key, or nil for ⌘/⌃ chords the modal leaves
    /// to the menus and the field (⌘↵ is the exception).
    init?(event: NSEvent) {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
            .subtracting([.numericPad, .function, .capsLock])
        let shift = mods.contains(.shift)
        let plain = mods.isEmpty
        if mods.contains(.command) || mods.contains(.control) {
            guard [36, 76].contains(event.keyCode), mods.subtracting([.shift]) == .command else { return nil }
            self = .commandEnter
            return
        }
        switch event.keyCode {
        case 48: self = shift ? .backtab : .tab
        case 36, 76: self = mods.contains(.option) ? .other : .enter
        case 53: self = .escape
        case 49 where plain || mods == .shift: self = .space
        case 126: self = plain ? .up : .other
        case 125: self = plain ? .down : .other
        case 123: self = plain ? .left : .other
        case 124: self = plain ? .right : .other
        case 116: self = plain ? .pageUp : .other
        case 121: self = plain ? .pageDown : .other
        case 51: self = plain ? .backspace : .other
        default:
            if mods.subtracting(.shift).isEmpty, let chars = event.characters, !chars.isEmpty,
               chars.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) && $0.value < 0xF700 }) {
                self = .character(chars)
            } else {
                self = .other
            }
        }
    }
}

/// Installs the key monitor for as long as the modal is on screen.
struct DetailsKeyMonitor: NSViewRepresentable {
    let editor: DetailsEditor
    /// Learns the modal's window, for the first-responder checks.
    let windowRef: DetailsWindowRef
    /// Called when a key arrives for a text field that has lost the first
    /// responder; it puts the focus back before the key is replayed.
    let reassertFocus: () -> Void

    func makeNSView(context: Context) -> NSView {
        let view = DetailsWindowReportingView()
        view.windowRef = windowRef
        context.coordinator.install(on: view, windowRef: windowRef)
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.editor = editor
        context.coordinator.reassertFocus = reassertFocus
    }

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.remove()
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(editor: editor, reassertFocus: reassertFocus)
    }

    @MainActor
    final class Coordinator {
        var editor: DetailsEditor
        var reassertFocus: () -> Void
        private var monitor: Any?
        private var clickMonitor: Any?

        init(editor: DetailsEditor, reassertFocus: @escaping () -> Void) {
            self.editor = editor
            self.reassertFocus = reassertFocus
        }

        // AppKit: see the file comment; the monitor is how the modal owns
        // the keyboard ahead of the focused field.
        func install(on view: NSView, windowRef: DetailsWindowRef) {
            // AppKit: SwiftUI does not say whether a focus change came from a
            // click; recording the window's mouse-downs tells the overlay.
            // It also spots a click on the field that already has the focus,
            // which SwiftUI reports nowhere (NSTextField takes the mouse).
            clickMonitor = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { [weak windowRef] event in
                guard let windowRef, let window = windowRef.window, event.window === window else { return event }
                windowRef.lastClick = event.timestamp
                if let text = window.firstResponder as? NSTextView, let field = text.delegate as? NSView,
                   field.bounds.contains(field.convert(event.locationInWindow, from: nil)) {
                    windowRef.onClickInFocusedText?()
                }
                return event
            }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self, weak view] event in
                guard let self, let window = view?.window,
                      event.window === window || (event.window == nil && window.isKeyWindow) else { return event }
                return self.route(event, in: window)
            }
        }

        private func route(_ event: NSEvent, in window: NSWindow) -> NSEvent? {
            // The keyboard reference draws above Details: while it is open it
            // owns the keyboard, and esc closes it before Details sees the key.
            switch SheetIntercept.decide(shell: ShellRegistry.shared.active, keyCode: event.keyCode,
                                         characters: event.characters,
                                         command: !event.modifierFlags.intersection([.command, .control]).isEmpty) {
            case .pass: break
            case .swallow: return nil
            case .closed: return nil
            }
            if detailsIsComposing(window) { return event }
            guard let key = DetailsKey(event: event) else { return event }
            if editor.handle(key, isRepeat: event.isARepeat) { return nil }
            // The key is for the focused text control. If AppKit dropped it
            // (a click on empty space), restore the focus and replay the key.
            if editor.focusTarget != nil, !detailsHasTextResponder(window) {
                reassertFocus()
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
                    window.sendEvent(event)
                }
                return nil
            }
            return event
        }

        func remove() {
            for monitor in [monitor, clickMonitor].compactMap({ $0 }) { NSEvent.removeMonitor(monitor) }
            monitor = nil
            clickMonitor = nil
        }
    }
}

/// The modal's window, once its views are in one.
@MainActor
final class DetailsWindowRef {
    weak var window: NSWindow?
    /// When the last mouse-down in the window happened (system uptime).
    var lastClick: TimeInterval = 0
    /// Called on a mouse-down inside the text field that holds the focus.
    var onClickInFocusedText: (() -> Void)?

    /// Whether a focus change now was caused by a click.
    var justClicked: Bool { ProcessInfo.processInfo.systemUptime - lastClick < 0.5 }
}

private final class DetailsWindowReportingView: NSView {
    var windowRef: DetailsWindowRef?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        windowRef?.window = window
    }
}


/// What an open keyboard reference does with a key meant for Details.
enum SheetIntercept: Equatable {
    /// The sheet is closed (or the key is a menu chord): Details gets it.
    case pass
    /// The sheet is open and swallows the key.
    case swallow
    /// The sheet was open and this key (esc or ?) closed it.
    case closed

    @MainActor
    static func decide(shell: ShellModel?, keyCode: UInt16, characters: String?, command: Bool) -> SheetIntercept {
        guard let shell, shell.shortcutsOpen else { return .pass }
        // Menu chords (⌘/ toggles it, ⌘Q quits) still reach the menus.
        if command { return .pass }
        if keyCode == 53 || characters == "?" {
            shell.shortcutsOpen = false
            return .closed
        }
        return .swallow
    }
}
