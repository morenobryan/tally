// Open-latency instrumentation for the capture overlay.
//
// All times are `CACurrentMediaTime()` seconds (mach absolute time). The
// Carbon event time (`GetEventTime`) is on the same clock.
//
// Milestones per open:
//   event    the Carbon hotkey event's timestamp (or the in-process trigger)
//   entered  our handler starts running
//   shown    orderFront + makeKey + activate have returned
//   commit   the first main run-loop beforeWaiting/exit after `shown`, just
//            after Core Animation's commit observer (order 2,000,000): the
//            panel's first frame has been handed to WindowServer
//   vsync    the first display refresh boundary at or after `commit` plus
//            one refresh period: WindowServer composites the new frame at
//            the first boundary and it is scanned out during the next one.
//            The vsync phase comes from a screen display link started when
//            the handler is entered. This is the reported latency
//            (conservative; `commit` is the optimistic bound).
//   onscreen WindowServer first reports the window on screen
//            (CGWindowListCopyWindowInfo, polled off the main thread; opt-in
//            with TALLY_SPIKE_CAPTURE_WSPOLL=1 because the poll perturbs
//            WindowServer enough to distort the result)

import AppKit
import QuartzCore

@MainActor
final class CaptureProbe: NSObject {
    enum Kind: String { case cold, warm, unprepared, reshow }

    struct Sample {
        var index: Int
        var kind: Kind
        var source: CaptureController.Source
        var event: TimeInterval
        var entered: TimeInterval
        var shown: TimeInterval = 0
        var commit: TimeInterval = 0
        var vsync: TimeInterval = 0
        var onscreen: TimeInterval = 0
        var focusedAtCommit = false
        var keyAtCommit = false
        var activeAtCommit = false
        var focusedAt: TimeInterval = 0
        var windowNumber = 0

        func ms(_ t: TimeInterval) -> Double { t > 0 ? (t - event) * 1000 : .nan }
        var latency: Double { ms(vsync) }
    }

    static let verbose = ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE_VERBOSE"] == "1"
    /// TALLY_SPIKE_CAPTURE_WSPOLL=1 turns on the WindowServer poll. Off by
    /// default: polling CGWindowListCopyWindowInfo every 200 µs itself caused
    /// ~500 ms stalls in roughly a third of opens and lost focus returns.
    static let pollsWindowServer = ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE_WSPOLL"] == "1"
    private(set) var opens = 0
    private(set) var samples: [Sample] = []
    private var current: Sample?
    private var link: CADisplayLink?
    private weak var panel: CapturePanel?
    /// Called once the open's frame milestone is known.
    var onSample: ((Sample) -> Void)?
    var onClosed: ((NSRunningApplication?) -> Void)?

