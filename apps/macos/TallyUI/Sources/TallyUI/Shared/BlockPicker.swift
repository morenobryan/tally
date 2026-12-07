// The block picker: `b` on a task in the list or in triage plans it into a
// Day block. It shows one day's blocks at a time (← → walk the days, from
// today on), each saying whether it can take the task and, when not, why:
// the same rules the core enforces, so a choice it offers is never refused.
// ↑ ↓ move, ↵ plans, esc cancels. A planned task also gets "Not planned".

import SwiftUI

/// Whether a block can take the task (`BlockChoiceStatus`).
public enum BlockChoiceState: Hashable, Sendable {
    /// Room, and the right kind.
    case open
    /// The task is planned here already.
    case current
    /// No room left.
    case full
    /// Committed to another kind of work.
    case wrongKind

    /// Whether choosing it plans the task (or keeps it where it is).
    public var selectable: Bool { self == .open || self == .current }
}

/// One block in the picker.
public struct BlockChoice: Identifiable, Hashable, Sendable {
    public var id: String
    public var startMin: Int
    public var endMin: Int
    public var kind: CalendarBlockKind
    public var flexibility: CalendarFlexibility
    public var usedMin: Int
    public var capacityMin: Int
    public var state: BlockChoiceState
    /// "09:00–11:00 · Deep".
    public var title: String
    /// "30 of 120 min planned", "Full", "Planned here", "Deep work only".
    public var detail: String
    /// Today, and already over.
    public var isOver: Bool

    public init(id: String, startMin: Int, endMin: Int, kind: CalendarBlockKind,
                flexibility: CalendarFlexibility = .committed, usedMin: Int = 0, capacityMin: Int,
                state: BlockChoiceState, title: String, detail: String, isOver: Bool = false) {
        self.id = id
        self.startMin = startMin
        self.endMin = endMin
        self.kind = kind
        self.flexibility = flexibility
        self.usedMin = usedMin
        self.capacityMin = capacityMin
        self.state = state
        self.title = title
        self.detail = detail
        self.isOver = isOver
    }
}

/// One day of blocks.
public struct BlockChoiceDay: Hashable, Sendable {
    public var date: DetailsDate
    /// "Today, Monday 7 December".
    public var dateLabel: String
    public var isPast: Bool
    public var blocks: [BlockChoice]
    /// Where the task is planned now ("Today 09:00"), on any day.
    public var currentLabel: String?

    public init(date: DetailsDate, dateLabel: String, isPast: Bool = false, blocks: [BlockChoice] = [],
                currentLabel: String? = nil) {
        self.date = date
        self.dateLabel = dateLabel
        self.isPast = isPast
        self.blocks = blocks
        self.currentLabel = currentLabel
    }
}

/// Planning a task into a block, over the bridge (or a mock).
@MainActor
public protocol BlockPlanService: AnyObject {
    /// The controller's today.
    var today: DetailsDate { get }
    /// `task`'s choices among the blocks on `date`.
    func blockChoices(taskID: String, date: DetailsDate) -> BlockChoiceDay
    /// Plans the task into the block; the refusal, if any.
    func planTask(_ taskID: String, into blockID: String) -> String?
    /// Takes the task out of its block; the refusal, if any.
    func unplanTask(_ taskID: String) -> String?
}

/// The picker's state for one task. `onDone` runs after the plan changed;
/// `onCancel` when it closes without a change.
@MainActor
@Observable
public final class BlockPickerModel: Identifiable {
    /// A row: a block, or "Not planned" for a planned task.
    public enum Entry: Hashable, Sendable {
        case block(BlockChoice)
        case unplan
    }

    public let id = UUID()
    public let taskID: String
    @ObservationIgnored let service: BlockPlanService
    @ObservationIgnored public var onDone: () -> Void = {}
    @ObservationIgnored public var onCancel: () -> Void = {}

    public private(set) var day: BlockChoiceDay
    /// The highlighted entry.
    public private(set) var cursor: Int = 0
    /// Why ↵ did nothing, until the next move.
    public private(set) var error: String?

    public init(taskID: String, service: BlockPlanService) {
        self.taskID = taskID
        self.service = service
        day = service.blockChoices(taskID: taskID, date: service.today)
        cursor = Self.startCursor(in: day)
    }

    public var entries: [Entry] {
        day.blocks.map(Entry.block) + (day.currentLabel != nil ? [.unplan] : [])
    }

    /// Whether ← may go back a day: never before today.
    public var canGoBack: Bool { day.date > service.today }

    /// The task's own block when it is on this day, else the first block
    /// that can take it and is not over, else the first.
    private static func startCursor(in day: BlockChoiceDay) -> Int {
        if let current = day.blocks.firstIndex(where: { $0.state == .current }) { return current }
        if let open = day.blocks.firstIndex(where: { $0.state == .open && !$0.isOver }) { return open }
        return 0
    }

    // MARK: Actions

    /// ← / →: the previous or next day.
    public func shiftDay(_ days: Int) {
        let target = day.date.adding(days: days)
        guard target >= service.today else { return }
        day = service.blockChoices(taskID: taskID, date: target)
        cursor = Self.startCursor(in: day)
        error = nil
    }

    /// ↑ / ↓, clamped.
    public func move(_ delta: Int) {
        let count = entries.count
        guard count > 0 else { return }
        cursor = min(max(cursor + delta, 0), count - 1)
        error = nil
    }

