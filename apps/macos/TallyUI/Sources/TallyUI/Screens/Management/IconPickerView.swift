// The icon picker (management.rs `icon_picker_modal`) and the archive
// confirmation (`confirm_modal`). Keys reach them through ManagementModal's
// key handler, which routes to ManagementModel.handle(_:).

import SwiftUI

struct ManagementIconPickerView: View {
    @ObservedObject var model: ManagementModel

    var body: some View {
        let picker = model.snapshot.iconPicker
        let results = model.iconResults
        let selected = model.selectedIconIndex(in: results)
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                ManagementTitle(L("Choose an icon"))
                Spacer()
                Text(LF("{} icons", String(model.catalog.count)))
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
            }
            HStack(spacing: 8) {
                searchBox(query: picker?.query ?? "")
                Button(L("No icon")) { model.assignIcon(nil) }.buttonStyle(ManagementQuietButtonStyle())
            }
            chips(active: picker?.category)
            grid(results: results, selected: selected)
            HStack {
                Text(L("type to filter · arrows move · ↵ assign · esc close"))
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.faint)
                Spacer()
                Button(L("Close")) { model.perform { $0.closeIconPicker() } }.buttonStyle(ManagementQuietButtonStyle())
            }
        }
        .managementCard(width: 620, gap: 12)
    }

    /// Not a text field: typing anywhere in the picker filters (the modal's key
    /// handler appends), and arrows move the grid rather than a caret.
    private func searchBox(query: String) -> some View {
        Text(query.isEmpty ? L("Search icons…") : query + "▌")
            .font(TallyType.sans(13))
            .foregroundStyle(query.isEmpty ? PaperInk.faint : PaperInk.text)
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(PaperInk.accent, lineWidth: 1))
    }

    private func chips(active: String?) -> some View {
        ManagementFlowLayout(spacing: 4) {
            IconChip(title: L("All"), active: active == nil) {
                model.perform { $0.setIconCategory(nil) }
            }
            ForEach(model.iconChips, id: \.self) { category in
                IconChip(title: managementIconCategoryCaption(category), active: active == category) {
                    model.perform { $0.setIconCategory(category) }
                }
            }
        }
    }

    private func grid(results: [ManagementIconEntry], selected: Int?) -> some View {
        let columns = Array(repeating: GridItem(.fixed(34), spacing: 2), count: ManagementModel.iconColumns)
        return ScrollViewReader { proxy in
            ScrollView {
                if results.isEmpty {
                    Text(L("No icons match."))
                        .font(TallyType.sans(12))
                        .foregroundStyle(PaperInk.muted)
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 2) {
                        ForEach(results.indices, id: \.self) { index in
                            let icon = results[index]
                            IconCell(icon: icon, selected: index == selected) { model.assignIcon(icon.slug) }
                        }
                    }
                }
            }
            .frame(maxHeight: 380)
            .fixedSize(horizontal: false, vertical: results.count <= ManagementModel.iconColumns * 10)
            .onChange(of: selected) { _, index in
                if let index { proxy.scrollTo(index) }
            }
        }
    }
}

