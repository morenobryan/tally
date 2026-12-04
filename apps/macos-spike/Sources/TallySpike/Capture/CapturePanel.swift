// The borderless, always-on-top panel that hosts the capture view.
//
// GPUI's `WindowKind::PopUp` (what the Rust app uses) is an `NSPanel` at
// pop-up level that joins all spaces; this is the same thing spelled out.

import AppKit
import SwiftUI

final class CapturePanel: NSPanel {
    let model: CaptureModel
    /// Ordered in invisibly by the prewarm; `show` takes it over.
    var isWarming = false
    private let editor: NSTextView = {
        let editor = NSTextView()
        editor.isFieldEditor = true
        editor.insertionPointColor = NSColor(PaperInk.accent)
        editor.selectedTextAttributes = [.backgroundColor: NSColor(PaperInk.selected)]
        return editor
    }()

    init(model: CaptureModel) {
        self.model = model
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

        let hosting = NSHostingView(rootView: CaptureView(model: model))
        hosting.frame = NSRect(x: 0, y: 0, width: CaptureMetrics.width, height: CaptureMetrics.height)
        hosting.sizingOptions = []
        contentView = hosting
    }

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    /// An accent caret, like Tally's painted field.
    override func fieldEditor(_ createFlag: Bool, for object: Any?) -> NSText? {
        if object is NSTextField, !CaptureModel.usesSwiftUIField { return editor }
        return super.fieldEditor(createFlag, for: object)
    }

    /// Centres on the screen with the pointer (the active screen), like
    /// `Bounds::centered(None, …)`.
    func centreOnActiveScreen() {
        let mouse = NSEvent.mouseLocation
        let screen = NSScreen.screens.first { $0.frame.contains(mouse) } ?? NSScreen.main
        guard let visible = screen?.visibleFrame else { return }
        setFrameOrigin(NSPoint(
            x: (visible.midX - CaptureMetrics.width / 2).rounded(),
            y: (visible.midY - CaptureMetrics.height / 2).rounded()
        ))
    }
}
