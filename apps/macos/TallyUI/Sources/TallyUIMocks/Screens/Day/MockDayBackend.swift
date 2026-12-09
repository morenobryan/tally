// A behaviourally faithful mock of `DayViewModel` over a tiny in-memory
// controller, for the gallery and tests.
//
// The view-model half (selection, task cursor, held panel, preview, escape,
// read-only past dates, notices) is a line-by-line port of
// tally-viewmodel/src/view_model.rs. The controller half is a simplified
// stand-in for tally-core: the planner fills blocks in candidate order with
// `task_fits` (Committed blocks take their own kind, Flexible take any), the
// swap preview displaces the shortest planned tasks of the first fitting
// block, and weekday templates match `default_template`. It exists only so the
// screen can be exercised without Rust; the real rules stay in Rust.

@testable import TallyUI
import Foundation

@MainActor
public final class MockDayBackend: DayBackend {
    // MARK: Controller stand-in

    static func calendarKind(_ kind: Kind) -> CalendarBlockKind {
        switch kind { case .deep: .deep; case .reactive: .reactive; case .admin: .admin }
    }

    public enum Kind: Sendable { case deep, reactive, admin }
    public enum Flexibility: Sendable { case committed, flexible }

    public struct Task: Sendable {
        public var id: DayTaskID
        public var title: String
        public var kind: Kind
        public var estimate: Int?
        public var blockId: DayBlockID?
        /// Planner explanation the fixture wants shown for this candidate.
        public var explanation: String
        public var started: Bool
        /// Whether the explanation cites a hard deadline.
        public var hardDeadline: Bool
        /// 1 (P1) through 4 (P4).
        public var priority: Int
        /// ISO due date, for the week strip's open counts.
        public var dueOn: String?

        public init(id: DayTaskID, title: String, kind: Kind, estimate: Int? = nil, blockId: DayBlockID? = nil, explanation: String = "", started: Bool = false, hardDeadline: Bool = false, priority: Int = 4, dueOn: String? = nil) {
            self.dueOn = dueOn
            self.id = id
            self.title = title
            self.kind = kind
            self.estimate = estimate
            self.blockId = blockId
            self.explanation = explanation
            self.started = started
            self.hardDeadline = hardDeadline
            self.priority = priority
        }

        var minutes: Int {
            estimate ?? { switch kind { case .deep: 90; case .reactive: 15; case .admin: 30 } }()
        }
    }

    public struct Block: Sendable {
        public var id: DayBlockID
        public var date: String
        public var start: Int
        public var end: Int
        public var kind: Kind
        public var flexibility: Flexibility

        public init(id: DayBlockID, date: String, start: Int, end: Int, kind: Kind, flexibility: Flexibility) {
            self.id = id
            self.date = date
            self.start = start
            self.end = end
            self.kind = kind
            self.flexibility = flexibility
        }

        var duration: Int { end - start }
    }

    /// A read-only calendar event on one date, minutes from midnight.
    public struct Event: Sendable {
        public var date: String
        public var start: Int
        public var end: Int
        public var title: String
        public var calendar: String
        /// `#RRGGBB`.
        public var color: String
        public var allDay: Bool

        public init(date: String, start: Int = 0, end: Int = 0, title: String, calendar: String, color: String, allDay: Bool = false) {
            self.date = date
            self.start = start
            self.end = end
            self.title = title
            self.calendar = calendar
            self.color = color
            self.allDay = allDay
        }
    }

    public struct Held: Sendable {
        public var id: DayHeldID
        public var taskId: DayTaskID
        public var action: DayProposedAction

        public init(id: DayHeldID, taskId: DayTaskID, action: DayProposedAction) {
            self.id = id
            self.taskId = taskId
            self.action = action
        }
    }

    public var today: String
    /// The clock's minute of day, for the held lane's "blocks still ahead".
    /// Gallery only: pins the week totals' "unscheduled" count, so frames of
    /// different scenarios (some accept the plan first) read the same.
    public var unscheduledOverride: Int?
    public var nowMin: Int
    public var tasks: [Task]
    public var blocks: [Block]
    public var held: [Held]
    /// Calendar events, placed against the blocks like the core's `place`.
    public var events: [Event] = []
    public var wipCap: Int
    /// Dates whose template already ran (the controller's once-only rule).
    public var materialised: Set<String> = []
    /// When set, the next write fails with this domain error text.
    public var failNextWrite: String?
    /// When set, materialising a template fails with this error text.
    public var failTemplate: String?
    /// Every successful command, in order, for tests.
    public private(set) var log: [String] = []
    private var nextId = 1

    // MARK: View-model state

    public var todayDate: String { today }

    public private(set) var snapshot = DaySnapshot()
    /// Sentinel matching `LocalDate::MAX`: the first refresh adopts today.
    private var opened = false

    public init(today: String, nowMin: Int = 600, tasks: [Task] = [], blocks: [Block] = [], held: [Held] = [], wipCap: Int = 3) {
        self.today = today
        self.nowMin = nowMin
        self.tasks = tasks
        self.blocks = blocks
        self.held = held
        self.wipCap = wipCap
    }

    // MARK: DayBackend

