// A behaviourally faithful stand-in for the Rust side of the details modal,
// for the gallery and tests. It follows the rules of `DetailsDraft::command`
// and `is_unchanged`, `filtered_*`, `person_commands` and `default_chase_date`
// closely; its date and markdown parsers cover the common cases of
// `parse_date_input` and `parse_title`/`parse_notes` only.

@testable import TallyUI
import Foundation

@MainActor
public final class MockDetailsBackend: DetailsBackend {
    public struct Project: Hashable {
        public var id: String
        public var name: String
        public var archived = false
    }

    public struct Section: Hashable {
        public var id: String
        public var projectID: String
        public var name: String
        public var position: Int
    }

    public let today: DetailsDate
    public private(set) var tasks: [String: DetailsTask]
    public var projects: [Project]
    public var sections: [Section]
    public var persons: [DetailsPerson]
    /// The commands dispatched, in order, e.g. `EditTask t1`, `Delegate t1 ana`.
    public private(set) var dispatched: [String] = []
    /// When set, the next dispatch fails with this message, like a store error.
    public var refuseNextDispatch: String?
    /// When set, the next delegation is refused after any edit before it has
    /// committed: a partial failure.
    public var refuseNextDelegate: String?
    /// The Block picker's pairs, as the weekday templates would offer them.
    public var blockChoiceList: [RepeatBlockChoice] = [
        RepeatBlockChoice(startMin: 540, kind: "deep", label: "09:00 Deep", flexible: false),
        RepeatBlockChoice(startMin: 660, kind: "reactive", label: "11:00 Reactive", flexible: true),
        RepeatBlockChoice(startMin: 900, kind: "admin", label: "15:00 Admin", flexible: true),
    ]
    /// Every pair `blockLabel` was asked to name, oldest first.
    public private(set) var blockLabelRequests: [(startMin: UInt16, kind: String)] = []
    /// The Due date the last Repeat preview was asked against.
    public private(set) var lastPreviewDue: DetailsDate?

    public init(today: DetailsDate = .today(), tasks: [DetailsTask]? = nil) {
        self.today = today
        projects = [
            Project(id: "work", name: "Work"),
            Project(id: "home", name: "Home"),
            Project(id: "sync", name: "Sync engine"),
            Project(id: "garden", name: "Garden"),
            Project(id: "travel", name: "Travel 2027"),
            Project(id: "old", name: "Old plans", archived: true),
        ]
        sections = [
            Section(id: "planning", projectID: "work", name: "Planning", position: 0),
            Section(id: "reviews", projectID: "work", name: "Reviews", position: 1),
            Section(id: "hiring", projectID: "work", name: "Hiring", position: 2),
            Section(id: "repairs", projectID: "home", name: "Repairs", position: 0),
            Section(id: "admin", projectID: "home", name: "Admin", position: 1),
            Section(id: "protocol", projectID: "sync", name: "Protocol", position: 0),
        ]
        persons = [
            DetailsPerson(id: "sam", name: "Sam Okafor"),
            DetailsPerson(id: "ana", name: "Ana Souza"),
            DetailsPerson(id: "lea", name: "Léa Martin"),
            DetailsPerson(id: "kenji", name: "Kenji Watanabe"),
        ]
        let list = tasks ?? Self.sampleTasks(today: today)
        self.tasks = Dictionary(uniqueKeysWithValues: list.map { ($0.id, $0) })
    }

