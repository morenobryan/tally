// The Day screen: a timeline of block cards with their planned and proposed
// work, the "not planned" column, and the held lane. Port of
// the original Rust Day view (`day_screen`). Every string, count and
// explanation comes from `DaySnapshot`; this file only lays it out.

import SwiftUI

/// Owns the backend for one Day screen and republishes its snapshot after
/// every call, so SwiftUI repaints exactly when the cache changes.
@MainActor
public final class DayScreenModel: ObservableObject {
    public let backend: DayBackend
    @Published public private(set) var snapshot: DaySnapshot
    /// Undo/redo feedback from the shell; shown in place of the view notice.
    @Published public var appNotice: String? {
        didSet { if appNotice == nil { dismissedAppNotice = nil } }
    }
    /// A confirmation this screen posted itself ("Accepted 3 · ⌘Z").
    @Published public private(set) var infoNotice: String?
    /// The shell notice the user already dismissed (info notices time out).
    @Published private var dismissedAppNotice: String?
    /// Called for `DayAction.leave` (the shell shows the list).
    public var onLeave: () -> Void
    /// Called for `DayAction.changed`: the vault changed, so the app
    /// refreshes the sidebar counts and the other screens.
    public var onChanged: () -> Void = {}

    public init(backend: DayBackend, onLeave: @escaping () -> Void = {}) {
        self.backend = backend
        self.snapshot = backend.snapshot
        self.onLeave = onLeave
    }

    /// `apply_day`: clears the shell notice, forwards the key, follows the answer.
    @discardableResult
    public func send(_ key: DayKey) -> DayAction? {
        appNotice = nil
        infoNotice = nil
        let accepted = acceptedCount(for: key)
        let action = backend.handle(key)
        snapshot = backend.snapshot
        switch action {
        case .leave: onLeave()
        case .changed:
            if accepted > 0 { infoNotice = LN(accepted, "Accepted {} task · ⌘Z", "Accepted {} tasks · ⌘Z") }
            onChanged()
        case nil: break
        }
        return action
    }

    /// How many proposed tasks `key` would plan, counted before it runs.
    private func acceptedCount(for key: DayKey) -> Int {
        let blocks = snapshot.timeline.blocks
        let scope: [DayBlockRow] = switch key {
        case .acceptAll: blocks
        case .acceptBlock: blocks.filter { $0.id == snapshot.selectedBlock }
        default: []
        }
        return scope.reduce(0) { $0 + $1.items.filter(\.proposed).count }
    }

    /// The notice to float over the screen: the shell's wins over the view's
    /// refusal, which wins over this screen's own confirmation.
    public var notice: Notice? {
        if let appNotice, appNotice != dismissedAppNotice {
            return Notice(appNotice, style: NoticeStyle.forAppNotice(appNotice))
        }
        if let message = snapshot.notice { return Notice(message, style: .error) }
        if let infoNotice { return Notice(infoNotice, style: .info) }
        return nil
    }

    /// An info notice timed out.
    public func dismissNotice() {
        infoNotice = nil
        dismissedAppNotice = appNotice
    }

    /// Routes one key press; returns whether the screen consumed it.
    public func press(key: KeyEquivalent, characters: String, modifiers: EventModifiers, isRepeat: Bool) -> Bool {
        switch DayKeyRouting.route(key: key, characters: characters, modifiers: modifiers,
                                   isRepeat: isRepeat, heldFocused: snapshot.heldFocused) {
        case .pass: return false
        case .swallow: return true
        case .run(let dayKey):
            send(dayKey)
            return true
        }
    }

    /// A click on a strip cell: opens that day, as ←/→ do. A failed template
    /// write shows as the screen's notice.
    public func openDay(_ date: String) {
        appNotice = nil
        infoNotice = nil
        if case .failure(let error) = backend.open(date: date) {
            backend.setNotice(error.message)
        }
        snapshot = backend.snapshot
    }

    /// Re-reads the backend after the shell changed it (open, refresh, notice).
    public func reload() {
        snapshot = backend.snapshot
    }

    /// The notice text, whatever its style.
    public var bannerText: String? { notice?.text }
}

public struct DayScreen: View {
    @ObservedObject var model: DayScreenModel
    @FocusState private var focused: Bool

    public init(model: DayScreenModel) {
        self.model = model
    }

    private var day: DaySnapshot { model.snapshot }

