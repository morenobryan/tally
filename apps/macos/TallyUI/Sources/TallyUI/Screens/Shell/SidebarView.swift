// The sidebar, ported from the original Rust sidebar: the wordmark in
// the 36 pt title strip beside the traffic lights, the fixed rows (Today,
// Inbox, All, Day, Focus, Waiting, each with its ⌘ digit), a hairline, one
// "Projects" heading with the sort toggle, folders and projects, then the
// management actions. Project and Inbox rows accept dragged tasks.

import SwiftUI

/// Height of every sidebar row (`ROW_HEIGHT`).
private let rowHeight: CGFloat = 30
/// Extra indent per tree level (`INDENT`).
private let indent: CGFloat = 14
/// The fixed slot every row's glyph (icon, colour dot or nothing) sits in.
private let glyphSlot: CGFloat = 14
/// Room for "⌘1" at 11 pt, right-aligned at the end of a fixed row.
private let digitSlot: CGFloat = 24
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

    /// The project being dragged to a new place, and where the pointer is.
    @State private var projectDrag: ProjectDrag?
    /// Where each project and folder row sits, for finding the drop target.
    @State private var rowFrames: [SidebarKind: CGRect] = [:]

    /// The coordinate space the project drag and the row frames share.
    static let treeSpace = "sidebar-tree"

    struct ProjectDrag: Equatable {
        var id: String
        var label: String
        var location: CGPoint
    }

    /// The row and edge a project dragged to `point` would land on, or nil
    /// where it can't land (outside the tree, or a no-op).
    func projectTarget(at point: CGPoint, dragged: String, items: [SidebarItem]) -> (kind: SidebarKind, edge: ProjectDropEdge)? {
        guard let (kind, frame) = rowFrames.first(where: { $0.value.contains(point) }) else { return nil }
        let isFolder = if case .folder = kind { true } else { false }
        let edge = ProjectDropEdge.at(y: point.y - frame.minY, height: frame.height, folder: isFolder)
        guard Self.projectPlacement(dragged: dragged, onto: kind, edge: edge, items: items) != nil else { return nil }
        return (kind, edge)
    }

    var body: some View {
        let snapshot = model.snapshot
        let items = snapshot.sidebar
        let fixed = items.prefix(while: { $0.kind.isFixed }).count
        ScrollView(.vertical, showsIndicators: false) {
            VStack(alignment: .leading, spacing: 0) {
                wordmark
                ForEach(Self.fixedRows(items), id: \.entry) { row in
                    fixedRow(row, snapshot: snapshot)
                }
                ForEach(Array(items.enumerated().dropFirst(fixed)), id: \.offset) { index, item in
                    if index == fixed {
                        Rectangle()
                            .fill(PaperInk.border)
                            .frame(height: 1)
                            .padding(.horizontal, 16)
                            .padding(.top, 8)
                            .padding(.bottom, 2)
                            .opacity(dragging ? dragFade : 1)
                    }
                    if item.kind == .heading {
                        if index == fixed {
                            SidebarHeading(label: item.label, sort: snapshot.sidebarSort) {
                                model.backend.setSidebarSort(snapshot.sidebarSort == .manual ? .needsAttention : .manual)
                            }
                            .opacity(dragging ? dragFade : 1)
                        } else {
                            SidebarGroupLabel(label: item.label).opacity(dragging ? dragFade : 1)
                        }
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
                            folderMenu: folderMenu,
                            projectEdits: Self.projectEdits(item.kind, backend: model.backend),
                            projectDropEdge: projectDrag.flatMap { drag in
                                projectTarget(at: drag.location, dragged: drag.id, items: items)
                                    .flatMap { $0.kind == item.kind ? $0.edge : nil }
                            },
                            beingDragged: projectDrag.map { .project($0.id) == item.kind } ?? false,
                            reportFrame: { frame in rowFrames[item.kind] = frame },
                            onProjectDrag: { location in
                                guard case let .project(id) = item.kind else { return }
                                projectDrag = ProjectDrag(id: id, label: item.label, location: location)
                            },
                            onProjectDragEnd: { location in
                                defer { projectDrag = nil }
                                guard case let .project(id) = item.kind,
                                      let target = projectTarget(at: location, dragged: id, items: items),
                                      let placement = Self.projectPlacement(
                                          dragged: id, onto: target.kind, edge: target.edge, items: items
                                      ) else { return }
                                model.backend.moveProject(id, folder: placement.folder, before: placement.before)
                            }
                        )
                    }
                }
                actions.opacity(dragging ? dragFade : 1)
            }
            .coordinateSpace(.named(Self.treeSpace))
            // The dragged project's label follows the pointer.
            .overlay(alignment: .topLeading) {
                if let drag = projectDrag {
                    Text(drag.label)
                        .font(TallyType.sans(13, weight: .medium))
                        .foregroundStyle(PaperInk.text)
                        .lineLimit(1)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(Capsule().fill(PaperInk.surface).raisedShadow(Capsule()))
                        .overlay(Capsule().strokeBorder(PaperInk.border, lineWidth: 1))
                        .fixedSize()
                        .offset(x: drag.location.x + 8, y: drag.location.y - 14)
                        .allowsHitTesting(false)
                }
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

    /// One fixed row: a view-model row (Today, Inbox, All, Waiting) or a screen
    /// the shell adds itself (Day, Focus), with its ⌘ digit.
    struct FixedRow: Equatable {
        enum Entry: Hashable {
            case item(SidebarKind)
            case mode(AppMode)
        }

        var entry: Entry
        var title: String
        var digit: String?
        /// The view-model row behind an `.item` entry.
        var item: SidebarItem?
    }

    /// The fixed rows in display order: Today ⌘1, Inbox, All, Day ⌘2, Focus ⌘3,
    /// Waiting ⌘4. ⌘1 opens the list, so its digit sits on Today, the list's
    /// default filter. Rows the view model did not send are left out.
    static func fixedRows(_ items: [SidebarItem]) -> [FixedRow] {
        func item(_ kind: SidebarKind, digit: String? = nil) -> FixedRow? {
            items.first { $0.kind == kind }.map {
                FixedRow(entry: .item(kind), title: $0.label, digit: digit, item: $0)
            }
        }
        func mode(_ mode: AppMode, _ title: String, digit: String) -> FixedRow {
            FixedRow(entry: .mode(mode), title: title, digit: digit, item: nil)
        }
        return [
            item(.today, digit: "⌘1"),
            item(.inbox),
            item(.all),
            mode(.day, L("Day"), digit: "⌘2"),
            mode(.focus, L("Focus"), digit: "⌘3"),
            item(.waiting, digit: "⌘4"),
        ].compactMap { $0 }
    }

    /// What a click on a fixed row does: the Waiting row and the screen rows
    /// switch screens; the other rows choose a list filter.
    static func activate(_ entry: FixedRow.Entry, on backend: any ShellBackend) {
        switch entry {
        case let .mode(mode): backend.showMode(mode)
        case .item(.waiting): backend.showMode(.waiting)
        case let .item(kind): backend.chooseSidebar(kind)
        }
    }

    /// Shorthand for the Waiting row, which opens its screen.
    static func activate(_ kind: SidebarKind, on backend: any ShellBackend) {
        activate(.item(kind), on: backend)
    }

    @ViewBuilder
    private func fixedRow(_ row: FixedRow, snapshot: ShellSnapshot) -> some View {
        switch row.entry {
        case let .mode(mode):
            ModeRow(
                title: row.title,
                icon: mode == .day ? "tabler:calendar" : "tabler:focus-2",
                digit: row.digit,
                active: snapshot.mode == mode
            ) { Self.activate(row.entry, on: model.backend) }
            .opacity(dragging ? dragFade : 1)
        case let .item(kind):
            if let item = row.item {
                SidebarRow(
                    item: item,
                    digit: row.digit,
                    active: Self.isActive(kind, snapshot: snapshot),
                    dragging: dragging,
                    choose: { Self.activate(row.entry, on: model.backend) },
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
    }

    /// A project row's double-click edits: rename in place, change icon.
    static func projectEdits(_ kind: SidebarKind, backend: any ShellBackend) -> SidebarProjectEdits? {
        guard case let .project(id) = kind else { return nil }
        return SidebarProjectEdits(
            rename: { name in backend.renameProject(id, to: name) },
            changeIcon: { backend.changeProjectIcon(id) }
        )
    }

    /// Where a project dropped on a sidebar row goes. On a project's top half
    /// it goes in front of it, on the bottom half after it, in that project's
    /// folder; on a folder row it goes last in that folder. Nil for a drop
    /// on itself or on any other row.
    static func projectPlacement(dragged: String, onto kind: SidebarKind, edge: ProjectDropEdge,
                                 items: [SidebarItem]) -> (folder: String?, before: String?)? {
        switch kind {
        case let .folder(folder):
            return (folder, nil)
        case let .project(target):
            guard target != dragged, let index = items.firstIndex(where: { $0.kind == kind }) else { return nil }
            // The folder is the nearest folder row above; a heading first
            // ("Projects", "Ungrouped") means no folder.
            var folder: String?
            for item in items[..<index].reversed() {
                if case let .folder(id) = item.kind { folder = id; break }
                if item.kind == .heading { break }
            }
            switch edge {
            case .above:
                return (folder, target)
            case .below, .into:
                let next = items.indices.contains(index + 1) ? items[index + 1].kind : nil
                if case let .project(after)? = next {
                    return after == dragged ? nil : (folder, after)
                }
                return (folder, nil)
            }
        default:
            return nil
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
        let fill: Color = if let dropBackground {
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
            .background(RoundedRectangle(cornerRadius: RibbonSelection.radius, style: .continuous).fill(active && dropBackground == nil ? .clear : fill))
            .ribbonSelection(active, hangingOffset: PaperInk.rowInset)
            .overlay {
                RoundedRectangle(cornerRadius: RibbonSelection.radius, style: .continuous)
                    .strokeBorder(dropBorder ?? .clear, lineWidth: 1)
            }
            .contentShape(Rectangle())
            .onHover { hovered = $0 }
            .padding(.horizontal, PaperInk.rowInset)
    }
}

/// A fixed row that opens a screen rather than a list filter (Day, Focus).
private struct ModeRow: View {
    let title: String
    let icon: String
    let digit: String?
    let active: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                HStack(spacing: 7) {
                        TallyIcon(icon, size: 14, color: active ? PaperInk.selectedText : PaperInk.muted)
                        .frame(width: glyphSlot, height: glyphSlot)
                    Text(title)
                        .font(TallyType.sans(13, weight: active ? .medium : .regular))
                        .foregroundStyle(active ? PaperInk.selectedText : PaperInk.text)
                }
                Spacer(minLength: 0)
                DigitSlot(digit: digit, active: active)
            }
            .padding(.leading, 8)
            .padding(.trailing, 10)
        }
        .buttonStyle(RowWash(active: active))
        .help(digit.map { title + "  " + $0 } ?? title)
        .accessibilityAddTraits(active ? .isSelected : [])
    }
}

/// The right-aligned ⌘ digit of a fixed row, in a slot of its own so the counts
/// above and below line up whether or not a row has one.
private struct DigitSlot: View {
    let digit: String?
    let active: Bool

    var body: some View {
        Text(verbatim: digit ?? "")
            .font(TallyType.sans(11))
            .foregroundStyle(active ? PaperInk.selectedText : PaperInk.muted)
            .frame(width: digitSlot, alignment: .trailing)
            .accessibilityHidden(true)
    }
}

/// The one heading above the project tree, with the sort toggle at its end.
private struct SidebarHeading: View {
    let label: String
    let sort: SidebarSort
    let toggle: () -> Void
    @State private var hovered = false

    var body: some View {
        let attention = sort == .needsAttention
        HStack(spacing: 6) {
            Text(SidebarHeadingStyle.text(label))
                .font(SidebarHeadingStyle.font)
                .foregroundStyle(PaperInk.muted)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            Button(action: toggle) {
                TallyIcon("tabler:arrows-sort", size: 14, color: attention ? PaperInk.selectedText : (hovered ? PaperInk.text : PaperInk.muted))
                    .frame(width: 22, height: 20)
                    // On: a filled pill, a shape cue as well as a colour one.
                    // The 1 pt muted ring is 4.6:1 (light) and 6.1:1 (dark) on the panel.
                    .background(Capsule().fill(attention ? PaperInk.selected : .clear))
                    .overlay(Capsule().strokeBorder(attention ? PaperInk.muted : .clear, lineWidth: 1))
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .onHover { hovered = $0 }
            .help(SidebarSortText.help(for: sort))
            .accessibilityLabel(SidebarSortText.help(for: sort))
            .accessibilityAddTraits(attention ? .isSelected : [])
        }
        .padding(.leading, 18)
        .padding(.trailing, 12)
        .padding(.top, 12)
        .padding(.bottom, 3)
    }
}

/// "Ungrouped": the label over projects that sit in no folder. It is drawn
/// exactly like the "Projects" heading above the tree.
private struct SidebarGroupLabel: View {
    let label: String

    var body: some View {
        Text(SidebarHeadingStyle.text(label))
            .font(SidebarHeadingStyle.font)
            .foregroundStyle(PaperInk.muted)
            .padding(.leading, 18)
            .padding(.trailing, 12)
            .padding(.top, 12)
            .padding(.bottom, 3)
            .accessibilityAddTraits(.isHeader)
    }
}

/// One style for every sidebar heading ("Projects", "Ungrouped"): the
/// uppercase 11 pt semibold label.
enum SidebarHeadingStyle {
    static let size = TallyType.captionSize
    static var font: Font { TallyType.sans(size, weight: .semibold) }
    static func text(_ label: String) -> String { label.uppercased() }
}

/// The sort toggle's words: what pressing it does next, named by the state it
/// is in.
enum SidebarSortText {
    static func help(for sort: SidebarSort) -> String {
        sort == .manual ? L("Sort by needs attention") : L("Sort manually")
    }
}

/// Where a dragged project would land on the row under the pointer.
enum ProjectDropEdge: Equatable {
    case above, below
    /// Into a folder row.
    case into

    /// The edge for a pointer at `y` in a row `height` tall.
    static func at(y: CGFloat, height: CGFloat, folder: Bool) -> Self {
        folder ? .into : (y < height / 2 ? .above : .below)
    }
}

/// What a double-click on a project row can do.
struct SidebarProjectEdits {
    /// Renames the project; returns the refusal, if any.
    let rename: (String) -> String?
    /// Opens the icon picker for the project.
    let changeIcon: () -> Void

    /// Which edit a double-click at `point` asks for: on (or right beside)
    /// the icon slot it is the icon picker, anywhere else the rename.
    enum Target: Equatable { case icon, rename }

    static func target(at point: CGPoint, glyph: CGRect) -> Target {
        glyph.insetBy(dx: -4, dy: -6).contains(point) ? .icon : .rename
    }

    /// What ↵ or leaving the field does with `draft`: nothing for a blank
    /// or unchanged name, else a rename.
    static func shouldRename(_ draft: String, current: String) -> Bool {
        let trimmed = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        return !trimmed.isEmpty && trimmed != current
    }
}

private struct SidebarRow: View {
    let item: SidebarItem
    /// The ⌘ digit of a fixed row.
    var digit: String?
    let active: Bool
    let dragging: Bool
    let choose: () -> Void
    let drop: (String, DropTarget) -> Void
    let onTargetChange: (Bool) -> Void
    let projectMenu: ((String) -> AnyView)?
    let folderMenu: ((String) -> AnyView)?
    var projectEdits: SidebarProjectEdits?
    /// Where a project dragged over this row would land, if it is the target.
    var projectDropEdge: ProjectDropEdge?
    /// This is the project being dragged: it dims in place.
    var beingDragged = false
    /// Reports this row's frame in the tree (project and folder rows).
    var reportFrame: ((CGRect) -> Void)?
    /// The pointer moved while dragging this project row (tree coordinates).
    var onProjectDrag: ((CGPoint) -> Void)?
    /// The drag of this project row ended there.
    var onProjectDragEnd: ((CGPoint) -> Void)?

    @State private var targeted = false
    private var projectEdge: ProjectDropEdge? { projectDropEdge }
    @State private var renaming = false
    @State private var draft = ""
    @State private var glyphFrame: CGRect = .zero
    @FocusState private var fieldFocused: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var space: String { "sidebar-row-\(item.kind)" }

    var body: some View {
        if renaming {
            renameRow
        } else if let reportFrame {
            projectDraggable(row)
                .opacity(beingDragged ? 0.4 : 1)
                .overlay(alignment: projectEdge == .below ? .bottom : .top) { dropIndicator }
                .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(SidebarView.treeSpace)) }) {
                    reportFrame($0)
                }
        } else {
            row
        }
    }

    /// Project rows drag to reorder them or file them in a folder. A plain
    /// drag gesture, not a system drag: the sidebar finds the target from
    /// the row frames, so task drops on the same rows are untouched.
    @ViewBuilder
    private func projectDraggable(_ view: some View) -> some View {
        if case .project = item.kind, let onProjectDrag, let onProjectDragEnd {
            view.simultaneousGesture(
                DragGesture(minimumDistance: 6, coordinateSpace: .named(SidebarView.treeSpace))
                    .onChanged { onProjectDrag($0.location) }
                    .onEnded { onProjectDragEnd($0.location) }
            )
        } else {
            view
        }
    }

    /// The insertion line (above or below a project) or the folder outline.
    @ViewBuilder
    private var dropIndicator: some View {
        switch projectEdge {
        case .above, .below:
            Capsule()
                .fill(PaperInk.accent)
                .frame(height: 2)
                .padding(.leading, PaperInk.rowInset + 8 + CGFloat(item.depth) * indent)
                .padding(.trailing, PaperInk.rowInset)
                .allowsHitTesting(false)
        case .into:
            RoundedRectangle(cornerRadius: RibbonSelection.radius, style: .continuous)
                .strokeBorder(PaperInk.accent, lineWidth: 1.5)
                .padding(.horizontal, PaperInk.rowInset)
                .frame(height: rowHeight)
                .allowsHitTesting(false)
        case nil:
            EmptyView()
        }
    }

    /// The row while its name is being edited: no button around the field, so
    /// clicks place the caret instead of choosing the row.
    private var renameRow: some View {
        content
            .frame(height: rowHeight)
            .background(RoundedRectangle(cornerRadius: RibbonSelection.radius, style: .continuous).fill(PaperInk.surface))
            .overlay {
                RoundedRectangle(cornerRadius: RibbonSelection.radius, style: .continuous)
                    .strokeBorder(PaperInk.accent, lineWidth: 1)
            }
            .padding(.horizontal, PaperInk.rowInset)
    }

    private func beginRename() {
        draft = item.label
        renaming = true
        DispatchQueue.main.async { fieldFocused = true }
    }

    /// ↵ or leaving the field: rename when the name changed; a refusal keeps
    /// the field open (the notice says why).
    private func commitRename() {
        guard renaming else { return }
        guard SidebarProjectEdits.shouldRename(draft, current: item.label), let projectEdits else {
            renaming = false
            return
        }
        if projectEdits.rename(draft) == nil {
            renaming = false
        } else {
            DispatchQueue.main.async { fieldFocused = true }
        }
    }

    private func cancelRename() {
        renaming = false
    }

    @ViewBuilder
    private var row: some View {
        let target = item.kind.dropTarget
        let button = Button(action: choose) { content }
            .buttonStyle(RowWash(
                active: active || (dragging && targeted),
                dropBackground: dragging && target != nil ? (active ? PaperInk.selected : PaperInk.panel) : nil,
                dropBorder: dragging && target != nil ? (targeted ? PaperInk.accent : PaperInk.border) : nil
            ))
            .opacity(dragging && target == nil ? dragFade : 1)
            .accessibilityAddTraits(active ? .isSelected : [])
            .coordinateSpace(.named(space))
            // The first click still chooses the row at once; the second of a
            // double-click renames, or opens the icon picker on the icon.
            .simultaneousGesture(SpatialTapGesture(count: 2, coordinateSpace: .named(space)).onEnded { value in
                guard let projectEdits, !dragging else { return }
                switch SidebarProjectEdits.target(at: value.location, glyph: glyphFrame) {
                case .icon: projectEdits.changeIcon()
                case .rename: beginRename()
                }
            }, including: projectEdits == nil ? .subviews : .all)
            .accessibilityAction(named: L("Rename…")) { if projectEdits != nil { beginRename() } }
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

    private var isFixed: Bool { item.kind.isFixed }

    private var content: some View {
        let glyph = active ? PaperInk.selectedText : PaperInk.muted
        let colour = Color(hexString: item.color)
        return HStack(spacing: 8) {
            HStack(spacing: 7) {
                if isFolder {
                    // A Tabler chevron that turns down when the folder opens.
                    TallyIcon("tabler:chevron-right", size: 13, color: glyph)
                        .rotationEffect(.degrees(item.collapsed ? 0 : 90))
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: item.collapsed)
                }
                // A fixed 14 pt glyph slot: an icon, a colour dot or nothing,
                // so every label starts at the same edge.
                ZStack {
                    if let icon = item.icon {
                        TallyIcon(icon, size: 14, color: colour ?? glyph)
                    } else if let colour {
                        Circle().fill(colour).frame(width: 6, height: 6)
                    }
                }
                .frame(width: glyphSlot, height: glyphSlot)
                .onGeometryChange(for: CGRect.self, of: { $0.frame(in: .named(space)) }) { glyphFrame = $0 }
                if renaming {
                    TextField("", text: $draft)
                        .textFieldStyle(.plain)
                        .font(TallyType.sans(13, weight: .medium))
                        .foregroundStyle(PaperInk.text)
                        .focused($fieldFocused)
                        .onSubmit(commitRename)
                        .onExitCommand(perform: cancelRename)
                        .onChange(of: fieldFocused) { _, focused in
                            if !focused { commitRename() }
                        }
                        .accessibilityLabel(L("Rename…"))
                        .layoutPriority(1)
                } else {
                    Text(item.label)
                        // One size for every row. Projects stay in the regular weight,
                        // like folders (user request, fa10826; GPUI had them
                        // semibold); the active row goes medium so the eye lands on it.
                        .font(TallyType.sans(13, weight: active ? .medium : .regular))
                        .foregroundStyle(active ? PaperInk.selectedText : PaperInk.text)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .layoutPriority(1)
                }
            }
            .layoutPriority(1)
            Spacer(minLength: 0)
            // The name wins: when the full words do not fit beside it, the trailing
            // group falls back to bare numbers (the words stay in the tooltip and the
            // spoken label), so a name is never cut to a stub.
            ViewThatFits(in: .horizontal) {
                trailing(compact: false)
                trailing(compact: true)
            }
            .layoutPriority(0)
            if isFixed { DigitSlot(digit: digit, active: active) }
        }
        .padding(.leading, 8 + CGFloat(item.depth) * indent)
        .padding(.trailing, 8)
        .accessibilityElement(children: renaming ? .contain : .combine)
        .accessibilityLabel(item.kind.isProject ? SidebarRowText.accessibilityLabel(item) : (isFolder ? SidebarRowText.folderLabel(item) : SidebarRowText.fixedLabel(item)))
        .help(SidebarRowText.tooltip(item, digit: digit))
    }

    /// The right-hand group: chases, late and count. `compact` swaps the words for
    /// glyph-led numbers (◷ late, ↻ to chase), still coloured and weighted the same.
    private func trailing(compact: Bool) -> some View {
        HStack(spacing: 4) {
            if item.due > 0 {
                Text(verbatim: compact ? SidebarRowText.chaseCompact(item) ?? "" : LF("{} to chase", String(item.due)))
                    .font(TallyType.sans(TallyType.captionSize))
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.muted)
            }
            // Overdue is "3 late" in danger at weight 500, then a dot before the count.
            // Compact keeps the number behind the ◷ glyph and drops the word.
            if let late = compact ? SidebarRowText.lateCompact(item) : SidebarRowText.lateLabel(item) {
                Text(verbatim: late)
                    .font(TallyType.sans(TallyType.captionSize, weight: .medium))
                    .foregroundStyle(PaperInk.danger)
                if item.count > 0 {
                    Text(verbatim: "·")
                        .font(TallyType.sans(TallyType.captionSize))
                        .foregroundStyle(active ? PaperInk.selectedText : PaperInk.muted)
                }
            }
            // Waiting with chases shows its chase count alone and no count slot, so the
            // label keeps its room. Elsewhere zero says nothing: hidden, in a slot so
            // the column stays aligned.
            if item.due == 0 {
                Text(verbatim: SidebarRowText.countLabel(item) ?? "")
                    .font(TallyType.sans(11))
                    .monospacedDigit()
                    .foregroundStyle(active ? PaperInk.selectedText : PaperInk.muted)
                    .frame(minWidth: SidebarRowText.countSlot, alignment: .trailing)
            }
        }
        .lineLimit(1)
        .fixedSize()
    }
}