    @discardableResult
    public func open(date: String) -> Result<Bool, BackendError> {
        snapshot.date = date
        if date < today { snapshot.unplannedFocused = false }
        opened = true
        snapshot.followsToday = date == today
        let outcome: Result<Bool, BackendError>
        if date < today || !blocksOn(date).isEmpty {
            outcome = .success(false)
        } else {
            outcome = materialise(date)
        }
        refresh()
        if date == today { selectCurrentBlock() }
        if case .failure(let error) = outcome {
            return .failure(BackendError(message: LF("Could not create {}'s template blocks. {}", date, error.message)))
        }
        return outcome
    }

    /// Opening today puts the cursor on the block that is running, or the next
    /// one to start between blocks (`DayViewModel::select_current_block`).
    private func selectCurrentBlock() {
        let rows = snapshot.timeline.blocks
        guard let current = rows.first(where: { $0.startMin <= nowMin && nowMin < $0.endMin })
            ?? rows.first(where: { $0.startMin > nowMin }) else { return }
        snapshot.selectedTask = Self.taskSelectionAfterRefresh(
            previousBlock: nil, previousTask: nil, previousTaskIndex: nil,
            selectedBlock: current.id, rows: rows
        )
        snapshot.selectedBlock = current.id
    }

    public func refresh() {
        let day = opened ? snapshot.date : today
        snapshot.isPast = day < today
        if !opened {
            snapshot.followsToday = true
            opened = true
        }
        let proposal = propose(day)
        let dayBlocks = blocksOn(day)
        let previous = snapshot.selectedBlock
        let previousTask = snapshot.selectedTask
        let oldRows = snapshot.timeline.blocks
        let previousIndex = previous.flatMap { id in oldRows.firstIndex { $0.id == id } }
        let previousTaskIndex = previous.flatMap { id in
            oldRows.first { $0.id == id }.flatMap { row in row.plannedTaskIds.firstIndex { $0 == previousTask } }
        }

        var rows: [DayBlockRow] = []
        for block in dayBlocks {
            let proposed = proposal.blocks[block.id] ?? []
            var items = tasks.filter { $0.blockId == block.id }.map { task in
                DayItemRow(taskId: task.id, title: task.title, titleSpans: MockInlineParser.parse(task.title), minutes: task.minutes, explanation: "", proposed: false, priority: task.priority, started: task.started)
            }
            items += proposed.map { task in
                DayItemRow(taskId: task.id, title: task.title, titleSpans: MockInlineParser.parse(task.title), minutes: task.minutes, explanation: task.explanation, proposed: true, hardDeadline: task.hardDeadline, overdue: task.hardDeadline && (task.dueOn ?? "9") < today, priority: task.priority, started: task.started)
            }
            rows.append(DayBlockRow(
                id: block.id, startMin: block.start, endMin: block.end, label: label(block),
                kind: Self.calendarKind(block.kind),
                flexibility: block.flexibility == .committed ? .committed : .flexible,
                usedMin: items.reduce(0) { $0 + $1.minutes }, capacityMin: block.duration, items: items
            ))
        }
        // Every task not yet in a block: the suggested ones (block order,
        // saying where), then the ones nothing fits, as the core does.
        let suggested: [(Task, String?)] = dayBlocks.flatMap { block in
            (proposal.blocks[block.id] ?? []).map { ($0, CalendarChrome.minutes(block.start)) }
        }
        let unplanned = (suggested + proposal.unplanned.map { ($0, nil) }).map { task, at in
            let explanation = at.map { at in
                [LF("Suggested for {}", at), task.explanation].filter { !$0.isEmpty }.joined(separator: " · ")
            } ?? task.explanation
            return DayItemRow(taskId: task.id, title: task.title, titleSpans: MockInlineParser.parse(task.title), minutes: task.minutes, explanation: explanation, proposed: true, hardDeadline: task.hardDeadline, overdue: task.hardDeadline && (task.dueOn ?? "9") < today, priority: task.priority, started: task.started)
        }
        let selectedBlock = Self.selectionAfterRefresh(previous: previous, previousIndex: previousIndex, rows: rows)
        snapshot.selectedTask = Self.taskSelectionAfterRefresh(
            previousBlock: previous, previousTask: previousTask, previousTaskIndex: previousTaskIndex,
            selectedBlock: selectedBlock, rows: rows
        )
        snapshot.selectedBlock = selectedBlock
        let previousUnplanned = snapshot.selectedUnplanned
        let previousUnplannedIndex = previousUnplanned.flatMap { id in snapshot.timeline.unplanned.firstIndex { $0.taskId == id } }
        let placed = placeEvents(on: day, rows: &rows)
        snapshot.timeline = DayTimeline(blocks: rows, unplanned: unplanned, gapEvents: placed.gaps,
                                        allDay: placed.allDay, allDayLabel: L("All day"))
        if unplanned.isEmpty {
            snapshot.selectedUnplanned = nil
            snapshot.unplannedFocused = false
        } else if let previousUnplanned, unplanned.contains(where: { $0.taskId == previousUnplanned }) {
            snapshot.selectedUnplanned = previousUnplanned
        } else {
            snapshot.selectedUnplanned = unplanned[min(previousUnplannedIndex ?? 0, unplanned.count - 1)].taskId
        }
        snapshot.date = day
        snapshot.dateLabel = Self.longDate(day, today: today)

        let previousHeld = snapshot.selectedHeld
        snapshot.held = held.map { item in
            let title = task(item.taskId)?.title ?? L("Missing task")
            let cost: DayHeldCost
            switch swapPreview(item) {
            case nil: cost = .noFit
            case let preview? where preview.freedMin == 0: cost = .fitsFree
            case let preview?: cost = .displaces(preview.freedMin)
            }
            return DayHeldRow(
                id: item.id, taskId: item.taskId, title: title, titleSpans: MockInlineParser.parse(title), proposedAction: item.action, cost: cost,
                actionLabel: item.action == .swap ? L("swap") : L("defer"),
                detailLabel: Self.costLabel(cost)
            )
        }
        snapshot.heldCount = snapshot.held.count
        if let previousHeld, snapshot.held.contains(where: { $0.id == previousHeld }) {
            snapshot.selectedHeld = previousHeld
        } else {
            snapshot.selectedHeld = snapshot.held.first?.id
        }
        snapshot.heldPreview = nil
        snapshot.wipStarted = tasks.filter(\.started).count
        snapshot.wipCap = wipCap
        snapshot.week = week(around: day)
        snapshot.nowMinute = day == today ? nowMin : nil
        snapshot.notice = nil
    }

