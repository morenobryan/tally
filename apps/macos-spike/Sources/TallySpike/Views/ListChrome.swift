// The list column's quiet furniture: header, notice banner, empty state and
// footer, ported from `header`, `notice_banner`, `empty_state` and `footer`
// in task_list.rs.

import SwiftUI

/// A dated kicker over the serif screen title, with quiet controls right.
struct ListHeader: View {
    let title: String
    let openCount: Int
    let wipStarted: UInt32
    let wipCap: UInt8
    let onNewTask: () -> Void

    private static let kicker: DateFormatter = {
        let formatter = DateFormatter()
        formatter.setLocalizedDateFormatFromTemplate("EEEE d MMMM")
        return formatter
    }()

    var body: some View {
        HStack(alignment: .bottom, spacing: 24) {
            VStack(alignment: .leading, spacing: 4) {
                Text(Self.kicker.string(from: Date()).uppercased())
                    .font(TallyType.label)
                    .foregroundStyle(PaperInk.muted)
                Text(title)
                    .font(TallyType.screenTitle)
                    .foregroundStyle(PaperInk.text)
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
            HStack(spacing: 18) {
                Text(summary)
                    .font(TallyType.meta)
                    .foregroundStyle(PaperInk.muted)
                    .fixedSize()
                NewTaskButton(action: onNewTask)
                WipMeter(started: wipStarted, cap: wipCap)
            }
            .padding(.bottom, 8)
        }
        .padding(.horizontal, PaperInk.gutter)
        .padding(.top, 4)
        .padding(.bottom, 14)
    }

    private var summary: String {
        switch openCount {
        case 0: "No open tasks"
        case 1: "1 open task"
        default: "\(openCount.formatted()) open tasks"
        }
    }
}

private struct NewTaskButton: View {
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        let shape = Capsule()
        Text("+ New task")
            .font(TallyType.sans(11.5))
            .foregroundStyle(PaperInk.text)
            .padding(.horizontal, 9)
            .padding(.vertical, 3)
            .background(shape.fill(hovered ? PaperInk.hover : PaperInk.surface).raisedShadow(shape))
            .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
            .contentShape(shape)
            .onHover { hovered = $0 }
            .onTapGesture(perform: action)
    }
}

/// `started / cap`, read-only: the contract has no call to adjust the cap.
private struct WipMeter: View {
    let started: UInt32
    let cap: UInt8

    var body: some View {
        let shape = Capsule()
        HStack(spacing: 6) {
            Text("WIP").font(TallyType.label).foregroundStyle(PaperInk.muted)
            Text("\(started) / \(cap)")
                .font(TallyType.sans(11.5))
                .foregroundStyle(PaperInk.muted)
                .monospacedDigit()
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(shape.fill(PaperInk.panel).raisedShadow(shape))
        .overlay(shape.strokeBorder(PaperInk.border, lineWidth: 1))
    }
}

struct NoticeBanner: View {
    let message: String

    var body: some View {
        Text(message)
            .font(TallyType.sans(12))
            .foregroundStyle(PaperInk.danger)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, PaperInk.gutter)
            .padding(.vertical, 9)
            .background(PaperInk.dangerBackground)
    }
}

struct EmptyListState: View {
    let searching: Bool

    var body: some View {
        VStack(spacing: 6) {
            Text(searching ? "Nothing matches" : "Nothing open")
                .font(TallyType.serif(20))
                .foregroundStyle(PaperInk.muted)
            Text(searching ? "Try a shorter search, or clear it with esc." : "Type a task below, or press n.")
                .font(TallyType.sans(12))
                .foregroundStyle(PaperInk.faint)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct ListFooter: View {
    private static let hints = [
        "j / k or ↑ ↓ move", "space start", "↵ complete", "s snooze", "x drop", "n new task", "⌘K search",
    ]

    var body: some View {
        HStack(spacing: 18) {
            ForEach(Self.hints, id: \.self) { hint in
                Text(hint).lineLimit(1).fixedSize()
            }
            Spacer(minLength: 0)
        }
        .font(TallyType.sans(11))
        .foregroundStyle(PaperInk.faint)
        .padding(.horizontal, PaperInk.gutter)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .overlay(alignment: .top) {
            Rectangle().fill(PaperInk.border).frame(height: 1)
        }
    }
}