    public var body: some View {
        VStack(spacing: 0) {
            DayHeader(day: day)
            WeekStripView(week: day.week, onOpen: model.openDay)
            HStack(spacing: 0) {
                DayTimelineColumn(day: day)
                // The held panel takes the right-hand column while it owns
                // the keys, as in the original Rust view.
                if day.heldFocused {
                    DayHeldColumn(day: day)
                } else {
                    DayUnplannedColumn(day: day)
                }
            }
            .frame(maxHeight: .infinity)
            .noticeOverlay(model.notice, onDismiss: model.dismissNotice)
            DayFooter(heldFocused: day.heldFocused)
        }
        .background(PaperInk.background)
        .foregroundStyle(PaperInk.text)
        .font(TallyType.sans(12.5))
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(phases: [.down, .repeat]) { press in
            model.press(key: press.key, characters: press.characters, modifiers: press.modifiers,
                        isRepeat: press.phase == .repeat) ? .handled : .ignored
        }
        .onAppear { focused = true }
        .reclaimsFocus($focused)
    }
}

// MARK: - Titles and drags

/// A task title as inline markdown (the shared `InlineMarkdownText`), one
/// line, truncated at the tail like the original `styled_inline` rows.
@MainActor
func dayTitle(_ spans: [InlineSpanModel], size: CGFloat = 12.5, color: Color = PaperInk.text) -> some View {
    InlineMarkdownText(spans, look: .title(size: size, color: color))
}

/// A proposal reads quieter than accepted work: `muted` against `text`.
func dayTitleColor(proposed: Bool) -> Color { proposed ? PaperInk.muted : PaperInk.text }

/// The shared task drag payload (`TaskList.DraggedTask`, `UTType.tallyTask`):
/// the sidebar's Inbox and project rows accept it (`draggable_task`).
func dayDragPayload(_ taskId: DayTaskID, title: String) -> TaskList.DraggedTask {
    TaskList.DraggedTask(id: taskId, title: title)
}

// MARK: - Header

struct DayHeader: View {
    let day: DaySnapshot

    var body: some View {
        ScreenHeader(
            title: L("Day"),
            side: day.dateLabel,
            wip: TaskList.Wip(started: UInt32(max(day.wipStarted, 0)), cap: UInt8(clamping: day.wipCap))
        ) {
            Text(LF("Held {}", String(day.heldCount)))
                .font(TallyType.sans(11))
                .foregroundStyle(day.heldCount == 0 ? PaperInk.muted : PaperInk.text)
                .padding(.horizontal, 9)
                .padding(.vertical, 3)
                .background(Capsule().fill(day.heldFocused ? PaperInk.selected : Color.clear))
                .overlay(Capsule().strokeBorder(day.heldFocused ? PaperInk.accent : PaperInk.border, lineWidth: 1))
        }
    }
}

// MARK: - Timeline

struct DayTimelineColumn: View {
    let day: DaySnapshot

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 8) {
                    if day.timeline.blocks.isEmpty {
                        Text(L("No blocks today. Press n to add the afternoon block."))
                            .font(TallyType.sans(12.5))
                            .foregroundStyle(PaperInk.muted)
                            .padding(20)
                    } else {
                        // The task cursor shows only while the timeline owns the keys.
                        let cursor = day.heldFocused ? nil : day.selectedTask
                        ForEach(day.timeline.blocks) { block in
                            let selected = day.selectedBlock == block.id
                            DayBlockCard(block: block, selected: selected, selectedTask: selected ? cursor : nil)
                                .id(block.id)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, PaperInk.gutter)
                .padding(.top, 6)
                .padding(.bottom, 24)
            }
            .onChange(of: day.selectedBlock) { _, id in
                guard let id else { return }
                withAnimation(.easeOut(duration: 0.15)) { proxy.scrollTo(id) }
            }
        }
        .frame(maxWidth: .infinity)
    }
}

