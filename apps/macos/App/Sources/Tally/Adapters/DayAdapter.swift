// The Day screen's side of the bridge: conforms TallyUI's `DayBackend` to the
// `day_*` methods of crates/tally-ffi/src/screens/day.rs and maps each bridge
// snapshot onto TallyUI's `DaySnapshot`.
//
// Swift decides nothing here: Rust opens dates (templates, pinning, the
// startup notice), applies keys, resolves held items, and translates every
// string (block labels, planner explanations, cost lines, the preview text,
// the header date, calendar event rows).
//
// Calendar events: whenever a snapshot shows a date the feed was not yet
// asked for, the adapter asks `CalendarFeed` to read it. The feed hands the
// events to the core and bumps the core's revision, which reloads this screen.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class DayAdapter: DayBackend {
    let session: TallySession
    private(set) var snapshot: TallyUI.DaySnapshot
    /// The app notice (undo/redo feedback) from the latest snapshot; the
    /// screen prefers it to its own notice.
    private(set) var appNotice: String?
    /// The kind of `appNotice`, as the core posted it.
    private(set) var appNoticeStyle: NoticeStyle = .error
    private let calendarFeed: CalendarFeed?
    /// The date last handed to `calendarFeed`.
    private var feedDate: String?

    init(session: TallySession, calendarFeed: CalendarFeed? = nil) {
        self.session = session
        self.calendarFeed = calendarFeed
        let bridged = session.daySnapshot()
        snapshot = Self.map(bridged)
        appNotice = bridged.appNotice
        appNoticeStyle = NoticeStyle(bridged.appNoticeKind)
        feedIfDateChanged(bridged.date)
    }

    /// Re-reads the Day cache without changing it (after the shell moved:
    /// a wake, undo, a mode switch).
    func reload() { apply(session.daySnapshot()) }

    // MARK: DayBackend

    /// Today in the local time zone, ISO `YYYY-MM-DD` (the jump-to-today key).
    var todayDate: String { Self.iso(Date()) }

    static func iso(_ date: Date) -> String {
        let parts = Calendar.current.dateComponents([.year, .month, .day], from: date)
        return String(format: "%04d-%02d-%02d", parts.year ?? 1970, parts.month ?? 1, parts.day ?? 1)
    }

    @discardableResult
    func open(date: String) -> Result<Bool, BackendError> {
        defer { reload() }
        do {
            return .success(try session.dayOpen(date: date))
        } catch let BridgeError.Refused(message) {
            return .failure(BackendError(message: message))
        } catch {
            return .failure(BackendError(message: error.localizedDescription))
        }
    }

    func refresh() { apply(session.dayRefresh()) }

    @discardableResult
    func handle(_ key: TallyUI.DayKey) -> TallyUI.DayAction? {
        let outcome = session.dayHandle(key: TallyFFI.DayKey(key))
        apply(outcome.snapshot)
        return outcome.action.map(TallyUI.DayAction.init)
    }

    @discardableResult
    func adjustWipCap(_ delta: Int8) -> TallyUI.DayAction? {
        let outcome = session.dayAdjustWipCap(delta: delta)
        apply(outcome.snapshot)
        return outcome.action.map(TallyUI.DayAction.init)
    }

    @discardableResult
    func resolveHeld(_ action: TallyUI.DayHeldResolution) -> TallyUI.DayAction? {
        let resolution: TallyFFI.DayHeldResolution = switch action {
        case .swap: .swap
        case .defer: .defer
        case .dismiss: .dismiss
        }
        let outcome = session.dayResolveHeld(resolution: resolution)
        apply(outcome.snapshot)
        return outcome.action.map(TallyUI.DayAction.init)
    }

    func setNotice(_ message: String?) { apply(session.daySetNotice(notice: message)) }

    @discardableResult
    func editBlock(_ id: DayBlockID, start: Int, end: Int, kind: CalendarBlockKind,
                   flexibility: CalendarFlexibility) -> TallyUI.DayAction? {
        let bridgedKind: PlanningBlockKind = switch kind {
        case .deep: .deep
        case .reactive: .reactive
        case .admin: .admin
        }
        let outcome = session.dayEditBlock(
            block: id, startMin: UInt16(clamping: start), endMin: UInt16(clamping: end),
            kind: bridgedKind, flexibility: flexibility == .committed ? .committed : .flexible
        )
        apply(outcome.snapshot)
        return outcome.action.map(TallyUI.DayAction.init)
    }

    @discardableResult
    func saveTemplate(everyWeekday: Bool) -> TallyUI.DayAction? {
        let outcome = session.daySaveTemplate(everyWeekday: everyWeekday)
        apply(outcome.snapshot)
        return outcome.action.map(TallyUI.DayAction.init)
    }

    @discardableResult
    func planTask(_ task: DayTaskID, into block: DayBlockID) -> TallyUI.DayAction? {
        afterPlanChange(session.planTaskInto(task: task, block: block))
    }

    @discardableResult
    func unplanTask(_ task: DayTaskID) -> TallyUI.DayAction? {
        afterPlanChange(session.unplanTask(task: task))
    }

    /// The shell already rebuilt the Day cache; a refusal becomes the notice.
    private func afterPlanChange(_ refusal: String?) -> TallyUI.DayAction? {
        if let refusal {
            apply(session.daySetNotice(notice: refusal))
            return nil
        }
        apply(session.daySnapshot())
        return .changed
    }

    // MARK: Mapping

    private func apply(_ bridged: TallyFFI.DaySnapshot) {
        snapshot = Self.map(bridged)
        appNotice = bridged.appNotice
        appNoticeStyle = NoticeStyle(bridged.appNoticeKind)
        feedIfDateChanged(bridged.date)
    }

    private func feedIfDateChanged(_ date: String) {
        guard date != feedDate else { return }
        feedDate = date
        calendarFeed?.show(date: date)
    }

    static func map(_ day: TallyFFI.DaySnapshot) -> TallyUI.DaySnapshot {
        TallyUI.DaySnapshot(
            date: day.date,
            dateLabel: day.dateLabel,
            followsToday: day.followsToday,
            selectedBlock: day.selectedBlock,
            selectedTask: day.selectedTask,
            unplannedFocused: day.unplannedFocused,
            selectedUnplanned: day.selectedUnplanned,
            heldCount: Int(day.heldCount),
            held: day.held.map(held),
            heldFocused: day.heldFocused,
            selectedHeld: day.selectedHeld,
            heldPreview: day.heldPreview.map(preview),
            notice: day.notice,
            timeline: DayTimeline(blocks: day.blocks.map(block), unplanned: day.unplanned.map(item),
                                  gapEvents: day.gapEvents.map(gapEvent), allDay: day.allDay,
                                  allDayLabel: day.allDayLabel),
            wipStarted: Int(day.wipStarted),
            wipCap: Int(day.wipCap),
            week: week(day.week),
            nowMinute: day.nowMin.map(Int.init),
            // ISO dates compare as text; the shell's today is the local date.
            isPast: day.date < iso(Date())
        )
    }

    private static func week(_ strip: DayWeekStrip) -> WeekStrip {
        WeekStrip(
            days: strip.days.map {
                StripDay(date: $0.date, weekdayLabel: $0.weekdayLabel, dayLabel: $0.dayLabel,
                         committedMin: Int($0.committedMin), capacityMin: Int($0.capacityMin),
                         openCount: Int($0.openCount), isToday: $0.isToday, isShown: $0.isShown)
            },
            totalsLabel: strip.totalsLabel
        )
    }

    private static func spans(_ spans: [BridgeSpan]) -> [InlineSpanModel] {
        spans.map {
            InlineSpanModel(text: $0.text, bold: $0.bold, italic: $0.italic, code: $0.code, strike: $0.strike, link: $0.link)
        }
    }

    private static func item(_ row: DayItem) -> DayItemRow {
        DayItemRow(taskId: row.taskId, title: row.title, titleSpans: spans(row.titleSpans),
                   minutes: Int(row.minutes), explanation: row.explanation, proposed: row.proposed,
                   hardDeadline: row.hardDeadline, overdue: row.overdue, priority: Int(row.priority), started: row.started,
                   repeatLabel: row.repeatLabel)
    }

    private static func block(_ row: DayBlock) -> DayBlockRow {
        DayBlockRow(id: row.id, startMin: Int(row.startMin), endMin: Int(row.endMin), label: row.label,
                    kind: CalendarBlockKind(row.kind), initial: row.initial,
                    flexibility: CalendarFlexibility(row.flexibility), usedMin: Int(row.usedMin), capacityMin: Int(row.capacityMin), items: row.items.map(item),
                    events: row.events.map(blockEvent))
    }

    private static func event(_ event: DayEvent) -> DayEventRow {
        DayEventRow(timeLabel: event.timeLabel, title: event.title, calendarName: event.calendarName,
                    calendarColor: event.calendarColor, note: event.note)
    }

    private static func blockEvent(_ row: TallyFFI.DayBlockEvent) -> TallyUI.DayBlockEvent {
        TallyUI.DayBlockEvent(beforeItem: Int(row.beforeItem), row: event(row.event))
    }

    private static func gapEvent(_ row: TallyFFI.DayGapEvent) -> TallyUI.DayGapEvent {
        TallyUI.DayGapEvent(afterBlock: row.afterBlock, row: event(row.event))
    }

    private static func held(_ row: DayHeld) -> DayHeldRow {
        let cost: TallyUI.DayHeldCost = switch row.cost {
        case .noFit: .noFit
        case .fitsFree: .fitsFree
        case .displaces(let minutes): .displaces(Int(minutes))
        }
        return DayHeldRow(id: row.id, taskId: row.taskId, title: row.title, titleSpans: spans(row.titleSpans),
                          proposedAction: row.proposedAction == .swap ? .swap : .defer, cost: cost,
                          actionLabel: row.actionLabel, detailLabel: row.detailLabel)
    }

    private static func preview(_ preview: DayPreview) -> DayHeldPreview {
        DayHeldPreview(
            heldId: preview.heldId, blockId: preview.blockId, freedMin: Int(preview.freedMin),
            targetLabel: preview.targetLabel, costLabel: preview.costLabel,
            rows: preview.rows.map {
                DayHeldPreviewRow(taskId: $0.taskId, title: $0.title, titleSpans: spans($0.titleSpans),
                                  minutes: Int($0.minutes), nextFit: $0.nextFit, nextLabel: $0.nextLabel)
            }
        )
    }
}

