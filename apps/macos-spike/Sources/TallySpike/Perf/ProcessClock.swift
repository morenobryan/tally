// When the kernel started this process, on the same clock as NSEvent and
// CADisplayLink timestamps, so launch timing includes exec, dyld and runtime
// setup rather than starting at main().

import Darwin
import QuartzCore

enum ProcessClock {
    /// Process start as a `CACurrentMediaTime()` value, or nil if sysctl fails.
    ///
    /// `kp_proc.p_starttime` is wall-clock time with microsecond resolution.
    /// It is mapped onto the uptime clock by sampling both clocks back to back
    /// now, so the result is accurate to a few microseconds unless the wall
    /// clock is stepped during launch.
    static let start: CFTimeInterval? = {
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        guard sysctl(&mib, UInt32(mib.count), &info, &size, nil, 0) == 0 else { return nil }
        let started = info.kp_proc.p_un.__p_starttime
        var wall = timeval()
        gettimeofday(&wall, nil)
        let uptime = CACurrentMediaTime()
        let age = Double(wall.tv_sec - started.tv_sec)
            + Double(Int64(wall.tv_usec) - Int64(started.tv_usec)) / 1_000_000
        return uptime - age
    }()
}
