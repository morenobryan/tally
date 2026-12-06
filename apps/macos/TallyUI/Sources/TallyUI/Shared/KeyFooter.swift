// The one key-hint footer every screen shows. A footer lists at most six
// hints, chosen for what is selected, and always ends with "? keys" (the
// full reference): the rare keys live there. A destructive hint (`d delete`,
// `x drop`) is drawn in the danger colour and keeps its verb, so the cue is
// never colour alone.
//
// Where a text filter is open (the Triage and Focus pickers), `?` is typed
// text, so that footer lists the picker's own keys and leaves "? keys" off.

import SwiftUI

/// One hint: the key, then the verb ("x drop").
struct FooterHint: Hashable, Sendable {
    let text: String
    var destructive = false
    /// When the window is too narrow, hints with the larger `drop` go first;
    /// 0 is never dropped ("? keys").
    var drop = 0

    init(_ text: String, drop: Int = 0, destructive: Bool = false) {
        self.text = text
        self.destructive = destructive
        self.drop = drop
    }
}

/// The hints for each screen and selection state. Pure, so the six-hint rule
/// is testable without a view.
enum FooterHints {
    static let limit = 6

    /// The footer while a picker is open: one vocabulary for Triage and Focus.
    /// Focus has no visible field, so it also says "type filter".
    static func pickerHints(typeFilter: Bool = false) -> [FooterHint] {
        (typeFilter ? [FooterHint(L("type filter"))] : [])
            + [FooterHint("↑↓"), FooterHint(L("↵ select")), FooterHint(L("esc cancel"))]
    }

    /// The last hint on every footer.
    static var keys: FooterHint { FooterHint(L("? keys")) }

    /// The List: the selected row decides (a snoozed row wakes, a started row
    /// is already started, nothing selected offers only what works).
    static func list(selected row: TaskList.Row?) -> [FooterHint] {
        guard let row else {
            return [FooterHint(L("n new task")), FooterHint(L("⌘K search")), FooterHint(L("tab triage")), keys]
        }
        var hints = [FooterHint(L("↵ complete"), drop: 1)]
        if row.snoozedLabel.isEmpty {
            if !row.started { hints.append(FooterHint(L("space start"), drop: 4)) }
            hints.append(FooterHint(L("s snooze"), drop: 2))
        } else {
            hints.append(FooterHint(L("s wake"), drop: 2))
        }
        hints.append(FooterHint(L("1–4 priority"), drop: 5))
        hints.append(FooterHint(L("x drop"), drop: 3, destructive: true))
        hints.append(keys)
        return hints
    }

    /// Day: a selected block adds its keys; the day-hop keys stay.
    static func day(_ day: DaySnapshot) -> [FooterHint] {
        if day.heldFocused {
            return [
                FooterHint(L("j k move"), drop: 1), FooterHint(L("s swap"), drop: 2), FooterHint(L("f defer"), drop: 3),
                FooterHint(L("x dismiss"), drop: 4), FooterHint(L("esc close"), drop: 5), keys,
            ]
        }
        guard day.selectedBlock != nil else {
            return [FooterHint(L("n new block")), FooterHint(L("← → day")), FooterHint(L("esc list")), keys]
        }
        var hints = [FooterHint(L("↵ accept block"), drop: 1)]
        hints.append(day.selectedTask != nil ? FooterHint(L("u unplan"), drop: 5) : FooterHint(L("a accept all"), drop: 5))
        hints.append(FooterHint(L("← → day"), drop: 2))
        hints.append(FooterHint(L("d delete"), drop: 4, destructive: true))
        hints.append(FooterHint(L("esc list"), drop: 3))
        hints.append(keys)
        return hints
    }

    /// Triage: the card's keys, or only the way out when the queue is empty.
    static func triage(hasTask: Bool, pickerOpen: Bool) -> [FooterHint] {
        if pickerOpen { return pickerHints() }
        guard hasTask else { return [FooterHint(L("↵ go to Today")), FooterHint(L("esc list")), keys] }
        return [
            FooterHint(L("↵ keep"), drop: 1), FooterHint(L("s snooze"), drop: 2), FooterHint(L("x drop"), drop: 3, destructive: true),
            FooterHint(L("1–4 priority"), drop: 5), FooterHint(L("esc list"), drop: 4), keys,
        ]
    }

    static func waiting(hasRows: Bool) -> [FooterHint] {
        guard hasRows else { return [FooterHint(L("esc list")), keys] }
        return [
            FooterHint(L("j / k move"), drop: 4), FooterHint(L("r take back"), drop: 1), FooterHint(L("p chase in 2 working days"), drop: 3),
            FooterHint(L("↵ details"), drop: 2), FooterHint(L("esc list"), drop: 5), keys,
        ]
    }

    static func focus(hasProject: Bool, pickerOpen: Bool) -> [FooterHint] {
        if pickerOpen { return pickerHints(typeFilter: true) }
        guard hasProject else { return [FooterHint(L("p project")), FooterHint(L("esc list")), keys] }
        return [FooterHint(L("p project"), drop: 1), FooterHint(L("↵ day"), drop: 3), FooterHint(L("esc list"), drop: 2), keys]
    }
}

extension FooterHints {
    /// The hint lists to try from widest to narrowest: the full list, then
    /// each step drops the hints with the largest `drop`, and the last keeps
    /// only "? keys" (or, with no keys hint, the single most important hint).
    static func variants(_ hints: [FooterHint]) -> [[FooterHint]] {
        var result = [hints]
        for threshold in Set(hints.map(\.drop)).filter({ $0 > 0 }).sorted(by: >) {
            let kept = hints.filter { $0.drop < threshold }
            if !kept.isEmpty, kept != result.last { result.append(kept) }
        }
        if let last = hints.last, last == keys, result.last != [last] { result.append([last]) }
        return result
    }
}

/// The footer strip: 11 pt muted hints on one line above a top border. When
/// the window is too narrow, the least important hints drop (see
/// `FooterHint.drop`), never "? keys", which is pinned to the trailing edge.
/// One line keeps the strip's height fixed, so notices can sit above it.
struct KeyFooter: View {
    let hints: [FooterHint]

    var body: some View {
        ViewThatFits(in: .horizontal) {
            ForEach(Array(FooterHints.variants(hints).enumerated()), id: \.offset) { _, variant in
                row(variant)
            }
        }
        .font(TallyType.sans(11))
        .foregroundStyle(PaperInk.muted)
        .padding(.horizontal, PaperInk.gutter)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(hints.map(\.text).joined(separator: ", "))
    }

    private func row(_ variant: [FooterHint]) -> some View {
        let pinned = variant.last == FooterHints.keys
        return HStack(spacing: 18) {
            ForEach(Array(variant.dropLast(pinned ? 1 : 0)), id: \.self) { hintView($0) }
            Spacer(minLength: 0)
            if pinned, let last = variant.last { hintView(last) }
        }
        .frame(maxWidth: .infinity)
    }

    private func hintView(_ hint: FooterHint) -> some View {
        Text(verbatim: hint.text)
            .lineLimit(1)
            .fixedSize()
            .foregroundStyle(hint.destructive ? PaperInk.danger : PaperInk.muted)
    }
}
