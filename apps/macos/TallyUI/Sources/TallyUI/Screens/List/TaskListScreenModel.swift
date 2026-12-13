// The list column's view state: the last backend snapshot, split into fields
// so a selection move only invalidates what reads the selection, plus the
// UI-only state of `TaskListView` (focus, field text, the notice, completion
// timers, menus' targets, drag).
//
// Every method mirrors one `TaskListView` method in task_list.rs; the names
// say which. Domain decisions stay in the backend.

import Foundation
import Observation

/// Which part of the list column owns the keyboard (`search_focused`,
/// `composer_focused`, or neither).
public enum ListFocus: Hashable, Sendable {
    case list, search, composer
}

@MainActor
@Observable
public final class TaskListScreenModel {
    @ObservationIgnored public let backend: any ListBackend
    /// Receives intents for the Shell, Details and Management.
    @ObservationIgnored public var onIntent: (TaskListIntent) -> Void = { _ in }
    /// Called the moment a task is completed. The app plays
    /// `CompletionSound`; the gallery and tests leave it silent.
    @ObservationIgnored public var onComplete: () -> Void = {}
    /// The date vocabulary for the quick date picker; the app sets it. With
    /// none, t and ⇧T do nothing.
    @ObservationIgnored public var dateService: QuickDateService?
    /// Planning into blocks for `b`; with none it does nothing.
    @ObservationIgnored public var blockService: BlockPlanService?
    /// Schedules the commit at the end of a completion animation. Tests
    /// replace it to fire the commit by hand.
    @ObservationIgnored public var scheduleCompletion: (@escaping @MainActor () -> Void) -> Void = { commit in
        Task { @MainActor in
            try? await Task.sleep(for: CompletionTiming.duration)
            commit()
        }
    }
    /// How long the search field must rest before its text refilters the rows.
    public static let searchDelay: Duration = .milliseconds(80)
    /// Schedules sending the search text once typing rests for `searchDelay`.
    /// Tests replace it to send by hand, or at once.
    @ObservationIgnored public var scheduleSearch: (@escaping @MainActor () -> Void) -> Void = { send in
        Task { @MainActor in
            try? await Task.sleep(for: TaskListScreenModel.searchDelay)
            send()
        }
    }
    /// Search text typed but not yet sent to the backend.
    @ObservationIgnored private var pendingQuery: String?
    /// Advances on every edit, so only the newest scheduled send runs.
    @ObservationIgnored private var searchGeneration = 0

    // MARK: Snapshot fields (assigned only when they change)

    public private(set) var rows: [TaskList.Row] = []
    public private(set) var headings: [TaskList.HeadingRow] = []
    /// `rows` interleaved with `headings`, in draw order.
    public private(set) var slots: [TaskList.Slot] = []
    public private(set) var rowsRevision: UInt64 = .max
    /// Changes whenever `slots` change: a new row set, or the inline section
    /// field opening or closing. The table reloads on it.
    public private(set) var slotsRevision: UInt64 = 0
    public private(set) var selected: String?
    public private(set) var query = ""
    public private(set) var viewFilter: TaskList.ViewFilter = .all
    public private(set) var wip = TaskList.Wip(started: 0, cap: 0)
    public private(set) var delegatePicker: TaskList.DelegatePicker?
    public private(set) var completing: Set<String> = []
    public private(set) var projectHeader: TaskList.ProjectHeader?
    public private(set) var todayLabel = ""
    /// The Now strip and today's blocks, fed by the host from the shell snapshot (`ShellModel.nowStrip`).
    public var nowStrip: NowStrip = .empty
    public private(set) var inboxCount: UInt32 = 0
    /// View ▸ Show Snoozed is on (per session; starts off).
    public private(set) var showSnoozed = false
    /// Snoozed tasks this view would list with the toggle on; counted whether
    /// or not it is on, so the header can say they exist.
    public private(set) var snoozedCount: UInt32 = 0

    // MARK: View state

