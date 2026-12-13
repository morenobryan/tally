// The keyboard triage screen: one inbox task at a time.
//
// Port of the original Rust triage view. `TriageScreenModel` mirrors the
// key handling in task_list.rs (`on_triage_key`, `edit_picker`,
// `apply_triage`, `snooze`); every decision is the backend's.

import Observation
import SwiftUI

// MARK: - Model

/// Key handling and notice state for the triage screen, independent of the
/// view so it can be tested.
@MainActor
@Observable
public final class TriageScreenModel {
    public let backend: TriageBackend
    public private(set) var snapshot: TriageSnapshot
    /// The screen's own notice (`TaskListView::notice`): the last refusal or a
    /// snooze failure.
    public private(set) var notice: String?
    /// The last confirmation ("Snoozed · ⌘Z"); cleared by the next command or
    /// when it times out.
    public private(set) var infoNotice: String?
    /// The shell notice the user already saw time out.
    private var dismissedAppNotice: String?
    /// Called when triage should close (Escape with no picker).
    @ObservationIgnored public var onExit: () -> Void = {}
    /// Called before a command so the Shell can drop its app-wide notice
    /// (`clear_app_notice`).
    @ObservationIgnored public var onClearAppNotice: () -> Void = {}
    /// Called when an info notice timed out: the shell drops its notice so an
    /// identical later one is a new message.
    @ObservationIgnored public var onDismissAppNotice: () -> Void = {}
    /// Called when ↵ is pressed on an empty queue: the shell opens the List's
    /// Today filter.
    @ObservationIgnored public var onGoToToday: () -> Void = {}
    /// Called with the card's task id when `e` asks for its Details.
    @ObservationIgnored public var onOpenDetails: (String) -> Void = { _ in }
    /// The date vocabulary for `t` / `⇧T`; with none they do nothing.
    @ObservationIgnored public var dateService: QuickDateService?
    /// The quick date picker, while open over the card.
    public private(set) var datePicker: QuickDatePickerModel?
    /// Planning into blocks for `b`; with none it does nothing.
    @ObservationIgnored public var blockService: BlockPlanService?
    /// The block picker, while open over the card.
    public private(set) var blockPicker: BlockPickerModel?

    public init(backend: TriageBackend) {
        self.backend = backend
        snapshot = backend.snapshot()
    }

    /// Entering triage starts from a fresh queue (`TallyApp::toggle_triage`).
    public func enter() {
        snapshot = backend.refresh()
        notice = snapshot.error
    }

    /// Re-reads the backend after an outside change (capture, wake, undo).
    public func reload() {
        snapshot = backend.snapshot()
    }

    /// The notice to float over the screen: the shell's undo and redo feedback
    /// wins over the screen's own refusal, which wins over its confirmation
    /// (`app.notice.or(self.notice)`).
    func displayedNotice(appNotice: String? = nil, appNoticeStyle: NoticeStyle = .error) -> Notice? {
        if let appNotice, appNotice != dismissedAppNotice {
            return Notice(appNotice, style: appNoticeStyle)
        }
        if let notice { return Notice(notice, style: .error) }
        if let infoNotice { return Notice(infoNotice, style: .info) }
        return nil
    }

    /// An info notice timed out; `appNotice` is the shell's current one, which
    /// stays hidden until the shell posts a different one or clears it.
    public func dismissNotice(appNotice: String?) {
        infoNotice = nil
        dismissedAppNotice = appNotice
        if appNotice != nil { onDismissAppNotice() }
    }

    /// The view saw a new shell notice. Once it is gone, a later identical
    /// undo or redo text is a new message and must show again.
    func appNoticeChanged(_ appNotice: String?) {
        if appNotice == nil { dismissedAppNotice = nil }
    }

