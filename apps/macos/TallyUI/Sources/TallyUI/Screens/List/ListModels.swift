// The list screen's value types, mirroring tally-viewmodel's
// `TaskListViewModel` (crates/tally-viewmodel/src/view_model.rs) and the drag
// model (drag.rs). Names follow Rust; they live in the `TaskList` namespace so
// they cannot collide with other screens in the shared TallyUI module.

import Foundation

public enum TaskList {
    /// `TaskListRow`: one row's display data, built once per refresh.
    public struct Row: Identifiable, Hashable, Sendable {
        /// The task's ULID.
        public var id: String
        /// The title as typed.
        public var title: String
        /// The title parsed once as inline markdown (`parse_title`).
        public var titleSpans: [InlineSpanModel]
        /// Priority and hint, formatted by Rust (`meta_line`), e.g.
        /// "P2 · by Fri · Work". The due date is `dueLabel`, not part of this.
        public var meta: String
        /// "P1" through "P4".
        public var priority: String
        /// `started`: active and started, the rows the WIP meter counts.
        public var started: Bool
        /// `due_label`: relative due wording ("due Fri"); empty without a due date.
        public var dueLabel: String
        /// `due_tone`: how the due label is coloured.
        public var dueTone: DueTone
        /// `snoozed_label`: "snoozed until Mon 09:00" for a task snoozed into
        /// the future; empty when awake. A non-empty label dims the row.
        public var snoozedLabel: String
        /// `block_label`: "Today 09:00", the block the task is planned into;
        /// empty when it is in none.
        public var blockLabel: String
        /// That block's kind, for the chip's colour.
        public var blockKind: CalendarBlockKind?
        /// `repeat_label`: the repeat rule's short label ("every 3 days");
        /// empty when the task does not repeat.
        public var repeatLabel: String

        /// `DueTone`: how urgent a row's due date is.
        public enum DueTone: Hashable, Sendable {
            /// No due date, or one after today.
            case none
            /// Due today.
            case today
            /// Due before today.
            case overdue
        }

        public init(
            id: String, title: String, titleSpans: [InlineSpanModel], meta: String, priority: String,
            started: Bool = false, dueLabel: String = "", dueTone: DueTone = .none,
            snoozedLabel: String = "", blockLabel: String = "", blockKind: CalendarBlockKind? = nil,
            repeatLabel: String = ""
        ) {
            self.id = id
            self.title = title
            self.titleSpans = titleSpans
            self.meta = meta
            self.priority = priority
            self.started = started
            self.dueLabel = dueLabel
            self.dueTone = dueTone
            self.snoozedLabel = snoozedLabel
            self.blockLabel = blockLabel
            self.blockKind = blockKind
            self.repeatLabel = repeatLabel
        }

        /// 1 (most urgent) through 4, for `PaperInk.priority`.
        public var priorityLevel: Int {
            Int(priority.dropFirst()) ?? 4
        }

        /// `row_meta`: the meta line as Rust builds it. It no longer carries the priority
        /// label (the ring says P1 to P4), so nothing is stripped here.
        public var displayMeta: String { meta }
    }

    /// `HeadingRow`: a section heading interleaved into a project view.
    public struct HeadingRow: Hashable, Sendable {
        /// Index into `rows` this heading appears before.
        public var at: Int
        /// The section's id; nil for the "No section" heading that introduces
        /// a project's unsectioned tasks.
        public var section: String?
        public var name: String
        /// Stored icon slug ("tabler:…"), if any.
        public var icon: String?

        public init(at: Int, section: String?, name: String, icon: String? = nil) {
            self.at = at
            self.section = section
            self.name = name
            self.icon = icon
        }
    }

    /// `ViewFilter`: which tasks the list shows.
    public enum ViewFilter: Hashable, Sendable {
        case all, inbox, today, waiting
        case project(String)

        public var projectID: String? {
            if case let .project(id) = self { return id }
            return nil
        }

        public var isProject: Bool { projectID != nil }
    }

