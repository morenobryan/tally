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
            ScreenHeader(side: project.folder, meta: model.summary, wip: model.wip,
                         onAdjustWip: { model.adjustCap($0) }) {
                ProjectTitle(project: project, model: model)
            }
        } else {
            ScreenHeader(
                title: model.title,
                side: model.viewFilter == .today ? model.todayLabel : nil,
                meta: model.summary,
                wip: model.wip,
                onAdjustWip: { model.adjustCap($0) }
            )
        }
    }
}

/// A project view's title: the name and the two header actions. Right-click opens the project menu.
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
            HeaderAction(icon: "tabler:plus", label: L("Add section…")) {
                model.send(.openSectionEditor(projectID: project.id))
            }
            HeaderAction(icon: "tabler:archive", label: L("Archive…")) {
                model.send(.requestArchive(projectID: project.id))
            }
        }
    }
}

/// `header_action`: a quiet 24pt icon button.
private struct HeaderAction: View {
    let icon: String
    let label: String
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 5, style: .continuous)
        Button(action: action) {
            TallyIcon(icon, size: 15, color: PaperInk.muted)
                .frame(width: 24, height: 24)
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

/// `empty_state`.
struct EmptyListState: View {
    let searching: Bool

    var body: some View {
        VStack(spacing: 6) {
            Text(searching ? L("Nothing matches") : L("Nothing open"))
                .font(TallyType.serif(20))
                .foregroundStyle(PaperInk.muted)
            Text(searching ? L("Try a shorter search, or clear it with esc.") : L("Press ⌥Space anywhere, or type a task below."))
                .font(TallyType.sans(12))
                .foregroundStyle(PaperInk.muted)
        }
        .multilineTextAlignment(.center)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// `footer`: the key hints.
struct ListFooter: View {
    var body: some View {
        // A flow layout would wrap like the original flex wrap; the hints are
        // short enough that clipping the tail on a narrow window reads fine.
        HStack(spacing: 18) {
            ForEach(Self.hints, id: \.self) { hint in
                Text(hint).lineLimit(1).fixedSize()
            }
            Spacer(minLength: 0)
        }
        .font(TallyType.sans(11))
        .foregroundStyle(PaperInk.muted)
        .padding(.horizontal, PaperInk.gutter)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
    }

    static var hints: [String] {
        [
            L("↵ complete"), L("space start"), L("j / k move"), L("s snooze"),
            L("x drop"), L("tab triage"),
        ]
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
                Toggle(isOn: Binding(get: { project.color == hex }, set: { _ in model.setProjectColor(project.id, color: hex) })) {
                    Label {
                        Text(hex)
                    } icon: {
                        Image(nsImage: TaskTable.Coordinator.dot(Color(hexString: hex) ?? PaperInk.accent))
                    }
                }
            }
            Divider()
            Toggle(L("none"), isOn: Binding(get: { project.color == nil }, set: { _ in model.setProjectColor(project.id, color: nil) }))
        }
        Divider()
        Button(L("Add section…")) { model.send(.openSectionEditor(projectID: project.id)) }
        Button(L("Archive…")) { model.send(.requestArchive(projectID: project.id)) }
    }
}
