// Global capture: hotkey → prewarmed panel → file or cancel → focus back.
//
// Ported from `install_capture`, `show_overlay`, `open_overlay` and
// `CaptureOverlayView::{prepare, finish}` in crates/tally-app. The one entry
// point is `CaptureController.install()`, called once at launch.
//
// Environment (spike only):
//   TALLY_SPIKE_HOTKEY=ctrl+alt+cmd+space   use another combination
//       (⌃⌥Space is macOS's "next input source"; avoid it)
//   TALLY_SPIKE_APPEARANCE=light|dark   force NSApp.appearance
//   TALLY_SPIKE_CAPTURE_FIELD=swiftui   SwiftUI TextField instead of NSTextField
//   TALLY_SPIKE_CAPTURE_PANEL=fresh     build a new panel after each close (as
//       the Rust app does) instead of resetting and reusing the rendered one
//   TALLY_SPIKE_CAPTURE_WARM=build      only build the view tree when
//       prewarming, without rendering one invisible frame
//   TALLY_SPIKE_CAPTURE_ACTIVATE=sync|deferred|off  when to activate the app
//       (default deferred: after the panel's first frame is committed)
//   TALLY_SPIKE_CAPTURE_BENCH=N         see CaptureBench.swift

import AppKit
import SwiftUI

@MainActor
final class CaptureController {
    static private(set) var shared: CaptureController?