    /// `ViewKey`: one keystroke the list understands.
    public enum ViewKey: CaseIterable, Hashable, Sendable {
        case up, down, enter, cmdK, escape, start, snooze, drop, delegate
        /// 1–4: set the selected task's priority (1 is the most urgent).
        case priority(Int)

        /// The payload-free cases; the four priority keys are listed once each.
        public static let allCases: [ViewKey] = [
            .up, .down, .enter, .cmdK, .escape, .start, .snooze, .drop, .delegate,
            .priority(1), .priority(2), .priority(3), .priority(4),
        ]

        /// `ViewKey::accepts_repeat`: destructive keys act once per press.
        public var acceptsRepeat: Bool {
            switch self {
            case .enter, .snooze, .start, .drop, .delegate, .priority: false
            case .up, .down, .cmdK, .escape: true
            }
        }
    }

    /// `ViewAction`: what the view still has to do after a key.
    public enum ViewAction: Hashable, Sendable {
        case complete(String)
        case focusSearch
        case clearSearch
        case start(String)
        case filter(ViewFilter)
        case snooze(String)
        case drop(String)
        case focusList
    }

    /// `DelegatePickerKey`: a key while the delegate picker is open.
    public enum DelegatePickerKey: Hashable, Sendable {
        case next, prev, confirm, cancel, backspace
        case char(Character)
    }

    /// A person the delegate picker can choose.
    public struct Person: Identifiable, Hashable, Sendable {
        public var id: String
        public var name: String
        public init(id: String, name: String) {
            self.id = id
            self.name = name
        }
    }

    /// The open delegate picker (`Picker::Person`) plus what the view draws.
    public struct DelegatePicker: Hashable, Sendable {
        /// Text typed into the filter.
        public var query: String
        /// Index of the highlighted match.
        public var selected: Int
        /// `delegate_matches`: people matching `query`, sorted by name.
        public var matches: [Person]
        /// `numeric_date(default_chase_date(today))`, formatted by Rust.
        public var chaseOn: String

        public init(query: String = "", selected: Int = 0, matches: [Person], chaseOn: String) {
            self.query = query
            self.selected = selected
            self.matches = matches
            self.chaseOn = chaseOn
        }
    }

    /// The project shown by a project filter, for the header.
    public struct ProjectHeader: Hashable, Sendable {
        public var id: String
        public var name: String
        /// "#RRGGBB", if set.
        public var color: String?
        /// Stored icon slug, if set.
        public var icon: String?
        /// The folder the project is filed in, if any.
        public var folder: String?

        public init(id: String, name: String, color: String? = nil, icon: String? = nil, folder: String? = nil) {
            self.id = id
            self.name = name
            self.color = color
            self.icon = icon
            self.folder = folder
        }
    }

    /// `DropTarget`: where a dragged task can land.
    public enum DropTarget: Hashable, Sendable {
        /// A project; the task is filed into it.
        case project(String)
        /// The inbox; the task is removed from its project.
        case inbox
    }

    /// The result of `drop_task` / `apply_drop`.
    public enum DropOutcome: Equatable, Sendable {
        /// A command ran. `notice` is `inbox_drop_notice` for an Inbox drop
        /// out of a project.
        case moved(notice: String?)
        /// The task is gone or already there (`drop_command` returned None).
        case unchanged
        /// The command was refused, with the localized reason.
        case refused(String)
    }

    /// A command from the task context menu (`act_on_task`).
    public enum TaskCommand: Hashable, Sendable {
        case complete
        case setDueToday
        /// 1 through 4.
        case setPriority(Int)
        case snoozeTomorrow
        case drop
    }

    /// What an icon picker would change (`IconTarget`).
    public enum IconTarget: Hashable, Sendable {
        case project(String)
        case section(String)
    }

    /// Started tasks and the configured cap, for the WIP meter.
    public struct Wip: Hashable, Sendable {
        public var started: UInt32
        public var cap: UInt8
        public init(started: UInt32, cap: UInt8) {
            self.started = started
            self.cap = cap
        }
    }

