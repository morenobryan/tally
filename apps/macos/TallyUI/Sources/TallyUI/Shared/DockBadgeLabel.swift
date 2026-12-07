// The Dock badge's text for a count of overdue tasks: nothing when none are
// late, the number otherwise, capped so the badge stays a badge.

public enum DockBadgeLabel {
    public static func text(overdue: Int) -> String? {
        switch overdue {
        case ..<1: nil
        case 1...99: String(overdue)
        default: "99+"
        }
    }
}
