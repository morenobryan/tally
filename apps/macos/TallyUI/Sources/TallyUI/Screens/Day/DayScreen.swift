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
    /// The kind the core gave `appNotice`; nil means guess from the text.
    @Published public var appNoticeStyle: NoticeStyle = .error
    @Published public var appNotice: String? {
        didSet { if appNotice == nil { dismissedAppNotice = nil } }
    }
    /// A confirmation this screen posted itself ("Accepted 3 · ⌘Z").
    @Published public private(set) var infoNotice: String?
    /// The shell notice the user already dismissed (info notices time out).
    @Published private var dismissedAppNotice: String?
    /// Called when an info notice timed out: the shell drops its notice so an
    /// identical later one is a new message.
    public var onDismissAppNotice: () -> Void = {}
    /// Called for `DayAction.leave` (the shell shows the list).
    public var onLeave: () -> Void
    /// Called for `DayAction.changed`: the vault changed, so the app
    /// refreshes the sidebar counts and the other screens.
    public var onChanged: () -> Void = {}
    /// The block editor, while open (`e` or a double-click on a block).
    @Published public private(set) var blockEditor: BlockEditorModel?

    public init(backend: DayBackend, onLeave: @escaping () -> Void = {}) {
        self.backend = backend
        self.snapshot = backend.snapshot
        self.onLeave = onLeave
    }

    /// `apply_day`: clears the shell notice, forwards the key, follows the answer.
    @discardableResult
    public func send(_ key: DayKey) -> DayAction? {
        clearNotices()
        let accepted = acceptedCount(for: key)
        let placing = key == .placeTask ? placement() : nil
        let action = backend.handle(key)
        adoptSnapshot()
        switch action {
        case .leave: onLeave()
        case .changed:
            if accepted > 0 { infoNotice = LN(accepted, "Accepted {} task · ⌘Z", "Accepted {} tasks · ⌘Z") }
            if let placing { infoNotice = Self.placeNotice(placing, after: snapshot) }
            onChanged()
        case nil: break
        }
        return action
    }

    // MARK: Block editor and template

    /// `e`: the editor for the selected block; a double-click names its block.
    /// A past day is read-only, so nothing opens there.
    public func openBlockEditor(_ id: DayBlockID? = nil) {
        guard !snapshot.isPast, let id = id ?? snapshot.selectedBlock,
              let block = snapshot.timeline.blocks.first(where: { $0.id == id }) else { return }
        clearNotices()
        let editor = BlockEditorModel(block: block)
        editor.onApply = { [weak self, weak editor] range, kind, flexibility in
            guard let self, let editor, self.blockEditor === editor else { return }
            let action = self.backend.editBlock(editor.blockID, start: range.start, end: range.end,
                                                kind: kind, flexibility: flexibility)
            self.adoptSnapshot()
            if action == nil, let refusal = self.snapshot.notice {
                // Keep the editor open on the refusal; the banner would repeat it.
                editor.refuse(refusal)
                self.backend.setNotice(nil)
                self.adoptSnapshot()
                return
            }
            self.blockEditor = nil
            if action == .changed { self.onChanged() }
        }
        editor.onCancel = { [weak self] in self?.closeBlockEditor() }
        blockEditor = editor
    }

    public func closeBlockEditor() { blockEditor = nil }

    /// "Save as template": for this weekday, or every weekday.
    public func saveTemplate(everyWeekday: Bool) {
        clearNotices()
        let action = backend.saveTemplate(everyWeekday: everyWeekday)
        adoptSnapshot()
        if action == .changed, let confirmation = snapshot.notice {
            // A confirmation, not a refusal: show it as one.
            backend.setNotice(nil)
            adoptSnapshot()
            infoNotice = confirmation
        }
    }

    // MARK: Drag and drop

    /// A task dropped on a block card: plans it there. Returns whether it
    /// planned, so the drop animates back on a refusal.
    @discardableResult
    public func dropTask(_ task: DayTaskID, on block: DayBlockID) -> Bool {
        guard !snapshot.isPast else { return false }
        let alreadyThere = snapshot.timeline.blocks.first { $0.id == block }?
            .items.contains { $0.taskId == task && !$0.proposed } ?? false
        if alreadyThere { return false }
        clearNotices()
        let action = backend.planTask(task, into: block)
        adoptSnapshot()
        guard action == .changed else { return false }
        infoNotice = L("Planned · ⌘Z")
        onChanged()
        return true
    }

    /// A planned task dropped on the Not planned lane: unplans it.
    @discardableResult
    public func dropTaskOnUnplanned(_ task: DayTaskID) -> Bool {
        guard !snapshot.isPast else { return false }
        let planned = snapshot.timeline.blocks.contains { $0.items.contains { $0.taskId == task && !$0.proposed } }
        guard planned else { return false }
        clearNotices()
        let action = backend.unplanTask(task)
        adoptSnapshot()
        guard action == .changed else { return false }
        infoNotice = L("Unplanned · ⌘Z")
        onChanged()
        return true
    }

    /// Whether "Save as template" makes sense: a day with blocks.
    public var canSaveTemplate: Bool { !snapshot.timeline.blocks.isEmpty }

    /// `+` and `−`: moves the WIP cap through the backend, as the List does.
    public func adjustWipCap(_ delta: Int8) {
        clearNotices()
        let action = backend.adjustWipCap(delta)
        adoptSnapshot()
        if action == .changed { onChanged() }
    }

    /// What a place is about to do: the task, and the tasks the proposal holds now.
    struct Placement {
        var taskId: DayTaskID
        var title: String
        var proposed: Set<DayTaskID>
    }

    private func placement() -> Placement? {
        guard snapshot.unplannedFocused, let id = snapshot.selectedUnplanned,
              let row = snapshot.timeline.unplanned.first(where: { $0.taskId == id }) else { return nil }
        let proposed = snapshot.timeline.blocks.flatMap(\.items).filter(\.proposed).map(\.taskId)
        return Placement(taskId: id, title: row.title, proposed: Set(proposed))
    }

    /// The confirmation after ↵ place: where the task went, and which proposed
    /// task, if any, it displaced to Not planned.
    static func placeNotice(_ placing: Placement, after day: DaySnapshot) -> String {
        let block = day.timeline.blocks.first { $0.items.contains { $0.taskId == placing.taskId && !$0.proposed } }
        let when = block.map { DayBlockHeading.parts($0.label).time } ?? ""
        let displaced = day.timeline.unplanned.filter { placing.proposed.contains($0.taskId) }
        guard let first = displaced.first else {
            return LF("Placed '{}' in {}. ⌘Z undoes.", placing.title, when)
        }
        if displaced.count == 1 {
            return LF("Placed '{}' in {}. '{}' moved to Not planned. ⌘Z undoes.", placing.title, when, first.title)
        }
        return LF("Placed '{}' in {}. '{}' and {} more moved to Not planned. ⌘Z undoes.", placing.title, when, first.title,
                  String(displaced.count - 1))
    }

    /// A click on a Not planned row selects it: the lane takes the keys and the cursor moves there.
    public func selectUnplanned(_ taskId: DayTaskID) {
        guard !snapshot.isPast, snapshot.timeline.unplanned.contains(where: { $0.taskId == taskId }) else { return }
        if !snapshot.unplannedFocused { send(.focusUnplanned) }
        guard snapshot.unplannedFocused else { return }
        for _ in snapshot.timeline.unplanned {
            guard snapshot.selectedUnplanned != taskId else { break }
            let rows = snapshot.timeline.unplanned.map(\.taskId)
            let current = snapshot.selectedUnplanned.flatMap { rows.firstIndex(of: $0) } ?? 0
            let target = rows.firstIndex(of: taskId) ?? current
            send(target > current ? .nextUnplanned : .prevUnplanned)
        }
    }

    // MARK: Pointer
    //
    // Clicks and context menus act through the keys: they move the cursor to
    // what was clicked with the same cursor keys, then send the action's key,
    // so a click and a press share every rule, refusal and undo step.

    /// Steps the cursor with `forward` / `back` until `current()` is `target`
    /// in `order`, stopping when a step no longer moves it.
    private func walk<ID: Equatable>(to target: ID, in order: [ID], current: () -> ID?,
                                     forward: DayKey, back: DayKey) -> Bool {
        guard let goal = order.firstIndex(of: target) else { return false }
        for _ in 0...order.count {
            let now = current()
            if now == target { return true }
            let index = now.flatMap { order.firstIndex(of: $0) } ?? -1
            send(goal > index ? forward : back)
            if current() == now { break }
        }
        return current() == target
    }

    /// A click on a block card: the timeline takes the keys, the cursor moves there.
    @discardableResult
    public func selectBlock(_ id: DayBlockID) -> Bool {
        guard !snapshot.isPast, snapshot.timeline.blocks.contains(where: { $0.id == id }) else { return false }
        if snapshot.heldFocused { send(.holdSelected) }
        if snapshot.unplannedFocused { send(.focusUnplanned) }
        return walk(to: id, in: snapshot.timeline.blocks.map(\.id), current: { snapshot.selectedBlock },
                    forward: .nextBlock, back: .prevBlock)
    }

    /// A click on a planned task: its block, then the task cursor.
    @discardableResult
    public func selectTask(_ task: DayTaskID, in block: DayBlockID) -> Bool {
        guard selectBlock(block),
              let row = snapshot.timeline.blocks.first(where: { $0.id == block }) else { return false }
        let planned = row.items.filter { !$0.proposed }.map(\.taskId)
        return walk(to: task, in: planned, current: { snapshot.selectedTask }, forward: .nextTask, back: .prevTask)
    }

    /// A click on a held card: the held lane takes the keys, the cursor moves there.
    @discardableResult
    public func selectHeld(_ id: DayHeldID) -> Bool {
        guard snapshot.held.contains(where: { $0.id == id }) else { return false }
        if !snapshot.heldFocused { send(.holdSelected) }
        guard snapshot.heldFocused else { return false }
        return walk(to: id, in: snapshot.held.map(\.id), current: { snapshot.selectedHeld },
                    forward: .nextHeld, back: .prevHeld)
    }

    /// A block's menu item: selects the block, then sends `key`.
    public func blockAction(_ id: DayBlockID, _ key: DayKey) {
        if selectBlock(id) { send(key) }
    }

    /// A held card's menu item (swap, defer, dismiss).
    public func heldAction(_ id: DayHeldID, _ key: DayKey) {
        if selectHeld(id) { send(key) }
    }

    /// "Place" on a Not planned row (its menu, or a double-click).
    public func placeUnplanned(_ task: DayTaskID) {
        selectUnplanned(task)
        if snapshot.unplannedFocused, snapshot.selectedUnplanned == task { send(.placeTask) }
    }

    /// The block menu's kind and flexibility: the editor's one write with only
    /// that field changed.
    public func setBlock(_ id: DayBlockID, kind: CalendarBlockKind? = nil, flexibility: CalendarFlexibility? = nil) {
        guard !snapshot.isPast, let block = snapshot.timeline.blocks.first(where: { $0.id == id }) else { return }
        clearNotices()
        let action = backend.editBlock(id, start: block.startMin, end: block.endMin, kind: kind ?? block.kind,
                                       flexibility: flexibility ?? block.flexibility)
        adoptSnapshot()
        if action == .changed { onChanged() }
    }

    /// Whether any block holds proposals ("Accept all" has work).
    public var hasProposals: Bool {
        snapshot.timeline.blocks.contains { $0.items.contains(where: \.proposed) }
    }

    /// What the timeline's pointer gestures call.
    var pointer: DayPointer {
        DayPointer(
            send: { [weak self] in self?.send($0) },
            selectBlock: { [weak self] in self?.selectBlock($0) },
            selectTask: { [weak self] in self?.selectTask($0, in: $1) },
            block: { [weak self] in self?.blockAction($0, $1) },
            setBlock: { [weak self] in self?.setBlock($0, kind: $1, flexibility: $2) },
            unplan: { [weak self] in self?.dropTaskOnUnplanned($0) },
            selectHeld: { [weak self] in self?.selectHeld($0) },
            held: { [weak self] in self?.heldAction($0, $1) },
            place: { [weak self] in self?.placeUnplanned($0) }
        )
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
            return Notice(appNotice, style: appNoticeStyle)
        }
        // A past day refusing an edit is information, not an error.
        if let message = snapshot.notice { return Notice(message, style: snapshot.isPast ? .info : .error) }
        if let infoNotice { return Notice(infoNotice, style: .info) }
        return nil
    }

    /// An info notice timed out.
    public func dismissNotice() {
        infoNotice = nil
        dismissedAppNotice = appNotice
        if appNotice != nil { onDismissAppNotice() }
    }

    /// A click on a tab of the right-hand column. The lanes swap through the
    /// same key as `h`, so a click on the tab already shown does nothing.
    public func showSideTab(_ tab: DaySideTab) {
        guard DaySideTab.active(in: snapshot) != tab else {
            // A click on the Not planned tab already shown gives the lane the keys, as `p` does.
            if tab == .notPlanned, !snapshot.isPast { send(.focusUnplanned) }
            return
        }
        send(.holdSelected)
    }

    /// Routes one key press; returns whether the screen consumed it.
    public func press(key: KeyEquivalent, characters: String, modifiers: EventModifiers, isRepeat: Bool) -> Bool {
        switch DayKeyRouting.route(key: key, characters: characters, modifiers: modifiers,
                                   isRepeat: isRepeat, heldFocused: snapshot.heldFocused,
                                   unplannedFocused: snapshot.unplannedFocused) {
        case .pass: return false
        case .swallow: return true
        case .run(let dayKey):
            send(dayKey)
            return true
        case .adjustWip(let delta):
            adjustWipCap(delta)
            return true
        case .today:
            // Like ←/→ (`step_day`), `g` leaves an open swap preview alone.
            if snapshot.heldPreview == nil { openDay(backend.todayDate) }
            return true
        case .editBlock:
            openBlockEditor()
            return true
        }
    }

    /// A click on a strip cell: opens that day, as ←/→ do. A failed template
    /// write shows as the screen's notice.
    public func openDay(_ date: String) {
        clearNotices()
        if case .failure(let error) = backend.open(date: date) {
            backend.setNotice(error.message)
        }
        adoptSnapshot()
    }

    /// Re-reads the backend after the shell changed it (open, refresh, notice).
    public func reload() {
        adoptSnapshot()
    }

    /// Takes the backend's snapshot when it differs: an equal one would
    /// still redraw the whole screen.
    private func adoptSnapshot() {
        let next = backend.snapshot
        if next != snapshot { snapshot = next }
    }

    /// Takes the shell's notice when it differs, for the same reason.
    public func setAppNotice(_ text: String?, style: NoticeStyle) {
        if appNotice != text { appNotice = text }
        if appNoticeStyle != style { appNoticeStyle = style }
    }

    /// Drops the notices before a new action, publishing only real changes.
    private func clearNotices() {
        if appNotice != nil { appNotice = nil }
        if infoNotice != nil { infoNotice = nil }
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
            DayHeader(day: day, adjust: model.adjustWipCap)
            if DayAllDayLine.isShown(allDay: day.timeline.allDay) {
                DayAllDayLine(label: day.timeline.allDayLabel, titles: day.timeline.allDay)
            }
            WeekStripView(week: day.week, onOpen: model.openDay)
            HStack(spacing: 0) {
                DayTimelineColumn(
                    day: day,
                    onAdd: { model.send(.newBlock) },
                    editor: Binding(get: { model.blockEditor }, set: { if $0 == nil { model.closeBlockEditor() } }),
                    onEdit: { model.openBlockEditor($0) },
                    onSaveTemplate: model.canSaveTemplate && !day.isPast ? { model.saveTemplate(everyWeekday: $0) } : nil,
                    onDropTask: { model.dropTask($0, on: $1) },
                    pointer: model.pointer
                )
                // The held panel takes the right-hand column while it owns
                // the keys, as in the original Rust view. Both lanes name
                // themselves in a tab pair, so the swap is never silent.
                if day.heldFocused {
                    DayHeldColumn(day: day, onTab: model.showSideTab, pointer: model.pointer)
                } else {
                    DayUnplannedColumn(day: day, onTab: model.showSideTab, onSelect: model.selectUnplanned,
                                       onDropTask: { model.dropTaskOnUnplanned($0) }, pointer: model.pointer)
                }
            }
            .frame(maxHeight: .infinity)
            .noticeOverlay(model.notice, onDismiss: model.dismissNotice)
            KeyFooter(hints: FooterHints.day(day))
        }
        .background(PaperInk.background)
        .foregroundStyle(PaperInk.text)
        .font(TallyType.sans(13))
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(phases: [.down, .repeat]) { press in
            // The block editor's field owns the keys while it is open.
            guard model.blockEditor == nil else { return .ignored }
            return model.press(key: press.key, characters: press.characters, modifiers: press.modifiers,
                               isRepeat: press.phase == .repeat) ? .handled : .ignored
        }
        .onChange(of: model.blockEditor == nil) { _, closed in
            if closed { focused = true }
        }
        .onAppear { focused = true }
        .reclaimsFocus($focused)
    }
}

