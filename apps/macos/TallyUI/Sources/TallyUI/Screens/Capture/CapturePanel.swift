// The AppKit side of capture: the panel, the frontmost app, the list window.
//
// AppKit: the overlay must appear over whatever app is frontmost without
// taking activation away from it until Tally is ready, join every Space and
// full-screen app, be prepared and focused while hidden, and be reused. A
// SwiftUI `Window`/`WindowGroup` scene can do none of that; a borderless,
// non-activating `NSPanel` at pop-up level (what the original Rust app's pop-up window
// is) can. Its content is SwiftUI (`CaptureView`).

import AppKit
import SwiftUI

/// The running app that was frontmost before the press (`FrontmostApp`).
@MainActor
final class RunningAppTarget: CaptureFocusTarget {
    let app: NSRunningApplication
    init(_ app: NSRunningApplication) { self.app = app }

    var name: String { app.localizedName ?? app.bundleIdentifier ?? "pid \(app.processIdentifier)" }
    var isTerminated: Bool { app.isTerminated }

    func activate() -> Bool {
        // AppKit: macOS 14 cooperative activation: yield first, then ask.
        NSApp.yieldActivation(to: app)
        return app.activate(from: .current, options: []) || app.activate(options: [])
    }
}

@MainActor
final class AppKitCaptureEnvironment: CaptureEnvironment {
    private let customReturnToList: (@MainActor () -> Void)?
    /// Open-latency instrumentation (dev drivers); nil in normal use.
    var probe: CaptureProbe?

    init(returnToList: (@MainActor () -> Void)?) {
        customReturnToList = returnToList
    }

    func makeSurface(onKey: @escaping (CaptureKey, CaptureSurface) -> Bool) -> CaptureSurface {
        let panel = CapturePanel(onKey: onKey)
        panel.environment = self
        return panel
    }

    func frontmostOtherApp() -> CaptureFocusTarget? {
        guard let front = NSWorkspace.shared.frontmostApplication, front != NSRunningApplication.current else {
            return nil
        }
        return RunningAppTarget(front)
    }

    func returnToList() {
        if let customReturnToList {
            customReturnToList()
            return
        }
        let list = NSApp.windows.first { !($0 is CapturePanel) && $0.canBecomeMain && $0.isVisible }
        list?.makeKeyAndOrderFront(nil)
    }

    func log(_ line: String) {
        FileHandle.standardError.write(Data((line + "\n").utf8))
    }
}

enum CaptureMetrics {
    // The original Rust app's CAPTURE_WIDTH / CAPTURE_HEIGHT.
    static let width: CGFloat = 560
    static let height: CGFloat = 132
    static let cornerRadius: CGFloat = TallyRadius.panel
    /// The original Rust app's default text size, which the field inherits.
    static let fieldSize: CGFloat = 16
    static let fieldHeight: CGFloat = 22
}

/// State the SwiftUI content observes.
@MainActor
final class CaptureModel: ObservableObject {
    @Published var notice: String?
    @Published var info: String?
    /// "P2 · due Fri · Work": what the parser recognised in the typed line.
    @Published var preview = ""
    /// Where the preview comes from; the controller sets it to the backend's parser.
    var previewSource: @Sendable (String) -> String = { _ in "" }
    /// The AppKit field, once the hosting view has built it.
    weak var field: NSTextField?
    var onKey: (CaptureKey) -> Bool = { _ in false }

    /// How long the line must rest before its preview is asked for.
    static let previewDelay: Duration = .milliseconds(80)
    /// Waits out the delay; tests replace it so no real clock runs.
    var sleep: (Duration) async -> Void = { try? await Task.sleep(for: $0) }
    /// How many times the source was asked (tests).
    private(set) var previewRequests = 0
    private var pendingText: String?
    /// The text the preview must still match when a result arrives.
    private var currentText: String?
    /// The worker call in flight; the next one waits for it (single flight).
    private var flight: Task<String, Never>?
    private var previewTask: Task<Void, Never>?

    /// The line changed. The preview is coalesced: it is asked for once, for
    /// the latest text, after the line rests for `previewDelay`; a newer edit
    /// replaces a waiting one, and a call never overlaps another. An empty
    /// line has none and is not parsed.
    func textChanged(_ text: String) {
        previewTask?.cancel()
        guard !text.trimmingCharacters(in: .whitespaces).isEmpty else {
            pendingText = nil
            currentText = nil
            if !preview.isEmpty { preview = "" }
            return
        }
        pendingText = text
        currentText = text
        let sleep = sleep
        previewTask = Task { [weak self] in
            await sleep(Self.previewDelay)
            guard !Task.isCancelled, let self, let latest = pendingText else { return }
            pendingText = nil
            previewRequests += 1
            // The parser runs off the main actor, one call at a time; the
            // result applies only if the line has not moved on or been filed.
            let source = previewSource
            let previous = flight
            let call = Task.detached { () -> String in
                _ = await previous?.value
                return source(latest)
            }
            flight = call
            let next = await call.value
            guard !Task.isCancelled, currentText == latest else { return }
            if next != preview { preview = next }
        }
    }

