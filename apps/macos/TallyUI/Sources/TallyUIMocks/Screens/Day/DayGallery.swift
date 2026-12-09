// Gallery entry for the Day screen, running on `MockDayBackend`.
//
//   TALLY_GALLERY=day swift run TallyGallery
//   TALLY_DAY_SCENARIO=full|held|preview|empty|past|pinned|admin|lane|events|emptyEvents   (default: full)
//       admin: the afternoon admin block selected with its work accepted
//       events: calendar events inside blocks, between them and all day
//       emptyEvents: the empty Saturday with its events listed under the copy
//   TALLY_GALLERY_APPEARANCE=dark shows any of them in dark.
//   TALLY_DAY_NOW=810   the gallery's clock, in minutes from midnight (default 600)

@testable import TallyUI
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
        let screen = DayScreen(model: model).padding(.top, PaperInk.titleStrip).background(PaperInk.background)
        // TALLY_DAY_WIDTH=380 shows Day in a narrow content column.
        if let width = ProcessInfo.processInfo.environment["TALLY_DAY_WIDTH"].flatMap(Double.init) {
            return AnyView(screen.frame(width: width))
        }
        return AnyView(screen)
    }

    /// Mon–Thu of the gallery week: (start, end, kind, flexibility) per block.
    private static let earlierBlocks: [[(Int, Int, MockDayBackend.Kind, MockDayBackend.Flexibility)]] = [
        [(540, 660, .deep, .committed), (780, 900, .deep, .committed), (900, 960, .admin, .flexible)],
        [(540, 720, .deep, .committed), (780, 840, .reactive, .flexible)],
        [(540, 660, .deep, .committed), (660, 720, .reactive, .flexible), (900, 1020, .admin, .flexible)],
        [(600, 720, .deep, .committed), (780, 960, .deep, .flexible)],
    ]

    /// A day with planned work, proposals, unplanned candidates and held items.
    @MainActor
    static func fixture(scenario: String = "full") -> MockDayBackend {
        typealias T = MockDayBackend.Task
        let backend = MockDayBackend(
            today: today,
            nowMin: Int(ProcessInfo.processInfo.environment["TALLY_DAY_NOW"] ?? "") ?? 10 * 60,
            tasks: [
                T(id: "t1", title: "Draft the Q1 hiring plan", kind: .deep, estimate: 60, started: true, priority: 2),
                T(id: "t2", title: "Review **Ana's** architecture doc", kind: .deep, estimate: 45, priority: 3),
                T(id: "t3", title: "Reply to vendor contract thread", kind: .reactive, estimate: 15,
                  explanation: "hard due today · project focus", hardDeadline: true, priority: 1, dueOn: today),
                T(id: "t4", title: "Triage support escalations", kind: .reactive, estimate: 30,
                  explanation: "due today", priority: 2, dueOn: today),
                T(id: "t5", title: "Expense report for November", kind: .admin, estimate: 30,
                  explanation: "hard due in 3 days", hardDeadline: true, dueOn: "2026-12-07"),
                T(id: "t6", title: "Rewrite onboarding guide", kind: .deep, estimate: 120,
                  explanation: "project idle for 9 days · active for 12 days"),
                T(id: "t7", title: "Book offsite venue", kind: .admin, estimate: 45,
                  explanation: "due in 5 days", dueOn: "2026-12-09"),
                T(id: "t8", title: "Prepare board update slides", kind: .deep, estimate: 150,
                  explanation: "hard due date passed", hardDeadline: true, dueOn: "2026-12-02"),
                T(id: "t9", title: "Production incident follow-up", kind: .reactive, estimate: 30),
                T(id: "t10", title: "Sign the security questionnaire", kind: .admin, estimate: 20),
            ],
            held: [
                MockDayBackend.Held(id: "h1", taskId: "t9", action: .swap),
                MockDayBackend.Held(id: "h2", taskId: "t10", action: .defer),
            ],
            wipCap: 3
        )
        // The days already behind this Friday keep the blocks they had: past
        // dates never get a template, so the strip shows a believable week.
        for (offset, shape) in earlierBlocks.enumerated() {
            let date = MockDayBackend.addDays(today, offset - 4)
            for (index, (start, end, kind, flexibility)) in shape.enumerated() {
                backend.blocks.append(.init(id: "w\(offset)-\(index)", date: date, start: start, end: end,
                                            kind: kind, flexibility: flexibility))
            }
        }
        backend.open(date: today)
        // Plan some work so blocks show planned rows next to proposals.
        let morning = backend.blocksOn(today)
        if morning.count == 4 {
            backend.tasks[0].blockId = morning[0].id
            backend.tasks[1].blockId = morning[0].id
        }
        backend.refresh()

        backend.unscheduledOverride = backend.tasks.filter { $0.blockId == nil }.count
        backend.refresh()
        switch scenario {
        case "lane":
            // The Not planned lane owns the keys: its cursor and "↵ place" footer.
            backend.handle(.focusUnplanned)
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
        case "events":
            backend.events = galleryEvents(today: today)
            backend.refresh()
        case "emptyEvents":
            let saturday = MockDayBackend.addDays(today, 1)
            backend.events = [
                .init(date: saturday, start: 600, end: 630, title: "Dentist", calendar: "Personal", color: "#4F9A5B"),
                .init(date: saturday, start: 1080, end: 1140, title: "Climbing gym", calendar: "Personal", color: "#4F9A5B"),
            ]
            backend.open(date: saturday)
        case "past":
            backend.open(date: MockDayBackend.addDays(today, -1))
            backend.handle(.acceptAll)
        case "pinned":
            backend.open(date: MockDayBackend.addDays(today, 3))
        case "admin":
            // Accept the plan so the admin block holds work, then walk to it
            // and onto its first task: the admin stripe on a selected card.
            backend.handle(.acceptAll)
            for _ in 0..<backend.snapshot.timeline.blocks.count where backend.snapshot.timeline.blocks
                .first(where: { $0.id == backend.snapshot.selectedBlock })?.kind != .admin {
                backend.handle(.nextBlock)
            }
        default:
            break
        }
        return backend
    }

    /// The mockup's day against the template's blocks (09–11, 11–12, 13–15, 15–17).
    static func galleryEvents(today: String) -> [MockDayBackend.Event] {
        let (work, personal) = ("#3F7BC4", "#4F9A5B")
        return [
            .init(date: today, start: 600, end: 630, title: "Standup", calendar: "Work", color: work),
            .init(date: today, start: 690, end: 750, title: "Lunch with Ana", calendar: "Personal", color: personal),
            .init(date: today, start: 750, end: 780, title: "Dentist", calendar: "Personal", color: personal),
            .init(date: today, start: 780, end: 840, title: "Design review: sync protocol", calendar: "Work", color: work),
            .init(date: today, title: "Ana's birthday", calendar: "Personal", color: personal, allDay: true),
            .init(date: today, title: "Release freeze", calendar: "Work", color: work, allDay: true),
        ]
    }
}
