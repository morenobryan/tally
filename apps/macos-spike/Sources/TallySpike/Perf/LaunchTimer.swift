// Launch-to-interactive: from the kernel starting the process to the first
// frame presented with the list content drawn and the window key (so the
// keyboard works). Printed once:
//
//   tally-spike launch: process→main 41.0ms · main→first body 9.8ms
//     (backend 3.1ms, 60 rows) · first body→first frame 52.3ms (key at +38.0ms)
//     · launch-to-interactive 103.1ms

import AppKit

@MainActor
enum LaunchTimer {
    private static var mainAt: CFTimeInterval?
    private static var backend: (seconds: Double, rows: Int)?
    private static var firstBodyAt: CFTimeInterval?
    private static var keyAt: CFTimeInterval?
    private static var waitingForKey: NSObjectProtocol?
    private static var finished = false
    private static var onInteractive: [() -> Void] = []
    private static var marks: [(String, CFTimeInterval)] = []

    /// Call first thing in the App's init.
    static func markMain() {
        _ = ProcessClock.start
        if mainAt == nil { mainAt = Trace.now() }
    }

    static func markBackend(seconds: Double, rows: Int) {
        backend = (seconds, rows)
        note("backend")
    }

    /// Records a named point for the detail line (relative to main).
    static func note(_ name: String) {
        guard !finished else { return }
        marks.append((name, Trace.now()))
    }

    /// Call from the first evaluation of the window content's body.
    static func markFirstBody() {
        if firstBodyAt == nil { firstBodyAt = Trace.now() }
    }

    /// Runs `action` once launch is interactive (or right away if it is).
    static func whenInteractive(_ action: @escaping () -> Void) {
        if finished { action() } else { onInteractive.append(action) }
    }

    /// Call once the content is in its window. Waits for the window to become
    /// key, then for the next presented frame.
    static func windowReady(_ window: NSWindow) {
        guard !finished, keyAt == nil, waitingForKey == nil else { return }
        FrameClock.shared.attach(to: window)
        if window.isKeyWindow {
            becameKey()
            return
        }
        waitingForKey = NotificationCenter.default.addObserver(
            forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main
        ) { _ in
            MainActor.assumeIsolated { becameKey() }
        }
        // If activation is refused the window never becomes key; report the
        // first frame anyway (flagged) so scripted runs do not hang.
        DispatchQueue.main.asyncAfter(deadline: .now() + 4) {
            guard keyAt == nil, !finished else { return }
            neverKey = true
            if let waitingForKey { NotificationCenter.default.removeObserver(waitingForKey) }
            waitingForKey = nil
            FrameClock.shared.nextFrame { timing in finish(frame: firstFrameAt ?? timing.presented) }
        }
        // Remember the first presented frame for that fallback.
        FrameClock.shared.nextFrame { timing in firstFrameAt = timing.presented }
    }

    private static var neverKey = false
    private static var firstFrameAt: CFTimeInterval?

    private static func becameKey() {
        guard keyAt == nil else { return }
        keyAt = Trace.now()
        if let waitingForKey { NotificationCenter.default.removeObserver(waitingForKey) }
        waitingForKey = nil
        FrameClock.shared.nextFrame { timing in finish(frame: timing.presented) }
    }

    private static func finish(frame: CFTimeInterval) {
        guard !finished else { return }
        finished = true
        let main = mainAt ?? frame
        let body = firstBodyAt ?? main
        var parts: [String] = []
        if let start = ProcessClock.start {
            parts.append("process→main \(Trace.ms(main - start))")
        }
        var bodyPart = "main→first body \(Trace.ms(body - main))"
        if let backend {
            bodyPart += " (backend \(Trace.ms(backend.seconds)), \(backend.rows) rows)"
        }
        parts.append(bodyPart)
        var framePart = "first body→first frame \(Trace.ms(frame - body))"
        if let keyAt { framePart += " (key at +\(Trace.ms(keyAt - body)))" }
        parts.append(framePart)
        let origin = ProcessClock.start ?? main
        parts.append("launch-to-interactive \(Trace.ms(frame - origin))")
        if ProcessClock.start == nil { parts.append("(no kernel start time; from main)") }
        if neverKey { parts.append("WINDOW NEVER BECAME KEY (activation refused; not interactive)") }
        Trace.log("launch: " + parts.joined(separator: " · "))
        let detail = (marks + [("first body", body), ("key", keyAt ?? frame), ("frame", frame)])
            .sorted { $0.1 < $1.1 }
            .map { "\($0.0) +\(Trace.ms($0.1 - main))" }
        Trace.log("launch detail (from main): " + detail.joined(separator: " · "))
        let actions = onInteractive
        onInteractive = []
        actions.forEach { $0() }
    }
}
