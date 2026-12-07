// The Dock badge: how many open tasks are past their due or hard due date
// (the sidebar's "late" rule), so a glance at the Dock says whether anything
// slipped. It follows every shell snapshot, so a completion, a new day or an
// undo updates it at once.

import AppKit
import TallyUI

@MainActor
enum DockBadge {
    /// The last count, re-applied once launching finishes.
    private static var overdue: UInt32 = 0

    static func show(overdue count: UInt32) {
        overdue = count
        // The core opens before SwiftUI creates the application object: badge
        // on the next turn of the run loop, once NSApp exists.
        guard let app = NSApp else {
            DispatchQueue.main.async { reapply() }
            return
        }
        app.dockTile.badgeLabel = DockBadgeLabel.text(overdue: Int(count))
    }

    /// Sets the badge again from the last count (end of launch).
    static func reapply() {
        guard let app = NSApp else { return }
        app.dockTile.badgeLabel = DockBadgeLabel.text(overdue: Int(overdue))
    }
}
