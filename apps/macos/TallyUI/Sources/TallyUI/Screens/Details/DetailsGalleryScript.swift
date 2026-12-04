// A scripted driver for checking the modal in the gallery: it posts real key
// events to this process (CGEvent, so they pass through the input method and
// the responder chain), sends clicks to the window, checks the editor's state
// and takes screenshots. Development only; nothing runs without the variable.
//
// TALLY_DETAILS_SCRIPT="wait:800;key:tab;expect:focus=notes;shot:/tmp/x.png;quit"
//   key:NAME[+shift][+cmd][+alt]  tab return esc space left right up down
//                                 pgup pgdn delete, a–z, 0–9, / .
//   type:letters      one key event per letter (~ types a space)
//   click:x,y         a left click, in points from the content's top-left
//   mark:TEXT         setMarkedText on the focused text view, as an IME does
//   commit            unmarkText (the input method's commit)
//   expect:FIELD=VAL  check a state field (see `state`), ~ for a space, and
//                     print PASS/FAIL
//   log               print the state
//   shot:PATH         capture this window
//   size:W,H          resize the window's content
//   wait:MS, quit

import AppKit
import SwiftUI

@MainActor
public enum DetailsGalleryScript {
    static var failures = 0

    /// Runs TALLY_DETAILS_SCRIPT against the editor `editor` returns (the
    /// gallery, or the app's dev path in DetailsIntegration).
    public static func runIfRequested(editor: @escaping @MainActor () -> DetailsEditor?) async {
        guard let script = ProcessInfo.processInfo.environment["TALLY_DETAILS_SCRIPT"] else { return }
        try? await Task.sleep(for: .milliseconds(900))
        if script.contains("click:") {
            // SwiftUI ignores clicks in an inactive window.
            NSApp.activate(ignoringOtherApps: true)
            window?.makeKeyAndOrderFront(nil)
            try? await Task.sleep(for: .milliseconds(300))
        }
        for raw in script.split(separator: ";") {
            let step = String(raw).trimmingCharacters(in: .whitespaces)
            let (verb, arg) = step.firstIndex(of: ":").map {
                (String(step[..<$0]), String(step[step.index(after: $0)...]))
            } ?? (step, "")
            switch verb {
            case "key": postKey(arg)
            case "type":
                for char in arg {
                    postKey(char == "~" ? "space" : String(char))
                    try? await Task.sleep(for: .milliseconds(40))
                }
            case "click":
                let parts = arg.split(separator: ",").compactMap { Double($0) }
                // SwiftUI ignores clicks in an inactive window, and the user
                // may have switched apps since the last step.
                if !(window?.isKeyWindow ?? false) {
                    NSApp.activate(ignoringOtherApps: true)
                    window?.makeKeyAndOrderFront(nil)
                    try? await Task.sleep(for: .milliseconds(200))
                }
                if parts.count == 2 { click(CGPoint(x: parts[0], y: parts[1])) }
            case "mark":
                (window?.firstResponder as? NSTextView)?.setMarkedText(
                    arg, selectedRange: NSRange(location: arg.utf16.count, length: 0),
                    replacementRange: NSRange(location: NSNotFound, length: 0))
            case "commit":
                (window?.firstResponder as? NSTextView)?.unmarkText()
            case "expect":
                expect(arg, editor())
                if state(editor())["key"] != "true" { say("note: window not key (\(step))") }
            case "log": log(editor())
            case "shot": shot(arg)
            case "wait": try? await Task.sleep(for: .milliseconds(Int(arg) ?? 300))
            case "size":
                let parts = arg.split(separator: ",").compactMap { Double($0) }
                if parts.count == 2 { window?.setContentSize(NSSize(width: parts[0], height: parts[1])) }
            case "quit":
                say("script: done, \(failures) failure(s)")
                NSApp.terminate(nil)
            default: say("script: unknown step \(step)")
            }
            try? await Task.sleep(for: .milliseconds(150))
        }
    }

    private static var window: NSWindow? { NSApp.keyWindow ?? NSApp.windows.first { $0.isVisible } }

