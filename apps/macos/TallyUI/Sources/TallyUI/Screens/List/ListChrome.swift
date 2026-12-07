// The list column's furniture, ported from task_list.rs: `header`,
// `header_action`, `wip_status`,
// `delegate_picker_element`, `notice_banner`, `empty_state`, `footer`, and
// the project menu (`project_menu`, `colour_row`).

import SwiftUI

/// The shared screen header, fed from the list model. On Today the date sits
/// beside the title; a project's folder does the same.
struct ListHeader: View {
    let model: TaskListScreenModel

    var body: some View {
        if let project = model.projectHeader {
            ScreenHeader(side: project.folder, meta: model.openSummary, wip: model.wip,
                         onAdjustWip: { model.adjustCap($0) }) {
                ProjectTitle(project: project, model: model)
            }
            .metaLink(model.metaLink)
            .nowStrip(model.nowStrip)
        } else {
            ScreenHeader(
                title: model.title,
                side: model.viewFilter == .today ? model.todayLabel : nil,
                meta: model.openSummary,
                wip: model.wip,
                onAdjustWip: { model.adjustCap($0) }
            )
            .metaLink(model.metaLink)
            .nowStrip(model.nowStrip)
        }
    }
}

/// A project view's title: the name and its one header action. Right-click opens the project menu.
private struct ProjectTitle: View {
    let project: TaskList.ProjectHeader
    let model: TaskListScreenModel

    var body: some View {
        // The name alone: the project's icon and colour stay in the sidebar.
        HStack(spacing: 10) {
            Text(project.name)
                .font(TallyType.screenTitle)
                .foregroundStyle(PaperInk.text)
                .lineLimit(1)
                .contextMenu { ProjectContextMenu(project: project, model: model) }
            HeaderAction(icon: "tabler:plus", label: L("Add section…"), title: ProjectHeaderActions.addSectionTitle) {
                // Inline, at the end of the sections, like the gaps in the list.
                model.beginSectionDraftAtEnd()
            }
        }
    }
}

/// What the project header offers. Archive is not here: it is a rare,
/// consequential action and lives in the project's context menu.
enum ProjectHeaderActions {
    static var labels: [String] { [L("Add section…")] }
    /// The visible words beside the "+": an icon alone does not say what it adds.
    static var addSectionTitle: String { L("Add section") }
}

/// `header_action`: a quiet raised button, the icon and (when given) its words.
private struct HeaderAction: View {
    let icon: String
    let label: String
    var title: String?
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        Button(action: action) {
            HStack(spacing: 4) {
                TallyIcon(icon, size: 15, color: PaperInk.muted)
                if let title {
                    Text(title)
                        .font(TallyType.caption)
                        .foregroundStyle(PaperInk.muted)
                        .lineLimit(1)
                        .fixedSize()
                }
            }
            .padding(.horizontal, title == nil ? 0 : 7)
            .frame(minWidth: 24, minHeight: 24)
            .background(shape.fill(hovered ? PaperInk.hover : PaperInk.surface).raisedShadow(shape))
            .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
            .contentShape(shape)
        }
        .buttonStyle(PressableStyle(shape: shape))
        .onHover { hovered = $0 }
        .help(label)
        .accessibilityLabel(label)
    }
}

/// Darkens a button while pressed (`.active(… pressed)`).
private struct PressableStyle<S: Shape>: ButtonStyle {
    let shape: S
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .overlay(configuration.isPressed ? shape.fill(PaperInk.pressed.opacity(0.6)) : nil)
    }
}

/// `delegate_picker_element`: the person picker under the search line.
struct DelegatePickerPanel: View {
    let picker: TaskList.DelegatePicker

