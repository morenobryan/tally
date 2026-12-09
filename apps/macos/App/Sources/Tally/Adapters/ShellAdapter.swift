// TallyUI's ShellBackend over TallyCore (the window shell: sidebar, menus,
// mode switching, undo/redo, backup, appearance, sidebar width).

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class ShellAdapter: ShellBackend {
    let core: TallyCore
    /// The global capture controller, for ⇧⌘N.
    var captureController: CaptureController?

    init(core: TallyCore) {
        self.core = core
    }

    /// The mapped snapshot and what it was mapped from: re-mapped only when
    /// the core's shell snapshot or the Show Snoozed toggle moves, so the many
    /// readers (the shell, the sidebar, the menus) share one copy.
    private var mapped: (generation: UInt64, showSnoozed: Bool, snapshot: TallyUI.ShellSnapshot)?

    /// Built from the core's observable state, so the shell redraws (and the
    /// menus re-validate) when any of it changes. `canUndo` / `canRedo` here
    /// are the journal's alone; the undo gate is applied in `canUndo` below,
    /// so a text field taking the keyboard does not redraw the window.
    var snapshot: TallyUI.ShellSnapshot {
        // Read through the observable properties, so callers track them.
        let shell = core.shell
        let showSnoozed = core.listModel?.showSnoozed ?? false
        if let mapped, mapped.generation == core.shellGeneration, mapped.showSnoozed == showSnoozed {
            return mapped.snapshot
        }
        let snapshot = TallyUI.ShellSnapshot(
            sidebar: shell.sidebar.map { item in
                SidebarItem(kind: SidebarKind(item.kind), label: item.label, count: item.count, due: item.due,
                            overdue: item.overdue, waiting: item.waiting, icon: item.icon, depth: item.depth,
                            collapsed: item.collapsed, color: item.color)
            },
            viewFilter: ViewFilter(sidebarID: shell.activeSidebarId),
            mode: AppMode(shell.mode),
            // Waiting paints its own refusal; the banner shows the app notice only.
            notice: shell.notice,
            noticeStyle: NoticeStyle(shell.noticeKind),
            canUndo: shell.canUndo,
            canRedo: shell.canRedo,
            themeMode: ThemeMode.parse(shell.themeMode),
            showSnoozed: showSnoozed,
            nowStrip: NowStrip(shell.nowStrip)
        )
        mapped = (core.shellGeneration, showSnoozed, snapshot)
        return snapshot
    }

    /// The journal can undo and nothing holds ⌘Z (`TallyCore.undoBlocked`).
    var canUndo: Bool { core.shell.canUndo && !core.undoBlocked }
    var canRedo: Bool { core.shell.canRedo && !core.undoBlocked }

    func chooseSidebar(_ kind: SidebarKind) { core.chooseSidebar(kind) }
    func toggleFolder(_ id: String) { core.toggleFolder(id) }
    func showMode(_ mode: AppMode) {
        core.show(mode)
        AppLaunch.showMainWindow()
    }
    func toggleTriage() { core.toggleTriage() }
    func undo(isRepeat: Bool) { core.undo(isRepeat: isRepeat) }
    func redo(isRepeat: Bool) { core.redo(isRepeat: isRepeat) }
    func backUp(isRepeat: Bool) { core.backUpVault(isRepeat: isRepeat) }
    func setAppearance(_ mode: ThemeMode) { core.setAppearance(mode) }
    func toggleShowSnoozed() { core.listModel?.toggleShowSnoozed() }
    func openManagement(_ tab: ManagementTab) { core.openManagement(tab) }
    func dropTask(_ taskID: String, on target: DropTarget) { core.dropTask(taskID, on: target) }
    func renameProject(_ id: String, to name: String) -> String? {
        core.clearNotice()
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if let refusal = core.session.listRenameProject(project: id, name: trimmed) {
            core.postNotice(refusal)
            return refusal
        }
        core.dataChanged()
        return nil
    }

    func moveProject(_ id: String, folder: String?, before: String?) {
        core.clearNotice()
        if let refusal = core.session.listMoveProject(project: id, folder: folder, before: before) {
            core.postNotice(refusal)
            return
        }
        core.dataChanged()
    }

    func changeProjectIcon(_ id: String) { core.handle(.changeIcon(.project(id))) }

    func capture() { captureController?.requestLocal() }
    func clearNotice() { core.clearNotice() }
    func loadSidebarWidth() -> Double { core.sidebarWidth }
    func saveSidebarWidth(_ width: Double) { core.saveSidebarWidth(width) }
}

extension NowStrip {
    init(_ strip: BridgeNowStrip) {
        self.init(state: NowStripState(strip.state), pill: strip.pill, lineOne: strip.lineOne,
                  lineTwo: strip.lineTwo, started: strip.started, cap: strip.cap, railTitle: strip.railTitle,
                  blocks: strip.blocks.map(RailBlock.init))
    }
}

extension NowStripState {
    init(_ state: BridgeNowStripState) {
        switch state {
        case .current: self = .current
        case .between: self = .between
        case .dayDone: self = .dayDone
        case .noPlan: self = .noPlan
        }
    }
}

extension RailBlock {
    init(_ block: BridgeRailBlock) {
        self.init(id: block.id, startMin: Int(block.startMin), endMin: Int(block.endMin),
                  kind: CalendarBlockKind(block.kind), flexibility: CalendarFlexibility(block.flexibility),
                  timeLabel: block.timeLabel, detailLabel: block.detailLabel, initial: block.initial,
                  isCurrent: block.isCurrent)
    }
}
