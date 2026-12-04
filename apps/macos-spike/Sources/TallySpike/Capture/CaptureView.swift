// The overlay's content: a header, one text field, an inline notice.
// Layout mirrors crates/tally-app/src/ui/capture_overlay.rs (px 18, py 14,
// gap 10, 10 pt header, 16 pt field text).
//
// The field is an AppKit `NSTextField` by default: it can be made first
// responder synchronously before the panel's first frame, and its field
// editor is a full `NSTextInputClient`, so input methods compose (marked
// text) and Return/Esc arrive as commands only after composition ends.
// `TALLY_SPIKE_CAPTURE_FIELD=swiftui` swaps in a SwiftUI `TextField` with
// `@FocusState` for comparison.

import AppKit
import CoreText
import SwiftUI

/// State shared between the controller (AppKit) and the view (SwiftUI).
@MainActor
final class CaptureModel: ObservableObject {
    @Published var notice: String?
    @Published var text = ""
    /// Bumped on every show so the SwiftUI field variant can refocus.
    @Published var showCount = 0
    /// The AppKit field, once the hosting view has built it.
    weak var field: NSTextField?
    var onSubmit: (String) -> Void = { _ in }
    var onCancel: () -> Void = {}

    static let usesSwiftUIField = ProcessInfo.processInfo.environment["TALLY_SPIKE_CAPTURE_FIELD"] == "swiftui"
}

enum CaptureMetrics {
    // CAPTURE_WIDTH / CAPTURE_HEIGHT in crates/tally-app/src/app.rs.
    static let width: CGFloat = 560
    static let height: CGFloat = 112
    static let cornerRadius: CGFloat = 12
    static let fieldSize: CGFloat = 16
    static let placeholder = "New task…"
}

enum CaptureFonts {
    /// Registers the bundled Instrument Sans for this process if the app
    /// shell has not already done so. Idempotent.
    static func ensureRegistered() {
        if NSFont(name: PaperInk.sans, size: 12) != nil { return }
        for name in ["InstrumentSans", "InstrumentSans-Italic"] {
            guard let url = Bundle.module.url(forResource: name, withExtension: "ttf", subdirectory: "Fonts")
                ?? Bundle.module.url(forResource: name, withExtension: "ttf")
            else { continue }
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
    }

    static func sans(_ size: CGFloat) -> NSFont {
        NSFont(name: PaperInk.sans, size: size) ?? .systemFont(ofSize: size)
    }
}

struct CaptureView: View {
    @ObservedObject var model: CaptureModel

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("CAPTURE")
                    .font(.custom(PaperInk.sans, size: 10))
                    .foregroundStyle(PaperInk.muted)
                Spacer()
                Text("↵ add · esc cancel")
                    .font(.custom(PaperInk.sans, size: 10))
                    .foregroundStyle(PaperInk.faint)
            }
            if CaptureModel.usesSwiftUIField {
                SwiftUICaptureField(model: model)
            } else {
                AppKitCaptureField(model: model)
                    .frame(height: 22)
            }
            if let notice = model.notice {
                Text(notice)
                    .font(.custom(PaperInk.sans, size: 14))
                    .foregroundStyle(PaperInk.danger)
            }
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

// MARK: - AppKit field

/// A borderless single-line `NSTextField` styled like Tally's bare field.
struct AppKitCaptureField: NSViewRepresentable {
    let model: CaptureModel

    func makeCoordinator() -> Coordinator { Coordinator(model: model) }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField()
        field.isBordered = false
        field.isBezeled = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.usesSingleLineMode = true
        field.cell?.wraps = false
        field.cell?.isScrollable = true
        field.font = CaptureFonts.sans(CaptureMetrics.fieldSize)
        field.textColor = NSColor(PaperInk.text)
        field.placeholderAttributedString = NSAttributedString(
            string: CaptureMetrics.placeholder,
            attributes: [
                .foregroundColor: NSColor(PaperInk.muted),
                .font: CaptureFonts.sans(CaptureMetrics.fieldSize),
            ]
        )
        field.delegate = context.coordinator
        model.field = field
        return field
    }

    func updateNSView(_ field: NSTextField, context: Context) {}

    @MainActor
    final class Coordinator: NSObject, NSTextFieldDelegate {
        let model: CaptureModel
        init(model: CaptureModel) { self.model = model }

        func controlTextDidChange(_ note: Notification) {
            if model.notice != nil { model.notice = nil }
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertNewline(_:)):
                // An input method consumes Return while composing; this is a
                // second gate in case a client leaves marked text behind.
                if textView.hasMarkedText() { return true }
                if NSApp.currentEvent?.isARepeat == true { return true }
                model.onSubmit(textView.string)
                return true
            case #selector(NSResponder.cancelOperation(_:)):
                model.onCancel()
                return true
            default:
                return false
            }
        }
    }
}

// MARK: - SwiftUI field (comparison variant)

struct SwiftUICaptureField: View {
    @ObservedObject var model: CaptureModel
    @FocusState private var focused: Bool

    var body: some View {
        TextField("", text: $model.text, prompt: Text(CaptureMetrics.placeholder).foregroundStyle(PaperInk.muted))
            .textFieldStyle(.plain)
            .font(.custom(PaperInk.sans, size: CaptureMetrics.fieldSize))
            .foregroundStyle(PaperInk.text)
            .focused($focused)
            .onSubmit { model.onSubmit(model.text) }
            .onKeyPress(.escape) {
                model.onCancel()
                return .handled
            }
            .onChange(of: model.text) { model.notice = nil }
            .onChange(of: model.showCount) { focused = true }
            .onAppear { focused = true }
    }
}
