// The Waiting screen: delegated work grouped by person and its chase state.
//
// Port of the original Rust Waiting view. `WaitingScreenModel` mirrors
// `on_waiting_key` (task_list.rs) and `show_waiting` / `handle_waiting`
// (app.rs); every decision is the backend's.

import Observation
import SwiftUI

// MARK: - Model

/// Key handling for the Waiting screen, independent of the view so it can be
/// tested.
@MainActor
@Observable
public final class WaitingScreenModel {
    public let backend: WaitingBackend
    public private(set) var snapshot: WaitingSnapshot
    /// Bumped on every handled key, so the view scrolls the selection into
    /// view even when the selected id did not change.
    public private(set) var keyCount = 0
    /// The Now strip the header draws, fed by the host from the shell snapshot.
    public var nowStrip: NowStrip = .empty
    /// The gauge's cap menu: the host wires it to the same cap change the List uses.
    @ObservationIgnored public var onAdjustWip: ((Int8) -> Void)?
    /// Called when the screen should return to the list (Escape).
    @ObservationIgnored public var onLeave: () -> Void = {}
    /// Called with the selected task's id when Return asks for its details.
    @ObservationIgnored public var onOpenDetails: (String) -> Void = { _ in }
    /// Called when an info notice timed out: the shell drops its notice so an
    /// identical later one is a new message.
    @ObservationIgnored public var onDismissAppNotice: () -> Void = {}

    public init(backend: WaitingBackend) {
        self.backend = backend
        snapshot = backend.snapshot()
    }

    /// `show_waiting`: a fresh entry never reuses an earlier refusal.
    public func enter() {
        _ = backend.clearError()
        snapshot = backend.refresh()
    }

    /// Re-reads the backend after an outside change (capture, wake, undo).
    public func reload() {
        snapshot = backend.snapshot()
    }

    /// The shell notice the user already saw time out.
    private var dismissedAppNotice: String?

    /// The notice to float over the list: the shell's undo and redo feedback
    /// wins over this screen's refusal (`named_screen_notice`).
    func displayedNotice(appNotice: String? = nil, appNoticeStyle: NoticeStyle = .error) -> Notice? {
        if let appNotice, appNotice != dismissedAppNotice {
            return Notice(appNotice, style: appNoticeStyle)
        }
        if let error = snapshot.error { return Notice(error, style: .error) }
        return nil
    }

    /// An info notice timed out; the shell's current one stays hidden until it
    /// posts a different one or clears it.
    func dismissNotice(appNotice: String?) {
        dismissedAppNotice = appNotice
        if appNotice != nil { onDismissAppNotice() }
    }

    /// Once the shell's notice is gone, a later identical text is a new message.
    func appNoticeChanged(_ appNotice: String?) {
        if appNotice == nil { dismissedAppNotice = nil }
    }

    /// Handles one key press; returns whether the screen consumed it.
    func press(_ keystroke: TriageWaitingKeystroke) -> Bool {
        if keystroke.command { return false }
        if keystroke.key == "enter", !keystroke.control, !keystroke.alt {
            if !keystroke.isRepeat, let selected = snapshot.selected { onOpenDetails(selected) }
            return true
        }
        guard let key = waitingKey(for: keystroke.key, control: keystroke.control, alt: keystroke.alt, shift: keystroke.shift) else {
            return false
        }
        if !key.acceptsRepeat && keystroke.isRepeat { return true }
        apply(key)
        return true
    }

    /// A click on a row: the cursor walks there with the cursor keys.
    @discardableResult
    public func select(_ id: String) -> Bool {
        let order = snapshot.rows.map(\.id)
        guard let goal = order.firstIndex(of: id) else { return false }
        for _ in 0...order.count {
            let now = snapshot.selected
            if now == id { return true }
            let index = now.flatMap { order.firstIndex(of: $0) } ?? -1
            apply(goal > index ? .next : .prev)
            if snapshot.selected == now { break }
        }
        return snapshot.selected == id
    }

    /// A row's menu item: selects the row, then runs `key` as its press would.
    public func act(_ id: String, _ key: WaitingKey) {
        if select(id) { apply(key) }
    }

    /// A double-click, or the menu's "Open details…".
    public func openDetails(_ id: String) {
        select(id)
        onOpenDetails(id)
    }

    /// `handle_waiting`.
    public func apply(_ key: WaitingKey) {
        let (action, next) = backend.handle(key)
        snapshot = next
        keyCount &+= 1
        if action == .leave {
            // Leaving by any route drops the refusal so the list never inherits it.
            snapshot = backend.clearError()
            onLeave()
        }
    }
}

// MARK: - View

