// Gallery entry for the Focus screen: the real screen on its mock backend.
//
//   TALLY_GALLERY_FOCUS=prompt   start with no project (the choose prompt)
//
// A gallery-only ⌘Z button stands in for the shell's Undo menu item: it reads
// `focusPickerFiltering` and is disabled while the picker filters, and its
// counter shows whether an undo got through.

@testable import TallyUI
import SwiftUI

enum FocusGallery {
    @MainActor
    static func make() -> AnyView {
        AnyView(FocusGalleryHost())
    }
}

private struct FocusGalleryHost: View {
    @State private var model = FocusModel(backend: MockFocusBackend.sample())
    @State private var lastIntent = ""
    @State private var undoCount = 0

    var body: some View {
        FocusScreen(model: model)
            .padding(.top, PaperInk.titleStrip)
            .background(PaperInk.background)
            .overlay(alignment: .bottomTrailing) {
                if ProcessInfo.processInfo.environment["TALLY_GALLERY_FOCUS_DEBUG"] == "1" {
                VStack(alignment: .trailing, spacing: 0) {
                    CalendarChromeIntentBadge(text: lastIntent)
                    Button {
                        undoCount += 1
                    } label: {
                        Text(verbatim: "gallery undo ⌘Z · fired \(undoCount)")
                            .font(TallyType.sans(11))
                    }
                    .keyboardShortcut("z", modifiers: .command)
                    .disabled(model.snapshot.pickerFiltering)
                    .padding(.horizontal, 10)
                }
                .padding(.bottom, 44)
                }
            }
            .onAppear {
                model.onIntent = { intent in
                    switch intent {
                    case .openDay: lastIntent = "intent: open today's Day"
                    case .openDetails(let id): lastIntent = "intent: open details \(id)"
                    case .leave: lastIntent = "intent: leave to list"
                    }
                }
                let prompt = ProcessInfo.processInfo.environment["TALLY_GALLERY_FOCUS"] == "prompt"
                // The gallery has no shell: the canned strip (TALLY_GALLERY_STRIP) stands in.
                model.nowStrip = .canned(.fromEnvironment)
                model.show(project: prompt ? nil : "P1")
                model.enter()
                // TALLY_GALLERY_FOCUS=cursor starts with the j/k cursor on the second task.
                if ProcessInfo.processInfo.environment["TALLY_GALLERY_FOCUS"] == "cursor" {
                    _ = model.press(.init(key: "j"))
                    _ = model.press(.init(key: "j"))
                }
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