/// The Day screen's mouse routes (`DayScreenModel.pointer`). The defaults do
/// nothing, so the gallery and tests can draw the views without a model.
struct DayPointer {
    var send: (DayKey) -> Void = { _ in }
    var selectBlock: (DayBlockID) -> Void = { _ in }
    var selectTask: (DayTaskID, DayBlockID) -> Void = { _, _ in }
    var block: (DayBlockID, DayKey) -> Void = { _, _ in }
    var setBlock: (DayBlockID, CalendarBlockKind?, CalendarFlexibility?) -> Void = { _, _, _ in }
    var unplan: (DayTaskID) -> Void = { _ in }
    var selectHeld: (DayHeldID) -> Void = { _ in }
    var held: (DayHeldID, DayKey) -> Void = { _, _ in }
    var place: (DayTaskID) -> Void = { _ in }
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
    /// The "Held 2" capsule is gone: it looked like a button and repeated the
    /// Held tab's count, so the tab is the one place the count lives.
    static let showsHeldPill = false

    let day: DaySnapshot
    /// The compact gauge's cap adjustment (`DayScreen.adjustWipCap`).
    var adjust: ((Int8) -> Void)?

    /// No Now strip on Day, so the header's title row draws the compact gauge.
    var header: ScreenHeader<ScreenTitle, EmptyView> {
        ScreenHeader(
            title: L("Day"),
            side: day.dateLabel,
            wip: TaskList.Wip(started: UInt32(max(day.wipStarted, 0)), cap: UInt8(clamping: day.wipCap)),
            onAdjustWip: adjust
        )
    }