    /// `place` in miniature: each timed event goes into every block it overlaps
    /// (half-open), before the first task whose running start is at or after
    /// its own; the rest fall between the cards, after the last block that ended.
    private func placeEvents(on day: String, rows: inout [DayBlockRow]) -> (gaps: [DayGapEvent], allDay: [String]) {
        let todays = events.filter { $0.date == day }
        var gaps: [DayGapEvent] = []
        for event in todays.filter({ !$0.allDay }).sorted(by: { $0.start < $1.start }) {
            let row = { (note: String) in
                DayEventRow(timeLabel: CalendarChrome.minutes(event.start) + "–" + CalendarChrome.minutes(event.end),
                            title: event.title, calendarName: event.calendar, calendarColor: event.color, note: note)
            }
            var inBlock = false
            for index in rows.indices where event.start < rows[index].endMin && rows[index].startMin < event.end {
                inBlock = true
                let block = rows[index]
                var taskStart = block.startMin
                var before = block.items.count
                for (position, item) in block.items.enumerated() {
                    if taskStart >= event.start { before = position; break }
                    taskStart += item.minutes
                }
                let note = [event.start < block.startMin ? L("continued") : nil,
                            event.end > block.endMin ? L("continues after") : nil].compactMap { $0 }.joined(separator: " · ")
                rows[index].events.append(DayBlockEvent(beforeItem: before, row: row(note)))
            }
            if !inBlock {
                gaps.append(DayGapEvent(afterBlock: rows.last { $0.endMin <= event.start }?.id, row: row("")))
            }
        }
        return (gaps, todays.filter(\.allDay).map(\.title))
    }

    @discardableResult
    public func adjustWipCap(_ delta: Int8) -> DayAction? {
        let target = min(max(wipCap + Int(delta), 1), 32)
        guard target != wipCap else { return nil }
        wipCap = target
        snapshot.wipCap = target
        return .changed
    }

    @discardableResult
    public func handle(_ key: DayKey) -> DayAction? {
        snapshot.notice = nil
        let writes: Set<DayKey> = [.acceptAll, .acceptBlock, .newBlock, .unplanTask, .cycleKind, .toggleFlexibility,
                                   .deleteBlock, .resolveSwap, .resolveDefer, .resolveDismiss, .placeTask, .focusUnplanned,
                                   .shiftEarlier, .shiftLater, .endEarlier, .endLater]
        if snapshot.date < today && writes.contains(key) {
            snapshot.notice = L("Past days are read-only. Nothing was changed.")
            return nil
        }
        switch key {
        case .nextBlock: moveSelection(1); return nil
        case .prevBlock: moveSelection(-1); return nil
        case .nextTask: moveTask(1); return nil
        case .prevTask: moveTask(-1); return nil
        case .unplanTask:
            guard !snapshot.heldFocused, let id = snapshot.selectedTask else { return nil }
            return apply(L("Could not unplan the task."), "UnplanTask(\(id))") { self.setBlock(of: id, to: nil) }
        case .escape: return escape()
        case .prevDay: stepDay(-1); return nil
        case .nextDay: stepDay(1); return nil
        case .prevWeek: stepDay(-7); return nil
        case .nextWeek: stepDay(7); return nil
        case .holdSelected: toggleHeld(); return nil
        case .focusUnplanned: toggleUnplannedFocus(); return nil
        case .nextUnplanned: moveUnplanned(1); return nil
        case .prevUnplanned: moveUnplanned(-1); return nil
        case .placeTask: return placeSelected()
        case .nextHeld: moveHeld(1); return nil
        case .prevHeld: moveHeld(-1); return nil
        case .resolveSwap: return resolveSwap()
        case .resolveDefer: return resolveHeld(.defer)
        case .resolveDismiss: return resolveHeld(.dismiss)
        case .acceptAll:
            let date = snapshot.date
            return apply(L("Could not accept the plan."), "AcceptPlan(\(date))") { self.accept(date: date, only: nil) }
        case .acceptBlock:
            guard let block = snapshot.selectedBlock else { return nil }
            let date = snapshot.date
            return apply(L("Could not accept the block."), "AcceptBlock(\(block))") { self.accept(date: date, only: block) }
        case .newBlock: return createDefaultBlock()
        case .cycleKind:
            guard !snapshot.heldFocused, let id = snapshot.selectedBlock,
                  let index = blocks.firstIndex(where: { $0.id == id }) else { return nil }
            let next: Kind = switch blocks[index].kind { case .deep: .reactive; case .reactive: .admin; case .admin: .deep }
            return apply(L("Could not change the block kind."), "SetBlockKind(\(id))") { self.blocks[index].kind = next }
        case .toggleFlexibility:
            guard !snapshot.heldFocused, let id = snapshot.selectedBlock,
                  let index = blocks.firstIndex(where: { $0.id == id }) else { return nil }
            let next: Flexibility = blocks[index].flexibility == .committed ? .flexible : .committed
            return apply(L("Could not change the block flexibility."), "SetBlockFlexibility(\(id))") {
                self.blocks[index].flexibility = next
            }
        case .deleteBlock:
            guard let id = snapshot.selectedBlock else { return nil }
            return apply(L("Could not delete the block."), "DeleteBlock(\(id))") {
                if self.tasks.contains(where: { $0.blockId == id }) {
                    throw BackendError(message: L("This block has planned tasks. Unplan them, then delete the block."))
                }
                self.blocks.removeAll { $0.id == id }
            }
        case .shiftEarlier, .shiftLater, .endEarlier, .endLater:
            guard !snapshot.heldFocused, let id = snapshot.selectedBlock,
                  let block = blocks.first(where: { $0.id == id }) else { return nil }
            let (start, end): (Int, Int) = switch key {
            case .shiftEarlier: (block.start - 15, block.end - 15)
            case .shiftLater: (block.start + 15, block.end + 15)
            case .endEarlier: (block.start, block.end - 15)
            default: (block.start, block.end + 15)
            }
            guard start >= 0, end <= 24 * 60, start < end else { return nil }
            return apply(L("Could not move the block."), "MoveBlock(\(id))") {
                try self.retime(id, start: start, end: end, kind: block.kind, flexibility: block.flexibility)
            }
        }
    }

