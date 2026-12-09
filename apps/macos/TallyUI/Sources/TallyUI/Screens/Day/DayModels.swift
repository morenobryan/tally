// Snapshot and intent types for the Day screen.
//
// They mirror tally-viewmodel's `DayViewModel` (view_model.rs) field for
// field, so the wave-2 bridge can copy the Rust cache straight across. Every
// string here (labels, explanations, cost lines) is already localised by Rust.

import Foundation
import os

public typealias DayBlockID = String
public typealias DayTaskID = String
public typealias DayHeldID = String

/// One task row inside a block or the unplanned column (`DayItemRow`).
public struct DayItemRow: Hashable, Sendable, Identifiable {
    public var taskId: DayTaskID
    public var title: String
    /// Title parsed by Rust as inline markdown.
    public var titleSpans: [InlineSpanModel]
    /// Estimated minutes the task needs.
    public var minutes: Int
    /// Planner explanation (localised); empty for planned work.
    public var explanation: String
    /// Whether this row is a proposal rather than accepted work.
    public var proposed: Bool
    /// The explanation cites a hard deadline (drawn with a flag).
    public var hardDeadline: Bool
    /// The hard deadline is before today (danger tone, with words).
    public var overdue: Bool
    /// Priority 1 (P1) through 4 (P4): the ring's colour.
    public var priority: Int
    /// Active and started: the ring's half-fill.
    public var started: Bool
    /// The repeat rule's short label ("every 3 days"); empty when the task
    /// does not repeat.
    public var repeatLabel: String

    public var id: String { (proposed ? "p:" : "t:") + taskId }

    public init(taskId: DayTaskID, title: String, titleSpans: [InlineSpanModel]? = nil, minutes: Int, explanation: String = "", proposed: Bool, hardDeadline: Bool = false, overdue: Bool = false, priority: Int = 4, started: Bool = false, repeatLabel: String = "") {
        self.taskId = taskId
        self.title = title
        self.titleSpans = titleSpans ?? [InlineSpanModel(text: title)]
        self.minutes = minutes
        self.explanation = explanation
        self.proposed = proposed
        self.hardDeadline = hardDeadline
        self.overdue = overdue
        self.priority = priority
        self.started = started
        self.repeatLabel = repeatLabel
    }
}

/// One calendar event, read-only (`DayEvent`). Every string is built by Rust.
public struct DayEventRow: Hashable, Sendable {
    /// The event's real start and end, never clipped (`10:00–10:30`).
    public var timeLabel: String
    public var title: String
    public var calendarName: String
    /// The calendar's colour as `#RRGGBB`; only the decorative dot uses it.
    public var calendarColor: String
    /// "continued", "continues after", both joined by " · ", or empty.
    public var note: String

    public init(timeLabel: String, title: String, calendarName: String, calendarColor: String, note: String = "") {
        self.timeLabel = timeLabel
        self.title = title
        self.calendarName = calendarName
        self.calendarColor = calendarColor
        self.note = note
    }
}

/// An event drawn inside a block's card (`DayBlockEvent`).
public struct DayBlockEvent: Hashable, Sendable {
    /// The index in the block's `items` the event is drawn before;
    /// `items.count` means after the last task.
    public var beforeItem: Int
    public var row: DayEventRow

    public init(beforeItem: Int, row: DayEventRow) {
        self.beforeItem = beforeItem
        self.row = row
    }
}

/// An event that overlaps no block, drawn between the cards (`DayGapEvent`).
public struct DayGapEvent: Hashable, Sendable {
    /// The card it follows; nil puts it before the first card.
    public var afterBlock: DayBlockID?
    public var row: DayEventRow

    public init(afterBlock: DayBlockID?, row: DayEventRow) {
        self.afterBlock = afterBlock
        self.row = row
    }
}

/// One block on the day's timeline (`DayBlockRow`).
public struct DayBlockRow: Hashable, Sendable, Identifiable {
    public var id: DayBlockID
    /// First minute, counted from local midnight.
    public var startMin: Int
    /// One past the last minute.
    public var endMin: Int
    /// Display label such as `09:00–11:00 · Deep · Committed`.
    public var label: String
    /// What kind of work the block holds: the items' stripe colour.
    public var kind: CalendarBlockKind
    /// The kind's one-letter glyph (D/R/A; P/R/A in pt-BR), from the core.
    public var initial: String
    /// Committed or Flexible (the block editor starts from it).
    public var flexibility: CalendarFlexibility
    /// Minutes already committed to the block.
    public var usedMin: Int
    /// The block's whole length in minutes.
    public var capacityMin: Int
    /// Planned work followed by the proposal's items, in plan order.
    public var items: [DayItemRow]
    /// Calendar events overlapping the block, drawn among `items`.
    public var events: [DayBlockEvent]