/// The Waiting screen's content column. The Shell places it beside the
/// sidebar, below the title strip.
public struct WaitingScreen: View {
    @State private var model: WaitingScreenModel
    @FocusState private var focused: Bool
    private let appNotice: String?
    private let appNoticeStyle: NoticeStyle
    private var revision = 0
    private var nowStrip = NowStrip.empty
    private var afterAppear: (WaitingScreenModel) -> Void = { _ in }

    /// - Parameters:
    ///   - appNotice: the app-wide notice (undo/redo), which wins over the
    ///     Waiting refusal (`named_screen_notice`).
    ///   - revision: bump it after the backend changed outside the screen
    ///     (capture, wake, undo); the screen then re-reads its snapshot.
    ///   - nowStrip: the shell's Now strip, drawn above the title.
    ///   - onAdjustWip: the gauge's cap menu; the cap is global, so it is the List's adjust.
    ///   - onLeave: return to the list (the Shell switches mode).
    ///   - onOpenDetails: Return on the selected row opens that task's details.
    public init(backend: WaitingBackend, appNotice: String? = nil, appNoticeStyle: NoticeStyle = .error, revision: Int = 0, nowStrip: NowStrip = .empty, onAdjustWip: ((Int8) -> Void)? = nil, onLeave: @escaping () -> Void = {},
                onOpenDetails: @escaping (String) -> Void = { _ in },
                onDismissAppNotice: @escaping () -> Void = {}) {
        let model = WaitingScreenModel(backend: backend)
        model.onLeave = onLeave
        // Seed the strip before the first frame, so entering Waiting never draws an empty one.
        model.nowStrip = nowStrip
        model.onAdjustWip = onAdjustWip
        model.onOpenDetails = onOpenDetails
        model.onDismissAppNotice = onDismissAppNotice
        _model = State(initialValue: model)
        self.appNotice = appNotice
        self.appNoticeStyle = appNoticeStyle
        self.revision = revision
        self.nowStrip = nowStrip
    }

    /// Runs `afterAppear` once the screen has entered, for the gallery's
    /// scripted states.
    init(model: WaitingScreenModel, afterAppear: @escaping (WaitingScreenModel) -> Void) {
        _model = State(initialValue: model)
        nowStrip = model.nowStrip
        appNotice = nil
        appNoticeStyle = .error
        self.afterAppear = afterAppear
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            WaitingHeader(total: snapshot.rows.count, due: snapshot.dueCount, wip: snapshot.wip, nowStrip: model.nowStrip,
                          onAdjustWip: model.onAdjustWip)
            Group {
                if snapshot.rows.isEmpty {
                    WaitingEmptyState()
                } else {
                    ScrollViewReader { proxy in
                        ScrollView {
                            WaitingList(snapshot: snapshot, onSelect: { model.select($0) },
                                        onAct: { model.act($0, $1) }, onOpen: { model.openDetails($0) })
                                .padding(.horizontal, PaperInk.gutter)
                        }
                        .onChange(of: model.keyCount) {
                            // `scroll_to_item(selected_display_index)` after every key,
                            // including a push that moves the selected row.
                            if let selected = model.snapshot.selected { proxy.scrollTo(selected) }
                        }
                    }
                }
            }
            .noticeOverlay(model.displayedNotice(appNotice: appNotice, appNoticeStyle: appNoticeStyle),
                           onDismiss: { model.dismissNotice(appNotice: appNotice) })
            KeyFooter(hints: FooterHints.waiting(hasRows: !snapshot.rows.isEmpty))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(PaperInk.background)
        .foregroundStyle(PaperInk.text)
        .font(TallyType.sans(13))
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(phases: [.down, .repeat]) { press in
            model.press(TriageWaitingKeystroke(press)) ? .handled : .ignored
        }
        .onAppear {
            model.enter()
            afterAppear(model)
            focused = true
        }
        .reclaimsFocus($focused)
        .onChange(of: revision) { model.reload() }
        .onChange(of: nowStrip) { _, strip in if model.nowStrip != strip { model.nowStrip = strip } }
        .onChange(of: appNotice) { _, new in model.appNoticeChanged(new) }
    }
}

// MARK: - Parts

struct WaitingHeader: View {
    let total: Int
    let due: Int
    var wip: TaskList.Wip?
    var nowStrip: NowStrip = .empty
    var onAdjustWip: ((Int8) -> Void)?

    /// Blank when nothing is delegated: "0 delegated · 0 to chase" is noise.
    static func meta(total: Int, due: Int) -> String {
        total == 0 ? "" : LF("{} delegated · {} to chase", String(total), String(due))
    }

    /// The strip carries the gauge and its cap menu (the cap is global).
    var header: ScreenHeader<ScreenTitle, EmptyView> {
        ScreenHeader(title: L("Waiting"), meta: Self.meta(total: total, due: due), wip: wip, onAdjustWip: onAdjustWip).nowStrip(nowStrip)
    }