    /// Waits for the coalesced preview (tests).
    func settlePreview() async { await previewTask?.value }

    /// Drops any waiting preview and clears the line's (a fresh panel).
    func resetPreview() {
        previewTask?.cancel()
        pendingText = nil
        currentText = nil
        preview = ""
    }
}

final class CapturePanel: NSPanel, CaptureSurface {
    let model = CaptureModel()
    weak var environment: AppKitCaptureEnvironment?
    /// Ordered in invisibly by `warm`; `present` takes it over.
    private var isWarming = false
    private let editor: NSTextView = {
        // AppKit: a custom field editor is the only way to give an
        // NSTextField an accent caret and Tally's selection colour, and to
        // make inserted and pasted text one line before AppKit's own
        // single-line conversion turns CRLF into two spaces.
        let editor = CaptureFieldEditor()
        editor.isFieldEditor = true
        editor.allowsUndo = true
        editor.insertionPointColor = NSColor(PaperInk.accent)
        editor.selectedTextAttributes = [.backgroundColor: NSColor(PaperInk.selected)]
        return editor
    }()

    init(onKey: @escaping (CaptureKey, CaptureSurface) -> Bool) {
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: CaptureMetrics.width, height: CaptureMetrics.height),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        isFloatingPanel = true
        level = .popUpMenu
        // All Spaces, including over full-screen apps; not in Exposé or ⌘`.
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient, .ignoresCycle]
        hidesOnDeactivate = false
        isReleasedWhenClosed = false
        isMovable = false
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        animationBehavior = .none
        becomesKeyOnlyIfNeeded = false
        title = L("Capture…")

        model.onKey = { [weak self] key in
            guard let self else { return false }
            return onKey(key, self)
        }
        let hosting = NSHostingView(rootView: CaptureView(model: model))
        hosting.frame = NSRect(x: 0, y: 0, width: CaptureMetrics.width, height: CaptureMetrics.height)
        hosting.sizingOptions = []
        contentView = hosting
        // Build the SwiftUI tree (and the AppKit field) now, not on first show.
        hosting.layoutSubtreeIfNeeded()
    }

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func fieldEditor(_ createFlag: Bool, for object: Any?) -> NSText? {
        if object is NSTextField { return editor }
        return super.fieldEditor(createFlag, for: object)
    }

    // MARK: CaptureSurface

    var draft: String {
        if let active = activeEditor { return active.string }
        return model.field?.stringValue ?? ""
    }

    var isComposing: Bool { activeEditor?.hasMarkedText() ?? false }

    var isKey: Bool { isKeyWindow }

    var notice: String? {
        get { model.notice }
        set { model.notice = newValue }
    }

    var info: String? {
        get { model.info }
        set { model.info = newValue }
    }

    /// The field editor when it is editing the capture field.
    private var activeEditor: NSTextView? {
        guard let field = model.field, let editor = firstResponder as? NSTextView,
              editor.isFieldEditor, editor.delegate === field else { return nil }
        return editor
    }

    func setPreviewSource(_ source: @escaping @Sendable (String) -> String) {
        model.previewSource = source
    }

    func warm() {
        // Focus the field while hidden: the field editor is inserted now, so
        // showing changes nothing inside the window.
        focusField()
        renderInvisibly()
    }

    /// Orders the panel in fully transparent, click-through and off-screen for
    /// one commit, so the first visible open does not pay for SwiftUI's first
    /// render, the backing store and the layer tree. It never becomes key.
    private func renderInvisibly() {
        alphaValue = 0
        ignoresMouseEvents = true
        setFrameOrigin(NSPoint(x: -20_000, y: -20_000))
        orderFrontRegardless()
        contentView?.displayIfNeeded()
        isWarming = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.isWarming else { return }
                self.endWarming()
                self.orderOut(nil)
            }
        }
    }

    private func endWarming() {
        isWarming = false
        alphaValue = 1
        ignoresMouseEvents = false
    }

    func present(for request: CaptureRequest) {
        let probe = environment?.probe
        probe?.begin(request: request, panel: self)
        if isWarming || alphaValue < 1 { endWarming() }
        centreOnActiveScreen()
        focusField()
        // `show_overlay`: show first, then activate for input methods, then
        // reassert key status in case activation promoted another window.
        orderFrontRegardless()
        makeKey()
        // Activating can block on a WindowServer round trip; the panel is
        // already key and drawable, so let its first frame go out first.
        afterNextCommit { [weak self] in
            guard let self, self.isVisible else { return }
            NSApp.activate(ignoringOtherApps: true)
            self.makeKey()
        }
        probe?.shown(self)
    }

    func dismiss() {
        orderOut(nil)
    }

    func reset() {
        model.notice = nil
        model.info = nil
        model.resetPreview()
        model.field?.stringValue = ""
        if let activeEditor {
            activeEditor.string = ""
            activeEditor.undoManager?.removeAllActions(withTarget: activeEditor.textStorage as Any)
        }
        editor.undoManager?.removeAllActions()
        focusField()
    }

    // MARK: Helpers

    /// Makes the field first responder unless its field editor already is.
    func focusField() {
        guard let field = model.field, activeEditor == nil else { return }
        makeFirstResponder(field)
    }

    /// Centres on the screen with the pointer, like `Bounds::centered(None, …)`.
    private func centreOnActiveScreen() {
        let mouse = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { $0.frame.contains(mouse) } ?? NSScreen.main
        guard let visible = screen?.visibleFrame else { return }
        setFrameOrigin(NSPoint(
            x: (visible.midX - CaptureMetrics.width / 2).rounded(),
            y: (visible.midY - CaptureMetrics.height / 2).rounded()
        ))
    }

    /// Runs `work` once, after Core Animation's commit at the end of this
    /// run-loop pass (CA's observer has order 2,000,000).
    private func afterNextCommit(_ work: @escaping @MainActor () -> Void) {
        let activities = CFRunLoopActivity.beforeWaiting.rawValue | CFRunLoopActivity.exit.rawValue
        let observer = CFRunLoopObserverCreateWithHandler(nil, activities, false, 2_050_000) { _, _ in
            MainActor.assumeIsolated { work() }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    // MARK: Command keys

    /// ⌘ shortcuts reach the key window before the main menu. The overlay
    /// forwards ⌘Z/⌘⇧Z to the journal when the draft is empty, and performs
    /// the standard editing commands itself so they work with or without an
    /// Edit menu.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard event.type == .keyDown, isKeyWindow else { return super.performKeyEquivalent(with: event) }
        let key = CaptureKey(event: event)
        if model.onKey(key) { return true }
        guard key.command, !key.control, !key.option, !isComposing,
              case .character(let character) = key.name else {
            return super.performKeyEquivalent(with: event)
        }
        let selector: Selector? = switch (character.lowercased(), key.shift) {
        case ("a", false): #selector(NSText.selectAll(_:))
        case ("c", false): #selector(NSText.copy(_:))
        case ("x", false): #selector(NSText.cut(_:))
        case ("v", false): #selector(NSText.paste(_:))
        case ("z", false): Selector(("undo:"))
        case ("z", true): Selector(("redo:"))
        default: nil
        }
        if let selector, let activeEditor, activeEditor.tryToPerform(selector, with: self) {
            return true
        }
        return super.performKeyEquivalent(with: event)
    }
}