    private static let codes: [String: CGKeyCode] = [
        "tab": 48, "return": 36, "esc": 53, "space": 49, "left": 123, "right": 124, "down": 125, "up": 126,
        "pgup": 116, "pgdn": 121, "delete": 51,
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
        "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
        "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40,
        "n": 45, "m": 46, "/": 44, ".": 47,
    ]

    private static func postKey(_ spec: String) {
        var parts = spec.split(separator: "+").map(String.init)
        let name = parts.removeFirst()
        guard let code = codes[name.lowercased()] else {
            say("script: no key \(name)")
            return
        }
        var flags: CGEventFlags = []
        if parts.contains("shift") || (name.count == 1 && name != name.lowercased()) { flags.insert(.maskShift) }
        if parts.contains("cmd") { flags.insert(.maskCommand) }
        if parts.contains("alt") { flags.insert(.maskAlternate) }
        let pid = ProcessInfo.processInfo.processIdentifier
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) else { continue }
            event.flags = flags
            event.postToPid(pid)
        }
    }

    /// Clicks are NSEvents queued for the window (so local monitors see them):
    /// a CGEvent posted to the pid arrives with no window while inactive.
    private static func click(_ point: CGPoint) {
        guard let window, let content = window.contentView else { return }
        let local = NSPoint(x: point.x, y: content.isFlipped ? point.y : content.bounds.height - point.y)
        let base = content.convert(local, to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            if let event = NSEvent.mouseEvent(
                with: type, location: base, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
                NSApp.postEvent(event, atStart: false)
            }
        }
    }

    private static func shot(_ path: String) {
        guard let window else { return }
        let task = Process()
        task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        task.arguments = ["-x", "-o", "-l", "\(window.windowNumber)", path]
        try? task.run()
        task.waitUntilExit()
    }

    private static func state(_ editor: DetailsEditor?) -> [String: String] {
        let responder = window?.firstResponder
        let text = responder as? NSTextView
        var state: [String: String] = [
            "open": editor == nil ? "false" : "true",
            "active": String(NSApp.isActive),
            "key": String(window?.isKeyWindow ?? false),
            "responder": responder.map { String(describing: type(of: $0)) } ?? "nil",
            "fieldText": text?.string ?? "-",
            "marked": String(text?.hasMarkedText() ?? false),
            "caret": text.map { "\($0.selectedRange().location)+\($0.selectedRange().length)" } ?? "-",
        ]
        guard let editor else { return state }
        state["focus"] = "\(editor.focus)"
        state["picker"] = editor.picker.map { "\($0.kind)" } ?? "-"
        state["query"] = editor.picker?.query ?? "-"
        state["sel"] = editor.picker.map { String($0.selected) } ?? "-"
        state["rows"] = editor.pickerRows.map(\.label).joined(separator: "|")
        state["calendar"] = editor.calendar.map { "\($0)" } ?? "-"
        state["cursor"] = editor.calendar != nil ? "\(editor.calendarCursorDay)" : "-"
        state["month"] = editor.calendar != nil ? "\(editor.calendarMonth)" : "-"
        state["title"] = editor.title
        state["notes"] = editor.notes
        state["due"] = editor.due
        state["deadline"] = editor.deadline
        state["project"] = editor.projectID ?? "-"
        state["section"] = editor.sectionID ?? "-"
        state["priority"] = String(editor.priority)
        state["error"] = editor.error ?? "-"
        state["outcome"] = editor.outcome.map { "\($0)" } ?? "-"
        return state
    }

    private static func expect(_ spec: String, _ editor: DetailsEditor?) {
        guard let eq = spec.firstIndex(of: "=") else { return }
        let key = String(spec[..<eq])
        let want = String(spec[spec.index(after: eq)...]).replacingOccurrences(of: "~", with: " ")
        let got = state(editor)[key] ?? "?"
        if got == want {
            say("PASS \(key)=\(want)")
        } else {
            failures += 1
            say("FAIL \(key): want \"\(want)\", got \"\(got)\"")
        }
    }

    private static func log(_ editor: DetailsEditor?) {
        let line = state(editor).sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " ")
        say("state: \(line)")
    }
}

/// Unbuffered, so lines survive `terminate`.
private func say(_ line: String) {
    FileHandle.standardError.write(Data((line + "\n").utf8))
}