/// The words a sidebar row speaks and shows on hover.
enum SidebarRowText {
    /// "2 due" is a chase, not a failure: the text colour. Danger is the late label's.
    static let dueInk = PaperInk.text

    /// Room for a two-digit count at 11 pt, right-aligned (a third digit widens
    /// it), so counts line up whether or not a row shows one.
    static let countSlot: CGFloat = 16

    /// The open count, or nil at zero: an empty row does not need a "0".
    static func countLabel(_ item: SidebarItem) -> String? {
        item.count > 0 ? String(item.count) : nil
    }

    /// "3 late", only when above zero.
    static func overdue(_ item: SidebarItem) -> String? {
        item.overdue > 0 ? LN(Int(item.overdue), "{} late", "{} late") : nil
    }

    /// The late count for a tight row: "◷3". The clock glyph stands in for the
    /// word, so overdue is never colour alone.
    static func lateCompact(_ item: SidebarItem) -> String? {
        item.overdue > 0 ? "◷" + String(item.overdue) : nil
    }

    /// The chase count for a tight row: "↻2", so a bare number never reads as an
    /// open count. The words stay in the tooltip and the spoken label.
    static func chaseCompact(_ item: SidebarItem) -> String? {
        item.due > 0 ? "↻" + String(item.due) : nil
    }

