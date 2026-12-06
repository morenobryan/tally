// Gallery entry for the Shell screen: the shell on MockShellBackend with
// placeholder screens. TALLY_GALLERY_SHELL picks a state to look at:
//
//   (unset)        List, All filter
//   sheet          the keyboard reference open
//   drag           a task drag in progress (drop targets shown)
//   banner         Waiting screen with a notice banner
//   day            the Day screen (Day row active)
//   triage         Triage, full window
//   collapsed      the Work folder collapsed
//   attention      projects sorted by Needs attention
//   startup-error  the startup error window content
//   icons          Tabler icons at several sizes and tints

import SwiftUI

enum ShellGallery {
    @MainActor
    static func make() -> AnyView {
        let variant = ProcessInfo.processInfo.environment["TALLY_GALLERY_SHELL"] ?? ""
        switch variant {
        case "startup-error":
            return AnyView(StartupErrorView(error: StartupErrorModel(
                message: "Another copy of Tally already has the vault open.",
                recovery: "Switch to the running copy of Tally, or quit it with Command-Q, then choose Try Again. Do not delete the vault lock file."
            )))
        case "icons":
            return AnyView(IconSampler())
        default:
            break
        }
        let backend = MockShellBackend()
        let model = ShellModel(backend: backend)
        switch variant {
        case "sheet": model.shortcutsOpen = true
        case "drag": model.taskDragActive = true
        case "banner":
            backend.showMode(.waiting)
            backend.post("Could not back up: the disk is full. Check the folder and try again.")
        case "day": backend.showMode(.day)
        case "triage": backend.showMode(.triage)
        case "collapsed": backend.toggleFolder("f-work")
        case "attention": backend.setSidebarSort(.needsAttention)
        default: break
        }
        return AnyView(ShellView(model: model, content: placeholder, projectMenu: { _ in
            AnyView(Group {
                Button(L("Rename…")) {}
                Button(L("Change icon…")) {}
                Button(L("Add section…")) {}
            })
        }, folderMenu: { id in
            AnyView(FolderContextMenu(folder: id) { _, _ in })
        }))
    }

    /// Stand-in screens until the screen agents' views plug in.
    @MainActor
    static func placeholder(_ mode: AppMode) -> AnyView {
        AnyView(PlaceholderScreen(mode: mode))
    }
}

private struct PlaceholderScreen: View {
    let mode: AppMode
    @Environment(ShellModel.self) private var shell

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(verbatim: title)
                .font(TallyType.screenTitle)
            Text(verbatim: "Placeholder for the \(mode.rawValue) screen. ? opens the keyboard reference (List), tab toggles Triage.")
                .font(TallyType.meta)
                .foregroundStyle(PaperInk.muted)
            if let notice = shell.snapshot.notice {
                Text(verbatim: notice).font(TallyType.meta).foregroundStyle(PaperInk.danger)
            }
            Spacer()
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.top, 12)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private var title: String {
        if mode == .list {
            switch shell.snapshot.viewFilter {
            case .all: return "All tasks"
            case .inbox: return "Inbox"
            case .today: return "Today"
            case .waiting: return "Waiting"
            case let .project(id): return shell.snapshot.sidebar.first { $0.kind == .project(id) }?.label ?? id
            }
        }
        return mode.rawValue.capitalized
    }
}

private struct IconSampler: View {
    private let names = ["tabler:folder", "tabler:inbox", "tabler:sun", "tabler:hourglass", "tabler:list-check",
                         "tabler:calendar", "tabler:rocket", "tabler:plant", "tabler:book", "tabler:home",
                         "tabler:not-a-real-icon"]

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            ForEach([12.0, 14, 24, 48], id: \.self) { size in
                HStack(spacing: 14) {
                    Text(verbatim: "\(Int(size))").font(TallyType.meta).frame(width: 28)
                    ForEach(Array(names.enumerated()), id: \.offset) { index, name in
                        TallyIcon(name, size: size, color: index.isMultiple(of: 2) ? PaperInk.text : PaperInk.accent)
                            .border(PaperInk.border.opacity(0.4))
                    }
                }
            }
            Text(verbatim: "\(TablerIcons.all.count) icons, \(TablerIcons.categories.count) categories; search(\"house\"): "
                + TablerIcons.search("house", limit: 6).map(\.name).joined(separator: ", "))
                .font(TallyType.meta)
            Spacer()
        }
        .padding(48)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(PaperInk.background)
        .foregroundStyle(PaperInk.text)
    }
}
