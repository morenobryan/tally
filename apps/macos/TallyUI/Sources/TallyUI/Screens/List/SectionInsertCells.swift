// AppKit: the project view's inline "Add section" cells, drawn in the task
// table beside `HeadingRowCell`. A thin gap between sections stays blank
// until the pointer is over it, then shows a rule and "+ Add section"; a
// click turns the gap into a name field (`SectionDraftCell`) where ↵ adds
// the section, esc cancels, and leaving the field adds what was typed (an
// empty field just closes).

import AppKit
import SwiftUI

/// Heights of the inline section cells.
enum SectionInsertMetrics {
    /// The hover gap: enough to aim at, small enough to keep the list tight.
    static let gapHeight: CGFloat = 16
    /// The name field takes a heading's height, so the list does not jump
    /// when the section is created in its place.
    static let draftHeight: CGFloat = PaperInk.listHeadingHeight
    /// Where heading text starts: in line with the task titles.
    static var textInset: CGFloat { HeadingRowCell.textInset }
    /// The ring column, where the "+" sits like a section icon.
    static var plusX: CGFloat { ListColumns.make(rowWidth: 800).ringX + (ListColumns.ringDiameter - 14) / 2 }
}

/// The hover strip between sections.
final class SectionGapCell: NSView {
    var onActivate: (() -> Void)?
    private let rule = CALayer()
    private let label = NSTextField(labelWithString: "")
    private let plus = NSHostingView(rootView: AnyView(EmptyView()))
    private var hovered = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.addSublayer(rule)
        let base = NSFont(name: PaperInk.sans, size: 11) ?? .systemFont(ofSize: 11)
        let semibold = base.fontDescriptor.addingAttributes([
            .traits: [NSFontDescriptor.TraitKey.weight: NSFont.Weight.semibold],
        ])
        label.font = NSFont(descriptor: semibold, size: 11) ?? base
        label.stringValue = L("Add section")
        label.drawsBackground = true
        addSubview(plus)
        addSubview(label)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(L("Add section"))
        applyColors()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        let size = label.intrinsicContentSize
        plus.frame = CGRect(x: SectionInsertMetrics.plusX, y: bounds.midY - 7, width: 14, height: 14)
        label.frame = CGRect(x: SectionInsertMetrics.textInset - 4, y: bounds.midY - size.height / 2,
                             width: size.width + 8, height: size.height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        rule.frame = CGRect(x: SectionInsertMetrics.textInset, y: bounds.midY,
                            width: max(0, bounds.width - SectionInsertMetrics.textInset - PaperInk.gutter), height: 1)
        CATransaction.commit()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
    }

    private func applyColors() {
        label.isHidden = !hovered
        plus.isHidden = !hovered
        plus.rootView = AnyView(TallyIcon("tabler:plus", size: 14, color: PaperInk.accent))
        label.textColor = NSColor(PaperInk.accent)
        label.backgroundColor = NSColor(PaperInk.background)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            rule.backgroundColor = hovered ? NSColor(PaperInk.accent).cgColor : nil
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

    override func prepareForReuse() {
        super.prepareForReuse()
        hovered = false
        applyColors()
    }

    override func mouseDown(with event: NSEvent) {
        hovered = false
        applyColors()
        onActivate?()
    }

    override func accessibilityPerformPress() -> Bool {
        onActivate?()
        return true
    }
}

/// The inline name field for a new section.
final class SectionDraftCell: NSView, NSTextFieldDelegate {
    /// ↵: returns false when the name was refused (the field stays open).
    var onCommit: ((String) -> Bool)?
    /// esc, or leaving the field: closes it. True keeps the notice (leaving
    /// after a refused name).
    var onCancel: ((_ keepNotice: Bool) -> Void)?
    /// Every edit, so a reload can restore the typed text.
    var onChange: ((String) -> Void)?

