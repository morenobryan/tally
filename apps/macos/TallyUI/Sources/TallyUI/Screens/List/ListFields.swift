// The search line and the new-task composer, ported from `search_bar`,
// `composer_row` and `inline_field` in task_list.rs.
//
// At rest a field is bare text on the paper with a faint wash on hover. With
// the caret it becomes a box: a raised surface with a sage border. Padding is
// the same in both states and the frame sits 10pt outside the gutter, so the
// text never moves when the box appears.

import AppKit
import SwiftUI

/// Horizontal padding inside the field boxes (`INLINE_FIELD_INSET`).
private let fieldInset: CGFloat = 10

/// The frame shared by both fields (`inline_field`).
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
        TextField(placeholder, text: $text, prompt: Text(""))
            .labelsHidden()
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

/// Whether the focused text field has marked (IME) text.
@MainActor
func fieldIsComposing() -> Bool {
    // AppKit: SwiftUI exposes no marked-text state; the field editor does.
    (NSApp.keyWindow?.firstResponder as? NSTextView)?.hasMarkedText() ?? false
}

struct SearchBar: View {
    @Bindable var model: TaskListScreenModel
    var focus: FocusState<ListFocus?>.Binding

    var body: some View {
        let focused = model.focus == .search
        HStack(spacing: 10) {
            Text("⌘K")
                .font(TallyType.sans(10, weight: .semibold))
                .foregroundStyle(PaperInk.muted)
            BareTextField(placeholder: L("Search tasks…"), text: $model.searchText, size: 13)
                .focused(focus, equals: .search)
                .onKeyPress(phases: [.down, .repeat]) { press in
                    if fieldIsComposing() { return .ignored }
                    if press.key == .escape || press.key == .return {
                        if press.phase == .down {
                            press.key == .escape ? model.cancelSearch() : model.submitSearch()
                        }
                        return .handled
                    }
                    return model.handleSearchKey(ListKeyEvent(press)) ? .handled : .ignored
                }
                .onChange(of: model.searchText) { _, text in model.searchTextChanged(text) }
            if focused {
                Text(L("esc clears"))
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
            }
        }
        .modifier(InlineFieldFrame(focused: focused))
        .onTapGesture { model.focusSearch() }
    }
}

struct ComposerRow: View {
    @Bindable var model: TaskListScreenModel
    var focus: FocusState<ListFocus?>.Binding

    var body: some View {
        HStack(spacing: 10) {
            Text("+")
                .font(TallyType.sans(13))
                .foregroundStyle(PaperInk.muted)
            BareTextField(placeholder: L("New task…"), text: $model.composerText, size: 12)
                .focused(focus, equals: .composer)
                // ↵ and esc are taken before the field editor sees them (an
                // AppKit field ends editing on Return, which would drop the
                // caret); while an input method composes they go to it.
                .onKeyPress(phases: [.down, .repeat]) { press in
                    if fieldIsComposing() { return .ignored }
                    switch press.key {
                    case .return:
                        // A held ↵ files once.
                        if press.phase == .down { model.submitComposer() }
                        return .handled
                    case .escape:
                        if press.phase == .down { model.cancelComposer() }
                        return .handled
                    default:
                        return .ignored
                    }
                }
        }
        .background(ComposerTabGuard(active: model.focus == .composer))
        .modifier(InlineFieldFrame(focused: model.focus == .composer))
        .onTapGesture { model.focusComposer() }
    }
}

/// Keeps Tab inside the composer while it has the caret.
// AppKit: the field editor turns Tab into focus navigation before SwiftUI's
// `onKeyPress` on the field or its row is asked; the focus then lands on the
// shell, which reads the same Tab as "toggle Triage". The former Rust UI's composer took
// every key first (`on_composer_key`), so Tab did nothing there. A local
// monitor sees the key before the field editor, like the details modal's.
struct ComposerTabGuard: NSViewRepresentable {
    let active: Bool

    func makeNSView(context: Context) -> NSView { NSView() }

    func updateNSView(_ view: NSView, context: Context) {
        context.coordinator.view = view
        context.coordinator.setActive(active)
    }

    static func dismantleNSView(_ view: NSView, coordinator: Coordinator) {
        coordinator.setActive(false)
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    @MainActor
    final class Coordinator {
        weak var view: NSView?
        private var monitor: Any?

        func setActive(_ active: Bool) {
            if active, monitor == nil {
                monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                    guard event.keyCode == 48, let window = self?.view?.window, event.window === window,
                          window.firstResponder is NSTextView, !fieldIsComposing() else { return event }
                    let key = ListKeyEvent(.tab, characters: "\t", command: event.modifierFlags.contains(.command))
                    return ListKeyRouting.composerSwallows(key) ? nil : event
                }
            } else if !active, let monitor {
                NSEvent.removeMonitor(monitor)
                self.monitor = nil
            }
        }
    }
}
