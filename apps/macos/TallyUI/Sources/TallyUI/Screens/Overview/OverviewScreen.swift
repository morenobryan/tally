// The big picture: every active project, the WIP meter, and this week's load.
// Port of crates/tally-app/src/ui/overview.rs; counts come from the snapshot.

import SwiftUI

public struct OverviewScreen: View {
    let model: OverviewModel

    public init(model: OverviewModel) {
        self.model = model
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            CalendarChrome.Header(
                kicker: L("All projects"),
                title: L("Overview"),
                meta: LF("WIP {} / {}", String(snapshot.wipStarted), String(snapshot.wipCap)),
                bottom: 14
            )
            OverviewSummary(snapshot: snapshot)
            OverviewTable(rows: snapshot.rows, selected: snapshot.selected)
            CalendarChrome.Footer(hints: [L("j k project"), L("↵ focus"), L("esc list"), L("read-only")])
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .planningKeyboard { model.press($0) }
    }
}

private struct OverviewSummary: View {
    let snapshot: OverviewSnapshot

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 28) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                CalendarChrome.Label(L("This week"))
                Text(weekSummary).foregroundStyle(PaperInk.text)
            }
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                CalendarChrome.Label(L("Unscheduled"))
                Text(String(snapshot.unscheduled)).foregroundStyle(PaperInk.text)
            }
            Spacer(minLength: 0)
        }
        .font(TallyType.sans(12))
        .padding(.horizontal, PaperInk.gutter)
        .padding(.bottom, 16)
    }

    private var weekSummary: String {
        if let formatted = snapshot.weekSummary { return formatted }
        // Mock and gallery only: the real app sends Rust's `week_summary`,
        // which applies the app language's plural rule to the third count.
        let week = snapshot.week
        let args = (String(week.committedMin), String(week.flexibleMin), String(week.blockCount))
        return week.blockCount == 1
            ? LF("{} min committed · {} min flexible · {} block", args.0, args.1, args.2)
            : LF("{} min committed · {} min flexible · {} blocks", args.0, args.1, args.2)
    }
}

private struct OverviewTable: View {
    let rows: [OverviewProjectRow]
    let selected: String?

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.vertical) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    OverviewTableHeader()
                    if rows.isEmpty {
                        Text(L("No active projects."))
                            .font(TallyType.sans(12))
                            .foregroundStyle(PaperInk.muted)
                            .padding(.vertical, 24)
                    } else {
                        ForEach(rows, id: \.project) { row in
                            OverviewRow(row: row, selected: row.project == selected)
                                .id(row.project)
                        }
                    }
                }
                .padding(.horizontal, PaperInk.gutter)
                .padding(.top, 4)
            }
            .frame(maxHeight: .infinity)
            .onChange(of: selected) { _, selected in
                guard let selected else { return }
                proxy.scrollTo(selected)
            }
        }
    }
}

private struct OverviewTableHeader: View {
    var body: some View {
        HStack(spacing: 16) {
            Text(L("Project").uppercased()).frame(maxWidth: .infinity, alignment: .leading)
            Text(L("Open").uppercased()).frame(width: 56, alignment: .leading)
            Text(L("Overdue").uppercased()).frame(width: 64, alignment: .leading)
            Text(L("Waiting").uppercased()).frame(width: 100, alignment: .leading)
        }
        .font(TallyType.sans(9.5))
        .foregroundStyle(PaperInk.faint)
        .lineLimit(1)
        .padding(.vertical, 6)
        .padding(.leading, 8)
        .padding(.trailing, 2)
        .overlay(alignment: .bottom) { Rectangle().fill(PaperInk.border).frame(height: 1) }
    }
}

private struct OverviewRow: View {
    let row: OverviewProjectRow
    let selected: Bool
    @State private var hovered = false

    var body: some View {
        HStack(spacing: 16) {
            Text(row.name)
                .foregroundStyle(selected ? PaperInk.selectedText : PaperInk.text)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(String(row.open))
                .foregroundStyle(PaperInk.muted)
                .frame(width: 56, alignment: .leading)
            Text(String(row.overdue))
                .foregroundStyle(row.overdue > 0 ? PaperInk.danger : PaperInk.faint)
                .frame(width: 64, alignment: .leading)
            Text(String(row.waiting))
                .foregroundStyle(row.waiting > 0 ? PaperInk.text : PaperInk.faint)
                .frame(width: 100, alignment: .leading)
        }
        .font(TallyType.sans(12.5))
        .frame(height: 38)
        .padding(.leading, 8)
        .padding(.trailing, 2)
        .background(
            selected ? PaperInk.selected : (hovered ? PaperInk.hover : Color.clear),
            in: RoundedRectangle(cornerRadius: 5, style: .continuous)
        )
        .onHover { hovered = $0 }
    }
}
