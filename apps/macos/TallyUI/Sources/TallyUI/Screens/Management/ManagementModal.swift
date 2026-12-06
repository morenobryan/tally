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
                // Top-anchored: a card that grows (a chooser, an error) grows down.
                surface(snap)
                    .frame(maxHeight: .infinity, alignment: .top)
                    .padding(.top, ManagementStyle.topInset)
                    .padding(.bottom, 12)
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
            HStack(alignment: .center) {
                tabs(snap.mode)
                Spacer()
                // Sections is a sub-view of Projects: its door and its way back
                // sit beside the tabs, not on a row of their own.
                if snap.mode == .projects {
                    ManagementTextAction(title: L("Sections ›"), help: L("Manage sections")) { model.showSections() }
                } else if snap.mode == .sections {
                    ManagementTextAction(title: L("‹ Projects"), help: L("Back to projects")) { model.showProjects() }
                }
            }
            switch snap.mode {
            case .folders: foldersBody(snap)
            case .projects: projectsBody(snap)
            case .sections: sectionsBody(snap)
            case .people: peopleBody(snap)
            case .closed: EmptyView()
            }
        }
        .managementCard(width: ManagementStyle.panelWidth)
        .padding(10) // room for the shadow
        // Hangs from the top when it fits (the modal top-anchors it); otherwise it scrolls (`max_h(95%)`, `overflow_y_scroll`).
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
        "\(snap.mode)-\(snap.iconPicker != nil)-\(snap.confirm != nil)-\(snap.renamingSection != nil)-\(snap.personConfirm != nil)-\(snap.sectionConfirm != nil)-\(model.selectedRow ?? "")-\(snap.folderPicker ?? "")"
    }

    private func focusForState(_ snap: ManagementSnapshot) {
        // The Sections tab has a field only while a section is being renamed,
        // and an open delete confirmation owns the keyboard (return cancels).
        let hasField = snap.mode != .closed && (snap.mode != .sections || snap.renamingSection != nil)
        let wantsInput = snap.iconPicker == nil && snap.confirm == nil && hasField
            && snap.personConfirm == nil && snap.sectionConfirm == nil
            // Arrowing onto a row (or the folder chooser) takes the keys from the field.
            && model.selectedRow == nil && snap.folderPicker == nil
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
                (segment, ManagementModel.tabTitle(segment, snapshot: model.snapshot))
            },
            active: ManagementModel.segment(for: mode),
            enabled: model.tabsEnabled
        ) { model.openTab($0) }
        .help(model.tabsEnabled ? L("⌃Tab and ⌃⇧Tab switch tabs") : L("Finish or cancel the rename to switch tabs"))
    }

    // MARK: Shared pieces

    static func nameOutlineColor(_ outline: ManagementModel.NameOutline) -> Color {
        switch outline {
        case .accent: PaperInk.accent
        case .danger: PaperInk.danger
        case .dim: PaperInk.border
        }
    }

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
            .strokeBorder(Self.nameOutlineColor(ManagementModel.nameOutline(
                hasError: model.snapshot.error != nil, rowSelected: model.selectedRow != nil)), lineWidth: 1))
    }

    @ViewBuilder
    private func actions(_ snap: ManagementSnapshot) -> some View {
        if ManagementModel.showsFooterActions(snap) { actionRow(snap) }
    }

    /// The footer: the keys that work now (⌃Tab and the arrows have no other
    /// cue), then Close (Cancel while renaming) and, where there is a name
    /// field, the primary button.
    private func actionRow(_ snap: ManagementSnapshot) -> some View {
        let hasField = snap.mode != .sections || snap.renamingSection != nil
        return HStack {
            // Hints drop by rank when narrow (never shrink under the 11 pt floor).
            ViewThatFits(in: .horizontal) {
                ForEach(Array(FooterHints.variants(ManagementModel.footerHintItems(snap, selectedRow: model.selectedRow)).enumerated()), id: \.offset) { _, variant in
                    HStack(spacing: 14) { ForEach(variant, id: \.self) { FooterHintLabel(hint: $0) } }
                }
            }
            .font(TallyType.sans(11))
            .foregroundStyle(PaperInk.muted)
            .clipped()
            Spacer(minLength: 8)
            HStack(spacing: 8) {
                Button(ManagementModel.dismissLabel(snap)) { model.cancel() }.buttonStyle(ManagementQuietButtonStyle())
                if hasField {
                    Button(snap.isRenaming ? L("Rename") : L("Create")) { model.submit() }
                        .buttonStyle(ManagementPrimaryButtonStyle())
                        .disabled(!model.canSubmit)
                }
            }
        }
    }

    @ViewBuilder
    private func errorBanner(_ snap: ManagementSnapshot) -> some View {
        ManagementErrorSlot(message: snap.error, reserved: model.errorSlotHeight > 0)
    }

    /// The small heading under the tabs, when there is something to say.
    @ViewBuilder
    private func heading(_ snap: ManagementSnapshot) -> some View {
        if let text = ManagementModel.heading(for: snap) { ManagementTitle(text) }
    }

    // MARK: Folders

    private func foldersBody(_ snap: ManagementSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            heading(snap)
            input(placeholder: L("New folder name"))
            errorBanner(snap)
            boundedList(maxHeight: 280, count: max(snap.folders.count, 1), rowHeight: 36) {
                if snap.folders.isEmpty {
                    emptyState(.folders)
                } else {
                    ForEach(Array(snap.folders.enumerated()), id: \.element.id) { index, folder in
                        folderRow(folder, position: index, confirming: snap.folderConfirm == folder.id)
                    }
                }
            }
            if snap.folderConfirm != nil {
                folderDeleteConfirm()
            }
            actions(snap)
        }
    }

    private func folderRow(_ folder: ManagedFolder, position: Int, confirming: Bool) -> some View {
        ManagementHoverRow(selected: model.isMarked(folder.id), confirming: confirming) {
            ManagementEntityIconButton(stored: folder.icon) {
                model.openIconPicker(target: .folder(folder.id))
            }
            Text(folder.name)
                .font(TallyType.sans(13))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.perform { $0.startRename(folder: folder.id) } }
            ManagementIconRowAction(icon: "tabler:pencil", help: L("Rename"), revealOnActive: true) {
                model.perform { $0.startRename(folder: folder.id) }
            }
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
        deleteConfirm(title: ManagementModel.folderDeleteTitle(model.snapshot), consequence: L("Its projects move to No folder."))
    }

    // MARK: Projects

    private func projectsBody(_ snap: ManagementSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            heading(snap)
            input(placeholder: snap.renamingProject != nil ? L("Project name") : model.newProjectPlaceholder)
            errorBanner(snap)
            boundedList(maxHeight: 240, count: max(snap.projects.count, 1), rowHeight: 34) {
                if snap.projects.isEmpty {
                    emptyState(.projects)
                } else {
                    ForEach(snap.projects) { project in
                        projectRow(project, selected: model.isMarked(project.id))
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
                .font(TallyType.sans(13))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.perform { $0.openProjectRename(project: project.id) } }
            ManagementTextAction(title: ManagementModel.folderControlLabel(for: project), help: ManagementModel.moveToFolderLabel, bordered: true) {
                model.openFolderChooser(project: project.id)
            }
            ManagementIconRowAction(icon: "tabler:plus", help: ManagementModel.addSectionLabel, revealOnActive: true) {
                model.perform { $0.openSection(project: project.id) }
            }
            ManagementIconRowAction(icon: "tabler:pencil", help: L("Rename"), revealOnActive: true) {
                model.perform { $0.openProjectRename(project: project.id) }
            }
        }
    }

    private func folderChooser(project: String, folders: [ManagedFolder]) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(ManagementModel.moveToFolderLabel.uppercased())
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
            ChooserRow(name: L("No folder"), highlighted: model.folderChoice == 0, current: model.chooserCurrent == 0) { model.perform { $0.fileProject(project, folder: nil) } }
            ForEach(Array(folders.enumerated()), id: \.element.id) { index, folder in
                ChooserRow(name: folder.name, highlighted: model.folderChoice == index + 1, current: model.chooserCurrent == index + 1) { model.perform { $0.fileProject(project, folder: folder.id) } }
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
            heading(snap)
            if renaming { input(placeholder: L("Section name")) }
            errorBanner(snap)
            let rows = snap.sectionGroups.reduce(0) { $0 + 1 + $1.sections.count }
            let noSections = snap.sectionGroups.allSatisfy { $0.sections.isEmpty }
            boundedList(maxHeight: 320, count: rows + (noSections ? 2 : 0), rowHeight: 32, spacing: 12) {
                if noSections { emptyState(.sections, hasProjects: !snap.projects.isEmpty) }
                ForEach(snap.sectionGroups) { group in
                    VStack(alignment: .leading, spacing: 2) {
                        SectionGroupHeader(name: group.projectName) {
                            model.perform { $0.openSection(project: group.project) }
                        }
                        ForEach(group.sections) { section in
                            sectionRow(section, selected: model.isMarked(section.id), confirming: snap.sectionConfirm == section.id)
                        }
                    }
                }
            }
            if let id = snap.sectionConfirm, let section = snap.sectionGroups.lazy.flatMap(\.sections).first(where: { $0.id == id }) {
                sectionDeleteConfirm(section)
            }
            actions(snap)
        }
    }

    private func sectionRow(_ section: ManagedSection, selected: Bool, confirming: Bool) -> some View {
        ManagementHoverRow(selected: selected, confirming: confirming) {
            ManagementEntityIconButton(stored: section.icon) {
                model.openIconPicker(target: .section(section.id))
            }
            Text(section.name)
                .font(TallyType.sans(13))
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.perform { $0.startRename(section: section.id) } }
            ManagementIconRowAction(icon: "tabler:pencil", help: L("Rename"), revealOnActive: true) {
                model.perform { $0.startRename(section: section.id) }
            }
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
            heading(snap)
            input(placeholder: snap.renamingPerson != nil ? L("Person name") : L("New person name"))
            errorBanner(snap)
            boundedList(maxHeight: 240, count: max(snap.people.count, 1), rowHeight: 36) {
                if snap.people.isEmpty {
                    emptyState(.people)
                } else {
                    ForEach(snap.people) { person in
                        personRow(person, selected: model.isMarked(person.id), confirming: snap.personConfirm == person.id)
                    }
                }
            }
            if let id = snap.personConfirm, let person = snap.people.first(where: { $0.id == id }) {
                deleteConfirm(title: LF("Delete {}?", person.name), consequence: person.deleteConsequence)
            }
            actions(snap)
        }
    }

    private func personRow(_ person: ManagedPerson, selected: Bool, confirming: Bool) -> some View {
        ManagementHoverRow(selected: selected, confirming: confirming) {
            Text(person.handle.map { "\(person.name) · \($0)" } ?? person.name)
                .font(TallyType.sans(13))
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
            ManagementIconRowAction(icon: "tabler:pencil", help: L("Rename"), revealOnActive: true) {
                model.perform { $0.startRename(person: person.id) }
            }
            ManagementIconRowAction(icon: "tabler:x", help: L("Delete")) {
                model.perform { $0.requestPersonDelete(person.id) }
            }
        }
    }

    /// An empty list teaches how to fill it, in the list's own place.
    private func emptyState(_ mode: ManagementMode, hasProjects: Bool = true) -> some View {
        Text(ManagementModel.emptyCopy(for: mode, hasProjects: hasProjects))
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

/// A project's name over its sections; "Add section" appears on hover.
private struct SectionGroupHeader: View {
    let name: String
    let add: () -> Void
    @State private var hovering = false

    var body: some View {
        HStack {
            Text(name)
                .font(TallyType.sans(12, weight: .semibold))
                .foregroundStyle(PaperInk.muted)
            Spacer()
            ManagementIconRowAction(icon: "tabler:plus", help: ManagementModel.addSectionLabel, revealOnActive: true, action: add)
        }
        .environment(\.managementRowActive, hovering)
        .onHover { hovering = $0 }
    }
}

/// A row in the folder chooser.
private struct ChooserRow: View {
    let name: String
    /// The keyboard's choice (↑ ↓): the selection fill plus an accent outline.
    var highlighted = false
    /// The project's folder now: a check, so it is not colour alone.
    var current = false
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text(name)
                    .font(TallyType.sans(12))
                Spacer(minLength: 0)
                if current {
                    TallyIcon("tabler:check", size: 13, color: PaperInk.muted)
                        .accessibilityHidden(true)
                }
            }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(highlighted ? PaperInk.selected : (hovering ? PaperInk.hover : .clear), in: RoundedRectangle(cornerRadius: 4))
                .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(highlighted ? PaperInk.accent : .clear, lineWidth: 1))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .accessibilityValue(current ? L("Current") : "")
    }
}
