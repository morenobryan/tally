// The one screen header: the serif title with quiet side text, and meta, the
// WIP status and any accessory on the right. No eyebrow: the title says where
// you are. List, Day, Focus, Triage and Waiting all use it.

import SwiftUI

/// A clickable piece of the meta line: the List's "· 3 snoozed", which
/// toggles Show Snoozed. `active` marks the toggle as on.
struct MetaLink {
    let text: String
    let active: Bool
    let action: () -> Void
}

struct ScreenHeader<Title: View, Accessory: View>: View {
    /// The title as text, when it is a plain title (the project title is a view).
    var titleText: String?
    let side: String?
    let meta: String?
    /// A clickable tail on the meta line (see `metaLink(_:)`).
    var metaLink: MetaLink?
    let wip: TaskList.Wip?
    /// The Now strip drawn above the title row (see `nowStrip(_:)`). With a strip
    /// the gauge lives in it, so the title row drops its WIP status.
    var nowStrip: NowStrip?
    let onAdjustWip: ((Int8) -> Void)?
    let titleView: Title
    let accessory: Accessory

    init(
        side: String? = nil,
        meta: String? = nil,
        wip: TaskList.Wip? = nil,
        onAdjustWip: ((Int8) -> Void)? = nil,
        @ViewBuilder title: () -> Title,
        @ViewBuilder accessory: () -> Accessory
    ) {
        self.side = side
        self.meta = meta
        self.wip = wip
        self.onAdjustWip = onAdjustWip
        titleView = title()
        self.accessory = accessory()
    }

    /// The texts the header draws, in reading order: title, side, meta, then the
    /// WIP status (or, with a strip, the strip's lines, which carry the gauge).
    var texts: [String] {
        let tail: [String?] = nowStrip.map { [$0.lineOne, $0.lineTwo] } ?? [wip.map(WipStatus.text)]
        return ([titleText, side, meta, metaLink?.text] + tail).compactMap { $0 }.filter { !$0.isEmpty }
    }

    /// Whether a hairline stands between the count and the WIP status, so the
    /// two never read as one run-on line.
    var hasMetaWipSeparator: Bool {
        wip != nil && nowStrip == nil && ((meta?.isEmpty == false) || metaLink != nil)
    }

    /// The same header with a clickable tail on its meta line.
    func metaLink(_ link: MetaLink?) -> Self {
        var copy = self
        copy.metaLink = link
        return copy
    }

    /// The same header with the Now strip above the title row (nil for none).
    func nowStrip(_ strip: NowStrip?) -> Self {
        var copy = self
        copy.nowStrip = strip
        return copy
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let nowStrip {
                NowStripView(strip: nowStrip, adjust: onAdjustWip)
                    .padding(.horizontal, PaperInk.gutter)
                    .padding(.top, 12)
                    .padding(.bottom, 14)
            }
            titleRow
        }
    }

    private var titleRow: some View {
        HStack(alignment: .lastTextBaseline, spacing: 24) {
            HStack(alignment: .lastTextBaseline, spacing: 12) {
                titleView
                if let side, !side.isEmpty {
                    Text(side)
                        .font(TallyType.sans(13))
                        .foregroundStyle(PaperInk.muted)
                        .lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 18) {
                accessory
                if (meta?.isEmpty == false) || metaLink != nil {
                    HStack(spacing: 6) {
                        if let meta, !meta.isEmpty {
                            Text(meta)
                                .font(TallyType.meta)
                                .foregroundStyle(PaperInk.muted)
                                .fixedSize()
                        }
                        if let metaLink { MetaLinkButton(link: metaLink) }
                    }
                }
                if let wip, nowStrip == nil {
                    if hasMetaWipSeparator {
                        Rectangle().fill(PaperInk.border).frame(width: 1, height: 14)
                            .accessibilityHidden(true)
                    }
                    TallyGauge(started: wip.started, cap: wip.cap, style: .compact, adjust: onAdjustWip)
                }
            }
            .fixedSize()
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.top, 4)
        .padding(.bottom, 14)
    }
}

