// Spike-only drivers for measuring and exercising the overlay. Inert unless
// one of these is set:
//
//   TALLY_SPIKE_CAPTURE_BENCH=N        N open/close cycles, then a summary
//   TALLY_SPIKE_CAPTURE_BENCH_DELAY=ms wait before the first open (1000)
//   TALLY_SPIKE_CAPTURE_TRIGGER=cgevent|inproc
//       cgevent posts the hotkey at the HID tap so it goes through
//       WindowServer and Carbon like a real press (needs post-event access);
//       inproc calls the handler directly.
//   TALLY_SPIKE_CAPTURE_SELFTEST=1     typing, dead keys, marked text, notice
//   TALLY_SPIKE_CAPTURE_HOLD=1|notice|text  open once and stay open
//   TALLY_SPIKE_CAPTURE_EXIT=1         quit when the driver is done
//   TALLY_SPIKE_CAPTURE_SKIP_CHECK=1   skip the delivery check (only when the
//       configured previous app is already frontmost), for early opens
//   TALLY_SPIKE_CAPTURE_PREWARM=0      no prewarm: measure the on-demand path
//   TALLY_SPIKE_CAPTURE_PREVIOUS=com.apple.finder
//       activate this (already running) app before each open, so focus
//       return can be checked; nothing is typed into it
//
// Before posting the hotkey while another app is frontmost, the driver
// confirms delivery with the spike itself frontmost: if another process owns
// the combination, that first press goes to the owner (or to the spike),
// never into the "previous" app, and the driver stops.
//
// Key events other than the hotkey are posted to this process only
// (`CGEvent.postToPid`), never to the frontmost app.

import AppKit
import Carbon.HIToolbox

@MainActor
enum CaptureBench {
    static let env = ProcessInfo.processInfo.environment

    static func startIfRequested(_ controller: CaptureController) {
        let opens = Int(env["TALLY_SPIKE_CAPTURE_BENCH"] ?? "") ?? 0
        let selftest = env["TALLY_SPIKE_CAPTURE_SELFTEST"] == "1"
        let hold = env["TALLY_SPIKE_CAPTURE_HOLD"]
        guard opens > 0 || selftest || hold != nil else { return }
        Task { @MainActor in
            let delay = Double(env["TALLY_SPIKE_CAPTURE_BENCH_DELAY"] ?? "") ?? 1000
            try? await Task.sleep(for: .milliseconds(delay))
            // TALLY_SPIKE_CAPTURE_SKIP_CHECK=1 (early opens): delivery was
            // confirmed by an earlier run and the caller made Finder frontmost.
            let skipCheck = env["TALLY_SPIKE_CAPTURE_SKIP_CHECK"] == "1"
                && NSWorkspace.shared.frontmostApplication?.bundleIdentifier == env["TALLY_SPIKE_CAPTURE_PREVIOUS"]
            if trigger == .carbon, !skipCheck, !(await confirmDelivery(controller)) {
                if env["TALLY_SPIKE_CAPTURE_EXIT"] == "1" { NSApp.terminate(nil) }
                return
            }
            if opens > 0 { await bench(controller, opens: opens) }
            if selftest { await selfTest(controller) }
            if let hold { await holdOpen(controller, mode: hold) }
            if env["TALLY_SPIKE_CAPTURE_EXIT"] == "1" { NSApp.terminate(nil) }
        }
    }

    // MARK: Triggers

    static var canPost: Bool { CGPreflightPostEventAccess() }

    static var trigger: CaptureController.Source {
        switch env["TALLY_SPIKE_CAPTURE_TRIGGER"] {
        case "inproc": .inproc
        case "cgevent": .carbon
        default: canPost ? .carbon : .inproc
        }
    }

