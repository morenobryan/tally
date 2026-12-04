// Answers "when did the frame showing this change reach the screen?" without
// touching the views.
//
// Two observations, both on the main run loop:
//
// 1. A run loop observer at the very end of each turn (`beforeWaiting`/`exit`,
//    ordered after Core Animation's commit observer). When it fires, AppKit has
//    dispatched the event, SwiftUI has run its update, and Core Animation has
//    committed the resulting layer tree: the main thread's work is done. This
//    is the "idle" time.
// 2. A CADisplayLink from the window. The first tick after the idle time hands
//    the commit to the next vsync, so its `targetTimestamp` is when that frame
//    is presented. That is the "presented" time.
//
// The presented time is an estimate: if the render server misses that vsync the
// real frame lands one refresh later, and macOS offers no public per-frame
// presentation feedback for a non-Metal window. The idle time is exact.

import AppKit
import QuartzCore

@MainActor
final class FrameClock: NSObject {
    static let shared = FrameClock()

    struct Timing {
        /// When the main thread finished the run loop turn (commit done).
        let idle: CFTimeInterval
        /// When the display link says the next frame is presented.
        let presented: CFTimeInterval
    }

    private struct Waiter {
        var idle: CFTimeInterval?
        let done: (Timing) -> Void
    }

    private var waiters: [Waiter] = []
    private var link: CADisplayLink?
    private var observer: CFRunLoopObserver?
    private var lastResolved: CFTimeInterval = 0

    private override init() {
        super.init()
        let observer = CFRunLoopObserverCreateWithHandler(
            kCFAllocatorDefault,
            CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue,
            true,
            CFIndex.max,
            { _, _ in
                MainActor.assumeIsolated { FrameClock.shared.turnEnded() }
            }
        )
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
    }

    /// Starts the display link for `window`. Safe to call more than once.
    func attach(to window: NSWindow) {
        guard link == nil else { return }
        let link = window.displayLink(target: self, selector: #selector(tick(_:)))
        link.add(to: .main, forMode: .common)
        link.isPaused = waiters.isEmpty
        self.link = link
    }

    /// Calls `done` once the work queued so far is committed and presented.
    /// Call it while handling the change (for example from an event monitor).
    func nextFrame(_ done: @escaping (Timing) -> Void) {
        waiters.append(Waiter(idle: nil, done: done))
    }

    private func turnEnded() {
        guard !waiters.isEmpty else { return }
        let now = Trace.now()
        for index in waiters.indices where waiters[index].idle == nil {
            waiters[index].idle = now
        }
        link?.isPaused = false
    }

    @objc private func tick(_ link: CADisplayLink) {
        let now = Trace.now()
        var ready: [(Waiter, CFTimeInterval)] = []
        waiters.removeAll { waiter in
            guard let idle = waiter.idle, idle < now else { return false }
            ready.append((waiter, idle))
            return true
        }
        if !ready.isEmpty { lastResolved = now }
        // Linger before pausing: a resumed link can take a frame or more to
        // deliver its first tick, which would read as latency.
        if waiters.isEmpty, now - lastResolved > 2 { link.isPaused = true }
        for (waiter, idle) in ready {
            waiter.done(Timing(idle: idle, presented: link.targetTimestamp))
        }
    }
}