    /// The gallery's tasks: `draft` (Inbox, filed, markdown), `blank` (empty
    /// Active task), `done` (read-only person).
    public static func sampleTasks(today: DetailsDate) -> [DetailsTask] {
        [
            DetailsTask(
                id: "draft",
                title: "Draft the Q1 roadmap for the sync engine",
                notes: """
                ## Open questions
                Collect them from the *design review*; keep it to **one page**.

                - [x] Gather feedback from [the forum](https://example.com/forum)
                - [ ] Sketch the ~~two~~ three milestones
                - [ ] Share with Ana

                > Ship the smallest thing that proves the protocol.

                ```
                sync --dry-run --verbose
                ```

                | Milestone | Owner |
                | --- | --- |
                | Alpha | Sam |
                | Beta | Léa |
                """,
                dueOn: today.adding(days: 7),
                deadlineOn: nil,
                projectID: "work",
                sectionID: "planning",
                priority: 2,
                state: .inbox
            ),
            DetailsTask(
                id: "long",
                title: "Draft the quarterly roadmap for the sync engine, including the migration plan for existing vaults and the rollout schedule for each platform",
                projectID: "work", sectionID: "planning", priority: 3, state: .active
            ),
            DetailsTask(id: "blank", title: "Call the plumber", priority: 4, state: .active),
            DetailsTask(
                id: "chore", title: "Water the plants", notes: "The fern by the window takes half a jug.",
                dueOn: today.adding(days: 2), projectID: "home", priority: 3, state: .active,
                repeat: "every 3 days", repeatBlockStart: 900, repeatBlockKind: "admin"
            ),
            DetailsTask(
                id: "done", title: "Renew the passport", notes: "Booked for Tuesday.",
                dueOn: today.adding(days: -3), projectID: "home", sectionID: "admin",
                priority: 3, state: .done, assigneeID: "lea"
            ),
        ]
    }

    // MARK: Lookups

    public func task(id: String) -> DetailsTask? { tasks[id] }

    public func projects(matching query: String) -> [DetailsProject] {
        let folded = query.lowercased()
        return projects
            .filter { !$0.archived && Self.contains($0.name, folded) }
            .sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
            .map { DetailsProject(id: $0.id, name: $0.name) }
    }

    public func sections(of projectID: String, matching query: String) -> [DetailsSection] {
        let folded = query.lowercased()
        return sections
            .filter { $0.projectID == projectID && Self.contains($0.name, folded) }
            .sorted { ($0.position, $0.name.lowercased(), $0.id) < ($1.position, $1.name.lowercased(), $1.id) }
            .map { DetailsSection(id: $0.id, name: $0.name) }
    }

    public func persons(matching query: String) -> [DetailsPerson] {
        let folded = query.lowercased()
        return persons
            .filter { Self.contains($0.name, folded) }
            .sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
    }

    /// Rust's `str::contains` on lowercased text: an empty query matches all.
    private static func contains(_ name: String, _ folded: String) -> Bool {
        folded.isEmpty || name.lowercased().contains(folded)
    }

    public func projectName(id: String) -> String? { projects.first { $0.id == id }?.name }
    public func sectionName(id: String) -> String? { sections.first { $0.id == id }?.name }
    public func personName(id: String) -> String? { persons.first { $0.id == id }?.name }

    // MARK: Dates