    var body: some View { header }
}

/// The empty day's copy: it names the weekday (never "today" or "afternoon",
/// which are wrong on a Saturday or a past day) and offers the add action.
enum DayEmptyCopy {
    static var addLabel: String { L("Add a block") }

    static func offersAdd(isPast: Bool) -> Bool { !isPast }

    static func text(date: String, isPast: Bool) -> String {
        let weekday = weekdayName(date)
        return isPast ? LF("Nothing was planned for {}.", weekday) : LF("Nothing planned for {}.", weekday)
    }

    /// "Saturday" / "sábado" for an ISO date, in the app language.
    static func weekdayName(_ iso: String) -> String {
        DayDateFormat.string(iso, .weekday) ?? iso
    }
}

/// The block heading: the time range is the heading, the kind and flexibility
/// ride beside it, quieter. A heading must not outweigh the tasks under it.
enum DayBlockHeading {
    static let timeSize: CGFloat = 16
    static let detailSize: CGFloat = 12

    /// "09:00–11:00 · Deep · Committed" -> ("09:00–11:00", "Deep · Committed").
    static func parts(_ label: String) -> (time: String, detail: String) {
        guard let range = label.range(of: " · ") else { return (label, "") }
        return (String(label[..<range.lowerBound]), String(label[range.upperBound...]))
    }
}