    /// Handles one key press; returns whether the screen consumed it.
    func press(_ keystroke: TriageWaitingKeystroke) -> Bool {
        // ⌘-chords belong to the menus; Tab is the Shell's global triage toggle.
        if keystroke.command || keystroke.key == "tab" { return false }
        // `e` opens Details unless a picker filter is typing (then it is text).
        if keystroke.key == "e", !keystroke.control, !keystroke.alt, !snapshot.pickerOpen {
            guard let task = snapshot.current else { return false }
            if !keystroke.isRepeat { onOpenDetails(task.id) }
            return true
        }
        // `t` / `⇧T`: the quick date picker for the due or hard due date. It
        // replaces "due today", which is now `t` ↵ (Today is preselected).
        if keystroke.key == "t", !keystroke.control, !keystroke.alt, !snapshot.pickerOpen {
            guard snapshot.current != nil, dateService != nil else { return false }
            if !keystroke.isRepeat { openDatePicker(keystroke.keyChar == "T" ? .deadline : .due) }
            return true
        }
        // `b`: plan the card's task into a Day block (it leaves the inbox).
        if keystroke.key == "b", !keystroke.control, !keystroke.alt, !snapshot.pickerOpen {
            guard snapshot.current != nil, blockService != nil else { return false }
            if !keystroke.isRepeat { openBlockPicker() }
            return true
        }
        switch routeTriageKey(keystroke.key, keyChar: keystroke.keyChar, pickerOpen: snapshot.pickerOpen) {
        case .command(let key):
            if keystroke.isRepeat { return true }
            apply(key)
        case .backspace:
            editPicker(nil)
        case .text(let text):
            editPicker(text)
        case .idle:
            return false
        }
        return true
    }

    /// `apply_triage`.
    public func apply(_ key: TriageKey) {
        onClearAppNotice()
        infoNotice = nil
        // Nothing to keep: ↵ is the way on, to what is due today.
        if key == .accept, snapshot.current == nil, !snapshot.pickerOpen {
            backend.leave()
            snapshot = backend.snapshot()
            notice = nil
            onGoToToday()
            return
        }
        let before = snapshot
        let (action, next) = backend.handle(key)
        snapshot = next
        switch action {
        case .exit:
            backend.leave()
            snapshot = backend.snapshot()
            notice = nil
            onExit()
        case .snooze(let id):
            snooze(id)
        case .changed, nil:
            notice = snapshot.error
            if notice == nil, let confirmation = Self.confirmation(for: key, before: before, after: next) {
                infoNotice = confirmation
            }
        }
    }

    /// What a command did, when it finished the task on screen: the queue
    /// moved on, so say how (every one of these is a journal entry, so ⌘Z).
    private static func confirmation(for key: TriageKey, before: TriageSnapshot, after: TriageSnapshot) -> String? {
        guard let task = before.current, after.current?.id != task.id else { return nil }
        switch key {
        case .drop: return L("Dropped · ⌘Z")
        case .accept: return before.picker?.kind == .person ? L("Delegated · ⌘Z") : (before.picker == nil ? L("Kept · ⌘Z") : nil)
        default: return nil
        }
    }

    /// `TaskListView::snooze`, reached from the `s` key.
    private func snooze(_ id: String) {
        onClearAppNotice()
        do {
            snapshot = try backend.snoozeTomorrow(id: id)
            notice = nil
            infoNotice = L("Snoozed · ⌘Z")
        } catch let error as BackendError {
            notice = error.message
        } catch {
            notice = error.localizedDescription
        }
    }

    // MARK: Quick date picker

    /// Opens the picker for the card's task.
    public func openDatePicker(_ kind: QuickDateKind) {
        guard let task = snapshot.current, let dateService else { return }
        onClearAppNotice()
        notice = nil
        infoNotice = nil
        let picker = QuickDatePickerModel(kind: kind, taskID: task.id, service: dateService)
        picker.onApply = { [weak self, weak picker] date in
            guard let self, let picker, self.datePicker === picker else { return }
            let (next, refusal) = self.backend.setDate(id: picker.taskID, deadline: picker.kind == .deadline, date: date?.description)
            self.snapshot = next
            self.notice = refusal
            self.datePicker = nil
        }
        picker.onCancel = { [weak self] in self?.closeDatePicker() }
        datePicker = picker
    }

    /// Closes the picker without a change (esc, a click outside).
    public func closeDatePicker() { datePicker = nil }

    // MARK: Block picker

    /// Opens the block picker for the card's task. Planning it accepts it,
    /// so the queue moves on.
    public func openBlockPicker() {
        guard let task = snapshot.current, let blockService else { return }
        onClearAppNotice()
        notice = nil
        infoNotice = nil
        let picker = BlockPickerModel(taskID: task.id, service: blockService)
        picker.onDone = { [weak self, weak picker] in
            guard let self, let picker, self.blockPicker === picker else { return }
            self.blockPicker = nil
            self.snapshot = self.backend.refresh()
            self.infoNotice = L("Planned · ⌘Z")
        }
        picker.onCancel = { [weak self] in self?.closeBlockPicker() }
        blockPicker = picker
    }