    @discardableResult
    public func editBlock(_ id: DayBlockID, start: Int, end: Int, kind: CalendarBlockKind,
                          flexibility: CalendarFlexibility) -> DayAction? {
        snapshot.notice = nil
        if snapshot.date < today {
            snapshot.notice = L("Past days are read-only. Nothing was changed.")
            return nil
        }
        let mockKind: Kind = switch kind { case .deep: .deep; case .reactive: .reactive; case .admin: .admin }
        let mockFlexibility: Flexibility = flexibility == .committed ? .committed : .flexible
        return apply(L("Could not change the block."), "EditBlock(\(id))") {
            try self.retime(id, start: start, end: end, kind: mockKind, flexibility: mockFlexibility)
        }
    }

    /// Templates saved with "Save as template", by weekday (Monday = 1).
    public private(set) var savedTemplates: [Int: [Block]] = [:]

    @discardableResult
    public func saveTemplate(everyWeekday: Bool) -> DayAction? {
        snapshot.notice = nil
        let dayBlocks = blocks.filter { $0.date == snapshot.date }.sorted { $0.start < $1.start }
        guard !dayBlocks.isEmpty else {
            snapshot.notice = LF("Could not save the template. {}", L("Add a block to this day before saving it as a template."))
            return nil
        }
        let weekday = Self.weekdayNumber(snapshot.date)
        let days = everyWeekday ? Array(1...5) : [weekday]
        for day in days { savedTemplates[day] = dayBlocks }
        log.append("SetTemplate(\(days))")
        snapshot.notice = everyWeekday
            ? L("Saved as the template for every weekday.")
            : LF("Saved as the template for every {}.", DayEmptyCopy.weekdayName(snapshot.date))
        return .changed
    }

    /// `PlanInto`: the same refusals the core gives.
    @discardableResult
    public func planTask(_ taskId: DayTaskID, into blockId: DayBlockID) -> DayAction? {
        snapshot.notice = nil
        return apply(L("Could not plan the task."), "PlanInto(\(taskId), \(blockId))") {
            guard let task = self.task(taskId), let block = self.blocks.first(where: { $0.id == blockId }) else { return }
            if block.date < self.today {
                throw BackendError(message: L("Past days are read-only. Nothing was changed."))
            }
            guard self.fits(task, block) else {
                throw BackendError(message: L("That block is committed to another kind of work. Pick another block or make it flexible."))
            }
            let used = self.plannedMinutes(blockId) - (task.blockId == blockId ? task.minutes : 0)
            guard used + task.minutes <= block.duration else {
                throw BackendError(message: L("That block has no room for this task. Pick another block or make it longer."))
            }
            self.setBlock(of: taskId, to: blockId)
        }
    }

    @discardableResult
    public func unplanTask(_ taskId: DayTaskID) -> DayAction? {
        snapshot.notice = nil
        return apply(L("Could not unplan the task."), "UnplanTask(\(taskId))") {
            self.setBlock(of: taskId, to: nil)
        }
    }

