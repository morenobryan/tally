// The details modal, ported from `details_modal` in
// the original Rust details view. Keys are routed by DetailsEditor (via
// DetailsKeyMonitor); this file is layout, clicks and first-responder sync.
//
// The host (the list) shows it in a ZStack over its content:
//
//     if let editor = details {
//         DetailsOverlay(editor: editor) { outcome in details = nil; ... }
//     }

import AppKit
import SwiftUI

/// The dim backdrop, the modal, and its popovers.
public struct DetailsOverlay: View {
    @Bindable var editor: DetailsEditor
    /// Opens a safe link from the rendered notes; nil uses the system.
    let openLink: ((URL) -> Void)?
    let onClose: (DetailsOutcome) -> Void
    @FocusState private var focused: DetailsFocusTarget?
    /// Counts focus requests, so a newer one cancels an older one's retries.
    @State private var focusPass = 0
    @State private var windowRef = DetailsWindowRef()

    public init(editor: DetailsEditor, openLink: ((URL) -> Void)? = nil,
                onClose: @escaping (DetailsOutcome) -> Void) {
        self.editor = editor
        self.openLink = openLink
        self.onClose = onClose
    }

    public var body: some View {
        GeometryReader { proxy in
            let wide = proxy.size.width >= 900
            let compact = proxy.size.width < 520
            ZStack {
                PaperInk.scrim
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture { editor.dismiss() }
                DetailsCard(editor: editor, focused: $focused, wide: wide, compact: compact,
                            windowRef: windowRef, reassertFocus: reassertFocus)
                    .frame(width: min(wide ? 800 : 560, proxy.size.width * 0.95))
                    .frame(maxHeight: proxy.size.height * 0.95)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(width: proxy.size.width, height: proxy.size.height)
            // Popovers draw above the modal so its edges never clip them
            // (a deferred, anchored popover).
            .overlayPreferenceValue(DetailsAnchorKey.self) { anchors in
                popoverLayer(anchors: anchors, proxy: proxy)
            }
        }
        .environment(\.openURL, OpenURLAction { url in
            guard DetailsInline.safeLink(url.absoluteString) != nil else { return .discarded }
            if let openLink {
                openLink(url)
                return .handled
            }
            return .systemAction(url)
        })
        .background(DetailsKeyMonitor(editor: editor, windowRef: windowRef, reassertFocus: reassertFocus))
        .onAppear {
            editor.isComposing = { [windowRef] in detailsIsComposing(windowRef.window) }
            editor.hasTextResponder = { [windowRef] in detailsHasTextResponder(windowRef.window) }
            // A click on the focused date's text opens its grid; a
            // click from another field arrives as a focus change instead.
            windowRef.onClickInFocusedText = { [editor] in
                if editor.picker == nil, editor.focus.isDate { editor.openCalendar(editor.focus, toggle: false) }
            }
            // The title opens focused with its text selected, so typing
            // replaces it: no caret move here.
            DispatchQueue.main.async { focused = editor.focusTarget }
        }
        .onChange(of: editor.focusTarget) { _, _ in applyFocus() }
        .onChange(of: editor.focusRequest) { _, _ in applyFocus() }
        .onChange(of: focused) { _, new in focusChanged(to: new) }
        .onChange(of: editor.outcome) { _, outcome in
            if let outcome { onClose(outcome) }
        }
    }

    // MARK: First responder

    /// Gives the first responder to the editor's target, caret at the end.
    /// Async, so it runs after the update that changed the target.
    private func applyFocus() {
        focusPass += 1
        let pass = focusPass
        DispatchQueue.main.async { settleFocus(pass: pass, tries: 12) }
    }

    // AppKit: macOS 14's TextField and TextEditor have no selection API, and
    // AppKit selects a field's whole text when it takes focus; Tally puts the
    // caret at the end instead (Rust `focus_field`). SwiftUI hands AppKit the
    // focus a beat later and sometimes not at all, so this sets the focus,
    // waits until the field
    // editor holds the expected text, then places the caret and undoes one
    // late select-all. A newer request cancels an older one.
    private func settleFocus(pass: Int, tries: Int) {
        guard pass == focusPass, editor.outcome == nil else { return }
        let target = editor.focusTarget
        if focused != target { focused = target }
        guard let target else { return }
        let expected = target == .filter ? (editor.picker?.query ?? "") : editor.text(target.field ?? .title)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.03) {
            guard pass == focusPass else { return }
            guard let text = windowRef.window?.firstResponder as? NSTextView, text.string == expected else {
                guard tries > 0 else { return }
                // Bounce now and then: SwiftUI ignores a value it thinks it holds.
                if tries % 4 == 0 { focused = nil }
                settleFocus(pass: pass, tries: tries - 1)
                return
            }
            DetailsSelection.apply(to: text)
            Self.caretToEnd(text)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.12) {
                guard pass == focusPass, windowRef.window?.firstResponder === text else { return }
                let range = text.selectedRange()
                let length = (text.string as NSString).length
                if length > 0, range.location == 0, range.length == length { Self.caretToEnd(text) }
            }
        }
    }

    private static func caretToEnd(_ text: NSTextView) {
        guard !text.hasMarkedText() else { return }
        text.setSelectedRange(NSRange(location: (text.string as NSString).length, length: 0))
    }

    /// Puts the focus back after AppKit dropped it, e.g. after a click on
    /// empty space: `@FocusState` still holds the old value, so it bounces.
    private func reassertFocus() {
        focused = nil
        applyFocus()
    }

    /// A focus change SwiftUI made: a click on a text field moves the editor.
    /// Anything else (a late echo of an earlier request) is put right.
    private func focusChanged(to new: DetailsFocusTarget?) {
        let target = editor.focusTarget
        guard new != target else { return }
        guard windowRef.justClicked, let new, let field = new.field else {
            // An echo, a click that let go of the field, or a closed
            // picker's filter: keep the editor's choice.
            if target == nil || !detailsHasTextResponder(windowRef.window) || new != nil { applyFocus() }
            return
        }
        // A click on a date's text opens its grid (`open_details_calendar`).
        if field.isDate {
            editor.openCalendar(field, toggle: false)
        } else {
            editor.focusField(field, clearError: true)
        }
    }

    // MARK: Popovers

    @ViewBuilder
    private func popoverLayer(anchors: [DetailsField: Anchor<CGRect>], proxy: GeometryProxy) -> some View {
        let open: DetailsField? = editor.calendar ?? editor.picker.map { picker -> DetailsField in
            switch picker.kind {
            case .project: .project
            case .section: .section
            case .person: .person
            }
        }
        if let field = open, let anchor = anchors[field] {
            let rect = proxy[anchor]
            let width = DetailsMetrics.popoverWidth
            // The right half of a pair opens leftwards (`PopoverEdge::Right`).
            let opensLeft = field == .deadline || field == .section
            let x = opensLeft ? rect.maxX - width : rect.minX
            // Snap to the window like `anchored().snap_to_window()`: open
            // upwards when there is no room below.
            let height: CGFloat = field.isDate
                ? 226 : 46 + CGFloat(min(8, max(1, editor.pickerRows.count))) * 26
            let below = rect.maxY + 2
            let y = below + height > proxy.size.height - 8 && rect.minY - height - 2 > 8
                ? rect.minY - height - 2 : below
            ZStack(alignment: .topLeading) {
                Color.clear.allowsHitTesting(false)
                Group {
                    if field.isDate {
                        DetailsCalendarView(editor: editor)
                    } else {
                        DetailsPickerPanel(editor: editor, focused: $focused)
                    }
                }
                .frame(width: width)
                .contentShape(Rectangle())
                .onTapGesture {} // clicks inside a popover keep it open
                .offset(x: max(8, min(x, proxy.size.width - width - 8)), y: y)
            }
        }
    }
}

