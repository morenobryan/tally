// The keyboard reference shown by "?" and ⌘/, ported from
// the original Rust shortcuts sheet. Display only: dispatch lives in the
// screens. Keep `ShortcutReference.groups` identical to `shortcuts()`.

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
    /// The reference, translated (`shortcuts()`).
    public static var groups: [ShortcutGroup] {
        func row(_ keys: String, _ action: String) -> ShortcutRow { ShortcutRow(keys: keys, action: action) }
        return [
            ShortcutGroup(scope: L("Global"), rows: [
                row("⌘1", L("task list")),
                row("⌘2", L("day plan")),
                row("⌘3", L("week calendar")),
                row("⌘4", L("project focus")),
                row("⌘5", L("overview")),
                row("⌘6", L("waiting")),
                row("⌥Space", L("capture anywhere")),
                row("⇧⌘N", L("capture window")),
                row("⌘Z", L("undo")),
                row("⇧⌘Z", L("redo")),
                row("⇧⌘B", L("back up vault")),
                row("?", L("this reference")),
            ]),
            ShortcutGroup(scope: L("List"), rows: [
                row("j / ↓", L("next task")),
                row("k / ↑", L("previous task")),
                row("↵", L("complete")),
                row("space", L("start")),
                row("s", L("snooze")),
                row("x", L("drop")),
                row("d", L("delegate")),
                row("1–4", L("priority")),
                row("n", L("new task")),
                row("tab", L("triage")),
                row("⌘K", L("search")),
                row("esc", L("clear search")),
            ]),
            ShortcutGroup(scope: L("Day"), rows: [
                row("a", L("accept all")),
                row("↵", L("accept block")),
                row("[ ]", L("previous / next block")),
                row("j / k", L("move task")),
                row("u", L("unplan")),
                row("t", L("block kind")),
                row("c", L("commit")),
                row("n", L("new block")),
                row("d", L("delete block")),
                row("h", L("held lane")),
                row("esc", L("list")),
            ]),
            ShortcutGroup(scope: L("Triage"), rows: [
                row("↵", L("accept")),
                row("x", L("drop")),
                row("n", L("snooze")),
                row("t", L("due today")),
                row("1–4", L("priority")),
                row("p", L("project")),
                row("s", L("section")),
                row("d", L("delegate")),
                row("↑ / ↓", L("move")),
                row("esc", L("back")),
                row("tab", L("list")),
            ]),
            ShortcutGroup(scope: L("Calendar"), rows: [
                row("h / l", L("previous / next week")),
                row("j / k", L("previous / next day")),
                row("↵", L("open day")),
                row("t", L("today")),
                row("esc", L("list")),
            ]),
            ShortcutGroup(scope: L("Focus, Overview, Waiting"), rows: [
                row("p", L("project picker (focus)")),
                row("↵", L("open (focus / overview)")),
                row("r", L("resume (waiting)")),
                row("p", L("chase +2 working days")),
                row("esc", L("list")),
            ]),
        ]
    }
}

/// The sheet over the window (`sheet`). Clicking anywhere closes it, "?" or
/// esc closes it, and every other key is swallowed while it is open.
struct ShortcutSheet: View {
    let close: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        ZStack {
            // rgba(0x00_00_00_aa)
            Color.black.opacity(Double(0xAA) / 255)
            panel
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

    private var panel: some View {
        VStack(alignment: .leading, spacing: 18) {
            HStack(alignment: .firstTextBaseline) {
                Text(L("Keyboard"))
                    .font(TallyType.serif(26))
                Spacer()
                Text(L("? or esc to close"))
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
            }
            ScrollView(.vertical) {
                FlowLayout(spacing: 24) {
                    ForEach(Array(ShortcutReference.groups.enumerated()), id: \.offset) { _, group in
                        GroupColumn(group: group)
                    }
                }
            }
            .frame(maxHeight: 560)
            .fixedSize(horizontal: false, vertical: true)
        }
        .padding(28)
        .frame(width: 980)
        .frame(maxHeight: 680)
        .foregroundStyle(PaperInk.text)
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(PaperInk.surface))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(PaperInk.border, lineWidth: 1))
    }

    private struct GroupColumn: View {
        let group: ShortcutGroup

        var body: some View {
            VStack(alignment: .leading, spacing: 8) {
                Text(group.scope.uppercased())
                    .font(TallyType.label)
                    .foregroundStyle(PaperInk.muted)
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(group.rows.enumerated()), id: \.offset) { _, row in
                        HStack(alignment: .firstTextBaseline, spacing: 14) {
                            Text(verbatim: row.keys)
                                .font(TallyType.serif(12))
                                .foregroundStyle(PaperInk.text)
                            Spacer(minLength: 0)
                            Text(row.action)
                                .font(TallyType.sans(11.5))
                                .foregroundStyle(PaperInk.muted)
                        }
                    }
                }
            }
            .frame(width: 300, alignment: .leading)
        }
    }
}

/// Wraps fixed-width children into rows (`flex_wrap` with a gap).
struct FlowLayout: Layout {
    let spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let rows = arrange(width: proposal.width ?? .infinity, subviews: subviews)
        let width = rows.map { row in row.reduce(0) { $0 + $1.size.width } + spacing * CGFloat(max(0, row.count - 1)) }.max() ?? 0
        let height = rows.map { $0.map(\.size.height).max() ?? 0 }.reduce(0, +) + spacing * CGFloat(max(0, rows.count - 1))
        return CGSize(width: proposal.width ?? width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            let height = row.map(\.size.height).max() ?? 0
            for item in row {
                subviews[item.index].place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(item.size))
                x += item.size.width + spacing
            }
            y += height + spacing
        }
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> [[(index: Int, size: CGSize)]] {
        var rows: [[(index: Int, size: CGSize)]] = [[]]
        var x: CGFloat = 0
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                rows.append([])
                x = 0
            }
            rows[rows.count - 1].append((index, size))
            x += size.width + spacing
        }
        return rows.filter { !$0.isEmpty }
    }
}