    /// `EditBlock` / `MoveBlock`: the same refusals the core gives.
    private func retime(_ id: DayBlockID, start: Int, end: Int, kind: Kind, flexibility: Flexibility) throws {
        guard let index = blocks.firstIndex(where: { $0.id == id }) else { return }
        guard start >= 0, start < end, end <= 24 * 60 else {
            throw BackendError(message: L("A block must start before it ends and finish by midnight. Adjust its times."))
        }
        let date = blocks[index].date
        if blocks.contains(where: { $0.id != id && $0.date == date && max($0.start, start) < min($0.end, end) }) {
            throw BackendError(message: L("Blocks on the same day cannot overlap. Move or shorten one."))
        }
        let planned = tasks.filter { $0.blockId == id }.reduce(0) { $0 + $1.minutes }
        if end - start < planned {
            throw BackendError(message: L("This block is too small for the work planned in it. Unplan a task or keep the block longer."))
        }
        blocks[index].start = start
        blocks[index].end = end
        blocks[index].kind = kind
        blocks[index].flexibility = flexibility
    }

    @discardableResult
    public func resolveHeld(_ action: DayHeldResolution) -> DayAction? {
        guard snapshot.heldFocused, let id = snapshot.selectedHeld,
              let item = held.first(where: { $0.id == id }) else { return nil }
        var notice: String?
        do {
            try write("ResolveHeld(\(id), \(action.rawValue))") {
                switch action {
                case .dismiss:
                    break
                case .swap:
                    guard let preview = self.swapPreview(item) else {
                        throw BackendError(message: L("No block today can take this task."))
                    }
                    for row in preview.rows { self.setBlock(of: row.taskId, to: row.nextFit) }
                    self.setBlock(of: item.taskId, to: preview.blockId)
                case .defer:
                    if let target = self.deferTarget(for: item.taskId) {
                        self.setBlock(of: item.taskId, to: target)
                    } else {
                        notice = L("No compatible block today or tomorrow. Left unplanned.")
                    }
                }
                self.held.removeAll { $0.id == id }
            }
        } catch {
            clearPreview()
            snapshot.notice = LF("Could not resolve the held item. {}", (error as? BackendError)?.message ?? "\(error)")
            return nil
        }
        refresh()
        snapshot.notice = notice
        return .changed
    }

    public func setNotice(_ message: String?) {
        snapshot.notice = message
    }

    // MARK: View-model port

    private func moveSelection(_ delta: Int) {
        let rows = snapshot.timeline.blocks
        guard !rows.isEmpty else {
            snapshot.selectedBlock = nil
            snapshot.selectedTask = nil
            return
        }
        let index: Int
        if let current = snapshot.selectedBlock.flatMap({ id in rows.firstIndex { $0.id == id } }) {
            index = min(max(current + delta, 0), rows.count - 1)
        } else {
            index = delta < 0 ? rows.count - 1 : 0
        }
        snapshot.selectedBlock = rows[index].id
        snapshot.selectedTask = rows[index].plannedTaskIds.first
    }

    private func moveTask(_ delta: Int) {
        guard let row = snapshot.selectedBlock.flatMap({ id in snapshot.timeline.blocks.first { $0.id == id } }) else {
            snapshot.selectedTask = nil
            return
        }
        let ids = row.plannedTaskIds
        guard !ids.isEmpty else {
            snapshot.selectedTask = nil
            return
        }
        let next: Int
        if let current = snapshot.selectedTask.flatMap({ id in ids.firstIndex(of: id) }) {
            next = min(max(current + delta, 0), ids.count - 1)
        } else {
            next = delta < 0 ? ids.count - 1 : 0
        }
        snapshot.selectedTask = ids[next]
    }

    /// `DayViewModel::toggle_unplanned_focus`: an empty lane has nothing to place.
    private func toggleUnplannedFocus() {
        if snapshot.heldFocused { return }
        if snapshot.unplannedFocused {
            snapshot.unplannedFocused = false
            return
        }
        guard !snapshot.timeline.unplanned.isEmpty else { return }
        if snapshot.selectedUnplanned == nil { snapshot.selectedUnplanned = snapshot.timeline.unplanned.first?.taskId }
        snapshot.unplannedFocused = true
    }

    private func moveUnplanned(_ delta: Int) {
        let rows = snapshot.timeline.unplanned
        guard snapshot.unplannedFocused, !rows.isEmpty else { return }
        guard let current = snapshot.selectedUnplanned.flatMap({ id in rows.firstIndex { $0.taskId == id } }) else {
            snapshot.selectedUnplanned = rows[delta < 0 ? rows.count - 1 : 0].taskId
            return
        }
        snapshot.selectedUnplanned = rows[min(max(current + delta, 0), rows.count - 1)].taskId
    }

    /// `Command::PlaceTask`: the first block on the shown day that takes the
    /// task (kind, room in accepted work, and on today a block not yet over).
    private func placeSelected() -> DayAction? {
        guard snapshot.unplannedFocused, let id = snapshot.selectedUnplanned, let task = task(id) else { return nil }
        let date = snapshot.date
        let rows = snapshot.timeline.unplanned
        let index = rows.firstIndex { $0.taskId == id }
        let neighbour = index.flatMap { i in
            i + 1 < rows.count ? rows[i + 1].taskId : (i > 0 ? rows[i - 1].taskId : nil)
        }
        defer {
            if let neighbour, snapshot.timeline.unplanned.contains(where: { $0.taskId == neighbour }) {
                snapshot.selectedUnplanned = neighbour
            }
        }
        return apply(L("Could not place the task."), "PlaceTask(\(id))") {
            // Free room first (accepted work plus the proposal); only without it, the
            // first block with room for accepted work (which re-flows the proposal there).
            let proposed = self.propose(date).blocks
            let ordered = self.blocksOn(date)
            let target = ordered.first { self.placeFits(task, $0, date: date, proposed: proposed) }
                ?? ordered.first { self.placeFits(task, $0, date: date, proposed: nil) }
            guard let target else {
                throw BackendError(message: L("No block has room for this task. Make a block longer or add one."))
            }
            self.setBlock(of: id, to: target.id)
        }
    }

