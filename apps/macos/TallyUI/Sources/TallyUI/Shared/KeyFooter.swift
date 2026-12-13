// The one key-hint footer every screen shows. A footer lists at most six
// hints, chosen for what is selected, and always ends with "? keys" (the
// full reference): the rare keys live there. A destructive hint (`d delete`,
// `x drop`) is drawn in the danger colour and keeps its verb, so the cue is
// never colour alone.
//
// Each hint draws its key in a keycap (a bordered box) and its verb muted, so
// the key reads first. Hints are clickable: a click sends the key (`KeyClick`),
// so every footer action has a mouse route. A hint may carry a tooltip (`help`) for the exact rule behind
// a short verb.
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
    /// A tooltip for the exact rule behind a short verb.
    var help: String?

    init(_ text: String, drop: Int = 0, destructive: Bool = false, help: String? = nil) {
        self.text = text
        self.destructive = destructive
        self.drop = drop
        self.help = help
    }

    /// The leading key tokens ("j k", "⌥← ⌥→", "esc", "1–4"); empty when the
    /// hint is all words ("type filter").
    var keyPart: String {
        let words = text.split(separator: " ", omittingEmptySubsequences: true)
        let keys = words.prefix { Self.isKeyToken(String($0)) }
        return keys.joined(separator: " ")
    }

    /// What the key does.
    var verbPart: String {
        let key = keyPart
        guard !key.isEmpty else { return text }
        return String(text.dropFirst(key.count)).trimmingCharacters(in: .whitespaces)
    }

    /// A key token is one character, a named key, or a short token with a
    /// symbol or digit in it ("⌘K", "1–4", "⌥←", "/").
    private static func isKeyToken(_ word: String) -> Bool {
        if word.count == 1 { return true }
        // "space" is translated ("espaço"); esc and tab are the same in every language.
        if ["esc", "tab", "space", L("space")].contains(word) { return true }
        return word.count <= 4 && word.contains { !($0.isASCII && $0.isLetter) }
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

    /// The last hint on the Details footer: its fields take `?` as text, so
    /// the reference opens with the menu's ⌘/ there.
    static var detailsKeys: FooterHint { FooterHint(L("⌘/ keys")) }

    /// Whether `hint` is the pinned reference hint of either kind.
    static func isKeys(_ hint: FooterHint?) -> Bool { hint == keys || hint == detailsKeys }

    /// The List: the selected row decides (a snoozed row wakes, a started row
    /// is already started, nothing selected offers only what works). With a
    /// row, `d delegate` is a core key; `tab triage` and `1–4 priority` live
    /// in the `?` sheet (a started row has room for the priority hint).
    static func list(selected row: TaskList.Row?) -> [FooterHint] {
        guard let row else {
            return [FooterHint(L("n new task")), FooterHint(L("⌘K search")), FooterHint(L("tab triage")), keys]
        }
        var hints = [FooterHint(L("↵ done"), drop: 1)]
        if row.snoozedLabel.isEmpty {
            if !row.started { hints.append(FooterHint(L("space start"), drop: 4)) }
            hints.append(FooterHint(L("s snooze"), drop: 2))
        } else {
            hints.append(FooterHint(L("s wake"), drop: 2))
        }
        hints.append(FooterHint(L("x drop"), drop: 3, destructive: true))
        hints.append(FooterHint(L("d delegate"), drop: 5))
        if row.started, row.snoozedLabel.isEmpty { hints.append(FooterHint(L("1–4 priority"), drop: 6)) }
        hints.append(keys)
        return hints
    }

    /// Day: a selected block adds its keys; the day-hop keys stay. A past day
    /// is read-only, so its footer offers only the keys that move.
    static func day(_ day: DaySnapshot) -> [FooterHint] {
        let side = daySideHints(day)
        if day.heldFocused { return side + [FooterHint(L("esc close"), drop: 5), keys] }
        if day.isPast {
            return [
                FooterHint(L("← → day")), FooterHint(L("⌥← ⌥→ week"), drop: 2),
                FooterHint(L("g today"), drop: 1), FooterHint(L("esc list"), drop: 3), keys,
            ]
        }
        if day.unplannedFocused {
            return side + [FooterHint(L("← → day"), drop: 2), FooterHint(L("esc back"), drop: 4), keys]
        }
        var hop = [FooterHint(L("← → day"), drop: 2)]
        if !day.followsToday { hop.append(FooterHint(L("g today"), drop: 4)) }
        guard day.selectedBlock != nil else {
            return [FooterHint(L("n new block"))] + hop + [FooterHint(L("⌥← ⌥→ week"), drop: 3), FooterHint(L("esc list"), drop: 5), keys]
        }
        var hints = [FooterHint(L("↵ accept block"), drop: 1)]
        hints.append(day.selectedTask != nil ? FooterHint(L("u unplan"), drop: 6) : FooterHint(L("a accept all"), drop: 6))
        hints.append(FooterHint(L("h held"), drop: 5))
        hints.append(hop[0])
        // With work in the Not planned lane, "p place" takes the slot of `d delete`
        // (still in the `?` sheet), so the footer stays at six.
        if day.timeline.unplanned.isEmpty {
            hints.append(FooterHint(L("d delete"), drop: 3, destructive: true))
        } else {
            hints.append(FooterHint(L("p place"), drop: 3, help: L("Choose a Not planned task, then ↵ to put it in the first block it fits.")))
        }
        hints.append(keys)
        return hints
    }

    /// The hints the active side lane adds to Day's footer. The held lane owns
    /// its keys; Not planned adds its cursor and "↵ place" once `p` has given
    /// it the keys (this stays the one place that composes the lanes' hints).
    static func daySideHints(_ day: DaySnapshot) -> [FooterHint] {
        switch DaySideTab.active(in: day) {
        case .held:
            return [
                FooterHint(L("j k move"), drop: 1), FooterHint(L("s swap"), drop: 2), FooterHint(L("f defer"), drop: 3),
                FooterHint(L("x dismiss"), drop: 4),
            ]
        case .notPlanned:
            guard day.unplannedFocused else { return [] }
            return [FooterHint(L("j k move"), drop: 3), FooterHint(L("↵ place"), drop: 1)]
        }
    }

    /// Triage: the card's keys, or only the way out when the queue is empty.
    /// `1–4 priority`, `t`, `g` and `e details` are in the `?` sheet (T-01: `p`
    /// and `d` stay visible). With the window narrow, `p project` goes first.
    static func triage(hasTask: Bool, pickerOpen: Bool) -> [FooterHint] {
        if pickerOpen { return pickerHints() }
        guard hasTask else { return [FooterHint(L("↵ go to Today")), FooterHint(L("esc list")), keys] }
        return [
            FooterHint(L("↵ keep"), drop: 1), FooterHint(L("s snooze"), drop: 2), FooterHint(L("x drop"), drop: 3, destructive: true),
            FooterHint(L("p project"), drop: 5), FooterHint(L("d delegate"), drop: 4), keys,
        ]
    }

    /// Waiting: `r` resumes (the one verb, in the hint and in the refusal). The
    /// chase hint is short; its tooltip and the `?` sheet carry the exact rule.
    static func waiting(hasRows: Bool) -> [FooterHint] {
        guard hasRows else { return [FooterHint(L("esc list")), keys] }
        return [
            FooterHint(L("j / k move"), drop: 4), FooterHint(L("r resume"), drop: 1),
            FooterHint(L("p chase later"), drop: 3, help: L("p chases in 2 working days. ⇧p chases in 1 week.")),
            FooterHint(L("↵ details"), drop: 2), FooterHint(L("esc list"), drop: 5), keys,
        ]
    }

    /// Focus: j/k move a task cursor, ↵ opens that task's Details, d opens the day.
    static func focus(hasProject: Bool, pickerOpen: Bool) -> [FooterHint] {
        if pickerOpen { return pickerHints(typeFilter: true) }
        guard hasProject else { return [FooterHint(L("p project")), FooterHint(L("esc list")), keys] }
        return [
            FooterHint(L("j k move"), drop: 4), FooterHint(L("↵ details"), drop: 1), FooterHint(L("d day"), drop: 2),
            FooterHint(L("p project"), drop: 3), FooterHint(L("esc list"), drop: 5), keys,
        ]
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
        if let last = hints.last, isKeys(last), result.last != [last] { result.append([last]) }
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
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .overlay(alignment: .top) { Rectangle().fill(PaperInk.border).frame(height: 1) }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(hints.map(\.text).joined(separator: ", "))
    }

    private func row(_ variant: [FooterHint]) -> some View {
        let pinned = FooterHints.isKeys(variant.last)
        return HStack(spacing: 18) {
            ForEach(Array(variant.dropLast(pinned ? 1 : 0)), id: \.self) { hintView($0) }
            Spacer(minLength: 0)
            if pinned, let last = variant.last { hintView(last) }
        }
        .frame(maxWidth: .infinity)
    }

    private func hintView(_ hint: FooterHint) -> some View { FooterHintLabel(hint: hint) }
}