    private let field = NSTextField(string: "")
    private let rule = CALayer()
    /// Set while ↵ or esc is closing the field, so the end-of-editing that
    /// follows does not act a second time.
    private var finishing = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        field.isBordered = false
        field.isBezeled = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.usesSingleLineMode = true
        field.lineBreakMode = .byTruncatingTail
        field.cell?.isScrollable = true
        // Typed in the section title's own face, so the heading that replaces
        // the field looks the same.
        field.font = HeadingRowCell.titleFont
        field.delegate = self
        field.setAccessibilityLabel(L("Add section"))
        addSubview(field)
        layer?.addSublayer(rule)
        applyColors()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    override var isFlipped: Bool { true }

    /// Shows the field with `text` and the project's placeholder, and takes
    /// the keyboard.
    func configure(text: String, placeholder: String) {
        finishing = false
        if field.stringValue != text { field.stringValue = text }
        field.placeholderAttributedString = NSAttributedString(string: placeholder, attributes: [
            .font: field.font ?? NSFont.systemFont(ofSize: 13),
            .foregroundColor: NSColor(PaperInk.faint),
        ])
        DispatchQueue.main.async { [weak self] in self?.takeFocus() }
    }

    func takeFocus() {
        guard let window, window.firstResponder !== field.currentEditor() else { return }
        window.makeFirstResponder(field)
        styleEditor()
        field.currentEditor()?.selectedRange = NSRange(location: field.stringValue.utf16.count, length: 0)
    }

    /// The shared field editor paints a white box by default; the field sits
    /// on the paper, with the accent rule under it.
    private func styleEditor() {
        guard let editor = field.currentEditor() as? NSTextView else { return }
        editor.drawsBackground = false
        editor.backgroundColor = .clear
        editor.insertionPointColor = NSColor(PaperInk.accent)
    }

    func controlTextDidBeginEditing(_ obj: Notification) { styleEditor() }

    override func layout() {
        super.layout()
        let height = field.intrinsicContentSize.height
        let width = max(0, bounds.width - SectionInsertMetrics.textInset - PaperInk.gutter)
        field.frame = CGRect(x: SectionInsertMetrics.textInset, y: bounds.midY - height / 2, width: width, height: height)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        rule.frame = CGRect(x: SectionInsertMetrics.textInset, y: min(bounds.height - 6, bounds.midY + height / 2 + 4),
                            width: width, height: 1)
        CATransaction.commit()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyColors()
    }

    private func applyColors() {
        field.textColor = NSColor(PaperInk.text)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        effectiveAppearance.performAsCurrentDrawingAppearance {
            rule.backgroundColor = NSColor(PaperInk.accent).cgColor
        }
        CATransaction.commit()
    }

    // MARK: NSTextFieldDelegate

    func controlTextDidChange(_ obj: Notification) {
        onChange?(field.stringValue)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.insertNewline(_:)):
            finishing = true
            if onCommit?(field.stringValue) == false {
                finishing = false
                // Refused: keep typing; the notice says why.
                DispatchQueue.main.async { [weak self] in self?.takeFocus() }
            }
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            finishing = true
            onCancel?(false)
            return true
        default:
            return false
        }
    }

    /// Leaving the field (a click elsewhere, tab): add what was typed, or
    /// close an empty field. A table reload (a refresh while typing) also
    /// ends editing for a moment, then `configure` takes the keyboard back;
    /// the decision waits two turns so that case is not mistaken for leaving.
    func controlTextDidEndEditing(_ obj: Notification) {
        guard !finishing else { return }
        let text = field.stringValue
        DispatchQueue.main.async { [weak self] in
            DispatchQueue.main.async { [weak self] in
                // A cell the reload took off screen leaves the decision to
                // the one showing the field now.
                guard let self, self.window != nil, !self.finishing, !self.isEditing else { return }
                self.finishing = true
                if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    self.onCancel?(false)
                } else if self.onCommit?(text) == false {
                    // Refused with the keyboard elsewhere: close, keep the reason.
                    self.onCancel?(true)
                }
            }
        }
    }

    /// Whether this field (in this or a reused cell) has the keyboard again.
    private var isEditing: Bool {
        guard let editor = field.currentEditor() else { return false }
        return window?.firstResponder === editor
    }
}
