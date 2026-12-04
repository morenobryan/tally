// Development drivers for the capture gallery: measuring and exercising the
// overlay. Inert unless TALLY_CAPTURE_DRIVE is set.
//
//   TALLY_CAPTURE_DRIVE=bench:N          N open/close cycles, then a summary
//   TALLY_CAPTURE_DRIVE=selftest         keys, refusal, undo forwarding, focus return
//   TALLY_CAPTURE_DRIVE=hold[:text|notice]  open once and stay open (screenshots)
//   TALLY_CAPTURE_TRIGGER=cgevent|inproc cgevent posts the gallery hotkey through
//       WindowServer and Carbon like a real press (needs post-event access);
//       inproc (default) calls the controller directly
//   TALLY_CAPTURE_PREVIOUS=com.apple.finder  activate this running app before
//       each open, to check focus return; nothing is typed into it
//   TALLY_CAPTURE_HOLD_SECONDS=4         how long `hold` stays open
//   TALLY_CAPTURE_EXIT=1                 quit when done
//
// Safety: the hotkey is posted only after one press is confirmed to reach this
// process; every other key goes to this process only (`postToPid`).

import AppKit
import Carbon.HIToolbox

@MainActor
enum CaptureDriver {
    static let env = ProcessInfo.processInfo.environment

