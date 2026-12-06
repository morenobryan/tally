// The sidebar, ported from the original Rust sidebar: the wordmark in
// the 36 pt title strip beside the traffic lights, the fixed rows (Today,
// Inbox, All, Day, Focus, Waiting, each with its ⌘ digit), a hairline, one
// "Projects" heading with the sort toggle, folders and projects, then the
// management actions. Project and Inbox rows accept dragged tasks.

import SwiftUI

/// Height of every sidebar row (`ROW_HEIGHT`).
private let rowHeight: CGFloat = 30
/// Extra indent per tree level (`INDENT`).
private let indent: CGFloat = 14
/// The fixed slot every row's glyph (icon, colour dot or nothing) sits in.
private let glyphSlot: CGFloat = 14
/// Room for "⌘1" at 11 pt, right-aligned at the end of a fixed row.
private let digitSlot: CGFloat = 24
/// Opacity of everything that is not a drop target while a task drags.
private let dragFade: Double = 0.35

struct SidebarView: View {
    let model: ShellModel
    let width: CGFloat
    /// True while a task drags anywhere in the window.
    let dragging: Bool
    /// Reports whether any row is the current drop target.
    let onTargetChange: (Bool) -> Void
    let projectMenu: ((String) -> AnyView)?
    let folderMenu: ((String) -> AnyView)?