    /// Opens the overlay. Returns when the frame milestone is recorded.
    static func open(_ controller: CaptureController) async -> CaptureProbe.Sample? {
        let sample = await withCheckedContinuation { (done: CheckedContinuation<CaptureProbe.Sample?, Never>) in
            var resumed = false
            controller.probe.onSample = { sample in
                guard !resumed else { return }
                resumed = true
                done.resume(returning: sample)
            }
            if trigger == .carbon, let spec = controller.hotkeySpec {
                lastPost = CACurrentMediaTime()
                postHotkey(spec)
            } else {
                controller.hotkeyPressed(eventTime: CACurrentMediaTime(), source: .inproc)
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
                guard !resumed else { return }
                resumed = true
                CaptureLog.write("capture bench: open timed out (hotkey not delivered?)")
                done.resume(returning: nil)
            }
        }
        controller.probe.onSample = nil
        return sample
    }

    /// When the driver last posted the hotkey (CACurrentMediaTime).
    static var lastPost: TimeInterval = 0
    static var postToEvent: [Double] = []
    static var postToCommit: [Double] = []
    static var postToVsync: [Double] = []

    static func postHotkey(_ spec: HotkeySpec) {
        let source = CGEventSource(stateID: .hidSystemState)
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(spec.keyCode), keyDown: down)
            event?.flags = spec.cgFlags
            event?.post(tap: .cghidEventTap)
        }
    }

    /// Posts one key to this process only.
    static func key(_ code: Int, flags: CGEventFlags = [], wait: Int = 40) async {
        let source = CGEventSource(stateID: .privateState)
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(code), keyDown: down)
            event?.flags = flags
            event?.postToPid(getpid())
        }
        try? await Task.sleep(for: .milliseconds(wait))
    }

    static func escape(_ controller: CaptureController) async {
        if canPost {
            await key(kVK_Escape, wait: 0)
        } else {
            controller.cancelVisible()
        }
    }

    static func frontmost() -> String {
        NSWorkspace.shared.frontmostApplication?.localizedName ?? "none"
    }

    /// One press before the run; true when our handler saw it. Frontmost is
    /// the spike, or the configured previous app (Finder: the test combo has
    /// no binding there, so a misdelivered press does nothing).
    static func confirmDelivery(_ controller: CaptureController) async -> Bool {
        guard controller.hotkeySpec != nil else { return false }
        if await activatePrevious() == nil {
            NSApp.activate(ignoringOtherApps: true)
            try? await Task.sleep(for: .milliseconds(300))
        }
        let front = NSWorkspace.shared.frontmostApplication
        let safe = front == .current || front?.bundleIdentifier == env["TALLY_SPIKE_CAPTURE_PREVIOUS"]
        guard safe else {
            CaptureLog.write("capture delivery check: front=\(frontmost()) is neither the spike nor the configured previous app; not posting")
            return false
        }
        let sample = await open(controller)
        if sample == nil {
            CaptureLog.write("capture delivery check FAILED: \(controller.hotkeySpec!) registered but presses are not delivered here (another app owns it)")
            return false
        }
        await escape(controller)
        try? await Task.sleep(for: .milliseconds(300))
        CaptureLog.write("capture delivery check ok (this first open is the cold sample)")
        return true
    }

    static func activatePrevious() async -> NSRunningApplication? {
        guard let id = env["TALLY_SPIKE_CAPTURE_PREVIOUS"],
              let app = NSRunningApplication.runningApplications(withBundleIdentifier: id).first else { return nil }
        if NSWorkspace.shared.frontmostApplication != app {
            NSApp.yieldActivation(to: app)
            app.activate(from: .current, options: [])
            for _ in 0..<40 where NSWorkspace.shared.frontmostApplication != app {
                try? await Task.sleep(for: .milliseconds(25))
            }
        }
        try? await Task.sleep(for: .milliseconds(200))
        return app
    }

    // MARK: Bench

    static func bench(_ controller: CaptureController, opens: Int) async {
        CaptureLog.write("capture bench: display=\(NSScreen.main?.maximumFramesPerSecond ?? 0)Hz panel=\(CaptureController.reusesPanel ? "reuse" : "fresh") warm=\(CaptureController.rendersWhenWarming ? "render" : "build") activate=\(CaptureController.activation) field=\(CaptureModel.usesSwiftUIField ? "swiftui" : "appkit") trigger=\(trigger.rawValue) canPost=\(canPost) hotkey=\(controller.hotkeySpec?.description ?? "none") front=\(frontmost())")
        var returned = 0, expected = 0
        for _ in 0..<opens {
            _ = await activatePrevious()
            let before = NSWorkspace.shared.frontmostApplication
            guard let sample = await open(controller) else { continue }
            if trigger == .carbon {
                postToEvent.append((sample.event - lastPost) * 1000)
                postToCommit.append((sample.commit - lastPost) * 1000)
                postToVsync.append((sample.vsync - lastPost) * 1000)
            }
            try? await Task.sleep(for: .milliseconds(150))
            CaptureLog.write("capture while open: front=\(frontmost()) spikeActive=\(NSApp.isActive) panelKey=\(controller.visible?.isKeyWindow ?? false)")
            await escape(controller)
            try? await Task.sleep(for: .milliseconds(350))
            let after = NSWorkspace.shared.frontmostApplication
            if let before, before != .current {
                expected += 1
                if after == before { returned += 1 }
            }
            func name(_ app: NSRunningApplication?) -> String {
                guard let app else { return "none" }
                return "\(app.localizedName ?? "?")(\(app.processIdentifier)\(app == .current ? ",self" : ""))"
            }
            CaptureLog.write("capture focus: before=\(name(before)) after=\(name(after))")
        }
        let samples = controller.probe.samples
        for kind in [CaptureProbe.Kind.cold, .warm, .unprepared] {
            let set = samples.filter { $0.kind == kind }
            guard !set.isEmpty else { continue }
            CaptureLog.write("capture summary \(kind.rawValue) event→vsync: \(CaptureProbe.summary(set.map(\.latency)))")
            CaptureLog.write("capture summary \(kind.rawValue) event→commit: \(CaptureProbe.summary(set.map { $0.ms($0.commit) }))")
            CaptureLog.write("capture summary \(kind.rawValue) event→onscreen: \(CaptureProbe.summary(set.map { $0.ms($0.onscreen) }))")
            CaptureLog.write("capture summary \(kind.rawValue) focusedAtCommit: \(set.filter(\.focusedAtCommit).count)/\(set.count)")
        }
        if !postToEvent.isEmpty {
            CaptureLog.write("capture summary warm post→carbonEvent: \(CaptureProbe.summary(postToEvent))")
            CaptureLog.write("capture summary warm post→commit: \(CaptureProbe.summary(postToCommit))")
            CaptureLog.write("capture summary warm post→vsync: \(CaptureProbe.summary(postToVsync))")
        }
        CaptureLog.write("capture summary focus returned to previous app: \(returned)/\(expected)")
    }

    // MARK: Self test

    static func fieldText(_ controller: CaptureController) -> String {
        guard let panel = controller.visible else { return "<closed>" }
        if let editor = panel.firstResponder as? NSTextView { return editor.string }
        return panel.model.field?.stringValue ?? panel.model.text
    }

    static func selfTest(_ controller: CaptureController) async {
        let sink = controller.sink as? MockCaptureSink
        let layout = TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue()
        let name = layout.flatMap { TISGetInputSourceProperty($0, kTISPropertyLocalizedName) }
            .map { Unmanaged<CFString>.fromOpaque($0).takeUnretainedValue() as String } ?? "?"
        CaptureLog.write("selftest: keyboard layout=\(name) canPost=\(canPost)")

        // 1. Plain typing and filing.
        _ = await activatePrevious()
        _ = await open(controller)
        for code in [kVK_ANSI_H, kVK_ANSI_I] { await key(code) }
        CaptureLog.write("selftest typed: \(fieldText(controller).debugDescription)")
        await key(kVK_Return)
        CaptureLog.write("selftest after ↵: visible=\(controller.visible != nil) filed=\(sink?.lines.last?.debugDescription ?? "nil")")
        try? await Task.sleep(for: .milliseconds(200))

        // 2. Empty title → inline notice, panel stays.
        _ = await open(controller)
        await key(kVK_Return)
        try? await Task.sleep(for: .milliseconds(100))
        CaptureLog.write("selftest empty ↵: visible=\(controller.visible != nil) notice=\(controller.visible?.model.notice ?? "nil")")

        // 3. Dead keys: ⌥e e (ABC/US) and ' e (US International).
        await key(kVK_ANSI_E, flags: .maskAlternate)
        let markedAfterDead = (controller.visible?.firstResponder as? NSTextView)?.hasMarkedText() ?? false
        await key(kVK_ANSI_E)
        await key(kVK_Space)
        await key(kVK_ANSI_Quote)
        await key(kVK_ANSI_E)
        CaptureLog.write("selftest dead keys (⌥e e, space, ' e): \(fieldText(controller).debugDescription) markedAfterDeadKey=\(markedAfterDead)")

        // 4. Marked text through NSTextInputClient (what an IME calls):
        //    Return must not file while composing.
        if let editor = controller.visible?.firstResponder as? NSTextView {
            editor.string = ""
            editor.setMarkedText("にほん", selectedRange: NSRange(location: 3, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            let count = sink?.lines.count ?? 0
            CaptureLog.write("selftest marked: text=\(editor.string.debugDescription) hasMarked=\(editor.hasMarkedText()) range=\(NSStringFromRange(editor.markedRange()))")
            await key(kVK_Return)
            CaptureLog.write("selftest ↵ while composing: filed=\((sink?.lines.count ?? 0) > count) visible=\(controller.visible != nil) hasMarked=\(editor.hasMarkedText()) text=\(editor.string.debugDescription)")
            editor.insertText("日本", replacementRange: NSRange(location: NSNotFound, length: 0))
            CaptureLog.write("selftest committed: text=\(editor.string.debugDescription) hasMarked=\(editor.hasMarkedText())")
            await key(kVK_Return)
            CaptureLog.write("selftest ↵ after commit: visible=\(controller.visible != nil) filed=\(sink?.lines.last?.debugDescription ?? "nil")")
        }
        if controller.visible != nil { await escape(controller) }
        try? await Task.sleep(for: .milliseconds(300))

        // 5. Pressed while the spike itself is frontmost: closing returns to
        //    the list window, not to another app. Open from Finder (which
        //    activates the spike), bring the list forward while the panel is
        //    up, then press again: the press now comes from the spike.
        _ = await activatePrevious()
        _ = await open(controller)
        let list = NSApp.windows.first { !($0 is CapturePanel) && $0.canBecomeMain && $0.isVisible }
        list?.makeKeyAndOrderFront(nil)
        try? await Task.sleep(for: .milliseconds(300))
        CaptureLog.write("selftest list forward: front=\(frontmost()) listKey=\(list?.isKeyWindow ?? false)")
        _ = await open(controller)
        await escape(controller)
        try? await Task.sleep(for: .milliseconds(400))
        CaptureLog.write("selftest esc after in-app press: front=\(frontmost()) self=\(NSWorkspace.shared.frontmostApplication == .current) listKey=\(list?.isKeyWindow ?? false) list=\(list?.title ?? "none")")
        CaptureLog.write("selftest sink lines: \(sink?.lines ?? [])")
    }

    // MARK: Hold (screenshots)

    static func holdOpen(_ controller: CaptureController, mode: String) async {
        _ = await open(controller)
        switch mode {
        case "notice": await key(kVK_Return)
        case "text": for code in [kVK_ANSI_B, kVK_ANSI_U, kVK_ANSI_Y, kVK_Space, kVK_ANSI_M, kVK_ANSI_I, kVK_ANSI_L, kVK_ANSI_K] { await key(code, wait: 10) }
        default: break
        }
        CaptureLog.write("capture hold: window=\(controller.visible?.windowNumber ?? 0)")
        try? await Task.sleep(for: .seconds(Double(env["TALLY_SPIKE_CAPTURE_HOLD_SECONDS"] ?? "") ?? 4))
        if controller.visible != nil { await escape(controller) }
    }
}