    /// Closes the block picker without a change.
    public func closeBlockPicker() { blockPicker = nil }

    /// `edit_picker`: typing or deleting in an open picker's filter.
    private func editPicker(_ text: String?) {
        let before = snapshot.picker?.query
        snapshot = text.map(backend.typeText) ?? backend.backspace()
        if snapshot.picker?.query != before {
            notice = snapshot.error
        }
    }
}

// MARK: - View

/// The full-window triage screen.
public struct TriageScreen: View {
    @State private var model: TriageScreenModel
    @FocusState private var focused: Bool
    private let appNotice: String?
    private let appNoticeStyle: NoticeStyle
    private var revision = 0
    private var afterAppear: (TriageScreenModel) -> Void = { _ in }

    /// - Parameters:
    ///   - appNotice: the app-wide notice (undo/redo), which wins over the
    ///     screen's own (`app.notice.or(self.notice)`).
    ///   - revision: bump it after the backend changed outside the screen
    ///     (capture, wake, undo); the screen then re-reads its snapshot.
    ///   - onGoToToday: ↵ on an empty queue: open the List's Today filter.
    ///   - onOpenDetails: `e` opens the card's task in Details.
    ///   - onExit: return to the list (the Shell switches mode).
    public init(
        backend: TriageBackend,
        appNotice: String? = nil,
        appNoticeStyle: NoticeStyle = .error,
        revision: Int = 0,
        onClearAppNotice: @escaping () -> Void = {},
        onDismissAppNotice: @escaping () -> Void = {},
        onGoToToday: @escaping () -> Void = {},
        onOpenDetails: @escaping (String) -> Void = { _ in },
        dateService: QuickDateService? = nil,
        blockService: BlockPlanService? = nil,
        onExit: @escaping () -> Void = {}
    ) {
        let model = TriageScreenModel(backend: backend)
        model.dateService = dateService
        model.blockService = blockService
        model.onExit = onExit
        model.onGoToToday = onGoToToday
        model.onOpenDetails = onOpenDetails
        model.onClearAppNotice = onClearAppNotice
        model.onDismissAppNotice = onDismissAppNotice
        _model = State(initialValue: model)
        self.appNotice = appNotice
        self.appNoticeStyle = appNoticeStyle
        self.revision = revision
    }

    /// Runs `afterAppear` once the screen has entered, for the gallery's
    /// scripted states.
    init(model: TriageScreenModel, appNotice: String? = nil, afterAppear: @escaping (TriageScreenModel) -> Void) {
        _model = State(initialValue: model)
        self.appNotice = appNotice
        appNoticeStyle = .error
        self.afterAppear = afterAppear
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            TriageHeader(remaining: snapshot.remaining, wip: snapshot.wip)
            TriageStage(task: snapshot.current, picker: snapshot.picker, datePicker: Binding(
                get: { model.datePicker },
                set: { if $0 == nil { model.closeDatePicker() } }
            ), blockPicker: Binding(
                get: { model.blockPicker },
                set: { if $0 == nil { model.closeBlockPicker() } }
            ), onKey: { _ = model.press($0) })
                .noticeOverlay(model.displayedNotice(appNotice: appNotice, appNoticeStyle: appNoticeStyle),
                               onDismiss: { model.dismissNotice(appNotice: appNotice) })
            KeyFooter(hints: FooterHints.triage(hasTask: snapshot.current != nil, pickerOpen: snapshot.pickerOpen))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .foregroundStyle(PaperInk.text)
        .font(TallyType.sans(13))
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(phases: [.down, .repeat]) { press in
            // The date and block pickers own the keys while open.
            guard model.datePicker == nil, model.blockPicker == nil else { return .ignored }
            return model.press(TriageWaitingKeystroke(press)) ? .handled : .ignored
        }
        .onChange(of: model.datePicker == nil && model.blockPicker == nil) { _, closed in
            if closed { focused = true }
        }
        .reclaimsFocus($focused)
        .onAppear {
            model.enter()
            afterAppear(model)
            focused = true
        }
        .onChange(of: revision) { model.reload() }
        .onChange(of: appNotice) { _, new in model.appNoticeChanged(new) }
    }
}