/// The capture field's editor: committed text (typed, IME-committed, pasted)
/// goes through `singleLine` first, like `replace_committed` in Rust.
final class CaptureFieldEditor: NSTextView {
    override func insertText(_ string: Any, replacementRange: NSRange) {
        if let plain = string as? String {
            super.insertText(singleLine(plain), replacementRange: replacementRange)
        } else if let attributed = string as? NSAttributedString {
            super.insertText(singleLine(attributed.string), replacementRange: replacementRange)
        } else {
            super.insertText(string, replacementRange: replacementRange)
        }
    }

    override func readSelection(from pboard: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
        guard let text = pboard.string(forType: .string) else { return super.readSelection(from: pboard, type: type) }
        insertText(text, replacementRange: selectedRange())
        return true
    }
}

extension CaptureKey {
    init(event: NSEvent) {
        let flags = event.modifierFlags
        let name: Name
        switch Int(event.keyCode) {
        case 36, 76: name = .returnKey // Return, keypad Enter
        case 53: name = .escape
        default:
            if let characters = event.charactersIgnoringModifiers, !characters.isEmpty {
                name = .character(characters)
            } else {
                name = .other
            }
        }
        self.init(
            name: name,
            command: flags.contains(.command), shift: flags.contains(.shift),
            option: flags.contains(.option), control: flags.contains(.control),
            isRepeat: event.isARepeat
        )
    }

    /// The key behind a field-editor command, using the event being handled
    /// for modifiers and auto-repeat.
    init?(command selector: Selector, event: NSEvent?) {
        let name: Name
        switch selector {
        case #selector(NSResponder.insertNewline(_:)),
             #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)),
             #selector(NSResponder.insertLineBreak(_:)):
            name = .returnKey
        case #selector(NSResponder.cancelOperation(_:)):
            name = .escape
        default:
            return nil
        }
        let flags = event?.modifierFlags ?? []
        self.init(
            name: name,
            command: flags.contains(.command), shift: flags.contains(.shift),
            option: flags.contains(.option), control: flags.contains(.control),
            isRepeat: event?.type == .keyDown && event?.isARepeat == true
        )
    }
}
