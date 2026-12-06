// The one screen header: the serif title with quiet side text, and meta, the
// WIP status and any accessory on the right. No eyebrow: the title says where
// you are. List, Day, Focus, Triage and Waiting all use it.

import SwiftUI

struct ScreenHeader<Title: View, Accessory: View>: View {
    /// The title as text, when it is a plain title (the project title is a view).
    var titleText: String?
    let side: String?
    let meta: String?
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
        [titleText, side, meta, wip.map(WipStatus.text)].compactMap { $0 }.filter { !$0.isEmpty }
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
                if let meta, !meta.isEmpty {
                    Text(meta)
                        .font(TallyType.meta)
                        .foregroundStyle(PaperInk.muted)
                        .fixedSize()
                }
                if let wip {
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

    /// "2 of 3 in progress".
    static func text(_ wip: TaskList.Wip) -> String {
        LF("{} of {} in progress", String(wip.started), String(wip.cap))
    }

    /// At or over the cap: drawn in the danger colour.
    static func isFull(_ wip: TaskList.Wip) -> Bool { wip.started >= UInt32(wip.cap) }

    var body: some View {
        let status = Self.text(wip)
        let label = Text(status)
            .font(TallyType.sans(12))
            .foregroundStyle(Self.isFull(wip) ? PaperInk.danger : PaperInk.muted)
            .monospacedDigit()
            .lineLimit(1)
        if let adjust {
            label
                .help(L("Right-click to change the limit"))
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
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(status)
        }
    }
}