// MARK: - Parts

struct TriageHeader: View {
    let remaining: UInt32
    var wip: TaskList.Wip?

    var body: some View {
        ScreenHeader(title: L("Triage"), meta: Self.summary(remaining: remaining), wip: wip)
    }

    /// As the Rust `header`: English says "{} remaining"; pt-BR uses the
    /// plural rules ("{} task remaining" / "{} tasks remaining"). An empty
    /// queue says nothing here: the empty state below says it once.
    static func summary(remaining: UInt32) -> String {
        if remaining == 0 { return "" }
        if Localization.isPortuguese {
            return LN(Int(remaining), "{} task remaining", "{} tasks remaining")
        }
        return LF("{} remaining", String(remaining))
    }
}

/// The card area. An open picker floats over its bottom edge, so the card
/// stays exactly where it was.
struct TriageStage: View {
    let task: TriageTaskModel?
    let picker: TriagePickerModel?
    /// The quick date picker, anchored to the card's date line.
    var datePicker: Binding<QuickDatePickerModel?> = .constant(nil)
    /// The block picker, anchored the same way.
    var blockPicker: Binding<BlockPickerModel?> = .constant(nil)
    var onCardFrame: (CGRect) -> Void = { _ in }
    /// The card's right-click menu sends its items as the keys they name.
    var onKey: (TriageWaitingKeystroke) -> Void = { _ in }

    var body: some View {
        Group {
            if let task {
                TriageCard(task: task, datePicker: datePicker, blockPicker: blockPicker)
                    .contentShape(Rectangle())
                    .contextMenu { TriageCardMenu(onKey: onKey) }
                    .background(GeometryReader { proxy in
                        Color.clear
                            .onAppear { onCardFrame(proxy.frame(in: .global)) }
                            .onChange(of: proxy.frame(in: .global)) { _, frame in onCardFrame(frame) }
                    })
            } else {
                TriageEmptyState()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .overlay(alignment: .bottom) {
            if let picker {
                TriagePickerPanel(picker: picker)
                    .padding(.horizontal, PaperInk.gutter)
                    .padding(.bottom, 16)
            }
        }
    }
}

/// Every triage action, as the card's right-click menu. Each item is the key
/// the footer and the `?` sheet name, so it runs the same rules.
struct TriageCardMenu: View {
    let onKey: (TriageWaitingKeystroke) -> Void

    private func item(_ title: String, _ key: String, shift: Bool = false, role: ButtonRole? = nil) -> some View {
        Button(title, role: role) {
            onKey(TriageWaitingKeystroke(key: key, keyChar: shift ? key.uppercased() : key, shift: shift))
        }
    }

    var body: some View {
        Button(L("Keep")) { onKey(TriageWaitingKeystroke(key: "enter")) }
        item(L("Snooze"), "s")
        item(L("Drop"), "x", role: .destructive)
        Divider()
        item(L("Due date…"), "t")
        item(L("Hard due date…"), "t", shift: true)
        item(L("Plan into a block…"), "b")
        Menu(L("Priority")) {
            ForEach(1...4, id: \.self) { level in item("P\(level)", String(level)) }
        }
        Divider()
        item(L("Project…"), "p")
        item(L("Section…"), "g")
        item(L("Delegate…"), "d")
        Divider()
        item(L("Open details…"), "e")
    }
}

struct TriageCard: View {
    let task: TriageTaskModel
    var datePicker: Binding<QuickDatePickerModel?> = .constant(nil)
    var blockPicker: Binding<BlockPickerModel?> = .constant(nil)

    var body: some View {
        VStack(spacing: 18) {
            Text(contextLine.uppercased())
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
            InlineMarkdownText(
                task.titleSpans,
                look: InlineTextLook(size: 34, family: PaperInk.serif, color: PaperInk.text),
                lineLimit: nil
            )
                .multilineTextAlignment(.center)
                .frame(maxWidth: 680)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 18) {
                HStack(spacing: 4) {
                    TaskRing(priority: task.priority, started: false)
                    Text(verbatim: "P\(task.priority)")
                        .font(TallyType.sans(13))
                        .foregroundStyle(PaperInk.muted)
                }
                dateLine
            }
            // Hangs below the date line, so the title stays in view.
            .popover(item: datePicker, arrowEdge: .top) { picker in
                QuickDatePickerView(model: picker)
            }
            .background {
                Color.clear.popover(item: blockPicker, arrowEdge: .top) { picker in
                    BlockPickerView(model: picker)
                }
            }
            // The first notes line, so the card says there is more; `e` opens it.
            if let notes = task.notesLine, !notes.isEmpty {
                Text(verbatim: notes)
                    .font(TallyType.sans(13))
                    .foregroundStyle(PaperInk.muted)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: 560)
                    .help(L("Press e to open Details"))
            }
        }
        .padding(.horizontal, 48)
        .padding(.bottom, 48)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// `context_line`.
    private var contextLine: String {
        switch (task.project, task.section) {
        case let (project?, section?): "\(project) · \(section)"
        case let (project?, nil): project
        case (nil, _): L("No project")
        }
    }

    /// `date_line`: relative wording, with a flag on a hard deadline.
    private var dateLine: some View {
        HStack(spacing: 6) {
            if let due = task.dueLabel {
                Text(verbatim: due)
            }
            if task.dueLabel != nil, task.deadlineLabel != nil {
                Text(verbatim: "·")
            }
            if let deadline = task.deadlineLabel {
                if task.hardDeadline { HardDeadlineGlyph() }
                Text(verbatim: deadline)
            }
            if task.dueLabel == nil, task.deadlineLabel == nil {
                Text(L("no date"))
            }
        }
        .font(TallyType.sans(13))
        .foregroundStyle(PaperInk.muted)
    }
}

struct TriagePickerPanel: View {
    let picker: TriagePickerModel
    static let width: CGFloat = 520

