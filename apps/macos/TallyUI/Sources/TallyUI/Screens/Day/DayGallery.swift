// Gallery entry for the Day screen, running on `MockDayBackend`.
//
//   TALLY_GALLERY=day swift run TallyGallery
//   TALLY_DAY_SCENARIO=full|held|preview|empty|past|pinned   (default: full)

import SwiftUI

enum DayGallery {
    /// The gallery's fixed "today" (a Friday), so screenshots are stable.
    static let today = "2026-12-04"

    @MainActor
    static func make() -> AnyView {
        let scenario = ProcessInfo.processInfo.environment["TALLY_DAY_SCENARIO"] ?? "full"
        let backend = fixture(scenario: scenario)
        let model = DayScreenModel(backend: backend)
        // The gallery has no list to return to: Escape just reopens today.
        model.onLeave = { [weak model] in
            backend.open(date: today)
            backend.setNotice("esc → the shell would show the list")
            model?.reload()
        }
        return AnyView(DayScreen(model: model).padding(.top, PaperInk.titleStrip).background(PaperInk.background))
    }

    /// A day with planned work, proposals, unplanned candidates and held items.
    @MainActor
    static func fixture(scenario: String = "full") -> MockDayBackend {
        typealias T = MockDayBackend.Task
        let backend = MockDayBackend(
            today: today,
            nowMin: 10 * 60,
            tasks: [
                T(id: "t1", title: "Draft the Q1 hiring plan", kind: .deep, estimate: 60, started: true, priority: 2),
                T(id: "t2", title: "Review **Ana's** architecture doc", kind: .deep, estimate: 45, priority: 3),
                T(id: "t3", title: "Reply to vendor contract thread", kind: .reactive, estimate: 15,
                  explanation: "hard due today · project focus", hardDeadline: true, priority: 1),
                T(id: "t4", title: "Triage support escalations", kind: .reactive, estimate: 30,
                  explanation: "due today", priority: 2),
                T(id: "t5", title: "Expense report for November", kind: .admin, estimate: 30,
                  explanation: "hard due in 3 days", hardDeadline: true),
                T(id: "t6", title: "Rewrite onboarding guide", kind: .deep, estimate: 120,
                  explanation: "project idle for 9 days · active for 12 days"),
                T(id: "t7", title: "Book offsite venue", kind: .admin, estimate: 45,
                  explanation: "due in 5 days"),
                T(id: "t8", title: "Prepare board update slides", kind: .deep, estimate: 150,
                  explanation: "hard due date passed", hardDeadline: true),
                T(id: "t9", title: "Production incident follow-up", kind: .reactive, estimate: 30),
                T(id: "t10", title: "Sign the security questionnaire", kind: .admin, estimate: 20),
            ],
            held: [
                MockDayBackend.Held(id: "h1", taskId: "t9", action: .swap),
                MockDayBackend.Held(id: "h2", taskId: "t10", action: .defer),
            ],
            wipCap: 3
        )
        backend.open(date: today)
        // Plan some work so blocks show planned rows next to proposals.
        let morning = backend.blocksOn(today)
        if morning.count == 4 {
            backend.tasks[0].blockId = morning[0].id
            backend.tasks[1].blockId = morning[0].id
        }
        backend.refresh()

        switch scenario {
        case "held":
            backend.handle(.holdSelected)
        case "preview":
            // Accept the plan first so the swap has to displace planned work.
            backend.handle(.acceptAll)
            backend.handle(.holdSelected)
            backend.handle(.resolveSwap)
        case "empty":
            let saturday = MockDayBackend.addDays(today, 1)
            backend.open(date: saturday)
        case "past":
            backend.open(date: MockDayBackend.addDays(today, -1))
            backend.handle(.acceptAll)
        case "pinned":
            backend.open(date: MockDayBackend.addDays(today, 3))
        default:
            break
        }
        return backend
    }
}