    var body: some View {
        let snapshot = model.snapshot
        let items = snapshot.sidebar
        let fixed = items.prefix(while: { $0.kind.isFixed }).count
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) {
                wordmark
                ForEach(Self.fixedRows(items), id: \.entry) { row in
                    fixedRow(row, snapshot: snapshot)
                }
                ForEach(Array(items.enumerated().dropFirst(fixed)), id: \.offset) { index, item in
                    if index == fixed {
                        Rectangle()
                            .fill(PaperInk.border)
                            .frame(height: 1)
                            .padding(.horizontal, 16)
                            .padding(.top, 8)
                            .padding(.bottom, 2)
                            .opacity(dragging ? dragFade : 1)
                    }
                    if item.kind == .heading {
                        if index == fixed {
                            SidebarHeading(label: item.label, sort: snapshot.sidebarSort) {
                                model.backend.setSidebarSort(snapshot.sidebarSort == .manual ? .needsAttention : .manual)
                            }
                            .opacity(dragging ? dragFade : 1)
                        } else {
                            SidebarGroupLabel(label: item.label).opacity(dragging ? dragFade : 1)
                        }
                    } else {
                        SidebarRow(
                            item: item,
                            active: Self.isActive(item.kind, snapshot: snapshot),
                            dragging: dragging,
                            choose: { model.backend.chooseSidebar(item.kind) },
                            drop: { taskID, target in
                                model.backend.dropTask(taskID, on: target)
                                model.endTaskDrag()
                            },
                            onTargetChange: onTargetChange,
                            projectMenu: projectMenu,
                            folderMenu: folderMenu
                        )
                    }
                }
                actions.opacity(dragging ? dragFade : 1)
            }
            .padding(.bottom, 12)
        }
        .frame(width: width)
        .frame(maxHeight: .infinity)
        .background {
            ZStack {
                PaperInk.panel
                // `theme.panel.blend(rgba(0x00_00_00_66))` while dragging.
                if dragging { Color.black.opacity(0.4) }
            }
        }
        .overlay(alignment: .trailing) {
            Rectangle().fill(PaperInk.border).frame(width: 1)
        }
        // `sidebar_shadow`: a soft shadow to the right and a fine highlight on the left.
        .shadow(color: TallyShadow.sidebar, radius: 2.5, x: 2, y: 0)
        .overlay(alignment: .leading) {
            Rectangle().fill(TallyShadow.sidebarHighlight).frame(width: 1)
        }
    }

    /// One fixed row: a view-model row (Today, Inbox, All, Waiting) or a screen
    /// the shell adds itself (Day, Focus), with its ⌘ digit.
    struct FixedRow: Equatable {
        enum Entry: Hashable {
            case item(SidebarKind)
            case mode(AppMode)
        }

        var entry: Entry
        var title: String
        var digit: String?
        /// The view-model row behind an `.item` entry.
        var item: SidebarItem?
    }

    /// The fixed rows in display order: Today ⌘1, Inbox, All, Day ⌘2, Focus ⌘3,
    /// Waiting ⌘4. ⌘1 opens the list, so its digit sits on Today, the list's
    /// default filter. Rows the view model did not send are left out.
    static func fixedRows(_ items: [SidebarItem]) -> [FixedRow] {
        func item(_ kind: SidebarKind, digit: String? = nil) -> FixedRow? {
            items.first { $0.kind == kind }.map {
                FixedRow(entry: .item(kind), title: $0.label, digit: digit, item: $0)
            }
        }
        func mode(_ mode: AppMode, _ title: String, digit: String) -> FixedRow {
            FixedRow(entry: .mode(mode), title: title, digit: digit, item: nil)
        }
        return [
            item(.today, digit: "⌘1"),
            item(.inbox),
            item(.all),
            mode(.day, L("Day"), digit: "⌘2"),
            mode(.focus, L("Focus"), digit: "⌘3"),
            item(.waiting, digit: "⌘4"),
        ].compactMap { $0 }
    }

    /// What a click on a fixed row does: the Waiting row and the screen rows
    /// switch screens; the other rows choose a list filter.
    static func activate(_ entry: FixedRow.Entry, on backend: any ShellBackend) {
        switch entry {
        case let .mode(mode): backend.showMode(mode)
        case .item(.waiting): backend.showMode(.waiting)
        case let .item(kind): backend.chooseSidebar(kind)
        }
    }

    /// Shorthand for the Waiting row, which opens its screen.
    static func activate(_ kind: SidebarKind, on backend: any ShellBackend) {
        activate(.item(kind), on: backend)
    }

    @ViewBuilder
    private func fixedRow(_ row: FixedRow, snapshot: ShellSnapshot) -> some View {
        switch row.entry {
        case let .mode(mode):
            ModeRow(
                title: row.title,
                icon: mode == .day ? "tabler:calendar" : "tabler:focus-2",
                digit: row.digit,
                active: snapshot.mode == mode
            ) { Self.activate(row.entry, on: model.backend) }
            .opacity(dragging ? dragFade : 1)
        case let .item(kind):
            if let item = row.item {
                SidebarRow(
                    item: item,
                    digit: row.digit,
                    active: Self.isActive(kind, snapshot: snapshot),
                    dragging: dragging,
                    choose: { Self.activate(row.entry, on: model.backend) },
                    drop: { taskID, target in
                        model.backend.dropTask(taskID, on: target)
                        model.endTaskDrag()
                    },
                    onTargetChange: onTargetChange,
                    projectMenu: projectMenu,
                    folderMenu: folderMenu
                )
            }
        }
    }

    /// The row is active in List mode when its filter is the list's, and the
    /// Waiting row is active on the Waiting screen.
    static func isActive(_ kind: SidebarKind, snapshot: ShellSnapshot) -> Bool {
        (snapshot.mode == .list && kind.filter == snapshot.viewFilter)
            || (snapshot.mode == .waiting && kind == .waiting)
    }

    private var wordmark: some View {
        // Not translated: the product name.
        Text(verbatim: "Tally")
            .font(TallyType.serif(14, weight: .semibold))
            .foregroundStyle(PaperInk.text)
            .frame(height: 12)
            .padding(.leading, 88)
            .padding(.top, 18)
            .frame(maxWidth: .infinity, minHeight: PaperInk.titleStrip, maxHeight: PaperInk.titleStrip, alignment: .topLeading)
            .opacity(dragging ? dragFade : 1)
            .accessibilityHidden(true)
    }

    private var actions: some View {
        HStack(spacing: 2) {
            SidebarAction(label: L("+ Project")) { model.backend.openManagement(.projects) }
            SidebarAction(label: L("+ Folder")) { model.backend.openManagement(.folders) }
            Spacer(minLength: 0)
            // People opens management; it is a destination, not a create action.
            SidebarAction(label: L("People"), icon: "tabler:users") { model.backend.openManagement(.people) }
        }
        .padding(.horizontal, 8)
        .padding(.top, 14)
    }
}

