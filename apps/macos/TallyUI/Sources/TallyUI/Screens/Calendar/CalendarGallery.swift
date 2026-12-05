// Gallery entry for the Calendar screen: the real screen on its mock backend,
// with the last intent shown in a corner badge so ↵ and esc can be observed.

import SwiftUI

enum CalendarGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(CalendarGalleryHost())
    }
}

private struct CalendarGalleryHost: View {
    @State private var model = CalendarModel(backend: MockCalendarBackend.sample())
    @State private var lastIntent = ""

    var body: some View {
        CalendarScreen(model: model)
            .overlay(alignment: .bottomTrailing) { CalendarChromeIntentBadge(text: lastIntent).padding(.bottom, 44) }
            .onAppear {
                model.onIntent = { intent in
                    switch intent {
                    case .openDay(let date): lastIntent = "intent: open Day \(date)"
                    case .leave: lastIntent = "intent: leave to list"
                    }
                }
                model.show()
            }
    }
}

/// A gallery-only readout of the last intent a screen raised (not localized:
/// it never ships).
struct CalendarChromeIntentBadge: View {
    let text: String

    var body: some View {
        if !text.isEmpty {
            Text(verbatim: text)
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(PaperInk.panel, in: Capsule())
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .accessibilityIdentifier("gallery-intent")
        }
    }
}