// MARK: - Timeline

/// Which way the running block lies when it is scrolled out of view.
enum DayNowCue {
    enum Direction: Equatable { case up, down }

    /// `frame` is the block's frame in the scroll content's visible space; nil when unknown.
    /// A block that shows at all (even partly) needs no cue.
    static func direction(frame: CGRect?, viewport: CGFloat) -> Direction? {
        guard let frame, viewport > 0 else { return nil }
        if frame.maxY <= 0 { return .up }
        if frame.minY >= viewport { return .down }
        return nil
    }

    /// The strip the cue lives in, above or below the scroll view, so it never covers a row.
    static let stripHeight: CGFloat = 28

    static func label(_ direction: Direction) -> String {
        direction == .up ? L("↑ Now") : L("↓ Now")
    }
}

private struct NowFrameKey: PreferenceKey {
    static let defaultValue: CGRect? = nil
    static func reduce(value: inout CGRect?, nextValue: () -> CGRect?) { value = value ?? nextValue() }
}

struct DayTimelineColumn: View {
    let day: DaySnapshot
    var onAdd: () -> Void = {}
    /// The open block editor, shown as a popover on its block's card.
    var editor: Binding<BlockEditorModel?> = .constant(nil)
    /// A double-click on a block's card.
    var onEdit: (DayBlockID) -> Void = { _ in }
    /// "Save as template" (true: every weekday); nil hides the menu.
    var onSaveTemplate: ((Bool) -> Void)?
    /// A task dropped on a block card; returns whether it planned.
    var onDropTask: ((DayTaskID, DayBlockID) -> Bool)?
    /// Clicks and context menus.
    var pointer = DayPointer()
    @State private var nowFrame: CGRect?
    /// The block card a drag is over.
    @State private var dropTarget: DayBlockID?
    @State private var viewport: CGFloat = 0

    private var nowBlock: DayBlockRow? {
        day.timeline.blocks.first { DayBlockTiming.status(of: $0, nowMinute: day.nowMinute) == .current }
    }

