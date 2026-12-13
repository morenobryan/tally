// The keyboard reference shown by "?" (on every screen) and ⌘/. Dispatch
// lives in the screens: a click on a row of the current screen's group (or
// Global) closes the sheet and sends that row's key (`KeyClick`), so the
// reference doubles as a menu of every action. The group for the screen you
// are on comes first (`groups(for:)`).

import SwiftUI

/// One group of shortcuts (`Group`).
public struct ShortcutGroup: Hashable, Sendable {
    /// Where the shortcuts apply, translated.
    public let scope: String
    /// Key label and action, in reading order.
    public let rows: [ShortcutRow]
}

public struct ShortcutRow: Hashable, Sendable {
    public let keys: String
    public let action: String
}

public enum ShortcutReference {
    /// The reference with the current screen's group first; the rest keep
    /// their order.
    /// The scope name of `mode`'s group.
    public static func scope(for mode: AppMode) -> String {
        switch mode {
        case .list: L("List")
        case .day: L("Day")
        case .triage: L("Triage")
        case .focus: L("Focus")
        case .waiting: L("Waiting")
        }
    }

    /// Whether a click on `group`'s rows can run them on `mode`'s screen:
    /// its own group and Global. Another screen's keys mean something else
    /// here, and Management's only work while its window is open.
    public static func isClickable(_ group: ShortcutGroup, on mode: AppMode) -> Bool {
        group.scope == scope(for: mode) || group.scope == L("Global")
    }

    public static func groups(for mode: AppMode) -> [ShortcutGroup] {
        let scope = scope(for: mode)
        let all = groups
        guard let current = all.first(where: { $0.scope == scope }) else { return all }
        return [current] + all.filter { $0.scope != scope }
    }

    /// The whole reference, translated, in default order.
    public static var groups: [ShortcutGroup] {
        func row(_ keys: String, _ action: String) -> ShortcutRow { ShortcutRow(keys: keys, action: action) }
        return [
            ShortcutGroup(scope: L("Global"), rows: [
                row("⌘1 ⌘2 ⌘3", L("today / inbox / all tasks")),
                row("⌘4", L("day plan")),
                row("⌘5", L("project focus")),
                row("⌘6", L("waiting")),
                row("⌥Space", L("capture anywhere")),
                row("⇧⌘N", L("capture window")),
                row("⌘Z", L("undo")),
                row("⇧⌘Z", L("redo")),
                row("⇧⌘B", L("back up vault")),
                row("? / ⌘/", L("this reference")),
            ]),
            ShortcutGroup(scope: L("List"), rows: [
                row("j / ↓", L("next task")),
                row("k / ↑", L("previous task")),
                row("↵", L("done")),
                row("space", L("start")),
                row("s", L("snooze")),
                row("x", L("drop")),
                row("d", L("delegate")),
                row("t / ⇧T", L("due / hard due date")),
                row("b", L("plan into a block")),
                row("1–4", L("priority")),
                row("+ / −", L("raise / lower WIP cap")),
                row("n", L("new task")),
                row("tab", L("triage")),
                row("⌘K", L("search")),
                row("esc", L("clear search")),
            ]),
            ShortcutGroup(scope: L("Day"), rows: [
                row("a", L("accept all")),
                row("↵", L("accept block")),
                row("[ ]", L("previous / next block")),
                row("+ / −", L("raise / lower WIP cap")),
                row("← →", L("previous / next day")),
                row("⌥← ⌥→", L("previous / next week")),
                row("j / k", L("move task")),
                row("u", L("unplan")),
                row("g", L("jump to today")),
                row("t", L("block kind")),
                row("e", L("edit block (times, kind)")),
                row("⌥↑ / ⌥↓", L("move block 15 min")),
                row("⇧⌥↑ / ⇧⌥↓", L("move block end 15 min")),
                row("c", L("commit")),
                row("n", L("new block")),
                row("d", L("delete block")),
                row("h", L("held lane")),
                row("p", L("not planned lane (↵ place)")),
                row("esc", L("list")),
            ]),
            ShortcutGroup(scope: L("Triage"), rows: [
                row("↵", L("keep")),
                row("x", L("drop")),
                row("s", L("snooze")),
                row("t / ⇧T", L("due / hard due date")),
                row("b", L("plan into a block")),
                row("1–4", L("priority")),
                row("p", L("project")),
                row("g", L("section")),
                row("d", L("delegate")),
                row("e", L("open details")),
                row("↑ / ↓", L("move")),
                row("esc", L("list")),
                row("tab", L("list")),
            ]),
            ShortcutGroup(scope: L("Focus"), rows: [
                row("j / k", L("move")),
                row("↵", L("open details")),
                row("d", L("open day")),
                row("p", L("project picker")),
                row("esc", L("list")),
            ]),
            ShortcutGroup(scope: L("Waiting"), rows: [
                row("j / k", L("move")),
                row("r", L("resume")),
                row("p", L("chase +2 working days")),
                row("⇧p", L("chase in 1 week")),
                row("↵", L("open details")),
                row("esc", L("list")),
            ]),
            ShortcutGroup(scope: L("Management"), rows: [
                row("⌃Tab / ⌃⇧Tab", L("next / previous tab")),
                row("↑ / ↓", L("select a row")),
                row("r", L("rename")),
                row("f", L("move to folder (projects)")),
                row("s", L("add section (projects)")),
                row("⌥↑ / ⌥↓", L("reorder (folders, sections)")),
                row("esc", L("close")),
            ]),
        ]
    }
}