    /// ↵: the highlighted entry.
    public func submit() {
        let all = entries
        // An empty day already says so above the rows.
        guard all.indices.contains(cursor) else { return }
        choose(all[cursor])
    }

    /// A click or ↵ on an entry.
    public func choose(_ entry: Entry) {
        if let index = entries.firstIndex(of: entry) { cursor = index }
        switch entry {
        case let .block(block):
            switch block.state {
            case .current: onCancel()
            case .full: error = L("That block has no room for this task. Pick another block or make it longer.")
            case .wrongKind:
                error = L("That block is committed to another kind of work. Pick another block or make it flexible.")
            case .open: apply(service.planTask(taskID, into: block.id))
            }
        case .unplan:
            apply(service.unplanTask(taskID))
        }
    }

    public func cancel() { onCancel() }

    private func apply(_ refusal: String?) {
        if let refusal {
            error = refusal
            day = service.blockChoices(taskID: taskID, date: day.date)
            return
        }
        onDone()
    }
}

/// The picker's face.
public struct BlockPickerView: View {
    @Bindable var model: BlockPickerModel
    @FocusState private var focused: Bool

    public init(model: BlockPickerModel) {
        self.model = model
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(L("Plan into a block"))
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
                .textCase(.uppercase)
            dayHeader
            if let current = model.day.currentLabel {
                Text(LF("Planned now: {}", current))
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
            }
            rows
            Text(model.error ?? L("← → day · ↑ ↓ choose · ↵ plan"))
                .font(TallyType.meta)
                .foregroundStyle(model.error != nil ? PaperInk.danger : PaperInk.muted)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(14)
        .frame(width: 300)
        .background(PaperInk.surface)
        .focusable()
        .focusEffectDisabled()
        .focused($focused)
        .onKeyPress(.upArrow) { model.move(-1); return .handled }
        .onKeyPress(.downArrow) { model.move(1); return .handled }
        .onKeyPress(.leftArrow) { model.shiftDay(-1); return .handled }
        .onKeyPress(.rightArrow) { model.shiftDay(1); return .handled }
        .onKeyPress(.return) { model.submit(); return .handled }
        .onKeyPress(.escape) { model.cancel(); return .handled }
        .onKeyPress(characters: CharacterSet(charactersIn: "jkhl")) { press in
            switch press.characters {
            case "j": model.move(1)
            case "k": model.move(-1)
            case "h": model.shiftDay(-1)
            default: model.shiftDay(1)
            }
            return .handled
        }
        .onAppear { DispatchQueue.main.async { focused = true } }
    }

    private var dayHeader: some View {
        HStack {
            Button { model.shiftDay(-1) } label: {
                TallyIcon("tabler:chevron-left", size: 14, color: model.canGoBack ? PaperInk.muted : PaperInk.border)
            }
            .buttonStyle(.plain)
            .disabled(!model.canGoBack)
            .accessibilityLabel(L("Previous day"))
            Spacer()
            Text(model.day.dateLabel)
                .font(TallyType.sans(13, weight: .medium))
                .foregroundStyle(PaperInk.text)
                .lineLimit(1)
            Spacer()
            Button { model.shiftDay(1) } label: { TallyIcon("tabler:chevron-right", size: 14, color: PaperInk.muted) }
                .buttonStyle(.plain)
                .accessibilityLabel(L("Next day"))
        }
    }

    @ViewBuilder private var rows: some View {
        let entries = model.entries
        if model.day.blocks.isEmpty {
            Text(L("No blocks on this day. Try another day."))
                .font(TallyType.body)
                .foregroundStyle(PaperInk.muted)
                .padding(.vertical, 6)
        }
        VStack(spacing: 2) {
            ForEach(Array(entries.enumerated()), id: \.element) { index, entry in
                BlockPickerRow(entry: entry, highlighted: index == model.cursor) { model.choose(entry) }
            }
        }
    }
}

private struct BlockPickerRow: View {
    let entry: BlockPickerModel.Entry
    let highlighted: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 8) {
            RoundedRectangle(cornerRadius: 1.5)
                .fill(tint)
                .frame(width: 3, height: 26)
            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(TallyType.sans(13, weight: .medium))
                    .foregroundStyle(enabled ? textColor : PaperInk.muted)
                Text(detail)
                    .font(TallyType.meta)
                    .foregroundStyle(highlighted ? PaperInk.selectedText.opacity(0.75) : PaperInk.muted)
            }
            Spacer(minLength: 0)
            if case let .block(block) = entry, block.state == .current {
                TallyIcon("tabler:check", size: 13, color: highlighted ? PaperInk.selectedText : PaperInk.accent)
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(highlighted ? PaperInk.selected : hovering ? PaperInk.hover : .clear,
                    in: RoundedRectangle(cornerRadius: 6))
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .onTapGesture(perform: action)
        .opacity(enabled ? 1 : 0.6)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }

    private var enabled: Bool {
        switch entry {
        case let .block(block): block.state.selectable
        case .unplan: true
        }
    }

    private var textColor: Color { highlighted ? PaperInk.selectedText : PaperInk.text }

    private var tint: Color {
        switch entry {
        case let .block(block): CalendarChrome.kindColor(block.kind)
        case .unplan: PaperInk.border
        }
    }

    private var title: String {
        switch entry {
        case let .block(block): block.title
        case .unplan: L("Not planned")
        }
    }

    private var detail: String {
        switch entry {
        case let .block(block): block.isOver ? block.detail + " · " + L("already over") : block.detail
        case .unplan: L("Take it out of its block")
        }
    }
}