    var body: some View {
        ScrollViewReader { proxy in
            VStack(spacing: 0) {
            nowCue(.up, proxy)
            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 8) {
                    if day.timeline.blocks.isEmpty {
                        // The column already pads by the gutter, so the copy sits on it.
                        VStack(alignment: .leading, spacing: 10) {
                            Text(DayEmptyCopy.text(date: day.date, isPast: day.isPast))
                                .font(TallyType.sans(13))
                                .foregroundStyle(PaperInk.muted)
                            if DayEmptyCopy.offersAdd(isPast: day.isPast) {
                                Button(action: onAdd) {
                                    HStack(spacing: 6) {
                                        Text(DayEmptyCopy.addLabel)
                                        Text(verbatim: "n").foregroundStyle(PaperInk.muted)
                                    }
                                    .font(TallyType.sans(12, weight: .semibold))
                                    .foregroundStyle(PaperInk.link)
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 5)
                                    .overlay(Capsule().strokeBorder(PaperInk.link, lineWidth: 1))
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(DayEmptyCopy.addLabel)
                            }
                        }
                        .padding(.top, 12)
                    } else if !day.isPast {
                        DayTimelineToolbar(day: day, pointer: pointer, onSaveTemplate: onSaveTemplate)
                    }
                    // The task cursor shows only while the timeline owns the keys.
                    let cursor = day.heldFocused ? nil : day.selectedTask
                    // Events between the cards (or under the empty day's copy) ride
                    // among them; they never take the cursor or a drop.
                    ForEach(Self.lines(blocks: day.timeline.blocks, gaps: day.timeline.gapEvents)) { line in
                        switch line {
                        case .gap(let row, _):
                            DayGapEventRow(row: row)
                        case .block(let block):
                            let selected = day.selectedBlock == block.id
                            DayBlockCard(block: block, selected: selected, selectedTask: selected ? cursor : nil,
                                         quiet: day.unplannedFocused, isPast: day.isPast,
                                         timing: DayBlockTiming.status(of: block, nowMinute: day.nowMinute),
                                         pointer: pointer, onEdit: onEdit)
                                .id(block.id)
                                .onTapGesture(count: 2) { onEdit(block.id) }
                                .onTapGesture { pointer.selectBlock(block.id) }
                                .contextMenu {
                                    if !day.isPast {
                                        DayBlockMenu(block: block, day: day, pointer: pointer, onEdit: onEdit)
                                    }
                                }
                                .overlay {
                                    if dropTarget == block.id {
                                        RoundedRectangle(cornerRadius: DayBlockCard.radius, style: .continuous)
                                            .strokeBorder(PaperInk.accent, lineWidth: 2)
                                    }
                                }
                                .dropDestination(for: TaskList.DraggedTask.self) { items, _ in
                                    dropTarget = nil
                                    guard let task = items.first, let onDropTask, !day.isPast else { return false }
                                    return onDropTask(task.id, block.id)
                                } isTargeted: { over in
                                    guard !day.isPast, onDropTask != nil else { return }
                                    if over { dropTarget = block.id } else if dropTarget == block.id { dropTarget = nil }
                                }
                                .popover(item: Binding(
                                    get: { editor.wrappedValue?.blockID == block.id ? editor.wrappedValue : nil },
                                    set: { if $0 == nil { editor.wrappedValue = nil } }
                                ), arrowEdge: .trailing) { model in
                                    BlockEditorView(model: model)
                                }
                                .background {
                                    if block.id == nowBlock?.id {
                                        GeometryReader { g in
                                            Color.clear.preference(key: NowFrameKey.self, value: g.frame(in: .named("dayScroll")))
                                        }
                                    }
                                }
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, PaperInk.gutter)
                .padding(.top, 6)
                .padding(.bottom, 24)
            }
            .coordinateSpace(name: "dayScroll")
            .onPreferenceChange(NowFrameKey.self) { nowFrame = $0 }
            .background(GeometryReader { g in
                Color.clear.onAppear { viewport = g.size.height }.onChange(of: g.size.height) { _, h in viewport = h }
            })
            .onChange(of: day.selectedBlock) { _, id in
                guard let id else { return }
                withAnimation(.easeOut(duration: 0.15)) { proxy.scrollTo(id) }
            }
            // Opened on the running block: bring it into view, not only moves of the cursor.
            .onAppear {
                guard let id = day.selectedBlock else { return }
                DispatchQueue.main.async { proxy.scrollTo(id, anchor: .center) }
            }
            nowCue(.down, proxy)
            }
        }
        .frame(maxWidth: .infinity)
    }
}

/// "Save as template ▾": the shown day's blocks become the template for its
/// weekday, or for every weekday. Days that already have blocks keep them.
struct DayTemplateMenu: View {
    let date: String
    let save: (Bool) -> Void

    var body: some View {
        HStack {
            Spacer(minLength: 0)
            Menu {
                Button(LF("For every {}", DayEmptyCopy.weekdayName(date))) { save(false) }
                Button(L("For every weekday (Monday to Friday)")) { save(true) }
            } label: {
                Text(L("Save as template"))
                    .font(TallyType.caption)
                    .foregroundStyle(PaperInk.muted)
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .help(L("Use this day's blocks for days that have none yet"))
        }
    }
}

extension DayTimelineColumn {
    @ViewBuilder
    fileprivate func nowCue(_ wanted: DayNowCue.Direction, _ proxy: ScrollViewProxy) -> some View {
        if DayNowCue.direction(frame: nowFrame, viewport: viewport) == wanted, let id = nowBlock?.id {
            Button {
                withAnimation(.easeOut(duration: 0.2)) { proxy.scrollTo(id, anchor: .center) }
            } label: {
                Text(DayNowCue.label(wanted))
                    .font(TallyType.sans(11, weight: .semibold))
                    .foregroundStyle(PaperInk.link)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 3)
                    .background(Capsule().fill(PaperInk.surface))
                    .overlay(Capsule().strokeBorder(PaperInk.link, lineWidth: 1))
            }
            .buttonStyle(.plain)
            .frame(maxWidth: .infinity)
            .frame(height: DayNowCue.stripHeight)
            .help(L("Jump to the running block"))
            .accessibilityLabel(L("Jump to the running block"))
        }
    }
}

struct DayBlockCard: View {
    /// "proposed · ↵ accept" on the selected block, "proposed" on the others, only
    /// when the block holds proposals.
    /// A read-only past day offers nothing to accept, so its chip drops the key.
    static func proposedChip(_ block: DayBlockRow, selected: Bool, isPast: Bool = false) -> String? {
        guard block.items.contains(where: \.proposed) else { return nil }
        return selected && !isPast ? L("proposed · ↵ accept") : L("proposed")
    }

    /// The card radius shared by blocks, week cells and both lanes.
    static let radius: CGFloat = 12

    /// How the card's outline reads. A block the cursor rests on keeps an accent
    /// hairline while the timeline owns the keys; while the Not planned lane owns
    /// them it dims to a quieter accent hairline (no fill), so two areas never compete.
    enum Outline: Equatable { case accent, quiet, plain, plainPast }

    /// The quiet selection's accent strength. Against the page it is still 3:1 or
    /// more (checked in `PaperInkContrastTests`), since it is the only cue for where
    /// the block cursor rests while the lane owns the keys.
    static let quietAccentOpacity = 0.85

    static func outline(selected: Bool, quiet: Bool, past: Bool) -> Outline {
        if selected { return quiet ? .quiet : .accent }
        return past ? .plainPast : .plain
    }