    public init(id: DayBlockID, startMin: Int, endMin: Int, label: String, kind: CalendarBlockKind = .deep, initial: String? = nil,
                flexibility: CalendarFlexibility = .committed, usedMin: Int, capacityMin: Int, items: [DayItemRow],
                events: [DayBlockEvent] = []) {
        self.id = id
        self.flexibility = flexibility
        self.startMin = startMin
        self.endMin = endMin
        self.label = label
        self.kind = kind
        self.initial = initial ?? Self.fallbackInitial(kind)
        self.usedMin = usedMin
        self.capacityMin = capacityMin
        self.items = items
        self.events = events
    }

    /// English initials for the mock and tests; the app always passes the core's.
    static func fallbackInitial(_ kind: CalendarBlockKind) -> String {
        switch kind {
        case .deep: "D"
        case .reactive: "R"
        case .admin: "A"
        }
    }

    /// Accepted work only, in order: the rows the task cursor can visit.
    public var plannedTaskIds: [DayTaskID] { items.filter { !$0.proposed }.map(\.taskId) }
}

/// The cached day timeline (`DayTimeline`).
public struct DayTimeline: Hashable, Sendable {
    public var blocks: [DayBlockRow]
    /// Candidate work no block could take, in planner order.
    public var unplanned: [DayItemRow]
    /// Events that overlap no block, in time order.
    public var gapEvents: [DayGapEvent]
    /// All-day event titles; empty hides the all-day line.
    public var allDay: [String]
    /// "All day", localised by Rust.
    public var allDayLabel: String

    public init(blocks: [DayBlockRow] = [], unplanned: [DayItemRow] = [], gapEvents: [DayGapEvent] = [],
                allDay: [String] = [], allDayLabel: String = "") {
        self.blocks = blocks
        self.unplanned = unplanned
        self.gapEvents = gapEvents
        self.allDay = allDay
        self.allDayLabel = allDayLabel
    }
}

/// `tally_core::ProposedAction`.
public enum DayProposedAction: String, Hashable, Sendable {
    case swap, `defer`
}

/// `HeldCost`: the cached cost of swapping a held task into today's plan.
public enum DayHeldCost: Hashable, Sendable {
    case noFit
    case fitsFree
    case displaces(Int)
}

/// One interruption waiting in the held lane (`HeldRow`).
public struct DayHeldRow: Hashable, Sendable, Identifiable {
    public var id: DayHeldID
    public var taskId: DayTaskID
    public var title: String
    public var titleSpans: [InlineSpanModel]
    public var proposedAction: DayProposedAction
    public var cost: DayHeldCost
    /// Localised `swap` / `defer`.
    public var actionLabel: String
    /// Localised cost line.
    public var detailLabel: String

    public init(id: DayHeldID, taskId: DayTaskID, title: String, titleSpans: [InlineSpanModel]? = nil, proposedAction: DayProposedAction, cost: DayHeldCost, actionLabel: String, detailLabel: String) {
        self.id = id
        self.taskId = taskId
        self.title = title
        self.titleSpans = titleSpans ?? [InlineSpanModel(text: title)]
        self.proposedAction = proposedAction
        self.cost = cost
        self.actionLabel = actionLabel
        self.detailLabel = detailLabel
    }
}

/// One displaced task inside the open swap preview (`HeldPreviewRow`).
public struct DayHeldPreviewRow: Hashable, Sendable, Identifiable {
    public var taskId: DayTaskID
    public var title: String
    public var titleSpans: [InlineSpanModel]
    /// Minutes the task would free.
    public var minutes: Int
    /// Block the task would fit into afterwards; nil means no fit.
    public var nextFit: DayBlockID?
    /// That block's label, or the localised "no fit" (built by Rust).
    public var nextLabel: String

    public var id: DayTaskID { taskId }

    public init(taskId: DayTaskID, title: String, titleSpans: [InlineSpanModel]? = nil, minutes: Int, nextFit: DayBlockID?, nextLabel: String) {
        self.taskId = taskId
        self.title = title
        self.titleSpans = titleSpans ?? [InlineSpanModel(text: title)]
        self.minutes = minutes
        self.nextFit = nextFit
        self.nextLabel = nextLabel
    }
}

/// The open swap preview: `DayViewModel::held_preview` (the held id and the
/// `SwapPreview` fields the screen paints) plus `held_preview_rows`.
public struct DayHeldPreview: Hashable, Sendable {
    public var heldId: DayHeldID
    /// Block the arriving task would enter.
    public var blockId: DayBlockID
    /// Total minutes the displaced tasks free.
    public var freedMin: Int
    /// The target block's label, or "an open block" (built by Rust).
    public var targetLabel: String
    /// "Frees N min" or "fits without displacing" (built by Rust).
    public var costLabel: String
    public var rows: [DayHeldPreviewRow]

