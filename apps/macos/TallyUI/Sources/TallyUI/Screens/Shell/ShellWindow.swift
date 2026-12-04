// Window chrome the original Rust app set in `open_list`: a transparent title bar with
// the content painted to the top edge, the traffic lights floated to (16, 14)
// over the sidebar, the appearance preference, and the 36 pt drag strip.

import AppKit
import SwiftUI

/// The main window's size, from `open_list`. The app's `Window` scene uses
/// these with `.windowStyle(.hiddenTitleBar)`.
public enum ShellWindowMetrics {
    public static let defaultSize = CGSize(width: 1040, height: 720)
    public static let minimumSize = CGSize(width: 760, height: 560)
    /// `traffic_light_position`: the close button's top-left, from the window's top-left.
    public static let trafficLights = CGPoint(x: 16, y: 14)
    /// The startup error window (`run_startup_error`).
    public static let startupErrorSize = CGSize(width: 640, height: 280)
}

/// Configures the hosting NSWindow once it exists.
// AppKit: SwiftUI on macOS 14 cannot move the traffic lights, hide the title
// bar separator, disable tabbing or set the window's appearance reliably
// (`preferredColorScheme(nil)` does not return a window to the system scheme).
struct ShellWindowChrome: NSViewRepresentable {
    let theme: ThemeMode

    func makeNSView(context: Context) -> ChromeView { ChromeView() }

    func updateNSView(_ view: ChromeView, context: Context) {
        view.theme = theme
        view.applyAppearance()
    }

    final class ChromeView: NSView {
        var theme: ThemeMode = .system
        private var observers: [NSObjectProtocol] = []

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            observers.forEach(NotificationCenter.default.removeObserver)
            observers = []
            guard let window else { return }
            window.title = "Tally"
            window.titleVisibility = .hidden
            window.titlebarAppearsTransparent = true
            window.styleMask.insert(.fullSizeContentView)
            window.titlebarSeparatorStyle = .none
            window.tabbingMode = .disallowed
            window.contentMinSize = ShellWindowMetrics.minimumSize
            window.isMovableByWindowBackground = false
            applyAppearance()
            placeTrafficLights()
            // AppKit re-lays the title bar on resize, full screen and key changes.
            let names: [Notification.Name] = [
                NSWindow.didResizeNotification, NSWindow.didEndLiveResizeNotification,
                NSWindow.didExitFullScreenNotification, NSWindow.didBecomeKeyNotification,
                NSWindow.didResignKeyNotification,
            ]
            for name in names {
                observers.append(NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.placeTrafficLights() }
                })
            }
            DispatchQueue.main.async { [weak self] in self?.placeTrafficLights() }
            // SwiftUI sets the window's appearance itself while it finishes
            // building the scene, after this view joined the window, which
            // dropped a saved Light or Dark choice at launch (the menu worked
            // because it came later). Put the preference back whenever
            // anything else changes it.
            appearanceObservation = window.observe(\.appearance, options: [.new]) { [weak self] _, _ in
                DispatchQueue.main.async {
                    MainActor.assumeIsolated { self?.applyAppearance() }
                }
            }
        }

        private var appearanceObservation: NSKeyValueObservation?

        func applyAppearance() {
            guard let window else { return }
            let wanted: NSAppearance? = switch theme {
            case .system: nil
            case .light: NSAppearance(named: .aqua)
            case .dark: NSAppearance(named: .darkAqua)
            }
            if window.appearance?.name != wanted?.name {
                window.appearance = wanted
                // A scheme change re-lays the title bar, dropping the moved buttons.
                placeTrafficLights()
                DispatchQueue.main.async { [weak self] in self?.placeTrafficLights() }
            }
        }

        /// Moves the three buttons so the close button's top-left sits at
        /// `ShellWindowMetrics.trafficLights`, keeping their native spacing,
        /// as the original `traffic_light_position` did.
        func placeTrafficLights() {
            guard let window, !window.styleMask.contains(.fullScreen),
                  let close = window.standardWindowButton(.closeButton),
                  let mini = window.standardWindowButton(.miniaturizeButton),
                  let zoom = window.standardWindowButton(.zoomButton),
                  let titlebar = close.superview, let container = titlebar.superview
            else { return }
            let origin = ShellWindowMetrics.trafficLights
            let buttonHeight = close.frame.height
            // The title bar must be tall enough to hold the moved buttons.
            let height = max(container.frame.height, origin.y * 2 + buttonHeight)
            if container.frame.height != height {
                var frame = container.frame
                frame.size.height = height
                frame.origin.y = window.frame.height - height
                container.frame = frame
            }
            let spacing = mini.frame.minX - close.frame.minX
            for (index, button) in [close, mini, zoom].enumerated() {
                let y = titlebar.isFlipped ? origin.y : titlebar.frame.height - origin.y - buttonHeight
                button.setFrameOrigin(NSPoint(x: origin.x + CGFloat(index) * spacing, y: y))
            }
        }
    }
}

/// The transparent strip across the top of the window that drags it, like a
/// title bar without the bar (`drag_strip`). Double-click follows the
/// system's title-bar double-click preference.
// AppKit: WindowDragGesture is macOS 15+; the package targets macOS 14.
struct DragStrip: NSViewRepresentable {
    func makeNSView(context: Context) -> StripView { StripView() }
    func updateNSView(_ view: StripView, context: Context) {}

    final class StripView: NSView {
        override var mouseDownCanMoveWindow: Bool { true }

        override func mouseDown(with event: NSEvent) {
            guard let window else { return }
            if event.clickCount == 2 {
                switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
                case "Minimize": window.performMiniaturize(nil)
                case "None": break
                default: window.performZoom(nil)
                }
                return
            }
            window.performDrag(with: event)
        }
    }
}
