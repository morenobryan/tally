// One project's focus: where the day is now, the next three priorities, and
// the planned work grouped by section. Port of the original Rust Focus view;
// every label and row comes from the backend's snapshot.

import SwiftUI

public struct FocusScreen: View {
    let model: FocusModel
    /// The shell, when this screen runs inside it: its undo and backup notices
    /// float above this screen's own footer (never over it).
    @Environment(ShellModel.self) private var shell: ShellModel?

    public init(model: FocusModel) {
        self.model = model
    }

    /// The shell's notice as a banner.
    static func banner(_ appNotice: String?) -> Notice? {
        appNotice.map { Notice($0, style: NoticeStyle.forAppNotice($0)) }
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            ScreenHeader(
                title: snapshot.projectName ?? L("Focus"),
                side: snapshot.projectName == nil ? nil : L("Focus"),
                wip: TaskList.Wip(started: UInt32(max(snapshot.wipStarted, 0)), cap: UInt8(clamping: snapshot.wipCap))
            )
            VStack(spacing: 0) {
                if let picker = snapshot.picker {
                    FocusPickerPanel(picker: picker, rows: snapshot.pickerRows)
                }
                if snapshot.project == nil {
                    FocusPrompt(pickerOpen: snapshot.picker != nil)
                } else {
                    FocusProjectBody(snapshot: snapshot)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .noticeOverlay(Self.banner(shell?.snapshot.notice), onDismiss: { shell?.backend.clearNotice() })
            KeyFooter(hints: FooterHints.focus(hasProject: snapshot.project != nil, pickerOpen: snapshot.picker != nil))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .planningKeyboard { model.press($0) }
        .focusedSceneValue(\.focusPickerFiltering, snapshot.pickerFiltering)
    }
}


private struct FocusPrompt: View {
    /// While the picker is open it is the empty state's control, so the
    /// "press p" line (which would point at it) goes.
    let pickerOpen: Bool

    var body: some View {
        VStack(spacing: 8) {
            Text(L("Choose a project to focus on"))
                .font(TallyType.serif(22))
                .foregroundStyle(PaperInk.muted)
            if !pickerOpen {
                Text(L("Press p, or select a project in the list first."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct FocusPickerPanel: View {
    let picker: FocusPicker
    let rows: [FocusProjectRow]

    /// The Rust view used `selected` here, but in light mode it is indistinguishable
    /// from the `panel` fill (#E9E2D2 on #E9E1D4), so the highlight was
    /// invisible. Deliberate deviation: `surface` in light, `selected` in dark.
    static let highlight = Color(light: 0xFCFAF5, dark: 0x2E2B24)

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                CalendarChrome.Label(L("Project"))
                Text(picker.query.isEmpty ? L("type to filter") : picker.query)
                    .font(TallyType.sans(12))
                    .foregroundStyle(picker.query.isEmpty ? PaperInk.muted : PaperInk.text)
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
                FocusNextPanel(next: snapshot.next, block: snapshot.currentBlock)
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            FocusSectionColumn(sections: snapshot.remainingSections, allShownAbove: !snapshot.next.isEmpty)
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

private struct FocusNextPanel: View {
    let next: [FocusItem]
    let block: FocusBlock?

    var body: some View {
        FocusCard(filled: false) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                CalendarChrome.Label(L("Next priorities"))
                Spacer(minLength: 8)
                if let block {
                    Capsule()
                        .fill(CalendarChrome.kindColor(block.kind))
                        .frame(width: 2, height: 12)
                    Text(block.summary)
                        .font(TallyType.meta)
                        .foregroundStyle(PaperInk.muted)
                        .lineLimit(1)
                } else {
                    Text(L("No block left today."))
                        .font(TallyType.meta)
                        .foregroundStyle(PaperInk.muted)
                }
            }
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
                                        .foregroundStyle(PaperInk.link)
                                    TaskRing(priority: item.priority, started: item.started)
                                        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + 4 }
                                    InlineMarkdownText(item.titleSpans, look: .title(size: 13))
                                    Spacer(minLength: 0)
                                }
                                .padding(.vertical, 3)
                                .contentShape(Rectangle())
                                .focusTaskDraggable(item)
                                if !item.explanation.isEmpty {
                                    HStack(spacing: 5) {
                                        if item.hardDeadline { HardDeadlineGlyph() }
                                        Text(item.explanation)
                                            .font(TallyType.sans(11))
                                            .foregroundStyle(PaperInk.muted)
                                    }
                                    .padding(.leading, 22 + 10 + TaskRingLook.size)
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
    /// The priorities card already shows every planned task.
    var allShownAbove = false

    var body: some View {
        ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 10) {
                if sections.isEmpty {
                    Text(allShownAbove ? L("Nothing else planned.") : L("No planned work yet."))
                        .font(TallyType.sans(12))
                        .foregroundStyle(PaperInk.muted)
                } else {
                    ForEach(Array(sections.enumerated()), id: \.offset) { _, section in
                        FocusCard(padding: 14) {
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                // Work with no section is not a section: a quiet label, not a card title.
                                Text(section.name)
                                    .font(section.section == nil ? TallyType.sans(12) : TallyType.cardTitle)
                                    .foregroundStyle(section.section == nil ? PaperInk.muted : PaperInk.text)
                                    .lineLimit(1)
                                Spacer(minLength: 0)
                                Text(String(section.tasks.count))
                                    .font(TallyType.sans(11))
                                    .foregroundStyle(PaperInk.muted)
                            }
                            ForEach(Array(section.tasks.enumerated()), id: \.offset) { _, task in
                                HStack(spacing: 8) {
                                    TaskRing(priority: task.priority, started: task.started)
                                    InlineMarkdownText(task.titleSpans, look: .title(size: 12.5))
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                    if !task.dueLabel.isEmpty {
                                        HStack(spacing: 4) {
                                            if task.hardDeadline { HardDeadlineGlyph() }
                                            Text(task.dueLabel)
                                                .font(TallyType.sans(11))
                                                .foregroundStyle(PaperInk.muted)
                                                .lineLimit(1)
                                        }
                                        .fixedSize()
                                    }
                                }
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
    /// The payload is the shared `TaskList.DraggedTask` (`UTType.tallyTask`);
    /// the sidebar's `taskDropDestination` takes it.
    func focusTaskDraggable(_ item: FocusItem) -> some View {
        draggable(TaskList.DraggedTask(id: item.taskId, title: item.title)) {
            Text(item.title)
                .font(TallyType.sans(12.5))
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 6))
        }
    }
}
