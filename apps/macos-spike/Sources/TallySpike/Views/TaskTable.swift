// The task list: an NSTableView for virtualization and cell reuse, drawing
// rows with AppKit layer cells (`TaskRowCell`).
//
// Why: at 50,000 rows a table with a fixed row height does O(1) layout, only
// ever holds the ~20 visible cells, and reloads by index, so a selection move
// touches two cells. Measured at 50k rows, release build, main-thread CPU per
// held-↓ step (p50 / p95) and per scrolled frame:
//   table + AppKit cells (this)    ~3.7–4.5 / 5.3 ms    scroll ~3.0 ms
//   table + SwiftUI hosted rows    ~9.4 / 11.7 ms       scroll ~6.4 ms
//   LazyVStack in a ScrollView     ~12.1 / 16.2 ms      scroll ~4–5.8 ms
// Hosted rows pay for NSHostingView layout and opaque-region queries on every
// reuse; LazyVStack re-diffs the ForEach on every selection change. Both stay
// selectable with TALLY_SPIKE_DEV_LIST=hosted|lazy for comparison.
//
// The table never takes first responder: SwiftUI focus owns the keyboard
// (see RootView), and this view only draws and reports clicks.

import AppKit
import SwiftUI

struct TaskTable: NSViewRepresentable {
    let model: ListModel
    /// Called when a row is clicked, so the root can give the list focus.
    let onActivate: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        let table = PassiveTableView()
        table.headerView = nil
        table.style = .plain
        table.rowHeight = PaperInk.rowHeight
        table.intercellSpacing = .zero
        table.usesAutomaticRowHeights = false
        table.backgroundColor = .clear
        table.selectionHighlightStyle = .none
        table.gridStyleMask = []
        table.focusRingType = .none
        table.allowsEmptySelection = true
        let column = NSTableColumn(identifier: .init("task"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.dataSource = context.coordinator
        table.delegate = context.coordinator

        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.scrollerStyle = .overlay
        scroll.contentView.drawsBackground = false
        scroll.wantsLayer = true
        scroll.contentView.wantsLayer = true
        table.wantsLayer = true
        context.coordinator.table = table
        return scroll
    }

    /// The list takes whatever space it is offered; never ask AppKit for a
    /// fitting size, which would walk the table's cells.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 400, height: proposal.height ?? 400)
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let coordinator = context.coordinator
        coordinator.actions = RowActions(
            select: { id in
                model.select(id: id)
                onActivate()
            },
            complete: { id in
                model.complete(id: id)
                onActivate()
            }
        )
        coordinator.update(from: model)
    }

    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        weak var table: NSTableView?
        var actions = RowActions(select: { _ in }, complete: { _ in })

        private var rows: [TaskRowModel] = []
        private var slots: [ListSlot] = []
        private var rowsVersion = -1
        private var selectedID: String?
        private var selectedSlot: Int?
        private var completing: [String: Date] = [:]

        func update(from model: ListModel) {
            guard let table else { return }
            // Reading these registers the observation dependencies.
            let version = model.rowsVersion
            let newSelected = model.selectedID
            let newCompleting = model.completing

            if version != rowsVersion {
                rowsVersion = version
                rows = model.rows
                slots = model.slots
                selectedID = newSelected
                completing = newCompleting
                selectedSlot = slotIndex(of: newSelected, near: selectedSlot)
                table.reloadData()
                reveal()
                return
            }

            var dirty = IndexSet()
            if newSelected != selectedID {
                if let old = selectedSlot { dirty.insert(old) }
                selectedID = newSelected
                selectedSlot = slotIndex(of: newSelected, near: selectedSlot)
                if let new = selectedSlot { dirty.insert(new) }
            }
            if newCompleting != completing {
                let changed = Set(newCompleting.keys).symmetricDifference(completing.keys)
                completing = newCompleting
                for id in changed {
                    if let slot = slotIndex(of: id, near: selectedSlot) { dirty.insert(slot) }
                }
            }
            if !dirty.isEmpty {
                table.reloadData(forRowIndexes: dirty, columnIndexes: IndexSet(integer: 0))
                reveal()
            }
        }

        /// Keeps the selection in view, scrolling as little as possible.
        private func reveal() {
            guard let table, let slot = selectedSlot else { return }
            table.scrollRowToVisible(slot)
        }

        /// Finds the slot showing task `id`, searching outward from `hint`
        /// first because the selection usually moves by one row.
        private func slotIndex(of id: String?, near hint: Int?) -> Int? {
            guard let id else { return nil }
            func matches(_ slot: Int) -> Bool {
                guard slots.indices.contains(slot), case let .task(index) = slots[slot] else { return false }
                return rows[index].id == id
            }
            if let hint {
                for offset in 0...3 {
                    if matches(hint + offset) { return hint + offset }
                    if matches(hint - offset) { return hint - offset }
                }
            }
            return slots.indices.first(where: matches)
        }

        // MARK: Data source and delegate

        func numberOfRows(in tableView: NSTableView) -> Int { slots.count }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            guard slots.indices.contains(row) else { return nil }
            switch slots[row] {
            case let .heading(name, _):
                if DevEnvironment.listMode == .hosted {
                    let cell = reuse(tableView, HostingCell<HeadingRowView>.self, id: "heading") {
                        HostingCell(rootView: HeadingRowView(name: name))
                    }
                    cell.rootView = HeadingRowView(name: name)
                    return cell
                }
                let cell = reuse(tableView, HeadingRowCell.self, id: "heading") { HeadingRowCell(frame: .zero) }
                cell.configure(name: name)
                return cell
            case let .task(index):
                let row = rows[index]
                if DevEnvironment.listMode == .hosted {
                    let view = TaskRowView(
                        row: row,
                        selected: row.id == selectedID,
                        completingSince: completing[row.id],
                        actions: actions
                    )
                    // No `.id`/AnyView here: a changed identity would rebuild
                    // the cell's view graph on every reuse. The row keys its
                    // own hover state by task id instead.
                    let cell = reuse(tableView, HostingCell<TaskRowView>.self, id: "task") {
                        HostingCell(rootView: view)
                    }
                    cell.rootView = view
                    return cell
                }
                let cell = reuse(tableView, TaskRowCell.self, id: "task") { TaskRowCell(frame: .zero) }
                cell.onSelect = actions.select
                cell.onComplete = actions.complete
                cell.configure(.init(row: row, selected: row.id == selectedID, completingSince: completing[row.id]))
                return cell
            }
        }

        func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }

        private func reuse<Cell: NSView>(
            _ tableView: NSTableView,
            _: Cell.Type,
            id: String,
            make: () -> Cell
        ) -> Cell {
            let identifier = NSUserInterfaceItemIdentifier(id)
            if let cell = tableView.makeView(withIdentifier: identifier, owner: nil) as? Cell {
                return cell
            }
            let cell = make()
            cell.identifier = identifier
            return cell
        }
    }
}

/// A table that draws and scrolls but never steals the keyboard from SwiftUI.
final class PassiveTableView: NSTableView {
    override var acceptsFirstResponder: Bool { false }
}

/// A reusable table cell hosting a SwiftUI row.
final class HostingCell<Content: View>: NSHostingView<Content> {
    required init(rootView: Content) {
        super.init(rootView: rootView)
        // The table sizes the cell; the row does not need to report a size.
        sizingOptions = []
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }
}
