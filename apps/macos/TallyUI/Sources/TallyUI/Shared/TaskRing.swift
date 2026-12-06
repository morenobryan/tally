// The task ring and accent bar, drawn the same way everywhere. The List draws
// them as CALayers (`TaskRowCell`); Day, Focus, Triage and Waiting draw the
// SwiftUI `TaskRing`. Both read one `TaskRingLook`, so they cannot drift.
//
// The ring carries the priority twice: by shape (P1 a double ring, P2 a heavy
// ring, P3 a normal one, P4 a thin one) and by colour. P1 to P3 in their colour, P4 neutral (accent
// when the row is selected: P4 clears 3:1 on the pill too, but the accent
// keeps a selected row's state visible, as the accent bar does). Started
// adds a half-fill in the same colour; snoozed dims the ring and dashes it.
// A started P4 uses accent.

import QuartzCore
import SwiftUI

/// What the ring looks like for one task's state.
struct TaskRingLook: Equatable {
    /// A snoozed row's ring and marks draw at this opacity.
    static let snoozedOpacity: Float = 0.45
    static let snoozedDash: [CGFloat] = [2.5, 2.5]
    /// The ring's box and drawing, in points (the 24 pt hit target around a
    /// 15 pt circle).
    static let size: CGFloat = 24
    static let circleRect = CGRect(x: 4.5, y: 4.5, width: 15, height: 15)

    /// Stroke weight by level, P1 to P4, in points.
    /// P1 is a double ring (1.5 pt outer plus a thin concentric inner ring), P2 a
    /// single heavy ring, P3 a normal one, P4 a thin one: a shape per level, not a
    /// weight too fine to tell apart.
    static let weights: [CGFloat] = [1.5, 2, 1.25, 0.75]
    static let innerRingWidth: CGFloat = 1
    static let innerRingRect = CGRect(x: 8, y: 8, width: 8, height: 8)
    static var innerPath: CGPath { CGPath(ellipseIn: innerRingRect, transform: nil) }

    /// "P1" through "P4", for the tooltip and VoiceOver.
    static func accessibilityName(priority: Int) -> String { "P\(min(max(priority, 1), 4))" }

    /// The ring outline's base colour, and the half-fill's.
    let tint: Color
    /// The stroke colour: `tint`, accent for a started P4, accent when highlighted.
    let stroke: Color
    /// The circle's fill: accent while highlighted (hover or completing), else none.
    let fill: Color?
    let lineWidth: CGFloat
    let opacity: Float
    let dash: [CGFloat]?
    /// The left half-fill; nil unless the task is started and not highlighted.
    let halfFill: Color?
    /// P1's concentric inner ring (not while highlighted: that is the filled look).
    let innerRing: Bool

    /// - Parameters:
    ///   - priority: 1 through 4 (anything else reads as P4).
    ///   - highlighted: the check is hovered or completing: the accent look, which restores a snoozed ring.
    init(priority: Int, started: Bool, snoozed: Bool, selected: Bool, highlighted: Bool = false) {
        let level = min(max(priority, 1), 4)
        let accent = PaperInk.accent
        tint = level < 4 || !selected ? PaperInk.priority(level) : accent
        stroke = highlighted ? accent : started && level == 4 ? accent : tint
        fill = highlighted ? accent : nil
        // The weight is the non-colour cue for the level (P1 heaviest, P4 thinnest);
        // started is the half fill and snoozed the dash, so neither changes it.
        lineWidth = Self.weights[level - 1]
        let dimmed = snoozed && !highlighted
        opacity = dimmed ? Self.snoozedOpacity : 1
        dash = dimmed ? Self.snoozedDash : nil
        innerRing = level == 1 && !highlighted
        halfFill = started && !highlighted ? (level < 4 ? tint : accent) : nil
    }

    /// The accent bar's colour: only a selected row has one.
    static func bar(selected: Bool) -> Color? { selected ? PaperInk.accent : nil }

    /// The ring's circle in the 24 pt box.
    static var circlePath: CGPath { CGPath(ellipseIn: circleRect, transform: nil) }

    /// The started look: the circle's left half, filled.
    static var halfPath: CGPath {
        let half = CGMutablePath()
        half.addArc(center: CGPoint(x: 12, y: 12), radius: 7.5, startAngle: .pi / 2, endAngle: -.pi / 2, clockwise: false)
        half.closeSubpath()
        return half
    }
}

/// The ring for SwiftUI rows: a 24 pt box with the circle inside.
struct TaskRing: View {
    let priority: Int
    let started: Bool
    var snoozed = false
    var selected = false
    /// Drawn as the accent-filled ring (the checked note checkbox).
    var filled = false

    var body: some View {
        let look = TaskRingLook(priority: priority, started: started, snoozed: snoozed, selected: selected,
                                highlighted: filled)
        ZStack {
            if let fill = look.fill {
                Path(TaskRingLook.circlePath).fill(fill)
            }
            if let half = look.halfFill {
                Path(TaskRingLook.halfPath).fill(half)
            }
            Path(TaskRingLook.circlePath)
                .stroke(look.stroke, style: StrokeStyle(lineWidth: look.lineWidth, dash: look.dash ?? []))
            if look.innerRing {
                Path(TaskRingLook.innerPath)
                    .stroke(look.stroke, style: StrokeStyle(lineWidth: TaskRingLook.innerRingWidth))
            }
        }
        .frame(width: TaskRingLook.size, height: TaskRingLook.size)
        .opacity(Double(look.opacity))
        .modifier(RingLabel(filled: filled, name: TaskRingLook.accessibilityName(priority: priority)))
    }
}

/// The level in words: a tooltip and a VoiceOver label (not for the notes checkbox).
private struct RingLabel: ViewModifier {
    let filled: Bool
    let name: String

    func body(content: Content) -> some View {
        if filled {
            content.accessibilityHidden(true)
        } else {
            content.help(name).accessibilityElement(children: .ignore).accessibilityLabel(name)
        }
    }
}

/// The accent bar beside a selected row (2 x 26 pt), for SwiftUI rows.
struct TaskAccentBar: View {
    let selected: Bool

    var body: some View {
        RoundedRectangle(cornerRadius: 1)
            .fill(TaskRingLook.bar(selected: selected) ?? .clear)
            .frame(width: 2, height: 26)
            .accessibilityHidden(true)
    }
}