struct DayBlockCard: View {
    let block: DayBlockRow
    let selected: Bool
    let selectedTask: DayTaskID?

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text(block.label)
                    .font(TallyType.cardTitle)
                    .foregroundStyle(PaperInk.text)
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                Spacer(minLength: 0)
                Text(verbatim: "\(block.usedMin) / \(block.capacityMin) min")
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            if block.items.isEmpty {
                Text(L("Nothing planned or proposed."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
            } else {
                ForEach(block.items) { item in
                    DayItemRowView(item: item, kind: block.kind, selected: !item.proposed && selectedTask == item.taskId)
                }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(selected ? PaperInk.selected : PaperInk.surface))
        .overlay(shape.strokeBorder(selected ? PaperInk.accent : PaperInk.border, lineWidth: 1))
    }
}

struct DayItemRowView: View {
    let item: DayItemRow
    let kind: CalendarBlockKind
    let selected: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                // The stripe means the block's kind and nothing else; the ring
                // carries priority and started, the title colour proposed (muted) vs planned (text),
                // and VoiceOver and the tooltip say "proposed" for the proposals.
                Capsule()
                    .fill(CalendarChrome.kindColor(kind))
                    .frame(width: 2, height: 14)
                TaskRing(priority: item.priority, started: item.started, selected: selected)
                dayTitle(item.titleSpans, color: dayTitleColor(proposed: item.proposed))
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(verbatim: "\(item.minutes) min")
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            if !item.explanation.isEmpty {
                DayExplanation(item: item, size: 11.5)
                    .padding(.leading, 10 + TaskRingLook.size + 8)
            }
        }
        .padding(.vertical, 4)
        .padding(.horizontal, 8)
        .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(selected ? PaperInk.hover : Color.clear))
        .contentShape(Rectangle())
        .proposedMark(item.proposed)
        .draggable(dayDragPayload(item.taskId, title: item.title))
    }
}

extension View {
    /// Colour alone must not carry proposed vs planned: VoiceOver reads the
    /// value and sighted users get a tooltip.
    func proposedMark(_ proposed: Bool) -> some View {
        accessibilityValue(proposed ? L("proposed") : "")
            .help(proposed ? L("proposed") : "")
    }
}

// MARK: - Side columns

struct DaySideColumnHeader: View {
    let title: String
    let count: Int

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title.uppercased())
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
            Spacer(minLength: 0)
            Text(String(count))
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
        }
        .padding(.horizontal, 18)
        .padding(.top, 18)
        .padding(.bottom, 12)
    }
}

struct DayUnplannedColumn: View {
    let day: DaySnapshot

    var body: some View {
        ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 0) {
                DaySideColumnHeader(title: L("Not planned"), count: day.timeline.unplanned.count)
                if day.timeline.unplanned.isEmpty {
                    Text(L("Every candidate fits today."))
                        .font(TallyType.sans(12))
                        .foregroundStyle(PaperInk.muted)
                        .padding(.horizontal, 18)
                        .padding(.bottom, 12)
                } else {
                    ForEach(day.timeline.unplanned) { item in
                        DayUnplannedRow(item: item)
                    }
                }
            }
        }
        .frame(width: 280)
        .frame(maxHeight: .infinity)
        .background(PaperInk.panel)
        .overlay(alignment: .leading) { Rectangle().fill(PaperInk.border).frame(width: 1) }
    }
}

/// The planner's reason, with a flag when it cites a hard deadline.
struct DayExplanation: View {
    let item: DayItemRow
    let size: CGFloat

    var body: some View {
        HStack(spacing: 5) {
            if item.hardDeadline { HardDeadlineGlyph() }
            Text(item.explanation)
                .font(TallyType.sans(size))
                .foregroundStyle(PaperInk.muted)
        }
    }
}

struct DayUnplannedRow: View {
    let item: DayItemRow

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                TaskRing(priority: item.priority, started: item.started)
                dayTitle(item.titleSpans, color: dayTitleColor(proposed: item.proposed))
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(verbatim: "\(item.minutes) min")
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            DayExplanation(item: item, size: 11)
                .padding(.leading, TaskRingLook.size + 8)
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(alignment: .bottom) { Rectangle().fill(PaperInk.border).frame(height: 1) }
        .contentShape(Rectangle())
        .proposedMark(item.proposed)
        .draggable(dayDragPayload(item.taskId, title: item.title))
    }
}

struct DayHeldColumn: View {
    let day: DaySnapshot

    var body: some View {
        ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 0) {
                DaySideColumnHeader(title: L("Held"), count: day.held.count)
                if day.held.isEmpty {
                    Text(L("Nothing held. Urgent arrivals wait here."))
                        .font(TallyType.sans(12))
                        .foregroundStyle(PaperInk.muted)
                        .padding(.horizontal, 18)
                } else {
                    ForEach(day.held) { row in
                        DayHeldCard(row: row, selected: day.selectedHeld == row.id)
                    }
                }
                if let preview = day.heldPreview {
                    DayHeldPreviewBox(day: day, preview: preview)
                }
            }
        }
        .frame(width: 320)
        .frame(maxHeight: .infinity)
        .background(PaperInk.panel)
        .overlay(alignment: .leading) { Rectangle().fill(PaperInk.border).frame(width: 1) }
    }
}

