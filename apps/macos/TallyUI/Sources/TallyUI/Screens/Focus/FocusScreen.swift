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

    /// The title says where you are, as on Day: "Focus", with the project beside it.
    static func headerTitle(_ snapshot: FocusSnapshot) -> String { L("Focus") }

    static func headerSide(_ snapshot: FocusSnapshot) -> String? { snapshot.projectName }

    /// The label over the sections column, which has no card title of its own.
    static var sectionColumnLabel: String { L("Also planned") }

    /// The next-priorities card is the screen's primary card: a raised surface
    /// with a rule of its own (the surface alone is faint on the paper).
    static let nextCardIsFilled = true

    /// "3 of 8 planned today": how much of the project's open work today covers.
    static func summaryLine(open: Int, planned: Int) -> String {
        LF("{} of {} open tasks planned today", String(planned), String(open))
    }

    /// The header: the Now strip above the title carries the WIP gauge, so the title row
    /// has none. The gauge carries the cap menu (the cap is global, as on the List).
    static func header(_ snapshot: FocusSnapshot, strip: NowStrip, adjust: ((Int8) -> Void)? = nil) -> ScreenHeader<ScreenTitle, EmptyView> {
        ScreenHeader(
            title: headerTitle(snapshot),
            side: headerSide(snapshot),
            wip: TaskList.Wip(started: UInt32(max(snapshot.wipStarted, 0)), cap: UInt8(clamping: snapshot.wipCap)),
            onAdjustWip: adjust
        )
        .nowStrip(strip)
    }

    /// The shell's notice as a banner.
    static func banner(_ appNotice: String?, style: NoticeStyle = .error) -> Notice? {
        appNotice.map { Notice($0, style: style) }
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            Self.header(snapshot, strip: model.nowStrip, adjust: model.onAdjustWip)
            VStack(spacing: 0) {
                if let picker = snapshot.picker {
                    FocusPickerPanel(picker: picker, rows: snapshot.pickerRows, current: snapshot.project,
                                     onChoose: { model.choosePickerRow($0) })
                }
                if snapshot.project == nil {
                    FocusPrompt(pickerOpen: snapshot.picker != nil)
                } else {
                    FocusProjectBody(snapshot: snapshot, selected: model.selectedTaskId,
                                     rows: FocusRowActions(select: { model.select($0) }, open: { model.openDetails($0) }))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .noticeOverlay(Self.banner(shell?.snapshot.notice, style: shell?.snapshot.noticeStyle ?? .error), onDismiss: { shell?.backend.clearNotice() })
            KeyFooter(hints: FooterHints.focus(hasProject: snapshot.project != nil, pickerOpen: snapshot.picker != nil))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .planningKeyboard { model.press($0) }
        .focusedSceneValue(\.focusPickerFiltering, snapshot.pickerFiltering)
    }
}


struct FocusPrompt: View {
    /// The empty prompt is a quiet line, not a display heading.
    static let headingSize: CGFloat = 17

    /// While the picker is open it is the empty state's control, so the
    /// "press p" line (which would point at it) goes.
    let pickerOpen: Bool

    var body: some View {
        VStack(spacing: 8) {
            Text(L("Choose a project to focus on"))
                .font(TallyType.serif(Self.headingSize))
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

struct FocusPickerPanel: View {
    let picker: FocusPicker
    let rows: [FocusProjectRow]
    /// The project Focus is on now, marked in the list.
    var current: String?
    /// A click on a row chooses it (its index in `rows`).
    var onChoose: (Int) -> Void = { _ in }

    /// The filter field is real text input, so it shows a caret.
    static let fieldShowsCaret = true

    /// "focused" beside the project Focus is already on, so the list says more than names.
    static func marker(for row: FocusProjectRow, current: String?) -> String? {
        row.id == current ? L("focused") : nil
    }

    /// "5 open · 2 planned today": the counts beside a project's name. Planned
    /// work today is words, not a colour.
    static func counts(for row: FocusProjectRow) -> String {
        let open = LN(row.openCount, "{} open", "{} open")
        return row.plannedToday > 0 ? LF("{} · {} planned today", open, String(row.plannedToday)) : open
    }

    /// The Rust view used `selected` here, but in light mode it is indistinguishable
    /// from the `panel` fill (#E9E2D2 on #E9E1D4), so the highlight was
    /// invisible. Deliberate deviation: `surface` in light, `selected` in dark.
    static let highlight = Color(light: 0xFCFAF5, dark: 0x2E2B24)

    private var caret: some View {
        Rectangle().fill(PaperInk.accent).frame(width: 1.5, height: 14).accessibilityHidden(true)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                CalendarChrome.Label(L("Project"))
                HStack(spacing: 0) {
                    if Self.fieldShowsCaret {
                        // The caret leads when the field is empty (the placeholder follows it) and trails the typed text.
                        if picker.query.isEmpty { caret }
                    }
                    Text(picker.query.isEmpty ? L("type to filter") : picker.query)
                        .font(TallyType.sans(12))
                        .foregroundStyle(picker.query.isEmpty ? PaperInk.muted : PaperInk.text)
                        .lineLimit(1)
                    if Self.fieldShowsCaret, !picker.query.isEmpty { caret }
                    Spacer(minLength: 0)
                }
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
                                HStack(spacing: 8) {
                                    Text(row.name)
                                        .font(TallyType.sans(13))
                                        .foregroundStyle(PaperInk.text)
                                        .lineLimit(1)
                                    Spacer(minLength: 0)
                                    if let marker = Self.marker(for: row, current: current) {
                                        Text(marker)
                                            .font(TallyType.sans(11, weight: .semibold))
                                            .foregroundStyle(PaperInk.text)
                                    }
                                    Text(Self.counts(for: row))
                                        .font(TallyType.sans(11))
                                        .foregroundStyle(row.plannedToday > 0 ? PaperInk.text : PaperInk.muted)
                                        .monospacedDigit()
                                }
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(
                                        index == picker.selected ? FocusPickerPanel.highlight : Color.clear,
                                        in: RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    )
                                    .contentShape(Rectangle())
                                    .onTapGesture { onChoose(index) }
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

/// A task row's clicks: select, and open its Details.
struct FocusRowActions {
    var select: (String) -> Void = { _ in }
    var open: (String) -> Void = { _ in }
}

extension View {
    /// A click selects the task, a double-click or the menu opens its Details.
    func focusRowClicks(_ id: String, _ rows: FocusRowActions) -> some View {
        onTapGesture(count: 2) { rows.open(id) }
            .onTapGesture { rows.select(id) }
            .contextMenu { Button(L("Open details…")) { rows.open(id) } }
    }
}

private struct FocusProjectBody: View {
    let snapshot: FocusSnapshot
    let selected: String?
    var rows = FocusRowActions()

    var body: some View {
        HStack(alignment: .top, spacing: 20) {
            VStack(alignment: .leading, spacing: 12) {
                FocusNextPanel(next: snapshot.next, selected: selected, rows: rows)
                FocusSummaryCard(open: snapshot.openCount, planned: snapshot.plannedCount)
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .leading, spacing: 8) {
                CalendarChrome.Label(FocusScreen.sectionColumnLabel)
                FocusSectionColumn(sections: snapshot.remainingSections, allShownAbove: !snapshot.next.isEmpty, selected: selected, rows: rows)
            }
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
            .overlay(shape.strokeBorder(filled ? PaperInk.muted : PaperInk.border, lineWidth: 1))
    }
}

/// The project at a glance: how many open tasks today's blocks cover, in words
/// and as a bar, under the priorities card.
private struct FocusSummaryCard: View {
    let open: Int
    let planned: Int

    var body: some View {
        FocusCard(filled: false) {
            CalendarChrome.Label(L("This project"))
            Text(FocusScreen.summaryLine(open: open, planned: planned))
                .font(TallyType.sans(13))
                .foregroundStyle(PaperInk.text)
            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule().fill(PaperInk.surface)
                    Capsule().strokeBorder(PaperInk.border, lineWidth: 0.5)
                    Capsule().fill(PaperInk.accent)
                        .frame(width: proxy.size.width * (open > 0 ? min(CGFloat(planned) / CGFloat(open), 1) : 0))
                }
            }
            .frame(height: 4)
            .accessibilityHidden(true)
        }
    }
}

struct FocusNextPanel: View {
    /// The card's only heading: the block line is the Now strip's job now.
    static var headerTexts: [String] { [L("Next priorities")] }
    /// A repeating task's row shows the repeat icon and rule after its title.
    static func showsRepeat(_ item: FocusItem) -> Bool { RepeatTag.isShown(item.repeatLabel) }

    let next: [FocusItem]
    let selected: String?
    var rows = FocusRowActions()

    var body: some View {
        FocusCard(filled: FocusScreen.nextCardIsFilled) {
            CalendarChrome.Label(L("Next priorities"))
            if next.isEmpty {
                Text(L("Nothing proposed for this project today."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
            } else {
                ScrollViewReader { proxy in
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
                                    InlineMarkdownText(item.titleSpans, look: .title(size: 13, color: selected == item.taskId ? PaperInk.selectedText : PaperInk.text))
                                    RepeatTag(label: item.repeatLabel, color: selected == item.taskId ? PaperInk.selectedText.opacity(0.8) : PaperInk.muted)
                                    Spacer(minLength: 0)
                                }
                                .padding(.vertical, 3)
                                .padding(.leading, 10).padding(.trailing, 4)
                                .ribbonSelection(selected == item.taskId)
                                .contentShape(Rectangle())
                                .focusRowClicks(item.taskId, rows)
                                .focusTaskDraggable(item)
                                .id(item.taskId)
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
                .onChange(of: selected) { _, id in if let id { proxy.scrollTo(id) } }
                }
            }
        }
    }
}

private struct FocusSectionColumn: View {
    let sections: [FocusSection]
    /// The priorities card already shows every planned task.
    var allShownAbove = false
    let selected: String?
    var rows = FocusRowActions()

    var body: some View {
        ScrollViewReader { proxy in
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
                                    .font(section.section == nil ? TallyType.sans(12) : TallyType.serif(DayBlockHeading.timeSize, weight: TallyType.titleWeight))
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
                                    InlineMarkdownText(task.titleSpans, look: .title(size: 12.5, color: selected == task.taskId ? PaperInk.selectedText : PaperInk.text))
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                    RepeatTag(label: task.repeatLabel, color: selected == task.taskId ? PaperInk.selectedText.opacity(0.8) : PaperInk.muted)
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
                                .padding(.leading, 10).padding(.trailing, 4)
                                .ribbonSelection(selected == task.taskId)
                                .contentShape(Rectangle())
                                .focusRowClicks(task.taskId, rows)
                                .focusTaskDraggable(task)
                                .id(task.taskId)
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollIndicators(.never)
        .onChange(of: selected) { _, id in if let id { proxy.scrollTo(id) } }
        }
    }
}

private extension View {
    /// `draggable_task`: the row can be dragged onto the sidebar to refile it.
    /// The payload is the shared `TaskList.DraggedTask` (`UTType.tallyTask`);
    /// the sidebar's `taskDropDestination` takes it.
    func focusTaskDraggable(_ item: FocusItem) -> some View {
        draggable(TaskList.DraggedTask(id: item.taskId, title: item.title)) {
            Text(item.title)
                .font(TallyType.sans(13))
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 6))
        }
    }
}
