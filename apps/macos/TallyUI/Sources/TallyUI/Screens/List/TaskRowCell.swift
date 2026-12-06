// AppKit: the task row and heading cells for the NSTableView list (see
// TaskTable.swift for why the list is a table with AppKit cells). Layout and
// look follow `row_element` and `heading_element` in task_list.rs.
//
// The completion strike and fade run as Core Animation on the render server,
// so they cost the main thread nothing per frame.

import AppKit
import QuartzCore
import SwiftUI

/// What a row cell reports back to the table.
struct RowCellActions {
    var select: (String) -> Void = { _ in }
    var complete: (String) -> Void = { _ in }
    var openDetails: (String) -> Void = { _ in }
    var menu: (String) -> NSMenu? = { _ in nil }
    var beginDrag: (String) -> Void = { _ in }
    var endDrag: () -> Void = {}
}

// AppKit: a layer-backed NSView row is ~3× cheaper to reuse than a hosted
// SwiftUI row while scrolling 50,000 rows (measured; see TaskTable.swift).
final class TaskRowCell: NSView, NSDraggingSource {
    struct Model: Equatable {
        var row: TaskList.Row
        var selected: Bool
        var completingSince: Date?
    }

    var actions = RowCellActions()

    private(set) var model: Model?
    private var hovered = false
    private var checkHovered = false
    private var mouseDownPoint: NSPoint?
    private var dragStarted = false

    private let pill = CALayer()
    private let marker = CALayer()
    private let checkWash = CALayer()
    private let circle = CAShapeLayer()
    private let startedHalf = CAShapeLayer()
    /// P1's inner ring.
    private let innerRing = CAShapeLayer()
    private let strike = CALayer()
    private let titleField = TaskRowCell.label()
    private let metaField = TaskRowCell.label()
    private let dueField = TaskRowCell.label()
    private let checkMark = TaskRowCell.label()

    static let titleSize: CGFloat = 13
    /// A snoozed row's ring and marks draw at this opacity, and the ring is
    /// dashed, so the row never reads as active work. The text keeps its
    /// contrast: title and label are `muted` (5.07:1 light, 6.58:1 dark on the
    /// background), and on the selected pill `selectedText` at
    /// `snoozedSelectedAlpha` (5.67:1 light, 8.46:1 dark).
    static let snoozedMarkOpacity: Float = TaskRingLook.snoozedOpacity
    static let snoozedSelectedAlpha: CGFloat = 0.8
    /// Meta on the selected pill: 0.7 measured 4.36:1; 0.8 clears 4.5:1.
    static let selectedMetaAlpha: CGFloat = 0.8
    /// Meta never takes more than this share of the row, so a long project or
    /// person name truncates (tail) instead of cutting the title.
    static let metaShare: CGFloat = 0.4

    /// The width meta gets: its text, capped at `metaShare` of the row.
    static func metaWidth(natural: CGFloat, rowWidth: CGFloat) -> CGFloat {
        min(natural, rowWidth * metaShare)
    }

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
        innerRing.fillColor = nil
        innerRing.lineWidth = TaskRingLook.innerRingWidth
        strike.cornerRadius = 0.75
        strike.anchorPoint = CGPoint(x: 0, y: 0.5)
        for sublayer in [pill, marker, checkWash, circle, innerRing, startedHalf] { layer.addSublayer(sublayer) }
        metaField.font = Self.metaFont
        metaField.alignment = .right
        dueField.font = Self.metaFont
        dueField.alignment = .right
        checkMark.font = .systemFont(ofSize: 11, weight: .bold)
        checkMark.alignment = .center
        checkMark.stringValue = "✓"
        for view in [titleField, dueField, metaField, checkMark] { addSubview(view) }
        titleField.wantsLayer = true
        titleField.layer?.addSublayer(strike)
        titleField.layer?.masksToBounds = false
        setAccessibilityElement(true)
        setAccessibilityRole(.row)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    private static func label() -> NSTextField {
        let field = NSTextField(labelWithString: "")
        field.usesSingleLineMode = true
        field.lineBreakMode = .byTruncatingTail
        field.isSelectable = false
        field.cell?.truncatesLastVisibleLine = true
        return field
    }

    /// The width a label needs for its text, measured directly: a label's
    /// intrinsic size can depend on the frame a reused cell had before.
    private static func textWidth(_ field: NSTextField) -> CGFloat {
        let text = field.attributedStringValue
        guard text.length > 0 else { return 0 }
        // NSTextField's cell pads its text by 2pt on each side.
        return ceil(text.size().width) + 4
    }

    override var isFlipped: Bool { true }