    /// Room for `task` in `block`: accepted work, plus the proposal when given.
    private func placeFits(_ task: Task, _ block: Block, date: String, proposed: [DayBlockID: [Task]]?) -> Bool {
        let extra = (proposed?[block.id] ?? []).filter { $0.id != task.id }.reduce(0) { $0 + $1.minutes }
        return (date != today || block.end > nowMin) && fits(task, block)
            && plannedMinutes(block.id) + extra + task.minutes <= block.duration
    }

    private func toggleHeld() {
        clearPreview()
        snapshot.unplannedFocused = false
        if snapshot.heldFocused {
            snapshot.heldFocused = false
            return
        }
        snapshot.heldFocused = true
        if snapshot.selectedHeld == nil {
            snapshot.selectedHeld = snapshot.held.first?.id
        }
    }

    private func moveHeld(_ delta: Int) {
        guard snapshot.heldFocused else { return }
        clearPreview()
        let rows = snapshot.held
        guard !rows.isEmpty else {
            snapshot.selectedHeld = nil
            return
        }
        guard let current = snapshot.selectedHeld.flatMap({ id in rows.firstIndex { $0.id == id } }) else {
            snapshot.selectedHeld = rows[delta < 0 ? rows.count - 1 : 0].id
            return
        }
        snapshot.selectedHeld = rows[min(max(current + delta, 0), rows.count - 1)].id
    }

    /// `DayViewModel::step_day`: opens the date `days` away from the shown one.
    private func stepDay(_ days: Int) {
        // An open swap preview waits for esc or s; a hop would discard it.
        guard snapshot.heldPreview == nil else { return }
        if case .failure(let error) = open(date: Self.addDays(snapshot.date, days)) {
            snapshot.notice = error.message
        }
    }

    /// `WeekStrip::build`: the Monday-first week holding `shown`, its block
    /// hours by flexibility, the open tasks due per date, and the global
    /// count of tasks that sit in no block.
    private func week(around shown: String) -> WeekStrip {
        let monday = Self.addDays(shown, 1 - Self.weekdayNumber(shown))
        let days = (0..<7).map { offset -> StripDay in
            let date = Self.addDays(monday, offset)
            let dayBlocks = blocksOn(date)
            return StripDay(
                date: date,
                weekdayLabel: Self.weekdayNames[offset],
                dayLabel: Self.dayLabel(date),
                committedMin: dayBlocks.filter { $0.flexibility == .committed }.reduce(0) { $0 + $1.duration },
                capacityMin: dayBlocks.reduce(0) { $0 + $1.duration },
                openCount: tasks.filter { $0.dueOn == date }.count,
                isToday: date == today,
                isShown: date == shown
            )
        }
        let committed = days.reduce(0) { $0 + $1.committedMin }
        let capacity = days.reduce(0) { $0 + $1.capacityMin }
        return WeekStrip(days: days, totalsLabel: LF(
            "Week: {} committed · {} flexible",
            Self.hours(committed), Self.hours(capacity - committed)
        ))
    }

    /// The day of the month; the first of a month adds its month ("1 Dec").
    static func dayLabel(_ iso: String) -> String {
        let day = Int(iso.suffix(2)) ?? 0
        guard day == 1, let date = parse(iso) else { return String(day) }
        return "1 " + monthNames[calendar.component(.month, from: date) - 1]
    }