    /// Installs the hotkey and prepares the hidden panel. Safe to call from
    /// `App.init` (before NSApp runs) or later; repeated calls are ignored.
    static func install(sink: CaptureSink? = nil) {
        guard shared == nil else { return }
        let controller = CaptureController(sink: sink ?? MockCaptureSink())
        shared = controller
        if NSApp?.isRunning == true {
            controller.start()
        } else {
            controller.launchObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.didFinishLaunchingNotification, object: nil, queue: .main
            ) { _ in
                MainActor.assumeIsolated { controller.start() }
            }
        }
    }

    let sink: CaptureSink
    let probe = CaptureProbe()
    private(set) var hotkeySpec: HotkeySpec?
    private var hotkey: GlobalHotkey?
    private var launchObserver: NSObjectProtocol?
    /// Hidden, fully built, waiting for the next press.
    private var ready: CapturePanel?
    /// On screen now.
    private(set) var visible: CapturePanel?
    /// Where focus goes when the panel closes; nil means Tally's own list.
    private var previous: NSRunningApplication?

    private init(sink: CaptureSink) {
        self.sink = sink
    }

    private func start() {
        if let observer = launchObserver { NotificationCenter.default.removeObserver(observer) }
        launchObserver = nil
        switch ProcessInfo.processInfo.environment["TALLY_SPIKE_APPEARANCE"] {
        case "dark": NSApp.appearance = NSAppearance(named: .darkAqua)
        case "light": NSApp.appearance = NSAppearance(named: .aqua)
        default: break
        }
        CaptureFonts.ensureRegistered()
        registerHotkey()
        // Like `schedule_prewarm`: let the launch frame go first, then build.
        if ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE_PREWARM"] != "0" {
            DispatchQueue.main.async { [self] in prewarm(reason: "launch") }
        }
        CaptureBench.startIfRequested(self)
    }

    private func registerHotkey() {
        let env = ProcessInfo.processInfo.environment["TALLY_SPIKE_HOTKEY"]
        let requested = env.flatMap(HotkeySpec.parse) ?? .defaultCapture
        var candidates = [requested]
        // Only a same-process duplicate fails here: Carbon returned noErr for
        // ⌥Space while the real Tally already owned it, and WindowServer kept
        // delivering presses to Tally. Ownership can only be confirmed by a
        // press actually arriving (see CaptureBench.confirmDelivery).
        if env == nil, let fallback = HotkeySpec.parse("ctrl+alt+cmd+space") { candidates.append(fallback) }
        for spec in candidates {
            switch GlobalHotkey.register(spec, handler: { [weak self] time in
                self?.hotkeyPressed(eventTime: time, source: .carbon)
            }) {
            case .success(let registered):
                hotkey = registered
                hotkeySpec = spec
                CaptureLog.write("capture hotkey registered: \(spec)")
                return
            case .failure(let error):
                CaptureLog.write("capture hotkey \(spec) unavailable: \(error)")
            }
        }
        CaptureLog.write("capture: no global hotkey; only the in-process trigger works")
    }

    // MARK: Panels

    private func makePanel() -> CapturePanel {
        let model = CaptureModel()
        let panel = CapturePanel(model: model)
        model.onSubmit = { [weak self, weak panel] text in
            guard let self, let panel else { return }
            self.submit(text, from: panel)
        }
        model.onCancel = { [weak self, weak panel] in
            guard let self, let panel else { return }
            self.finish(panel)
        }
        // Build the SwiftUI tree (and the AppKit field) now, not on first show.
        panel.contentView?.layoutSubtreeIfNeeded()
        return panel
    }

    static let reusesPanel = ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE_PANEL"] != "fresh"
    static let rendersWhenWarming = ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE_WARM"] != "build"

    private func prewarm(reason: String) {
        guard ready == nil, visible == nil else { return }
        let started = CACurrentMediaTime()
        let panel = makePanel()
        ready = panel
        // Focus the field while hidden: the field editor is created and
        // inserted now, so showing changes nothing inside the window.
        focusField(panel)
        if Self.rendersWhenWarming { renderInvisibly(panel) }
        CaptureLog.write(String(format: "capture prewarm (%@): %.2f ms field=%@ render=%@",
                                reason, (CACurrentMediaTime() - started) * 1000,
                                panel.model.field == nil ? "pending" : "built", "\(Self.rendersWhenWarming)"))
    }

    /// Orders the panel in fully transparent, click-through and off-screen
    /// for one commit, so the first visible open does not pay for SwiftUI's
    /// first render, the window's backing store and layer tree. It never
    /// becomes key and cannot take focus.
    private func renderInvisibly(_ panel: CapturePanel) {
        panel.alphaValue = 0
        panel.ignoresMouseEvents = true
        panel.setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
        panel.orderFrontRegardless()
        panel.contentView?.displayIfNeeded()
        panel.isWarming = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self, weak panel] in
            guard let self, let panel, panel.isWarming, panel !== self.visible else { return }
            panel.isWarming = false
            panel.orderOut(nil)
            panel.alphaValue = 1
            panel.ignoresMouseEvents = false
        }
    }

    // MARK: Hotkey

    enum Source: String { case carbon, inproc }

    func hotkeyPressed(eventTime: TimeInterval, source: Source) {
        let entered = CACurrentMediaTime()
        // Snapshot the frontmost app before anything can change it.
        let front = NSWorkspace.shared.frontmostApplication
        let other = (front == NSRunningApplication.current) ? nil : front

        if let panel = visible {
            // Re-press while open: keep the draft, refresh where to return.
            if other != nil || !panel.isKeyWindow { previous = other }
            probe.begin(eventTime: eventTime, entered: entered, source: source, kind: .reshow, panel: panel)
            show(panel)
            return
        }
        let kind: CaptureProbe.Kind = (ready != nil) ? (probe.opens == 0 ? .cold : .warm) : .unprepared
        let panel = ready ?? makePanel()
        ready = nil
        visible = panel
        previous = other
        probe.begin(eventTime: eventTime, entered: entered, source: source, kind: kind, panel: panel)
        show(panel)
    }

    private func show(_ panel: CapturePanel) {
        var marks: [(String, CFTimeInterval)] = [("start", CACurrentMediaTime())]
        func mark(_ name: String) { marks.append((name, CACurrentMediaTime())) }
        if panel.isWarming || panel.alphaValue < 1 {
            panel.isWarming = false
            panel.alphaValue = 1
            panel.ignoresMouseEvents = false
        }
        panel.centreOnActiveScreen()
        focusField(panel)
        if CaptureModel.usesSwiftUIField { panel.model.showCount += 1 }
        mark("responder")
        // Show first, then activate for input methods, then reassert key
        // status in case activation promoted another window (show_overlay).
        panel.orderFrontRegardless()
        mark("orderFront")
        panel.makeKey()
        mark("makeKey")
        switch Self.activation {
        case "sync":
            NSApp.activate(ignoringOtherApps: true)
            panel.makeKey()
        case "off":
            break
        default:
            // Activating can block the main thread on a WindowServer round
            // trip; the panel is already key and drawable without it, so let
            // its first frame go out first.
            afterNextCommit { [weak panel] in
                guard let panel, panel.isVisible else { return }
                NSApp.activate(ignoringOtherApps: true)
                panel.makeKey()
            }
        }
        mark("activate")
        probe.shown(panel)
        if CaptureProbe.verbose {
            let steps = zip(marks.dropFirst(), marks).map { String(format: "%@=%.2f", $0.0.0, ($0.0.1 - $0.1.1) * 1000) }
            CaptureLog.write("capture show steps (ms): " + steps.joined(separator: " "))
        }
    }

    /// Makes the field first responder unless its field editor already is.
    private func focusField(_ panel: CapturePanel) {
        guard let field = panel.model.field else { return }
        if let editor = panel.firstResponder as? NSTextView, editor.delegate === field { return }
        panel.makeFirstResponder(field)
    }

    static let activation = ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE_ACTIVATE"] ?? "deferred"

    /// Runs `work` once, after Core Animation's commit at the end of this
    /// run-loop pass (CA's observer has order 2,000,000).
    private func afterNextCommit(_ work: @escaping @MainActor () -> Void) {
        let activities = CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue
        let observer = CFRunLoopObserverCreateWithHandler(nil, activities, false, 2_050_000) { _, _ in
            MainActor.assumeIsolated { work() }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    // MARK: Closing

    private func submit(_ raw: String, from panel: CapturePanel) {
        let text = raw.replacingOccurrences(of: "\r\n", with: " ")
            .components(separatedBy: .newlines).joined(separator: " ")
        do {
            try sink.capture(text)
        } catch {
            panel.model.notice = (error as? CaptureRejection)?.message ?? "\(error)"
            return
        }
        finish(panel)
    }

    /// Closes the panel, returns focus, and prepares a fresh hidden panel.
    func finish(_ panel: CapturePanel) {
        guard panel === visible else { return }
        visible = nil
        panel.orderOut(nil)
        let target = previous
        previous = nil
        if let target, !target.isTerminated {
            NSApp.yieldActivation(to: target)
            if !target.activate(from: .current, options: []) && !target.activate(options: []) {
                CaptureLog.write("capture: could not return focus to \(target.localizedName ?? "?")")
            }
        } else {
            returnToList()
        }
        probe.closed(returnedTo: target)
        if Self.reusesPanel {
            // Same result as a fresh panel: an empty field and no notice.
            panel.model.notice = nil
            panel.model.text = ""
            panel.model.field?.stringValue = ""
            (panel.firstResponder as? NSTextView)?.string = ""
            focusField(panel)
            ready = panel
        } else {
            DispatchQueue.main.async { [self] in prewarm(reason: "after close") }
        }
    }

    private func returnToList() {
        let list = NSApp.windows.first { !($0 is CapturePanel) && $0.canBecomeMain && $0.isVisible }
        list?.makeKeyAndOrderFront(nil)
    }

    /// Esc, for drivers that cannot post key events.
    func cancelVisible() {
        if let visible { finish(visible) }
    }
}
