// The task row drawn with AppKit layers, for the NSTableView list. Same
// layout and look as `TaskRowView` (the SwiftUI row), which stays in use for
// the comparison variants; this one exists because it is cheaper to reuse
// while scrolling 50,000 rows (see the report and TaskTable.swift).
//
// The completion animation runs as Core Animation on the render server, so
// it costs the main thread nothing per frame.

import AppKit
import QuartzCore
import SwiftUI

final class TaskRowCell: NSView {
    struct Model: Equatable {
        var row: TaskRowModel
        var selected: Bool
        var completingSince: Date?
    }

    var onSelect: ((String) -> Void)?
    var onComplete: ((String) -> Void)?

    private var model: Model?
    private var hovered = false
    private var checkHovered = false

    private let pill = CALayer()
    private let marker = CALayer()
    private let checkWash = CALayer()
    private let circle = CAShapeLayer()
    private let dot = CALayer()
    private let strike = CALayer()
    private let titleField = TaskRowCell.label()
    private let metaField = TaskRowCell.label()
    private let checkMark = TaskRowCell.label()

    private static let titleFont = NSFont(name: PaperInk.sans, size: 13) ?? .systemFont(ofSize: 13)
    private static let metaFont = NSFont(name: PaperInk.sans, size: 12) ?? .systemFont(ofSize: 12)

    // Geometry from `row_element`, in points.
    private static let inset = PaperInk.rowInset
    private static let leading: CGFloat = 14 - PaperInk.rowInset
    private static let trailing: CGFloat = PaperInk.gutter - PaperInk.rowInset
    private static let spacing: CGFloat = 12

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        guard let layer else { return }
        pill.cornerRadius = 6
        pill.cornerCurve = .continuous
        marker.cornerRadius = 1
        checkWash.cornerRadius = 12
        circle.lineWidth = 1
        dot.cornerRadius = 3
        strike.cornerRadius = 0.75
        strike.anchorPoint = CGPoint(x: 0, y: 0.5)
        for sublayer in [pill, marker, checkWash, circle, dot] { layer.addSublayer(sublayer) }
        titleField.font = Self.titleFont
        titleField.lineBreakMode = .byTruncatingTail
        metaField.font = Self.metaFont
        metaField.alignment = .right
        checkMark.font = .systemFont(ofSize: 10, weight: .bold)
        checkMark.alignment = .center
        checkMark.stringValue = "✓"
        for view in [titleField, metaField, checkMark] { addSubview(view) }
        titleField.wantsLayer = true
        titleField.layer?.addSublayer(strike)
        titleField.layer?.masksToBounds = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    private static func label() -> NSTextField {
        let field = NSTextField(labelWithString: "")
        field.usesSingleLineMode = true
        field.lineBreakMode = .byTruncatingTail
        field.isSelectable = false
        return field
    }

    /// The width a label needs for its text, measured directly: a label's
    /// intrinsic size can depend on the frame a reused cell had before.
    private static func textWidth(_ field: NSTextField) -> CGFloat {
        guard !field.stringValue.isEmpty, let font = field.font else { return 0 }
        // NSTextField's cell pads its text by 2pt on each side.
        return ceil((field.stringValue as NSString).size(withAttributes: [.font: font]).width) + 4
    }

    override var isFlipped: Bool { true }

    func configure(_ new: Model) {
        let previous = model
        model = new
        if previous?.row.id != new.row.id {
            hovered = false
            checkHovered = false
        }
        if previous?.row != new.row {
            titleField.stringValue = new.row.title
            metaField.stringValue = new.row.meta
            needsLayout = true
        }
        applyColors()
        if new.completingSince != previous?.completingSince || previous?.row.id != new.row.id {
            applyCompletion()
        }
    }