/// The sheet over the window (`sheet`). Clicking anywhere closes it, "?" or
/// esc closes it, and every other key is swallowed while it is open.
struct ShortcutSheet: View {
    /// The screen underneath: its group is listed first.
    let mode: AppMode
    let close: () -> Void
    @FocusState private var focused: Bool
    @State private var contentHeight: CGFloat = 0
    @State private var viewportHeight: CGFloat = 0

    /// The gap kept between the panel and the window's edge.
    static let margin: CGFloat = 24
    /// A group's column width, the gap between columns, and the panel's inner
    /// padding: three columns (3 x 280 + 2 x 24 = 888) fit inside the 980 pt
    /// panel's 924 pt of content.
    static let columnWidth: CGFloat = 280
    static let columnGap: CGFloat = 24
    static let panelPadding: CGFloat = 28

    /// How many columns fit a panel of `width`, at least one.
    static func columnCount(forPanelWidth width: CGFloat) -> Int {
        let content = width - 2 * panelPadding
        return max(1, Int((content + columnGap) / (columnWidth + columnGap)))
    }

    /// The weight of a group in rows: its rows plus its heading and the gap.
    private static func weight(_ group: ShortcutGroup) -> Int { group.rows.count + 2 }

    /// Deals `groups` into `count` columns so the tallest column is as short
    /// as it can be (every assignment is tried; there are only a few groups),
    /// which is what lets the whole reference fit without scrolling. Ties keep
    /// the groups in reading order. The first group (the current screen's)
    /// leads the first column, and each column keeps the groups' order.
    static func columns(_ groups: [ShortcutGroup], count: Int) -> [[ShortcutGroup]] {
        let count = max(count, 1)
        guard count > 1, !groups.isEmpty else { return [groups] + [[ShortcutGroup]](repeating: [], count: count - 1) }
        // Beyond this many groups the search is too wide; deal to the shortest column.
        guard groups.count <= 10 else { return greedyColumns(groups, count: count) }
        var best: (max: Int, spread: Int, assignment: [Int])?
        var assignment = [Int](repeating: 0, count: groups.count)
        func search(_ index: Int) {
            if index == groups.count {
                var heights = [Int](repeating: 0, count: count)
                for (i, column) in assignment.enumerated() { heights[column] += weight(groups[i]) }
                let tallest = heights.max() ?? 0
                let spread = tallest - (heights.min() ?? 0)
                // Column 0 must hold the leading group.
                guard assignment[0] == 0 else { return }
                if best == nil || (tallest, spread) < (best!.max, best!.spread) {
                    best = (tallest, spread, assignment)
                }
                return
            }
            // Symmetry: a group may open at most the next unused column.
            let used = (assignment[..<index].max() ?? -1) + 1
            for column in 0..<min(count, used + 1) {
                assignment[index] = column
                search(index + 1)
            }
        }
        search(0)
        var columns = [[ShortcutGroup]](repeating: [], count: count)
        for (i, column) in (best?.assignment ?? assignment).enumerated() { columns[column].append(groups[i]) }
        return columns
    }

    private static func greedyColumns(_ groups: [ShortcutGroup], count: Int) -> [[ShortcutGroup]] {
        var columns = [[ShortcutGroup]](repeating: [], count: count)
        var heights = [Int](repeating: 0, count: count)
        for group in groups {
            let target = heights.indices.min { heights[$0] < heights[$1] } ?? 0
            columns[target].append(group)
            heights[target] += weight(group)
        }
        return columns
    }

    /// The panel's title row: fixed, so the room left for the columns is known.
    static let headerHeight: CGFloat = 34
    static let headerSpacing: CGFloat = 18

    /// The height the columns may take inside a panel of `panelHeight`.
    static func contentHeight(panelHeight: CGFloat) -> CGFloat {
        panelHeight - 2 * panelPadding - headerHeight - headerSpacing
    }

    /// The groups laid out in their columns.
    struct ColumnsView: View {
        let columns: [[ShortcutGroup]]
        /// The screen underneath, whose rows a click runs; nil draws them inert.
        var mode: AppMode?
        var close: () -> Void = {}

