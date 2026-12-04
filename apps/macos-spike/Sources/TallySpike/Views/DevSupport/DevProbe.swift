// DEV ONLY. Quick timing and a scripted autopilot for measuring the list.
//
// Timing (TALLY_SPIKE_DEV_TIMING=1): for each key the autopilot sends, the
// time from dispatch until the main run loop is about to sleep again, which
// covers the handler, the backend call, SwiftUI's update and AppKit layout
// (not the render server's GPU work). While scrolling, the gaps between
// display-link callbacks; a gap over 1.5 refresh intervals is a dropped frame.
//
// Autopilot (TALLY_SPIKE_DEV_AUTOPILOT): comma-separated steps, run in order:
//   wait:<seconds>                 pause
//   key:<name>[x<count>][@<ms>]    send a key; with a count, a held key that
//                                  auto-repeats every <ms> (default 33)
//                                  names: down up j k return space s x n esc cmdk
//   type:<text>                    type characters (into a focused field)
//   scroll:<points>[@<perFrame>]   scroll the list by display-link ticks
//   shot:<path.png>                screenshot this window
//   appearance:<dark|light>        switch NSApp.appearance
//   sidebar:<id>                   choose a sidebar row, as a click would
//   field:<n>                      make text field n first responder (0 search, 1 composer)
//   click:<x>;<y>                  click at window points from the top-left
//   makekey                        make the window key without activating
//   activate                       activate the app (takes focus from others)
//   log                            print focus, first responder and selection
//   quit                           terminate
// Events go to the window directly (`NSWindow.sendEvent`), so the run needs
// no accessibility permission and, unless a step says `activate`, never
// takes focus from other apps.

import AppKit
import QuartzCore

@MainActor
enum DevProbe {
    private static weak var window: NSWindow?
    private static var steps: [Substring] = []
    private static var pendingInput: (wall: CFTimeInterval, cpu: Double)?
    private static var samples: [String: [Double]] = [:]
    private static var cpuSamples: [String: [Double]] = [:]

