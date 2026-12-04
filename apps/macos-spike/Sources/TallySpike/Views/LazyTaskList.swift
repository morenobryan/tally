// The pure-SwiftUI alternative to `TaskTable`: a LazyVStack in a ScrollView.
// Kept only so the two can be measured side by side; the app uses it when
// TALLY_SPIKE_DEV_LIST=lazy is set. Numbers are in TaskTable.swift.

import SwiftUI

struct LazyTaskList: View {
    let model: ListModel
    let onActivate: () -> Void

    var body: some View {
        let actions = RowActions(
            select: { id in model.select(id: id); onActivate() },
            complete: { id in model.complete(id: id); onActivate() }
        )
        let rows = model.rows
        let selected = model.selectedID
        let completing = model.completing
        let slots = model.slots
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(slots.indices, id: \.self) { position in
                        switch slots[position] {
                        case let .heading(name, _):
                            HeadingRowView(name: name)
                        case let .task(index):
                            let row = rows[index]
                            TaskRowView(
                                row: row,
                                selected: row.id == selected,
                                completingSince: completing[row.id],
                                actions: actions
                            )
                            .id(row.id)
                        }
                    }
                }
            }
            .onChange(of: selected) { _, id in
                if let id { proxy.scrollTo(id) }
            }
        }
    }
}