    /// The running block wears the ribbon.
    static func showsRibbon(timing: DayBlockTiming) -> Bool { timing == .current }

    /// The `selected` fill: the cursor's block (unless the lane owns the keys) and
    /// the running block.
    static func fillsSelected(selected: Bool, quiet: Bool, timing: DayBlockTiming) -> Bool {
        (selected && !quiet) || timing == .current
    }

    /// What VoiceOver reads for the card: "Now, ..." on the running block.
    static func accessibilityName(_ block: DayBlockRow, timing: DayBlockTiming) -> String {
        timing == .current ? LF("Now, {}", block.label) : block.label
    }

    let block: DayBlockRow
    let selected: Bool
    let selectedTask: DayTaskID?
    /// The Not planned lane owns the keys: the selection is quiet.
    var quiet = false
    var isPast = false
    var timing: DayBlockTiming = .upcoming
    var pointer = DayPointer()
    var onEdit: (DayBlockID) -> Void = { _ in }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Self.radius, style: .continuous)
        let past = timing == .past
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 10) {
                DayBlockGlyph(kind: block.kind, initial: block.initial, timing: timing)
                let heading = DayBlockHeading.parts(block.label)
                Text(heading.time)
                    .font(TallyType.serif(DayBlockHeading.timeSize, weight: TallyType.titleWeight))
                    .foregroundStyle(past ? PaperInk.muted : PaperInk.text)
                    .lineLimit(1)
                    .fixedSize()
                if !heading.detail.isEmpty {
                    Text(heading.detail)
                        .font(TallyType.sans(DayBlockHeading.detailSize))
                        .foregroundStyle(PaperInk.muted)
                        .lineLimit(1)
                }
                Spacer(minLength: 0)
                if let chip = Self.proposedChip(block, selected: selected, isPast: isPast) { ProposedChip(text: chip) }
                Text(verbatim: "\(block.usedMin) / \(block.capacityMin) min")
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            // On its own line, so the heading keeps all its width.
            if timing == .current { DayNowTag() }
            if block.items.isEmpty {
                Text(L("Nothing planned or proposed."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
            }
            ForEach(Self.interleave(items: block.items, events: block.events)) { line in
                switch line {
                case .task(let item):
                    DayItemRowView(item: item, kind: block.kind, selected: !item.proposed && selectedTask == item.taskId,
                                   past: past)
                        .onTapGesture(count: 2) { onEdit(block.id) }
                        .onTapGesture {
                            if item.proposed { pointer.selectBlock(block.id) } else { pointer.selectTask(item.taskId, block.id) }
                        }
                        .contextMenu {
                            if !isPast {
                                DayTaskMenu(item: item, block: block, pointer: pointer, onEdit: onEdit)
                            }
                        }
                case .event(let row, _):
                    DayEventRowView(row: row)
                }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        // A block that is over recedes: no raised surface and a faint rule, while
        // its text stays muted (4.5:1), so the chrome is what fades, not legibility.
        .ribbonSelection(Self.showsRibbon(timing: timing), radius: Self.radius)
        .background(shape.fill(Self.fillsSelected(selected: selected, quiet: quiet, timing: timing)
                               ? PaperInk.selected : (past ? Color.clear : PaperInk.surface)))
        .overlay(outlineView(shape, past: past))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Self.accessibilityName(block, timing: timing))
    }
}

/// The kind's icon in a ring (the kind never rides on colour alone). The ring is
/// the muted kind colour; the running block fills it in `mark`, as in the rail.
struct DayBlockGlyph: View {
    static let size: CGFloat = 26

    static func isFilled(timing: DayBlockTiming) -> Bool { timing == .current }

    let kind: CalendarBlockKind
    let initial: String
    let timing: DayBlockTiming

    var body: some View {
        let filled = Self.isFilled(timing: timing)
        TallyIcon(CalendarChrome.kindIcon(kind), size: Self.size * 0.54,
                  color: filled ? PaperInk.markText : (timing == .past ? PaperInk.muted : PaperInk.text))
            .frame(width: Self.size, height: Self.size)
            .background(Circle().fill(filled ? PaperInk.mark : .clear))
            .overlay(Circle().strokeBorder(filled ? PaperInk.mark : CalendarChrome.kindColor(kind), lineWidth: 1.5))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(CalendarChrome.kindLabel(kind))
    }
}

extension DayBlockCard {
    @ViewBuilder
    fileprivate func outlineView(_ shape: RoundedRectangle, past: Bool) -> some View {
        switch Self.outline(selected: selected, quiet: quiet, past: past) {
        case .accent: shape.strokeBorder(PaperInk.accent, lineWidth: 1)
        case .quiet: shape.strokeBorder(PaperInk.accent.opacity(DayBlockCard.quietAccentOpacity), lineWidth: 1)
        case .plain: shape.strokeBorder(PaperInk.border, lineWidth: 1)
        case .plainPast: shape.strokeBorder(PaperInk.border.opacity(0.5), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
        }
    }
}

/// "Now" on the block that is running: a word in a capsule (the link colour,
/// 4.5:1 on the card), so it never relies on colour alone.
struct DayNowTag: View {
    static var text: String { L("Now") }

    var body: some View {
        Text(Self.text)
            .font(TallyType.sans(11, weight: .semibold))
            .foregroundStyle(PaperInk.link)
            .padding(.horizontal, 7)
            .padding(.vertical, 1)
            .overlay(Capsule().strokeBorder(PaperInk.link, lineWidth: 1))
            .fixedSize()
    }
}

/// The one word that says a block holds proposals, in its header.
struct ProposedChip: View {
    let text: String
    var body: some View {
        Text(text)
            .font(TallyType.sans(11).italic())
            .foregroundStyle(PaperInk.muted)
            .padding(.horizontal, 6)
            .padding(.vertical, 1)
            .overlay(Capsule().strokeBorder(PaperInk.muted, style: StrokeStyle(lineWidth: 1, dash: [2.5, 2])))
            .fixedSize()
    }
}

struct DayItemRowView: View {
    /// Proposals draw in italics (plus the muted colour and the VoiceOver value);
    /// the word "proposed" is once per block, in its header.
    static func titleIsItalic(_ item: DayItemRow) -> Bool { item.proposed }
    /// A repeating task draws the repeat icon before its title.
    static func showsRepeat(_ item: DayItemRow) -> Bool { !item.repeatLabel.isEmpty }

    let item: DayItemRow
    let kind: CalendarBlockKind
    let selected: Bool
    /// The block is already over: titles go muted and the marks fade.
    var past = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                // The stripe means the block's kind and nothing else; the ring
                // carries priority and started, the title colour proposed (muted) vs planned (text),
                // and VoiceOver and the tooltip say "proposed" for the proposals.
                Capsule()
                    .fill(CalendarChrome.kindColor(kind))
                    .frame(width: 2, height: 14)
                    .opacity(past ? 0.55 : 1)
                TaskRing(priority: item.priority, started: item.started, selected: selected)
                    .opacity(past ? 0.55 : 1)
                DayRepeatGlyph(item: item)
                dayTitle(item.titleSpans, color: dayTitleColor(proposed: item.proposed || past))
                    .italic(Self.titleIsItalic(item))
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

/// The repeat icon before a repeating task's title, named for VoiceOver and
/// the tooltip by its rule ("every 3 days"); nothing for other tasks.
struct DayRepeatGlyph: View {
    let item: DayItemRow

    var body: some View {
        if DayItemRowView.showsRepeat(item) {
            TallyIcon("tabler:" + TaskRowCell.repeatIcon, size: TaskRowCell.repeatIconSize, color: PaperInk.muted)
                .help(item.repeatLabel)
                .accessibilityLabel(item.repeatLabel)
        }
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

/// The right-hand column's two lanes as a visible tab pair with their counts:
/// "Not planned 3 | Held 2". The shown lane is raised; a click (or `h`) swaps.
struct DaySideTabs: View {
    let day: DaySnapshot
    let onTab: (DaySideTab) -> Void

    /// The one word for unscheduled work: the tab and the week totals both use it.
    static var notPlannedTitle: String { L("Not planned") }

    /// What the tab's count covers: only what no block could take on the shown
    /// day. Not planned is this lane's word alone; the week totals carry hours only.
    static func notPlannedHelp(day: DaySnapshot) -> String {
        day.isPast
            ? L("Tasks no block could take.")
            : LF("Tasks no block on {} could take. Press p, then ↵ to place one.", DayEmptyCopy.weekdayName(day.date))
    }

    var body: some View {
        HStack(spacing: 2) {
            tab(.notPlanned, title: Self.notPlannedTitle, count: day.timeline.unplanned.count,
                help: Self.notPlannedHelp(day: day))
            tab(.held, title: L("Held"), count: day.held.count, help: "\(L("Held")) · h")
        }
        .padding(2)
        .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(PaperInk.border, lineWidth: 1))
        .padding(.horizontal, 18)
        .padding(.top, 14)
        .padding(.bottom, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
    }

    private func tab(_ tab: DaySideTab, title: String, count: Int, help: String) -> some View {
        let active = DaySideTab.active(in: day) == tab
        let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        return Button { onTab(tab) } label: {
            HStack(spacing: 5) {
                Text(title)
                Text(String(count)).monospacedDigit()
            }
            .font(TallyType.sans(12, weight: active ? .semibold : .regular))
            .foregroundStyle(active ? PaperInk.text : PaperInk.muted)
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity)
            .background(active ? PaperInk.surface : .clear, in: shape)
            .overlay(shape.strokeBorder(active ? PaperInk.border : .clear, lineWidth: 1))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .help(Text(verbatim: help))
        .accessibilityLabel("\(title), \(count)")
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// Both side lanes are one width, so swapping them with `h` never moves the timeline.
enum DaySideLane {
    static let width: CGFloat = 300
}

struct DayUnplannedColumn: View {
    /// The lane lists every active task not yet in a block, so empty means
    /// all of them are planned.
    static func emptyText(date: String) -> String {
        L("Every active task is in a block.")
    }

    let day: DaySnapshot
    var onTab: (DaySideTab) -> Void = { _ in }
    var onSelect: (DayTaskID) -> Void = { _ in }
    /// A planned task dropped on the lane; returns whether it unplanned.
    var onDropTask: ((DayTaskID) -> Bool)?
    var pointer = DayPointer()
    @State private var targeted = false

    var body: some View {
        ScrollView(.vertical) {
            // Lazy: the lane lists every active task not yet in a block,
            // thousands in a large vault, and an eager stack measured and
            // built every row on each Day snapshot (over a second at 10k
            // tasks). Only the rows on screen are built now.
            LazyVStack(alignment: .leading, spacing: 0) {
                DaySideTabs(day: day, onTab: onTab)
                if day.timeline.unplanned.isEmpty {
                    Text(Self.emptyText(date: day.date))
                        .font(TallyType.sans(12))
                        .foregroundStyle(PaperInk.muted)
                        .padding(.horizontal, 18)
                        .padding(.bottom, 12)
                } else {
                    ForEach(day.timeline.unplanned) { item in
                        DayUnplannedRow(item: item, selected: day.unplannedFocused && day.selectedUnplanned == item.taskId)
                            .onTapGesture(count: 2) { if !day.isPast { pointer.place(item.taskId) } }
                            .onTapGesture { onSelect(item.taskId) }
                            .contextMenu {
                                if !day.isPast, !day.timeline.blocks.isEmpty {
                                    Button(L("Place in the first block it fits")) { pointer.place(item.taskId) }
                                }
                            }
                    }
                }
            }
        }
        .frame(width: DaySideLane.width)
        .frame(maxHeight: .infinity)
        .background(targeted ? PaperInk.hover : PaperInk.panel)
        .overlay(alignment: .leading) { Rectangle().fill(PaperInk.border).frame(width: 1) }
        .dropDestination(for: TaskList.DraggedTask.self) { items, _ in
            targeted = false
            guard let task = items.first, let onDropTask else { return false }
            return onDropTask(task.id)
        } isTargeted: { over in
            targeted = over && onDropTask != nil && !day.isPast
        }
    }
}

/// The planner's reason, with a flag when it cites a hard deadline.
struct DayExplanation: View {
    /// An overdue hard deadline is raised in the danger tone; the glyph and the
    /// words ("hard due date passed") carry it too.
    static func ink(_ item: DayItemRow) -> Color { item.overdue ? PaperInk.danger : PaperInk.muted }

    let item: DayItemRow
    let size: CGFloat

    var body: some View {
        HStack(spacing: 5) {
            if item.hardDeadline { HardDeadlineGlyph(color: Self.ink(item)) }
            Text(item.explanation)
                .font(TallyType.sans(size))
                .foregroundStyle(Self.ink(item))
        }
    }
}

struct DayUnplannedRow: View {
    /// Lane titles wrap to two lines before truncating.
    static let titleLines = 2

    let item: DayItemRow
    /// The lane owns the keys and the cursor is on this row: the selection fill
    /// plus an accent outline, so the cue is not the fill alone.
    var selected = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: DayBlockCard.radius, style: .continuous)
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                TaskRing(priority: item.priority, started: item.started, selected: selected)
                DayRepeatGlyph(item: item)
                InlineMarkdownText(item.titleSpans, look: .title(size: 12.5, color: dayTitleColor(proposed: item.proposed)),
                                   lineLimit: Self.titleLines)
                    .italic(DayItemRowView.titleIsItalic(item))
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(verbatim: "\(item.minutes) min")
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            DayExplanation(item: item, size: 11)
                .padding(.leading, TaskRingLook.size + 8)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        // The lane's rows are cards like the blocks: the selected one takes the
        // shared ribbon selection, so the cue is not the fill alone.
        .ribbonSelection(selected, radius: DayBlockCard.radius)
        .background(shape.fill(PaperInk.surface))
        .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
        .contentShape(shape)
        .padding(.horizontal, 14)
        .padding(.bottom, 8)
        .proposedMark(item.proposed)
        .draggable(dayDragPayload(item.taskId, title: item.title))
    }
}

struct DayHeldColumn: View {
    /// The column's pieces, top to bottom. The swap preview sits right under
    /// the tabs, so its "s confirm swap · esc cancel" line is never below the fold.
    enum Part: Equatable { case tabs, preview, rows }

    static func parts(hasPreview: Bool) -> [Part] { hasPreview ? [.tabs, .preview, .rows] : [.tabs, .rows] }

    let day: DaySnapshot
    var onTab: (DaySideTab) -> Void = { _ in }
    var pointer = DayPointer()

    var body: some View {
        ScrollView(.vertical) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(Self.parts(hasPreview: day.heldPreview != nil), id: \.self) { part in
                    switch part {
                    case .tabs:
                        DaySideTabs(day: day, onTab: onTab)
                    case .preview:
                        if let preview = day.heldPreview { DayHeldPreviewBox(day: day, preview: preview, pointer: pointer) }
                    case .rows:
                        if day.held.isEmpty {
                            Text(L("Nothing held. Urgent arrivals wait here."))
                                .font(TallyType.sans(12))
                                .foregroundStyle(PaperInk.muted)
                                .padding(.horizontal, 18)
                        } else {
                            ForEach(day.held) { row in
                                DayHeldCard(row: row, selected: day.selectedHeld == row.id)
                                    .onTapGesture { pointer.selectHeld(row.id) }
                                    .contextMenu { DayHeldMenu(row: row, pointer: pointer) }
                            }
                        }
                    }
                }
            }
        }
        .frame(width: DaySideLane.width)
        .frame(maxHeight: .infinity)
        .background(PaperInk.panel)
        .overlay(alignment: .leading) { Rectangle().fill(PaperInk.border).frame(width: 1) }
    }
}

struct DayHeldCard: View {
    let row: DayHeldRow
    let selected: Bool

    /// "Suggest: swap": a suggestion, not a button. It follows the live cost line
    /// (a swap that fits or displaces: swap; none fits: defer), because the
    /// action stored when the task was held can be out of date.
    static func suggestion(_ row: DayHeldRow) -> String {
        LF("Suggest: {}", row.cost == .noFit ? L("defer") : L("swap"))
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: DayBlockCard.radius, style: .continuous)
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 10) {
                dayTitle(row.titleSpans)
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(Self.suggestion(row))
                    .font(TallyType.caption.italic())
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
            }
            Text(row.detailLabel)
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .ribbonSelection(selected, radius: DayBlockCard.radius)
        .background(shape.fill(PaperInk.surface))
        .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
        .contentShape(shape)
        .draggable(dayDragPayload(row.taskId, title: row.title))
        .padding(.horizontal, 14)
        .padding(.bottom, 8)
    }
}

struct DayHeldPreviewBox: View {
    static let titleSize: CGFloat = 15

    let day: DaySnapshot
    let preview: DayHeldPreview
    var pointer = DayPointer()

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: DayBlockCard.radius, style: .continuous)
        VStack(alignment: .leading, spacing: 6) {
            Text(LF("Swap into {}", preview.targetLabel))
                .font(TallyType.serif(Self.titleSize, weight: TallyType.titleWeight))
                .foregroundStyle(PaperInk.text)
                .lineLimit(2)
            Text(preview.costLabel)
                .font(TallyType.sans(12))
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
            HStack(spacing: 8) {
                DayPillButton(title: L("Confirm swap"), key: "s", prominent: true) { pointer.send(.resolveSwap) }
                DayPillButton(title: L("Cancel"), key: "esc") { pointer.send(.escape) }
            }
            .padding(.top, 4)
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .ribbonSelection(true, radius: DayBlockCard.radius)
        .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
        .padding(.horizontal, 14)
        .padding(.top, 10)
        .padding(.bottom, 14)
    }
}