    public init(heldId: DayHeldID, blockId: DayBlockID, freedMin: Int, targetLabel: String, costLabel: String, rows: [DayHeldPreviewRow]) {
        self.heldId = heldId
        self.blockId = blockId
        self.freedMin = freedMin
        self.targetLabel = targetLabel
        self.costLabel = costLabel
        self.rows = rows
    }
}

/// One cell of the week strip (`StripDay`).
public struct StripDay: Hashable, Sendable, Identifiable {
    /// ISO `YYYY-MM-DD`.
    public var date: String
    /// Short weekday in the app language, sentence case ("Mon").
    public var weekdayLabel: String
    /// The day of the month ("25").
    public var dayLabel: String
    /// Minutes in the date's committed blocks.
    public var committedMin: Int
    /// Minutes in all of the date's blocks.
    public var capacityMin: Int
    /// Open tasks due on the date.
    public var openCount: Int
    /// The date is today.
    public var isToday: Bool
    /// Day is showing this date.
    public var isShown: Bool

    public var id: String { date }

    public init(date: String, weekdayLabel: String, dayLabel: String, committedMin: Int, capacityMin: Int, openCount: Int, isToday: Bool, isShown: Bool) {
        self.date = date
        self.weekdayLabel = weekdayLabel
        self.dayLabel = dayLabel
        self.committedMin = committedMin
        self.capacityMin = capacityMin
        self.openCount = openCount
        self.isToday = isToday
        self.isShown = isShown
    }
}

/// The week around the shown day (`WeekStrip`).
public struct WeekStrip: Hashable, Sendable {
    /// Monday through Sunday.
    public var days: [StripDay]
    /// "Week: 5 h committed · 2.5 h flexible · 7 not planned overall", built by Rust.
    public var totalsLabel: String

    public init(days: [StripDay] = [], totalsLabel: String = "") {
        self.days = days
        self.totalsLabel = totalsLabel
    }

    /// "Nov 30 – Dec 6": the dates the strip spans, so paging by week says
    /// where it landed. Nil for an empty strip.
    public var rangeLabel: String? {
        guard let first = days.first?.date, let last = days.last?.date,
              let from = Self.shortDate(first), let to = Self.shortDate(last) else { return nil }
        return "\(from) – \(to)"
    }

    private static func shortDate(_ iso: String) -> String? {
        DayDateFormat.string(iso, .dayMonth)
    }
}

/// Formats the ISO dates the Day screen names itself, in the app language.
/// The formatters are built once per language and pattern: building one is
/// the expensive part, and the week strip and empty text redraw often.
enum DayDateFormat {
    enum Pattern: Sendable {
        /// "Saturday" / "sábado".
        case weekday
        /// "Nov 30" / "30 de nov.".
        case dayMonth
    }

    private static let utc = TimeZone(identifier: "UTC")!

    // DateFormatter is not Sendable, but formatting with one is thread-safe;
    // the lock guards only the dictionary.
    private static let formatters = OSAllocatedUnfairLock<[String: DateFormatter]>(uncheckedState: [:])

    /// `iso` (`YYYY-MM-DD`) in `pattern`, or nil when it is not a date.
    static func string(_ iso: String, _ pattern: Pattern) -> String? {
        let parts = iso.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = utc
        guard let date = calendar.date(from: DateComponents(year: parts[0], month: parts[1], day: parts[2])) else {
            return nil
        }
        return formatter(pattern).string(from: date)
    }

    private static func formatter(_ pattern: Pattern) -> DateFormatter {
        let locale = Localization.isPortuguese ? "pt_BR" : "en_US"
        let key = "\(locale) \(pattern)"
        return formatters.withLockUnchecked { cache in
            if let built = cache[key] { return built }
            let formatter = DateFormatter()
            formatter.locale = Locale(identifier: locale)
            formatter.timeZone = utc
            switch pattern {
            case .weekday: formatter.dateFormat = "EEEE"
            case .dayMonth: formatter.setLocalizedDateFormatFromTemplate("dMMM")
            }
            cache[key] = formatter
            return formatter
        }
    }
}

/// Everything the Day screen paints: a copy of `DayViewModel`'s cache.
public struct DaySnapshot: Hashable, Sendable {
    /// Open date, ISO `YYYY-MM-DD`.
    public var date: String
    /// Locale-formatted full date for the header (`format_weekday_date`).
    public var dateLabel: String
    /// Whether the view moves to the new today at midnight.
    public var followsToday: Bool
    public var selectedBlock: DayBlockID?
    /// Planned task the cursor is on inside `selectedBlock`.
    public var selectedTask: DayTaskID?
    /// Whether the Not planned lane owns the navigation keys.
    public var unplannedFocused: Bool
    /// The Not planned row the cursor is on while the lane owns the keys.
    public var selectedUnplanned: DayTaskID?
    public var heldCount: Int
    /// Held rows, oldest arrival first.
    public var held: [DayHeldRow]
    /// Whether the held panel is open and owns the navigation keys.
    public var heldFocused: Bool
    public var selectedHeld: DayHeldID?
    public var heldPreview: DayHeldPreview?
    /// Message from the most recent failed action.
    public var notice: String?
    public var timeline: DayTimeline
    /// Started task count and cap, for the header meter.
    public var wipStarted: Int
    public var wipCap: Int
    /// The week strip between the header and the blocks.
    public var week: WeekStrip
    /// The current local minute while the shown day is today; nil on any
    /// other day. Drives the "Now" tag and the dimmed past blocks.
    public var nowMinute: Int?
    /// The shown date is before today: the day is read-only.
    public var isPast: Bool