    /// Main-thread CPU time in ms. Less sensitive than wall time to a busy
    /// machine, so runs are comparable while other builds compete for cores.
    static func threadCPU() -> Double {
        Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)) / 1_000_000
    }
    private static var currentLabel = ""
    private static var observer: CFRunLoopObserver?
    /// Reports what the root view knows (focus and selection) for `log` steps.
    static var describeState: () -> String = { "" }
    /// Lets the `sidebar` step choose a row through the model.
    static var chooseSidebar: (String) -> Void = { _ in }
    /// Re-reads the backend's snapshot into the model (the first-page prototype).
    static var refresh: () -> Void = {}

    static func start(window: NSWindow) {
        self.window = window
        if DevEnvironment.timing { installObserver() }
        if let script = DevEnvironment.autopilot {
            steps = script.split(separator: ",")
            DevEnvironment.log("autopilot: \(steps.count) steps")
            runNext()
        }
    }

    // MARK: Input-to-idle timing

    private static func installObserver() {
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, CFIndex.max) { _, _ in
            MainActor.assumeIsolated {
                guard let start = pendingInput else { return }
                pendingInput = nil
                samples[currentLabel, default: []].append((CACurrentMediaTime() - start.wall) * 1000)
                cpuSamples[currentLabel, default: []].append(threadCPU() - start.cpu)
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        self.observer = observer
    }

    static func summary(_ values: [Double]) -> String {
        let sorted = values.sorted()
        guard !sorted.isEmpty else { return "n=0" }
        func pct(_ p: Double) -> Double { sorted[min(sorted.count - 1, Int(Double(sorted.count) * p))] }
        return String(format: "n=%d p50 %.2f, p95 %.2f, max %.2f ms", sorted.count, pct(0.5), pct(0.95), sorted.last ?? 0)
    }

    private static func report(_ label: String) {
        guard let wall = samples.removeValue(forKey: label) else { return }
        let cpu = cpuSamples.removeValue(forKey: label) ?? []
        DevEnvironment.log("\(label): input-to-idle wall \(summary(wall)); main-thread CPU \(summary(cpu))")
    }

    // MARK: Autopilot

    private static func runNext() {
        guard !steps.isEmpty else {
            DevEnvironment.log("autopilot: done")
            return
        }
        let step = steps.removeFirst()
        let parts = step.split(separator: ":", maxSplits: 1).map(String.init)
        let verb = parts[0]
        let argument = parts.count > 1 ? parts[1] : ""
        switch verb {
        case "wait":
            after(Double(argument) ?? 1) { runNext() }
        case "key":
            runKey(argument)
        case "type":
            for character in argument {
                send(keyCode: 0, characters: String(character), isRepeat: false)
            }
            after(0.1) { runNext() }
        case "scroll":
            runScroll(argument)
        case "shot":
            // Screenshot this window to a PNG path.
            if let number = window?.windowNumber {
                let task = Process()
                task.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
                task.arguments = ["-x", "-o", "-l", String(number), argument]
                try? task.run()
                task.waitUntilExit()
                DevEnvironment.log("shot \(argument)")
            }
            runNext()
        case "appearance":
            NSApp.appearance = NSAppearance(named: argument == "dark" ? .darkAqua : .aqua)
            after(0.3) { runNext() }
        case "sidebar":
            // Choose a sidebar row by id, as a click would.
            chooseSidebar(argument)
            after(0.2) { runNext() }
        case "field":
            // Makes the Nth text field (0 search, 1 composer) first responder
            // through AppKit, which works in a window that is not key; SwiftUI
            // focus follows. Stands in for a click when the window can't be key.
            if let content = window?.contentView {
                let fields = textFields(in: content)
                if let index = Int(argument), fields.indices.contains(index) {
                    window?.makeFirstResponder(fields[index])
                }
            }
            after(0.2) { runNext() }
        case "click":
            // click:<x>;<y> in points from the window's top-left corner.
            let xy = argument.split(separator: ";").compactMap { Double($0) }
            if xy.count == 2, let window {
                let point = NSPoint(x: xy[0], y: window.frame.height - xy[1])
                for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                    if let event = NSEvent.mouseEvent(
                        with: type, location: point, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1
                    ) {
                        window.sendEvent(event)
                    }
                }
            }
            after(0.2) { runNext() }
        case "makekey":
            // Key status without activating the app, where AppKit allows it.
            window?.makeKey()
            after(0.2) { runNext() }
        case "activate":
            // Brings the app forward; needed for SwiftUI focus moves into
            // text fields. Opt-in, because it takes focus from other apps.
            NSApp.activate(ignoringOtherApps: true)
            window?.makeKeyAndOrderFront(nil)
            after(0.3) { runNext() }
        case "log":
            DevEnvironment.log("state: \(describeState()) firstResponder=\(window?.firstResponder.map { String(describing: type(of: $0)) } ?? "nil") key=\(window?.isKeyWindow ?? false)")
            runNext()
        case "quit":
            NSApp.terminate(nil)
        default:
            DevEnvironment.log("autopilot: unknown step \(step)")
            runNext()
        }
    }

    private static func after(_ seconds: Double, _ body: @escaping @MainActor () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { MainActor.assumeIsolated(body) }
    }

    private static let keys: [String: (code: UInt16, characters: String, flags: NSEvent.ModifierFlags)] = [
        "down": (125, String(UnicodeScalar(NSDownArrowFunctionKey)!), [.function, .numericPad]),
        "up": (126, String(UnicodeScalar(NSUpArrowFunctionKey)!), [.function, .numericPad]),
        "return": (36, "\r", []),
        "space": (49, " ", []),
        "esc": (53, "\u{1b}", []),
        "j": (38, "j", []), "k": (40, "k", []), "s": (1, "s", []), "x": (7, "x", []), "n": (45, "n", []),
        "cmdk": (40, "k", [.command]),
    ]

    private static func runKey(_ argument: String) {
        // name[xCount][@ms]
        var spec = Substring(argument)
        var interval = 33.0
        if let at = spec.firstIndex(of: "@") {
            interval = Double(spec[spec.index(after: at)...]) ?? interval
            spec = spec[..<at]
        }
        var count = 1
        if let times = spec.lastIndex(of: "x"), times != spec.startIndex, let parsed = Int(spec[spec.index(after: times)...]) {
            count = parsed
            spec = spec[..<times]
        }
        let name = String(spec)
        guard let key = keys[name] else {
            DevEnvironment.log("autopilot: unknown key \(name)")
            runNext()
            return
        }
        let label = count > 1 ? "key \(name) x\(count)" : "key \(name)"
        currentLabel = label
        var sent = 0
        func tick() {
            if sent == count {
                send(keyCode: key.code, characters: key.characters, flags: key.flags, isRepeat: false, type: .keyUp)
                report(label)
                after(0.05) { runNext() }
                return
            }
            send(keyCode: key.code, characters: key.characters, flags: key.flags, isRepeat: sent > 0)
            sent += 1
            after(interval / 1000) { tick() }
        }
        tick()
    }

    private static func send(
        keyCode: UInt16,
        characters: String,
        flags: NSEvent.ModifierFlags = [],
        isRepeat: Bool,
        type: NSEvent.EventType = .keyDown
    ) {
        guard let window, let event = NSEvent.keyEvent(
            with: type, location: .zero, modifierFlags: flags,
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: characters, charactersIgnoringModifiers: characters,
            isARepeat: isRepeat, keyCode: keyCode
        ) else { return }
        if type == .keyDown && DevEnvironment.timing { pendingInput = (CACurrentMediaTime(), threadCPU()) }
        if flags.contains(.command), type == .keyDown, NSApp.mainMenu?.performKeyEquivalent(with: event) == true {
            return
        }
        if flags.contains(.command), type == .keyDown, window.performKeyEquivalent(with: event) {
            return
        }
        window.sendEvent(event)
    }

    // MARK: Scrolling

    private static var scrollState: (view: NSScrollView, remaining: CGFloat, perFrame: CGFloat, last: CFTimeInterval, gaps: [Double], lastCPU: Double, cpu: [Double])?
    private static var displayLink: CADisplayLink?

    private static func runScroll(_ argument: String) {
        let parts = argument.split(separator: "@")
        let total = CGFloat(Double(parts.first ?? "") ?? 5000)
        let perFrame = CGFloat(Double(parts.count > 1 ? parts[1] : "") ?? 40)
        guard let content = window?.contentView, let scroll = largestScrollView(in: content) else {
            DevEnvironment.log("autopilot: no scroll view")
            runNext()
            return
        }
        scrollState = (scroll, total, perFrame, 0, [], threadCPU(), [])
        let link = content.displayLink(target: ScrollTicker.shared, selector: #selector(ScrollTicker.tick(_:)))
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    fileprivate static func scrollTick(_ link: CADisplayLink) {
        guard var state = scrollState else { return }
        let now = link.timestamp
        let cpuNow = threadCPU()
        if state.last > 0 {
            state.gaps.append((now - state.last) * 1000)
            state.cpu.append(cpuNow - state.lastCPU)
        }
        state.last = now
        state.lastCPU = cpuNow
        let clip = state.view.contentView
        let maxY = max(0, (state.view.documentView?.frame.height ?? 0) - clip.bounds.height)
        let step = min(state.perFrame, state.remaining)
        var origin = clip.bounds.origin
        origin.y = min(maxY, origin.y + step)
        clip.scroll(to: origin)
        state.view.reflectScrolledClipView(clip)
        state.remaining -= step
        scrollState = state
        if state.remaining <= 0 || origin.y >= maxY {
            link.invalidate()
            displayLink = nil
            let interval = (link.targetTimestamp - link.timestamp) * 1000
            let refresh = interval > 0 ? interval : 16.7
            let dropped = state.gaps.filter { $0 > refresh * 1.5 }.count
            let sorted = state.gaps.sorted()
            let p95 = sorted.isEmpty ? 0 : sorted[min(sorted.count - 1, Int(Double(sorted.count) * 0.95))]
            DevEnvironment.log(String(
                format: "scroll: %d frames, refresh %.1f ms, frame gap p95 %.2f ms, max %.2f ms, %d over 1.5x refresh, reached y=%.0f of %.0f",
                sorted.count, refresh, p95, sorted.last ?? 0, dropped, origin.y, maxY
            ))
            DevEnvironment.log("scroll: main-thread CPU per frame \(summary(state.cpu))")
            scrollState = nil
            after(0.1) { runNext() }
        }
    }

    private static func textFields(in view: NSView) -> [NSTextField] {
        var found: [NSTextField] = []
        func walk(_ view: NSView) {
            if let field = view as? NSTextField, field.isEditable { found.append(field) }
            view.subviews.forEach(walk)
        }
        walk(view)
        return found.sorted { $0.convert($0.bounds, to: nil).maxY > $1.convert($1.bounds, to: nil).maxY }
    }

    private static func largestScrollView(in view: NSView) -> NSScrollView? {
        var best: NSScrollView?
        var stack = [view]
        while let next = stack.popLast() {
            if let scroll = next as? NSScrollView,
               (scroll.documentView?.frame.height ?? 0) > (best?.documentView?.frame.height ?? 0) {
                best = scroll
            }
            stack.append(contentsOf: next.subviews)
        }
        return best
    }
}

@MainActor
private final class ScrollTicker: NSObject {
    static let shared = ScrollTicker()
    @objc func tick(_ link: CADisplayLink) { DevProbe.scrollTick(link) }
}
