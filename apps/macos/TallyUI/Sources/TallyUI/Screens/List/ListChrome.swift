// The list column's furniture, ported from task_list.rs: `header`,
// `header_action`, `wip_meter`, `step_button`, `new_task_button`,
// `delegate_picker_element`, `notice_banner`, `empty_state`, `footer`, and
// the project menu (`project_menu`, `colour_row`).

import SwiftUI

/// A dated kicker over the serif screen title, with quiet controls right.
struct ListHeader: View {
    let model: TaskListScreenModel

    var body: some View {
        HStack(alignment: .bottom, spacing: 24) {
            VStack(alignment: .leading, spacing: 4) {
                kicker
                if let project = model.projectHeader {
                    ProjectTitle(project: project, model: model)
                } else {
                    Text(model.title)
                        .font(TallyType.screenTitle)
                        .foregroundStyle(PaperInk.text)
                        .lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 18) {
                Text(model.summary)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
                NewTaskButton { model.focusComposer() }
                WipMeter(wip: model.wip) { model.adjustCap($0) }
            }
            .padding(.bottom, 8)
            .fixedSize()
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.top, 4)
        .padding(.bottom, 14)
    }

    private var kicker: some View {
        HStack(spacing: 6) {
            Text(model.todayLabel.uppercased())
            if let folder = model.projectHeader?.folder {
                Text("·")
                Text(folder.uppercased())
            }
        }
        .font(TallyType.label)
        .foregroundStyle(PaperInk.muted)
        .lineLimit(1)
    }
}

/// A project view's title: the project icon in its colour, the name, and the
/// two header actions. Right-click opens the project menu.
private struct ProjectTitle: View {
    let project: TaskList.ProjectHeader
    let model: TaskListScreenModel

    var body: some View {
        HStack(spacing: 10) {
            if let icon = project.icon {
                TallyIcon(icon, size: 22, color: Color(hexString: project.color) ?? PaperInk.muted)
            } else if let color = Color(hexString: project.color) {
                Circle().fill(color).frame(width: 10, height: 10)
            }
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

/// `new_task_button`.
private struct NewTaskButton: View {
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let shape = Capsule()
        Button(action: action) {
            Text(L("+ New task"))
                .font(TallyType.sans(11.5))
                .foregroundStyle(PaperInk.text)
                .padding(.horizontal, 9)
                .padding(.vertical, 3)
                .background(shape.fill(hovered ? PaperInk.hover : PaperInk.surface).raisedShadow(shape))
                .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
                .contentShape(shape)
        }
        .buttonStyle(PressableStyle(shape: shape))
        .onHover { hovered = $0 }
    }
}

/// `wip_meter`: `started / cap` with single-step adjustments.
struct WipMeter: View {
    let wip: TaskList.Wip
    let adjust: (Int8) -> Void

    var body: some View {
        let shape = Capsule()
        HStack(spacing: 6) {
            Text(L("WIP")).font(TallyType.label).foregroundStyle(PaperInk.muted)
            StepButton(label: "−", accessibility: L("Lower the WIP cap")) { adjust(-1) }
            Text("\(wip.started) / \(wip.cap)")
                .font(TallyType.sans(11.5))
                .foregroundStyle(PaperInk.muted)
                .monospacedDigit()
            StepButton(label: "+", accessibility: L("Raise the WIP cap")) { adjust(1) }
        }
        .padding(.leading, 8)
        .padding(.trailing, 5)
        .padding(.vertical, 2)
        .background(shape.fill(PaperInk.panel).raisedShadow(shape))
        .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
    }
}

/// `step_button`.
private struct StepButton: View {
    let label: String
    let accessibility: String
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 4, style: .continuous)
        Button(action: action) {
            Text(label)
                .font(TallyType.sans(12))
                .foregroundStyle(hovered ? PaperInk.text : PaperInk.muted)
                .frame(width: 20, height: 20)
                .background(shape.fill(hovered ? PaperInk.hover : PaperInk.surface).raisedShadow(shape))
                .contentShape(shape)
        }
        .buttonStyle(PressableStyle(shape: shape))
        .onHover { hovered = $0 }
        .accessibilityLabel(accessibility)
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

/// `notice_banner`.
struct ListNoticeBanner: View {
    let message: String

    var body: some View {
        Text(message)
            .font(TallyType.sans(12))
            .foregroundStyle(PaperInk.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, PaperInk.gutter)
            .padding(.vertical, 9)
            .background(PaperInk.dangerBackground)
            .accessibilityAddTraits(.updatesFrequently)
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
                .foregroundStyle(PaperInk.faint)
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
        .foregroundStyle(PaperInk.faint)
        .padding(.horizontal, PaperInk.gutter)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
    }

    static var hints: [String] {
        [
            L("j / k or ↑ ↓ move"), L("space start"), L("↵ complete"), L("s snooze"),
            L("x drop"), L("tab triage"), L("⌘K search"),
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
