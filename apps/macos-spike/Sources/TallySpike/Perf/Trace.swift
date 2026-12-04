// Timing output for the spike, in the spirit of the Rust app's TALLY_TRACE:
// one-line, greppable records on stderr, every one prefixed `tally-spike`.
// Printing is on by default (this is a measurement spike); set
// TALLY_SPIKE_TRACE=0 to silence it.

import Foundation
import QuartzCore

enum Trace {
    static let enabled: Bool = ProcessInfo.processInfo.environment["TALLY_SPIKE_TRACE"] != "0"

    /// Writes `tally-spike <line>` to stderr, unbuffered.
    static func log(_ line: String) {
        guard enabled else { return }
        FileHandle.standardError.write(Data(("tally-spike " + line + "\n").utf8))
    }

    /// Now, on the clock NSEvent timestamps and CADisplayLink use (seconds of
    /// uptime from `mach_absolute_time`).
    @inline(__always)
    static func now() -> CFTimeInterval { CACurrentMediaTime() }

    /// Seconds as milliseconds with one decimal: "12.3ms".
    static func ms(_ seconds: Double) -> String {
        String(format: "%.1fms", seconds * 1000)
    }
}

/// Percentile summaries over a list of durations in seconds.
struct Samples {
    private(set) var values: [Double] = []

    var count: Int { values.count }
    var isEmpty: Bool { values.isEmpty }

    mutating func add(_ value: Double) { values.append(value) }

    /// "p50 4.1ms · p95 8.2ms · max 12.0ms (n=300)"
    func summary(precise: Bool = false) -> String {
        guard !values.isEmpty else { return "no samples" }
        let sorted = values.sorted()
        func percentile(_ p: Double) -> Double {
            let rank = Int((p * Double(sorted.count - 1)).rounded())
            return sorted[min(max(rank, 0), sorted.count - 1)]
        }
        let format: (Double) -> String = precise
            ? { String(format: "%.3fms", $0 * 1000) }
            : Trace.ms
        return "p50 \(format(percentile(0.5))) · p95 \(format(percentile(0.95))) · max \(format(sorted.last!)) (n=\(sorted.count))"
    }
}
