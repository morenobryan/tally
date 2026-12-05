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
    func displayedNotice(appNotice: String? = nil) -> Notice? {
        if let appNotice, appNotice != dismissedAppNotice { return Notice(appNotice, style: NoticeStyle.forAppNotice(appNotice)) }
        if let notice { return Notice(notice, style: .error) }
        if let infoNotice { return Notice(infoNotice, style: .info) }
        return nil
    }

    /// An info notice timed out; `appNotice` is the shell's current one, which
    /// stays hidden until the shell posts a different one or clears it.
    public func dismissNotice(appNotice: String?) {
        infoNotice = nil
        dismissedAppNotice = appNotice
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

    /// `TaskListView::snooze`, reached from the `n` key.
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
    private var revision = 0
    private var afterAppear: (TriageScreenModel) -> Void = { _ in }

    /// - Parameters:
    ///   - appNotice: the app-wide notice (undo/redo), which wins over the
    ///     screen's own (`app.notice.or(self.notice)`).
    ///   - revision: bump it after the backend changed outside the screen
    ///     (capture, wake, undo); the screen then re-reads its snapshot.
    ///   - onExit: return to the list (the Shell switches mode).
    public init(
        backend: TriageBackend,
        appNotice: String? = nil,
        revision: Int = 0,
        onClearAppNotice: @escaping () -> Void = {},
        onExit: @escaping () -> Void = {}
    ) {
        let model = TriageScreenModel(backend: backend)
        model.onExit = onExit
        model.onClearAppNotice = onClearAppNotice
        _model = State(initialValue: model)
        self.appNotice = appNotice
        self.revision = revision
    }

    /// Runs `afterAppear` once the screen has entered, for the gallery's
    /// scripted states.
    init(model: TriageScreenModel, appNotice: String? = nil, afterAppear: @escaping (TriageScreenModel) -> Void) {
        _model = State(initialValue: model)
        self.appNotice = appNotice
        self.afterAppear = afterAppear
    }

    public var body: some View {
        let snapshot = model.snapshot
        VStack(spacing: 0) {
            TriageHeader(remaining: snapshot.remaining)
            Group {
                if let task = snapshot.current {
                    TriageCard(task: task)
                } else {
                    TriageEmptyState()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .noticeOverlay(model.displayedNotice(appNotice: appNotice),
                           onDismiss: { model.dismissNotice(appNotice: appNotice) })
            if let picker = snapshot.picker {
                TriagePickerPanel(picker: picker)
            }
            TriageFooter()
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
        .onChange(of: revision) { model.reload() }
        .onChange(of: appNotice) { _, new in model.appNoticeChanged(new) }
    }
}

// MARK: - Parts

struct TriageHeader: View {
    let remaining: UInt32

    var body: some View {
        HStack(alignment: .bottom, spacing: 24) {
            VStack(alignment: .leading, spacing: 4) {
                Text(L("One at a time").uppercased())
                    .font(TallyType.label)
                    .foregroundStyle(PaperInk.muted)
                Text(L("Triage"))
                    .font(TallyType.screenTitle)
                    .foregroundStyle(PaperInk.text)
            }
            Spacer(minLength: 0)
            Text(summary)
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.muted)
                .fixedSize()
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.top, 4)
        .padding(.bottom, 14)
    }

    /// As the Rust `header`: English says "{} remaining"; pt-BR uses the
    /// plural rules ("{} task remaining" / "{} tasks remaining").
    private var summary: String {
        if remaining == 0 { return L("Inbox empty") }
        if Localization.isPortuguese {
            return LN(Int(remaining), "{} task remaining", "{} tasks remaining")
        }
        return LF("{} remaining", String(remaining))
    }
}

/// Still used by the Waiting screen.
struct TriageNoticeBanner: View {
    let message: String

    var body: some View {
        Text(verbatim: message)
            .font(TallyType.sans(12))
            .foregroundStyle(PaperInk.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, PaperInk.gutter)
            .padding(.vertical, 9)
            .background(PaperInk.dangerBackground)
    }
}

struct TriageCard: View {
    let task: TriageTaskModel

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
                HStack(spacing: 6) {
                    Circle()
                        .fill(PaperInk.priority(task.priority))
                        .frame(width: 6, height: 6)
                    Text(verbatim: "P\(task.priority)")
                        .font(TallyType.sans(11))
                        .foregroundStyle(PaperInk.muted)
                }
                Text(dateLine)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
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

    /// `date_line`.
    private var dateLine: String {
        switch (task.dueOn, task.deadlineOn) {
        case let (due?, deadline?): LF("due {} · by {}", due, deadline)
        case let (due?, nil): LF("due {}", due)
        case let (nil, deadline?): LF("by {}", deadline)
        case (nil, nil): L("no date")
        }
    }
}

struct TriagePickerPanel: View {
    let picker: TriagePickerModel

    /// Up to eight rows, windowed so the highlight stays in view
    /// (`picker_panel`'s `window_start`).
    static func visibleRange(selected: Int, count: Int) -> Range<Int> {
        let start = max(0, min(max(selected - 4, 0), count - 8))
        return start..<min(start + 8, count)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
                .padding(.horizontal, PaperInk.gutter)
                .padding(.vertical, 4)
            if picker.matches.isEmpty {
                Text(L("No matches."))
                    .font(TallyType.sans(12))
                    .foregroundStyle(PaperInk.muted)
                    .padding(.horizontal, PaperInk.gutter)
                    .padding(.vertical, 6)
            } else {
                ForEach(Self.visibleRange(selected: picker.selected, count: picker.matches.count), id: \.self) { index in
                    let selected = index == picker.selected
                    Text(verbatim: picker.matches[index].name)
                        .font(TallyType.sans(12.5))
                        .foregroundStyle(PaperInk.text)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 5)
                        .background(
                            RoundedRectangle(cornerRadius: 5)
                                .fill(selected ? PaperInk.selected : Color.clear)
                        )
                        .padding(.horizontal, 8)
                }
            }
        }
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(PaperInk.panel)
        .overlay(alignment: .top) {
            Rectangle().fill(PaperInk.border).frame(height: 1)
        }
    }

    private var title: String {
        switch picker.kind {
        case .person: LF("Person: {} · chase {}", picker.query, picker.defaultChaseOn ?? "")
        case .project: LF("Project: {}", picker.query)
        case .section: LF("Section: {}", picker.query)
        }
    }
}