// MARK: - Rows

/// The rounded, inset wash every row shares: selected when active, hover and
/// pressed otherwise.
private struct RowWash: ButtonStyle {
    let active: Bool
    var dropBackground: Color?
    var dropBorder: Color?
    @State private var hovered = false

    func makeBody(configuration: Configuration) -> some View {
        let fill: Color = if active {
            PaperInk.selected
        } else if let dropBackground {
            dropBackground
        } else if configuration.isPressed {
            PaperInk.pressed
        } else if hovered {
            PaperInk.hover
        } else {
            .clear
        }
        configuration.label
            .frame(height: rowHeight)
            .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(fill))
            .overlay {
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(dropBorder ?? .clear, lineWidth: 1)
            }
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .padding(.horizontal, PaperInk.rowInset)
    }
}

/// The 2×14 accent bar at a row's leading edge.
private struct ActiveBar: View {
    let active: Bool
    var body: some View {
        Capsule().fill(active ? PaperInk.accent : .clear).frame(width: 2, height: 14)
    }
}

/// A fixed row that opens a screen rather than a list filter (Day, Focus).
private struct ModeRow: View {
    let title: String
    let icon: String
    let digit: String?
    let active: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                HStack(spacing: 7) {
                    ActiveBar(active: active)
                    TallyIcon(icon, size: 14, color: active ? PaperInk.selectedText : PaperInk.muted)
                        .frame(width: glyphSlot, height: glyphSlot)
                    Text(title)
                        .font(TallyType.sans(13, weight: active ? .medium : .regular))
                        .foregroundStyle(active ? PaperInk.selectedText : PaperInk.text)
                }
                Spacer(minLength: 0)
                DigitSlot(digit: digit, active: active)
            }
            .padding(.leading, 8)
            .padding(.trailing, 10)
        }
        .buttonStyle(RowWash(active: active))
        .help(digit.map { title + "  " + $0 } ?? title)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// The right-aligned ⌘ digit of a fixed row, in a slot of its own so the counts
/// above and below line up whether or not a row has one.
private struct DigitSlot: View {
    let digit: String?
    let active: Bool

    var body: some View {
        Text(verbatim: digit ?? "")
            .font(TallyType.sans(11))
            .foregroundStyle(active ? PaperInk.selectedText : PaperInk.muted)
            .frame(width: digitSlot, alignment: .trailing)
            .accessibilityHidden(true)
    }
}

/// The one heading above the project tree, with the sort toggle at its end.
private struct SidebarHeading: View {
    let label: String
    let sort: SidebarSort
    let toggle: () -> Void
    @State private var hovered = false

    var body: some View {
        let attention = sort == .needsAttention
        HStack(spacing: 6) {
            Text(SidebarHeadingStyle.text(label))
                .font(SidebarHeadingStyle.font)
                .foregroundStyle(PaperInk.muted)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            Button(action: toggle) {
                TallyIcon("tabler:arrows-sort", size: 14, color: attention ? PaperInk.selectedText : (hovered ? PaperInk.text : PaperInk.muted))
                    .frame(width: 22, height: 20)
                    // On: a filled pill, a shape cue as well as a colour one.
                    // The 1 pt muted ring is 4.6:1 (light) and 6.1:1 (dark) on the panel.
                    .background(Capsule().fill(attention ? PaperInk.selected : .clear))
                    .overlay(Capsule().strokeBorder(attention ? PaperInk.muted : .clear, lineWidth: 1))
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .onHover { hovered = $0 }
            .help(SidebarSortText.help(for: sort))
            .accessibilityLabel(SidebarSortText.help(for: sort))
            .accessibilityAddTraits(attention ? .isSelected : [])
        }
        .padding(.leading, 18)
        .padding(.trailing, 12)
        .padding(.top, 12)
        .padding(.bottom, 3)
    }
}

/// "Ungrouped": the label over projects that sit in no folder. It is drawn
/// exactly like the "Projects" heading above the tree.
private struct SidebarGroupLabel: View {
    let label: String