    var body: some View {
        let start = max(0, min(picker.selected - 4, picker.matches.count - 8))
        let window = Array(picker.matches.enumerated()).dropFirst(start).prefix(8)
        VStack(alignment: .leading, spacing: 0) {
            Text(LF("Person: {} · chase {}", picker.query, picker.chaseOn))
                .font(TallyType.sans(13))
                .foregroundStyle(PaperInk.muted)
                .padding(.horizontal, 16)
                .padding(.vertical, 4)
            if picker.matches.isEmpty {
                Text(L("No matches."))
                    .font(TallyType.sans(13))
                    .foregroundStyle(PaperInk.muted)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
            }
            ForEach(Array(window), id: \.element.id) { index, person in
                Text(person.name)
                    .font(TallyType.sans(13))
                    .foregroundStyle(PaperInk.text)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 4)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    // The Rust view washed the row in `selected`, which is almost the
                    // panel colour; the surface tint and sage rule read better.
                    .background(index == picker.selected ? PaperInk.surface : .clear)
                    .overlay(alignment: .leading) {
                        if index == picker.selected {
                            Rectangle().fill(PaperInk.accent).frame(width: 2)
                        }
                    }
                    .accessibilityAddTraits(index == picker.selected ? .isSelected : [])
            }
        }
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(PaperInk.panel)
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L("Delegate to"))
    }
}

/// `empty_state`: its words depend on the filter, so an empty Inbox does not
/// tell you to type a task below.
struct EmptyListState: View {
    let searching: Bool
    var filter: TaskList.ViewFilter = .all

    /// The title and the one hint line for `filter`.
    static func copy(filter: TaskList.ViewFilter, searching: Bool) -> (title: String, hint: String) {
        if searching {
            return (L("Nothing matches"), L("Try a shorter search, or clear it with esc."))
        }
        switch filter {
        case .all: return (L("Nothing open"), L("Press ⌥Space anywhere, or type a task below."))
        case .today: return (L("Nothing due today"), L("Tasks due today, and work you have started, show here."))
        case .inbox: return (L("Inbox is empty"), L("Captured tasks wait here until you triage them."))
        case .waiting: return (L("Nothing waiting"), L("Press d on a task to hand it to someone and track it here."))
        case .project: return (L("No open tasks in this project"), L("Type a task below to add the first one."))
        }
    }

    var body: some View {
        let copy = Self.copy(filter: filter, searching: searching)
        VStack(spacing: 6) {
            Text(copy.title)
                .font(TallyType.serif(20))
                .foregroundStyle(PaperInk.muted)
            Text(copy.hint)
                .font(TallyType.sans(12))
                .foregroundStyle(PaperInk.muted)
        }
        .multilineTextAlignment(.center)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The project's right-click menu (`project_menu`), for `.contextMenu`. The
/// Shell attaches it to sidebar project rows:
///
///     row.contextMenu { ProjectContextMenu(project: header, model: listModel) }
public struct ProjectContextMenu: View {
    let project: TaskList.ProjectHeader
    let model: TaskListScreenModel

    public init(project: TaskList.ProjectHeader, model: TaskListScreenModel) {
        self.project = project
        self.model = model
    }

    public var body: some View {
        Button(L("Rename…")) { model.send(.renameProject(projectID: project.id, name: project.name)) }
        Button(L("Change icon…")) { model.send(.changeIcon(.project(project.id))) }
        Menu(L("Colour")) {
            // A checkmark marks the current colour, as the ring did in the original Rust view.
            ForEach(TaskList.projectColours, id: \.self) { hex in
                Toggle(isOn: Binding(get: { ManagementPalette.isCurrent(stored: project.color, swatch: hex) }, set: { _ in model.setProjectColor(project.id, color: hex) })) {
                    Label {
                        Text(ManagementPalette.name(forHex: hex))
                    } icon: {
                        Image(nsImage: TaskTable.Coordinator.dot(Color(hexString: hex) ?? PaperInk.accent))
                    }
                }
            }
            Divider()
            Toggle(L("none"), isOn: Binding(get: { project.color == nil }, set: { _ in model.setProjectColor(project.id, color: nil) }))
        }
        Divider()
        Button(L("Add section…")) {
            // The open project names its section in the list; another
            // project (from the sidebar) uses the panel.
            if model.viewFilter == .project(project.id) {
                model.beginSectionDraftAtEnd()
            } else {
                model.send(.openSectionEditor(projectID: project.id))
            }
        }
        Button(L("Archive…")) { model.send(.requestArchive(projectID: project.id)) }
    }
}
