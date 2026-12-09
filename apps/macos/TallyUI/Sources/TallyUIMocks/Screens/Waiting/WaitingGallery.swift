// Gallery entry for the Waiting screen: the real screen on `MockWaitingBackend`.
//
//   TALLY_GALLERY=waiting swift run TallyGallery
//   TALLY_GALLERY_WAITING=empty|refusal   start in another state
//
// The Shell normally supplies the sidebar and the title strip; the gallery
// pads the top by the title strip so the screen sits where it will.

@testable import TallyUI
import SwiftUI

enum WaitingGallery {
    @MainActor
    static func make() -> AnyView {
        let backend = MockWaitingBackend.sample()
        let setup: (WaitingScreenModel) -> Void
        // The gallery has no shell: the canned strip (TALLY_GALLERY_STRIP) stands in.
        let strip = NowStrip.canned(.fromEnvironment)
        switch ProcessInfo.processInfo.environment["TALLY_GALLERY_WAITING"] {
        case "empty":
            return AnyView(framed(WaitingScreen(backend: MockWaitingBackend(tasks: []), nowStrip: strip)))
        case "many":
            // Enough rows to scroll, for checking that the selection follows j/k.
            let today = TriageWaitingDay(2026, 12, 4)
            let people = ["Priya", "Sam", "Noor", "Ines", "Kofi"]
            let tasks = (0..<30).map { index in
                MockWaitingBackend.Task(
                    id: String(format: "01M%02d", index), title: "Follow-up item \(index + 1)",
                    person: people[index % people.count], delegatedOn: today.adding(days: -index),
                    chaseOn: today.adding(days: index - 3)
                )
            }
            return AnyView(framed(WaitingScreen(backend: MockWaitingBackend(tasks: tasks, today: today), nowStrip: strip)))
        case "refusal":
            // The first row is Sam's started task; resuming it hits the WIP cap.
            setup = { $0.apply(.resume) }
        default:
            setup = { $0.apply(.next) }
        }
        let model = WaitingScreenModel(backend: backend)
        model.nowStrip = strip
        return AnyView(framed(WaitingScreen(model: model, afterAppear: setup)))
    }

    private static func framed(_ screen: WaitingScreen) -> some View {
        screen
            .padding(.top, PaperInk.titleStrip)
            .background(PaperInk.background)
    }
}
