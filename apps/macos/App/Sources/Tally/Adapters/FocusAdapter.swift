// Focus's side of the bridge (crates/tally-ffi/src/screens/focus.rs):
// conforms TallyUI's FocusBackend to the `focus_*` session calls.
//
// Keys go through `focus_send`, typed picker text through `focus_type`; both
// drop the list's notice and never navigate. ↵ (open today's Day) and esc
// come back as actions that FocusIntegration turns into TallyCore navigation.
// Explanations arrive translated; titles arrive as inline-markdown spans.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class FocusAdapter: FocusBackend {
    let session: TallySession
    private(set) var snapshot: FocusSnapshot

    init(session: TallySession) {
        self.session = session
        snapshot = Self.convert(session.focusSnapshot())
    }

    /// Points Focus at `project` (nil = the prompt): `show_focus_for`.
    func show(project: String?) {
        session.focusShowFor(project: project)
        reload()
    }

    func refresh() {
        snapshot = Self.convert(session.focusRefresh())
    }

    func reload() {
        snapshot = Self.convert(session.focusSnapshot())
    }

    func handle(_ key: FocusKey) -> FocusAction {
        let outcome: TallyFFI.FocusOutcome
        switch key {
        case .char(let character):
            _ = session.focusType(text: String(character))
            outcome = .changed
        case .pickerDown: outcome = session.focusSend(command: .pickerDown, repeat: false)
        case .pickerUp: outcome = session.focusSend(command: .pickerUp, repeat: false)
        case .openPicker: outcome = session.focusSend(command: .openPicker, repeat: false)
        case .confirm: outcome = session.focusSend(command: .confirm, repeat: false)
        case .escape: outcome = session.focusSend(command: .escape, repeat: false)
        case .backspace: outcome = session.focusSend(command: .backspace, repeat: false)
        }
        reload()
        switch outcome {
        case .changed, .ignored: return .changed
        case .openDay: return .openDay
        case .leave: return .leave
        }
    }

    static func convert(_ focus: FocusViewSnapshot) -> FocusSnapshot {
        FocusSnapshot(
            project: focus.project,
            projectName: focus.projectName,
            openCount: Int(focus.openCount),
            plannedCount: Int(focus.plannedCount),
            picker: focus.picker.map { FocusPicker(query: $0.query, selected: Int($0.selected)) },
            pickerRows: focus.pickerRows.map { FocusProjectRow(id: $0.id, name: $0.name, openCount: Int($0.openCount), plannedToday: Int($0.plannedToday)) },
            currentBlock: focus.currentBlock.map { block in
                TallyUI.FocusBlock(
                    id: block.id,
                    startMin: Int(block.startMin),
                    endMin: Int(block.endMin),
                    kind: CalendarBlockKind(block.kind),
                    flexibility: CalendarFlexibility(block.flexibility)
                )
            },
            next: focus.next.map(item),
            sections: focus.sections.map { section in
                TallyUI.FocusSection(section: section.id, name: section.name, tasks: section.tasks.map(item))
            },
            wipStarted: Int(focus.wipStarted),
            wipCap: Int(focus.wipCap)
        )
    }

    private static func item(_ task: FocusTask) -> TallyUI.FocusItem {
        TallyUI.FocusItem(
            taskId: task.id,
            title: task.title,
            titleSpans: task.titleSpans.map {
                InlineSpanModel(text: $0.text, bold: $0.bold, italic: $0.italic, code: $0.code, strike: $0.strike, link: $0.link)
            },
            explanation: task.explanation,
            hardDeadline: task.hardDeadline,
            priority: Int(task.priority),
            started: task.started,
            dueLabel: task.dueLabel,
            repeatLabel: task.repeatLabel
        )
    }
}

// MARK: - Navigation (minimal additive API on TallyCore for the root)

extension TallyCore {
    /// Shows Focus for `project` (a ULID), or the prompt for nil
    /// (`show_focus_for`). the picker's choice. Re-reads every snapshot.
    func openFocus(project: String?) {
        session.focusShowFor(project: project)
        refresh()
    }

    /// Focus's ↵: today's Day, keeping the list filter and the app notice.
    func openTodayFromFocus() {
        session.focusOpenDay()
        refresh()
    }
}

// MARK: - Planning enums (shared by Day and Focus)

extension CalendarBlockKind {
    init(_ kind: PlanningBlockKind) {
        switch kind {
        case .deep: self = .deep
        case .reactive: self = .reactive
        case .admin: self = .admin
        }
    }
}

extension CalendarFlexibility {
    init(_ flexibility: PlanningFlexibility) {
        switch flexibility {
        case .committed: self = .committed
        case .flexible: self = .flexible
        }
    }
}