    /// Who owns the keyboard; nil when focus is outside the column (the
    /// sidebar, a modal). The view mirrors this into `@FocusState`.
    public var focus: ListFocus? = .list
    /// The search field's text; edits go to the backend's `query`.
    public var searchText = ""
    /// The composer's text.
    public var composerText = ""
    /// This view's notice (`TaskListView::notice`).
    public private(set) var listNotice: String?
    /// A neutral message this screen posts itself (space at the WIP cap); the
    /// next key clears it.
    public private(set) var listInfo: String?
    /// The app-wide notice (undo feedback, drop results). The Shell may set
    /// it; the list shows it in preference to its own.
    public var appNotice: String? {
        // A new text drops any explicit style given to the old one.
        didSet { if appNotice != oldValue { appNoticeStyle = .error } }
    }
    /// The style a producer gave `appNotice` explicitly (a successful drop is
    /// a confirmation); nil means the shell's text decides.
    public var appNoticeStyle: NoticeStyle = .error
    /// When each completing row's animation started, for cell reuse.
    public private(set) var completionStarts: [String: Date] = [:]
    /// Mirrors `accessibilityReduceMotion`.
    public var reduceMotion = false
    /// The task being dragged, while a drag is in flight.
    public var draggingTaskID: String? {
        // A drag shows (or hides) the "No section" drop zone.
        didSet { if (draggingTaskID == nil) != (oldValue == nil), viewFilter.isProject { rebuildSlots() } }
    }
    /// The quick date picker, while open (t / ⇧T on the selected task).
    public private(set) var datePicker: QuickDatePickerModel?
    /// The block picker, while open (b on the selected task).
    public private(set) var blockPicker: BlockPickerModel?
    /// The inline "Add section" field, while open: where the section goes.
    public private(set) var sectionDraft: TaskList.SectionPlace?
    /// What is typed in the section field, kept so a table reload (a wake
    /// tick, a completion) does not lose it.
    @ObservationIgnored public var sectionDraftText = ""

    public init(backend: any ListBackend) {
        self.backend = backend
        reload()
        searchText = query
    }

    // MARK: Derived

    /// The banner text: the app notice wins (`app.notice.or(self.notice)`).
    public var notice: String? { appNotice ?? listNotice }
    /// The same notice with its style: the shell's undo, redo and backup
    /// confirmations are `.info`, every refusal `.error`.
    public var displayedNotice: Notice? {
        if let appNotice { return Notice(appNotice, style: appNoticeStyle) }
        if let listNotice { return Notice(listNotice, style: .error) }
        return listInfo.map { Notice($0, style: .info) }
    }

