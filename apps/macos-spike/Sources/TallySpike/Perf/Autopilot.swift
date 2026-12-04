// TALLY_SPIKE_AUTOPILOT=1: once launch is interactive, press a fixed sequence
// of keys, print the latency summary and quit, so latency can be measured
// without a person at the keyboard.
//
// By default keys are CGEvents posted to this process
// (`CGEvent.postToPid(getpid())`). They arrive through the WindowServer as a
// mach message, like hardware keys: the run loop wakes at once, AppKit
// dequeues them, event monitors see them, and `NSApp.sendEvent` routes them
// to the key window's first responder.
//
// TALLY_SPIKE_AUTOPILOT_POST=queue uses `NSApp.postEvent` instead, which skips
// the WindowServer hop. On a heavily loaded machine (load average ~70) both
// paths measured the same key→dispatch delay (p50 7-8 ms); confirm on an idle
// machine before reading anything into that delay.
//
// Each key waits for its frame before the next is pressed, plus an off-beat
// pause so presses do not lock to the display's phase.
//
// TALLY_SPIKE_AUTOPILOT_KEYS overrides the sequence: a comma-separated list of
// steps (e.g. "10xdown,10xup"):
//   <count>x<key>   key one of down, up, j, k, return, esc, space, n, cmdk
//   type:<text>     one key per character (a-z, `_` for space), each paced on
//                   its frame like the keys above
//   sidebar:<id>    choose a sidebar row as a click would (through the root
//                   view's DevProbe hook), then wait for its frame; <id> is a
//                   sidebar id ("all", "inbox", …) or projectN for the Nth
//                   project row (1-based)
//   wait:<ms>       pause (for example to let a completion commit)
//   log:            print focus, first responder and selection
// Steps without a key are timed by TimedBackend (call→idle, call→frame).

import AppKit
import CoreGraphics

@MainActor
final class Autopilot {
    private static var current: Autopilot?

    private struct Key {
        let code: UInt16
        let characters: String
        let flags: NSEvent.ModifierFlags
        let name: String
    }

    private enum Step {
        case key(Key)
        case sidebar(String)
        case wait(Double)
        case log
    }

    private let window: NSWindow
    private let keys: [Step]
    private var next = 0
    private var timeout: DispatchWorkItem?
    private var pending: Key?

    static var requested: Bool {
        ProcessInfo.processInfo.environment["TALLY_SPIKE_AUTOPILOT"] == "1"
    }

    static func start(in window: NSWindow) {
        guard requested, current == nil else { return }
        let autopilot = Autopilot(window: window, keys: sequence())
        current = autopilot
        Trace.log("autopilot: \(autopilot.keys.count) keys via \(autopilot.viaQueue ? "NSApp.postEvent" : "CGEvent.postToPid")")
        // Let launch-time work (font cache, first layout passes) settle.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { autopilot.press() }
    }

    private init(window: NSWindow, keys: [Step]) {
        self.window = window
        self.keys = keys
    }

    private static func key(named name: String) -> Key? {
        func arrow(_ scalar: Int) -> String { String(Character(UnicodeScalar(scalar)!)) }
        switch name {
        case "down": return Key(code: 125, characters: arrow(NSDownArrowFunctionKey), flags: [.numericPad, .function], name: name)
        case "up": return Key(code: 126, characters: arrow(NSUpArrowFunctionKey), flags: [.numericPad, .function], name: name)
        case "j": return Key(code: 38, characters: "j", flags: [], name: name)
        case "k": return Key(code: 40, characters: "k", flags: [], name: name)
        case "return": return Key(code: 36, characters: "\r", flags: [], name: name)
        case "esc": return Key(code: 53, characters: "\u{1b}", flags: [], name: name)
        case "space": return Key(code: 49, characters: " ", flags: [], name: name)
        case "n": return Key(code: 45, characters: "n", flags: [], name: name)
        case "cmdk": return Key(code: 40, characters: "k", flags: [.command], name: name)
        default: return nil
        }
    }