    public init(date: String = "", dateLabel: String = "", followsToday: Bool = false, selectedBlock: DayBlockID? = nil, selectedTask: DayTaskID? = nil, unplannedFocused: Bool = false, selectedUnplanned: DayTaskID? = nil, heldCount: Int = 0, held: [DayHeldRow] = [], heldFocused: Bool = false, selectedHeld: DayHeldID? = nil, heldPreview: DayHeldPreview? = nil, notice: String? = nil, timeline: DayTimeline = DayTimeline(), wipStarted: Int = 0, wipCap: Int = 3, week: WeekStrip = WeekStrip(), nowMinute: Int? = nil, isPast: Bool = false) {
        self.date = date
        self.dateLabel = dateLabel
        self.followsToday = followsToday
        self.selectedBlock = selectedBlock
        self.selectedTask = selectedTask
        self.unplannedFocused = unplannedFocused
        self.selectedUnplanned = selectedUnplanned
        self.heldCount = heldCount
        self.held = held
        self.heldFocused = heldFocused
        self.selectedHeld = selectedHeld
        self.heldPreview = heldPreview
        self.notice = notice
        self.timeline = timeline
        self.wipStarted = wipStarted
        self.wipCap = wipCap
        self.week = week
        self.nowMinute = nowMinute
        self.isPast = isPast
    }
}

/// Where a block sits against the clock: today's running block is tagged and
/// the ones already over are dimmed. Other days have no clock.
public enum DayBlockTiming: Equatable, Sendable {
    case past, current, upcoming

    public static func status(of block: DayBlockRow, nowMinute: Int?) -> DayBlockTiming {
        guard let now = nowMinute else { return .upcoming }
        if now >= block.endMin { return .past }
        return now >= block.startMin ? .current : .upcoming
    }
}

/// The right-hand column's two lanes, drawn as a visible tab pair: the work no
/// block could take, and the held interruptions.
public enum DaySideTab: Equatable, Sendable, CaseIterable {
    case notPlanned, held

    public static func active(in day: DaySnapshot) -> DaySideTab { day.heldFocused ? .held : .notPlanned }
}

/// One keystroke the Day view understands (`DayKey`).
public enum DayKey: String, CaseIterable, Hashable, Sendable {
    case acceptAll, acceptBlock
    case nextBlock, prevBlock
    case nextTask, prevTask
    case unplanTask
    case newBlock
    case cycleKind
    case toggleFlexibility
    case deleteBlock
    case holdSelected
    case nextHeld, prevHeld
    case resolveSwap, resolveDefer, resolveDismiss
    case escape
    /// ← and → load the neighbouring day at once; ⌥← and ⌥→ jump a week.
    /// None auto-repeats: a hop can write a weekday template, so one press
    /// is one open, like a click.
    case prevDay, nextDay, prevWeek, nextWeek
    /// `p` gives the Not planned lane the keys; its cursor moves with j/k and
    /// ↵ puts the row into the first block it fits (`PlaceTask`).
    case focusUnplanned, nextUnplanned, prevUnplanned, placeTask
    /// ⌥↑ / ⌥↓ move the selected block 15 minutes; ⇧⌥↑ / ⇧⌥↓ move its end.
    case shiftEarlier, shiftLater, endEarlier, endLater

    /// `DayKey::accepts_repeat`: navigation may auto-repeat, and so may the
    /// nudges, so holding ⌥↓ walks a block down the day.
    public var acceptsRepeat: Bool {
        switch self {
        case .nextBlock, .prevBlock, .nextTask, .prevTask, .nextHeld, .prevHeld, .nextUnplanned, .prevUnplanned,
             .shiftEarlier, .shiftLater, .endEarlier, .endLater: true
        default: false
        }
    }
}

/// What the screen should do after a key was handled (`DayAction`).
public enum DayAction: Hashable, Sendable {
    /// The plan or a block changed.
    case changed
    /// Return to the task list.
    case leave
}

/// `tally_core::HeldResolution`.
public enum DayHeldResolution: String, Hashable, Sendable {
    case swap, `defer`, dismiss
}
