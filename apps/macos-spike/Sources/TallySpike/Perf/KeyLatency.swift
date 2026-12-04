// Key-to-frame latency: for every keyDown the window receives, the time from
// the event's own timestamp (when the key was pressed, per the window server)
// to the presentation of the next frame after the app has handled it.
//
// Uses an NSEvent local monitor, which sees each key before it is dispatched
// to the views, so it needs nothing from them. Prints a summary every
// TALLY_SPIKE_LATENCY_EVERY keys (default 100; 0 turns it off) and on quit.

import AppKit

@MainActor
final class KeyLatency {
    static let shared = KeyLatency()

    private var monitor: Any?
    private var toFrame = Samples()
    private var toIdle = Samples()
    private var toDispatch = Samples()
    private var reachedBackend = 0
    /// key→frame and key→idle per kind of key ("down", "return", "type", …).
    private var byLabel: [String: (frame: Samples, idle: Samples)] = [:]
    private var reported = 0
    private var finished = false
    private let every: Int = {
        Int(ProcessInfo.processInfo.environment["TALLY_SPIKE_LATENCY_EVERY"] ?? "") ?? 100
    }()

    /// Called after each key's sample is recorded (the autopilot paces on it).
    var onSample: (() -> Void)?

    func install() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            MainActor.assumeIsolated { KeyLatency.shared.began(event) }
            return event
        }
    }

    private func began(_ event: NSEvent) {
        let pressed = event.timestamp
        toDispatch.add(Trace.now() - pressed)
        let callsBefore = TimedBackend.callCount
        let label = Self.label(event)
        FrameClock.shared.nextFrame { [weak self] timing in
            guard let self else { return }
            toFrame.add(timing.presented - pressed)
            toIdle.add(timing.idle - pressed)
            byLabel[label, default: (Samples(), Samples())].frame.add(timing.presented - pressed)
            byLabel[label, default: (Samples(), Samples())].idle.add(timing.idle - pressed)
            if TimedBackend.callCount > callsBefore { reachedBackend += 1 }
            if every > 0, toFrame.count % every == 0 { report("every \(every)") }
            onSample?()
        }
    }

    /// A name for the kind of key: arrows and return by name, ⌘ combinations,
    /// and "type" for characters going into a text field.
    private static func label(_ event: NSEvent) -> String {
        let inField = event.window?.firstResponder is NSText
        let suffix = inField ? " (field)" : ""
        switch event.keyCode {
        case 125: return "down" + suffix
        case 126: return "up" + suffix
        case 36: return "return" + suffix
        case 53: return "esc" + suffix
        default: break
        }
        let characters = event.charactersIgnoringModifiers ?? "?"
        if event.modifierFlags.contains(.command) { return "cmd+" + characters }
        if inField { return "type" }
        return characters
    }

    /// Prints the running summary.
    func report(_ reason: String) {
        guard !toFrame.isEmpty else { return }
        reported = toFrame.count
        Trace.log(
            "keys (\(reason)): key→frame \(toFrame.summary()) · key→idle \(toIdle.summary())"
                + " · key→dispatch \(toDispatch.summary())"
                + " · \(reachedBackend)/\(toFrame.count) reached the backend"
        )
    }

    /// Prints the summary and backend timings if anything is unreported.
    func finalReport(_ reason: String) {
        guard !finished else { return }
        finished = true
        if toFrame.count != reported { report(reason) }
        if byLabel.count > 1 {
            for label in byLabel.keys.sorted() {
                let samples = byLabel[label]!
                Trace.log("keys [\(label)]: key→frame \(samples.frame.summary()) · key→idle \(samples.idle.summary())")
            }
        }
        if let backend = TimedBackend.report() { Trace.log(backend) }
    }
}