    private static let shortFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = .autoupdatingCurrent
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.dateStyle = .short
        formatter.timeStyle = .none
        return formatter
    }()

    private static let monthFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = .autoupdatingCurrent
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.setLocalizedDateFormatFromTemplate("yMMMM")
        return formatter
    }()

    public func formatDate(_ date: DetailsDate) -> String {
        Self.shortFormatter.string(from: date.foundationDate)
    }

    /// The core's vocabulary (`i18n::relative_date`): English "Fri" / "12 Sep",
    /// Portuguese "sex" / "12 set", from fixed tables, not ICU.
    public func relativeDate(_ date: DetailsDate, today: DetailsDate) -> String {
        let days = DetailsDate.gregorian.dateComponents([.day], from: today.foundationDate, to: date.foundationDate).day ?? 0
        switch days {
        case -1: return L("yesterday")
        case 0: return L("today")
        case 1: return L("tomorrow")
        default:
            let pt = Localization.isPortuguese
            if (2...6).contains(days) {
                let names = pt ? ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"] : ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                return names[date.mondayOffset]
            }
            let months = pt
                ? ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"]
                : ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
            return "\(date.day) \(months[date.month - 1])"
        }
    }

    public func formatMonthYear(_ date: DetailsDate) -> String {
        Self.monthFormatter.string(from: date.foundationDate)
    }

    public func defaultChaseDate(today: DetailsDate) -> DetailsDate {
        // Two working days on, skipping Saturday and Sunday (`add_working_days`).
        var date = today
        var left = 2
        while left > 0 {
            date = date.adding(days: 1)
            if date.mondayOffset < 5 { left -= 1 }
        }
        return date
    }

    public func parseDate(_ input: String, today: DetailsDate) -> DetailsDate? {
        MockDetailsDates.parse(input, today: today)
            ?? Self.shortFormatter.date(from: input.trimmingCharacters(in: .whitespaces)).map {
                DetailsDate(DetailsDate.gregorian.dateComponents([.year, .month, .day], from: $0))
            }
    }

    // MARK: Markdown

    public func parseTitle(_ raw: String) -> [InlineSpanModel] {
        MockDetailsMarkdown.inline(raw, links: false)
    }

    public func parseNotes(_ raw: String) -> [DetailsNoteBlock] {
        MockDetailsMarkdown.blocks(raw)
    }

    // MARK: Repeat

    public var repeatLabels: RepeatFieldLabels {
        RepeatFieldLabels(repeat: L("Repeat"), block: L("Block"), noBlock: L("No block"))
    }

    /// Rust names the pair in the app; the mock echoes it in a fixed shape.
    public func blockLabel(startMin: UInt16, kind: String) -> String {
        blockLabelRequests.append((startMin, kind))
        return "\(kind) block at minute \(startMin)"
    }

    public func blockChoices(taskID: String) -> [RepeatBlockChoice] {
        tasks[taskID] == nil ? [] : blockChoiceList
    }

    public func repeatPreview(taskID: String, input: String, due: DetailsDate?) -> RepeatPreview {
        lastPreviewDue = due
        let text = input.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty { return .empty }
        guard let rule = MockRepeatRule(text) else { return RepeatPreview(ok: false, text: MockRepeatRule.refusal) }
        let dates = rule.next(3, from: due ?? today)
        let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
        let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        let day = { (date: DetailsDate, previous: DetailsDate?) -> String in
            let name = names[date.mondayOffset]
            if let previous, previous.month == date.month { return "\(name) \(date.day)" }
            return "\(name) \(date.day) \(months[date.month - 1])"
        }
        let label = rule.label.prefix(1).uppercased() + rule.label.dropFirst()
        return RepeatPreview(ok: true, text: LF("{} · next {}, then {}, {}", label, day(dates[0], nil),
                                                day(dates[1], dates[0]), day(dates[2], dates[1])))
    }

    // MARK: Save and delegate

    public func save(_ draft: DetailsDraft) -> DetailsSaveResult {
        guard let task = tasks[draft.taskID] else { return .refused(L("Tally is quitting")) }
        if isUnchanged(draft, task) { return .unchanged }
        switch edit(draft) {
        case .failure(let message): return .refused(message.message)
        case .success(let edited):
            if let message = dispatch("EditTask \(draft.taskID)") { return .refused(message) }
            tasks[draft.taskID] = edited
            return .saved
        }
    }

    public func delegate(_ draft: DetailsDraft, to personID: String) -> String? {
        guard var task = tasks[draft.taskID] else { return L("Tally is quitting") }
        if !isUnchanged(draft, task) {
            switch edit(draft) {
            case .failure(let message): return message.message
            case .success(let edited):
                if let message = dispatch("EditTask \(draft.taskID)") { return message }
                task = edited
                tasks[draft.taskID] = edited
            }
        }
        if let message = refuseNextDelegate {
            refuseNextDelegate = nil
            return message
        }
        if let message = dispatch("Delegate \(draft.taskID) \(personID)") { return message }
        task.state = .waiting
        task.assigneeID = personID
        tasks[draft.taskID] = task
        return nil
    }

    private func dispatch(_ command: String) -> String? {
        if let message = refuseNextDispatch {
            refuseNextDispatch = nil
            return message
        }
        dispatched.append(command)
        return nil
    }

    /// `DetailsDraft::command`: the task as the edit would leave it.
    private func edit(_ draft: DetailsDraft) -> Result<DetailsTask, BackendError> {
        guard var task = tasks[draft.taskID] else { return .failure(BackendError(message: L("Tally is quitting"))) }
        let text: (title: String, notes: String?)
        switch Self.text(draft) {
        case .failure(let error): return .failure(error)
        case .success(let value): text = value
        }
        let dueOn: DetailsDate?
        let deadlineOn: DetailsDate?
        switch parseOptional(draft.due, original: draft.originalDue) {
        case .failure(let error): return .failure(error)
        case .success(let value): dueOn = value
        }
        switch parseOptional(draft.deadline, original: draft.originalDeadline) {
        case .failure(let error): return .failure(error)
        case .success(let value): deadlineOn = value
        }
        if let dueOn, let deadlineOn, dueOn > deadlineOn {
            return .failure(BackendError(message: L("The due date is after the hard due date.")))
        }
        let rule = draft.repeat.trimmingCharacters(in: .whitespacesAndNewlines)
        if !rule.isEmpty && MockRepeatRule(rule) == nil {
            return .failure(BackendError(message: MockRepeatRule.refusal))
        }
        task.repeat = rule.isEmpty ? "" : MockRepeatRule(rule)!.label
        task.repeatBlockStart = rule.isEmpty ? nil : draft.repeatBlockStart
        task.repeatBlockKind = rule.isEmpty ? nil : draft.repeatBlockKind
        task.title = text.title
        task.notes = text.notes
        task.projectID = draft.projectID
        task.sectionID = draft.sectionID
        task.priority = draft.priority
        task.dueOn = dueOn
        task.deadlineOn = deadlineOn
        return .success(task)
    }

    private static let maxTitleGraphemes = 500
    private static let maxNotesGraphemes = 10_000

    private static func text(_ draft: DetailsDraft) -> Result<(title: String, notes: String?), BackendError> {
        let title = draft.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty { return .failure(BackendError(message: L("Add a title, then try again."))) }
        if title.count > maxTitleGraphemes {
            return .failure(BackendError(message: LF("Too long: {} characters, limit {}. Shorten it and press return.",
                                                     String(title.count), String(maxTitleGraphemes))))
        }
        let notes = draft.notes.trimmingCharacters(in: .whitespacesAndNewlines)
        if notes.count > maxNotesGraphemes {
            return .failure(BackendError(message: LF("Notes are too long: {} characters, limit {}. Shorten them and try again.",
                                                     String(notes.count), String(maxNotesGraphemes))))
        }
        return .success((title, notes.isEmpty ? nil : notes))
    }

    private func parseOptional(_ input: String, original: DetailsDate?) -> Result<DetailsDate?, BackendError> {
        let trimmed = input.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return .success(nil) }
        if let original, trimmed == formatDate(original) { return .success(original) }
        guard let date = parseDate(trimmed, today: today) else {
            return .failure(BackendError(message: LF("“{}” is not a date", trimmed)))
        }
        return .success(date)
    }

    /// `DetailsDraft::is_unchanged`. Dates compare as text, so a relative word
    /// such as "tomorrow" counts as a change.
    private func isUnchanged(_ draft: DetailsDraft, _ task: DetailsTask) -> Bool {
        guard case .success(let text) = Self.text(draft) else { return false }
        let format: (DetailsDate?) -> String = { $0.map(self.formatDate) ?? "" }
        return text.title == task.title
            && text.notes == task.notes
            && draft.originalDue == task.dueOn
            && draft.originalDeadline == task.deadlineOn
            && draft.due.trimmingCharacters(in: .whitespacesAndNewlines) == format(task.dueOn)
            && draft.deadline.trimmingCharacters(in: .whitespacesAndNewlines) == format(task.deadlineOn)
            && draft.projectID == task.projectID
            && draft.sectionID == task.sectionID
            && draft.priority == task.priority
            && draft.repeat.trimmingCharacters(in: .whitespacesAndNewlines) == task.repeat
            && draft.repeatBlockStart == task.repeatBlockStart
            && draft.repeatBlockKind == task.repeatBlockKind
    }
}