extension TallyFFI.DayKey {
    init(_ key: TallyUI.DayKey) {
        switch key {
        case .acceptAll: self = .acceptAll
        case .acceptBlock: self = .acceptBlock
        case .nextBlock: self = .nextBlock
        case .prevBlock: self = .prevBlock
        case .nextTask: self = .nextTask
        case .prevTask: self = .prevTask
        case .unplanTask: self = .unplanTask
        case .newBlock: self = .newBlock
        case .cycleKind: self = .cycleKind
        case .toggleFlexibility: self = .toggleFlexibility
        case .deleteBlock: self = .deleteBlock
        case .holdSelected: self = .holdSelected
        case .nextHeld: self = .nextHeld
        case .prevHeld: self = .prevHeld
        case .resolveSwap: self = .resolveSwap
        case .resolveDefer: self = .resolveDefer
        case .resolveDismiss: self = .resolveDismiss
        case .escape: self = .escape
        case .prevDay: self = .prevDay
        case .nextDay: self = .nextDay
        case .prevWeek: self = .prevWeek
        case .nextWeek: self = .nextWeek
        case .focusUnplanned: self = .focusUnplanned
        case .nextUnplanned: self = .nextUnplanned
        case .prevUnplanned: self = .prevUnplanned
        case .placeTask: self = .placeTask
        case .shiftEarlier: self = .shiftEarlier
        case .shiftLater: self = .shiftLater
        case .endEarlier: self = .endEarlier
        case .endLater: self = .endLater
        }
    }
}

extension TallyUI.DayAction {
    init(_ action: TallyFFI.DayAction) {
        switch action {
        case .changed: self = .changed
        case .leave: self = .leave
        }
    }
}
