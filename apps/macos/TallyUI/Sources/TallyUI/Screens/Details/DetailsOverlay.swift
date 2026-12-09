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
                            cardMaxHeight: proxy.size.height * DetailsMetrics.cardHeightFraction,
                            windowRef: windowRef, reassertFocus: reassertFocus)
                    .frame(width: min(wide ? 800 : 560, proxy.size.width * 0.95))
                    .frame(maxHeight: proxy.size.height * DetailsMetrics.cardHeightFraction)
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
            // Weak: the editor's closures above hold `windowRef`, so a
            // strong editor here would keep both alive after the modal closes.
            windowRef.onClickInFocusedText = { [weak editor] in
                guard let editor else { return }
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
        let open: DetailsField? = editor.calendar ?? editor.picker?.kind.field
        if let field = open, let anchor = anchors[field] {
            let rect = proxy[anchor]
            let width = DetailsMetrics.popoverWidth
            // The right half of a pair opens leftwards (`PopoverEdge::Right`).
            let opensLeft = field == .deadline || field == .section || field == .block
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
    /// A long title wraps to three lines, idle or edited, instead of
    /// truncating; beyond that a tooltip carries the whole title.
    static let titleLineLimit = 3
    /// The scroll anchor of the inline error under the fields.
    static let errorAnchor = "details-error"
    static let popoverWidth: CGFloat = 250
    /// The most the notes show: nine lines of 13.5 pt.
    static let maxNotesHeight: CGFloat = 9 * 19
    /// The least: four lines, so a short window still shows the notes.
    static let minNotesHeight: CGFloat = 4 * 19
    /// The card may fill this much of the window's height.
    static let cardHeightFraction: CGFloat = 0.95
    /// A first guess at the card's chrome (everything but the notes), used
    /// until the card has measured itself.
    static let estimatedChrome: CGFloat = 418
    /// The three group headings, before they have been measured.
    static let estimatedHeadings: CGFloat = 54
    /// The least the notes show when even the headings are hidden: two lines.
    static let tightNotesHeight: CGFloat = 2 * 19

    /// The notes' height, and whether the group headings hide, from what the
    /// card measured. `chrome` is everything that is not the notes (padding,
    /// breadcrumb, the title at its real line count, the property rows, the
    /// pinned error, the footer) as drawn now; `headings` is the three group
    /// headings' height. Nine lines when there is room, down to four; if
    /// four do not fit, the headings (WHEN, WHERE, WHO: the rows carry their
    /// own labels) hide and the notes may fall to two lines.
    static func notesLayout(cardMax: CGFloat, chrome: CGFloat, headings: CGFloat, tight: Bool) -> (notes: CGFloat, tight: Bool) {
        let loose = chrome + (tight ? headings : 0)
        if cardMax - loose >= minNotesHeight {
            return (min(maxNotesHeight, cardMax - loose), false)
        }
        return (max(tightNotesHeight, min(maxNotesHeight, cardMax - (loose - headings))), true)
    }
    /// The date fields' placeholder text. A TextField's own prompt ignores
    /// its style and draws at about 1.8:1, so the row draws this itself.
    static let placeholderInk = PaperInk.muted
}

/// What the card measures of itself in one layout pass. Fields a reader does
/// not set stay 0; `headings` sums, the rest take the one that was set.
struct DetailsMeasure: Equatable {
    var content: CGFloat = 0
    var viewport: CGFloat = 0
    var notes: CGFloat = 0
    var below: CGFloat = 0
    var headings: CGFloat = 0
}

struct DetailsMeasureKey: PreferenceKey {
    static let defaultValue = DetailsMeasure()
    static func reduce(value: inout DetailsMeasure, nextValue: () -> DetailsMeasure) {
        let next = nextValue()
        if next.content > 0 { value.content = next.content }
        if next.viewport > 0 { value.viewport = next.viewport }
        if next.notes > 0 { value.notes = next.notes }
        if next.below > 0 { value.below = next.below }
        value.headings += next.headings
    }
}

/// What the last Details card measured of itself; read by the layout test.
@MainActor
final class DetailsLayoutProbe {
    static let shared = DetailsLayoutProbe()
    var content: CGFloat = 0
    var viewport: CGFloat = 0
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
    let cardMaxHeight: CGFloat
    let windowRef: DetailsWindowRef
    let reassertFocus: () -> Void
    @Environment(\.colorScheme) private var scheme
    // What the card measured of itself, to size the notes (see
    // `DetailsMetrics.notesLayout`).
    @State private var contentHeight: CGFloat?
    @State private var notesBoxMeasured: CGFloat = 0
    @State private var belowHeight: CGFloat?
    @State private var headingsHeight = DetailsMetrics.estimatedHeadings

    private var chrome: CGFloat {
        guard let contentHeight, let belowHeight else { return DetailsMetrics.estimatedChrome }
        return contentHeight - notesBoxMeasured + belowHeight
    }

    private var layout: (notes: CGFloat, tight: Bool) {
        if wide { return (DetailsMetrics.maxNotesHeight, false) }
        return DetailsMetrics.notesLayout(cardMax: cardMaxHeight, chrome: chrome, headings: headingsHeight, tight: tightHeadings)
    }

    @State private var tightHeadings = false
    private var notesBoxHeight: CGFloat { layout.notes }
    /// The rendered notes' full height, to tell when they overflow their box.
    @State private var notesContentHeight: CGFloat = 0

    var body: some View {
        VStack(spacing: 0) {
            ScrollViewReader { scroller in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        columns
                    }
                    .padding(.horizontal, compact ? 18 : 28)
                    .padding(.top, 20)
                    .padding(.bottom, 12)
                    .background(GeometryReader { geo in
                        Color.clear.preference(key: DetailsMeasureKey.self, value: .init(content: geo.size.height))
                    })
                }
                .background(GeometryReader { geo in
                    Color.clear.preference(key: DetailsMeasureKey.self, value: .init(viewport: geo.size.height))
                })
                .scrollBounceBehavior(.basedOnSize)
                // When the body is taller than the card, the scroller shows.
                .scrollIndicators(.visible)
                // Keep the keyboard's row in view when the body scrolls.
                .onChange(of: editor.focus) { _, field in
                    withAnimation(.easeOut(duration: 0.12)) { scroller.scrollTo(field) }
                }
            }
            VStack(spacing: 0) {
                errorBanner
                footer
            }
            .background(GeometryReader { geo in
                Color.clear.preference(key: DetailsMeasureKey.self, value: .init(below: geo.size.height))
            })
        }
        .onChange(of: layout.tight) { _, new in tightHeadings = new }
        // One preference carries every measurement of a layout pass, so they
        // arrive together (separate callbacks would see mixed passes).
        .onPreferenceChange(DetailsMeasureKey.self) { m in
            if m.content > 0, m.notes > 0, m.below > 0 {
                contentHeight = m.content
                notesBoxMeasured = m.notes
                belowHeight = m.below
            }
            if m.headings > 0 { headingsHeight = m.headings }
            DetailsLayoutProbe.shared.content = m.content
            DetailsLayoutProbe.shared.viewport = m.viewport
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

    /// The error, pinned between the body and the footer so scrolling never
    /// hides it. The field it is about carries a ⚠ mark and a danger outline.
    @ViewBuilder private var errorBanner: some View {
        if let error = editor.error {
            Text(error)
                .font(TallyType.sans(12))
                .foregroundStyle(PaperInk.danger)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 8)
                .padding(.vertical, 5)
                .background(PaperInk.dangerBackground, in: RoundedRectangle(cornerRadius: 4))
                .padding(.horizontal, compact ? 18 : 28)
                .padding(.bottom, 10)
                .accessibilityAddTraits(.isStaticText)
        }
    }

    @ViewBuilder private var columns: some View {
        if wide {
            HStack(alignment: .top, spacing: 32) {
                document.frame(maxWidth: .infinity, alignment: .leading)
                properties.frame(width: 270).padding(.top, 30)
            }
        } else {
            VStack(alignment: .leading, spacing: 14) {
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
                // Done and Dropped read muted while editing too (T-20).
                .foregroundStyle(editor.titleIsMuted ? PaperInk.muted : PaperInk.text)
                .focused(focused, equals: .title)
                .opacity(active ? 1 : 0)
                .allowsHitTesting(active)
            if !active {
                let spans = editor.titleSpans
                Group {
                    if spans.isEmpty {
                        Text(L("Task title")).font(TallyType.serif(26)).foregroundStyle(PaperInk.muted)
                    } else {
                        Text(DetailsInline.attributed(spans, look: DetailsTextLook(family: PaperInk.serif, size: 26,
                                                                                          color: editor.titleIsMuted ? PaperInk.muted : PaperInk.text)))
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
            Rectangle()
                .fill(editor.errorField == .title ? PaperInk.danger : active ? PaperInk.accent : .clear)
                .frame(height: editor.errorField == .title ? 2 : 1)
        }
        .modifier(OptionalHelp(text: editor.title.isEmpty ? nil : editor.title))
        .id(DetailsField.title)
    }

    /// The notes: plain paper with a faint wash while edited; rendered
    /// markdown otherwise.
    @ViewBuilder private var notesField: some View {
        let active = editor.focus == .notes
        ZStack(alignment: .topLeading) {
            // Kept in the hierarchy for the same reason as the title field.
            TextEditor(text: binding(.notes))
                .font(TallyType.sans(13))
                .scrollContentBackground(.hidden)
                .focused(focused, equals: .notes)
                .padding(.horizontal, -5) // TextEditor insets its text 5 pt
                .opacity(active ? 1 : 0)
                .allowsHitTesting(active)
            if active {
                if editor.notes.isEmpty {
                    Text(L("Add notes…"))
                        .font(TallyType.sans(13))
                        .foregroundStyle(PaperInk.muted)
                        .allowsHitTesting(false)
                }
            } else {
                ScrollView {
                    Group {
                        if editor.notes.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                            Text(L("Add notes…"))
                                .font(TallyType.sans(13))
                                .foregroundStyle(PaperInk.muted)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        } else {
                            DetailsNotesView(blocks: editor.noteBlocks)
                        }
                    }
                    .frame(maxWidth: .infinity, minHeight: notesBoxHeight, alignment: .topLeading)
                    .contentShape(Rectangle())
                    .onTapGesture { editor.focusField(.notes, clearError: true) }
                    .background(GeometryReader { geo in
                        Color.clear.onAppear { notesContentHeight = geo.size.height }
                            .onChange(of: geo.size.height) { _, new in notesContentHeight = new }
                    })
                }
                .scrollIndicators(.automatic)
                .background(PaperInk.surface)
                // More notes than the box shows: fade the last line out, so a
                // cut-off line reads as "there is more", not as the end.
                .overlay(alignment: .bottom) {
                    if notesContentHeight > notesBoxHeight + 1 {
                        LinearGradient(colors: [PaperInk.surface.opacity(0), PaperInk.surface], startPoint: .top, endPoint: .bottom)
                            .frame(height: 22)
                            .allowsHitTesting(false)
                    }
                }
            }
        }
        .frame(height: notesBoxHeight)
        .background(GeometryReader { geo in
            Color.clear.preference(key: DetailsMeasureKey.self, value: .init(notes: geo.size.height))
        })
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(active ? PaperInk.background.opacity(0.5) : .clear, in: RoundedRectangle(cornerRadius: 6))
        .padding(.horizontal, -8)
        .id(DetailsField.notes)
    }

    // MARK: Properties column

    private var properties: some View {
        VStack(alignment: .leading, spacing: 8) {
            group(L("When")) {
                pair(dateRow(.due), dateRow(.deadline))
                repeatRows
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
            // Hidden when the card is short: the rows carry their own labels.
            if !tightHeadings {
                Text(heading.uppercased())
                    .font(TallyType.label)
                    .foregroundStyle(PaperInk.muted)
                    .padding(.horizontal, 8)
                    .background(GeometryReader { geo in
                        Color.clear.preference(key: DetailsMeasureKey.self, value: .init(headings: geo.size.height + 4))
                    })
            }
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
            wash: active || open ? PaperInk.selected : nil,
            invalid: editor.errorField == field
        ) {
            HStack(spacing: 8) {
                TextField("", text: binding(field))
                    .textFieldStyle(.plain)
                    .font(TallyType.sans(13))
                    .focused(focused, equals: target)
                    .overlay(alignment: .leading) {
                        if editor.text(field).isEmpty {
                            Text(field == .due ? L("due…") : L("hard due…"))
                                .font(TallyType.sans(13))
                                .foregroundStyle(DetailsMetrics.placeholderInk)
                                .allowsHitTesting(false)
                        }
                    }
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

    /// Repeat, typed like a date, with what it understood on the line
    /// under it; Block beside it once Repeat holds a rule.
    @ViewBuilder private var repeatRows: some View {
        if editor.blockVisible {
            pair(repeatRow, pickerRow(.block, kind: .block, icon: "tabler:clock", label: editor.repeatLabels.block,
                                      value: editor.blockLabel, placeholder: editor.repeatLabels.noBlock))
        } else {
            repeatRow
        }
        if !editor.repeatPreview.text.isEmpty {
            DetailsRepeatLine(preview: editor.repeatPreview)
                .padding(.horizontal, 8)
        }
    }

    private var repeatRow: some View {
        let active = editor.focus == .repeat
        return DetailsPropertyLine(
            icon: "tabler:" + TaskRowCell.repeatIcon,
            label: editor.repeatLabels.repeat,
            ring: false,
            wash: active ? PaperInk.selected : nil,
            invalid: editor.errorField == .repeat || !editor.repeatPreview.ok
        ) {
            TextField("", text: binding(.repeat))
                .textFieldStyle(.plain)
                .font(TallyType.sans(13))
                .focused(focused, equals: .repeat)
        }
        .id(DetailsField.repeat)
    }

    private func pickerRow(_ field: DetailsField, kind: DetailsPickerKind, icon: String, label: String,
                           value: String?, placeholder: String) -> some View {
        let open = editor.picker?.kind == kind
        return DetailsPropertyLine(icon: icon, label: label, ring: editor.focus == field,
                                   wash: open ? PaperInk.selected : nil, hoverable: !open) {
            HStack(spacing: 8) {
                Text(value ?? placeholder)
                    .font(value == nil ? TallyType.sans(13).italic() : TallyType.sans(13))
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
                    .font(TallyType.sans(13))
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

    private var footer: some View {
        KeyFooter(hints: editor.footerHints)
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