    /// ANSI key codes for typing, so events look like a US keyboard's.
    private static let letterCodes: [Character: UInt16] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9,
        "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "o": 31, "u": 32,
        "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45, "m": 46, " ": 49,
    ]

    private static func typed(_ character: Character) -> Key? {
        let character: Character = character == "_" ? " " : character
        guard let code = letterCodes[character] else { return nil }
        return Key(code: code, characters: String(character), flags: [], name: "type")
    }

    private static func sequence() -> [Step] {
        let spec = ProcessInfo.processInfo.environment["TALLY_SPIKE_AUTOPILOT_KEYS"]
            ?? "100xdown,100xup,50xj,50xk"
        var steps: [Step] = []
        for part in spec.split(separator: ",") {
            if let colon = part.firstIndex(of: ":") {
                let verb = part[..<colon]
                let argument = String(part[part.index(after: colon)...])
                switch verb {
                case "type":
                    steps += argument.compactMap(typed).map(Step.key)
                case "sidebar":
                    steps.append(.sidebar(argument))
                case "wait":
                    steps.append(.wait((Double(argument) ?? 500) / 1000))
                case "log":
                    steps.append(.log)
                default:
                    Trace.log("autopilot: ignoring \"\(part)\"")
                }
                continue
            }
            let pieces = part.split(separator: "x", maxSplits: 1)
            guard pieces.count == 2, let count = Int(pieces[0]), let key = key(named: String(pieces[1])) else {
                Trace.log("autopilot: ignoring \"\(part)\"")
                continue
            }
            steps += Array(repeating: Step.key(key), count: count)
        }
        return steps
    }

    /// `projectN` → the Nth project row's id; anything else as given.
    private static func sidebarID(_ spec: String) -> String {
        guard spec.hasPrefix("project"), let index = Int(spec.dropFirst("project".count)) else { return spec }
        let projects = TimedBackend.sidebarIDs.filter { $0.hasPrefix("project:") }
        return projects.indices.contains(index - 1) ? projects[index - 1] : spec
    }

    private func event(_ type: NSEvent.EventType, _ key: Key) -> NSEvent? {
        NSEvent.keyEvent(
            with: type,
            location: .zero,
            modifierFlags: key.flags,
            timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber,
            context: nil,
            characters: key.characters,
            charactersIgnoringModifiers: key.characters,
            isARepeat: false,
            keyCode: key.code
        )
    }

    private let viaQueue = ProcessInfo.processInfo.environment["TALLY_SPIKE_AUTOPILOT_POST"] == "queue"
    private let source = CGEventSource(stateID: .privateState)

    /// Sends one key transition the chosen way.
    private func post(_ key: Key, down: Bool) {
        if !viaQueue, let event = CGEvent(keyboardEventSource: source, virtualKey: key.code, keyDown: down) {
            var flags = CGEventFlags()
            if key.flags.contains(.numericPad) { flags.insert(.maskNumericPad) }
            if key.flags.contains(.function) { flags.insert(.maskSecondaryFn) }
            if key.flags.contains(.command) { flags.insert(.maskCommand) }
            event.flags = flags
            if !key.flags.contains(.function) {
                let units = Array(key.characters.utf16)
                event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            }
            // Nanoseconds of uptime, the clock NSEvent.timestamp reports.
            event.timestamp = CGEventTimestamp(clock_gettime_nsec_np(CLOCK_UPTIME_RAW))
            event.postToPid(getpid())
        } else if let event = event(down ? .keyDown : .keyUp, key) {
            NSApp.postEvent(event, atStart: false)
        }
    }

    private func press() {
        guard next < keys.count else { return finish() }
        let step = keys[next]
        next += 1
        let key: Key
        switch step {
        case let .key(value):
            key = value
        case let .wait(seconds):
            DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [weak self] in self?.press() }
            return
        case .log:
            let responder = window.firstResponder.map { String(describing: type(of: $0)) } ?? "nil"
            Trace.log("autopilot: state \(DevProbe.describeState()) firstResponder=\(responder) key=\(window.isKeyWindow) active=\(NSApp.isActive)")
            DispatchQueue.main.async { [weak self] in self?.press() }
            return
        case let .sidebar(spec):
            let id = Self.sidebarID(spec)
            let rowsBefore = TimedBackend.rowCount
            DevProbe.chooseSidebar(id)
            FrameClock.shared.nextFrame { [weak self] _ in
                Trace.log("autopilot: sidebar \(id): \(rowsBefore) → \(TimedBackend.rowCount) rows")
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.023) { self?.press() }
            }
            return
        }
        pending = key
        KeyLatency.shared.onSample = { [weak self] in self?.sampled() }
        post(key, down: true)
        let timeout = DispatchWorkItem { [weak self] in
            Trace.log("autopilot: no frame within 1s of key \(key.name)")
            self?.sampled()
        }
        self.timeout = timeout
        DispatchQueue.main.asyncAfter(deadline: .now() + 1, execute: timeout)
    }

    private func sampled() {
        timeout?.cancel()
        timeout = nil
        guard let key = pending else { return }
        pending = nil
        post(key, down: false)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.023) { [weak self] in self?.press() }
    }

    private func finish() {
        KeyLatency.shared.onSample = nil
        KeyLatency.shared.finalReport("autopilot done")
        Trace.log("autopilot: quitting")
        NSApp.terminate(nil)
    }
}
