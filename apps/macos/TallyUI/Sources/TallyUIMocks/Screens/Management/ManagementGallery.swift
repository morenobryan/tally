// Gallery entry for the management modal, running on MockManagementBackend.
//
//   TALLY_GALLERY=management swift run TallyGallery
//   TALLY_GALLERY_MANAGEMENT=projects|selected (Projects, second row selected)|folders|sections|people|icons|confirm|section|rename|error|folderdelete|chooser|closed
//       newproject: the folder menu's "New project in folder…" (Life)
//       empty-projects|empty-folders|empty-people|empty-sections: an empty vault
//   TALLY_GALLERY_TRACE=1   print each snapshot change and action to stderr

@testable import TallyUI
import SwiftUI

enum ManagementGallery {
    @MainActor
    static func make() -> AnyView {
        let start = ProcessInfo.processInfo.environment["TALLY_GALLERY_MANAGEMENT"] ?? "projects"
        let backend = start.hasPrefix("empty-") ? MockManagementBackend() : MockManagementBackend.sample()
        let model = ManagementModel(backend: backend, catalog: MockManagementIconCatalog())
        model.perform { backend in
            switch start {
            case "empty-projects": backend.openProjects()
            case "empty-folders": backend.openFolders()
            case "empty-people": backend.openPeople()
            case "empty-sections": backend.openSections()
            case "newproject":
                FolderMenuAction.newProject.apply(to: backend, folder: "f-life")
            case "folders": backend.openFolders()
            case "sections": backend.openSections()
            case "people": backend.openPeople()
            case "confirm": backend.requestArchive(project: "p-home")
            case "section": backend.openSection(project: "p-work")
            case "rename": backend.openFolders(); backend.startRename(folder: "f-life")
            case "error":
                backend.openProjects()
                backend.setInput("work")
                _ = backend.handleKey(.enter)
            case "folderdelete": backend.openFolders(); backend.requestFolderDelete("f-life")
            case "chooser": backend.openProjects(); backend.openFolderPicker(project: "p-garden")
            case "closed": break
            case "selected": backend.openProjects()
            default: backend.openProjects()
            }
        }
        if start == "selected" { _ = model.handle(.down); _ = model.handle(.down) }
        if start == "icons" { model.openIconPicker(target: .project("p-work")) }
        if start == "newproject" { model.newProjectFolder = "f-life" }
        return AnyView(ManagementGalleryHost(model: model))
    }
}

/// A stand-in window: a few entry points like the sidebar's, with the modal on top.
private struct ManagementGalleryHost: View {
    @ObservedObject var model: ManagementModel
    @State private var lastAction = ""
    private let trace = ProcessInfo.processInfo.environment["TALLY_GALLERY_TRACE"] == "1"

    var body: some View {
        ZStack {
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 6) {
                    Button(L("+ Project")) { model.perform { $0.openProjects() } }
                    Button(L("+ Folder")) { model.perform { $0.openFolders() } }
                    Button(L("People")) { model.perform { $0.openPeople() } }
                    Divider()
                    ForEach(model.snapshot.projects) { project in
                        HStack(spacing: 6) {
                            Circle().fill(Color(hexString: project.color) ?? PaperInk.faint).frame(width: 7, height: 7)
                            Text(project.name).font(TallyType.sans(13))
                        }
                    }
                    Spacer()
                }
                .buttonStyle(ManagementQuietButtonStyle())
                .padding(16)
                .frame(width: PaperInk.sidebarWidth, alignment: .leading)
                .frame(maxHeight: .infinity)
                .background(PaperInk.panel)

                VStack(alignment: .leading, spacing: 14) {
                    Text(verbatim: "Work").font(TallyType.screenTitle)
                    HStack(spacing: 8) {
                        Button(L("Add section…")) { model.perform { $0.openSection(project: "p-work") } }
                        Button(L("Rename…")) { model.perform { $0.openProjectRename(project: "p-work") } }
                        Button(L("Change icon…")) { model.perform { $0.openIconPicker(target: .project("p-work")) } }
                        Button(L("Archive…")) { model.perform { $0.requestArchive(project: "p-work") } }
                    }
                    .buttonStyle(ManagementQuietButtonStyle())
                    Text(L("Colour").uppercased()).font(TallyType.label).foregroundStyle(PaperInk.muted)
                    ManagementProjectColourRow(current: model.snapshot.projects.first { $0.id == "p-work" }?.color) { color in
                        model.perform { $0.setProjectColor("p-work", color: color) }
                    }
                    Text(verbatim: lastAction).font(TallyType.meta).foregroundStyle(PaperInk.muted)
                    Spacer()
                }
                .padding(PaperInk.gutter)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .background(PaperInk.background)
            }
            .foregroundStyle(PaperInk.text)

            ManagementModal(model: model)
        }
        .onAppear {
            model.onAction = { action in
                lastAction = String(describing: action)
                if trace { FileHandle.standardError.write(Data("management action: \(action)\n".utf8)) }
            }
        }
        .onChange(of: model.snapshot) { _, snap in
            guard trace else { return }
            let line = "management snapshot: mode=\(snap.mode) input=\(snap.input.debugDescription) error=\(snap.error ?? "-") confirm=\(snap.confirm?.project ?? "-") picker=\(snap.iconPicker.map { "\($0.query.debugDescription)#\($0.selected)/\($0.category ?? "all")" } ?? "-") folders=\(snap.folders.map(\.name)) projects=\(snap.projects.map { "\($0.name):\($0.icon ?? "-")" }) people=\(snap.people.map(\.name))\n"
            FileHandle.standardError.write(Data(line.utf8))
        }
    }
}