    /// Everything the list draws, read after every backend call. Mirrors the
    /// public fields of `TaskListViewModel` plus the few app values the list
    /// shows (today's label, the project header).
    public struct Snapshot: Sendable {
        /// Current search text.
        public var query: String
        /// Task the keyboard cursor is on.
        public var selected: String?
        /// `display_rows`, in order.
        public var rows: [Row]
        /// Changes whenever `rows` or `headings` change, so a 50k-row list
        /// never has to be compared element by element.
        public var rowsRevision: UInt64
        public var headings: [HeadingRow]
        public var viewFilter: ViewFilter
        public var inboxCount: UInt32
        public var wip: Wip
        public var delegatePicker: DelegatePicker?
        /// `completing()`: rows playing their completion animation, oldest first.
        public var completing: [String]
        /// `error()`: the most recent refusal, for the notice.
        public var error: String?
        /// The viewed project, when `viewFilter` is a project.
        public var projectHeader: ProjectHeader?
        /// `long_date(today)`, e.g. "Thursday, 4 December".
        public var todayLabel: String
        /// View ▸ Show Snoozed is on.
        public var showSnoozed: Bool
        /// Snoozed tasks this view would list with the toggle on, counted whether
        /// or not `showSnoozed` is on.
        public var snoozedCount: UInt32

        public init(
            query: String = "",
            selected: String? = nil,
            rows: [Row] = [],
            rowsRevision: UInt64 = 0,
            headings: [HeadingRow] = [],
            viewFilter: ViewFilter = .all,
            inboxCount: UInt32 = 0,
            wip: Wip = Wip(started: 0, cap: 3),
            delegatePicker: DelegatePicker? = nil,
            completing: [String] = [],
            error: String? = nil,
            projectHeader: ProjectHeader? = nil,
            todayLabel: String = "",
            showSnoozed: Bool = false,
            snoozedCount: UInt32 = 0
        ) {
            self.query = query
            self.selected = selected
            self.rows = rows
            self.rowsRevision = rowsRevision
            self.headings = headings
            self.viewFilter = viewFilter
            self.inboxCount = inboxCount
            self.wip = wip
            self.delegatePicker = delegatePicker
            self.completing = completing
            self.error = error
            self.projectHeader = projectHeader
            self.todayLabel = todayLabel
            self.showSnoozed = showSnoozed
            self.snoozedCount = snoozedCount
        }
    }

    /// One visual row: a section heading, a task, or (in a project view) the
    /// hover gap that adds a section there and the inline field that names it.
    public enum Slot: Hashable, Sendable {
        case heading(HeadingRow)
        case task(Int)
        /// A thin strip that reveals "Add section" on hover. The new section
        /// goes right after `after`, or first when nil.
        case addSection(after: String?)
        /// The open name field for a section going after `after`.
        case sectionDraft(after: String?)

        /// Whether this slot is part of the inline "Add section" flow.
        public var isSectionInsert: Bool {
            switch self {
            case .addSection, .sectionDraft: true
            case .heading, .task: false
            }
        }
    }

    /// Where a new section goes: right after `after`, or first when nil.
    public struct SectionPlace: Hashable, Sendable {
        public var after: String?
        public init(after: String?) { self.after = after }
    }