struct TriageEmptyState: View {
    var body: some View {
        VStack(spacing: 8) {
            Text(L("Inbox empty"))
                .font(TallyType.cardTitle)
                .foregroundStyle(PaperInk.text)
            Text(L("Nothing left to triage. Press tab to return to the list."))
                .font(TallyType.sans(12))
                .foregroundStyle(PaperInk.muted)
        }
        .padding(.bottom, 48)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct TriageFooter: View {
    private var hints: [String] {
        [
            L("↵ accept"), L("x drop"), L("n snooze"), L("t due today"), L("1–4 priority"),
            L("p project"), L("s section"), L("d delegate"), L("↑↓ move"), L("esc back"), L("tab list"),
        ]
    }

    var body: some View {
        TriageWaitingFooter(hints: hints)
    }
}

/// The hint strip at the bottom of the Triage and Waiting screens: 11pt muted
/// text, 18pt apart, wrapping, above a top border.
struct TriageWaitingFooter: View {
    let hints: [String]

    var body: some View {
        TriageWaitingFlowLayout(spacing: 18, lineSpacing: 6) {
            ForEach(hints, id: \.self) { hint in
                Text(verbatim: hint)
            }
        }
        .font(TallyType.sans(11))
        .foregroundStyle(PaperInk.muted)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, PaperInk.gutter)
        .padding(.vertical, 10)
        .overlay(alignment: .top) {
            Rectangle().fill(PaperInk.border).frame(height: 1)
        }
    }
}

/// A wrapping row (a flex wrap), with items vertically centred per line.
struct TriageWaitingFlowLayout: Layout {
    var spacing: CGFloat
    var lineSpacing: CGFloat

    private func lines(_ subviews: Subviews, width: CGFloat) -> [[(Int, CGSize)]] {
        var lines: [[(Int, CGSize)]] = [[]]
        var x: CGFloat = 0
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                lines.append([])
                x = 0
            }
            lines[lines.count - 1].append((index, size))
            x += size.width + spacing
        }
        return lines
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let rows = lines(subviews, width: width)
        let height = rows.reduce(0) { $0 + ($1.map(\.1.height).max() ?? 0) } + lineSpacing * CGFloat(max(rows.count - 1, 0))
        let used = rows.map { row in row.reduce(0) { $0 + $1.1.width } + spacing * CGFloat(max(row.count - 1, 0)) }.max() ?? 0
        return CGSize(width: proposal.width ?? used, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var y = bounds.minY
        for row in lines(subviews, width: bounds.width) {
            let height = row.map(\.1.height).max() ?? 0
            var x = bounds.minX
            for (index, size) in row {
                subviews[index].place(at: CGPoint(x: x, y: y + (height - size.height) / 2), proposal: ProposedViewSize(size))
                x += size.width + spacing
            }
            y += height + lineSpacing
        }
    }
}
