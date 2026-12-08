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
    private let stateField = TaskRowCell.label()
    private let dueField = TaskRowCell.label()
    /// The 1 pt hairline under the row (hidden while the row is selected).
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
    private static let metaFont = NSFont(name: PaperInk.sans, size: 12) ?? .systemFont(ofSize: 12)
    /// The Due column is the body step (13); overdue rises to weight 500, never bold.
    private static let dueFont = NSFont(name: PaperInk.sans, size: 13) ?? .systemFont(ofSize: 13)
    private static let dueOverdueFont = medium(dueFont)
    private static let stateFont = medium(metaFont)

    /// The same face at weight 500. Instrument Sans is a variable font, so a weight trait
    /// does nothing; the `wght` axis (tag "wght") is set directly.
    static func medium(_ base: NSFont) -> NSFont {
        let wght = 0x7767_6874  // "wght"
        let descriptor = base.fontDescriptor.addingAttributes([
            .variation: [wght: 500],
        ])
        return NSFont(descriptor: descriptor, size: base.pointSize) ?? base
    }

    /// The `wght` axis value a font was built with, or nil for a static face.
    static func weightAxis(of font: NSFont) -> Double? {
        let variation = CTFontCopyVariation(font) as? [Int: Double]
        return variation?[0x7767_6874]
    }

    static var overdueDueFont: NSFont { dueOverdueFont }
    static var stateColumnFont: NSFont { stateFont }
    static var regularDueFont: NSFont { dueFont }

    // Geometry: the shared column grid is `ListColumns`.

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .never
        guard let layer else { return }
        pill.cornerRadius = RibbonSelection.radius
        pill.cornerCurve = .continuous
        // The ribbon is inset in the pill and clipped to its rounded corner.
        pill.masksToBounds = true
        pill.addSublayer(marker)
        checkWash.cornerRadius = 12
        circle.lineWidth = 1
        innerRing.fillColor = nil
        innerRing.lineWidth = TaskRingLook.innerRingWidth
        strike.cornerRadius = 0.75
        strike.anchorPoint = CGPoint(x: 0, y: 0.5)
        for sublayer in [pill, checkWash, circle, innerRing, startedHalf] { layer.addSublayer(sublayer) }
        metaField.font = Self.metaFont
        stateField.font = Self.stateFont
        dueField.font = Self.dueFont
        dueField.alignment = .right
        checkMark.font = .systemFont(ofSize: 11, weight: .bold)
        checkMark.alignment = .center
        checkMark.stringValue = "✓"
        for view in [titleField, metaField, stateField, dueField, checkMark] { addSubview(view) }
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
        let pillFrame = bounds.insetBy(dx: PaperInk.rowInset, dy: 1)
        pill.frame = pillFrame
        let midY = bounds.midY
        let columns = ListColumns.make(rowWidth: bounds.width)
        marker.frame = CGRect(x: 0, y: 0, width: RibbonSelection.ribbonWidth, height: pillFrame.height)
        let x = columns.taskX
        checkWash.frame = CGRect(x: columns.ringX, y: midY - 12, width: 24, height: 24)
        circle.frame = checkWash.frame
        circle.path = TaskRingLook.circlePath
        innerRing.frame = checkWash.frame
        innerRing.path = TaskRingLook.innerPath
        // The started look: the circle's left half, filled.
        startedHalf.frame = checkWash.frame
        startedHalf.path = TaskRingLook.halfPath
        checkMark.frame = CGRect(x: columns.ringX, y: midY - 7, width: 24, height: 14)
        // Both text labels pad their text by 2 pt, so they sit 2 pt left of the column.
        let taskWidth = max(0, columns.taskRight - x)
        let titleWidth = max(0, min(Self.textWidth(titleField), taskWidth))
        // With no meta line (a project view drops project and section) the title is
        // centred on the row, level with the ring and the Due cell.
        let titleY = metaField.stringValue.isEmpty ? midY - 9 : midY - 19
        titleField.frame = CGRect(x: x - 2, y: titleY, width: titleWidth, height: 18)
        metaField.frame = CGRect(x: x - 2, y: midY + 1, width: taskWidth + 4, height: 16)
        stateField.frame = CGRect(x: columns.stateX - 2, y: midY - 8, width: ListColumns.stateWidth + 4, height: 16)
        dueField.frame = CGRect(x: columns.dueRight - ListColumns.dueWidth + 2, y: midY - 9, width: ListColumns.dueWidth, height: 18)
        // The strike spans the title text only, inside the cell's 2 pt padding.
        strike.bounds = CGRect(x: 0, y: 0, width: max(0, titleWidth - 4), height: 1.5)
        strike.position = CGPoint(x: 2, y: 9)
        CATransaction.commit()
    }

    /// The strings the row draws, line one then line two, then State and Due (for tests).
    var drawnTexts: (title: String, meta: String, state: String, due: String) {
        (titleField.stringValue, metaField.stringValue, stateField.stringValue, dueField.stringValue)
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
        applyMeta()
        stateField.stringValue = Self.stateText(model.row)
        applyDueText()
    }

    /// The clock icon tinted `tint`: an attachment does not take the text colour.
    static func clockImage(tint: NSColor) -> NSImage? {
        guard let slug = TablerIcons.slug(SidebarRowText.lateIcon), let base = TablerIcons.image(slug) else { return nil }
        return NSImage(size: base.size, flipped: false) { rect in
            base.draw(in: rect)
            tint.set()
            rect.fill(using: .sourceAtop)
            return true
        }
    }

    /// The State column: "Started" or blank.
    static func stateText(_ row: TaskList.Row) -> String { row.started ? L("Started") : "" }

    /// The Due column's tone colour: overdue is `danger` (weight 500 in `applyDueText`),
    /// today is the text colour, everything else the secondary colour.
    static func dueIsEmphasised(_ row: TaskList.Row) -> Bool {
        row.dueTone == .overdue && row.snoozedLabel.isEmpty
    }

    /// Whether the row draws a second line, which decides its height.
    static func hasMetaLine(_ row: TaskList.Row) -> Bool {
        !row.snoozedLabel.isEmpty || !row.displayMeta.isEmpty || !row.blockLabel.isEmpty || !row.repeatLabel.isEmpty
    }

    /// The Tabler icon drawn before a repeating task's rule.
    static let repeatIcon = "repeat"
    /// The repeat icon's edge, in points.
    static let repeatIconSize: CGFloat = 12

    /// A tinted copy of a Tabler icon: an attachment does not take the text colour.
    private static func tinted(_ slug: String, _ tint: NSColor) -> NSImage? {
        guard let base = TablerIcons.image(slug) else { return nil }
        return NSImage(size: base.size, flipped: false) { rect in
            base.draw(in: rect)
            tint.set()
            rect.fill(using: .sourceAtop)
            return true
        }
    }

    /// The meta position: a snoozed row leads with "snoozed until Mon 09:00";
    /// a planned row with its block ("● Today 09:00", the dot in the block's
    /// kind colour), so the plan reads at a glance.
    static func metaText(_ row: TaskList.Row) -> String {
        let block = row.blockLabel.isEmpty ? "" : "● " + row.blockLabel
        return [row.snoozedLabel, block, row.displayMeta].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// The meta line in the secondary colour, with the block dot tinted and,
    /// for a repeating task, the repeat icon and its rule last ("↻ every 3 days").
    private func applyMeta() {
        guard let model else { return }
        let text = Self.metaText(model.row)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let secondary = secondaryColor(model)
            let attributes: [NSAttributedString.Key: Any] = [.font: Self.metaFont, .foregroundColor: secondary]
            let attributed = NSMutableAttributedString(string: text, attributes: attributes)
            let rule = model.row.repeatLabel
            if !rule.isEmpty {
                if !text.isEmpty { attributed.append(NSAttributedString(string: " · ", attributes: attributes)) }
                if let icon = Self.tinted(Self.repeatIcon, secondary.usingColorSpace(.sRGB) ?? secondary) {
                    let attachment = NSTextAttachment()
                    attachment.image = icon
                    let edge = Self.repeatIconSize
                    attachment.bounds = CGRect(x: 0, y: (Self.metaFont.capHeight - edge) / 2, width: edge, height: edge)
                    attributed.append(NSAttributedString(attachment: attachment))
                    attributed.append(NSAttributedString(string: " ", attributes: attributes))
                }
                attributed.append(NSAttributedString(string: rule, attributes: attributes))
            }
            if let kind = model.row.blockKind, !model.row.blockLabel.isEmpty,
               let dot = text.range(of: "● " + model.row.blockLabel) {
                let tint = NSColor(CalendarChrome.kindColor(kind))
                let location = NSRange(dot, in: text).location
                attributed.addAttribute(.foregroundColor, value: tint.usingColorSpace(.sRGB) ?? tint,
                                        range: NSRange(location: location, length: 1))
            }
            let style = NSMutableParagraphStyle()
            style.lineBreakMode = .byTruncatingTail
            attributed.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: attributed.length))
            metaField.attributedStringValue = attributed
        }
    }

    /// Secondary text on this row: `muted`, or `selectedText` on the pill.
    private func secondaryColor(_ model: Model) -> NSColor {
        if model.selected {
            let alpha = model.row.snoozedLabel.isEmpty ? Self.selectedMetaAlpha : Self.snoozedSelectedAlpha
            return NSColor(PaperInk.selectedText).withAlphaComponent(alpha)
        }
        return NSColor(PaperInk.muted)
    }

    /// The due label in its tone colour. Selected rows keep the danger colour for
    /// overdue and use the selected meta treatment otherwise; a snoozed overdue
    /// row dims like the rest of its meta.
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
            let overdue = Self.dueIsEmphasised(row)
            let tone: NSColor = switch row.dueTone {
            // A snoozed row is not active work: its due label dims with the rest.
            case .overdue: overdue ? ns(PaperInk.danger) : muted
            case .today: selected ? ns(PaperInk.selectedText) : ns(PaperInk.text)
            case .none: muted
            }
            // An attributed string ignores the field's `alignment`, so right-align it here.
            let style = NSMutableParagraphStyle()
            style.alignment = .right
            style.lineBreakMode = .byTruncatingTail
            let font = overdue ? Self.dueOverdueFont : Self.dueFont
            let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: tone, .paragraphStyle: style]
            let text = NSMutableAttributedString()
            // A past due date ("From Sat") leads with a clock, tinted like the words.
            if row.dueTone == .overdue, let clock = Self.clockImage(tint: tone) {
                let attachment = NSTextAttachment()
                attachment.image = clock
                let edge = font.pointSize
                attachment.bounds = CGRect(x: 0, y: (font.capHeight - edge) / 2, width: edge, height: edge)
                text.append(NSAttributedString(attachment: attachment))
                text.append(NSAttributedString(string: " ", attributes: attributes))
            }
            text.append(NSAttributedString(string: row.dueLabel, attributes: attributes))
            text.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: text.length))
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
            marker.backgroundColor = TaskRingLook.ribbon(selected: selected).map(cg)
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
        applyMeta()
        stateField.textColor = NSColor(selected ? PaperInk.selectedText : PaperInk.text)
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
        if !row.blockLabel.isEmpty { parts.append(LF("planned {}", row.blockLabel)) }
        if !row.dueLabel.isEmpty { parts.append(row.dueLabel) }
        if !row.displayMeta.isEmpty { parts.append(row.displayMeta) }
        if !row.repeatLabel.isEmpty { parts.append(row.repeatLabel) }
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