    var body: some View { header }
}

struct WaitingList: View {
    let snapshot: WaitingSnapshot
    var onSelect: (String) -> Void = { _ in }
    var onAct: (String, WaitingKey) -> Void = { _, _ in }
    var onOpen: (String) -> Void = { _ in }

    /// The empty state teaches how work gets here.
    static var emptyText: String { L("Delegate from Triage (press d on a task), or set a task's Person in Details.") }

    var body: some View {
        if snapshot.rows.isEmpty {
            WaitingEmptyState()
        } else {
            LazyVStack(alignment: .leading, spacing: 0) {
                ForEach(snapshot.groups, id: \.person) { group in
                    WaitingPersonHeader(person: group.person)
                    ForEach(group.rows) { row in
                        WaitingRowView(row: row, selected: snapshot.selected == row.id)
                            .id(row.id)
                            .onTapGesture(count: 2) { onOpen(row.id) }
                            .onTapGesture { onSelect(row.id) }
                            .contextMenu {
                                Button(L("Open details…")) { onOpen(row.id) }
                                Divider()
                                Button(L("Resume")) { onAct(row.id, .resume) }
                                Button(L("Chase in 2 working days")) { onAct(row.id, .push) }
                                Button(L("Chase in 1 week")) { onAct(row.id, .pushWeek) }
                            }
                    }
                }
            }
        }
    }
}

/// The shared empty state: it teaches how work gets here.
struct WaitingEmptyState: View {
    static var content: EmptyStateContent {
        EmptyStateContent(title: L("Nothing waiting"), message: WaitingList.emptyText)
    }

    var body: some View { ScreenEmptyState(content: Self.content) }
}

struct WaitingPersonHeader: View {
    let person: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(verbatim: person)
                .font(TallyType.cardTitle)
                .foregroundStyle(PaperInk.text)
            Spacer(minLength: 0)
        }
        .padding(.top, 20)
        .padding(.bottom, 6)
        .overlay(alignment: .bottom) {
            Rectangle().fill(PaperInk.border).frame(height: 1)
        }
    }
}

struct WaitingRowView: View {
    /// The shared row height token (T-17), so Waiting rows match the List.
    static let rowHeight = PaperInk.rowHeight

    let row: WaitingRowModel
    let selected: Bool
    @State private var hovered = false

    /// A repeating task's row shows the repeat icon and rule after its project.
    static func showsRepeat(_ row: WaitingRowModel) -> Bool { RepeatTag.isShown(row.repeatLabel) }

    var body: some View {
        HStack(spacing: 12) {
            TaskRing(priority: row.priority, started: row.started, selected: selected)
            HStack(spacing: 10) {
                InlineMarkdownText(
                    row.titleSpans,
                    look: .title(size: 13, color: selected ? PaperInk.selectedText : PaperInk.text)
                )
                if !row.projectName.isEmpty {
                    Text(verbatim: row.projectName)
                        .font(TallyType.sans(12))
                        // `selectedText` at 0.8 on the selected pill: 5.69:1 light, 8.46:1 dark
                        // (0.7 measured 4.34:1 in light, under 4.5:1).
                        .foregroundStyle(selected ? PaperInk.selectedText.opacity(0.8) : PaperInk.muted)
                        .lineLimit(1)
                }
                RepeatTag(label: row.repeatLabel, color: selected ? PaperInk.selectedText.opacity(0.8) : PaperInk.muted)
            }
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(verbatim: row.waitedLabel)
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
                .lineLimit(1)
                .frame(width: 110, alignment: .leading)
            Text(chase.text)
                .font(TallyType.sans(11))
                .foregroundStyle(chase.color)
                .lineLimit(1)
                .frame(width: 190, alignment: .leading)
        }
        .frame(height: Self.rowHeight)
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .background(
            RoundedRectangle(cornerRadius: RibbonSelection.radius, style: .continuous)
                .fill(hovered && !selected ? PaperInk.hover : Color.clear)
        )
        .ribbonSelection(selected)
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        // `draggable_task`: the shared task payload, dropped on a sidebar
        // project or Inbox row.
        .draggable(TaskList.DraggedTask(id: row.id, title: row.title))
    }

    /// `waiting_row`'s chase text and colour.
    private var chase: (text: String, color: Color) {
        switch row.chase {
        case .none: (row.chaseLabel, PaperInk.muted)
        case .overdue: (row.chaseLabel, PaperInk.danger)
        case .today: (row.chaseLabel, PaperInk.text)
        case .upcoming: (row.chaseLabel, PaperInk.muted)
        }
    }
}