    var body: some View {
        Text(SidebarHeadingStyle.text(label))
            .font(SidebarHeadingStyle.font)
            .foregroundStyle(PaperInk.muted)
            .padding(.leading, 18)
            .padding(.trailing, 12)
            .padding(.top, 12)
            .padding(.bottom, 3)
            .accessibilityAddTraits(.isHeader)
    }
}

/// One style for every sidebar heading ("Projects", "Ungrouped"): the
/// uppercase 11 pt semibold label.
enum SidebarHeadingStyle {
    static let size = TallyType.captionSize
    static var font: Font { TallyType.sans(size, weight: .semibold) }
    static func text(_ label: String) -> String { label.uppercased() }
}

/// The sort toggle's words: what pressing it does next, named by the state it
/// is in.
enum SidebarSortText {
    static func help(for sort: SidebarSort) -> String {
        sort == .manual ? L("Sort by needs attention") : L("Sort manually")
    }
}

private struct SidebarRow: View {
    let item: SidebarItem
    /// The ⌘ digit of a fixed row.
    var digit: String?
    let active: Bool
    let dragging: Bool
    let choose: () -> Void
    let drop: (String, DropTarget) -> Void
    let onTargetChange: (Bool) -> Void
    let projectMenu: ((String) -> AnyView)?
    let folderMenu: ((String) -> AnyView)?

    @State private var targeted = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let target = item.kind.dropTarget
        let button = Button(action: choose) { content }
            .buttonStyle(RowWash(
                active: active || (dragging && targeted),
                dropBackground: dragging && target != nil ? (active ? PaperInk.selected : PaperInk.panel) : nil,
                dropBorder: dragging && target != nil ? (targeted ? PaperInk.accent : PaperInk.border) : nil
            ))
            .opacity(dragging && target == nil ? dragFade : 1)
            .accessibilityAddTraits(active ? .isSelected : [])
        if let target {
            withMenu(button.dropDestination(for: TaskDragItem.self) { items, _ in
                guard let first = items.first else { return false }
                drop(first.taskID, target)
                return true
            } isTargeted: { now in
                targeted = now
                onTargetChange(now)
            })
        } else {
            withMenu(button)
        }
    }

    @ViewBuilder
    private func withMenu(_ view: some View) -> some View {
        if case let .project(id) = item.kind, let projectMenu {
            view.contextMenu { projectMenu(id) }
        } else if case let .folder(id) = item.kind, let folderMenu {
            view.contextMenu { folderMenu(id) }
        } else {
            view
        }
    }

    private var isFolder: Bool { if case .folder = item.kind { true } else { false } }

    private var isFixed: Bool { item.kind.isFixed }

    private var content: some View {
        let glyph = active ? PaperInk.selectedText : PaperInk.muted
        let colour = Color(hexString: item.color)
        return HStack(spacing: 8) {
            HStack(spacing: 7) {
                ActiveBar(active: active)
                if isFolder {
                    // A Tabler chevron that turns down when the folder opens.
                    TallyIcon("tabler:chevron-right", size: 13, color: glyph)
                        .rotationEffect(.degrees(item.collapsed ? 0 : 90))
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: item.collapsed)
                }
                // A fixed 14 pt glyph slot: an icon, a colour dot or nothing,
                // so every label starts at the same edge.
                ZStack {
                    if let icon = item.icon {
                        TallyIcon(icon, size: 14, color: colour ?? glyph)
                    } else if let colour {
                        Circle().fill(colour).frame(width: 6, height: 6)
                    }
                }
                .frame(width: glyphSlot, height: glyphSlot)
                Text(item.label)
                    // One size for every row. Projects stay in the regular weight,
                    // like folders (user request, fa10826; GPUI had them
                    // semibold); the active row goes medium so the eye lands on it.
                    .font(TallyType.sans(13, weight: active ? .medium : .regular))
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.text)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .layoutPriority(1)
            }
            Spacer(minLength: 0)
            HStack(spacing: 4) {
                if item.due > 0 {
                    Text(LF("{} due", String(item.due)))
                        .font(TallyType.sans(TallyType.captionSize, weight: .medium))
                        .foregroundStyle(SidebarRowText.dueInk)
                }
                // Overdue is text as well as colour: only above zero, never
                // colour alone. Waiting lives in the tooltip and the label.
                // Compact: an alert glyph and the number (shape plus colour);
                // "N overdue" is in the tooltip and the accessibility label.
                if item.overdue > 0 {
                    HStack(spacing: 2) {
                        TallyIcon("tabler:alert-circle", size: 11, color: PaperInk.danger)
                        Text(verbatim: String(item.overdue))
                            .font(TallyType.sans(11))
                            .monospacedDigit()
                            .foregroundStyle(PaperInk.danger)
                    }
                }
                // Zero says nothing: hidden, in a slot so the column stays aligned.
                Text(verbatim: SidebarRowText.countLabel(item) ?? "")
                    .font(TallyType.sans(11))
                    .monospacedDigit()
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.muted)
                    .frame(minWidth: SidebarRowText.countSlot, alignment: .trailing)
            }
            .fixedSize()
            if isFixed { DigitSlot(digit: digit, active: active) }
        }
        .padding(.leading, 8 + CGFloat(item.depth) * indent)
        .padding(.trailing, 10)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(item.kind.isProject ? SidebarRowText.accessibilityLabel(item) : (isFolder ? SidebarRowText.folderLabel(item) : item.label))
        .help(SidebarRowText.tooltip(item, digit: digit))
    }
}

