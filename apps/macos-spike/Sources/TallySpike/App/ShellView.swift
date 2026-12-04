// The window's content: RootView (agent D's) over the Paper & Ink background,
// filling the whole window including the title bar strip, so the traffic
// lights float over the content the way they do in the GPUI app. Also hooks
// the NSWindow for the chrome tweaks SwiftUI does not expose.

import AppKit
import SwiftUI

struct ShellView: View {
    let backend: any TallyBackend

    var body: some View {
        let _ = LaunchTimer.markFirstBody()
        RootView(backend: backend)
            .frame(
                minWidth: WindowMetrics.minimumSize.width,
                maxWidth: .infinity,
                minHeight: WindowMetrics.minimumSize.height,
                maxHeight: .infinity
            )
            .background(PaperInk.background)
            .background(WindowHook())
            .ignoresSafeArea()
    }
}

/// A zero-size view whose only job is to reach its NSWindow once.
private struct WindowHook: NSViewRepresentable {
    func makeNSView(context: Context) -> HookView { HookView() }
    func updateNSView(_ nsView: HookView, context: Context) {}

    final class HookView: NSView {
        private var configured = false

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window, !configured else { return }
            configured = true
            LaunchTimer.note("window attached")
            configure(window)
        }

        private func configure(_ window: NSWindow) {
            window.title = "Tally Spike"
            window.titleVisibility = .hidden
            window.titlebarAppearsTransparent = true
            window.styleMask.insert(.fullSizeContentView)
            window.titlebarSeparatorStyle = .none
            window.backgroundColor = NSColor(PaperInk.background)
            window.isOpaque = true
            window.tabbingMode = .disallowed
            window.isRestorable = false
            window.contentMinSize = WindowMetrics.minimumSize
            window.setContentSize(WindowMetrics.defaultSize)
            window.center()

            Activation.bringToFront(window: window)
            LaunchTimer.windowReady(window)
            LaunchTimer.whenInteractive { [weak window] in
                if let window { Autopilot.start(in: window) }
            }
        }
    }
}
