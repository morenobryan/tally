// Dragging a task row onto a sidebar row (drag.rs, drag_preview.rs).
//
// The list is the drag source; the Shell's sidebar rows are the targets. The
// payload is `TaskList.DraggedTask` (UTType `dev.tally.task`, JSON). The
// Shell makes a row a target with
//
//     row.taskDropDestination(.project(id), model: listModel) { targeted in … }
//
// which mirrors `drop_target` (only Project and Inbox accept drops; pass nil
// for other rows) and calls `TaskListScreenModel.drop(taskID:on:)`.

import AppKit
import SwiftUI
import UniformTypeIdentifiers

public extension UTType {
    /// A dragged Tally task (in-process only).
    static let tallyTask = UTType(exportedAs: "dev.tally.task")
    /// A dragged section heading (in-process only; the list reorders it).
    static let tallySection = UTType(exportedAs: "dev.tally.section")
    /// A dragged sidebar project (in-process only; the sidebar reorders it).
    static let tallyProject = UTType(exportedAs: "dev.tally.project")
}

public extension TaskList {
    /// The pasteboard type a dragged section heading writes: its section id
    /// as UTF-8.
    static let sectionPasteboardType = NSPasteboard.PasteboardType(UTType.tallySection.identifier)
}

public extension TaskList {
    /// `DraggedTask`: the payload carried while a task row is dragged.
    struct DraggedTask: Codable, Hashable, Sendable, Transferable {
        /// The task being dragged.
        public var id: String
        /// The plain title, for accessibility and logs.
        public var title: String

        public init(id: String, title: String) {
            self.id = id
            self.title = title
        }

        public static var transferRepresentation: some TransferRepresentation {
            CodableRepresentation(contentType: .tallyTask)
        }

        /// The pasteboard type AppKit drag sources write.
        public static let pasteboardType = NSPasteboard.PasteboardType(UTType.tallyTask.identifier)

        /// JSON, as `CodableRepresentation` encodes it.
        public func pasteboardData() -> Data? {
            try? JSONEncoder().encode(self)
        }
    }
}

public extension View {
    /// Makes this view a drop target for dragged tasks. `target` nil means the
    /// row accepts nothing (Today, Waiting, All, folders, headings).
    func taskDropDestination(
        _ target: TaskList.DropTarget?,
        model: TaskListScreenModel,
        isTargeted: @escaping (Bool) -> Void = { _ in }
    ) -> some View {
        modifier(TaskDropModifier(target: target, model: model, isTargeted: isTargeted))
    }
}

private struct TaskDropModifier: ViewModifier {
    let target: TaskList.DropTarget?
    let model: TaskListScreenModel
    let isTargeted: (Bool) -> Void

    func body(content: Content) -> some View {
        if let target {
            content.dropDestination(for: TaskList.DraggedTask.self) { items, _ in
                guard let task = items.first else { return false }
                model.drop(taskID: task.id, on: target)
                return true
            } isTargeted: { isTargeted($0) }
        } else {
            content
        }
    }
}