/// The words a sidebar row speaks and shows on hover.
enum SidebarRowText {
    /// "2 due" is a chase, not a failure: the text colour. Danger is the overdue glyph's.
    static let dueInk = PaperInk.text

    /// Room for a two-digit count at 11 pt, right-aligned (a third digit widens
    /// it), so counts line up whether or not a row shows one.
    static let countSlot: CGFloat = 16

    /// The open count, or nil at zero: an empty row does not need a "0".
    static func countLabel(_ item: SidebarItem) -> String? {
        item.count > 0 ? String(item.count) : nil
    }

    /// "3 overdue", only when above zero.
    static func overdue(_ item: SidebarItem) -> String? {
        item.overdue > 0 ? LF("{} overdue", String(item.overdue)) : nil
    }

    /// A project row in words: "Hiring, 5 open tasks, 2 overdue, 3 waiting".
    /// Overdue and waiting are named only when above zero.
    static func accessibilityLabel(_ item: SidebarItem) -> String {
        guard item.kind.isProject else { return item.label }
        var parts = [item.label, LN(Int(item.count), "{} open task", "{} open tasks")]
        if let overdue = overdue(item) { parts.append(overdue) }
        if item.waiting > 0 { parts.append(LF("{} waiting", String(item.waiting))) }
        return parts.joined(separator: ", ")
    }

    /// A collapsed folder carries its projects' overdue: "Life, 2 overdue".
    static func folderLabel(_ item: SidebarItem) -> String {
        overdue(item).map { item.label + ", " + $0 } ?? item.label
    }

    /// The hover text: the same as the spoken label for a project, the name and
    /// digit for a fixed row.
    static func tooltip(_ item: SidebarItem, digit: String? = nil) -> String {
        if item.kind.isProject { return accessibilityLabel(item) }
        if case .folder = item.kind { return folderLabel(item) }
        return digit.map { item.label + "  " + $0 } ?? item.label
    }
}

private struct SidebarAction: View {
    let label: String
    var icon: String?
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let colour = hovered ? PaperInk.text : PaperInk.muted
        Button(action: action) {
            HStack(spacing: 4) {
                if let icon { TallyIcon(icon, size: 12, color: colour) }
                Text(label)
                    .font(TallyType.caption)
                    .foregroundStyle(colour)
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        .buttonStyle(ActionWash(hovered: hovered))
        .onHover { hovered = $0 }
    }

    private struct ActionWash: ButtonStyle {
        let hovered: Bool
        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .padding(.horizontal, 6)
                .padding(.vertical, 3)
                .background(
                    RoundedRectangle(cornerRadius: 4, style: .continuous)
                        .fill(configuration.isPressed ? PaperInk.pressed : hovered ? PaperInk.hover : .clear)
                )
                .contentShape(Rectangle())
        }
    }
}
