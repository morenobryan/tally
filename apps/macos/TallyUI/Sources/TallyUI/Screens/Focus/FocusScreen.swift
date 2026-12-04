// One project's focus: where the day is now, the next three priorities, and
// the planned work grouped by section. Port of crates/tally-app/src/ui/focus.rs;
// every label and row comes from the backend's snapshot.

import SwiftUI

public struct FocusScreen: View {
    let model: FocusModel

    public init(model: FocusModel) {
        self.model = model
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            CalendarChrome.Header(
                kicker: snapshot.projectName == nil ? L("No project selected") : L("Focus"),
                title: snapshot.projectName ?? L("Focus"),
                meta: LF("WIP {} / {}", String(snapshot.wipStarted), String(snapshot.wipCap))
            )
            if let picker = snapshot.picker {
                FocusPickerPanel(picker: picker, rows: snapshot.pickerRows)
            }
            if snapshot.project == nil {
                FocusPrompt()
            } else {
                FocusProjectBody(snapshot: snapshot)
            }
            CalendarChrome.Footer(hints: snapshot.picker != nil
                ? [L("type filter"), L("↑↓ move"), L("↵ select"), L("esc close")]
                : [L("p project"), L("↵ day"), L("esc list")])
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .planningKeyboard { model.press($0) }
        .focusedSceneValue(\.focusPickerFiltering, snapshot.pickerFiltering)
    }
}

/// Draws a task title. Plain text until the List agent's shared
/// inline-markdown view (Shared/Markdown/) lands; swap the body then.
@ViewBuilder
func focusTitle(_ item: FocusItem, size: CGFloat) -> some View {
    Text(item.titleSpans.map(\.text).joined())
        .font(TallyType.sans(size))
        .foregroundStyle(PaperInk.text)
        .lineLimit(1)
        .truncationMode(.tail)
}

private struct FocusPrompt: View {
    var body: some View {
        VStack(spacing: 8) {
            Text(L("Choose a project to focus on"))
                .font(TallyType.serif(22))
                .foregroundStyle(PaperInk.muted)
            Text(L("Press p, or select a project in the list first."))
                .font(TallyType.sans(12))
                .foregroundStyle(PaperInk.faint)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct FocusPickerPanel: View {
    let picker: FocusPicker
    let rows: [FocusProjectRow]

    /// GPUI used `selected` here, but in light mode it is indistinguishable
    /// from the `panel` fill (#E9E2D2 on #E9E1D4), so the highlight was
    /// invisible. Deliberate deviation: `surface` in light, `selected` in dark.
    static let highlight = Color(light: 0xFCFAF5, dark: 0x2E2B24)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                CalendarChrome.Label(L("Project"))
                Text(picker.query.isEmpty ? L("type to filter") : picker.query)
                    .font(TallyType.sans(12))
                    .foregroundStyle(picker.query.isEmpty ? PaperInk.faint : PaperInk.text)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous).strokeBorder(PaperInk.accent, lineWidth: 1))
            }
            ScrollViewReader { proxy in
                ScrollView(.vertical) {
                    VStack(alignment: .leading, spacing: 2) {
                        if rows.isEmpty {
                            Text(L("No active project matches."))
                                .font(TallyType.sans(12))
                                .foregroundStyle(PaperInk.muted)
                        } else {
                            ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                                Text(row.name)
                                    .font(TallyType.sans(12.5))
                                    .foregroundStyle(PaperInk.text)
                                    .lineLimit(1)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(
                                        index == picker.selected ? FocusPickerPanel.highlight : Color.clear,
                                        in: RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    )
                                    .id(index)
                            }
                        }
                    }
                }
                .frame(height: min(CGFloat(max(rows.count, 1)) * 26, 180))
                .onChange(of: picker.selected) { _, selected in
                    proxy.scrollTo(selected)
                }
                .onChange(of: picker.query) { _, _ in
                    proxy.scrollTo(0, anchor: .top)
                }
            }
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.vertical, 14)
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .fixedSize(horizontal: false, vertical: true)
        .background(PaperInk.panel)
        .overlay(alignment: .bottom) { Rectangle().fill(PaperInk.border).frame(height: 1) }
    }
}

