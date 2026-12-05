// The sidebar, ported from the original Rust sidebar: the wordmark in
// the 36 pt title strip beside the traffic lights, the Day row, the fixed
// views, a hairline, folders and projects, then the management actions.
// Project and Inbox rows accept dragged tasks.

import SwiftUI

/// Height of every sidebar row (`ROW_HEIGHT`).
private let rowHeight: CGFloat = 30
/// Extra indent per tree level (`INDENT`).
private let indent: CGFloat = 14
/// Opacity of everything that is not a drop target while a task drags.
private let dragFade: Double = 0.35

struct SidebarView: View {
    let model: ShellModel
    let width: CGFloat
    /// True while a task drags anywhere in the window.
    let dragging: Bool
    /// Reports whether any row is the current drop target.
    let onTargetChange: (Bool) -> Void
    let projectMenu: ((String) -> AnyView)?
    let folderMenu: ((String) -> AnyView)?

    var body: some View {
        let snapshot = model.snapshot
        let items = snapshot.sidebar
        let fixed = items.prefix(while: { $0.kind.isFixed }).count
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) {
                wordmark
                DayRow(active: snapshot.mode == .day) { model.backend.showMode(.day) }
                    .opacity(dragging ? dragFade : 1)
                ForEach(Array(items.enumerated()), id: \.offset) { index, item in
                    if index == fixed {
                        Rectangle()
                            .fill(PaperInk.border)
                            .frame(height: 1)
                            .padding(.horizontal, 16)
                            .padding(.top, 8)
                            .padding(.bottom, 10)
                            .opacity(dragging ? dragFade : 1)
                    }
                    if item.kind == .heading {
                        SidebarHeading(label: item.label).opacity(dragging ? dragFade : 1)
                    } else {
                        SidebarRow(
                            item: item,
                            active: Self.isActive(item.kind, snapshot: snapshot),
                            dragging: dragging,
                            choose: { model.backend.chooseSidebar(item.kind) },
                            drop: { taskID, target in
                                model.backend.dropTask(taskID, on: target)
                                model.endTaskDrag()
                            },
                            onTargetChange: onTargetChange,
                            projectMenu: projectMenu,
                            folderMenu: folderMenu
                        )
                    }
                }
                actions.opacity(dragging ? dragFade : 1)
            }
            .padding(.bottom, 12)
        }
        .frame(width: width)
        .frame(maxHeight: .infinity)
        .background {
            ZStack {
                PaperInk.panel
                // `theme.panel.blend(rgba(0x00_00_00_66))` while dragging.
                if dragging { Color.black.opacity(0.4) }
            }
        }
        .overlay(alignment: .trailing) {
            Rectangle().fill(PaperInk.border).frame(width: 1)
        }
        // `sidebar_shadow`: a soft shadow to the right and a fine highlight on the left.
        .shadow(color: TallyShadow.sidebar, radius: 2.5, x: 2, y: 0)
        .overlay(alignment: .leading) {
            Rectangle().fill(TallyShadow.sidebarHighlight).frame(width: 1)
        }
    }

    /// The row is active in List mode when its filter is the list's, and the
    /// Waiting row is active on the Waiting screen.
    static func isActive(_ kind: SidebarKind, snapshot: ShellSnapshot) -> Bool {
        (snapshot.mode == .list && kind.filter == snapshot.viewFilter)
            || (snapshot.mode == .waiting && kind == .waiting)
    }

    private var wordmark: some View {
        // Not translated: the product name.
        Text(verbatim: "Tally")
            .font(TallyType.serif(14, weight: .semibold))
            .foregroundStyle(PaperInk.text)
            .frame(height: 12)
            .padding(.leading, 88)
            .padding(.top, 18)
            .frame(maxWidth: .infinity, minHeight: PaperInk.titleStrip, maxHeight: PaperInk.titleStrip, alignment: .topLeading)
            .opacity(dragging ? dragFade : 1)
            .accessibilityHidden(true)
    }

    private var actions: some View {
        HStack(spacing: 2) {
            SidebarAction(label: L("+ Project")) { model.backend.openManagement(.projects) }
            SidebarAction(label: L("+ Folder")) { model.backend.openManagement(.folders) }
            Spacer(minLength: 0)
            // People opens management; it is a destination, not a create action.
            SidebarAction(label: L("People"), icon: "tabler:users") { model.backend.openManagement(.people) }
        }
        .padding(.horizontal, 8)
        .padding(.top, 14)
    }
}

// MARK: - Rows

/// The rounded, inset wash every row shares: selected when active, hover and
/// pressed otherwise.
private struct RowWash: ButtonStyle {
    let active: Bool
    var dropBackground: Color?
    var dropBorder: Color?
    @State private var hovered = false

    func makeBody(configuration: Configuration) -> some View {
        let fill: Color = if active {
            PaperInk.selected
        } else if let dropBackground {
            dropBackground
        } else if configuration.isPressed {
            PaperInk.pressed
        } else if hovered {
            PaperInk.hover
        } else {
            .clear
        }
        configuration.label
            .frame(height: rowHeight)
            .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(fill))
            .overlay {
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(dropBorder ?? .clear, lineWidth: 1)
            }
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .padding(.horizontal, PaperInk.rowInset)
    }
}