    static let monthNames = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]

    static let weekdayNames = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]

    /// Monday 1 through Sunday 7.
    static func weekdayNumber(_ iso: String) -> Int {
        guard let date = parse(iso) else { return 1 }
        return (calendar.component(.weekday, from: date) + 5) % 7 + 1
    }

    /// `hours_label`: whole hours, or one decimal ("5 h", "2.5 h").
    static func hours(_ minutes: Int) -> String {
        let tenths = (minutes * 10 + 30) / 60
        return tenths % 10 == 0 ? "\(tenths / 10) h" : "\(tenths / 10).\(tenths % 10) h"
    }

    private func escape() -> DayAction? {
        if snapshot.heldPreview != nil {
            clearPreview()
            return nil
        }
        if snapshot.heldFocused {
            snapshot.heldFocused = false
            return nil
        }
        if snapshot.unplannedFocused {
            snapshot.unplannedFocused = false
            return nil
        }
        return .leave
    }

    private func clearPreview() {
        snapshot.heldPreview = nil
    }

    private func resolveSwap() -> DayAction? {
        guard snapshot.heldFocused, let id = snapshot.selectedHeld else { return nil }
        if let open = snapshot.heldPreview {
            if open.heldId == id { return resolveHeld(.swap) }
            clearPreview()
            return nil
        }
        guard let item = held.first(where: { $0.id == id }), let preview = swapPreview(item) else {
            snapshot.notice = L("No swap fits today. Defer instead.")
            return nil
        }
        snapshot.heldPreview = preview
        return nil
    }

    private func apply(_ message: String, _ command: String, _ body: () throws -> Void) -> DayAction? {
        do {
            try write(command, body)
        } catch {
            snapshot.notice = "\(message) \((error as? BackendError)?.message ?? "\(error)")"
            return nil
        }
        refresh()
        return .changed
    }

    private func createDefaultBlock() -> DayAction? {
        guard let (start, end) = findSlot(on: snapshot.date, duration: 60) else {
            snapshot.notice = L("No free 60-minute slot left today.")
            return nil
        }
        let id = makeId("b")
        let date = snapshot.date
        do {
            try write("CreateBlock(\(date), \(start)–\(end))") {
                self.blocks.append(Block(id: id, date: date, start: start, end: end, kind: .admin, flexibility: .flexible))
            }
        } catch {
            snapshot.notice = LF("Could not create the block. {}", (error as? BackendError)?.message ?? "\(error)")
            return nil
        }
        refresh()
        snapshot.selectedBlock = id
        // Rust sets only the block; the task cursor stays as refresh left it,
        // and a new block is empty, so clear it to match what a frame shows.
        snapshot.selectedTask = nil
        return .changed
    }

    static func selectionAfterRefresh(previous: DayBlockID?, previousIndex: Int?, rows: [DayBlockRow]) -> DayBlockID? {
        guard !rows.isEmpty else { return nil }
        if let previous, rows.contains(where: { $0.id == previous }) { return previous }
        return rows[min(previousIndex ?? 0, rows.count - 1)].id
    }

    static func taskSelectionAfterRefresh(previousBlock: DayBlockID?, previousTask: DayTaskID?, previousTaskIndex: Int?,
                                          selectedBlock: DayBlockID?, rows: [DayBlockRow]) -> DayTaskID? {
        guard let selectedBlock, let row = rows.first(where: { $0.id == selectedBlock }) else { return nil }
        let ids = row.plannedTaskIds
        guard !ids.isEmpty else { return nil }
        if previousBlock == selectedBlock, let previousTask, ids.contains(previousTask) { return previousTask }
        if previousBlock == selectedBlock, previousTask != nil {
            return ids[min(previousTaskIndex ?? 0, ids.count - 1)]
        }
        return ids.first
    }

    // MARK: Controller stand-in internals

    private func write(_ command: String, _ body: () throws -> Void) throws {
        if let failure = failNextWrite {
            failNextWrite = nil
            throw BackendError(message: failure)
        }
        try body()
        log.append(command)
    }

    private func task(_ id: DayTaskID) -> Task? { tasks.first { $0.id == id } }

    private func setBlock(of taskId: DayTaskID, to block: DayBlockID?) {
        guard let index = tasks.firstIndex(where: { $0.id == taskId }) else { return }
        tasks[index].blockId = block
    }

    private func makeId(_ prefix: String) -> String {
        defer { nextId += 1 }
        return "\(prefix)-new-\(nextId)"
    }

    func blocksOn(_ date: String) -> [Block] {
        blocks.filter { $0.date == date }.sorted { ($0.start, $0.end, $0.id) < ($1.start, $1.end, $1.id) }
    }

    private func fits(_ task: Task, _ block: Block) -> Bool {
        block.flexibility == .flexible || task.kind == block.kind
    }

    private func plannedMinutes(_ block: DayBlockID) -> Int {
        tasks.filter { $0.blockId == block }.reduce(0) { $0 + $1.minutes }
    }

    /// Active, unplanned, not held: the planner's candidates, in fixture order.
    private var candidates: [Task] {
        let heldTasks = Set(held.map(\.taskId))
        return tasks.filter { $0.blockId == nil && !heldTasks.contains($0.id) }
    }

    private func propose(_ date: String) -> (blocks: [DayBlockID: [Task]], unplanned: [Task]) {
        let dayBlocks = blocksOn(date)
        var used = Dictionary(uniqueKeysWithValues: dayBlocks.map { ($0.id, plannedMinutes($0.id)) })
        var proposed: [DayBlockID: [Task]] = [:]
        var unplanned: [Task] = []
        for task in candidates {
            if let block = dayBlocks.first(where: { fits(task, $0) && used[$0.id]! + task.minutes <= $0.duration }) {
                used[block.id]! += task.minutes
                proposed[block.id, default: []].append(task)
            } else {
                unplanned.append(task)
            }
        }
        return (proposed, unplanned)
    }

    private func accept(date: String, only: DayBlockID?) {
        for (block, items) in propose(date).blocks where only == nil || only == block {
            for task in items { setBlock(of: task.id, to: block) }
        }
    }

    private func materialise(_ date: String) -> Result<Bool, BackendError> {
        guard !materialised.contains(date) else { return .success(false) }
        if let failTemplate {
            self.failTemplate = nil
            return .failure(BackendError(message: failTemplate))
        }
        materialised.insert(date)
        blocks += Self.template(for: date).map { start, end, kind, flexibility in
            Block(id: makeId("b"), date: date, start: start, end: end, kind: kind, flexibility: flexibility)
        }
        return .success(true)
    }

    /// `default_template`: identical Monday–Friday, empty at the weekend.
    static func template(for date: String) -> [(Int, Int, Kind, Flexibility)] {
        guard let day = parse(date) else { return [] }
        let weekday = calendar.component(.weekday, from: day)  // 1 = Sunday
        guard (2...6).contains(weekday) else { return [] }
        return [(540, 660, .deep, .committed), (660, 720, .reactive, .flexible),
                (780, 900, .deep, .committed), (900, 1020, .admin, .flexible)]
    }

    /// `planner::find_slot` over 07:00–21:00.
    func findSlot(on date: String, duration: Int) -> (Int, Int)? {
        let windowStart = 7 * 60, windowEnd = 21 * 60
        var candidate = windowStart
        for block in blocksOn(date) {
            if block.end <= candidate { continue }
            if block.start >= candidate, candidate + duration <= min(block.start, windowEnd) {
                return (candidate, candidate + duration)
            }
            candidate = max(candidate, block.end)
            if candidate >= windowEnd { return nil }
        }
        return candidate + duration <= windowEnd ? (candidate, candidate + duration) : nil
    }

    /// Simplified `held::swap_preview`, always for today and blocks ahead of now.
    private func swapPreview(_ item: Held) -> DayHeldPreview? {
        guard let task = task(item.taskId), task.blockId == nil else { return nil }
        let ahead = blocksOn(today).filter { $0.end > nowMin }
        for block in ahead where fits(task, block) {
            let free = block.duration - plannedMinutes(block.id)
            if free >= task.minutes {
                return DayHeldPreview(heldId: item.id, blockId: block.id, freedMin: 0, targetLabel: label(block),
                                      costLabel: L("fits without displacing"), rows: [])
            }
            let planned = tasks.filter { $0.blockId == block.id }.sorted { $0.minutes < $1.minutes }
            var freed = 0
            var displaced: [Task] = []
            for candidate in planned where free + freed < task.minutes {
                displaced.append(candidate)
                freed += candidate.minutes
            }
            guard free + freed >= task.minutes else { continue }
            var room = Dictionary(uniqueKeysWithValues: ahead.map { ($0.id, $0.duration - plannedMinutes($0.id)) })
            let rows = displaced.map { moved -> DayHeldPreviewRow in
                let next = ahead.first { $0.id != block.id && fits(moved, $0) && room[$0.id]! >= moved.minutes }
                if let next { room[next.id]! -= moved.minutes }
                return DayHeldPreviewRow(taskId: moved.id, title: moved.title, titleSpans: MockInlineParser.parse(moved.title), minutes: moved.minutes, nextFit: next?.id,
                                         nextLabel: next.map(label) ?? L("no fit"))
            }
            return DayHeldPreview(heldId: item.id, blockId: block.id, freedMin: freed, targetLabel: label(block),
                                  costLabel: LF("Frees {} min", String(freed)), rows: rows)
        }
        return nil
    }

    /// The next compatible block with room: today ahead of now, else tomorrow.
    private func deferTarget(for taskId: DayTaskID) -> DayBlockID? {
        guard let task = task(taskId) else { return nil }
        let todayBlocks = blocksOn(today).filter { $0.end > nowMin }
        let tomorrowBlocks = blocksOn(Self.addDays(today, 1))
        return (todayBlocks + tomorrowBlocks).first {
            fits(task, $0) && $0.duration - plannedMinutes($0.id) >= task.minutes
        }?.id
    }

    private func label(_ block: Block) -> String {
        let kind = switch block.kind { case .deep: L("Deep"); case .reactive: L("Reactive"); case .admin: L("Admin") }
        let flex = block.flexibility == .committed ? L("Committed") : L("Flexible")
        return "\(Self.clock(block.start))–\(Self.clock(block.end)) · \(kind) · \(flex)"
    }

    static func costLabel(_ cost: DayHeldCost) -> String {
        switch cost {
        case .noFit: L("no swap fits — defer")
        case .fitsFree: L("fits without displacing")
        case .displaces(let minutes): LF("displaces {} min", String(minutes))
        }
    }

    static func clock(_ minute: Int) -> String {
        String(format: "%02d:%02d", minute / 60, minute % 60)
    }

    // MARK: Dates (ISO strings, Gregorian, UTC to stay timezone-free)

    static let calendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC")!
        return calendar
    }()

    static func parse(_ iso: String) -> Date? {
        let parts = iso.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2], hour: 12))
    }

    public static func addDays(_ iso: String, _ days: Int) -> String {
        guard let date = parse(iso), let moved = calendar.date(byAdding: .day, value: days, to: date) else { return iso }
        let c = calendar.dateComponents([.year, .month, .day], from: moved)
        return String(format: "%04d-%02d-%02d", c.year!, c.month!, c.day!)
    }

    /// Stand-in for `tally_platform::locale::format_weekday_date`: the year
    /// appears only outside `today`'s year ("Friday, December 4").
    static func longDate(_ iso: String, today: String) -> String {
        guard let date = parse(iso) else { return iso }
        let formatter = DateFormatter()
        formatter.calendar = calendar
        formatter.timeZone = calendar.timeZone
        formatter.locale = Locale(identifier: "en_US")
        let sameYear = iso.prefix(4) == today.prefix(4)
        formatter.setLocalizedDateFormatFromTemplate(sameYear ? "EEEEMMMMd" : "EEEEMMMMdy")
        return formatter.string(from: date)
    }
}