    // MARK: Layout

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        let pillFrame = bounds.insetBy(dx: Self.inset, dy: 1)
        pill.frame = pillFrame
        let midY = bounds.midY
        var x = pillFrame.minX + Self.leading
        marker.frame = CGRect(x: x, y: midY - 13, width: 2, height: 26)
        x += 2 + Self.spacing
        checkWash.frame = CGRect(x: x, y: midY - 12, width: 24, height: 24)
        circle.frame = checkWash.frame
        circle.path = CGPath(ellipseIn: CGRect(x: 4.5, y: 4.5, width: 15, height: 15), transform: nil)
        checkMark.frame = CGRect(x: x, y: midY - 7, width: 24, height: 14)
        x += 24 + Self.spacing
        dot.frame = CGRect(x: x, y: midY - 3, width: 6, height: 6)
        x += 6 + Self.spacing
        let right = pillFrame.maxX - Self.trailing
        let metaWidth = Self.textWidth(metaField)
        metaField.frame = CGRect(x: right - metaWidth + 2, y: midY - 8, width: metaWidth, height: 16)
        let titleRight = metaWidth > 0 ? right - metaWidth - Self.spacing : right
        let titleWidth = max(0, min(Self.textWidth(titleField), titleRight - x))
        // The label sits 2pt left so its text starts on the column; the
        // strike spans the text only, inside the cell's 2pt padding.
        titleField.frame = CGRect(x: x - 2, y: midY - 9, width: titleWidth, height: 18)
        strike.bounds = CGRect(x: 0, y: 0, width: max(0, titleWidth - 4), height: 1.5)
        strike.position = CGPoint(x: 2, y: 9)
        CATransaction.commit()
    }

    // MARK: Colours

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
    }

    private func applyColors() {
        guard let model else { return }
        let selected = model.selected
        let completing = model.completingSince != nil
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            func cg(_ color: Color) -> CGColor { NSColor(color).cgColor }
            pill.backgroundColor = selected ? cg(PaperInk.selected) : hovered ? cg(PaperInk.hover) : nil
            marker.backgroundColor = selected ? cg(PaperInk.accent) : nil
            checkWash.backgroundColor = checkHovered && !completing ? cg(PaperInk.hover) : nil
            let accent = cg(PaperInk.accent)
            circle.fillColor = completing || checkHovered ? accent : nil
            circle.strokeColor = completing || checkHovered || selected ? accent : cg(PaperInk.faint)
            dot.backgroundColor = cg(PaperInk.priority(model.row.priority))
            strike.backgroundColor = cg(PaperInk.text)
        }
        CATransaction.commit()
        checkMark.isHidden = !completing
        checkMark.textColor = NSColor(PaperInk.surface)
        titleField.textColor = NSColor(selected ? PaperInk.selectedText : PaperInk.text)
        metaField.textColor = selected ? NSColor(PaperInk.selectedText).withAlphaComponent(0.7) : NSColor(PaperInk.muted)
    }

    // MARK: Completion animation

    /// The ink strike grows across the title with an ease-out over the first
    /// 55%; the row holds, then fades from 45% to the end. Started from the
    /// recorded start time, so a cell reused mid-animation picks up in step.
    private func applyCompletion() {
        strike.removeAllAnimations()
        layer?.removeAnimation(forKey: "fade")
        guard let since = model?.completingSince else {
            strike.isHidden = true
            layer?.opacity = 1
            return
        }
        strike.isHidden = false
        let elapsed = Date().timeIntervalSince(since)
        let begin = CACurrentMediaTime() - elapsed
        let duration = CompletionTiming.seconds

        let grow = CABasicAnimation(keyPath: "transform.scale.x")
        grow.fromValue = 0
        grow.toValue = 1
        grow.beginTime = begin
        grow.duration = duration * CompletionTiming.strikeShare
        // Cubic ease-out, matching 1 - (1 - t)^3.
        grow.timingFunction = CAMediaTimingFunction(controlPoints: 0.33, 1, 0.68, 1)
        grow.fillMode = .both
        grow.isRemovedOnCompletion = false
        strike.add(grow, forKey: "grow")

        let fade = CAKeyframeAnimation(keyPath: "opacity")
        fade.values = [1, 1, 0]
        fade.keyTimes = [0, NSNumber(value: CompletionTiming.fadeFrom), 1]
        // Quadratic ease-in on the tail, matching 1 - f^2.
        fade.timingFunctions = [
            CAMediaTimingFunction(name: .linear),
            CAMediaTimingFunction(controlPoints: 0.11, 0, 0.5, 0),
        ]
        fade.beginTime = begin
        fade.duration = duration
        fade.fillMode = .both
        fade.isRemovedOnCompletion = false
        layer?.add(fade, forKey: "fade")
    }

    // MARK: Pointer

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        for area in trackingAreas { removeTrackingArea(area) }
        addTrackingArea(NSTrackingArea(
            rect: .zero,
            options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect],
            owner: self
        ))
    }

    override func mouseEntered(with event: NSEvent) { setHover(event) }
    override func mouseMoved(with event: NSEvent) { setHover(event) }
    override func mouseExited(with event: NSEvent) {
        hovered = false
        checkHovered = false
        applyColors()
    }

    private func setHover(_ event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        let overCheck = checkWash.frame.contains(point)
        guard !hovered || overCheck != checkHovered else { return }
        hovered = true
        checkHovered = overCheck
        applyColors()
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        // Labels never take the click; the row handles it.
        frame.contains(point) ? self : nil
    }

    /// A click on a row in a background window selects it straight away; a
    /// click on the circle only brings the window forward, so activating the
    /// window never completes a task by accident.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        guard let event else { return false }
        return !checkWash.frame.contains(convert(event.locationInWindow, from: nil))
    }

    override func mouseDown(with event: NSEvent) {
        guard let id = model?.row.id else { return }
        let point = convert(event.locationInWindow, from: nil)
        if checkWash.frame.contains(point) {
            onComplete?(id)
        } else {
            onSelect?(id)
        }
    }
}

/// A section heading row: an uppercase 10pt label over a hairline.
final class HeadingRowCell: NSView {
    private let field = NSTextField(labelWithString: "")
    private let rule = CALayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        let base = NSFont(name: PaperInk.sans, size: 10) ?? .systemFont(ofSize: 10)
        let semibold = base.fontDescriptor.addingAttributes([
            .traits: [NSFontDescriptor.TraitKey.weight: NSFont.Weight.semibold],
        ])
        field.font = NSFont(descriptor: semibold, size: 10) ?? base
        addSubview(field)
        layer?.addSublayer(rule)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    func configure(name: String) {
        field.stringValue = name.uppercased()
        applyColors()
        needsLayout = true
    }

    override func layout() {
        super.layout()
        // 14pt in, past a 14pt icon slot and a 10pt gap, like `heading_element`.
        field.frame = CGRect(x: 14 + 14 + 10, y: bounds.midY - 7, width: max(0, bounds.width - 38 - PaperInk.gutter), height: 14)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        rule.frame = CGRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1)
        CATransaction.commit()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
    }

    private func applyColors() {
        field.textColor = NSColor(PaperInk.muted)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            rule.backgroundColor = NSColor(PaperInk.border).cgColor
        }
    }
}
