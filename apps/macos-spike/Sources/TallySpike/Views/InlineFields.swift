// The search bar and the new-task composer, ported from `search_bar`,
// `composer_row` and `inline_field` in task_list.rs.
//
// At rest a field is bare text on the paper with a faint wash on hover. With
// the caret it becomes a box: a raised surface with a sage border. Padding is
// identical in both states and the frame sits 10pt outside the gutter, so the
// text never moves when the box appears.

import SwiftUI

/// Which part of the list window owns the keyboard.
enum FocusTarget: Hashable {
    case list, search, composer
}

/// Horizontal padding inside the field boxes (`INLINE_FIELD_INSET`).
private let fieldInset: CGFloat = 10

/// The frame shared by both fields.
private struct InlineFieldFrame: ViewModifier {
    let focused: Bool
    @State private var hovered = false

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: 7, style: .continuous)
        content
            .padding(.horizontal, fieldInset)
            .padding(.vertical, 7)
            .background {
                if focused {
                    shape.fill(PaperInk.surface).raisedShadow(shape)
                } else if hovered {
                    shape.fill(PaperInk.hover)
                }
            }
            .overlay(shape.strokeBorder(focused ? PaperInk.accent : .clear, lineWidth: 1))
            .contentShape(shape)
            .onHover { hovered = $0 }
            .padding(.horizontal, PaperInk.gutter - fieldInset)
            .padding(.bottom, 6)
    }
}

/// A plain text field with our own placeholder, so its colour is ours.
private struct BareTextField: View {
    let placeholder: String
    @Binding var text: String
    let size: CGFloat

    var body: some View {
        TextField("", text: $text)
            .textFieldStyle(.plain)
            .font(TallyType.sans(size))
            .foregroundStyle(PaperInk.text)
            .background(alignment: .leading) {
                if text.isEmpty {
                    Text(placeholder)
                        .font(TallyType.sans(size))
                        .foregroundStyle(PaperInk.faint)
                        .allowsHitTesting(false)
                }
            }
    }
}

struct SearchBar: View {
    @Binding var text: String
    let focused: Bool
    var focus: FocusState<FocusTarget?>.Binding
    /// ↑/↓ while searching still move the list selection, like the Rust app.
    let onMove: (ListKey) -> Void
    /// ↵: hand the keyboard back to the list.
    let onSubmit: () -> Void
    /// esc: clear and hand the keyboard back to the list.
    let onEscape: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Text("⌘K")
                .font(TallyType.sans(10, weight: .semibold))
                .foregroundStyle(PaperInk.muted)
            BareTextField(placeholder: "Search tasks…", text: $text, size: 13)
                .focused(focus, equals: .search)
                .onKeyPress(.upArrow, phases: [.down, .repeat]) { _ in onMove(.up); return .handled }
                .onKeyPress(.downArrow, phases: [.down, .repeat]) { _ in onMove(.down); return .handled }
                .onKeyPress(.escape) { onEscape(); return .handled }
                .onKeyPress(.return, phases: [.down, .repeat]) { press in
                    if press.phase == .down { onSubmit() }
                    return .handled
                }
            if focused {
                Text("esc clears")
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
            }
        }
        .modifier(InlineFieldFrame(focused: focused))
        .onTapGesture { focus.wrappedValue = .search }
    }
}

struct ComposerRow: View {
    @Binding var text: String
    let focused: Bool
    var focus: FocusState<FocusTarget?>.Binding
    /// ↵: file the line. Auto-repeat is ignored.
    let onSubmit: () -> Void
    /// esc: clear and hand the keyboard back to the list.
    let onEscape: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Text("+")
                .font(TallyType.sans(13))
                .foregroundStyle(PaperInk.muted)
            BareTextField(placeholder: "New task…", text: $text, size: 12)
                .focused(focus, equals: .composer)
                .onKeyPress(.escape) { onEscape(); return .handled }
                .onKeyPress(.return, phases: [.down, .repeat]) { press in
                    if press.phase == .down { onSubmit() }
                    return .handled
                }
        }
        .modifier(InlineFieldFrame(focused: focused))
        .onTapGesture { focus.wrappedValue = .composer }
    }
}