enum DetailsMetrics {
    /// A long title wraps to two lines, idle or edited, instead of truncating.
    static let titleLineLimit = 2
    /// The scroll anchor of the inline error under the fields.
    static let errorAnchor = "details-error"
    static let popoverWidth: CGFloat = 250
    /// Nine lines of 13.5 pt notes.
    static let notesHeight: CGFloat = 9 * 19
}

struct DetailsAnchorKey: PreferenceKey {
    static let defaultValue: [DetailsField: Anchor<CGRect>] = [:]
    static func reduce(value: inout [DetailsField: Anchor<CGRect>], nextValue: () -> [DetailsField: Anchor<CGRect>]) {
        value.merge(nextValue()) { $1 }
    }
}

// MARK: - Card

private struct DetailsCard: View {
    @Bindable var editor: DetailsEditor
    var focused: FocusState<DetailsFocusTarget?>.Binding
    let wide: Bool
    let compact: Bool
    let windowRef: DetailsWindowRef
    let reassertFocus: () -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { scroller in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        columns
                        if let error = editor.error {
                            Text(error)
                                .font(TallyType.sans(11.5))
                                .foregroundStyle(PaperInk.danger)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 5)
                                .background(PaperInk.dangerBackground, in: RoundedRectangle(cornerRadius: 4))
                                .padding(.bottom, 8)
                                .id(DetailsMetrics.errorAnchor)
                        }
                    }
                    .padding(.horizontal, compact ? 18 : 28)
                    .padding(.top, 24)
                    .padding(.bottom, 20)
                }
                .scrollBounceBehavior(.basedOnSize)
                // Keep the keyboard's row in view when the body scrolls.
                .onChange(of: editor.focus) { _, field in
                    withAnimation(.easeOut(duration: 0.12)) { scroller.scrollTo(field) }
                }
                // An error sits at the end of the body: bring it into view when it
                // appears (or when the modal opens with one), so a refusal is never
                // below the fold.
                .onChange(of: editor.error) { _, error in
                    guard error != nil else { return }
                    withAnimation(.easeOut(duration: 0.12)) { scroller.scrollTo(DetailsMetrics.errorAnchor, anchor: .bottom) }
                }
                .onAppear {
                    guard editor.error != nil else { return }
                    DispatchQueue.main.async { scroller.scrollTo(DetailsMetrics.errorAnchor, anchor: .bottom) }
                }
            }
            footer
        }
        .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(PaperInk.border, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .shadow(color: Color(red: 0.06, green: 0.05, blue: 0.04).opacity(scheme == .dark ? 0.34 : 0.11),
                radius: 6, y: 5)
        .foregroundStyle(PaperInk.text)
        // A click anywhere in the modal that no control claims closes an open
        // picker or calendar and keeps the modal (`dismiss_details_popovers`).
        .contentShape(Rectangle())
        .onTapGesture {
            editor.dismissPopovers()
            if editor.focusTarget != nil, !detailsHasTextResponder(windowRef.window) {
                reassertFocus()
            }
        }
        .focusEffectDisabled()
    }

    @ViewBuilder private var columns: some View {
        if wide {
            HStack(alignment: .top, spacing: 32) {
                document.frame(maxWidth: .infinity, alignment: .leading)
                properties.frame(width: 270).padding(.top, 30)
            }
        } else {
            VStack(alignment: .leading, spacing: 20) {
                document
                properties
            }
        }
    }

    // MARK: Document column

    private var document: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                Text(editor.breadcrumb)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
                    .lineLimit(1)
                Text(editor.statusTag)
                    .font(TallyType.caption)
                    .foregroundStyle(PaperInk.muted)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 1)
                    .overlay(Capsule().strokeBorder(PaperInk.border, lineWidth: 1))
                    .accessibilityLabel(LF("Status: {}", editor.statusTag))
            }
            titleField
            Rectangle().fill(PaperInk.border).frame(height: 1)
            notesField
        }
    }

    private func binding(_ field: DetailsField) -> Binding<String> {
        Binding(get: { editor.text(field) }, set: { editor.setText(field, $0) })
    }

    /// The serif title, edited in place; a sage rule only while focused.
    @ViewBuilder private var titleField: some View {
        let active = editor.focus == .title
        // The field stays in the hierarchy under the rendered title, so
        // focusing it never waits for a new view to be inserted.
        ZStack(alignment: .leading) {
            TextField("", text: binding(.title),
                      prompt: Text(L("Task title")).foregroundStyle(PaperInk.muted),
                      axis: .vertical)
                .lineLimit(1...DetailsMetrics.titleLineLimit)
                .textFieldStyle(.plain)
                .font(TallyType.serif(26))
                .focused(focused, equals: .title)
                .opacity(active ? 1 : 0)
                .allowsHitTesting(active)
            if !active {
                let spans = editor.backend.parseTitle(editor.title)
                Group {
                    if spans.isEmpty {
                        Text(L("Task title")).font(TallyType.serif(26)).foregroundStyle(PaperInk.muted)
                    } else {
                        Text(DetailsInline.attributed(spans, look: DetailsTextLook(family: PaperInk.serif, size: 26)))
                    }
                }
                .lineLimit(DetailsMetrics.titleLineLimit)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(PaperInk.surface)
                .contentShape(Rectangle())
                .onTapGesture { editor.focusField(.title, clearError: true) }
            }
        }
        .frame(minHeight: 34)
        .padding(.bottom, 2)
        .overlay(alignment: .bottom) {
            Rectangle().fill(active ? PaperInk.accent : .clear).frame(height: 1)
        }
        .id(DetailsField.title)
    }

    /// The notes: plain paper with a faint wash while edited; rendered
    /// markdown otherwise.
    @ViewBuilder private var notesField: some View {
        let active = editor.focus == .notes
        ZStack(alignment: .topLeading) {
            // Kept in the hierarchy for the same reason as the title field.
            TextEditor(text: binding(.notes))
                .font(TallyType.sans(13.5))
                .scrollContentBackground(.hidden)
                .focused(focused, equals: .notes)
                .padding(.horizontal, -5) // TextEditor insets its text 5 pt
                .opacity(active ? 1 : 0)
                .allowsHitTesting(active)
            if active {
                if editor.notes.isEmpty {
                    Text(L("Add notes…"))
                        .font(TallyType.sans(13.5))
                        .foregroundStyle(PaperInk.muted)
                        .allowsHitTesting(false)
                }
            } else {
                ScrollView {
                    Group {
                        if editor.notes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            Text(L("Add notes…"))
                                .font(TallyType.sans(13.5))
                                .foregroundStyle(PaperInk.muted)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        } else {
                            DetailsNotesView(blocks: editor.backend.parseNotes(editor.notes))
                        }
                    }
                    .frame(maxWidth: .infinity, minHeight: DetailsMetrics.notesHeight, alignment: .topLeading)
                    .contentShape(Rectangle())
                    .onTapGesture { editor.focusField(.notes, clearError: true) }
                }
                .scrollIndicators(.automatic)
                .background(PaperInk.surface)
            }
        }
        .frame(height: DetailsMetrics.notesHeight)
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(active ? PaperInk.background : .clear, in: RoundedRectangle(cornerRadius: 6))
        .padding(.horizontal, -8)
        .id(DetailsField.notes)
    }

    // MARK: Properties column

    private var properties: some View {
        VStack(alignment: .leading, spacing: 14) {
            group(L("When")) {
                pair(dateRow(.due), dateRow(.deadline))
            }
            rule
            group(L("Where")) {
                pair(
                    pickerRow(.project, kind: .project, icon: "tabler:folder", label: L("Project"),
                              value: editor.projectLabel, placeholder: L("No project")),
                    pickerRow(.section, kind: .section, icon: "tabler:layout-list", label: L("Section"),
                              value: editor.sectionLabel, placeholder: L("No section"))
                )
            }
            rule
            group(L("Who")) {
                pair(personRow, priorityRow)
            }
        }
    }

    private var rule: some View {
        Rectangle().fill(PaperInk.border).frame(height: 1).padding(.horizontal, 8)
    }

    private func group<Rows: View>(_ heading: String, @ViewBuilder rows: () -> Rows) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(heading.uppercased())
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
                .padding(.horizontal, 8)
            rows()
        }
    }

    private func pair(_ left: some View, _ right: some View) -> some View {
        HStack(alignment: .top, spacing: 4) {
            left.frame(maxWidth: .infinity, alignment: .leading)
            right.frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    /// A date row: the text edited in place, and an arrow toggling the grid.
    private func dateRow(_ field: DetailsField) -> some View {
        let open = editor.calendar == field
        let active = editor.focus == field
        let target: DetailsFocusTarget = field == .due ? .due : .deadline
        return DetailsPropertyLine(
            icon: field == .due ? "tabler:calendar" : "tabler:flag",
            label: field == .due ? L("Due") : L("Hard due"),
            ring: false,
            wash: active || open ? PaperInk.selected : nil
        ) {
            HStack(spacing: 8) {
                TextField("", text: binding(field),
                          prompt: Text(field == .due ? L("due…") : L("hard due…")).foregroundStyle(PaperInk.muted))
                    .textFieldStyle(.plain)
                    .font(TallyType.sans(12.5))
                    .focused(focused, equals: target)
                Text(open ? "▴" : "▾")
                    .foregroundStyle(PaperInk.muted)
                    .contentShape(Rectangle())
                    .onTapGesture { editor.openCalendar(field, toggle: true) }
            }
        }
        .modifier(OptionalHelp(text: editor.dateHelp(field)))
        .contentShape(Rectangle())
        .onTapGesture {} // a click on the row keeps its calendar open
        .id(field)
        .anchorPreference(key: DetailsAnchorKey.self, value: .bounds) { [field: $0] }
    }

    private func pickerRow(_ field: DetailsField, kind: DetailsPickerKind, icon: String, label: String,
                           value: String?, placeholder: String) -> some View {
        let open = editor.picker?.kind == kind
        return DetailsPropertyLine(icon: icon, label: label, ring: editor.focus == field,
                                   wash: open ? PaperInk.selected : nil, hoverable: !open) {
            HStack(spacing: 8) {
                Text(value ?? placeholder)
                    .font(value == nil ? TallyType.sans(12.5).italic() : TallyType.sans(12.5))
                    .foregroundStyle(value == nil ? PaperInk.muted : PaperInk.text)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(open ? "▴" : "▾").foregroundStyle(PaperInk.muted)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { editor.openPicker(kind) }
        .id(field)
        .anchorPreference(key: DetailsAnchorKey.self, value: .bounds) { [field: $0] }
    }

    /// Opens the person picker for Inbox and Active work; read-only otherwise.
    @ViewBuilder private var personRow: some View {
        if editor.canDelegate {
            pickerRow(.person, kind: .person, icon: "tabler:user", label: L("Person"),
                      value: editor.assigneeLabel, placeholder: L("Delegate…"))
        } else {
            DetailsPropertyLine(icon: "tabler:user", label: L("Person"), ring: false, wash: nil, hoverable: false) {
                Text(editor.assigneeLabel ?? "—")
                    .font(TallyType.sans(12.5))
                    .foregroundStyle(PaperInk.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .id(DetailsField.person)
        }
    }

    private var priorityRow: some View {
        DetailsPropertyLine(icon: "tabler:flag", label: L("Priority"), ring: editor.focus == .priority,
                            wash: nil, hoverable: false) {
            HStack(spacing: 2) {
                ForEach(1...4, id: \.self) { level in
                    DetailsPriorityChip(level: level, active: editor.priority == level) {
                        // Chips don't stop the modal's click, so an open
                        // picker closes too.
                        editor.dismissPopovers()
                        editor.setPriority(level)
                    }
                }
            }
            // The chips carry their own padding; pull the first dot back
            // under the label's icon.
            .padding(.leading, -5)
        }
        .id(DetailsField.priority)
    }

    // MARK: Footer

    /// The footer's key hint: how to work a focused drop-down, else how to
    /// save and close.
    private var footerHint: String {
        if editor.picker != nil { return "\(L("↑↓ move")) · \(L("↵ select"))" }
        if editor.focus.pickerKind != nil { return L("space or ↓ to choose · type to filter") }
        return L("esc done · ⌘Z undo")
    }

    private var footer: some View {
        HStack(spacing: 8) {
            Text(footerHint)
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.muted)
                .lineLimit(1)
            Spacer(minLength: 8)
        }
        .padding(.leading, compact ? 18 : 28)
        .padding(.trailing, 18)
        .padding(.vertical, 12)
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
    }
}

/// A tooltip only when there is text for it.
private struct OptionalHelp: ViewModifier {
    let text: String?

    @ViewBuilder
    func body(content: Content) -> some View {
        if let text { content.help(text) } else { content }
    }
}

/// The selection colour in the Details text fields: the accent at 28 %, not
/// the system blue, so a select-all reads as part of the paper.
enum DetailsSelection {
    /// 25-30 %: dark text and the accent wash keep 4.5:1 in both appearances
    /// (`SelectionContrastTests`).
    static let alpha: Double = 0.28

    static var background: NSColor { NSColor(PaperInk.accent).withAlphaComponent(alpha) }

    @MainActor
    static func apply(to text: NSTextView) {
        text.selectedTextAttributes = [.backgroundColor: background]
    }
}