private struct IconCell: View {
    let icon: ManagementIconEntry
    let selected: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5)
        Button(action: action) {
            TallyIcon(icon.slug, size: 18, color: PaperInk.text)
                .frame(width: 34, height: 34)
                .background(selected ? PaperInk.selected : (hovering ? PaperInk.hover : .clear), in: shape)
                .overlay(shape.strokeBorder(selected ? PaperInk.accent : PaperInk.border, lineWidth: 1))
                .contentShape(shape)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(icon.name)
        .accessibilityLabel(icon.name)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

private struct IconChip: View {
    let title: String
    let active: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(TallyType.sans(10))
                .foregroundStyle(active ? PaperInk.text : PaperInk.muted)
                .padding(.horizontal, 7)
                .padding(.vertical, 2)
                .background(active ? PaperInk.selected : (hovering ? PaperInk.hover : .clear), in: Capsule())
                .overlay(Capsule().strokeBorder(active ? PaperInk.accent : PaperInk.border, lineWidth: 1))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

/// Wraps children onto new lines (`flex_wrap`).
struct ManagementFlowLayout: Layout {
    var spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        let rows = arrange(subviews, width: width)
        let height = rows.last.map { $0.y + $0.height } ?? 0
        let used = rows.map(\.width).max() ?? 0
        return CGSize(width: proposal.width ?? used, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for row in arrange(subviews, width: bounds.width) {
            var x = bounds.minX
            for index in row.items {
                let size = subviews[index].sizeThatFits(.unspecified)
                subviews[index].place(at: CGPoint(x: x, y: bounds.minY + row.y + (row.height - size.height) / 2), proposal: .unspecified)
                x += size.width + spacing
            }
        }
    }

    private struct Row { var items: [Int] = []; var y: CGFloat = 0; var width: CGFloat = 0; var height: CGFloat = 0 }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> [Row] {
        var rows: [Row] = [Row()]
        for (index, subview) in subviews.enumerated() {
            let size = subview.sizeThatFits(.unspecified)
            var row = rows[rows.count - 1]
            let next = row.items.isEmpty ? size.width : row.width + spacing + size.width
            if next > width, !row.items.isEmpty {
                let y = row.y + row.height + spacing
                rows.append(Row(items: [index], y: y, width: size.width, height: size.height))
                continue
            }
            row.items.append(index)
            row.width = next
            row.height = max(row.height, size.height)
            rows[rows.count - 1] = row
        }
        return rows
    }
}

struct ManagementArchiveConfirmView: View {
    @ObservedObject var model: ManagementModel
    let confirm: ManagementArchiveConfirm
    let error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            ManagementTitle(LF("Archive {}?", confirm.name ?? L("this project")))
            Text(L("Its tasks stay visible under All. You cannot unarchive it."))
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.muted)
                .fixedSize(horizontal: false, vertical: true)
            // Not in the original Rust view (it showed refusals in the list notice): without it
            // a refused archive would be invisible behind this card.
            if let error { ManagementErrorBanner(message: error) }
            HStack(spacing: 8) {
                Spacer()
                Button(L("Cancel")) { model.cancel() }.buttonStyle(ManagementQuietButtonStyle())
                Button(L("Archive")) { model.submit() }.buttonStyle(ManagementPrimaryButtonStyle())
            }
        }
        .managementCard(width: 440)
    }
}

/// The project menu's colour row (task_list.rs `colour_row`): the palette
/// swatches, the current one ringed in text colour, then "none". The project
/// menu itself belongs to the List/Shell screen; it embeds this row.
public struct ManagementProjectColourRow: View {
    let current: String?
    let choose: (String?) -> Void

    public init(current: String?, choose: @escaping (String?) -> Void) {
        self.current = current
        self.choose = choose
    }

    public var body: some View {
        HStack(spacing: 4) {
            ForEach(ManagementPalette.projectColours, id: \.self) { hex in
                Swatch(hex: hex, selected: current?.uppercased() == hex) { choose(hex) }
            }
            NoneChip { choose(nil) }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
    }

    private struct Swatch: View {
        let hex: String
        let selected: Bool
        let action: () -> Void
        @State private var hovering = false

        var body: some View {
            Button(action: action) {
                Circle()
                    .fill(Color(hexString: hex) ?? PaperInk.accent)
                    .overlay(Circle().strokeBorder(selected ? PaperInk.text : PaperInk.surface, lineWidth: 1))
                    .frame(width: 16, height: 16)
                    .opacity(hovering ? 0.85 : 1)
                    .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .onHover { hovering = $0 }
            .help(hex)
            .accessibilityLabel(hex)
            .accessibilityAddTraits(selected ? .isSelected : [])
        }
    }

    private struct NoneChip: View {
        let action: () -> Void
        @State private var hovering = false

        var body: some View {
            Button(action: action) {
                Text(L("none"))
                    .font(TallyType.sans(9.5))
                    .foregroundStyle(PaperInk.faint)
                    .padding(.horizontal, 4)
                    .padding(.vertical, 1)
                    .background(hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 4))
            }
            .buttonStyle(.plain)
            .onHover { hovering = $0 }
        }
    }
}
