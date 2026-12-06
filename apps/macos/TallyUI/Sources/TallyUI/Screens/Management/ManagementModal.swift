// The folder, project, section and people modal, the archive confirmation and
// the icon picker (management.rs `management_modal`). Place it over the window
// content; it draws nothing while the snapshot is closed.

import AppKit
import SwiftUI

public struct ManagementModal: View {
    @ObservedObject var model: ManagementModel
    @FocusState private var focus: Focus?

    enum Focus: Hashable { case input, surface, search }

    public init(model: ManagementModel) {
        self.model = model
    }

    public var body: some View {
        let snap = model.snapshot
        if snap.isOpen {
            ZStack {
                // The overlay occludes: clicks on it do nothing.
                ManagementStyle.overlay
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture {}
                surface(snap)
                    .frame(maxHeight: .infinity)
                    .padding(.vertical, 12)
            }
            .noticeOverlay(model.notice, onDismiss: model.dismissNotice)
            .focusable()
            .focusEffectDisabled()
            .focused($focus, equals: .surface)
            // Held keys repeat in `.repeat`; listening to `.down` only ignores
            // auto-repeat, as the Rust `is_held` check did.
            .onKeyPress(phases: .down) { press in
                guard let key = ManagementKeyInput(press) else { return .ignored }
                // The icon picker's search field edits its own text.
                if snap.iconPicker != nil, !model.pickerFieldHandles(key) { return .ignored }
                return model.handle(key) ? .handled : .ignored
            }
            .onAppear { focusForState(snap) }
            .onChange(of: focusKey(snap)) { _, _ in focusForState(model.snapshot) }
        }
    }

    @ViewBuilder
    private func surface(_ snap: ManagementSnapshot) -> some View {
        if snap.iconPicker != nil {
            ManagementIconPickerView(model: model, focus: $focus)
        } else if let confirm = snap.confirm {
            ManagementArchiveConfirmView(model: model, confirm: confirm, error: snap.error)
        } else {
            panel(snap)
        }
    }

    private func panel(_ snap: ManagementSnapshot) -> some View {
        let card = VStack(alignment: .leading, spacing: 16) {
            tabs(snap.mode)
            switch snap.mode {
            case .folders: foldersBody(snap)
            case .projects: projectsBody(snap)
            case .sections: sectionsBody(snap)
            case .people: peopleBody(snap)
            case .closed: EmptyView()
            }
        }
        .managementCard(width: 520)
        .padding(10) // room for the shadow
        // Centred when it fits; otherwise it scrolls (`max_h(95%)`, `overflow_y_scroll`).
        return ViewThatFits(in: .vertical) {
            card
            ScrollView { card }
                .scrollIndicators(.never)
                .fixedSize(horizontal: true, vertical: false)
        }
    }

    // MARK: Focus

    /// What decides where focus belongs.
    private func focusKey(_ snap: ManagementSnapshot) -> String {
        "\(snap.mode)-\(snap.iconPicker != nil)-\(snap.confirm != nil)-\(snap.renamingSection != nil)-\(snap.personConfirm != nil)-\(snap.sectionConfirm != nil)"
    }

    private func focusForState(_ snap: ManagementSnapshot) {
        // The Sections tab has a field only while a section is being renamed,
        // and an open delete confirmation owns the keyboard (return cancels).
        let hasField = snap.mode != .closed && (snap.mode != .sections || snap.renamingSection != nil)
        let wantsInput = snap.iconPicker == nil && snap.confirm == nil && hasField
            && snap.personConfirm == nil && snap.sectionConfirm == nil
        // Defer one turn: the field must be in the hierarchy before it can focus.
        DispatchQueue.main.async {
            focus = snap.iconPicker != nil ? .search : (wantsInput ? .input : .surface)
            if wantsInput { DispatchQueue.main.async(execute: Self.caretToEnd) }
        }
    }

    /// AppKit: a field taking focus selects its whole text, so typing would
    /// replace a name loaded for renaming. The Rust view put the caret at the end
    /// (`move_to_end`); SwiftUI's `TextSelection` needs macOS 15, so collapse
    /// the field editor's selection directly.
    private static func caretToEnd() {
        // The window need not be key (an app launched in the background, or
        // the window not yet key on its first frame), so look in every window.
        let windows = [NSApp.keyWindow].compactMap { $0 } + NSApp.windows
        guard let editor = windows.lazy.compactMap({ $0.firstResponder as? NSTextView }).first,
              !editor.hasMarkedText() else { return }
        editor.setSelectedRange(NSRange(location: (editor.string as NSString).length, length: 0))
    }