// MARK: - Mock repeat rules

/// The common shapes of `parse_repeat`: every day, every N days or weeks,
/// every <weekdays>, weekly, monthly on the Nth. Its label is the
/// normalised text, as `rule_label` would print it.
struct MockRepeatRule {
    static let refusal = L("Not a repeat rule. Try “every 3 days”, “every mon thu”, “monthly on the 1st”.")

    let label: String
    private let matches: (DetailsDate, DetailsDate) -> Bool

    init?(_ input: String) {
        let words = input.lowercased().split(separator: " ").map(String.init)
        let weekdays = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
        switch words {
        case ["daily"], ["every", "day"]:
            label = "every day"
            matches = { _, _ in true }
        case ["weekly"], ["every", "week"]:
            label = "every week"
            matches = { start, date in Self.days(start, date) % 7 == 0 }
        case let w where w.count == 3 && w[0] == "every" && Int(w[1]) != nil && ["days", "weeks"].contains(w[2]):
            let n = Int(w[1])! * (w[2] == "weeks" ? 7 : 1)
            guard n > 0 else { return nil }
            label = "every \(w[1]) \(w[2])"
            matches = { start, date in Self.days(start, date) % n == 0 }
        case let w where w.count == 4 && w[0] == "monthly" && w[1] == "on" && w[2] == "the":
            guard let n = Int(w[3].filter(\.isNumber)), (1...31).contains(n) else { return nil }
            label = input.lowercased()
            matches = { _, date in date.day == n }
        case let w where w.count >= 2 && w[0] == "every" && w.dropFirst().allSatisfy({ weekdays.contains(String($0.prefix(3))) }):
            let set = Set(w.dropFirst().map { weekdays.firstIndex(of: String($0.prefix(3)))! })
            label = "every " + w.dropFirst().map { String($0.prefix(3)) }.joined(separator: " ")
            matches = { _, date in set.contains(date.mondayOffset) }
        default:
            return nil
        }
    }