/// A key glyph in its keycap: a box with a 1 pt `border` stroke, a 5 pt radius
/// and 6 pt of horizontal padding.
///
/// Each glyph is clickable: it sends its own key ("j k" is two targets).
struct FooterKeycap: View {
    static let radius: CGFloat = 5
    static let horizontalPadding: CGFloat = 6
    static let lineWidth: CGFloat = 1

    let text: String
    let color: Color

    var body: some View {
        HStack(spacing: 3) {
            ForEach(Array(KeyLabel.segments(text).enumerated()), id: \.offset) { _, segment in
                switch segment {
                case .key(let glyph, let stroke): ClickableKeyGlyph(glyph: glyph, stroke: stroke)
                case .text(let text): Text(verbatim: text)
                }
            }
        }
            .font(TallyType.sans(11, weight: .semibold))
            .foregroundStyle(color)
            .lineLimit(1)
            .padding(.horizontal, Self.horizontalPadding)
            .padding(.vertical, 1)
            .overlay(RoundedRectangle(cornerRadius: Self.radius, style: .continuous)
                .strokeBorder(PaperInk.border, lineWidth: Self.lineWidth))
            .fixedSize()
    }
}

/// One hint: the key in a keycap, then its verb muted; a destructive hint is
/// all danger, its verb kept so the cue is never colour alone.
struct FooterHintLabel: View {
    let hint: FooterHint

    /// The glyph drawn in the keycap; nil when the hint is all words.
    var keycapText: String? {
        let key = hint.keyPart
        return key.isEmpty ? nil : key
    }

    var body: some View {
        let verb = hint.verbPart
        let keyColor = hint.destructive ? PaperInk.danger : PaperInk.text
        let verbColor = hint.destructive ? PaperInk.danger : PaperInk.muted
        return HStack(spacing: 6) {
            if let key = keycapText {
                FooterKeycap(text: key, color: keyColor)
                if !verb.isEmpty { Text(verbatim: verb).foregroundStyle(verbColor) }
            } else {
                Text(verbatim: verb).foregroundStyle(verbColor)
            }
        }
        .lineLimit(1)
        .fixedSize()
        .contentShape(Rectangle())
        // A click on the hint sends its first key, as pressing it would.
        .onTapGesture { KeyClick.run(KeyLabel.strokes(hint.keyPart).first) }
        .help(hint.help ?? "")
    }
}
