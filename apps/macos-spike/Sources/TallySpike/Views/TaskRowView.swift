// One task row and one section heading, ported from `row_element`,
// `heading_element`, `completed_check` and `struck_title` in
// crates/tally-app/src/ui/task_list.rs.

import SwiftUI

/// Callbacks a row needs; closures so a hosted cell needs no environment.
struct RowActions {
    var select: (String) -> Void
    var complete: (String) -> Void
}

struct TaskRowView: View {
    let row: TaskRowModel
    let selected: Bool
    /// When the row started its completion animation, if it is completing.
    let completingSince: Date?
    let actions: RowActions

    /// The task the pointer is over; keyed by id so a reused cell showing a
    /// different task does not inherit the hover.
    @State private var hoveredID: String?

    private var hovered: Bool { hoveredID == row.id }

    var body: some View {
        if let since = completingSince {
            TimelineView(.animation) { context in
                let progress = context.date.timeIntervalSince(since) / CompletionTiming.seconds
                content(progress: progress)
                    .opacity(CompletionTiming.opacity(at: progress))
            }
        } else {
            content(progress: nil)
        }
    }

    private var titleColor: Color { selected ? PaperInk.selectedText : PaperInk.text }

    private func content(progress: Double?) -> some View {
        HStack(spacing: 12) {
            // The two-point sage rule at the left of the selection pill.
            Capsule()
                .fill(selected ? PaperInk.accent : Color.clear)
                .frame(width: 2, height: 26)
            CheckCircle(id: row.id, selected: selected, completed: progress != nil) {
                actions.complete(row.id)
            }
            Circle()
                .fill(PaperInk.priority(row.priority))
                .frame(width: 6, height: 6)
            title(progress: progress)
            Spacer(minLength: 0)
            if !row.meta.isEmpty {
                Text(row.meta)
                    .font(TallyType.sans(12))
                    .foregroundStyle(selected ? PaperInk.selectedText : PaperInk.muted)
                    .opacity(selected ? 0.7 : 1)
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        // With the inset below, content keeps its place: 14pt from the
        // column edge on the left and on the gutter on the right.
        .padding(.leading, 14 - PaperInk.rowInset)
        .padding(.trailing, PaperInk.gutter - PaperInk.rowInset)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .fill(selected ? PaperInk.selected : (hovered ? PaperInk.hover : Color.clear))
        )
        .contentShape(Rectangle())
        .onHover { inside in hoveredID = inside ? row.id : nil }
        .onTapGesture { actions.select(row.id) }
        // Inset rounded pills with a one-point gap between neighbours.
        .padding(.horizontal, PaperInk.rowInset)
        .padding(.vertical, 1)
        .frame(height: PaperInk.rowHeight)
    }

    private func title(progress: Double?) -> some View {
        Text(row.title)
            .font(TallyType.sans(13))
            .foregroundStyle(titleColor)
            .lineLimit(1)
            .truncationMode(.tail)
            // The rule is an overlay on the text's own frame, so it stops
            // where the words do, not at the column's edge.
            .overlay(alignment: .leading) {
                if let progress {
                    GeometryReader { proxy in
                        Capsule()
                            .fill(PaperInk.text)
                            .frame(width: proxy.size.width * CompletionTiming.strike(at: progress), height: 1.5)
                            .frame(maxHeight: .infinity, alignment: .center)
                    }
                }
            }
            .layoutPriority(1)
    }
}

/// The leading circle: click completes. Hover fills it sage.
private struct CheckCircle: View {
    let id: String
    let selected: Bool
    let completed: Bool
    let action: () -> Void

    @State private var hoveredID: String?
    private var hovered: Bool { hoveredID == id }

    var body: some View {
        ZStack {
            Circle()
                .fill(hovered && !completed ? PaperInk.hover : Color.clear)
                .frame(width: 24, height: 24)
            if completed {
                Circle()
                    .fill(PaperInk.accent)
                    .frame(width: 15, height: 15)
                    .overlay {
                        Text("✓")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(PaperInk.surface)
                    }
            } else {
                Circle()
                    .fill(hovered ? PaperInk.accent : Color.clear)
                    .overlay {
                        Circle().strokeBorder(
                            hovered || selected ? PaperInk.accent : PaperInk.faint,
                            lineWidth: 1
                        )
                    }
                    .frame(width: 15, height: 15)
            }
        }
        .frame(width: 24, height: 24)
        .contentShape(Circle())
        .onHover { inside in hoveredID = inside ? id : nil }
        .onTapGesture(perform: action)
    }
}

/// A section heading: uppercase 10pt label over a hairline.
struct HeadingRowView: View {
    let name: String

    var body: some View {
        HStack(spacing: 10) {
            Color.clear.frame(width: 14, height: 14)
            Text(name.uppercased())
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
            Spacer(minLength: 0)
        }
        .padding(.leading, 14)
        .padding(.trailing, PaperInk.gutter)
        .frame(height: PaperInk.rowHeight)
        .overlay(alignment: .bottom) {
            Rectangle().fill(PaperInk.border).frame(height: 1)
        }
    }
}
