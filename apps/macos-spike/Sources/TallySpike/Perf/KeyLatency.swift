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
        FrameClock.shared.nextFrame { [weak self] timing in
            guard let self else { return }
            toFrame.add(timing.presented - pressed)
            toIdle.add(timing.idle - pressed)
            if TimedBackend.callCount > callsBefore { reachedBackend += 1 }
            if every > 0, toFrame.count % every == 0 { report("every \(every)") }
            onSample?()
        }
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
        if let backend = TimedBackend.report() { Trace.log(backend) }
    }
}