    func configure(_ new: Model) {
        let previous = model
        model = new
        if previous?.row.id != new.row.id {
            hovered = false
            checkHovered = false
        }
        if previous?.row != new.row || previous?.selected != new.selected {
            applyText()
            needsLayout = true
        }
        applyColors()
        if new.completingSince != previous?.completingSince || previous?.row.id != new.row.id {
            applyCompletion()
        }
        setAccessibilityLabel(accessibilityDescription(new.row))
        setAccessibilitySelected(new.selected)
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
        circle.path = TaskRingLook.circlePath
        innerRing.frame = checkWash.frame
        innerRing.path = TaskRingLook.innerPath
        // The started look: the circle's left half, filled.
        startedHalf.frame = checkWash.frame
        startedHalf.path = TaskRingLook.halfPath
        checkMark.frame = CGRect(x: x, y: midY - 7, width: 24, height: 14)
        x += 24 + Self.spacing
        let right = pillFrame.maxX - Self.trailing
        let metaWidth = Self.metaWidth(natural: Self.textWidth(metaField), rowWidth: pillFrame.width)
        metaField.frame = CGRect(x: right - metaWidth + 2, y: midY - 8, width: metaWidth, height: 16)
        let dueWidth = Self.textWidth(dueField)
        // Meta's text starts 4pt inside its frame; the due text ends flush with it.
        let dueEnd = (metaWidth > 0 ? right - metaWidth + 4 : right) + 2
        dueField.frame = CGRect(x: dueEnd - dueWidth, y: midY - 8, width: dueWidth, height: 16)
        let rightWidth = metaWidth + dueWidth
        let titleRight = rightWidth > 0 ? right - rightWidth - Self.spacing : right
        let titleWidth = max(0, min(Self.textWidth(titleField), titleRight - x))
        // The label sits 2pt left so its text starts on the column; the
        // strike spans the text only, inside the cell's 2pt padding.
        titleField.frame = CGRect(x: x - 2, y: midY - 9, width: titleWidth, height: 18)
        strike.bounds = CGRect(x: 0, y: 0, width: max(0, titleWidth - 4), height: 1.5)
        strike.position = CGPoint(x: 2, y: 9)
        CATransaction.commit()
    }

