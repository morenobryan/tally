// Gallery entry for the task ring: P1 to P4 side by side, each plain, started
// and snoozed (TALLY_GALLERY=rings).

@testable import TallyUI
import SwiftUI

enum RingsGallery {
    @MainActor static func make() -> AnyView {
        AnyView(RingsView())
    }
}

private struct RingsView: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            ForEach([("plain", false, false), ("started", true, false), ("snoozed", false, true)], id: \.0) { row in
                HStack(spacing: 28) {
                    Text(row.0).font(TallyType.sans(12)).foregroundStyle(PaperInk.muted).frame(width: 64, alignment: .leading)
                    ForEach(1...4, id: \.self) { level in
                        VStack(spacing: 6) {
                            TaskRing(priority: level, started: row.1, snoozed: row.2)
                                .scaleEffect(3)
                                .frame(width: 72, height: 72)
                            Text(verbatim: "P\(level)").font(TallyType.sans(11)).foregroundStyle(PaperInk.muted)
                        }
                    }
                    HStack(spacing: 14) {
                        ForEach(1...4, id: \.self) { level in
                            TaskRing(priority: level, started: row.1, snoozed: row.2)
                        }
                    }
                }
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(PaperInk.surface)
    }
}
