// A placeholder backend so the package builds and runs. Wave 1, agent C owns
// this file and replaces it with a realistic mock (fixtures, 5k/50k modes).

import Foundation

@MainActor
final class MockBackend: TallyBackend {
    private var state = ListSnapshot(
        rows: [
            TaskRowModel(id: "1", title: "Draft the Q1 roadmap for sync", meta: "Fri 11 Dec", priority: 2),
            TaskRowModel(id: "2", title: "Reply to the design review", meta: "", priority: 1),
            TaskRowModel(id: "3", title: "Book the dentist", meta: "Home", priority: 4),
        ],
        headings: [],
        selectedID: "1",
        title: "All tasks",
        query: "",
        sidebar: [
            SidebarItemModel(id: "inbox", kind: .inbox, label: "Inbox", count: 2, depth: 0, color: nil),
            SidebarItemModel(id: "all", kind: .all, label: "All tasks", count: 3, depth: 0, color: nil),
        ],
        activeSidebarID: "all",
        wip: (0, 3),
        error: nil
    )

    func snapshot() -> ListSnapshot { state }
    func send(_ key: ListKey) -> ListSnapshot { state }
    func select(id: String) -> ListSnapshot { state.selectedID = id; return state }
    func chooseSidebar(id: String) -> ListSnapshot { state.activeSidebarID = id; return state }
    func setQuery(_ query: String) -> ListSnapshot { state.query = query; return state }
    func capture(_ text: String) throws -> ListSnapshot { state }
    func complete(id: String) -> ListSnapshot { state }
}