    /// Interleaves headings before the rows they anchor, like `list_panel`.
    /// Headings anchored at `rows` (empty sections at the end) close the list.
    /// Headings sharing an anchor keep the order they came in.
    ///
    /// With `sectionGaps`, a project view also gets an "Add section" gap at
    /// each boundary between sections: before the first section and after
    /// every section (the last one's gap sits before "No section", or ends
    /// the list). `draft`, when set, replaces the gap at its place with the
    /// name field; a draft with no matching gap is added at the end.
    public static func slots(rows: Int, headings: [HeadingRow], sectionGaps: Bool = false,
                             draft: SectionPlace? = nil) -> [Slot] {
        let sorted = headings.enumerated()
            .sorted { ($0.element.at, $0.offset) < ($1.element.at, $1.offset) }
            .map(\.element)
        var base: [Slot] = []
        base.reserveCapacity(rows + sorted.count)
        var next = 0
        for index in 0..<rows {
            while next < sorted.count, sorted[next].at <= index {
                base.append(.heading(sorted[next]))
                next += 1
            }
            base.append(.task(index))
        }
        while next < sorted.count {
            base.append(.heading(sorted[next]))
            next += 1
        }
        guard sectionGaps || draft != nil else { return base }

        func insert(_ place: SectionPlace) -> Slot {
            draft == place ? .sectionDraft(after: place.after) : .addSection(after: place.after)
        }
        var out: [Slot] = []
        out.reserveCapacity(base.count + headings.count + 2)
        var placed = false
        var previous: String?
        var sawSection = false
        var closed = false
        for slot in base {
            if case let .heading(heading) = slot, !closed {
                let place = SectionPlace(after: sawSection ? previous : nil)
                if sectionGaps || draft == place {
                    out.append(insert(place))
                    placed = placed || draft == place
                }
                if let section = heading.section {
                    previous = section
                    sawSection = true
                } else {
                    // "No section" comes last: no boundary after it.
                    closed = true
                }
            }
            out.append(slot)
        }
        if !closed {
            let place = SectionPlace(after: sawSection ? previous : nil)
            // A project with no sections gets its one gap at the top, so the
            // first section heads the loose tasks.
            if !sawSection {
                if sectionGaps || draft == place {
                    out.insert(insert(place), at: 0)
                    placed = placed || draft == place
                }
            } else if sectionGaps || draft == place {
                out.append(insert(place))
                placed = placed || draft == place
            }
        }
        if let draft, !placed {
            out.append(.sectionDraft(after: draft.after))
        }
        return out
    }

    /// Where a section heading dragged over `proposedRow` lands: the nearest
    /// boundary between sections (a heading, "No section", or the end when
    /// there is no "No section"), as the slot the insertion line sits above
    /// and the place among the other sections. Nil when the list has no
    /// section headings.
    public static func sectionDrop(slots: [Slot], proposedRow: Int, dragged: String) -> (row: Int, position: Int)? {
        var boundaries: [Int] = []
        var closed = false
        for (index, slot) in slots.enumerated() {
            guard case let .heading(heading) = slot else { continue }
            boundaries.append(index)
            if heading.section == nil { closed = true }
        }
        guard slots.contains(where: { if case let .heading(h) = $0 { h.section != nil } else { false } }) else { return nil }
        if !closed { boundaries.append(slots.count) }
        guard let nearest = boundaries.min(by: { abs($0 - proposedRow) < abs($1 - proposedRow) }) else { return nil }
        let position = slots.prefix(nearest).reduce(0) { count, slot in
            if case let .heading(heading) = slot, let section = heading.section, section != dragged { return count + 1 }
            return count
        }
        return (nearest, position)
    }

    /// The section a task dropped on `row` goes into: the heading at or above
    /// it ("No section" is nil). Returns the row to highlight, clamped to the
    /// list, or nil when the list has no section headings above that row.
    public static func taskDropSection(slots: [Slot], row: Int) -> (row: Int, section: String?)? {
        guard !slots.isEmpty else { return nil }
        let row = min(max(row, 0), slots.count - 1)
        for index in stride(from: row, through: 0, by: -1) {
            if case let .heading(heading) = slots[index] { return (row, heading.section) }
        }
        return nil
    }

    /// `filter_title`: the list title when no project is open.
    public static func title(for filter: ViewFilter, project: ProjectHeader?) -> String {
        switch filter {
        case .all: L("All tasks")
        case .inbox: L("Inbox")
        case .today: L("Today")
        case .waiting: L("Waiting")
        case .project: project?.name ?? L("Project")
        }
    }

    /// The header's count line (`tn("{} open task", "{} open tasks")`).
    public static func summary(count: Int) -> String {
        switch count {
        case 0: L("No open tasks")
        case 1: LF("{} open task", "1")
        default: LF("{} open tasks", count.formatted())
        }
    }

    /// The colours offered for a project (`PROJECT_COLOURS`).
    public static let projectColours = ManagementPalette.projectColours
}
