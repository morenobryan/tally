// Open-latency instrumentation for the overlay (development only; inert
// unless a driver installs it). Ported from the spike's CaptureProbe.
//
// Times are `CACurrentMediaTime()` seconds; the Carbon event time is on the
// same clock. Per open:
//   event   the hotkey event's timestamp (the trigger time for in-process opens)
//   commit  the first main run-loop beforeWaiting/exit after showing, just after
//           Core Animation's commit (order 2,000,000): the first frame is handed
//           to WindowServer
//   vsync   the first display refresh at or after `commit`, plus one period: the
//           conservative "on glass" estimate, and the reported latency

import AppKit
import QuartzCore

@MainActor
final class CaptureProbe: NSObject {
    struct Sample {
        var index: Int
        var kind: String
        var event: TimeInterval
        var commit: TimeInterval = 0
        var vsync: TimeInterval = 0
        var focusedAtCommit = false

        func ms(_ t: TimeInterval) -> Double { t > 0 ? (t - event) * 1000 : .nan }
    }

    private(set) var samples: [Sample] = []
    private var current: Sample?
    private var link: CADisplayLink?
    private weak var panel: CapturePanel?
    private var opens = 0
    var onSample: ((Sample) -> Void)?

    func begin(request: CaptureRequest, panel: CapturePanel) {
        opens += 1
        let now = CACurrentMediaTime()
        var event = now
        if case .hotkey(let time) = request, time > 0, time <= now { event = time }
        current = Sample(index: opens, kind: opens == 1 ? "cold" : "warm", event: event)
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
        let activities = CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue
        let observer = CFRunLoopObserverCreateWithHandler(nil, activities, false, 2_010_000) { [weak self] _, _ in
            MainActor.assumeIsolated { self?.committed() }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    private func committed() {
        guard let panel, current != nil, current?.commit == 0 else { return }
        current?.commit = CACurrentMediaTime()
        current?.focusedAtCommit = panel.isKeyWindow && (panel.firstResponder as? NSTextView)?.isFieldEditor == true
    }

    @objc private func tick(_ link: CADisplayLink) {
        guard var sample = current else { link.invalidate(); return }
        if sample.vsync == 0, sample.commit > 0 {
            let period = max(link.targetTimestamp - link.timestamp, 0.001)
            let steps = ((sample.commit - link.timestamp) / period).rounded(.up)
            sample.vsync = link.timestamp + steps * period + period
            current = nil
            link.invalidate()
            self.link = nil
            samples.append(sample)
            FileHandle.standardError.write(Data(String(
                format: "tally capture open #%d %@ event→commit=%.2f event→vsync=%.2f ms focusedAtCommit=%@\n",
                sample.index, sample.kind, sample.ms(sample.commit), sample.ms(sample.vsync), "\(sample.focusedAtCommit)"
            ).utf8))
            onSample?(sample)
        } else {
            current = sample
        }
    }

    static func summary(_ values: [Double]) -> String {
        let sorted = values.filter { !$0.isNaN }.sorted()
        guard !sorted.isEmpty else { return "n=0" }
        func pct(_ p: Double) -> Double { sorted[min(sorted.count - 1, Int((p * Double(sorted.count - 1)).rounded()))] }
        return String(format: "n=%d p50=%.2f p95=%.2f max=%.2f ms", sorted.count, pct(0.5), pct(0.95), sorted.last!)
    }
}
