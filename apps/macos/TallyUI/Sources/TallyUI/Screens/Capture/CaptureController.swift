// Global capture: hotkey or ⌘⇧N → prewarmed panel → file or cancel → focus back.
//
// Ported from `install_capture`, `show_overlay`, `open_overlay` (app.rs) and
// `CaptureOverlayView::{prepare, finish, submit}` (ui/capture_overlay.rs).
// The window work lives behind `CaptureEnvironment` so the request flow is
// unit tested without windows; `AppKitCaptureEnvironment` is the real one.

import AppKit

/// Something focus can be handed back to when the panel closes
/// (`FrontmostApp` in tally-platform).
@MainActor
protocol CaptureFocusTarget: AnyObject {
    var name: String { get }
    var isTerminated: Bool { get }
    /// Asks macOS to activate it; false when refused.
    func activate() -> Bool
}

/// One overlay panel. The controller owns at most one ready and one visible.
@MainActor
protocol CaptureSurface: AnyObject {
    /// The field's current text, including any marked (composing) text.
    var draft: String { get }
    /// Whether an input method is composing in the field.
    var isComposing: Bool { get }
    /// Whether the panel is the key window.
    var isKey: Bool { get }
    /// The refusal shown under the field.
    var notice: String? { get set }
    /// The confirmation shown after a capture was filed ("Added to Inbox").
    var info: String? { get set }
    /// Prepares it hidden: focus the field, render one invisible frame.
    func warm()
    /// Centres, focuses and orders it front, then activates the app.
    func present(for request: CaptureRequest)
    /// Orders it out.
    func dismiss()
    /// Back to a fresh panel: empty field, no notice or confirmation, field focused.
    func reset()
    /// Where the typed line's preview comes from (the backend's parser).
    func setPreviewSource(_ source: @escaping @Sendable (String) -> String)
}

extension CaptureSurface {
    func setPreviewSource(_ source: @escaping @Sendable (String) -> String) {}
}

/// The platform side of capture: panels, the frontmost app, the list window.
@MainActor
protocol CaptureEnvironment: AnyObject {
    /// Builds a hidden panel whose keys go to `onKey`, which returns whether
    /// it handled the key.
    func makeSurface(onKey: @escaping (CaptureKey, CaptureSurface) -> Bool) -> CaptureSurface
    /// The frontmost application unless it is this process.
    func frontmostOtherApp() -> CaptureFocusTarget?
    /// Brings Tally's own list window forward (`return_to_list`).
    func returnToList()
    /// Writes one diagnostic line (stderr in the app).
    func log(_ line: String)
}

@MainActor
public final class CaptureController {
    public enum HotkeyStatus: Equatable, Sendable {
        /// No global hotkey was requested.
        case none
        /// The spec did not parse or Carbon refused it; local capture still works.
        case unavailable(String)
        /// Carbon accepted it. Another process may still own it (Carbon accepts
        /// duplicates silently), so this is not proof of delivery.
        case registered(HotkeySpec)
        /// A press reached this process.
        case confirmed(HotkeySpec)
    }

    public let backend: CaptureBackend
    public private(set) var hotkeyStatus: HotkeyStatus = .none

    let environment: CaptureEnvironment
    private var queue: CaptureRequestQueue!
    private var hotkey: GlobalHotkey?
    private var launchObserver: NSObjectProtocol?
    /// Hidden, fully built, waiting for the next press.
    private(set) var ready: CaptureSurface?
    /// On screen now.
    private(set) var visible: CaptureSurface?
    /// Where focus goes when the panel closes; nil means Tally's list.
    private(set) var previous: CaptureFocusTarget?
    /// The panel showing "Added to Inbox" before it closes; keys other than
    /// esc do nothing meanwhile, so ↵ cannot file the same draft twice.
    private var confirming: CaptureSurface?
    /// Runs its work after the confirmation beat (~600 ms).
    private let afterConfirmation: (@escaping @MainActor () -> Void) -> Void