    static func startIfRequested(controller: CaptureController, backend: MockCaptureBackend) {
        guard let drive = env["TALLY_CAPTURE_DRIVE"] else { return }
        guard let environment = controller.environment as? AppKitCaptureEnvironment else { return }
        let probe = CaptureProbe()
        environment.probe = probe
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(1200))
            let driver = Run(controller: controller, backend: backend, probe: probe)
            if driver.trigger == .cgevent, !(await driver.confirmDelivery()) {
                log("delivery check FAILED: the hotkey is registered but presses do not arrive here; stopping")
            } else {
                let parts = drive.split(separator: ":").map(String.init)
                switch parts[0] {
                case "bench": await driver.bench(opens: Int(parts.dropFirst().first ?? "") ?? 20)
                case "selftest": await driver.selfTest()
                case "hold": await driver.hold(mode: parts.dropFirst().first ?? "")
                default: log("unknown drive \(drive)")
                }
            }
            if env["TALLY_CAPTURE_EXIT"] == "1" { NSApp.terminate(nil) }
        }
    }

    static func log(_ line: String) {
        FileHandle.standardError.write(Data("tally capture \(line)\n".utf8))
    }

    @MainActor
    final class Run {
        enum Trigger { case cgevent, inproc }
        let controller: CaptureController
        let backend: MockCaptureBackend
        let probe: CaptureProbe
        let trigger: Trigger
        var failures = 0

        init(controller: CaptureController, backend: MockCaptureBackend, probe: CaptureProbe) {
            self.controller = controller
            self.backend = backend
            self.probe = probe
            trigger = (env["TALLY_CAPTURE_TRIGGER"] == "cgevent" && CGPreflightPostEventAccess()) ? .cgevent : .inproc
        }

        var spec: HotkeySpec? {
            switch controller.hotkeyStatus {
            case .registered(let spec), .confirmed(let spec): spec
            default: nil
            }
        }

        var panel: CapturePanel? { controller.visible as? CapturePanel }

        /// Opens the overlay; returns its sample once the frame is measured.
        func open() async -> CaptureProbe.Sample? {
            await withCheckedContinuation { (done: CheckedContinuation<CaptureProbe.Sample?, Never>) in
                var resumed = false
                probe.onSample = { sample in
                    guard !resumed else { return }
                    resumed = true
                    done.resume(returning: sample)
                }
                if trigger == .cgevent, let spec, spec != HotkeySpec.defaultCapture {
                    let source = CGEventSource(stateID: .hidSystemState)
                    for down in [true, false] {
                        let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(spec.carbonKeyCode), keyDown: down)
                        event?.flags = spec.cgFlags
                        event?.post(tap: .cghidEventTap)
                    }
                } else {
                    controller.requestFromHotkey()
                }
                DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
                    guard !resumed else { return }
                    resumed = true
                    CaptureDriver.log("open timed out (hotkey not delivered?)")
                    done.resume(returning: nil)
                }
            }
        }

        /// One press with the gallery or the configured previous app frontmost
        /// (the test combination has no binding there); true when it arrived.
        func confirmDelivery() async -> Bool {
            guard spec != nil else { return false }
            if await activatePrevious() == nil {
                NSApp.activate(ignoringOtherApps: true)
                try? await Task.sleep(for: .milliseconds(300))
            }
            let front = NSWorkspace.shared.frontmostApplication
            guard front == .current || front?.bundleIdentifier == env["TALLY_CAPTURE_PREVIOUS"] else {
                CaptureDriver.log("delivery check: frontmost is \(front?.localizedName ?? "none") pid \(front?.processIdentifier ?? 0) (this is \(getpid())); not posting")
                return false
            }
            guard await open() != nil else { return false }
            await key(kVK_Escape)
            try? await Task.sleep(for: .milliseconds(300))
            CaptureDriver.log("delivery check ok: \(controller.hotkeyStatus)")
            return true
        }

        @discardableResult
        func activatePrevious() async -> NSRunningApplication? {
            guard let id = env["TALLY_CAPTURE_PREVIOUS"],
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

        /// Posts one key to this process only.
        func key(_ code: Int, flags: CGEventFlags = [], wait: Int = 50) async {
            let source = CGEventSource(stateID: .privateState)
            for down in [true, false] {
                let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(code), keyDown: down)
                event?.flags = flags
                event?.postToPid(getpid())
            }
            try? await Task.sleep(for: .milliseconds(wait))
        }

        func type(_ codes: [Int]) async {
            for code in codes { await key(code, wait: 15) }
            try? await Task.sleep(for: .milliseconds(60))
        }

        /// Polls `condition` for up to `seconds` (WindowServer activation is asynchronous).
        func waitUntil(seconds: Double = 1.5, _ condition: () -> Bool) async -> Bool {
            let deadline = CACurrentMediaTime() + seconds
            while CACurrentMediaTime() < deadline {
                if condition() { return true }
                try? await Task.sleep(for: .milliseconds(25))
            }
            return condition()
        }

        func check(_ name: String, _ ok: Bool, _ detail: String = "") {
            if !ok { failures += 1 }
            CaptureDriver.log("selftest \(ok ? "PASS" : "FAIL") \(name)\(detail.isEmpty ? "" : ": \(detail)")")
        }

        static func frontName() -> String {
            NSWorkspace.shared.frontmostApplication?.localizedName ?? "none"
        }

        // MARK: Bench

        func bench(opens: Int) async {
            CaptureDriver.log("bench: trigger=\(trigger) display=\(NSScreen.main?.maximumFramesPerSecond ?? 0)Hz hotkey=\(spec?.description ?? "none") front=\(Self.frontName())")
            var returned = 0, expected = 0
            var returnTimes: [Double] = []
            for _ in 0..<opens {
                await activatePrevious()
                let before = NSWorkspace.shared.frontmostApplication
                guard await open() != nil else { continue }
                try? await Task.sleep(for: .milliseconds(150))
                await key(kVK_Escape, wait: 0)
                if let before, before != .current {
                    expected += 1
                    let started = CACurrentMediaTime()
                    if await waitUntil(seconds: 1.5, { NSWorkspace.shared.frontmostApplication == before }) {
                        returned += 1
                        returnTimes.append((CACurrentMediaTime() - started) * 1000)
                    } else {
                        CaptureDriver.log("focus not returned: front=\(Self.frontName()) active=\(NSApp.isActive)")
                    }
                } else {
                    try? await Task.sleep(for: .milliseconds(350))
                }
            }
            let samples = probe.samples
            for kind in ["cold", "warm"] {
                let set = samples.filter { $0.kind == kind }
                guard !set.isEmpty else { continue }
                CaptureDriver.log("summary \(kind) event→vsync: \(CaptureProbe.summary(set.map { $0.ms($0.vsync) }))")
                CaptureDriver.log("summary \(kind) event→commit: \(CaptureProbe.summary(set.map { $0.ms($0.commit) }))")
                CaptureDriver.log("summary \(kind) focusedAtCommit: \(set.filter(\.focusedAtCommit).count)/\(set.count)")
            }
            CaptureDriver.log("summary focus returned to previous app: \(returned)/\(expected) (esc→frontmost \(CaptureProbe.summary(returnTimes)))")
        }

        // MARK: Self test

        func selfTest() async {
            let start = backend.captured.count

            // Typing and ↵ files, closes, and focus goes back.
            let previous = await activatePrevious()
            _ = await open()
            check("opens visible and focused", panel?.isKeyWindow == true && panel?.draft == "")
            await type([kVK_ANSI_H, kVK_ANSI_I])
            check("typing reaches the field", panel?.draft == "hi", panel?.draft.debugDescription ?? "closed")
            await key(kVK_Return, wait: 400)
            check("↵ files and closes", !controller.isVisible && backend.captured.last == "hi")
            if let previous {
                let returned = await waitUntil { NSWorkspace.shared.frontmostApplication == previous }
                check("focus returns to the previous app", returned, Self.frontName())
            }

            // Blank ↵ does nothing.
            _ = await open()
            await type([kVK_Space, kVK_Space])
            await key(kVK_Return)
            check("blank ↵ keeps the panel, draft and no notice",
                  controller.isVisible && panel?.draft == "  " && panel?.notice == nil)

            // A refusal keeps the exact draft and shows the notice.
            backend.refuseNext = "the disk is full"
            await type([kVK_ANSI_X])
            await key(kVK_Return)
            check("refusal shows the notice and keeps the draft",
                  controller.isVisible && panel?.draft == "  x" && panel?.notice == "could not capture the task: the disk is full",
                  "\(panel?.draft.debugDescription ?? "-") \(panel?.notice ?? "nil")")

            // Modified ↵ neither files nor inserts a line break.
            await key(kVK_Return, flags: .maskAlternate)
            await key(kVK_Return, flags: .maskControl)
            check("⌥↵ and ⌃↵ do nothing", controller.isVisible && panel?.draft == "  x")

            // ⌘A + paste of multi-line text stays one line. The user's
            // clipboard is saved first and put back afterwards.
            let board = NSPasteboard.general
            let saved = (board.pasteboardItems ?? []).map { item in
                let copy = NSPasteboardItem()
                for type in item.types { if let data = item.data(forType: type) { copy.setData(data, forType: type) } }
                return copy
            }
            board.clearContents()
            board.setString("a\r\nb\nc\u{2028}d\te", forType: .string)
            await key(kVK_ANSI_A, flags: .maskCommand)
            await key(kVK_ANSI_V, flags: .maskCommand)
            check("⌘A ⌘V pastes one line", panel?.draft == "a b c d e", panel?.draft.debugDescription ?? "-")
            board.clearContents()
            if !saved.isEmpty { board.writeObjects(saved) }

            // Backspace removes a grapheme cluster.
            await key(kVK_Delete)
            check("⌫ removes one grapheme", panel?.draft == "a b c d ", panel?.draft.debugDescription ?? "-")

            // ⌘Z with a draft never reaches the journal.
            let undosBefore = backend.shortcutCalls.count
            await key(kVK_ANSI_Z, flags: .maskCommand)
            check("⌘Z with a draft stays in the field", backend.shortcutCalls.count == undosBefore)

            // Clear the draft: ⌘Z now undoes through the app, ⌘⇧Z redoes.
            await key(kVK_ANSI_A, flags: .maskCommand)
            await key(kVK_Delete)
            let count = backend.captured.count
            await key(kVK_ANSI_Z, flags: .maskCommand)
            check("⌘Z with an empty draft forwards undo", backend.captured.count == count - 1 && controller.isVisible,
                  backend.lastNotice ?? "nil")
            await key(kVK_ANSI_Z, flags: [.maskCommand, .maskShift])
            check("⌘⇧Z forwards redo", backend.captured.count == count, backend.lastNotice ?? "nil")

            // esc closes without filing; a reopened panel is fresh.
            await type([kVK_ANSI_Q])
            await key(kVK_Escape, wait: 300)
            check("esc closes without filing", !controller.isVisible && backend.captured.count == count)
            _ = await open()
            check("reopened panel is empty with no notice", panel?.draft == "" && panel?.notice == nil)

            // Re-press while open keeps the draft.
            await type([kVK_ANSI_K])
            _ = await open()
            check("re-press keeps the draft", panel?.draft == "k")
            await key(kVK_Escape, wait: 300)

            // Local capture returns to the list window.
            controller.requestLocal()
            try? await Task.sleep(for: .milliseconds(300))
            await key(kVK_Escape, wait: 400)
            let list = NSApp.windows.first { !($0 is CapturePanel) && $0.canBecomeMain && $0.isVisible }
            check("local capture closes back to the list", list?.isKeyWindow == true, "front=\(Self.frontName())")

            // ⌘⇧N in the list window opens it too (the gallery's SwiftUI shortcut).
            await key(kVK_ANSI_N, flags: [.maskCommand, .maskShift], wait: 300)
            check("⌘⇧N opens local capture", controller.isVisible && panel?.isKeyWindow == true)

            // Dead keys compose through the field editor (⌥e e on ABC/US).
            await key(kVK_ANSI_E, flags: .maskAlternate)
            let composing = panel?.isComposing ?? false
            await key(kVK_ANSI_E)
            check("dead key composes", panel?.draft == "é", "markedAfterDeadKey=\(composing) draft=\(panel?.draft.debugDescription ?? "-")")
            await key(kVK_Escape, wait: 300)

            CaptureDriver.log("selftest done: \(failures) failure(s); filed \(backend.captured.count - start) new")
        }

        // MARK: Hold

        func hold(mode: String) async {
            _ = await open()
            switch mode {
            case "text":
                await type([kVK_ANSI_B, kVK_ANSI_U, kVK_ANSI_Y, kVK_Space, kVK_ANSI_M, kVK_ANSI_I, kVK_ANSI_L, kVK_ANSI_K])
            case "notice":
                backend.refuseNext = "the disk is full"
                await type([kVK_ANSI_B, kVK_ANSI_U, kVK_ANSI_Y, kVK_Space, kVK_ANSI_M, kVK_ANSI_I, kVK_ANSI_L, kVK_ANSI_K])
                await key(kVK_Return)
            default: break
            }
            let list = NSApp.windows.first { !($0 is CapturePanel) && $0.canBecomeMain && $0.isVisible }
            CaptureDriver.log("hold: window=\(panel?.windowNumber ?? 0) list=\(list?.windowNumber ?? 0)")
            try? await Task.sleep(for: .seconds(Double(env["TALLY_CAPTURE_HOLD_SECONDS"] ?? "") ?? 4))
            if controller.isVisible { await key(kVK_Escape) }
        }
    }
}