    private static func days(_ from: DetailsDate, _ to: DetailsDate) -> Int {
        DetailsDate.gregorian.dateComponents([.day], from: from.foundationDate, to: to.foundationDate).day ?? 0
    }

    /// The first `count` dates on or after `start` the rule lands on.
    func next(_ count: Int, from start: DetailsDate) -> [DetailsDate] {
        var dates: [DetailsDate] = []
        var date = start
        while dates.count < count {
            if matches(start, date) { dates.append(date) }
            date = date.adding(days: 1)
        }
        return dates
    }
}

// MARK: - Mock date parsing

/// The common cases of `tally_core::parse_date_input`: today, tomorrow, day
/// after tomorrow, next week, in N days/weeks, weekdays, next <weekday>, ISO,
/// and English month-and-day with an optional year.
enum MockDetailsDates {
    static let weekdays = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]
    static let months = ["january", "february", "march", "april", "may", "june", "july",
                         "august", "september", "october", "november", "december"]

    static func parse(_ input: String, today: DetailsDate) -> DetailsDate? {
        let text = input.trimmingCharacters(in: .whitespaces).lowercased()
        switch text {
        case "today": return today
        case "tomorrow": return today.adding(days: 1)
        default: break
        }
        if let iso = isoDate(text) { return iso }
        let words = text.replacingOccurrences(of: ",", with: " ").split(separator: " ").map(String.init)
        switch words.count {
        case 1:
            if let weekday = weekday(words[0]) { return nextInclusive(today, weekday) }
        case 2 where words[0] == "next" && words[1] == "week":
            return today.adding(days: 7)
        case 2 where words[0] == "next":
            if let weekday = weekday(words[1]) {
                return today.adding(days: -today.mondayOffset + 7 + weekday)
            }
        case 3 where words == ["day", "after", "tomorrow"]:
            return today.adding(days: 2)
        case 3 where words[0] == "in":
            guard let count = Int(words[1]), (1...10_000).contains(count) else { return nil }
            switch words[2] {
            case "day", "days": return today.adding(days: count)
            case "week", "weeks": return today.adding(days: count * 7)
            default: return nil
            }
        default: break
        }
        let parts: (month: Int, day: Int, year: Int?)?
        switch words.count {
        case 2:
            if let month = month(words[0]), let day = Int(words[1]) { parts = (month, day, nil) }
            else if let month = month(words[1]), let day = Int(words[0]) { parts = (month, day, nil) }
            else { parts = nil }
        case 3:
            if let month = month(words[0]), let day = Int(words[1]), let year = Int(words[2]) { parts = (month, day, year) }
            else if let month = month(words[1]), let day = Int(words[0]), let year = Int(words[2]) { parts = (month, day, year) }
            else { parts = nil }
        default: parts = nil
        }
        guard let parts else { return nil }
        if let year = parts.year { return valid(year, parts.month, parts.day) }
        for offset in 0...8 {
            if let date = valid(today.year + offset, parts.month, parts.day), date >= today { return date }
        }
        return nil
    }

    private static func isoDate(_ text: String) -> DetailsDate? {
        let pieces = text.split(separator: "-")
        guard pieces.count == 3, pieces[0].count == 4,
              let year = Int(pieces[0]), let month = Int(pieces[1]), let day = Int(pieces[2]) else { return nil }
        return valid(year, month, day)
    }

    private static func valid(_ year: Int, _ month: Int, _ day: Int) -> DetailsDate? {
        guard (1...12).contains(month), day >= 1 else { return nil }
        let date = DetailsDate(year: year, month: month, day: day)
        // Reject 31 April and the like: the round trip must land on the same day.
        let normalised = date.adding(days: 0)
        let check = DetailsDate.gregorian.dateComponents([.year, .month, .day], from: date.foundationDate)
        return DetailsDate(check) == date && normalised == date ? date : nil
    }

    private static func weekday(_ word: String) -> Int? {
        weekdays.firstIndex { $0 == word || ($0.hasPrefix(word) && word.count >= 3) }
    }

    private static func month(_ word: String) -> Int? {
        months.firstIndex { $0 == word || ($0.hasPrefix(word) && word.count >= 3) }.map { $0 + 1 }
    }

    /// The next `weekday` (0 = Monday), today included.
    private static func nextInclusive(_ today: DetailsDate, _ weekday: Int) -> DetailsDate {
        today.adding(days: (weekday - today.mondayOffset + 7) % 7)
    }
}