    // MARK: Tabs

    /// Folders, Projects and People as one segmented control. Sections is a
    /// sub-state of Projects, so Projects stays lit while it shows.
    private func tabs(_ mode: ManagementMode) -> some View {
        ManagementSegmentedControl(
            segments: ManagementModel.segments.map { segment in
                (segment, Self.segmentTitle(segment))
            },
            active: ManagementModel.segment(for: mode)
        ) { model.openTab($0) }
        .help(L("⌃Tab and ⌃⇧Tab switch tabs"))
    }

    static func segmentTitle(_ mode: ManagementMode) -> String {
        switch mode {
        case .folders: L("Folders")
        case .projects, .sections: L("Projects")
        case .people: L("People")
        case .closed: ""
        }
    }

    // MARK: Shared pieces

    private func input(placeholder: String) -> some View {
        TextField(
            "",
            text: Binding(get: { model.snapshot.input }, set: { model.setInput($0) }),
            prompt: Text(placeholder).foregroundStyle(PaperInk.muted)
        )
        .textFieldStyle(.plain)
        .font(TallyType.sans(13))
        .foregroundStyle(PaperInk.text)
        .focused($focus, equals: .input)
        // ⌃Tab would otherwise reach the field editor, which types a tab.
        .onKeyPress(phases: .down) { press in
            guard let key = ManagementKeyInput(press), model.nameFieldHandles(key) else { return .ignored }
            return model.handle(key) ? .handled : .ignored
        }
        .tint(PaperInk.accent)
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6)
            .strokeBorder(model.snapshot.error == nil ? PaperInk.accent : PaperInk.danger, lineWidth: 1))
    }

    private func actions(_ snap: ManagementSnapshot) -> some View {
        HStack {
            Text(snap.isRenaming ? L("↵ rename · esc cancel") : L("↵ create · esc close"))
                .font(TallyType.sans(11))
                .foregroundStyle(PaperInk.muted)
            Spacer(minLength: 8)
            HStack(spacing: 8) {
                Button(L("Cancel")) { model.cancel() }.buttonStyle(ManagementQuietButtonStyle())
                Button(snap.isRenaming ? L("Rename") : L("Create")) { model.submit() }
                    .buttonStyle(ManagementPrimaryButtonStyle())
                    .disabled(!model.canSubmit)
            }
        }
    }

    @ViewBuilder
    private func errorBanner(_ snap: ManagementSnapshot) -> some View {
        ManagementErrorSlot(message: snap.error)
    }

    // MARK: Folders

    private func foldersBody(_ snap: ManagementSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            ManagementTitle(ManagementModel.heading(for: snap))
            input(placeholder: L("New folder name"))
            errorBanner(snap)
            boundedList(maxHeight: 280, count: max(snap.folders.count, 1), rowHeight: 36) {
                if snap.folders.isEmpty {
                    emptyState(.folders)
                } else {
                    ForEach(Array(snap.folders.enumerated()), id: \.element.id) { index, folder in
                        folderRow(folder, position: index)
                    }
                }
            }
            if snap.folderConfirm != nil {
                folderDeleteConfirm()
            }
            actions(snap)
        }
    }

    private func folderRow(_ folder: ManagedFolder, position: Int) -> some View {
        ManagementHoverRow(selected: model.flashedRow == folder.id) {
            ManagementEntityIconButton(stored: folder.icon) {
                model.openIconPicker(target: .folder(folder.id))
            }
            Text(folder.name)
                .font(TallyType.sans(12.5))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.perform { $0.startRename(folder: folder.id) } }
            ManagementIconRowAction(icon: "tabler:arrow-up", help: L("Move up"), revealOnActive: true) {
                model.perform { $0.moveFolder(folder.id, position: max(position - 1, 0)) }
            }
            ManagementIconRowAction(icon: "tabler:arrow-down", help: L("Move down"), revealOnActive: true) {
                model.perform { $0.moveFolder(folder.id, position: position + 1) }
            }
            ManagementIconRowAction(icon: "tabler:x", help: L("Delete")) { model.perform { $0.requestFolderDelete(folder.id) } }
        }
    }

    private func folderDeleteConfirm() -> some View {
        deleteConfirm(title: L("Delete this folder?"), consequence: L("Its projects move to No folder."))
    }

    // MARK: Projects

    private func projectsBody(_ snap: ManagementSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                ManagementTitle(ManagementModel.heading(for: snap))
                Spacer()
                ManagementTextAction(title: L("Sections ›"), help: L("Manage sections")) { model.showSections() }
            }
            input(placeholder: snap.renamingProject != nil ? L("Project name") : model.newProjectPlaceholder)
            errorBanner(snap)
            boundedList(maxHeight: 240, count: max(snap.projects.count, 1), rowHeight: 34) {
                if snap.projects.isEmpty {
                    emptyState(.projects)
                } else {
                    ForEach(snap.projects) { project in
                        projectRow(project, selected: snap.folderPicker == project.id || model.flashedRow == project.id)
                    }
                }
            }
            if let project = snap.folderPicker {
                folderChooser(project: project, folders: snap.folders)
            }
            actions(snap)
        }
    }

    private func projectRow(_ project: ManagedProject, selected: Bool) -> some View {
        ManagementHoverRow(selected: selected) {
            ManagementEntityIconButton(stored: project.icon) {
                model.openIconPicker(target: .project(project.id))
            }
            Circle()
                .fill(Color(hexString: project.color) ?? PaperInk.priority(4))
                .frame(width: 8, height: 8)
                .accessibilityHidden(true)
            Text(project.name)
                .font(TallyType.sans(12.5))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.perform { $0.openProjectRename(project: project.id) } }
            ManagementTextAction(title: ManagementModel.folderControlLabel(for: project), help: ManagementModel.moveToFolderLabel, bordered: true) {
                model.perform { $0.openFolderPicker(project: project.id) }
            }
            ManagementTextAction(title: ManagementModel.addSectionLabel, help: L("Add section…")) {
                model.perform { $0.openSection(project: project.id) }
            }
        }
    }

    private func folderChooser(project: String, folders: [ManagedFolder]) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(ManagementModel.moveToFolderLabel.uppercased())
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
            ChooserRow(name: L("No folder")) { model.perform { $0.fileProject(project, folder: nil) } }
            ForEach(folders) { folder in
                ChooserRow(name: folder.name) { model.perform { $0.fileProject(project, folder: folder.id) } }
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(PaperInk.background, in: RoundedRectangle(cornerRadius: 6))
    }

    // MARK: Sections

    private func sectionsBody(_ snap: ManagementSnapshot) -> some View {
        let renaming = snap.renamingSection != nil
        return VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline) {
                ManagementTitle(renaming ? L("Rename section") : L("Sections"))
                Spacer()
                ManagementTextAction(title: L("‹ Projects"), help: L("Back to projects")) { model.showProjects() }
            }
            if renaming { input(placeholder: L("Section name")) }
            errorBanner(snap)
            let rows = snap.sectionGroups.reduce(0) { $0 + 1 + $1.sections.count }
            let noSections = snap.sectionGroups.allSatisfy { $0.sections.isEmpty }
            boundedList(maxHeight: 320, count: rows + (noSections ? 2 : 0), rowHeight: 32, spacing: 12) {
                if noSections { emptyState(.sections) }
                ForEach(snap.sectionGroups) { group in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text(group.projectName)
                                .font(TallyType.sans(12, weight: .semibold))
                                .foregroundStyle(PaperInk.muted)
                            Spacer()
                            ManagementTextAction(title: ManagementModel.addSectionLabel, help: L("Add section…")) {
                                model.perform { $0.openSection(project: group.project) }
                            }
                        }
                        ForEach(group.sections) { section in
                            sectionRow(section, selected: model.flashedRow == section.id || snap.renamingSection == section.id)
                        }
                    }
                }
            }
            if let id = snap.sectionConfirm, let section = snap.sectionGroups.lazy.flatMap(\.sections).first(where: { $0.id == id }) {
                sectionDeleteConfirm(section)
            }
            if renaming { actions(snap) }
        }
    }

    private func sectionRow(_ section: ManagedSection, selected: Bool) -> some View {
        ManagementHoverRow(selected: selected) {
            ManagementEntityIconButton(stored: section.icon) {
                model.openIconPicker(target: .section(section.id))
            }
            Text(section.name)
                .font(TallyType.sans(12.5))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.perform { $0.startRename(section: section.id) } }
            ManagementIconRowAction(icon: "tabler:arrow-up", help: L("Move up"), revealOnActive: true) {
                model.perform { $0.moveSection(section.id, up: true) }
            }
            ManagementIconRowAction(icon: "tabler:arrow-down", help: L("Move down"), revealOnActive: true) {
                model.perform { $0.moveSection(section.id, up: false) }
            }
            ManagementIconRowAction(icon: "tabler:x", help: L("Delete")) {
                model.perform { $0.requestSectionDelete(section.id) }
            }
        }
    }

    private func sectionDeleteConfirm(_ section: ManagedSection) -> some View {
        deleteConfirm(title: LF("Delete {}?", section.name), consequence: section.deleteConsequence)
    }

    /// The person and section delete confirmation: return cancels (in Rust,
    /// through `handleKey`), and only the danger button sends `.confirm`.
    private func deleteConfirm(title: String, consequence: String) -> some View {
        DestructiveConfirm(
            title: title,
            consequence: consequence,
            confirmLabel: L("Delete"),
            error: nil,
            onCancel: { model.cancelDelete() },
            onConfirm: { model.confirmDelete() }
        )
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(PaperInk.dangerBackground, in: RoundedRectangle(cornerRadius: 6))
    }

    // MARK: People

    private func peopleBody(_ snap: ManagementSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            ManagementTitle(ManagementModel.heading(for: snap))
            input(placeholder: snap.renamingPerson != nil ? L("Person name") : L("New person name"))
            errorBanner(snap)
            boundedList(maxHeight: 240, count: max(snap.people.count, 1), rowHeight: 36) {
                if snap.people.isEmpty {
                    emptyState(.people)
                } else {
                    ForEach(snap.people) { person in
                        personRow(person, selected: model.flashedRow == person.id || snap.renamingPerson == person.id)
                    }
                }
            }
            if let id = snap.personConfirm, let person = snap.people.first(where: { $0.id == id }) {
                deleteConfirm(title: LF("Delete {}?", person.name), consequence: person.deleteConsequence)
            }
            actions(snap)
        }
    }

    private func personRow(_ person: ManagedPerson, selected: Bool) -> some View {
        ManagementHoverRow(selected: selected) {
            Text(person.handle.map { "\(person.name) · \($0)" } ?? person.name)
                .font(TallyType.sans(12.5))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.perform { $0.startRename(person: person.id) } }
            if let waiting = person.waitingLabel {
                Text(waiting)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
                    .lineLimit(1)
                    .fixedSize()
            }
            ManagementIconRowAction(icon: "tabler:x", help: L("Delete")) {
                model.perform { $0.requestPersonDelete(person.id) }
            }
        }
    }

    /// An empty list teaches how to fill it, in the list's own place.
    private func emptyState(_ mode: ManagementMode) -> some View {
        Text(ManagementModel.emptyCopy(for: mode))
            .font(TallyType.sans(12))
            .foregroundStyle(PaperInk.muted)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(8)
    }

    // MARK: Layout

    /// A list that grows with its rows up to `maxHeight`, then scrolls
    /// (`max_h(...).overflow_y_scroll()`).
    private func boundedList<Content: View>(
        maxHeight: CGFloat, count: Int, rowHeight: CGFloat, spacing: CGFloat = 2,
        @ViewBuilder content: () -> Content
    ) -> some View {
        let natural = CGFloat(count) * (rowHeight + spacing)
        return Group {
            if natural <= maxHeight {
                VStack(alignment: .leading, spacing: spacing, content: content)
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: spacing, content: content)
                }
                .frame(height: maxHeight)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// A row in the folder chooser.
private struct ChooserRow: View {
    let name: String
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            Text(name)
                .font(TallyType.sans(12))
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(hovering ? PaperInk.hover : .clear, in: RoundedRectangle(cornerRadius: 4))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}