    // MARK: Colours and text

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyText()
        applyColors()
    }

    private func applyText() {
        guard let model else { return }
        let selected = model.selected
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let snoozed = !model.row.snoozedLabel.isEmpty
            let titleColor: NSColor = switch (snoozed, selected) {
            case (true, true): NSColor(PaperInk.selectedText).withAlphaComponent(Self.snoozedSelectedAlpha)
            case (true, false): NSColor(PaperInk.muted)
            case (false, true): NSColor(PaperInk.selectedText)
            case (false, false): NSColor(PaperInk.text)
            }
            titleField.attributedStringValue = InlineMarkdown.nsAttributedString(
                model.row.titleSpans,
                size: Self.titleSize,
                color: titleColor.usingColorSpace(.sRGB) ?? titleColor,
                codeBackground: NSColor(PaperInk.hover).usingColorSpace(.sRGB) ?? .clear,
                link: PaperInk.linkNS
            )
        }
        metaField.stringValue = metaText(model.row)
        applyDueText()
    }

    /// The meta position: a snoozed row leads with "snoozed until Mon 09:00".
    private func metaText(_ row: TaskList.Row) -> String {
        guard !row.snoozedLabel.isEmpty else { return row.displayMeta }
        return [row.snoozedLabel, row.displayMeta].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// Secondary text on this row: `muted`, or `selectedText` on the pill.
    private func secondaryColor(_ model: Model) -> NSColor {
        if model.selected {
            let alpha = model.row.snoozedLabel.isEmpty ? Self.selectedMetaAlpha : Self.snoozedSelectedAlpha
            return NSColor(PaperInk.selectedText).withAlphaComponent(alpha)
        }
        return NSColor(PaperInk.muted)
    }

    /// The due label in its tone colour, then the " · " separator in the meta
    /// colour when meta follows. Selected rows keep the danger colour for
    /// overdue and use the selected meta treatment otherwise; a snoozed
    /// overdue row dims like the rest of its meta.
    private func applyDueText() {
        guard let model else { return }
        let row = model.row
        guard !row.dueLabel.isEmpty else {
            dueField.stringValue = ""
            return
        }
        let selected = model.selected
        effectiveAppearance.performAsCurrentDrawingAppearance {
            func ns(_ color: Color) -> NSColor {
                let value = NSColor(color)
                return value.usingColorSpace(.sRGB) ?? value
            }
            let secondary = secondaryColor(model)
            let muted = secondary.usingColorSpace(.sRGB) ?? secondary
            let tone: NSColor = switch row.dueTone {
            // A snoozed row is not active work: its due label dims with the rest.
            case .overdue: row.snoozedLabel.isEmpty ? ns(PaperInk.danger) : muted
            case .today: selected ? ns(PaperInk.selectedText) : ns(PaperInk.text)
            case .none: muted
            }
            let text = NSMutableAttributedString(
                string: row.dueLabel,
                attributes: [.font: Self.metaFont, .foregroundColor: tone]
            )
            if !metaText(row).isEmpty {
                text.append(NSAttributedString(
                    string: " · ",
                    attributes: [.font: Self.metaFont, .foregroundColor: muted]
                ))
            }
            dueField.attributedStringValue = text
        }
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
            marker.backgroundColor = TaskRingLook.bar(selected: selected).map(cg)
            checkWash.backgroundColor = checkHovered && !completing ? cg(PaperInk.hover) : nil
            let highlighted = completing || checkHovered
            let look = TaskRingLook(
                priority: model.row.priorityLevel,
                started: model.row.started,
                snoozed: !model.row.snoozedLabel.isEmpty,
                selected: selected,
                highlighted: highlighted
            )
            circle.fillColor = look.fill.map(cg)
            circle.strokeColor = cg(look.stroke)
            circle.lineWidth = look.lineWidth
            circle.opacity = look.opacity
            innerRing.strokeColor = cg(look.stroke)
            innerRing.opacity = look.opacity
            innerRing.isHidden = !look.innerRing
            circle.lineDashPattern = look.dash.map { $0.map { NSNumber(value: Double($0)) } }
            startedHalf.fillColor = cg(look.halfFill ?? look.tint)
            startedHalf.isHidden = look.halfFill == nil
            strike.backgroundColor = cg(PaperInk.text)
        }
        CATransaction.commit()
        checkMark.isHidden = !completing
        checkMark.textColor = NSColor(PaperInk.surface)
        metaField.textColor = secondaryColor(model)
        applyDueText()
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
        mouseDownPoint = point
        dragStarted = false
        if checkWash.frame.contains(point) {
            mouseDownPoint = nil
            actions.complete(id)
        } else if event.clickCount >= 2 {
            actions.select(id)
            actions.openDetails(id)
        } else {
            actions.select(id)
        }
    }

    override func mouseDragged(with event: NSEvent) {
        guard let start = mouseDownPoint, !dragStarted, let row = model?.row else { return }
        let point = convert(event.locationInWindow, from: nil)
        guard hypot(point.x - start.x, point.y - start.y) > 4 else { return }
        dragStarted = true
        let payload = TaskList.DraggedTask(id: row.id, title: row.title)
        let item = NSPasteboardItem()
        if let data = payload.pasteboardData() { item.setData(data, forType: TaskList.DraggedTask.pasteboardType) }
        item.setString(row.title, forType: .string)
        let dragging = NSDraggingItem(pasteboardWriter: item)
        let image = DragPreview.image(for: row.titleSpans, appearance: effectiveAppearance)
        dragging.setDraggingFrame(NSRect(x: point.x - 16, y: point.y - image.size.height / 2, width: image.size.width, height: image.size.height), contents: image)
        actions.beginDrag(row.id)
        beginDraggingSession(with: [dragging], event: event, source: self)
    }

    override func mouseUp(with event: NSEvent) {
        mouseDownPoint = nil
    }

    // MARK: Accessibility
    // AppKit: the row draws with layers, so VoiceOver needs it described: the
    // title and meta as its label, and the circle and double-click as actions.

    override func isAccessibilityElement() -> Bool { model != nil }
    override func accessibilityRole() -> NSAccessibility.Role? { .button }
    override func accessibilityLabel() -> String? {
        guard let row = model?.row else { return nil }
        return accessibilityDescription(row)
    }

    /// Title, priority, "started", due label and meta, comma separated.
    private func accessibilityDescription(_ row: TaskList.Row) -> String {
        var parts = [InlineMarkdown.plainText(row.titleSpans), row.priority]
        if row.started { parts.append(L("started")) }
        if !row.snoozedLabel.isEmpty { parts.append(row.snoozedLabel) }
        if !row.dueLabel.isEmpty { parts.append(row.dueLabel) }
        if !row.displayMeta.isEmpty { parts.append(row.displayMeta) }
        return parts.joined(separator: ", ")
    }
    override func isAccessibilitySelected() -> Bool { model?.selected ?? false }
    override func accessibilityPerformPress() -> Bool {
        guard let id = model?.row.id else { return false }
        actions.select(id)
        return true
    }
    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        guard let id = model?.row.id else { return nil }
        return [
            NSAccessibilityCustomAction(name: L("Complete")) { [weak self] in
                self?.actions.complete(id)
                return true
            },
            NSAccessibilityCustomAction(name: L("Open details…")) { [weak self] in
                self?.actions.openDetails(id)
                return true
            },
        ]
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        guard let id = model?.row.id else { return nil }
        return actions.menu(id)
    }

    // MARK: NSDraggingSource

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .withinApplication ? [.move, .generic, .copy] : []
    }

    func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        actions.endDrag()
    }
}