    /// The late count as the row draws it: "3 late", only above zero.
    static func lateLabel(_ item: SidebarItem) -> String? { overdue(item) }

    /// A project row in words: "Hiring, 5 open tasks, 2 late, 3 waiting".
    /// Overdue and waiting are named only when above zero.
    static func accessibilityLabel(_ item: SidebarItem) -> String {
        guard item.kind.isProject else { return item.label }
        var parts = [item.label, LN(Int(item.count), "{} open task", "{} open tasks")]
        if let overdue = overdue(item) { parts.append(overdue) }
        if item.waiting > 0 { parts.append(LF("{} waiting", String(item.waiting))) }
        return parts.joined(separator: ", ")
    }

    /// A fixed row in words: "Waiting, 2 to chase". The chase count shrinks to a bare number
    /// in a tight row, so the words live here.
    static func fixedLabel(_ item: SidebarItem) -> String {
        item.due > 0 ? item.label + ", " + LF("{} to chase", String(item.due)) : item.label
    }

    /// A collapsed folder carries its projects' overdue: "Life, 2 late".
    static func folderLabel(_ item: SidebarItem) -> String {
        overdue(item).map { item.label + ", " + $0 } ?? item.label
    }

    /// The hover text: the same as the spoken label for a project, the name and
    /// digit for a fixed row.
    static func tooltip(_ item: SidebarItem, digit: String? = nil) -> String {
        if item.kind.isProject { return accessibilityLabel(item) }
        if case .folder = item.kind { return folderLabel(item) }
        let name = fixedLabel(item)
        return digit.map { name + "  " + $0 } ?? name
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
                    .font(TallyType.caption)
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