private struct FocusProjectBody: View {
    let snapshot: FocusSnapshot

    var body: some View {
        HStack(alignment: .top, spacing: 20) {
            VStack(alignment: .leading, spacing: 12) {
                FocusBlockCard(block: snapshot.currentBlock)
                FocusNextPanel(next: snapshot.next)
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            FocusSectionColumn(sections: snapshot.sections)
                .frame(width: 300)
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.top, 6)
        .padding(.bottom, 18)
        .frame(maxHeight: .infinity, alignment: .top)
    }
}

private struct FocusCard<Content: View>: View {
    var filled = true
    var padding: CGFloat = 16
    @ViewBuilder let content: Content

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        VStack(alignment: .leading, spacing: 6) { content }
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(filled ? PaperInk.surface : Color.clear, in: shape)
            .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
    }
}

private struct FocusBlockCard: View {
    let block: FocusBlock?

    var body: some View {
        FocusCard {
            CalendarChrome.Label(L("Now / next"))
            if let block {
                HStack(spacing: 10) {
                    Capsule()
                        .fill(CalendarChrome.kindColor(block.kind))
                        .frame(width: 2, height: 24)
                    Text("\(CalendarChrome.minutes(block.startMin)) – \(CalendarChrome.minutes(block.endMin))")
                        .font(TallyType.serif(18))
                        .foregroundStyle(PaperInk.text)
                    Text("\(CalendarChrome.kindLabel(block.kind)) · \(CalendarChrome.flexLabel(block.flexibility))")
                        .font(TallyType.meta)
                        .foregroundStyle(PaperInk.muted)
                }
            } else {
                Text(L("No block left today."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
            }
        }
    }
}

private struct FocusNextPanel: View {
    let next: [FocusItem]

    var body: some View {
        FocusCard(filled: false) {
            CalendarChrome.Label(L("Next priorities"))
            if next.isEmpty {
                Text(L("Nothing proposed for this project today."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
            } else {
                ScrollView(.vertical) {
                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(Array(next.enumerated()), id: \.offset) { index, item in
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(alignment: .firstTextBaseline, spacing: 10) {
                                    Text(String(index + 1))
                                        .font(TallyType.serif(14))
                                        .foregroundStyle(PaperInk.accent)
                                    focusTitle(item, size: 13)
                                    Spacer(minLength: 0)
                                }
                                .padding(.vertical, 3)
                                .contentShape(Rectangle())
                                .focusTaskDraggable(item)
                                if !item.explanation.isEmpty {
                                    Text(item.explanation)
                                        .font(TallyType.sans(11))
                                        .foregroundStyle(PaperInk.faint)
                                        .padding(.leading, 22)
                                }
                            }
                        }
                    }
                }
                .scrollIndicators(.automatic)
                .frame(maxHeight: 280 - 50)
                .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

private struct FocusSectionColumn: View {
    let sections: [FocusSection]

    var body: some View {
        ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 10) {
                if sections.isEmpty {
                    Text(L("No planned work yet."))
                        .font(TallyType.sans(12))
                        .foregroundStyle(PaperInk.muted)
                } else {
                    ForEach(Array(sections.enumerated()), id: \.offset) { _, section in
                        FocusCard(padding: 14) {
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                Text(section.name)
                                    .font(TallyType.serif(25, weight: .bold))
                                    .foregroundStyle(PaperInk.text)
                                    .lineLimit(1)
                                Spacer(minLength: 0)
                                Text(String(section.tasks.count))
                                    .font(TallyType.sans(11))
                                    .foregroundStyle(PaperInk.faint)
                            }
                            ForEach(Array(section.tasks.enumerated()), id: \.offset) { _, task in
                                focusTitle(task, size: 12.5)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .contentShape(Rectangle())
                                    .focusTaskDraggable(task)
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollIndicators(.never)
    }
}

private extension View {
    /// `draggable_task`: the row can be dragged onto the sidebar to refile it.
    /// The payload is the task ULID as text until List/Shell agree on a shared
    /// drag type; the drop side lives with them.
    func focusTaskDraggable(_ item: FocusItem) -> some View {
        draggable(item.taskId) {
            Text(item.title)
                .font(TallyType.sans(12.5))
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 6))
        }
    }
}
