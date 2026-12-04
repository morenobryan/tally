// How key presses reach DetailsEditor.handle(_:). Two deliveries so the spike
// can compare them (TALLY_DETAILS_KEYS=swiftui|appkit, default appkit):
//
// - swiftUI: `.onKeyPress` on the card. Only sees keys the focused control
//   doesn't consume first.
// - appKit: an `NSEvent` local monitor that sees every keyDown for the window
//   before the responder chain (and before the field editor), the way GPUI's
//   `on_key_down` on the modal does. It steps aside while a text field holds
//   IME marked text, so composition keys (↵, esc, arrows) reach the IME.

import AppKit
import SwiftUI

enum DetailsKeyDelivery {
    case appKit, swiftUI

    static var fromEnvironment: DetailsKeyDelivery {
        ProcessInfo.processInfo.environment["TALLY_DETAILS_KEYS"] == "swiftui" ? .swiftUI : .appKit
    }
}

struct DetailsKeyModifier: ViewModifier {
    let editor: DetailsEditor
    let delivery: DetailsKeyDelivery

    func body(content: Content) -> some View {
        switch delivery {
        case .swiftUI:
            content.onKeyPress(phases: .down) { press in
                let window = NSApp.keyWindow ?? NSApp.windows.first { $0.isVisible }
                if isComposing(window) {
                    FileHandle.standardError.write(Data("swiftui-keys: composing, ignoring \(press.key.character.unicodeScalars.first!.value)\n".utf8))
                    return .ignored
                }
                guard let key = DetailsKey(press) else { return .ignored }
                return editor.handle(key) ? .handled : .ignored
            }
        case .appKit:
            content.background(DetailsKeyMonitor(editor: editor))
        }
    }
}

/// Whether the window's first responder is a text view holding marked text.
@MainActor
func isComposing(_ window: NSWindow?) -> Bool {
    (window?.firstResponder as? NSTextView)?.hasMarkedText() ?? false
}

extension DetailsKey {
    init?(_ press: KeyPress) {
        let mods = press.modifiers.subtracting([.numericPad, .function, .capsLock])
        let plain = mods.subtracting(.shift).isEmpty
        switch press.key {
        case .tab: self = mods.contains(.shift) ? .backtab : .tab
        case KeyEquivalent("\u{19}"): self = .backtab // Shift-Tab arrives as BACKTAB
        case .return: self = mods.contains(.command) ? .commandEnter : .enter
        case .escape: self = .escape
        case .space where plain: self = .space
        case .upArrow where mods.isEmpty: self = .up
        case .downArrow where mods.isEmpty: self = .down
        case .leftArrow where mods.isEmpty: self = .left
        case .rightArrow where mods.isEmpty: self = .right
        case .pageUp where mods.isEmpty: self = .pageUp
        case .pageDown where mods.isEmpty: self = .pageDown
        case .delete where mods.isEmpty: self = .backspace
        default:
            guard plain, !press.characters.isEmpty,
                  press.characters.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) })
            else { return nil }
            self = .character(press.characters)
        }
    }

    init?(_ event: NSEvent) {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        let shift = mods.contains(.shift)
        let none = mods.subtracting([.numericPad, .function, .capsLock]).isEmpty
        switch event.keyCode {
        case 48: self = shift ? .backtab : .tab
        case 36, 76:
            if mods.contains(.command) { self = .commandEnter } else if none || mods == .shift { self = .enter } else { return nil }
        case 53: self = .escape
        case 49 where none || mods == .shift: self = .space
        case 126 where none: self = .up
        case 125 where none: self = .down
        case 123 where none: self = .left
        case 124 where none: self = .right
        case 116 where none: self = .pageUp
        case 121 where none: self = .pageDown
        case 51 where none: self = .backspace
        default:
            guard mods.subtracting([.shift, .capsLock]).isEmpty,
                  let chars = event.characters, !chars.isEmpty,
                  chars.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) && $0.value < 0xF700 })
            else {
                // Dead keys and ⌥-chords arrive with no characters; a row or
                // picker still swallows them via `.character("")`.
                if mods.subtracting([.shift, .option, .capsLock]).isEmpty { self = .character(""); return }
                return nil
            }
            self = .character(chars)
        }
    }
}

/// Installs the local keyDown monitor for as long as the card is on screen.
private struct DetailsKeyMonitor: NSViewRepresentable {
    let editor: DetailsEditor

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        context.coordinator.install(editor: editor, view: view)
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {}

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.remove()
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    @MainActor
    final class Coordinator {
        private var monitor: Any?

        func install(editor: DetailsEditor, view: NSView) {
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak view] event in
                guard let window = view?.window, event.window === window else { return event }
                if isComposing(window) { return event }
                guard let key = DetailsKey(event) else { return event }
                // An empty character only matters to rows and pickers.
                if key == .character(""), editor.picker == nil, editor.focus.isText { return event }
                return editor.handle(key) ? nil : event
            }
        }

        func remove() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }
    }
}
