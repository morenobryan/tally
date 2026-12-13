// AppKit: the task rows are an NSTableView with AppKit layer cells
// (`TaskRowCell`), wrapped for SwiftUI. Everything around the table (header,
// fields, banner, picker, footer, focus and keys) is SwiftUI.
//
// Why AppKit: at 50,000 rows a held ↓ must keep main-thread work per step
// under ~16 ms, and the rows change wholesale on every completion, search
// keystroke and filter switch. A fixed-height table does O(1) layout, holds
// only the visible cells, and reloads by index, so a selection move touches
// two cells and a new row set costs only the visible cells.
// Measured 2026-12-04 in the gallery (release build, 50k mock rows, main-
// thread time from key dispatch to the end of the run-loop turn, load 4–12):
//                               ↓ step p50 / p95     row set changes (p95)
//   NSTableView + AppKit cells   1.7–3.6 / 3.9–11.6   ≈ the mock's own refresh
//   SwiftUI List (best layout)   8.5–8.7 / 10.8–10.9  1.2 s (commit), 2.1 s (search)
//   SwiftUI List (naive)         1,866 ms per step
// SwiftUI `List` meets the ↓ bar only when rows read the selection
// themselves, and still diffs all 50,000 identities whenever the row set
// changes. The spike found hosted SwiftUI cells 2–3× slower than AppKit
// cells. `TALLY_LIST_IMPL=swiftui` runs the List variant (ListBench.swift).
//
// The table never takes first responder: SwiftUI focus owns the keyboard,
// and this view only draws, reports clicks, menus and drags.

import AppKit
import SwiftUI

/// A long list cues its length: the overlay scroller flashes once when the
/// rows outgrow the window, then hides again until the list is scrolled.
enum ScrollerCue {
    /// Only when the list has just become scrollable (first load, or a filter
    /// that made it longer than the window), never on every edit, and never
    /// with Reduce Motion on.
    static func shouldFlash(contentHeight: CGFloat, viewportHeight: CGFloat,
                            wasScrollable: Bool = false, reduceMotion: Bool = false) -> Bool {
        contentHeight > viewportHeight && !wasScrollable && !reduceMotion
    }
}