    init(
        backend: CaptureBackend,
        environment: CaptureEnvironment,
        schedule: ((@escaping @MainActor () -> Void) -> Void)? = nil,
        afterConfirmation: ((@escaping @MainActor () -> Void) -> Void)? = nil
    ) {
        self.backend = backend
        self.environment = environment
        self.afterConfirmation = afterConfirmation ?? { work in
            DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(600)) {
                MainActor.assumeIsolated { work() }
            }
        }
        let deliver: (CaptureRequest) -> Void = { [weak self] request in self?.handle(request) }
        if let schedule {
            queue = CaptureRequestQueue(schedule: schedule, deliver: deliver)
        } else {
            queue = CaptureRequestQueue(deliver: deliver)
        }
    }

    // MARK: Installing

    /// Creates the controller for the running app: registers `hotkey` (pass nil
    /// for none; the real app keeps the default ⌥Space) and, unless `prewarm` is
    /// false, prepares the hidden panel just after launch. Safe to call before
    /// or after `NSApplication` finishes launching.
    ///
    /// `returnToList` brings the list window forward when a capture that came
    /// from Tally itself closes; the default activates the first visible
    /// main-capable window.
    public static func install(
        backend: CaptureBackend,
        hotkey: String? = HotkeySpec.defaultCaptureSpelling,
        prewarm: Bool = true,
        returnToList: (@MainActor () -> Void)? = nil
    ) -> CaptureController {
        let environment = AppKitCaptureEnvironment(returnToList: returnToList)
        let controller = CaptureController(backend: backend, environment: environment)
        let start = { [weak controller] in
            guard let controller else { return }
            controller.registerHotkey(hotkey)
            // Like `schedule_prewarm`: let the launch frame go first.
            if prewarm {
                DispatchQueue.main.async {
                    DispatchQueue.main.async { MainActor.assumeIsolated { controller.prewarm() } }
                }
            }
        }
        if NSApp?.isRunning == true {
            start()
        } else {
            controller.launchObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.didFinishLaunchingNotification, object: nil, queue: .main
            ) { [weak controller] _ in
                MainActor.assumeIsolated {
                    if let token = controller?.launchObserver { NotificationCenter.default.removeObserver(token) }
                    controller?.launchObserver = nil
                    start()
                }
            }
        }
        return controller
    }

    /// Registers (or replaces) the global hotkey. nil removes it.
    public func registerHotkey(_ spelling: String?) {
        hotkey?.unregister()
        hotkey = nil
        guard let spelling else {
            hotkeyStatus = .none
            return
        }
        let spec: HotkeySpec
        do {
            spec = try HotkeySpec.parse(spelling)
        } catch {
            hotkeyStatus = .unavailable("\(error)")
            environment.log("tally: global hotkey \(spelling) is unavailable: \(error)")
            return
        }
        switch GlobalHotkey.register(spec, handler: { [weak self] time in
            MainActor.assumeIsolated { self?.carbonHotkeyPressed(eventTime: time) }
        }) {
        case .success(let registered):
            hotkey = registered
            hotkeyStatus = .registered(spec)
        case .failure(let error):
            hotkeyStatus = .unavailable("\(error)")
            environment.log("tally: global hotkey \(spelling) is unavailable: \(error)")
        }
    }

    func setHotkeyStatusForTesting(_ status: HotkeyStatus) {
        hotkeyStatus = status
    }

    // MARK: Requests

    /// A press of the global hotkey (Carbon calls this on the main thread).
    /// The press arriving here is the proof that this process owns it.
    func carbonHotkeyPressed(eventTime: TimeInterval) {
        if case .registered(let spec) = hotkeyStatus { hotkeyStatus = .confirmed(spec) }
        queue.hotkey(eventTime: eventTime)
    }

    /// ⌘⇧N / `Capture…`: opens the overlay; closing it returns to the list.
    public func requestLocal() {
        queue.local()
    }

    /// Opens the overlay as if the hotkey had been pressed (in-process trigger
    /// for the gallery and drivers; no synthetic key events).
    public func requestFromHotkey() {
        queue.hotkey(eventTime: CACurrentMediaTime())
    }

    /// Prepares one hidden panel unless one is ready or visible (`should_prewarm`).
    public func prewarm() {
        guard shouldPrewarm(ready: ready, visible: visible) else { return }
        let surface = makeSurface()
        ready = surface
        surface.warm()
    }

    public var isVisible: Bool { visible != nil }

    /// Whether the visible panel is the key window.
    public var isKey: Bool { visible?.isKey ?? false }

    /// Closes the visible overlay as esc does.
    public func cancel() {
        if let visible { finish(visible) }
    }

    func handle(_ request: CaptureRequest) {
        let local = request.isLocal
        // Snapshot before any window work can change the frontmost app.
        let front = local ? nil : environment.frontmostOtherApp()
        if !local { queue.acknowledgeHotkey() }
        if let panel = visible {
            // `prepare(previous, replace_invoker || !window.is_window_active())`:
            // keep the draft; refresh where focus returns.
            if front != nil || local || !panel.isKey { previous = front }
            // A press during the "Added to Inbox" beat reopens the panel: end
            // the beat so its pending timer cannot close it again.
            if confirming === panel {
                confirming = nil
                panel.info = nil
            }
            panel.present(for: request)
            return
        }
        let panel = ready ?? makeSurface()
        ready = nil
        visible = panel
        previous = front
        panel.present(for: request)
    }

    private func makeSurface() -> CaptureSurface {
        let surface = environment.makeSurface { [weak self] key, surface in
            self?.handleKey(key, from: surface) ?? false
        }
        let backend = backend
        surface.setPreviewSource { text in backend.preview(text) }
        return surface
    }

    // MARK: Keys

    /// `undo_keys_available` for the visible panel: whether ⌘Z/⌘⇧Z belong to
    /// Tally's journal rather than the field. The Shell menu uses it to
    /// validate Undo/Redo while the panel is key.
    public var undoKeysAvailable: Bool {
        guard let visible else { return false }
        return CaptureKeyRouter.undoKeysAvailable(text: visible.draft, isComposing: visible.isComposing)
    }

    /// Menu Undo while the panel is key: forwards only when the draft is empty.
    public func undo(isRepeat: Bool = false) {
        guard undoKeysAvailable, backend.canUndo else { return }
        backend.undoShortcut(isRepeat: isRepeat)
    }

    /// Menu Redo while the panel is key.
    public func redo(isRepeat: Bool = false) {
        guard undoKeysAvailable, backend.canRedo else { return }
        backend.redoShortcut(isRepeat: isRepeat)
    }

    /// Routes one key from a panel. Returns whether it was consumed.
    func handleKey(_ key: CaptureKey, from surface: CaptureSurface) -> Bool {
        let action = CaptureKeyRouter.route(
            key, text: surface.draft, isComposing: surface.isComposing,
            canUndo: backend.canUndo, canRedo: backend.canRedo
        )
        if confirming === surface {
            if surface.draft.isEmpty {
                // Only esc acts during the confirmation beat, so ↵ cannot file
                // anything twice.
                if case .cancel = action { finish(surface) }
                return true
            }
            // The user typed during the beat: it is over, the text is theirs.
            endConfirmation(surface)
        }
        switch action {
        case .submit:
            submit(from: surface)
            return true
        case .cancel:
            finish(surface)
            return true
        case .undo(let isRepeat):
            backend.undoShortcut(isRepeat: isRepeat)
            return true
        case .redo(let isRepeat):
            backend.redoShortcut(isRepeat: isRepeat)
            return true
        case .swallow:
            return true
        case .passThrough:
            return false
        }
    }

    /// Files through the backend, then closes only on durable success.
    private func submit(from surface: CaptureSurface) {
        switch submitCapture(text: surface.draft, isComposing: surface.isComposing, backend: backend) {
        case .ignored: break
        case .filed:
            // Clear the field first so nothing filed lingers; text typed during
            // the beat is then new and must survive the timer.
            surface.reset()
            surface.info = L("Added to Inbox")
            confirming = surface
            afterConfirmation { [weak self] in
                // A panel closed meanwhile (esc) or reopened is already gone.
                guard let self, self.confirming === surface else { return }
                if surface.draft.isEmpty {
                    self.finish(surface)
                } else {
                    self.endConfirmation(surface)
                }
            }
        case .refused(let message): surface.notice = message
        }
    }

    /// Ends the confirmation beat but keeps the panel open.
    private func endConfirmation(_ surface: CaptureSurface) {
        if confirming === surface { confirming = nil }
        surface.info = nil
    }

    // MARK: Closing

    /// Closes the panel, hands focus back, and keeps a fresh panel ready.
    func finish(_ surface: CaptureSurface) {
        // A late close for a panel that is no longer current changes nothing
        // (`clear_if_current`).
        guard surface === visible else { return }
        if confirming === surface { confirming = nil }
        visible = nil
        surface.dismiss()
        let target = previous
        previous = nil
        if let target {
            if target.isTerminated || !target.activate() {
                environment.log("tally: could not return focus to the previous application")
            }
        } else {
            environment.returnToList()
        }
        // Same result as a fresh panel: empty field, no notice.
        surface.reset()
        if ready == nil {
            ready = surface
        }
    }
}
