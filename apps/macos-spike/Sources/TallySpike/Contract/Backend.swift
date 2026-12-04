// The seam between the SwiftUI views and whatever feeds them.
//
// Views only ever see these value types and this protocol. The mock backend
// implements it for UI work; the Rust bridge implements it through an adapter
// (wave 2). Owned by the lead: change it only by agreement, because every
// spike agent builds against it.

import Foundation

/// One task row, already formatted by the view model.
struct TaskRowModel: Identifiable, Hashable, Sendable {
    /// The task's ULID.
    let id: String
    /// The title as typed (inline markdown is not rendered in the spike).
    let title: String
    /// Secondary text: dates, project, person. May be empty.
    let meta: String
    /// 1 (most urgent) through 4.
    let priority: Int
}

/// A section heading drawn before `beforeIndex` in a project view.
struct HeadingModel: Hashable, Sendable {
    /// Index into `ListSnapshot.rows` this heading precedes.
    let beforeIndex: Int
    let name: String
}

/// What a sidebar row is.
enum SidebarKindModel: Hashable, Sendable {
    case inbox, today, waiting, all
    case project(id: String)
    case folder(id: String)
    /// A non-clickable heading above unfiled projects.
    case heading
}

/// One sidebar row.
struct SidebarItemModel: Identifiable, Hashable, Sendable {
    /// Stable id: "inbox", "today", "waiting", "all", "project:<id>",
    /// "folder:<id>", or "heading:<n>".
    let id: String
    let kind: SidebarKindModel
    let label: String
    /// Open tasks the row covers; 0 hides the badge.
    let count: UInt32
    /// 0 for fixed rows and folders, 1 for projects inside a folder.
    let depth: UInt8
    /// Optional project colour, "#RRGGBB".
    let color: String?
}

/// Everything the list window draws, rebuilt after every change.
struct ListSnapshot: Sendable {
    var rows: [TaskRowModel]
    var headings: [HeadingModel]
    var selectedID: String?
    /// The screen title: "All tasks", "Inbox", a project name…
    var title: String
    var query: String
    var sidebar: [SidebarItemModel]
    /// The sidebar row matching the current filter, if any.
    var activeSidebarID: String?
    /// Started tasks and the WIP cap.
    var wip: (started: UInt32, cap: UInt8)
    /// A refusal to show, such as "could not complete the task: …".
    var error: String?
}

/// A key the list understands, independent of how SwiftUI delivered it.
enum ListKey: Sendable {
    case up, down
    /// Complete the selected task.
    case enter
    /// Clear the search.
    case escape
    /// Start the selected task (space).
    case start
    /// Snooze until tomorrow (s).
    case snooze
    /// Drop the selected task (x).
    case drop
}

struct BackendError: Error, Sendable {
    let message: String
}

/// The list's backend. Every call returns the snapshot to draw next, so the
/// views never hold state the backend does not know about.
@MainActor
protocol TallyBackend: AnyObject {
    func snapshot() -> ListSnapshot
    func send(_ key: ListKey) -> ListSnapshot
    func select(id: String) -> ListSnapshot
    func chooseSidebar(id: String) -> ListSnapshot
    func setQuery(_ query: String) -> ListSnapshot
    /// Files one line of capture text, in the current project when the list
    /// shows one.
    func capture(_ text: String) throws -> ListSnapshot
    func complete(id: String) -> ListSnapshot
}
