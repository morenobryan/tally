// The Day screen's mouse controls: the timeline's toolbar and the context
// menus on blocks, planned tasks and held cards. Every item runs through
// `DayPointer`, which moves the cursor and sends the same key a press would.

import SwiftUI

/// A small capsule button with its key beside the title ("Add block  n"),
/// the style of the empty day's "Add a block".
struct DayPillButton: View {
    let title: String
    var key: String?
    var prominent = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text(title)
                if let key { Text(verbatim: key).foregroundStyle(PaperInk.muted) }
            }
            .font(TallyType.sans(12, weight: .semibold))
            .foregroundStyle(prominent ? PaperInk.link : PaperInk.text)
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .overlay(Capsule().strokeBorder(prominent ? PaperInk.link : PaperInk.border, lineWidth: 1))
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
    }
}

/// Above the cards: add a block, accept every proposal, save the template.
struct DayTimelineToolbar: View {
    let day: DaySnapshot
    let pointer: DayPointer
    var onSaveTemplate: ((Bool) -> Void)?

    static func hasProposals(_ day: DaySnapshot) -> Bool {
        day.timeline.blocks.contains { $0.items.contains(where: \.proposed) }
    }

    var body: some View {
        HStack(spacing: 8) {
            DayPillButton(title: L("Add block"), key: "n") { pointer.send(.newBlock) }
                .help(L("Add a block after the selected one"))
            if Self.hasProposals(day) {
                DayPillButton(title: L("Accept all"), key: "a", prominent: true) { pointer.send(.acceptAll) }
                    .help(L("Plan every proposed task where it is proposed"))
            }
            Spacer(minLength: 0)
            if let onSaveTemplate { DayTemplateMenu(date: day.date, save: onSaveTemplate) }
        }
    }
}

/// A block card's right-click menu.
struct DayBlockMenu: View {
    let block: DayBlockRow
    let day: DaySnapshot
    let pointer: DayPointer
    let onEdit: (DayBlockID) -> Void

    var body: some View {
        Button(L("Edit block…")) { onEdit(block.id) }
        if block.items.contains(where: \.proposed) {
            Button(L("Accept proposals in this block")) { pointer.block(block.id, .acceptBlock) }
        }
        if DayTimelineToolbar.hasProposals(day) {
            Button(L("Accept all proposals")) { pointer.send(.acceptAll) }
        }
        Divider()
        Menu(L("Kind")) {
            ForEach([CalendarBlockKind.deep, .reactive, .admin], id: \.self) { kind in
                Toggle(CalendarChrome.kindLabel(kind), isOn: Binding(
                    get: { block.kind == kind },
                    set: { if $0 { pointer.setBlock(block.id, kind, nil) } }
                ))
            }
        }
        Toggle(L("Committed"), isOn: Binding(
            get: { block.flexibility == .committed },
            set: { pointer.setBlock(block.id, nil, $0 ? .committed : .flexible) }
        ))
        Menu(L("Move")) {
            Button(L("Start and end 15 min earlier")) { pointer.block(block.id, .shiftEarlier) }
            Button(L("Start and end 15 min later")) { pointer.block(block.id, .shiftLater) }
            Divider()
            Button(L("End 15 min earlier")) { pointer.block(block.id, .endEarlier) }
            Button(L("End 15 min later")) { pointer.block(block.id, .endLater) }
        }
        Divider()
        Button(L("Add block after this one")) { pointer.block(block.id, .newBlock) }
        Button(L("Delete block"), role: .destructive) { pointer.block(block.id, .deleteBlock) }
    }
}

/// A task row's right-click menu inside a block card.
struct DayTaskMenu: View {
    let item: DayItemRow
    let block: DayBlockRow
    let pointer: DayPointer
    let onEdit: (DayBlockID) -> Void

    var body: some View {
        if item.proposed {
            Button(L("Accept proposals in this block")) { pointer.block(block.id, .acceptBlock) }
        } else {
            Button(L("Unplan")) { pointer.unplan(item.taskId) }
        }
        Divider()
        Button(L("Edit block…")) { onEdit(block.id) }
    }
}

/// A held card's right-click menu: the lane's three resolutions.
struct DayHeldMenu: View {
    let row: DayHeldRow
    let pointer: DayPointer

    var body: some View {
        Button(L("Swap in…")) { pointer.held(row.id, .resolveSwap) }
        Button(L("Defer")) { pointer.held(row.id, .resolveDefer) }
        Button(L("Dismiss"), role: .destructive) { pointer.held(row.id, .resolveDismiss) }
    }
}
