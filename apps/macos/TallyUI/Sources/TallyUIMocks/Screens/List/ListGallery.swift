// Gallery entry for the List screen: the list column on `MockListBackend`,
// beside a plain stand-in sidebar (the Shell owns the real one) whose rows
// switch filters and accept dropped tasks, so drag and drop can be tried.
// Env switches: see ListBench.swift.

@testable import TallyUI
import AppKit
import SwiftUI

enum ListGallery {
    /// The gallery's App body can be evaluated again (activation changes do
    /// it); keep one model so state survives instead of resetting mid-run.
    @MainActor private static var cached: AnyView?

    @MainActor
    static func make() -> AnyView {
        if let cached { return cached }
        let backend: MockListBackend
        switch ListGalleryOptions.filter {
        case "empty": backend = .empty()
        case "project": backend = MockListBackend(taskCount: ListGalleryOptions.rowCount, filter: .project("pr-planning"))
        case "inbox": backend = MockListBackend(taskCount: ListGalleryOptions.rowCount, filter: .inbox)
        case "today": backend = MockListBackend(taskCount: ListGalleryOptions.rowCount, filter: .today)
        case "waiting": backend = MockListBackend(taskCount: ListGalleryOptions.rowCount, filter: .waiting)
        default: backend = MockListBackend(taskCount: ListGalleryOptions.rowCount)
        }
        if let snoozed = ListGalleryOptions.snoozed, !snoozed.isEmpty, snoozed != "0" {
            return makeView(snoozedBackend(snoozed))
        }
        addRepeats(backend)
        return makeView(backend)
    }

    /// Two rows near the top repeat, so the gallery shows the repeat icon
    /// and rule on the second line.
    @MainActor
    static func addRepeats(_ backend: MockListBackend) {
        let rows = backend.snapshot().rows
        for (index, label) in [(1, "every 3 days"), (4, "every mon")] where rows.indices.contains(index) {
            backend.setRepeatLabel(label, for: rows[index].id)
        }
        backend.reload()
    }

    /// A short list with three snoozed tasks (few rows, so they sit in view).
    /// `1` shows them (View ▸ Show Snoozed on), `select` also selects the
    /// first, and `meta` leaves Show Snoozed off so the header's
    /// "· 3 snoozed" link is what the frame shows.
    @MainActor
    static func snoozedBackend(_ mode: String) -> MockListBackend {
        let short = MockListBackend(taskCount: 7)
        let napping = [
            short.addTask("Renew the passport", priority: 1, dueOn: 2, snoozedUntilDay: 5),
            short.addTask("Read the lease before signing", priority: 2, snoozedUntilDay: 1),
            short.addTask("Sort the **photo archive**", priority: 4, snoozedUntilDay: 12),
        ]
        short.setShowSnoozed(mode != "meta")
        short.reload()
        if mode == "select" { _ = short.select(napping[0]) }
        return short
    }

    @MainActor
    private static func makeView(_ backend: MockListBackend) -> AnyView {
        let model = TaskListScreenModel(backend: backend)
        // The gallery has no shell: the canned strip (TALLY_GALLERY_STRIP) stands in.
        model.nowStrip = .canned(.fromEnvironment)
        let log = IntentLog()
        model.onIntent = { intent in
            if intent != .clearAppNotice { log.items.append("\(intent)") }
        }
        let view = AnyView(ListGalleryView(model: model, backend: backend, log: log))
        cached = view
        return view
    }
}

@MainActor
final class IntentLog {
    var items: [String] = []
}

private struct ListGalleryView: View {
    let model: TaskListScreenModel
    let backend: MockListBackend
    let log: IntentLog

    var body: some View {
        HStack(spacing: 0) {
            StandInSidebar(model: model, backend: backend)
            // The shell gives screens the title strip; stand in for it here.
            TaskListScreen(model: model).padding(.top, PaperInk.titleStrip)
                .dragVeil(active: model.draggingTaskID != nil)
        }
        .background(PaperInk.background)
        .ignoresSafeArea()
        .onAppear {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
                if let window = NSApp.windows.first(where: { $0.isVisible }) {
                    print("list-gallery window=\(window.windowNumber)")
                    fflush(stdout)
                }
            }
            // TALLY_GALLERY_LIST_DRAG=1: a drag in progress, for the veil's screenshot.
            if ProcessInfo.processInfo.environment["TALLY_GALLERY_LIST_DRAG"] == "1" {
                model.draggingTaskID = model.rows.first?.id
            }
            ListAutopilot.start(model: model) { [log] in log.items }
        }
    }
}

/// Not the real sidebar: just enough rows to switch filters and to be drop
/// targets (`drop_target`: only Inbox and projects accept drops).
private struct StandInSidebar: View {
    let model: TaskListScreenModel
    let backend: MockListBackend

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("GALLERY SIDEBAR")
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
                .padding(.bottom, 6)
            row("Inbox", .inbox, drop: .inbox)
            row("Today", .today, drop: nil)
            row("Waiting", .waiting, drop: nil)
            row("All tasks", .all, drop: nil)
            Text("PROJECTS")
                .font(TallyType.label)
                .foregroundStyle(PaperInk.muted)
                .padding(.top, 10)
            ForEach(backend.projects.filter { !$0.archived }, id: \.id) { project in
                row(project.name, .project(project.id), drop: .project(project.id))
                    .contextMenu {
                        ProjectContextMenu(
                            project: TaskList.ProjectHeader(id: project.id, name: project.name, color: project.color, icon: project.icon, folder: project.folder),
                            model: model
                        )
                    }
            }
            Spacer()
        }
        .padding(.top, PaperInk.titleStrip + 8)
        .padding(.horizontal, 10)
        .frame(width: 168)
        .frame(maxHeight: .infinity)
        .background(PaperInk.panel)
    }

    private func row(_ label: String, _ filter: TaskList.ViewFilter, drop: TaskList.DropTarget?) -> some View {
        StandInRow(label: label, active: model.viewFilter == filter) { model.chooseFilter(filter) }
            .taskDropDestination(drop, model: model)
    }
}

private struct StandInRow: View {
    let label: String
    let active: Bool
    let action: () -> Void

    var body: some View {
        Text(label)
            .font(TallyType.sans(13))
            .foregroundStyle(PaperInk.text)
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 6).fill(active ? PaperInk.selected : .clear))
            .contentShape(Rectangle())
            .onTapGesture(perform: action)
    }
}
