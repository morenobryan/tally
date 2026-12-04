// The sidebar, ported from crates/tally-app/src/ui/sidebar.rs: the wordmark
// in the title strip, the fixed views, a hairline, then folders and projects.

import SwiftUI

struct SidebarView: View {
    let model: ListModel

    var body: some View {
        let items = model.sidebar
        let active = model.activeSidebarID
        let fixedCount = items.prefix(while: { $0.kind.isFixed }).count
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) {
                // The wordmark sits beside the traffic lights.
                Text("Tally")
                    .font(TallyType.serif(14, weight: .semibold))
                    .foregroundStyle(PaperInk.text)
                    .frame(height: 12)
                    .padding(.leading, 88)
                    .padding(.top, 14)
                    .frame(height: PaperInk.titleStrip, alignment: .top)
                ForEach(Array(items.enumerated()), id: \.element.id) { index, item in
                    if index == fixedCount && fixedCount > 0 {
                        Rectangle()
                            .fill(PaperInk.border)
                            .frame(height: 1)
                            .padding(.horizontal, 16)
                            .padding(.top, 8)
                            .padding(.bottom, 10)
                    }
                    if case .heading = item.kind {
                        SidebarHeading(label: item.label)
                    } else {
                        SidebarRow(item: item, active: item.id == active) {
                            model.chooseSidebar(id: item.id)
                        }
                    }
                }
            }
            .padding(.bottom, 12)
        }
        .frame(width: PaperInk.sidebarWidth)
        .frame(maxHeight: .infinity)
        .background(PaperInk.panel)
        .overlay(alignment: .trailing) {
            Rectangle().fill(PaperInk.border).frame(width: 1)
        }
        // `sidebar_shadow`: lifts the sidebar off the work area.
        .shadow(color: TallyShadow.sidebar, radius: 2.5, x: 2, y: 0)
        .overlay(alignment: .leading) {
            Rectangle().fill(TallyShadow.sidebarHighlight).frame(width: 1).offset(x: -1)
        }
    }
}

extension SidebarKindModel {
    var isFixed: Bool {
        switch self {
        case .inbox, .today, .waiting, .all: true
        default: false
        }
    }

    var isProject: Bool {
        if case .project = self { return true }
        return false
    }

    var isFolder: Bool {
        if case .folder = self { return true }
        return false
    }
}

private struct SidebarHeading: View {
    let label: String

    var body: some View {
        Text(label.uppercased())
            .font(TallyType.sans(9.5, weight: .semibold))
            .foregroundStyle(PaperInk.faint)
            .padding(.horizontal, 18)
            .padding(.top, 18)
            .padding(.bottom, 5)
    }
}

private struct SidebarRow: View {
    let item: SidebarItemModel
    let active: Bool
    let action: () -> Void

    @State private var hovered = false
    @State private var pressed = false

    var body: some View {
        HStack(spacing: 8) {
            HStack(spacing: 7) {
                Capsule()
                    .fill(active ? PaperInk.accent : Color.clear)
                    .frame(width: 2, height: 14)
                if item.kind.isFolder {
                    // Folders are always expanded in the spike (no collapse state in the contract).
                    Text("▾")
                        .font(.system(size: 9))
                        .foregroundStyle(PaperInk.faint)
                        .frame(width: 10)
                }
                if let color = Color(hexString: item.color) {
                    Circle().fill(color).frame(width: 6, height: 6)
                }
                Text(item.label)
                    .font(TallyType.sans(item.kind.isProject ? 13.5 : 12.5,
                                         weight: item.kind.isProject ? .semibold : .regular))
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.text)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 0)
            if item.count > 0 {
                Text("\(item.count)")
                    .font(TallyType.sans(10.5))
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.faint)
                    .monospacedDigit()
            }
        }
        .padding(.leading, 8 + CGFloat(item.depth) * 14)
        .padding(.trailing, 10)
        .frame(height: 30)
        .background(
            RoundedRectangle(cornerRadius: 5, style: .continuous)
                .fill(active ? PaperInk.selected : pressed ? PaperInk.pressed : hovered ? PaperInk.hover : .clear)
        )
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .onTapGesture(perform: action)
        .simultaneousGesture(
            DragGesture(minimumDistance: 0)
                .onChanged { _ in pressed = true }
                .onEnded { _ in pressed = false }
        )
        .padding(.horizontal, 8)
    }
}
