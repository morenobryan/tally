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
// `<count>x<key>` with key one of down, up, j, k (e.g. "10xdown,10xup").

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

    private let window: NSWindow
    private let keys: [Key]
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

    private init(window: NSWindow, keys: [Key]) {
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
        default: return nil
        }
    }

    private static func sequence() -> [Key] {
        let spec = ProcessInfo.processInfo.environment["TALLY_SPIKE_AUTOPILOT_KEYS"]
            ?? "100xdown,100xup,50xj,50xk"
        var keys: [Key] = []
        for part in spec.split(separator: ",") {
            let pieces = part.split(separator: "x", maxSplits: 1)
            guard pieces.count == 2, let count = Int(pieces[0]), let key = key(named: String(pieces[1])) else {
                Trace.log("autopilot: ignoring \"\(part)\"")
                continue
            }
            keys += Array(repeating: key, count: count)
        }
        return keys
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
            event.flags = flags
            // Nanoseconds of uptime, the clock NSEvent.timestamp reports.
            event.timestamp = CGEventTimestamp(clock_gettime_nsec_np(CLOCK_UPTIME_RAW))
            event.postToPid(getpid())
        } else if let event = event(down ? .keyDown : .keyUp, key) {
            NSApp.postEvent(event, atStart: false)
        }
    }

    private func press() {
        guard next < keys.count else { return finish() }
        let key = keys[next]
        next += 1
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
