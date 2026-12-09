// Gallery entry for the Triage screen: the real screen on `MockTriageBackend`.
//
//   TALLY_GALLERY=triage swift run TallyGallery
//   TALLY_GALLERY_TRIAGE=empty|picker|person|refusal   start in another state

@testable import TallyUI
import SwiftUI

enum TriageGallery {
    /// Why the gallery's refused write fails: one plain sentence, so the
    /// notice reads "Could not keep the task. The file is read-only."
    static let refusalReason = "The file is read-only, so nothing was saved."

    @MainActor
    static func make() -> AnyView {
        let backend = MockTriageBackend.sample()
        let setup: (TriageScreenModel) -> Void
        switch ProcessInfo.processInfo.environment["TALLY_GALLERY_TRIAGE"] {
        case "empty":
            return AnyView(TriageScreen(backend: MockTriageBackend(tasks: [])).padding(.top, PaperInk.titleStrip).background(PaperInk.background))
        case "picker":
            setup = { $0.apply(.project); $0.apply(.pickerDown) }
        case "person":
            setup = { $0.apply(.delegate) }
        case "refusal":
            backend.refuseWritesWith = refusalReason
            setup = { $0.apply(.accept) }
        default:
            setup = { _ in }
        }
        return AnyView(TriageScreen(model: TriageScreenModel(backend: backend), afterAppear: setup).padding(.top, PaperInk.titleStrip).background(PaperInk.background))
    }
}