        var body: some View {
            HStack(alignment: .top, spacing: ShortcutSheet.columnGap) {
                ForEach(Array(columns.enumerated()), id: \.offset) { _, column in
                    VStack(alignment: .leading, spacing: 18) {
                        ForEach(Array(column.enumerated()), id: \.offset) { _, group in
                            GroupColumn(group: group,
                                        clickable: mode.map { ShortcutReference.isClickable(group, on: $0) } ?? false,
                                        close: close)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    /// The panel's width and tallest height in a window: the design size
    /// (980 x 680) when there is room, else the window less its margins and
    /// the title strip (the traffic lights live there), so
    /// the sheet never clips at the 760 x 560 minimum. The groups reflow into
    /// fewer columns and the list scrolls.
    static func panelSize(window: CGSize) -> CGSize {
        CGSize(width: min(980, window.width - 2 * margin),
               height: min(680, window.height - PaperInk.titleStrip - margin))
    }

    var body: some View {
        GeometryReader { proxy in
            ZStack {
                // rgba(0x00_00_00_aa)
                Color.black.opacity(Double(0xAA) / 255)
                panel(size: Self.panelSize(window: proxy.size))
                    // Below the title strip, centred in what is left.
                    .padding(.top, PaperInk.titleStrip - Self.margin)
            }
            .frame(width: proxy.size.width, height: proxy.size.height)
        }
        .contentShape(Rectangle())
        .onTapGesture(perform: close)
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .onAppear { focused = true }
        .onKeyPress(phases: .down) { press in
            if press.key == .escape || press.characters == "?" { close() }
            return .handled
        }
        .accessibilityAddTraits(.isModal)
    }

    private func panel(size: CGSize) -> some View {
        VStack(alignment: .leading, spacing: Self.headerSpacing) {
            HStack(alignment: .firstTextBaseline) {
                Text(L("Keyboard"))
                    .font(TallyType.serif(26))
                Spacer()
                Text(L("Click an action to run it · ? or esc to close"))
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
            }
            .frame(height: Self.headerHeight)
            ScrollView(.vertical) {
                let columns = Self.columns(ShortcutReference.groups(for: mode), count: Self.columnCount(forPanelWidth: size.width))
                ColumnsView(columns: columns, mode: mode, close: close)
                .background(GeometryReader { geo in
                    Color.clear.onAppear { contentHeight = geo.size.height }
                        .onChange(of: geo.size.height) { _, new in contentHeight = new }
                })
            }
            .background(GeometryReader { geo in
                Color.clear.onAppear { viewportHeight = geo.size.height }
                    .onChange(of: geo.size.height) { _, new in viewportHeight = new }
            })
            // Rows below the fold: a fade at the bottom says there are more.
            .overlay(alignment: .bottom) {
                if contentHeight > viewportHeight + 1 {
                    LinearGradient(colors: [PaperInk.surface.opacity(0), PaperInk.surface], startPoint: .top, endPoint: .bottom)
                        .frame(height: 28)
                        .allowsHitTesting(false)
                }
            }
            .scrollIndicators(.visible)
        }
        .padding(Self.panelPadding)
        .frame(width: size.width)
        .frame(maxHeight: size.height)
        .fixedSize(horizontal: false, vertical: true)
        .foregroundStyle(PaperInk.text)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(PaperInk.surface))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(PaperInk.border, lineWidth: 1))
    }

    fileprivate struct GroupColumn: View {
        let group: ShortcutGroup
        var clickable = false
        var close: () -> Void = {}

        var body: some View {
            VStack(alignment: .leading, spacing: 8) {
                Text(group.scope.uppercased())
                    .font(TallyType.label)
                    .foregroundStyle(PaperInk.muted)
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(group.rows.enumerated()), id: \.offset) { _, row in
                        ShortcutRowView(row: row, clickable: clickable, close: close)
                    }
                }
            }
            .frame(width: ShortcutSheet.columnWidth, alignment: .leading)
        }
    }

    /// One row. Clickable rows highlight on hover; a click on the row sends
    /// its first key, a click on one of its keys sends that key.
    fileprivate struct ShortcutRowView: View {
        let row: ShortcutRow
        let clickable: Bool
        let close: () -> Void
        @State private var hovered = false

        private var first: KeyStroke? { clickable ? KeyLabel.strokes(row.keys).first : nil }

        var body: some View {
            HStack(alignment: .firstTextBaseline, spacing: 14) {
                keys
                    .font(TallyType.serif(12))
                    .foregroundStyle(PaperInk.text)
                Spacer(minLength: 0)
                Text(row.action)
                    .font(TallyType.sans(12))
                    .foregroundStyle(first != nil && hovered ? PaperInk.text : PaperInk.muted)
            }
            .padding(.horizontal, 4)
            .background(RoundedRectangle(cornerRadius: 4, style: .continuous)
                .fill(first != nil && hovered ? PaperInk.hover : .clear))
            .padding(.horizontal, -4)
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .onTapGesture {
                // An inert row closes the sheet, as a click anywhere does.
                guard let first else { return close() }
                KeyClick.run(first, before: close)
            }
            .accessibilityAddTraits(first != nil ? .isButton : [])
        }

        @ViewBuilder
        private var keys: some View {
            if clickable {
                HStack(spacing: 3) {
                    ForEach(Array(KeyLabel.segments(row.keys).enumerated()), id: \.offset) { _, segment in
                        switch segment {
                        case .key(let glyph, let stroke): ClickableKeyGlyph(glyph: glyph, stroke: stroke, before: close)
                        case .text(let text): Text(verbatim: text)
                        }
                    }
                }
            } else {
                Text(verbatim: row.keys)
            }
        }
    }
}