// MARK: - Mock markdown

/// A small CommonMark subset standing in for pulldown-cmark in the mock.
enum MockDetailsMarkdown {
    static func inline(_ raw: String, links: Bool) -> [InlineSpanModel] {
        var spans: [InlineSpanModel] = []
        parseInline(Array(raw), style: InlineSpanModel(text: ""), links: links, into: &spans)
        return spans
    }

    private static func parseInline(_ chars: [Character], style: InlineSpanModel, links: Bool,
                                    into spans: inout [InlineSpanModel]) {
        var buffer = ""
        func flush() {
            guard !buffer.isEmpty else { return }
            append(buffer, style: style, to: &spans)
            buffer = ""
        }
        func closing(_ marker: [Character], from start: Int) -> Int? {
            var index = start
            while index + marker.count <= chars.count {
                if Array(chars[index..<index + marker.count]) == marker, index > start { return index }
                index += 1
            }
            return nil
        }
        var index = 0
        while index < chars.count {
            let char = chars[index]
            let pair = index + 1 < chars.count ? [char, chars[index + 1]] : [char]
            if char == "`", let end = closing(["`"], from: index + 1) {
                flush()
                var code = style
                code.code = true
                append(String(chars[index + 1..<end]), style: code, to: &spans)
                index = end + 1
            } else if pair == ["*", "*"] || pair == ["_", "_"], let end = closing(pair, from: index + 2) {
                flush()
                var bold = style
                bold.bold = true
                parseInline(Array(chars[index + 2..<end]), style: bold, links: links, into: &spans)
                index = end + 2
            } else if pair == ["~", "~"], let end = closing(pair, from: index + 2) {
                flush()
                var strike = style
                strike.strike = true
                parseInline(Array(chars[index + 2..<end]), style: strike, links: links, into: &spans)
                index = end + 2
            } else if char == "*" || char == "_", let end = closing([char], from: index + 1) {
                flush()
                var italic = style
                italic.italic = true
                parseInline(Array(chars[index + 1..<end]), style: italic, links: links, into: &spans)
                index = end + 1
            } else if links, char == "[", let close = closing(["]", "("], from: index + 1),
                      let paren = chars[(close + 2)...].firstIndex(of: ")") {
                flush()
                var link = style
                link.link = String(chars[close + 2..<paren])
                parseInline(Array(chars[index + 1..<close]), style: link, links: false, into: &spans)
                index = paren + 1
            } else {
                buffer.append(char)
                index += 1
            }
        }
        flush()
    }

    /// Appends text, merging into the previous span when the style matches.
    private static func append(_ text: String, style: InlineSpanModel, to spans: inout [InlineSpanModel]) {
        guard !text.isEmpty else { return }
        var span = style
        span.text = text
        if var last = spans.last, sameStyle(last, span) {
            last.text += text
            spans[spans.count - 1] = last
        } else {
            spans.append(span)
        }
    }

    private static func sameStyle(_ a: InlineSpanModel, _ b: InlineSpanModel) -> Bool {
        a.bold == b.bold && a.italic == b.italic && a.code == b.code && a.strike == b.strike && a.link == b.link
    }

    static func blocks(_ raw: String) -> [DetailsNoteBlock] {
        blocks(lines: raw.components(separatedBy: "\n"))
    }

