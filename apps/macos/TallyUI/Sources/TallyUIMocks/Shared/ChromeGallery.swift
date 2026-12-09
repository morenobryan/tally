// Gallery entry for the shared chrome (TALLY_GALLERY=chrome): the Now strip in all
// four states under a real ScreenHeader, the tally gauge at 2/3, 3/3, 4/3 and 5/12
// in both styles, the keycap footer, and the ribbon selection.
// TALLY_GALLERY_CHROME=strips|gauges|footer picks one section (default all).

@testable import TallyUI
import SwiftUI

enum ChromeGallery {
    @MainActor static func make() -> AnyView {
        AnyView(ChromeView(section: ProcessInfo.processInfo.environment["TALLY_GALLERY_CHROME"] ?? ""))
    }
}

private struct ChromeView: View {
    let section: String

    private func show(_ name: String) -> Bool { section.isEmpty || section == name }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                if show("strips") {
                    ForEach(NowStrip.Canned.allCases, id: \.self) { kind in
                        ScreenHeader(title: "Today", side: "Saturday, 5 December", meta: "5 open",
                                     wip: TaskList.Wip(started: 2, cap: 3), onAdjustWip: { _ in })
                            .nowStrip(NowStrip.canned(kind))
                    }
                    ScreenHeader(title: "Day", side: "Saturday, 5 December", wip: TaskList.Wip(started: 2, cap: 3),
                                 onAdjustWip: { _ in })
                }
                if show("gauges") { gauges }
                if show("footer") {
                    KeyFooter(hints: FooterHints.list(selected: TaskList.Row(
                        id: "r", title: "t", titleSpans: [], meta: "", priority: "P2", started: false, snoozedLabel: "")))
                    KeyFooter(hints: FooterHints.triage(hasTask: true, pickerOpen: false))
                    selection
                }
            }
            .padding(.vertical, 12)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(PaperInk.background)
    }

    private var gauges: some View {
        VStack(alignment: .leading, spacing: 14) {
            ForEach([(2, 3), (3, 3), (4, 3), (5, 12)] as [(UInt32, UInt8)], id: \.0) { started, cap in
                HStack(spacing: 48) {
                    TallyGauge(started: started, cap: cap, style: .strip, adjust: { _ in })
                    TallyGauge(started: started, cap: cap, style: .compact, adjust: { _ in })
                }
            }
        }
        .padding(.horizontal, PaperInk.gutter)
    }

    private var selection: some View {
        VStack(spacing: 4) {
            Text(verbatim: "Selected row").padding(12).frame(maxWidth: .infinity, alignment: .leading)
                .ribbonSelection(true)
            Text(verbatim: "Plain row").padding(12).frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(TallyType.sans(13))
        .foregroundStyle(PaperInk.selectedText)
        .padding(.horizontal, PaperInk.gutter)
    }
}