    func begin(eventTime: TimeInterval, entered: TimeInterval, source: CaptureController.Source, kind: Kind, panel: CapturePanel) {
        opens += 1
        // Synthetic or very old events can carry a zero time; fall back.
        let event = (eventTime > 0 && eventTime <= entered) ? eventTime : entered
        current = Sample(index: opens, kind: kind, source: source, event: event, entered: entered)
        self.panel = panel
        link?.invalidate()
        if let screen = NSScreen.main {
            let link = screen.displayLink(target: self, selector: #selector(tick(_:)))
            link.add(to: .main, forMode: .common)
            self.link = link
        }
    }

    func shown(_ panel: CapturePanel) {
        guard current != nil else { return }
        current?.shown = CACurrentMediaTime()
        current?.windowNumber = panel.windowNumber
        onscreenTimes[panel.windowNumber] = nil
        if Self.pollsWindowServer { watchWindowServer(windowNumber: CGWindowID(panel.windowNumber)) }
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue, false, 2_010_000) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.committed() }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        if Self.verbose { traceRunLoop(from: current!.event) }
    }

    /// Logs main run-loop activity for 600 ms (verbose diagnostics).
    private func traceRunLoop(from origin: TimeInterval) {
        var events: [String] = []
        let mode = CFRunLoopCopyCurrentMode(CFRunLoopGetMain()).map { $0.rawValue as String } ?? "?"
        let names: [UInt: String] = [2: "timers", 4: "sources", 32: "beforeWait", 64: "afterWait", 128: "exit", 1: "entry"]
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.allActivities.rawValue, true, -1) { _, activity in
            let t = (CACurrentMediaTime() - origin) * 1000
            let m = CFRunLoopCopyCurrentMode(CFRunLoopGetMain()).map { $0.rawValue as String } ?? "?"
            events.append(String(format: "%.1f:%@%@", t, names[activity.rawValue] ?? "\(activity.rawValue)", m == mode ? "" : "[\(m)]"))
        }!
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        DispatchQueue.main.async {
            events.append(String(format: "%.1f:mainQueue", (CACurrentMediaTime() - origin) * 1000))
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
            CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes)
            // Collapse runs of identical activity names.
            CaptureLog.write("capture runloop (mode \(mode)): " + events.prefix(80).joined(separator: " "))
        }
    }

    private func committed() {
        guard let panel, var sample = current else { return }
        sample.commit = CACurrentMediaTime()
        let focused = Self.isFieldFocused(panel)
        sample.focusedAtCommit = focused
        if focused { sample.focusedAt = sample.commit }
        sample.keyAtCommit = panel.isKeyWindow
        sample.activeAtCommit = NSApp.isActive
        current = sample
    }

    @objc private func tick(_ link: CADisplayLink) {
        guard var sample = current, let panel else { link.invalidate(); return }
        if sample.vsync == 0, sample.commit > 0 {
            let period = max(link.targetTimestamp - link.timestamp, 0.001)
            let steps = ((sample.commit - link.timestamp) / period).rounded(.up)
            sample.vsync = link.timestamp + steps * period + period
        }
        if sample.focusedAt == 0, Self.isFieldFocused(panel) { sample.focusedAt = CACurrentMediaTime() }
        current = sample
        let waitedLongEnough = CACurrentMediaTime() - sample.event > 0.5
        if sample.vsync > 0, sample.focusedAt > 0 || waitedLongEnough {
            link.invalidate()
            self.link = nil
            finishSample()
        }
    }

    private func finishSample() {
        guard let sample = current else { return }
        // Give the WindowServer poll a moment to land before logging.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [self] in
            var sample = sample
            if let onscreen = onscreenTimes[sample.windowNumber] { sample.onscreen = onscreen }
            samples.append(sample)
            current = nil
            CaptureLog.write(String(
                format: "capture open #%d kind=%@ source=%@ win=%d event→entered=%.2f event→shown=%.2f event→commit=%.2f event→vsync=%.2f event→onscreen=%.2f focusedAtCommit=%@ key=%@ active=%@ event→focused=%.2f ms",
                sample.index, sample.kind.rawValue, sample.source.rawValue, sample.windowNumber,
                sample.ms(sample.entered), sample.ms(sample.shown), sample.ms(sample.commit),
                sample.ms(sample.vsync), sample.ms(sample.onscreen),
                "\(sample.focusedAtCommit)", "\(sample.keyAtCommit)", "\(sample.activeAtCommit)",
                sample.ms(sample.focusedAt)
            ))
            onSample?(sample)
        }
    }

    /// Forgets samples so far; the next open counts as cold again.
    func discardSamples() {
        samples.removeAll()
        opens = 0
    }

    func closed(returnedTo app: NSRunningApplication?) {
        onClosed?(app)
    }

    static func isFieldFocused(_ panel: CapturePanel) -> Bool {
        guard panel.isKeyWindow, let editor = panel.firstResponder as? NSTextView, editor.isFieldEditor else {
            return false
        }
        if let field = panel.model.field { return editor.delegate === field }
        return true
    }

    // MARK: WindowServer on-screen poll

    private var onscreenTimes: [Int: TimeInterval] = [:]

    private func watchWindowServer(windowNumber: CGWindowID) {
        let deadline = CACurrentMediaTime() + 1.0
        Thread.detachNewThread { [weak self] in
            while CACurrentMediaTime() < deadline {
                if let info = CGWindowListCopyWindowInfo([.optionIncludingWindow], windowNumber) as? [[String: Any]],
                   let first = info.first, (first[kCGWindowIsOnscreen as String] as? Bool) == true {
                    let time = CACurrentMediaTime()
                    DispatchQueue.main.async {
                        MainActor.assumeIsolated { self?.onscreenTimes[Int(windowNumber)] = time }
                    }
                    return
                }
                usleep(200)
            }
        }
    }

    // MARK: Summary

    static func summary(_ values: [Double]) -> String {
        let sorted = values.filter { !$0.isNaN }.sorted()
        guard !sorted.isEmpty else { return "n=0" }
        func pct(_ p: Double) -> Double {
            sorted[min(sorted.count - 1, Int((p * Double(sorted.count - 1)).rounded()))]
        }
        return String(format: "n=%d p50=%.2f p95=%.2f max=%.2f min=%.2f ms", sorted.count, pct(0.5), pct(0.95), sorted.last!, sorted.first!)
    }
}