struct DayHeldCard: View {
    let row: DayHeldRow
    let selected: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 10) {
                dayTitle(row.titleSpans)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(row.actionLabel)
                    .font(TallyType.sans(10.5))
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            Text(row.detailLabel)
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(selected ? PaperInk.selected : PaperInk.surface))
        .overlay(shape.strokeBorder(selected ? PaperInk.accent : PaperInk.border, lineWidth: 1))
        .contentShape(shape)
        .draggable(dayDragPayload(row.taskId, title: row.title))
        .padding(.horizontal, 14)
        .padding(.bottom, 8)
    }
}

struct DayHeldPreviewBox: View {
    let day: DaySnapshot
    let preview: DayHeldPreview

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        VStack(alignment: .leading, spacing: 6) {
            Text(LF("Swap into {}", preview.targetLabel))
                .font(TallyType.cardTitle)
                .foregroundStyle(PaperInk.text)
                .lineLimit(2)
                .minimumScaleFactor(0.6)
            Text(preview.costLabel)
                .font(TallyType.sans(11.5))
                .foregroundStyle(PaperInk.muted)
            ForEach(preview.rows) { row in
                VStack(alignment: .leading, spacing: 1) {
                    dayTitle(row.titleSpans)
                    Text(verbatim: "\(row.minutes) min → \(row.nextLabel)")
                        .font(TallyType.sans(11))
                        .foregroundStyle(PaperInk.muted)
                }
                .contentShape(Rectangle())
                .draggable(dayDragPayload(row.taskId, title: row.title))
            }
            Text(L("s confirm swap · esc cancel"))
                .font(TallyType.sans(10.5))
                .foregroundStyle(PaperInk.muted)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(shape.fill(PaperInk.selected))
        .overlay(shape.strokeBorder(PaperInk.accent, lineWidth: 1))
        .padding(.horizontal, 14)
        .padding(.top, 10)
        .padding(.bottom, 14)
    }
}

// MARK: - Footer

enum DayHints {
    /// `DAY_FOOTER_HINTS`, translated like `planning_hint`.
    static var day: [String] {
        [L("a accept all"), L("↵ accept block"), L("[ ] block"), L("j k task"), L("u unplan"), L("t kind"),
         L("c commit"), L("n new block"), L("d delete"), L("h held"), L("⌘1 list"), L("esc list")]
    }

    /// `HELD_FOOTER_HINTS`.
    static var held: [String] {
        [L("j k move"), L("s swap"), L("f defer"), L("x dismiss"), L("esc close")]
    }
}

struct DayFooter: View {
    let heldFocused: Bool

    var body: some View {
        DayFlowLayout(spacing: 14, lineSpacing: 6) {
            ForEach(heldFocused ? DayHints.held : DayHints.day, id: \.self) { hint in
                Text(hint)
            }
        }
        .font(TallyType.sans(10.5))
        .foregroundStyle(PaperInk.muted)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, PaperInk.gutter)
        .padding(.vertical, 10)
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
    }
}

/// A left-aligned wrapping row (a flex wrap).
struct DayFlowLayout: Layout {
    var spacing: CGFloat
    var lineSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let rows = arrange(width: width, subviews: subviews)
        let height = rows.reduce(0) { $0 + $1.height } + lineSpacing * CGFloat(max(rows.count - 1, 0))
        let used = rows.map(\.width).max() ?? 0
        return CGSize(width: proposal.width ?? used, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in arrange(width: bounds.width, subviews: subviews) {
            var x = bounds.minX
            for index in row.indices {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: y + (row.height - size.height) / 2), proposal: .unspecified)
                x += size.width + spacing
            }
            y += row.height + lineSpacing
        }
    }

    private struct Row {
        var indices: [Int] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func arrange(width: CGFloat, subviews: Subviews) -> [Row] {
        var rows: [Row] = []
        var current = Row()
        for index in subviews.indices {
            let size = subviews[index].sizeThatFits(.unspecified)
            let needed = current.indices.isEmpty ? size.width : current.width + spacing + size.width
            if needed > width && !current.indices.isEmpty {
                rows.append(current)
                current = Row()
            }
            current.width = current.indices.isEmpty ? size.width : current.width + spacing + size.width
            current.height = max(current.height, size.height)
            current.indices.append(index)
        }
        if !current.indices.isEmpty { rows.append(current) }
        return rows
    }
}
