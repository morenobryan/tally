// The overlay's content: a header, one text field, an inline notice.
// Layout mirrors `CaptureOverlayView::render` (padding 18 × 14, gap 10,
// 10 pt header, 16 pt field, 14 pt notice in the danger colour, wrapping to two
// lines; a neutral "Added to Inbox" shows for a beat before the panel closes).

import AppKit
import SwiftUI

/// What the band under the field holds. One thing at a time, so the panel
/// never grows: a refusal, the "Added to Inbox" beat, the parsed preview, or
/// the destination.
enum CaptureBand: Equatable {
    case error(String)
    case info(String)
    case preview(String)
    case destination(String)

    static func content(notice: String?, info: String?, preview: String) -> CaptureBand {
        if let notice { return .error(notice) }
        if let info { return .info(info) }
        if !preview.isEmpty { return .preview(preview) }
        return .destination(L("→ Inbox"))
    }
}

struct CaptureView: View {
    @ObservedObject var model: CaptureModel

    @ViewBuilder
    private var band: some View {
        switch CaptureBand.content(notice: model.notice, info: model.info, preview: model.preview) {
        case let .error(text): NoticeView(style: .error, text: text)
        case let .info(text): NoticeView(style: .info, text: text)
        case let .preview(text), let .destination(text):
            Text(verbatim: text)
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.muted)
                .lineLimit(1)
                .padding(.horizontal, 2)
                .accessibilityLabel(text)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(L("CAPTURE"))
                    .font(TallyType.caption)
                    .foregroundStyle(PaperInk.muted)
                Spacer()
                // The one localised string ("↵ add · esc cancel") drawn as keycap hints.
                HStack(spacing: 12) {
                    ForEach(L("↵ add · esc cancel").components(separatedBy: " · "), id: \.self) {
                        FooterHintLabel(hint: FooterHint($0))
                    }
                }
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
            }
            CaptureField(model: model)
                .frame(height: CaptureMetrics.fieldHeight)
            band
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 14)
        .frame(width: CaptureMetrics.width, height: CaptureMetrics.height, alignment: .topLeading)
        .background(
            RoundedRectangle(cornerRadius: CaptureMetrics.cornerRadius, style: .continuous)
                .fill(PaperInk.surface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: CaptureMetrics.cornerRadius, style: .continuous)
                .strokeBorder(PaperInk.border, lineWidth: 1)
        )
        .clipShape(RoundedRectangle(cornerRadius: CaptureMetrics.cornerRadius, style: .continuous))
    }
}

/// A borderless single-line field styled like Tally's bare painted field.
///
/// AppKit: SwiftUI's `TextField` was re-checked and cannot meet capture's
/// rules. It exposes neither the field editor's marked (composing) text nor
/// its commands, so ↵ that ends an input-method composition cannot be told
/// from ↵ that files (the spike saw `\r` inserted during composition);
/// `onSubmit` cannot refuse it. Its `@FocusState` also applies on a later
/// render pass, so the field cannot be made first responder synchronously
/// while the panel is hidden, which the < 50 ms open needs. `NSTextField`'s
/// field editor is a full `NSTextInputClient` and its delegate sees every
/// command first.
struct CaptureField: NSViewRepresentable {
    let model: CaptureModel

    /// The placeholder teaches the grammar: priority, due date, project.
    static var placeholderText: String { L("What needs doing? Try !p1 ~fri @project") }

    func makeCoordinator() -> Coordinator { Coordinator(model: model) }

    func makeNSView(context: Context) -> NSTextField {
        let font = NSFont(name: PaperInk.sans, size: CaptureMetrics.fieldSize)
            ?? .systemFont(ofSize: CaptureMetrics.fieldSize)
        let field = NSTextField()
        field.isBordered = false
        field.isBezeled = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.usesSingleLineMode = true
        field.cell?.wraps = false
        field.cell?.isScrollable = true
        field.font = font
        field.textColor = NSColor(PaperInk.text)
        field.placeholderAttributedString = NSAttributedString(
            string: Self.placeholderText,
            attributes: [.foregroundColor: NSColor(PaperInk.muted), .font: font]
        )
        field.delegate = context.coordinator
        field.setAccessibilityLabel(L("CAPTURE"))
        model.field = field
        return field
    }

    func updateNSView(_ field: NSTextField, context: Context) {}

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate {
        let model: CaptureModel
        init(model: CaptureModel) { self.model = model }

        /// Keeps the field one line: pasted or dropped separators become
        /// spaces (`single_line`). Never touches text an input method is composing.
        func controlTextDidChange(_ note: Notification) {
            guard let editor = note.userInfo?["NSFieldEditor"] as? NSTextView, !editor.hasMarkedText() else { return }
            let text = editor.string
            let cleaned = singleLine(text)
            model.textChanged(cleaned)
            guard cleaned != text else { return }
            let caret = editor.selectedRange().location
            let prefix = String(text.utf16.prefix(caret)) ?? text
            editor.string = cleaned
            editor.setSelectedRange(NSRange(location: singleLine(prefix).utf16.count, length: 0))
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertTab(_:)), #selector(NSResponder.insertBacktab(_:)),
                 #selector(NSResponder.insertTabIgnoringFieldEditor(_:)):
                // One field: Tab neither moves focus away nor inserts a tab.
                return true
            default:
                break
            }
            guard let key = CaptureKey(command: selector, event: NSApp.currentEvent) else { return false }
            if model.onKey(key) { return true }
            // Never let the field editor end editing or insert a line break,
            // even while an input method is composing.
            return key.name == .returnKey
        }
    }
}