/// The List board's column grid, shared by the row cells and the column-header row so
/// "Task", "State" and "Due" sit over their cells. Positions are in the table's
/// coordinates: the ring starts at the gutter, the title 12 pt after it, and the Due
/// column is right-aligned to the gutter. State is 84 pt, Due 150 pt, 12 pt between.
enum ListColumns {
    static let stateWidth: CGFloat = 84
    static let dueWidth: CGFloat = 150
    static let gap: CGFloat = 12
    static let ringDiameter: CGFloat = 24

    struct Layout: Equatable {
        var ringX: CGFloat
        var taskX: CGFloat
        var taskRight: CGFloat
        var stateX: CGFloat
        var dueRight: CGFloat
    }

    static func make(rowWidth: CGFloat) -> Layout {
        let dueRight = rowWidth - PaperInk.gutter
        let stateX = dueRight - dueWidth - gap - stateWidth
        let ringX = PaperInk.gutter
        return Layout(ringX: ringX, taskX: ringX + ringDiameter + gap, taskRight: stateX - gap,
                      stateX: stateX, dueRight: dueRight)
    }

    /// The column titles, in order: new strings, so they go through `L`.
    static var titles: [String] { [L("Task"), L("State"), L("Due")] }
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
final class HeadingRowCell: NSView, NSDraggingSource {
    var onClick: ((String) -> Void)?
    /// A dragged task would join this section: draw the heading as the target.
    private var dropTarget = false
    private var mouseDownPoint: NSPoint?
    private var dragStarted = false
    private var heading: TaskList.HeadingRow?
    private let field = NSTextField(labelWithString: "")
    private let wash = CALayer()