/// `DragPreview`: the pill drawn under the pointer while a task is dragged.
enum DragPreview {
    static func image(for spans: [InlineSpanModel], appearance: NSAppearance) -> NSImage {
        var text = NSAttributedString()
        var fill = NSColor.white, stroke = NSColor.gray
        appearance.performAsCurrentDrawingAppearance {
            text = InlineMarkdown.nsAttributedString(
                spans, size: 13,
                color: NSColor(PaperInk.text).usingColorSpace(.sRGB) ?? .labelColor,
                codeBackground: NSColor(PaperInk.hover).usingColorSpace(.sRGB) ?? .clear,
                link: PaperInk.linkNS
            )
            fill = NSColor(PaperInk.surface).usingColorSpace(.sRGB) ?? .white
            stroke = NSColor(PaperInk.border).usingColorSpace(.sRGB) ?? .gray
        }
        let width = min(320, ceil(text.size().width) + 24)
        let size = NSSize(width: width, height: 30)
        return NSImage(size: size, flipped: false) { rect in
            let path = NSBezierPath(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), xRadius: 8, yRadius: 8)
            fill.setFill()
            path.fill()
            stroke.setStroke()
            path.lineWidth = 1
            path.stroke()
            text.draw(with: NSRect(x: 12, y: 7, width: rect.width - 24, height: 17), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
            return true
        }
    }
}

/// A section heading row: 14pt icon, uppercase 11pt semibold name, hairline.
/// Clicking it opens the icon picker for the section.
final class HeadingRowCell: NSView {
    var onClick: ((String) -> Void)?
    private var heading: TaskList.HeadingRow?
    private let field = NSTextField(labelWithString: "")
    private let rule = CALayer()
    private let wash = CALayer()
    // AppKit: hosts the shared SwiftUI icon view inside the AppKit heading cell.
    private let icon = NSHostingView(rootView: AnyView(EmptyView()))
    private var hovered = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        let base = NSFont(name: PaperInk.sans, size: 11) ?? .systemFont(ofSize: 11)
        let semibold = base.fontDescriptor.addingAttributes([
            .traits: [NSFontDescriptor.TraitKey.weight: NSFont.Weight.semibold],
        ])
        field.font = NSFont(descriptor: semibold, size: 11) ?? base
        layer?.addSublayer(wash)
        addSubview(icon)
        addSubview(field)
        layer?.addSublayer(rule)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    func configure(_ heading: TaskList.HeadingRow) {
        guard heading != self.heading else { return }
        self.heading = heading
        field.stringValue = heading.name.uppercased()
        if let slug = heading.icon {
            icon.rootView = AnyView(TallyIcon(slug, size: 14, color: PaperInk.muted))
            icon.isHidden = false
        } else {
            icon.isHidden = true
        }
        setAccessibilityLabel(heading.name)
        applyColors()
        needsLayout = true
    }

    override func layout() {
        super.layout()
        // 14pt in, a 14pt icon slot, then a 10pt gap, like `heading_element`.
        icon.frame = CGRect(x: 14, y: bounds.midY - 7, width: 14, height: 14)
        field.frame = CGRect(x: 14 + 14 + 10, y: bounds.midY - 7, width: max(0, bounds.width - 38 - PaperInk.gutter), height: 14)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        wash.frame = bounds
        rule.frame = CGRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1)
        CATransaction.commit()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
    }

    private func applyColors() {
        field.textColor = NSColor(PaperInk.muted)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            rule.backgroundColor = NSColor(PaperInk.border).cgColor
            wash.backgroundColor = hovered ? NSColor(PaperInk.hover).cgColor : nil
        }
        CATransaction.commit()
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        for area in trackingAreas { removeTrackingArea(area) }
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { hovered = true; applyColors() }
    override func mouseExited(with event: NSEvent) { hovered = false; applyColors() }
    override func hitTest(_ point: NSPoint) -> NSView? { frame.contains(point) ? self : nil }

    override func mouseDown(with event: NSEvent) {
        guard let section = heading?.section else { return } // "No section" has no icon to change
        onClick?(section)
    }
}
