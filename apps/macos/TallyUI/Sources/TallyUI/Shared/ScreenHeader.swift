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

    /// The texts the header draws, in reading order: title, side, meta, WIP.
    var texts: [String] {
        [titleText, side, meta, metaLink?.text, wip.map(WipStatus.text)].compactMap { $0 }.filter { !$0.isEmpty }
    }

    /// Whether a hairline stands between the count and the WIP status, so the
    /// two never read as one run-on line.
    var hasMetaWipSeparator: Bool {
        wip != nil && ((meta?.isEmpty == false) || metaLink != nil)
    }

    /// The same header with a clickable tail on its meta line.
    func metaLink(_ link: MetaLink?) -> Self {
        var copy = self
        copy.metaLink = link
        return copy
    }

    var body: some View {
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
                if let wip {
                    if hasMetaWipSeparator {
                        Rectangle().fill(PaperInk.border).frame(width: 1, height: 14)
                            .accessibilityHidden(true)
                    }
                    WipStatus(wip: wip, adjust: onAdjustWip)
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

/// The WIP status text: `started of cap in progress`. Where the screen can
/// change the cap (`adjust`), VoiceOver gets raise/lower actions and a
/// right-click menu offers the same.
struct WipStatus: View {
    let wip: TaskList.Wip
    let adjust: ((Int8) -> Void)?

    init(wip: TaskList.Wip, adjust: ((Int8) -> Void)? = nil) {
        self.wip = wip
        self.adjust = adjust
    }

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

    var body: some View {
        let status = Self.text(wip)
        let label = Text(status)
            .font(TallyType.sans(12))
            .foregroundStyle(Self.color(Self.emphasis(wip)))
            .monospacedDigit()
            .lineLimit(1)
        if let adjust {
            label
                .help(Self.help(adjustable: true))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(status)
                .accessibilityAction(named: L("Raise the WIP cap")) { adjust(1) }
                .accessibilityAction(named: L("Lower the WIP cap")) { adjust(-1) }
                .contextMenu {
                    Button(L("Raise the WIP cap")) { adjust(1) }
                    Button(L("Lower the WIP cap")) { adjust(-1) }
                }
        } else {
            label
                .help(Self.help(adjustable: false))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(status)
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