/// The 2×14 accent bar at a row's leading edge.
private struct ActiveBar: View {
    let active: Bool
    var body: some View {
        Capsule().fill(active ? PaperInk.accent : .clear).frame(width: 2, height: 14)
    }
}

private struct DayRow: View {
    let active: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                HStack(spacing: 7) {
                    ActiveBar(active: active)
                    TallyIcon("tabler:calendar", size: 14, color: active ? PaperInk.selectedText : PaperInk.muted)
                    Text(L("Day"))
                        .font(TallyType.sans(12.5, weight: active ? .medium : .regular))
                        .foregroundStyle(active ? PaperInk.selectedText : PaperInk.text)
                }
                Spacer(minLength: 0)
            }
            .padding(.leading, 8)
            .padding(.trailing, 10)
        }
        .buttonStyle(RowWash(active: active))
        .help(L("Day") + "  ⌘2")
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

private struct SidebarHeading: View {
    let label: String

    var body: some View {
        Text(label.uppercased())
            .font(TallyType.sans(9.5, weight: .semibold))
            .foregroundStyle(PaperInk.muted)
            .padding(.horizontal, 18)
            .padding(.top, 18)
            .padding(.bottom, 5)
            .accessibilityAddTraits(.isHeader)
    }
}

private struct SidebarRow: View {
    let item: SidebarItem
    let active: Bool
    let dragging: Bool
    let choose: () -> Void
    let drop: (String, DropTarget) -> Void
    let onTargetChange: (Bool) -> Void
    let projectMenu: ((String) -> AnyView)?
    let folderMenu: ((String) -> AnyView)?

    @State private var targeted = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let target = item.kind.dropTarget
        let button = Button(action: choose) { content }
            .buttonStyle(RowWash(
                active: active || (dragging && targeted),
                dropBackground: dragging && target != nil ? (active ? PaperInk.selected : PaperInk.panel) : nil,
                dropBorder: dragging && target != nil ? (targeted ? PaperInk.accent : PaperInk.border) : nil
            ))
            .opacity(dragging && target == nil ? dragFade : 1)
            .accessibilityAddTraits(active ? .isSelected : [])
        if let target {
            withMenu(button.dropDestination(for: TaskDragItem.self) { items, _ in
                guard let first = items.first else { return false }
                drop(first.taskID, target)
                return true
            } isTargeted: { now in
                targeted = now
                onTargetChange(now)
            })
        } else {
            withMenu(button)
        }
    }

    @ViewBuilder
    private func withMenu(_ view: some View) -> some View {
        if case let .project(id) = item.kind, let projectMenu {
            view.contextMenu { projectMenu(id) }
        } else if case let .folder(id) = item.kind, let folderMenu {
            view.contextMenu { folderMenu(id) }
        } else {
            view
        }
    }

    private var isFolder: Bool { if case .folder = item.kind { true } else { false } }

    private var content: some View {
        let glyph = active ? PaperInk.selectedText : PaperInk.muted
        let colour = Color(hexString: item.color)
        return HStack(spacing: 8) {
            HStack(spacing: 7) {
                ActiveBar(active: active)
                if isFolder {
                    // A Tabler chevron that turns down when the folder opens.
                    TallyIcon("tabler:chevron-right", size: 13, color: glyph)
                        .rotationEffect(.degrees(item.collapsed ? 0 : 90))
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: item.collapsed)
                }
                if let icon = item.icon {
                    TallyIcon(icon, size: 14, color: colour ?? glyph)
                } else if let colour {
                    Circle().fill(colour).frame(width: 6, height: 6)
                }
                Text(item.label)
                    // One size for every row. Projects stay in the regular weight,
                    // like folders (user request, fa10826; GPUI had them
                    // semibold); the active row goes medium so the eye lands on it.
                    .font(TallyType.sans(12.5, weight: active ? .medium : .regular))
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.text)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Spacer(minLength: 0)
            HStack(spacing: 6) {
                if item.due > 0 {
                    Text(LF("{} due", String(item.due)))
                        .font(TallyType.sans(10))
                        .foregroundStyle(PaperInk.danger)
                }
                Text(verbatim: String(item.count))
                    .font(TallyType.sans(10.5))
                    .monospacedDigit()
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.muted)
            }
            .fixedSize()
        }
        .padding(.leading, 8 + CGFloat(item.depth) * indent)
        .padding(.trailing, 10)
        .accessibilityElement(children: .combine)
    }
}

private struct SidebarAction: View {
    let label: String
    var icon: String?
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let colour = hovered ? PaperInk.text : PaperInk.muted
        Button(action: action) {
            HStack(spacing: 4) {
                if let icon { TallyIcon(icon, size: 12, color: colour) }
                Text(label)
                    .font(TallyType.sans(10.5))
                    .foregroundStyle(colour)
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        .buttonStyle(ActionWash(hovered: hovered))
        .onHover { hovered = $0 }
    }

    private struct ActionWash: ButtonStyle {
        let hovered: Bool
        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .padding(.horizontal, 6)
                .padding(.vertical, 3)
                .background(
                    RoundedRectangle(cornerRadius: 4, style: .continuous)
                        .fill(configuration.isPressed ? PaperInk.pressed : hovered ? PaperInk.hover : .clear)
                )
                .contentShape(Rectangle())
        }
    }
}