    /// Section titles: the screen title's serif, large enough to tell a
    /// section from the tasks under it without rules between rows.
    /// Built on use, not cached, so it picks up the bundled serif once
    /// `TallyFonts.register()` has run.
    static var titleFont: NSFont {
        let base = NSFont(name: PaperInk.serif, size: 17) ?? .systemFont(ofSize: 17)
        let medium = base.fontDescriptor.addingAttributes([
            .traits: [NSFontDescriptor.TraitKey.weight: NSFont.Weight.medium],
        ])
        return NSFont(descriptor: medium, size: base.pointSize) ?? base
    }

    /// Where the title text starts: in line with the task titles.
    static var textInset: CGFloat { ListColumns.make(rowWidth: 800).taskX }
    // AppKit: hosts the shared SwiftUI icon view inside the AppKit heading cell.
    private let icon = NSHostingView(rootView: AnyView(EmptyView()))
    private var hovered = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        field.font = Self.titleFont
        field.lineBreakMode = .byTruncatingTail
        layer?.addSublayer(wash)
        addSubview(icon)
        addSubview(field)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    func configure(_ heading: TaskList.HeadingRow, dropTarget: Bool = false) {
        guard heading != self.heading || dropTarget != self.dropTarget else { return }
        self.heading = heading
        self.dropTarget = dropTarget
        field.stringValue = heading.name
        if let slug = heading.icon {
            icon.rootView = AnyView(TallyIcon(slug, size: 16, color: PaperInk.muted))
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
        // The title sits low in the row, so the air above it separates the
        // section from the one before; the text lines up with the task titles.
        let height = field.intrinsicContentSize.height
        let textY = bounds.height - height - 8
        // The icon sits in the ring column, centred where task rings are.
        let ringX = ListColumns.make(rowWidth: bounds.width).ringX
        icon.frame = CGRect(x: ringX + (ListColumns.ringDiameter - 16) / 2, y: textY + (height - 16) / 2, width: 16, height: 16)
        field.frame = CGRect(x: Self.textInset - 2, y: textY, width: max(0, bounds.width - Self.textInset - PaperInk.gutter), height: height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        wash.frame = bounds.insetBy(dx: PaperInk.rowInset, dy: 2)
        wash.cornerRadius = RibbonSelection.radius
        CATransaction.commit()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
    }

    private func applyColors() {
        field.textColor = NSColor(dropTarget ? PaperInk.accent : PaperInk.text)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            wash.backgroundColor = dropTarget ? NSColor(PaperInk.selected).cgColor
                : (hovered ? NSColor(PaperInk.hover).cgColor : nil)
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

    // A click opens the icon picker on release; a drag moves the section.
    override func mouseDown(with event: NSEvent) {
        mouseDownPoint = convert(event.locationInWindow, from: nil)
        dragStarted = false
    }

    override func mouseDragged(with event: NSEvent) {
        // "No section" is not a section: it neither moves nor has an icon.
        guard let start = mouseDownPoint, !dragStarted, let heading, let section = heading.section else { return }
        let point = convert(event.locationInWindow, from: nil)
        guard hypot(point.x - start.x, point.y - start.y) > 4 else { return }
        dragStarted = true
        let item = NSPasteboardItem()
        item.setString(section, forType: TaskList.sectionPasteboardType)
        item.setString(heading.name, forType: .string)
        let dragging = NSDraggingItem(pasteboardWriter: item)
        let image = DragPreview.image(for: [InlineSpanModel(text: heading.name.uppercased())], appearance: effectiveAppearance)
        dragging.setDraggingFrame(NSRect(x: point.x - 16, y: point.y - image.size.height / 2,
                                         width: image.size.width, height: image.size.height), contents: image)
        beginDraggingSession(with: [dragging], event: event, source: self)
    }

    override func mouseUp(with event: NSEvent) {
        defer { mouseDownPoint = nil }
        guard mouseDownPoint != nil, !dragStarted, let section = heading?.section else { return }
        onClick?(section)
    }

    func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .withinApplication ? .move : []
    }
}
