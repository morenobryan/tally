// TallyUI's BlockPlanService over the bridge: the block picker's rows come
// from `tally_viewmodel::block_plan` (the same fit rules `PlanInto` enforces),
// and planning goes through the shell, which rebuilds what shows the plan.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class BlockPlanAdapter: BlockPlanService {
    private let core: TallyCore

    init(core: TallyCore) {
        self.core = core
    }

    var today: DetailsDate { DetailsDate(detailsISO: core.session.detailsToday()) ?? .today() }

    func blockChoices(taskID: String, date: DetailsDate) -> TallyUI.BlockChoiceDay {
        let day = core.session.blockChoices(task: taskID, date: date.description)
        return TallyUI.BlockChoiceDay(
            date: DetailsDate(detailsISO: day.date) ?? date,
            dateLabel: day.dateLabel,
            isPast: day.isPast,
            blocks: day.blocks.map { row in
                TallyUI.BlockChoice(
                    id: row.id, startMin: Int(row.startMin), endMin: Int(row.endMin),
                    kind: CalendarBlockKind(row.kind),
                    flexibility: row.flexibility == .committed ? .committed : .flexible,
                    usedMin: Int(row.usedMin), capacityMin: Int(row.capacityMin),
                    state: Self.state(row.state), title: row.title, detail: row.detail, isOver: row.isOver
                )
            },
            currentLabel: day.currentLabel
        )
    }

    func planTask(_ taskID: String, into blockID: String) -> String? {
        core.session.planTaskInto(task: taskID, block: blockID)
    }

    func unplanTask(_ taskID: String) -> String? {
        core.session.unplanTask(task: taskID)
    }

    private static func state(_ state: TallyFFI.BlockChoiceState) -> TallyUI.BlockChoiceState {
        switch state {
        case .open: .open
        case .current: .current
        case .full: .full
        case .wrongKind: .wrongKind
        }
    }
}