    private static func blocks(lines: [String]) -> [DetailsNoteBlock] {
        var result: [DetailsNoteBlock] = []
        var paragraph: [String] = []
        func flushParagraph() {
            guard !paragraph.isEmpty else { return }
            result.append(.paragraph(inline(paragraph.joined(separator: " "), links: true)))
            paragraph = []
        }
        var index = 0
        while index < lines.count {
            let line = lines[index]
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.isEmpty {
                flushParagraph()
                index += 1
            } else if trimmed.hasPrefix("```") {
                flushParagraph()
                var code: [String] = []
                index += 1
                while index < lines.count, !lines[index].trimmingCharacters(in: .whitespaces).hasPrefix("```") {
                    code.append(lines[index])
                    index += 1
                }
                result.append(.codeBlock(code.joined(separator: "\n")))
                index += 1
            } else if let level = headingLevel(trimmed) {
                flushParagraph()
                result.append(.heading(level: level, spans: inline(String(trimmed.dropFirst(level + 1)), links: true)))
                index += 1
            } else if trimmed == "---" || trimmed == "***" || trimmed == "___" {
                flushParagraph()
                result.append(.rule)
                index += 1
            } else if trimmed.hasPrefix(">") {
                flushParagraph()
                var inner: [String] = []
                while index < lines.count, lines[index].trimmingCharacters(in: .whitespaces).hasPrefix(">") {
                    inner.append(String(lines[index].trimmingCharacters(in: .whitespaces).dropFirst()).trimmingCharacters(in: .whitespaces))
                    index += 1
                }
                result.append(.quote(blocks(lines: inner)))
            } else if listMarker(trimmed) != nil {
                flushParagraph()
                let start = listMarker(trimmed)!.start
                var items: [DetailsNoteListItem] = []
                while index < lines.count, let marker = listMarker(lines[index].trimmingCharacters(in: .whitespaces)) {
                    var body = marker.body
                    var checked: Bool?
                    if body.hasPrefix("[ ] ") { checked = false; body.removeFirst(4) }
                    else if body.lowercased().hasPrefix("[x] ") { checked = true; body.removeFirst(4) }
                    items.append(DetailsNoteListItem(checked: checked, blocks: [.paragraph(inline(body, links: true))]))
                    index += 1
                }
                result.append(.list(start: start, items: items))
            } else if trimmed.hasPrefix("|"), index + 1 < lines.count, isTableRule(lines[index + 1]) {
                flushParagraph()
                let header = cells(trimmed)
                var rows: [[[InlineSpanModel]]] = []
                index += 2
                while index < lines.count, lines[index].trimmingCharacters(in: .whitespaces).hasPrefix("|") {
                    rows.append(cells(lines[index].trimmingCharacters(in: .whitespaces)))
                    index += 1
                }
                result.append(.table(header: header, rows: rows))
            } else {
                paragraph.append(trimmed)
                index += 1
            }
        }
        flushParagraph()
        return result
    }

    private static func headingLevel(_ line: String) -> Int? {
        let hashes = line.prefix { $0 == "#" }.count
        guard (1...6).contains(hashes), line.dropFirst(hashes).first == " " else { return nil }
        return hashes
    }

    private static func listMarker(_ line: String) -> (start: Int?, body: String)? {
        for bullet in ["- ", "* ", "+ "] where line.hasPrefix(bullet) {
            return (nil, String(line.dropFirst(2)))
        }
        let digits = line.prefix { $0.isNumber }
        if !digits.isEmpty, line.dropFirst(digits.count).hasPrefix(". "), let number = Int(digits) {
            return (number, String(line.dropFirst(digits.count + 2)))
        }
        return nil
    }

    private static func isTableRule(_ line: String) -> Bool {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        return trimmed.hasPrefix("|") && trimmed.allSatisfy { "|-: ".contains($0) } && trimmed.contains("-")
    }

    private static func cells(_ line: String) -> [[InlineSpanModel]] {
        var parts = line.split(separator: "|", omittingEmptySubsequences: false).map {
            $0.trimmingCharacters(in: .whitespaces)
        }
        if parts.first == "" { parts.removeFirst() }
        if parts.last == "" { parts.removeLast() }
        return parts.map { inline($0, links: true) }
    }
}

extension MockDetailsBackend: QuickDateService {}