struct TaskTable: NSViewRepresentable {
    let model: TaskListScreenModel

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        let table = PassiveTableView()
        table.headerView = nil
        table.style = .plain
        table.rowHeight = PaperInk.listRowHeight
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
        table.setAccessibilityLabel(L("Tasks"))
        // Drops: a section heading to reorder it, a task to file it in a section.
        table.registerForDraggedTypes([TaskList.sectionPasteboardType, TaskList.DraggedTask.pasteboardType])
        table.draggingDestinationFeedbackStyle = .gap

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
        context.coordinator.model = model
        context.coordinator.update()
    }

    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSPopoverDelegate {
        weak var table: NSTableView?
        var model: TaskListScreenModel?

        private var rows: [TaskList.Row] = []
        private var slots: [TaskList.Slot] = []
        private var wasScrollable = false
        private var slotsRevision: UInt64?
        private var selected: String?
        private var selectedSlot: Int?
        private var completing: [String: Date] = [:]

        func update() {
            guard let table, let model else { return }
            // Reading these registers the observation dependencies.
            let revision = model.slotsRevision
            let newSelected = model.selected
            let newCompleting = model.completionStarts
            defer { syncPickers(date: model.datePicker, block: model.blockPicker) }

            if revision != slotsRevision {
                slotsRevision = revision
                rows = model.rows
                slots = model.slots
                selected = newSelected
                completing = newCompleting
                selectedSlot = slotIndex(of: newSelected, near: selectedSlot)
                table.reloadData()
                reveal()
                flashScrollerIfLong()
                return
            }

            var dirty = IndexSet()
            if newSelected != selected {
                if let old = selectedSlot { dirty.insert(old) }
                selected = newSelected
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

        // MARK: Pickers

        /// AppKit: the quick date picker and the block picker are an NSPopover
        /// hanging under the selected row's title, since the rows are AppKit
        /// cells SwiftUI can't anchor to.
        private var pickerPopover: NSPopover?
        private var pickerPopoverModel: UUID?

        private func syncPickers(date: QuickDatePickerModel?, block: BlockPickerModel?) {
            if let date {
                showPicker(id: date.id, taskID: date.taskID) { QuickDatePickerView(model: date) }
            } else if let block {
                showPicker(id: block.id, taskID: block.taskID) { BlockPickerView(model: block) }
            } else if let pickerPopover {
                pickerPopoverModel = nil
                pickerPopover.close()
                self.pickerPopover = nil
            }
        }

        private func showPicker(id: UUID, taskID: String, content: () -> some View) {
            guard id != pickerPopoverModel, let table else { return }
            pickerPopover?.close()
            guard let slot = slotIndex(of: taskID, near: selectedSlot) else {
                closeModelPickers()
                return
            }
            let host = NSHostingController(rootView: content())
            host.sizingOptions = .preferredContentSize
            let popover = NSPopover()
            popover.contentViewController = host
            popover.behavior = .transient
            popover.animates = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
            popover.delegate = self
            let row = table.rect(ofRow: slot)
            let columns = ListColumns.make(rowWidth: row.width)
            let anchor = NSRect(x: columns.taskX, y: row.minY, width: 160, height: row.height)
            pickerPopover = popover
            pickerPopoverModel = id
            popover.show(relativeTo: anchor, of: table, preferredEdge: .maxY)
        }

        private func closeModelPickers() {
            model?.closeDatePicker()
            model?.closeBlockPicker()
        }

        func popoverDidClose(_ notification: Notification) {
            guard let popover = notification.object as? NSPopover, popover === pickerPopover else { return }
            pickerPopover = nil
            pickerPopoverModel = nil
            // A click outside or esc closed it: no change.
            closeModelPickers()
        }

        /// Flashes the overlay scroller when the list is longer than the window.
        private func flashScrollerIfLong() {
            guard let scroll = table?.enclosingScrollView else { return }
            let content = slots.reduce(CGFloat(0)) { $0 + Self.height(of: $1, rows: rows) }
            let scrollable = content > scroll.contentSize.height
            if ScrollerCue.shouldFlash(contentHeight: content, viewportHeight: scroll.contentSize.height,
                                       wasScrollable: wasScrollable,
                                       reduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion) {
                scroll.flashScrollers()
            }
            wasScrollable = scrollable
        }

        /// `reveal_selection` with `ScrollStrategy::Center`: when the selected
        /// slot (headings counted) is out of view, scroll it to the middle; a
        /// visible row never moves the list.
        private func reveal() {
            guard let table, let slot = selectedSlot, let clip = table.enclosingScrollView?.contentView else { return }
            let visible = clip.bounds
            guard visible.height > 0 else {
                // Not laid out yet (first load): try again after layout.
                DispatchQueue.main.async { [weak self] in self?.reveal() }
                return
            }
            let rect = table.rect(ofRow: slot)
            guard rect.minY < visible.minY || rect.maxY > visible.maxY else { return }
            let maxY = max(0, table.bounds.height - visible.height)
            let y = min(max(0, rect.midY - visible.height / 2), maxY)
            clip.scroll(to: NSPoint(x: visible.minX, y: y))
            table.enclosingScrollView?.reflectScrolledClipView(clip)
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

        private lazy var actions = RowCellActions(
            select: { [weak self] id in
                self?.model?.select(id)
                self?.model?.activateList()
            },
            complete: { [weak self] id in
                self?.model?.complete(id)
                self?.model?.activateList()
            },
            openDetails: { [weak self] id in self?.model?.openDetails(id) },
            menu: { [weak self] id in self?.taskMenu(for: id) },
            beginDrag: { [weak self] id in self?.model?.draggingTaskID = id },
            endDrag: { [weak self] in self?.model?.draggingTaskID = nil }
        )

        // MARK: Data source and delegate

        func numberOfRows(in tableView: NSTableView) -> Int { slots.count }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            guard slots.indices.contains(row) else { return nil }
            switch slots[row] {
            case let .heading(heading):
                let cell = reuse(tableView, HeadingRowCell.self, id: "heading") { HeadingRowCell(frame: .zero) }
                cell.onClick = { [weak self] section in
                    self?.model?.send(.changeIcon(.section(section)))
                }
                cell.configure(heading, dropTarget: row == taskDropHeading)
                return cell
            case let .addSection(after):
                let cell = reuse(tableView, SectionGapCell.self, id: "section-gap") { SectionGapCell(frame: .zero) }
                cell.onActivate = { [weak self] in self?.model?.beginSectionDraft(after: after) }
                return cell
            case .sectionDraft:
                let cell = reuse(tableView, SectionDraftCell.self, id: "section-draft") { SectionDraftCell(frame: .zero) }
                cell.onCommit = { [weak self] name in self?.model?.commitSectionDraft(name) ?? true }
                cell.onCancel = { [weak self] keep in self?.model?.cancelSectionDraft(keepNotice: keep) }
                cell.onChange = { [weak self] text in self?.model?.sectionDraftText = text }
                let project = model?.projectHeader?.name ?? ""
                cell.configure(text: model?.sectionDraftText ?? "", placeholder: LF("New section in {}", project))
                return cell
            case let .task(index):
                let row = rows[index]
                let cell = reuse(tableView, TaskRowCell.self, id: "task") { TaskRowCell(frame: .zero) }
                cell.actions = actions
                cell.configure(.init(row: row, selected: row.id == selected, completingSince: completing[row.id]))
                return cell
            }
        }

        /// A task row fits its lines (one or two); a section heading has air
        /// above its title; the "Add section" gap is a thin strip.
        static func height(of slot: TaskList.Slot, rows: [TaskList.Row]) -> CGFloat {
            switch slot {
            case .heading: PaperInk.listHeadingHeight
            case let .task(index):
                rows.indices.contains(index) && !TaskRowCell.hasMetaLine(rows[index])
                    ? PaperInk.listSingleRowHeight : PaperInk.listRowHeight
            case .addSection: SectionInsertMetrics.gapHeight
            case .sectionDraft: SectionInsertMetrics.draftHeight
            }
        }

        func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
            slots.indices.contains(row) ? Self.height(of: slots[row], rows: rows) : PaperInk.listRowHeight
        }

        func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }

        // MARK: Drops (project views only)

        /// The heading slot a dragged task would join, drawn as the target.
        private var taskDropHeading: Int? {
            didSet {
                guard taskDropHeading != oldValue, let table else { return }
                let rows = IndexSet([oldValue, taskDropHeading].compactMap { $0 }.filter { $0 < slots.count })
                table.reloadData(forRowIndexes: rows, columnIndexes: IndexSet(integer: 0))
            }
        }

        /// The drag left the table or ended: no target heading.
        func clearDropTarget() { taskDropHeading = nil }

        /// The heading slot at or above `row`.
        private func headingSlot(atOrAbove row: Int) -> Int? {
            guard !slots.isEmpty else { return nil }
            return stride(from: min(row, slots.count - 1), through: 0, by: -1).first { index in
                if case .heading = slots[index] { true } else { false }
            }
        }

        func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                       proposedDropOperation dropOperation: NSTableView.DropOperation) -> NSDragOperation {
            guard let model, model.viewFilter.isProject, !model.searching else {
                taskDropHeading = nil
                return []
            }
            let pasteboard = info.draggingPasteboard
            if let section = pasteboard.string(forType: TaskList.sectionPasteboardType) {
                guard let drop = TaskList.sectionDrop(slots: slots, proposedRow: row, dragged: section) else { return [] }
                tableView.draggingDestinationFeedbackStyle = .gap
                tableView.setDropRow(drop.row, dropOperation: .above)
                return .move
            }
            if pasteboard.data(forType: TaskList.DraggedTask.pasteboardType) != nil {
                guard let drop = TaskList.taskDropSection(slots: slots, row: row) else {
                    taskDropHeading = nil
                    return []
                }
                // The heading lights up instead of AppKit's row outline.
                tableView.draggingDestinationFeedbackStyle = .none
                tableView.setDropRow(drop.row, dropOperation: .on)
                taskDropHeading = headingSlot(atOrAbove: drop.row)
                return .move
            }
            return []
        }

        func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int,
                       dropOperation: NSTableView.DropOperation) -> Bool {
            taskDropHeading = nil
            guard let model else { return false }
            let pasteboard = info.draggingPasteboard
            if let section = pasteboard.string(forType: TaskList.sectionPasteboardType) {
                guard let drop = TaskList.sectionDrop(slots: slots, proposedRow: row, dragged: section) else { return false }
                model.moveSection(section, to: drop.position)
                return true
            }
            if let data = pasteboard.data(forType: TaskList.DraggedTask.pasteboardType),
               let task = try? JSONDecoder().decode(TaskList.DraggedTask.self, from: data),
               let drop = TaskList.taskDropSection(slots: slots, row: row) {
                model.assignSection(task: task.id, section: drop.section)
                return true
            }
            return false
        }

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

        // MARK: Task menu

        /// AppKit: the rows are AppKit cells, so their context menu is an
        /// NSMenu (SwiftUI's `.contextMenu` cannot attach to them). Items and
        /// order follow `task_menu` in task_list.rs.
        private func taskMenu(for id: String) -> NSMenu? {
            guard let model, let row = rows.first(where: { $0.id == id }) else { return nil }
            let menu = NSMenu()
            menu.autoenablesItems = false
            let header = NSMenuItem()
            header.attributedTitle = InlineMarkdown.nsAttributedString(
                row.titleSpans, size: 11,
                color: NSColor(PaperInk.muted), codeBackground: NSColor(PaperInk.hover), link: PaperInk.linkNS
            )
            header.isEnabled = false
            menu.addItem(header)
            menu.addItem(ClosureMenuItem(L("Open details…")) { model.openDetails(id) })
            menu.addItem(.separator())
            menu.addItem(ClosureMenuItem(L("Complete")) { model.taskMenu(id, .complete) })
            if !row.started, row.snoozedLabel.isEmpty {
                menu.addItem(ClosureMenuItem(L("Start")) { model.rowKey(id, ListKeyEvent(.space, characters: " ")) })
            }
            menu.addItem(ClosureMenuItem(L("Delegate…")) { model.rowKey(id, .char("d")) })
            menu.addItem(.separator())
            menu.addItem(ClosureMenuItem(L("Due today")) { model.taskMenu(id, .setDueToday) })
            if model.dateService != nil {
                menu.addItem(ClosureMenuItem(L("Due date…")) { model.rowKey(id, .char("t")) })
                menu.addItem(ClosureMenuItem(L("Hard due date…")) {
                    model.rowKey(id, ListKeyEvent(.other, characters: "T", shift: true))
                })
            }
            if model.blockService != nil {
                menu.addItem(ClosureMenuItem(L("Plan into a block…")) { model.openBlockPicker(for: id) })
            }
            menu.addItem(.sectionHeader(title: L("Priority")))
            for level in 1...4 {
                let item = ClosureMenuItem("P\(level)") { model.taskMenu(id, .setPriority(level)) }
                item.image = Self.dot(PaperInk.priority(level))
                item.state = row.priorityLevel == level ? .on : .off
                menu.addItem(item)
            }
            menu.addItem(.separator())
            menu.addItem(ClosureMenuItem(L("Snooze to tomorrow")) { model.taskMenu(id, .snoozeTomorrow) })
            menu.addItem(ClosureMenuItem(L("Drop")) { model.taskMenu(id, .drop) })
            ListAutopilot.lastMenu = menu
            return menu
        }

        static func dot(_ color: Color) -> NSImage {
            let ns = NSColor(color)
            return NSImage(size: NSSize(width: 8, height: 8), flipped: false) { rect in
                ns.setFill()
                NSBezierPath(ovalIn: rect).fill()
                return true
            }
        }
    }
}

/// A table that draws and scrolls but never steals the keyboard from SwiftUI.
final class PassiveTableView: NSTableView {
    override var acceptsFirstResponder: Bool { false }

    override func draggingExited(_ sender: NSDraggingInfo?) {
        super.draggingExited(sender)
        (dataSource as? TaskTable.Coordinator)?.clearDropTarget()
    }

    override func draggingEnded(_ sender: NSDraggingInfo) {
        super.draggingEnded(sender)
        (dataSource as? TaskTable.Coordinator)?.clearDropTarget()
    }
}

/// An NSMenuItem that runs a closure.
final class ClosureMenuItem: NSMenuItem {
    private let handler: () -> Void

    init(_ title: String, handler: @escaping () -> Void) {
        self.handler = handler
        super.init(title: title, action: #selector(run), keyEquivalent: "")
        target = self
        isEnabled = true
    }

    @available(*, unavailable)
    required init(coder: NSCoder) { fatalError("not used") }

    @objc private func run() { handler() }
}
