// The sidebar's ⌘ digits stay out of the way until they are wanted: holding
// ⌘ alone for 300 ms shows them, letting go (or pressing another key, or the
// app losing focus) hides them again. A quick ⌘ shortcut never flashes them.

import AppKit
import Combine

@MainActor
public final class CommandHoldHints: ObservableObject {
    public static let shared = CommandHoldHints()

    /// How long ⌘ must be held before the digits show.
    public nonisolated static let delay: TimeInterval = 0.3

    @Published public private(set) var visible = false
    private var pending: DispatchWorkItem?
    private var monitor: Any?
    private var resign: NSObjectProtocol?
    let delay: TimeInterval

    init(delay: TimeInterval = CommandHoldHints.delay) {
        self.delay = delay
    }

    /// Starts listening to modifier changes (once).
    public func install() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.flagsChanged, .keyDown]) { [weak self] event in
            guard let self else { return event }
            if event.type == .keyDown {
                // ⌘ is part of a shortcut, not a request for the legend.
                self.cancel()
            } else {
                let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
                self.commandChanged(down: flags == .command)
            }
            return event
        }
        resign = NotificationCenter.default.addObserver(
            forName: NSApplication.didResignActiveNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.cancel() }
        }
    }

    /// ⌘ alone went down (`true`) or anything else changed (`false`).
    func commandChanged(down: Bool) {
        guard down else { return cancel() }
        guard pending == nil, !visible else { return }
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.pending = nil
            self.visible = true
        }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    func cancel() {
        pending?.cancel()
        pending = nil
        if visible { visible = false }
    }
}
