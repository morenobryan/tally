// A tiny scripted driver for verifying the modal: it posts real keyboard
// events (CGEvent to this process, so they go through TSM, the input
// method and the responder chain like typing would) and in-process mouse
// events, logs the editor state, and screenshots the window.
//
// TALLY_DETAILS_SCRIPT="wait:800;key:tab;log;shot:/tmp/x.png;click:600,300;quit"
//   key:NAME[+shift][+cmd][+alt]  tab return esc space left right up down
//                                 pgup pgdn delete, or one of a-z 0-9 ' ,
//   type:letters      one key event per letter
//   click:x,y         left click, in points from the window's top-left corner
//                     (title bar included; Retina screenshot pixels / 2)
//   mark:TEXT         setMarkedText on the focused text view, as an IME does
//   commit            unmarkText (the IME's commit)
//   shot:PATH         screencapture this window
//   log               print editor state to stderr
//   size:W,H          resize the window's content
//   probe             print activation state
//   wait:MS, quit

import AppKit
import SwiftUI

@MainActor
enum DetailsScript {
    static func runIfRequested(editor: @escaping @MainActor () -> DetailsEditor?) async {
        guard let script = ProcessInfo.processInfo.environment["TALLY_DETAILS_SCRIPT"] else { return }
        try? await Task.sleep(for: .milliseconds(900))
        // SwiftUI ignores clicks in an inactive window, so scripts that click
        // bring the app forward. That also routes the user's real typing
        // here, so key-only scripts stay in the background.
        if script.contains("click:") {
            NSApp.activate(ignoringOtherApps: true)
            NSRunningApplication.current.activate(from: NSWorkspace.shared.frontmostApplication ?? .current, options: [])
            window?.makeKeyAndOrderFront(nil)
            try? await Task.sleep(for: .milliseconds(300))
        }
        for raw in script.split(separator: ";") {
            let step = String(raw).trimmingCharacters(in: .whitespaces)
            let (verb, arg) = step.firstIndex(of: ":").map { (String(step[..<$0]), String(step[step.index(after: $0)...])) } ?? (step, "")
            switch verb {
            case "key": postKey(arg)
            case "type": for ch in arg { postKey(String(ch)) ; try? await Task.sleep(for: .milliseconds(40)) }
            case "click":
                let parts = arg.split(separator: ",").compactMap { Double($0) }
                if parts.count == 2 { click(CGPoint(x: parts[0], y: parts[1])) }
            case "mark":
                (window?.firstResponder as? NSTextView)?.setMarkedText(arg, selectedRange: NSRange(location: arg.utf16.count, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            case "commit":
                (window?.firstResponder as? NSTextView)?.unmarkText()
            case "shot": shot(arg)
            case "log": log(editor(), step: step)
            case "wait": try? await Task.sleep(for: .milliseconds(Int(arg) ?? 300))
            case "quit": NSApp.terminate(nil)
            case "size":
                let parts = arg.split(separator: ",").compactMap { Double($0) }
                if parts.count == 2 { window?.setContentSize(NSSize(width: parts[0], height: parts[1])) }
            case "probe":
                FileHandle.standardError.write(Data("probe: active=\(NSApp.isActive) key=\(window?.isKeyWindow ?? false) frame=\(window?.frame ?? .zero)\n".utf8))
                _ = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .leftMouseUp]) { e in
                    FileHandle.standardError.write(Data("probe: \(e.type.rawValue) at \(e.locationInWindow) win=\(e.windowNumber)\n".utf8)); return e
                }
            default: FileHandle.standardError.write(Data("script: unknown step \(step)\n".utf8))
            }
            try? await Task.sleep(for: .milliseconds(120))
        }
    }

    private static var window: NSWindow? { NSApp.keyWindow ?? NSApp.windows.first { $0.isVisible } }

    private static let codes: [String: CGKeyCode] = [
        "tab": 48, "return": 36, "esc": 53, "space": 49, "left": 123, "right": 124, "down": 125, "up": 126,
        "pgup": 116, "pgdn": 121, "delete": 51, "'": 39, ",": 43,
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
        "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
        "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40,
        "n": 45, "m": 46,
    ]

    private static func postKey(_ spec: String) {
        var parts = spec.split(separator: "+").map(String.init)
        // "key:+" isn't supported; a bare name is the first part.
        let name = parts.removeFirst()
        guard let code = codes[name.lowercased()] else {
            FileHandle.standardError.write(Data("script: no key \(name)\n".utf8)); return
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

    /// Mouse events go straight to the window: a CGEvent posted to the pid
    /// arrives with no window while the app isn't frontmost (it never is when
    /// launched from a terminal), so AppKit drops it.
    private static func click(_ point: CGPoint) {
        guard let window, let content = window.contentView else { return }
        let base = content.convert(NSPoint(x: point.x, y: content.isFlipped ? point.y : content.bounds.height - point.y), to: nil)
        if ProcessInfo.processInfo.environment["TALLY_DETAILS_SCRIPT_DEBUG"] != nil {
            FileHandle.standardError.write(Data("probe: click \(point) flipped=\(content.isFlipped) bounds=\(content.bounds) base=\(base) hit=\(content.hitTest(content.convert(base, from: nil)).map { String(describing: type(of: $0)) } ?? "nil")\n".utf8))
        }
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            if let event = NSEvent.mouseEvent(with: type, location: base, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                              windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) {
                window.sendEvent(event)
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

    private static func log(_ editor: DetailsEditor?, step: String) {
        guard let e = editor else { FileHandle.standardError.write(Data("state: no editor\n".utf8)); return }
        let responder = window?.firstResponder
        let tv = responder as? NSTextView
        let cursor = e.calendar != nil ? DetailsDates.format(e.calendarCursorDay) + " month " + DetailsDates.monthTitle.string(from: e.calendarMonth) : "-"
        let picker = e.picker.map { "\($0.kind) q=\"\($0.query)\" sel=\($0.selected) rows=\(e.pickerRows.map(\.label))" } ?? "-"
        let line = """
        state: focus=\(e.focus) picker=\(picker) calendar=\(e.calendar.map { "\($0)" } ?? "-") cursor=\(cursor) \
        title="\(e.draft.title)" notes=\(e.draft.notes.count)ch due="\(e.draft.due)" deadline="\(e.draft.deadline)" \
        project=\(e.draft.projectID ?? "-") section=\(e.draft.sectionID ?? "-") person=\(e.draft.personID ?? "-") \
        P\(e.draft.priority) error=\(e.error ?? "-") closed=\(e.closed) saved=\(e.saved) \
        responder=\(responder.map { String(describing: type(of: $0)) } ?? "nil") \
        marked=\(tv?.hasMarkedText() ?? false) fieldText="\(tv?.string ?? "")"

        """
        FileHandle.standardError.write(Data(line.utf8))
    }
}
