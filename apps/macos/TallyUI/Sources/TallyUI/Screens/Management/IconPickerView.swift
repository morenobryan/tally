// The icon picker (management.rs `icon_picker_modal`) and the archive
// confirmation (`confirm_modal`). Keys reach them through ManagementModal's
// key handler, which routes to ManagementModel.handle(_:).

import SwiftUI

struct ManagementIconPickerView: View {
    @ObservedObject var model: ManagementModel
    /// The modal's focus, so the search field takes it on open.
    var focus: FocusState<ManagementModal.Focus?>.Binding

    /// Filter chips are 11 pt, the type floor.
    static let chipFontSize: CGFloat = 11

    /// The footer: the shared picker vocabulary (`↵`, `esc cancel`), plus the
    /// "No icon" cell that `←` reaches from the first result.
    static var footerText: String { L("type to filter · arrows move · ← no icon · ↵ assign · esc cancel") }

    var body: some View {
        let picker = model.snapshot.iconPicker
        let results = model.iconResults
        let selected = model.selectedIconIndex(in: results)
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                ManagementTitle(model.iconPickerTitle)
                Spacer()
                // The count says something only while the grid is filtered.
                if model.showsIconCount {
                    Text(model.iconCountLabel)
                        .font(TallyType.meta)
                        .foregroundStyle(PaperInk.muted)
                }
            }
            searchField(query: picker?.query ?? "")
            chips(active: picker?.category)
            if model.showsSuggested { suggestedRow() }
            grid(results: results, selected: selected)
            HStack {
                Text(Self.footerText)
                    .font(TallyType.sans(11))
                    .foregroundStyle(PaperInk.muted)
                Spacer()
                Button(L("Close")) { model.perform { $0.closeIconPicker() } }.buttonStyle(ManagementQuietButtonStyle())
            }
        }
        .managementCard(width: ManagementStyle.pickerWidth, gap: 12)
    }

    /// A real text field, focused on open. Text and backspace edit it; arrows
    /// move the grid rather than a caret, return assigns and escape closes.
    private func searchField(query: String) -> some View {
        TextField(
            "",
            text: Binding(get: { model.snapshot.iconPicker?.query ?? "" }, set: { model.setIconQuery($0) }),
            prompt: Text(L("Search icons…")).foregroundStyle(PaperInk.muted)
        )
        .textFieldStyle(.plain)
        .font(TallyType.sans(13))
        .foregroundStyle(PaperInk.text)
        .tint(PaperInk.accent)
        .focused(focus, equals: .search)
        .onKeyPress(phases: [.down, .repeat]) { press in
            guard let key = ManagementKeyInput(press), model.pickerFieldHandles(key) else { return .ignored }
            return model.handle(key) ? .handled : .ignored
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(PaperInk.accent, lineWidth: 1))
    }

    private func chips(active: String?) -> some View {
        ManagementFlowLayout(spacing: 4) {
            IconChip(title: L("All"), active: active == nil) {
                model.setIconCategory(nil)
            }
            ForEach(model.iconChips, id: \.self) { category in
                IconChip(title: managementIconCategoryCaption(category), active: active == category) {
                    model.setIconCategory(category)
                }
            }
        }
    }

    /// The current icon and the six starters, before anything is typed.
    private func suggestedRow() -> some View {
        HStack(spacing: 12) {
            HStack(spacing: 6) {
                Text(L("Current").uppercased()).font(TallyType.label).foregroundStyle(PaperInk.muted)
                if let current = model.currentIcon {
                    IconCell(slug: current, name: current, selected: false, current: true) { model.assignIcon(current) }
                } else {
                    Text(L("No icon")).font(TallyType.sans(11)).foregroundStyle(PaperInk.muted)
                }
            }
            Rectangle().fill(PaperInk.border).frame(width: 1, height: 20)
            HStack(spacing: 2) {
                Text(L("Suggested").uppercased()).font(TallyType.label).foregroundStyle(PaperInk.muted)
                    .padding(.trailing, 4)
                ForEach(ManagementModel.suggestedIcons, id: \.self) { slug in
                    IconCell(slug: slug, name: slug.replacingOccurrences(of: "tabler:", with: ""), selected: false,
                             current: slug == model.currentIcon) { model.assignIcon(slug) }
                }
            }
            Spacer(minLength: 0)
        }
    }

    private func grid(results: [ManagementIconEntry], selected: Int?) -> some View {
        let columns = Array(repeating: GridItem(.fixed(34), spacing: 2), count: ManagementModel.iconColumns)
        let current = model.currentIcon
        return ScrollViewReader { proxy in
            ScrollView {
                LazyVGrid(columns: columns, alignment: .leading, spacing: 2) {
                    NoIconCell(selected: model.noIconSelected, current: current == nil) { model.assignIcon(nil) }
                    ForEach(results.indices, id: \.self) { index in
                        let icon = results[index]
                        IconCell(slug: icon.slug, name: icon.name, selected: index == selected, current: icon.slug == current) {
                            model.assignIcon(icon.slug)
                        }
                        .id(index)
                    }
                }
                if results.isEmpty {
                    Text(L("No icons match."))
                        .font(TallyType.sans(12))
                        .foregroundStyle(PaperInk.muted)
                        .padding(12)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .frame(maxHeight: 380)
            .fixedSize(horizontal: false, vertical: results.count < ManagementModel.iconColumns * 10)
            .onChange(of: selected) { _, index in
                if let index { proxy.scrollTo(index) }
            }
        }
    }
}

/// The grid's first cell: clears the icon.
private struct NoIconCell: View {
    let selected: Bool
    let current: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5)
        Button(action: action) {
            Text(verbatim: "∅")
                .font(TallyType.sans(13))
                .foregroundStyle(PaperInk.muted)
                .frame(width: 34, height: 34)
                .background(selected ? PaperInk.selected : (hovering ? PaperInk.hover : .clear), in: shape)
                .overlay(shape.strokeBorder(selected ? PaperInk.accent : PaperInk.border,
                                            style: StrokeStyle(lineWidth: 1, dash: selected ? [] : [3, 2])))
                .overlay(alignment: .topTrailing) { if current { CurrentDot() } }
                .contentShape(shape)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(L("No icon"))
        .accessibilityLabel(L("No icon"))
        .accessibilityValue(current ? L("Current") : "")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The accent dot that marks the icon the target has now.
private struct CurrentDot: View {
    var body: some View {
        Circle().fill(PaperInk.accent).frame(width: 7, height: 7).padding(3).accessibilityHidden(true)
    }
}

private struct IconCell: View {
    let slug: String
    let name: String
    let selected: Bool
    var current = false
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5)
        Button(action: action) {
            TallyIcon(slug, size: 18, color: PaperInk.text)
                .frame(width: 34, height: 34)
                .background(selected ? PaperInk.selected : (hovering ? PaperInk.hover : .clear), in: shape)
                .overlay(shape.strokeBorder(selected ? PaperInk.accent : PaperInk.border, lineWidth: 1))
                .overlay(alignment: .topTrailing) { if current { CurrentDot() } }
                .contentShape(shape)
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .help(current ? "\(name) · \(L("Current"))" : name)
        .accessibilityLabel(name)
        .accessibilityValue(current ? L("Current") : "")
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
                .font(TallyType.sans(ManagementIconPickerView.chipFontSize))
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
        DestructiveConfirm(
            title: LF("Archive {}?", confirm.name ?? L("this project")),
            consequence: confirm.consequence + " " + ManagementArchiveConfirm.undoHint,
            confirmLabel: L("Archive"),
            hint: ManagementArchiveConfirm.hint,
            error: error,
            onCancel: { model.cancel() },
            onConfirm: { model.confirmArchive() }
        )
        .managementCard(width: ManagementStyle.confirmWidth)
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
                Swatch(hex: hex, selected: ManagementPalette.isCurrent(stored: current, swatch: hex)) { choose(hex) }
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
            .help(ManagementPalette.name(forHex: hex))
            .accessibilityLabel(ManagementPalette.name(forHex: hex))
            .accessibilityAddTraits(selected ? .isSelected : [])
        }
    }

    private struct NoneChip: View {
        let action: () -> Void
        @State private var hovering = false

        var body: some View {
            Button(action: action) {
                Text(L("none"))
                    .font(TallyType.caption)
                    .foregroundStyle(PaperInk.muted)
                    .padding(.horizontal, 4)
                    .padding(.vertical, 1)
                    .background(hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 4))
            }
            .buttonStyle(.plain)
            .onHover { hovering = $0 }
        }
    }
}