    /// An info notice timed out.
    public func dismissNotice() {
        clearAppNotice()
        listInfo = nil
    }
    public var title: String { TaskList.title(for: viewFilter, project: projectHeader) }
    /// The header counts task rows only, never section headings.
    /// Snoozed rows are not open work, so they are not in the open count; while
    /// they are shown the line adds "· N snoozed".
    public var summary: String {
        guard let snoozed = snoozedSummary else { return openSummary }
        return openSummary + " " + snoozed
    }
    /// The open count alone: snoozed rows are listed only while the toggle is on.
    var openSummary: String {
        TaskList.summary(count: rows.count - (showSnoozed ? Int(snoozedCount) : 0))
    }
    /// "· 3 snoozed" when any are snoozed, whether or not they are listed.
    var snoozedSummary: String? {
        snoozedCount == 0 ? nil : LN(Int(snoozedCount), "· {} snoozed", "· {} snoozed")
    }
    /// The header's "· N snoozed": a click is Show Snoozed, like ⇧⌘S.
    var metaLink: MetaLink? {
        snoozedSummary.map { text in
            MetaLink(text: text, active: showSnoozed, action: { [weak self] in self?.toggleShowSnoozed() })
        }
    }
    /// The selected row, for the footer's hints.
    var selectedRow: TaskList.Row? {
        guard let selected else { return nil }
        return rows.first { $0.id == selected }
    }
    public var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }
    /// Whether a list text editor owns the keyboard, so the Shell must not
    /// run undo/redo (`editing_text` plus the delegate picker gate).
    public var editingText: Bool {
        focus == .search || focus == .composer || delegatePicker != nil || sectionDraft != nil || datePicker != nil
            || blockPicker != nil
    }

    /// Project views (not while searching) offer the hover "Add section" gaps.
    var offersSectionGaps: Bool { viewFilter.isProject && !searching }

    // MARK: Snapshots

    /// Reads the backend's snapshot and applies it.
    public func reload() {
        apply(backend.snapshot())
    }

    func apply(_ snapshot: TaskList.Snapshot) {
        var relayout = false
        if snapshot.rowsRevision != rowsRevision {
            rowsRevision = snapshot.rowsRevision
            rows = snapshot.rows
            headings = snapshot.headings
            relayout = true
        }
        if snapshot.selected != selected { selected = snapshot.selected }
        if snapshot.query != query {
            query = snapshot.query
            // The backend moved the query on; text still waiting is stale.
            pendingQuery = nil
            if searchText != query { searchText = query }
            relayout = true
        }
        if snapshot.viewFilter != viewFilter {
            viewFilter = snapshot.viewFilter
            // A draft belongs to the project it was opened in.
            sectionDraft = nil
            sectionDraftText = ""
            relayout = true
        }
        if relayout { rebuildSlots() }
        if snapshot.wip != wip { wip = snapshot.wip }
        if snapshot.delegatePicker != delegatePicker { delegatePicker = snapshot.delegatePicker }
        let completingNow = Set(snapshot.completing)
        if completingNow != completing {
            completing = completingNow
            completionStarts = completionStarts.filter { completingNow.contains($0.key) }
            for id in completingNow where completionStarts[id] == nil { completionStarts[id] = Date() }
        }
        if snapshot.projectHeader != projectHeader { projectHeader = snapshot.projectHeader }
        if snapshot.todayLabel != todayLabel { todayLabel = snapshot.todayLabel }
        if snapshot.inboxCount != inboxCount { inboxCount = snapshot.inboxCount }
        if snapshot.showSnoozed != showSnoozed { showSnoozed = snapshot.showSnoozed }
        if snapshot.snoozedCount != snoozedCount { snoozedCount = snapshot.snoozedCount }
        lastError = snapshot.error
    }

    @ObservationIgnored private var lastError: String?

    /// Recomputes `slots` from the rows, headings and the section draft.
    private func rebuildSlots() {
        let draft = viewFilter.isProject ? sectionDraft : nil
        var headings = headings
        // While a task drags in a project whose tasks all have sections,
        // "No section" appears at the end so a task can be taken out of one.
        if draggingTaskID != nil, viewFilter.isProject, !searching,
           headings.contains(where: { $0.section != nil }), !headings.contains(where: { $0.section == nil }) {
            headings.append(TaskList.HeadingRow(at: rows.count, section: nil, name: L("No section")))
        }
        slots = TaskList.slots(rows: rows.count, headings: headings, sectionGaps: offersSectionGaps, draft: draft)
        slotsRevision &+= 1
    }

    private func clearAppNotice() {
        if appNotice != nil { appNotice = nil }
        onIntent(.clearAppNotice)
    }

    private func setNotice(_ message: String?) {
        if listNotice != message { listNotice = message }
    }

    // MARK: Keys

    /// A key pressed while the list owns the keyboard. Returns whether it was
    /// consumed.
    @discardableResult
    public func handleListKey(_ event: ListKeyEvent) -> Bool {
        // The search field and the composer own their typing (`?`, `+`, `-`, `n`).
        if focus == .search || focus == .composer, !event.command { return false }
        // The inline section field is AppKit: SwiftUI still thinks the list is
        // focused, so let every key through to it (s, x, ↵ and esc included).
        if sectionDraft != nil || datePicker != nil || blockPicker != nil { return false }
        return perform(ListKeyRouting.routeList(event, pickerOpen: delegatePicker != nil))
    }

    /// A key the search field passed on (↑/↓, ⌘K).
    @discardableResult
    public func handleSearchKey(_ event: ListKeyEvent) -> Bool {
        perform(ListKeyRouting.routeSearch(event))
    }

    @discardableResult
    func perform(_ command: ListKeyCommand) -> Bool {
        switch command {
        case .pass:
            return false
        case .swallow:
            return true
        case let .view(key):
            apply(key)
        case .focusComposer:
            clearAppNotice()
            focusComposer()
        case let .adjustWip(delta):
            adjustCap(delta)
        case .toggleShortcuts:
            onIntent(.toggleShortcuts)
        case .toggleTriage:
            onIntent(.toggleTriage)
        case let .picker(key):
            delegatePickerKey(key)
        case let .pickerText(text):
            clearAppNotice()
            for ch in text { _ = backend.handleDelegatePicker(.char(ch)) }
            afterDelegatePicker(delegated: false)
        case let .datePicker(kind):
            openDatePicker(kind)
        case .blockPicker:
            guard let selected, blockService != nil else { return false }
            openBlockPicker(for: selected)
        }
        return true
    }

    /// `TaskListView::apply`: sends one interpreted key and applies the answer.
    public func apply(_ key: TaskList.ViewKey) {
        // A key acts on the rows the field's text selects. esc clears the
        // query anyway, so text still waiting is dropped instead of sent.
        if key == .escape { pendingQuery = nil } else { flushSearch() }
        clearAppNotice()
        listInfo = nil
        let searchFocused = focus == .search
        // At the cap the answer is known: say so plainly instead of asking the
        // store and showing its refusal (L17).
        if key == .start, startWouldHitTheCap {
            setNotice(nil)
            listInfo = L("At the limit: finish or drop one first.")
            return
        }
        if key == .enter, !searchFocused, !reduceMotion {
            if let selected { complete(selected) }
            return
        }
        let action = backend.handleKeyInMode(key, searchFocused: searchFocused)
        if case .priority = key, selected != nil { onIntent(.dataChanged) }
        // `s` on a snoozed row wakes it in the backend (no action comes back);
        // the sidebar counts change with it.
        if key == .snooze, action == nil, selected != nil { onIntent(.dataChanged) }
        switch action {
        case .complete, .drop:
            reload()
            setNotice(nil)
            onIntent(.dataChanged)
            return
        case .filter:
            reload()
            setNotice(nil)
            return
        case .start:
            reload()
            setNotice(lastError)
            onIntent(.dataChanged)
            return
        case .focusSearch:
            focus = .search
        case .clearSearch:
            if focus == .search { focus = .list }
            reload()
            // Text dropped before it was sent left the backend's query as it
            // was, so the snapshot alone may not empty the field.
            if searchText != query { searchText = query }
            setNotice(nil)
            return
        case let .snooze(id):
            snooze(id)
            return
        case .focusList:
            focus = .list
        case nil:
            break
        }
        reload()
        setNotice(lastError)
    }

    /// Space on an unstarted, awake row while the started count is at the cap.
    private var startWouldHitTheCap: Bool {
        guard let row = selectedRow, !row.started, row.snoozedLabel.isEmpty else { return false }
        return wip.cap > 0 && wip.started >= UInt32(wip.cap)
    }

    // MARK: Show Snoozed

    /// View ▸ Show Snoozed (⇧⌘S): lists snoozed rows after the awake ones.
    public func toggleShowSnoozed() {
        backend.setShowSnoozed(!showSnoozed)
        reload()
        onIntent(.dataChanged)
    }

    // MARK: Search and composer

    /// The search field's text changed (`sync_search_input`). The field
    /// shows every keystroke at once; the rows refilter once the text rests
    /// for `searchDelay`, so a burst of typing costs one refilter.
    public func searchTextChanged(_ text: String) {
        guard text != (pendingQuery ?? query) else { return }
        clearAppNotice()
        searchGeneration &+= 1
        guard text != query else {
            // Typed back to the rows already shown: nothing to send.
            pendingQuery = nil
            return
        }
        pendingQuery = text
        let generation = searchGeneration
        scheduleSearch { [weak self] in
            guard let self, generation == searchGeneration else { return }
            flushSearch()
        }
    }

    /// Sends search text still waiting out `searchDelay` now.
    public func flushSearch() {
        guard let text = pendingQuery else { return }
        pendingQuery = nil
        backend.setQuery(text)
        reload()
        setNotice(nil)
    }

    /// ↵ in the search field: back to the list, never a completion (R26).
    public func submitSearch() { apply(.enter) }

    /// esc in the search field: clear and back to the list.
    public func cancelSearch() { apply(.escape) }

    /// ⌘K, or a click on the search line.
    public func focusSearch() { focus = .search }

    /// `focus_composer`: n, "+ New task", or a click on the composer.
    public func focusComposer() { focus = .composer }

    /// `submit_composer`: files the text, filing into the viewed project, and
    /// stays ready for the next line. `isComposing` is true while an input
    /// method has marked text (`is_idle`).
    public func submitComposer(isComposing: Bool = false) {
        guard !isComposing, !composerText.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        clearAppNotice()
        let text = composerText
        do {
            try backend.capture(text, project: viewFilter.projectID)
            setNotice(nil)
            onIntent(.dataChanged)
        } catch let error as BackendError {
            setNotice(error.message)
        } catch {
            setNotice(error.localizedDescription)
        }
        composerText = ""
        reload()
    }

    /// esc in the composer: clear it and give the list the keyboard.
    public func cancelComposer() {
        clearAppNotice()
        composerText = ""
        focus = .list
    }

    // MARK: Rows

    /// `TaskListView::select`: a click on a row.
    public func select(_ id: String) {
        clearAppNotice()
        if backend.select(id) {
            if focus == .search { focus = .list }
            reload()
        }
    }

    /// A row menu item that has a key: selects the row, then presses the key,
    /// so the menu and the keyboard run one path (pickers, refusals, undo).
    public func rowKey(_ id: String, _ event: ListKeyEvent) {
        select(id)
        activateList()
        guard selected == id else { return }
        _ = handleListKey(event)
    }

    /// A click anywhere on the list: the list takes the keyboard.
    public func activateList() {
        if focus != .list { focus = .list }
    }

    /// Double-click or "Open details…" (`open_details`).
    public func openDetails(_ id: String) {
        clearAppNotice()
        focus = .list
        onIntent(.openDetails(taskID: id))
    }

    /// `complete_task`: the ink strike, committing when it ends. With Reduce
    /// Motion the task completes at once.
    public func complete(_ id: String) {
        clearAppNotice()
        if reduceMotion {
            if backend.actOnTask(id, .complete) {
                onComplete()
                onIntent(.dataChanged)
            }
            reload()
            return
        }
        guard backend.beginComplete(id) else { return }
        onComplete()
        reload()
        completionStarts[id] = completionStarts[id] ?? Date()
        scheduleCompletion { [weak self] in self?.finishCompletion(id) }
    }

    private func finishCompletion(_ id: String) {
        let notice = backend.finishCompletion(id)
        if let notice { setNotice(notice) }
        reload()
        onIntent(.dataChanged)
    }

    /// `flush_completions`: the Shell calls this before undo, quit or a mode
    /// switch. A timer that fires later finds nothing pending.
    public func flushCompletions() {
        backend.flushCompletions()
        reload()
    }

    /// `TaskListView::snooze`.
    public func snooze(_ id: String) {
        clearAppNotice()
        let notice = backend.snooze(id)
        reload()
        setNotice(notice)
        if notice == nil { onIntent(.dataChanged) }
    }

    /// A task context-menu command (`act_on_task`); Complete animates.
    public func taskMenu(_ id: String, _ command: TaskList.TaskCommand) {
        if command == .complete {
            complete(id)
            return
        }
        clearAppNotice()
        if backend.actOnTask(id, command) { onIntent(.dataChanged) }
        reload()
    }

    /// `adjust_cap`: the WIP meter's − and +.
    public func adjustCap(_ delta: Int8) {
        clearAppNotice()
        let changed = backend.adjustWipCap(delta)
        reload()
        setNotice(lastError)
        if changed { onIntent(.dataChanged) }
    }

    // MARK: Delegate picker

    func delegatePickerKey(_ key: TaskList.DelegatePickerKey) {
        clearAppNotice()
        let delegated = backend.handleDelegatePicker(key)
        afterDelegatePicker(delegated: delegated)
    }

    private func afterDelegatePicker(delegated: Bool) {
        if delegated { onIntent(.dataChanged) }
        if focus == .search { focus = .list }
        reload()
        setNotice(lastError)
    }

    /// The Shell closes the picker when the mode changes.
    public func closeDelegatePicker() {
        backend.closeDelegatePicker()
        reload()
    }

    // MARK: Shell hooks

    /// `select_sidebar` for a filter row; the Shell's sidebar calls this.
    public func chooseFilter(_ filter: TaskList.ViewFilter) {
        clearAppNotice()
        if case .filter = backend.handleSidebar(filter) {
            if focus == .search { focus = .list }
            setNotice(nil)
        }
        reload()
    }

    /// `drop_task`: files a dragged task into a sidebar target. The Shell's
    /// drop destinations call this (see `taskDropDestination`).
    @discardableResult
    public func drop(taskID: String, on target: TaskList.DropTarget) -> TaskList.DropOutcome {
        clearAppNotice()
        setNotice(nil)
        let outcome = backend.dropTask(taskID, on: target)
        switch outcome {
        case let .moved(notice):
            appNotice = notice
            if notice != nil { appNoticeStyle = .info }
            onIntent(.dataChanged)
        case .unchanged:
            break
        case let .refused(message):
            appNotice = message
        }
        draggingTaskID = nil
        reload()
        return outcome
    }

    /// The project menu's colour row.
    public func setProjectColor(_ project: String, color: String?) {
        clearAppNotice()
        let refusal = backend.setProjectColor(project, color: color)
        reload()
        setNotice(refusal)
        if refusal == nil { onIntent(.dataChanged) }
    }

    // MARK: Quick date picker

    /// t / ⇧T: opens the picker for the selected task. Nothing happens with
    /// no selection or no date service.
    public func openDatePicker(_ kind: QuickDateKind) {
        guard let task = selected, let dateService else { return }
        clearAppNotice()
        setNotice(nil)
        let picker = QuickDatePickerModel(kind: kind, taskID: task, service: dateService)
        picker.onApply = { [weak self, weak picker] date in
            guard let self, let picker else { return }
            self.applyDate(date, from: picker)
        }
        picker.onCancel = { [weak self] in self?.closeDatePicker() }
        datePicker = picker
    }

    /// Closes the picker without a change (esc, a click outside).
    public func closeDatePicker() {
        guard datePicker != nil else { return }
        datePicker = nil
        focus = .list
    }

    private func applyDate(_ date: DetailsDate?, from picker: QuickDatePickerModel) {
        guard datePicker === picker else { return }
        let refusal = backend.setDate(task: picker.taskID, deadline: picker.kind == .deadline, date: date?.description)
        datePicker = nil
        focus = .list
        reload()
        setNotice(refusal)
        if refusal == nil { onIntent(.dataChanged) }
    }

    // MARK: Block picker

    /// b (or the row menu): opens the picker for `task`.
    public func openBlockPicker(for task: String) {
        guard let blockService else { return }
        clearAppNotice()
        setNotice(nil)
        if selected != task { select(task) }
        let picker = BlockPickerModel(taskID: task, service: blockService)
        picker.onDone = { [weak self, weak picker] in
            guard let self, let picker, self.blockPicker === picker else { return }
            self.blockPicker = nil
            self.focus = .list
            self.reload()
            self.onIntent(.dataChanged)
        }
        picker.onCancel = { [weak self] in self?.closeBlockPicker() }
        blockPicker = picker
    }

    /// Closes the picker without a change (esc, a click outside).
    public func closeBlockPicker() {
        guard blockPicker != nil else { return }
        blockPicker = nil
        focus = .list
    }

    // MARK: Inline sections

    /// The section the end-of-list "Add section" follows: the last section
    /// heading in the project, or nil when it has none.
    var lastSectionID: String? {
        headings.sorted { $0.at < $1.at }.last(where: { $0.section != nil })?.section
    }

    /// A click on an "Add section" gap (or the header's "+ Add section"):
    /// opens the inline name field there. Only in a project view.
    public func beginSectionDraft(after: String?) {
        guard viewFilter.isProject else { return }
        clearAppNotice()
        setNotice(nil)
        sectionDraft = TaskList.SectionPlace(after: after)
        sectionDraftText = ""
        rebuildSlots()
    }

    /// The header's "+ Add section": the field at the end of the sections.
    public func beginSectionDraftAtEnd() {
        beginSectionDraft(after: lastSectionID)
    }

    /// ↵ (or leaving the field with a name typed): creates the section.
    /// Returns false when it was refused; the field then stays open with the
    /// refusal in the notice.
    @discardableResult
    public func commitSectionDraft(_ name: String) -> Bool {
        guard let draft = sectionDraft, let project = viewFilter.projectID else { return true }
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            cancelSectionDraft()
            return true
        }
        clearAppNotice()
        if let refusal = backend.insertSection(project: project, name: trimmed, after: draft.after) {
            setNotice(refusal)
            return false
        }
        setNotice(nil)
        sectionDraft = nil
        sectionDraftText = ""
        reload()
        rebuildSlots()
        onIntent(.dataChanged)
        focus = .list
        return true
    }

    /// esc (or leaving an empty field): closes the field without a section.
    /// `keepNotice` leaves a refusal showing (a refused name, then a click
    /// elsewhere: the field closes, the reason stays).
    public func cancelSectionDraft(keepNotice: Bool = false) {
        guard sectionDraft != nil else { return }
        sectionDraft = nil
        sectionDraftText = ""
        if !keepNotice { setNotice(nil) }
        rebuildSlots()
        focus = .list
    }

    /// A section heading dropped at `position` among the other sections.
    public func moveSection(_ section: String, to position: Int) {
        clearAppNotice()
        let refusal = backend.moveSection(section, to: position)
        reload()
        setNotice(refusal)
        if refusal == nil { onIntent(.dataChanged) }
    }

    /// A task dropped on a section (nil: "No section").
    public func assignSection(task: String, section: String?) {
        clearAppNotice()
        let refusal = backend.assignSection(task: task, section: section)
        draggingTaskID = nil
        reload()
        setNotice(refusal)
        if refusal == nil { onIntent(.dataChanged) }
    }

    /// The sidebar's inline rename. Returns the refusal, if any (the
    /// caller keeps its field open and shows it).
    @discardableResult
    public func renameProject(_ project: String, to name: String) -> String? {
        clearAppNotice()
        let refusal = backend.renameProject(project, to: name.trimmingCharacters(in: .whitespacesAndNewlines))
        reload()
        if refusal == nil { onIntent(.dataChanged) }
        return refusal
    }

    /// Raises an intent for the host (menus and header actions).
    public func send(_ intent: TaskListIntent) {
        clearAppNotice()
        onIntent(intent)
    }
}

/// Timing of the completion animation, from `task_list.rs`.
public enum CompletionTiming {
    /// `COMPLETE_ANIMATION`.
    public static let seconds: Double = 0.46
    public static let duration: Duration = .milliseconds(460)
    /// `STRIKE_SHARE`: the share of the animation the strike takes to cross the title.
    public static let strikeShare: Double = 0.55
    /// `FADE_FROM`: where in the animation the row starts to fade.
    public static let fadeFrom: Double = 0.45
}
