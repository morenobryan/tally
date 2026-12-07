// The Dock badge: how many open tasks are past their due or hard due date
// (the sidebar's "late" rule), so a glance at the Dock says whether anything
// slipped. It follows every shell snapshot, so a completion, a new day or an
// undo updates it at once.

import AppKit
import TallyUI

@MainActor
enum DockBadge {
    static func show(overdue: UInt32) {
        NSApp.dockTile.badgeLabel = DockBadgeLabel.text(overdue: Int(overdue))
    }
}