    /// Up to eight rows, windowed so the highlight stays in view
    /// (`picker_panel`'s `window_start`).
    static func visibleRange(selected: Int, count: Int) -> Range<Int> {
        let start = max(0, min(max(selected - 4, 0), count - 8))
        return start..<min(start + 8, count)
    }

    static func title(_ picker: TriagePickerModel) -> String {
        switch picker.kind {
        case .person: L("Person")
        case .project: L("Project")
        case .section: L("Section")
        }
    }

    static func placeholder(_ picker: TriagePickerModel) -> String {
        switch picker.kind {
        case .person: L("Filter people…")
        case .project: L("Filter projects…")
        case .section: L("Filter sections…")
        }
    }

    /// The person picker's chase date, on a row of its own.
    static func chaseLabel(_ picker: TriagePickerModel) -> String? {
        guard picker.kind == .person, let date = picker.defaultChaseOn else { return nil }
        return LF("Chase {}", date)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                CalendarChrome.Label(Self.title(picker))
                Text(picker.query.isEmpty ? Self.placeholder(picker) : picker.query + "▌")
                    .font(TallyType.sans(13))
                    .foregroundStyle(picker.query.isEmpty ? PaperInk.muted : PaperInk.text)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(PaperInk.accent, lineWidth: 1))
            }
            if let chase = Self.chaseLabel(picker) {
                Text(verbatim: chase)
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
            }
            if picker.matches.isEmpty {
                Text(L("No matches."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
                    .padding(.vertical, 4)
            } else {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Self.visibleRange(selected: picker.selected, count: picker.matches.count), id: \.self) { index in
                        Text(verbatim: picker.matches[index].name)
                            .font(TallyType.sans(13))
                            .foregroundStyle(PaperInk.text)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            // The fill alone is 1.1:1 on the dark panel: the accent ribbon carries the cue.
                            .ribbonSelection(index == picker.selected)
                    }
                }
            }
        }
        .padding(14)
        .frame(maxWidth: Self.width, alignment: .leading)
        .background(PaperInk.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(PaperInk.border, lineWidth: 1))
        .shadow(color: ManagementStyle.floating, radius: 7, x: 0, y: 5)
    }
}

struct TriageEmptyState: View {
    static var title: String { L("Inbox empty") }
    static var content: EmptyStateContent {
        EmptyStateContent(title: title, message: L("Nothing left to triage. Press return to see what's due today."))
    }

    var body: some View { ScreenEmptyState(content: Self.content) }
}