/// A plain screen title.
struct ScreenTitle: View {
    let text: String

    var body: some View {
        Text(text)
            .font(TallyType.screenTitle)
            .foregroundStyle(PaperInk.text)
            .lineLimit(1)
    }
}

extension ScreenHeader where Title == ScreenTitle, Accessory == EmptyView {
    init(title: String, side: String? = nil, meta: String? = nil, wip: TaskList.Wip? = nil,
         onAdjustWip: ((Int8) -> Void)? = nil) {
        self.init(side: side, meta: meta, wip: wip, onAdjustWip: onAdjustWip,
                  title: { ScreenTitle(text: title) }, accessory: { EmptyView() })
        titleText = title
    }
}

extension ScreenHeader where Accessory == EmptyView {
    init(side: String? = nil, meta: String? = nil, wip: TaskList.Wip? = nil,
         onAdjustWip: ((Int8) -> Void)? = nil, @ViewBuilder title: () -> Title) {
        self.init(side: side, meta: meta, wip: wip, onAdjustWip: onAdjustWip,
                  title: title, accessory: { EmptyView() })
    }
}

extension ScreenHeader where Title == ScreenTitle {
    init(title: String, side: String? = nil, meta: String? = nil, wip: TaskList.Wip? = nil,
         onAdjustWip: ((Int8) -> Void)? = nil, @ViewBuilder accessory: () -> Accessory) {
        self.init(side: side, meta: meta, wip: wip, onAdjustWip: onAdjustWip,
                  title: { ScreenTitle(text: title) }, accessory: accessory)
        titleText = title
    }
}

/// The WIP status words: the text the header lists, its emphasis and the
/// tooltip. The gauge (`TallyGauge`) draws it and carries the cap controls.
enum WipStatus {
    /// "2 started · limit 3".
    static func text(_ wip: TaskList.Wip) -> String {
        LF("{} started · limit {}", String(wip.started), String(wip.cap))
    }

    enum Emphasis: Equatable { case muted, neutral, danger }

    /// Muted under the limit, the text colour at it (full is not an error), danger
    /// only above it.
    static func emphasis(_ wip: TaskList.Wip) -> Emphasis {
        wip.started > UInt32(wip.cap) ? .danger : wip.started == UInt32(wip.cap) ? .neutral : .muted
    }

    /// The tooltip that explains the limit.
    static func help(adjustable: Bool) -> String {
        adjustable
            ? L("Tasks you have started count against your limit. Right-click to change the limit.")
            : L("Tasks you have started count against your limit.")
    }

    static func color(_ emphasis: Emphasis) -> Color {
        switch emphasis {
        case .muted: PaperInk.muted
        case .neutral: PaperInk.text
        case .danger: PaperInk.danger
        }
    }
}

/// The meta line's clickable tail: muted text that darkens on hover, with an
/// underline while the toggle it flips is on.
private struct MetaLinkButton: View {
    let link: MetaLink
    @State private var hovered = false

    var body: some View {
        Button(action: link.action) {
            // The leading "· " is drawn apart, so the gap after the count and the
            // gap before the number are the same width.
            HStack(spacing: 6) {
                if link.text.hasPrefix("· ") { Text(verbatim: "·") }
                Text(link.text.hasPrefix("· ") ? String(link.text.dropFirst(2)) : link.text)
                    .underline(link.active)
            }
            .font(TallyType.meta)
            .foregroundStyle(hovered || link.active ? PaperInk.text : PaperInk.muted)
            .fixedSize()
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(L("Show or hide snoozed tasks (⇧⌘S)"))
        .accessibilityLabel(link.text)
        .accessibilityValue(link.active ? L("shown") : L("hidden"))
        .accessibilityHint(L("Shows or hides snoozed tasks"))
    }
}
