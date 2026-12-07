// The Now strip's data, mirroring the Rust view model (`NowStrip`, `NowStripState`
// and `RailBlock` in tally-viewmodel now_strip.rs). Rust finishes every string, so
// Swift draws them as they are and never builds copy of its own. The strip is
// refreshed with the shell snapshot; nothing here is computed per frame.

import Foundation

/// Which situation the strip describes (`NowStripState`).
public enum NowStripState: Hashable, Sendable {
    /// A block contains now.
    case current
    /// Before the first block, or in a gap: the next block is still to come.
    case between
    /// Blocks were planned today and every one is over.
    case dayDone
    /// No blocks today.
    case noPlan
}

/// One of today's blocks, as the day-plan rail lists it (`RailBlock`).
public struct RailBlock: Hashable, Sendable, Identifiable {
    public var id: String
    public var startMin: Int
    public var endMin: Int
    public var kind: CalendarBlockKind
    public var flexibility: CalendarFlexibility
    /// "09:00–11:00 Deep".
    public var timeLabel: String
    /// "Committed · now", "Flexible · next" or "Committed".
    public var detailLabel: String
    /// The kind's glyph: D, R, A in English; F, R, A in Portuguese.
    public var initial: String
    /// Whether this block contains now.
    public var isCurrent: Bool

    public init(id: String, startMin: Int, endMin: Int, kind: CalendarBlockKind, flexibility: CalendarFlexibility,
                timeLabel: String, detailLabel: String, initial: String, isCurrent: Bool) {
        self.id = id
        self.startMin = startMin
        self.endMin = endMin
        self.kind = kind
        self.flexibility = flexibility
        self.timeLabel = timeLabel
        self.detailLabel = detailLabel
        self.initial = initial
        self.isCurrent = isCurrent
    }
}

/// The finished Now strip (`NowStrip`).
public struct NowStrip: Hashable, Sendable {
    public var state: NowStripState
    /// "NOW", "NEXT", or empty when the state has no pill.
    public var pill: String
    /// "Deep work · until 11:00 · 47 min left" and its siblings.
    public var lineOne: String
    /// "Then Reactive at 11:00 · Deep at 13:00"; empty when nothing follows.
    public var lineTwo: String
    /// Started tasks, the same count as the List's WIP meter.
    public var started: UInt32
    /// The WIP cap.
    public var cap: UInt8
    /// The rail heading, "Day plan · 5 Dec".
    public var railTitle: String
    /// Today's blocks in start order.
    public var blocks: [RailBlock]

    public init(state: NowStripState, pill: String, lineOne: String, lineTwo: String, started: UInt32, cap: UInt8,
                railTitle: String, blocks: [RailBlock]) {
        self.state = state
        self.pill = pill
        self.lineOne = lineOne
        self.lineTwo = lineTwo
        self.started = started
        self.cap = cap
        self.railTitle = railTitle
        self.blocks = blocks
    }

    /// What a shell with no data holds: no plan, nothing started, the default cap.
    public static let empty = NowStrip(state: .noPlan, pill: "", lineOne: "", lineTwo: "", started: 0, cap: 3,
                                       railTitle: "", blocks: [])
}

// MARK: - Gallery fixtures

extension NowStrip {
    /// Which canned strip `TALLY_GALLERY_STRIP` selects. Unknown or missing values mean `current`.
    public enum Canned: String, CaseIterable, Sendable {
        case current, between, done, none

        /// Reads `TALLY_GALLERY_STRIP` (`current|between|done|none`, default `current`).
        public static var fromEnvironment: Canned {
            Canned(rawValue: ProcessInfo.processInfo.environment["TALLY_GALLERY_STRIP"] ?? "") ?? .current
        }
    }

    /// One fixed strip per state, for the gallery and tests. Built from the same
    /// catalogue keys Rust's `now_strip` uses, so the copy follows the interface
    /// language (the pt-BR gallery capture) and in English matches Rust exactly.
    public static func canned(_ kind: Canned) -> NowStrip {
        func clock(_ minute: Int) -> String { String(format: "%02d:%02d", minute / 60, minute % 60) }
        func kindName(_ kind: CalendarBlockKind) -> String {
            switch kind {
            case .deep: L("Deep")
            case .reactive: L("Reactive")
            case .admin: L("Admin")
            }
        }
        func work(_ kind: CalendarBlockKind) -> String {
            switch kind {
            case .deep: L("Deep work")
            case .reactive: L("Reactive work")
            case .admin: L("Admin work")
            }
        }
        // Rust's `block_initial`: D, R, A in English; F, R, A in Portuguese.
        func initial(_ kind: CalendarBlockKind) -> String {
            switch kind {
            case .deep: Localization.isPortuguese ? "F" : "D"
            case .reactive: "R"
            case .admin: "A"
            }
        }
        func block(_ id: String, _ start: Int, _ end: Int, _ kind: CalendarBlockKind, _ flex: CalendarFlexibility,
                   _ mark: String? = nil) -> RailBlock {
            let word = flex == .committed ? L("Committed") : L("Flexible")
            let detail = switch mark {
            case "now": LF("{} · now", word)
            case "next": LF("{} · next", word)
            default: word
            }
            // The time label is formatted, not translated, as in Rust.
            return RailBlock(
                id: id, startMin: start, endMin: end, kind: kind, flexibility: flex,
                timeLabel: "\(clock(start))–\(clock(end)) \(kindName(kind))", detailLabel: detail,
                initial: initial(kind), isCurrent: mark == "now")
        }
        /// "Then Reactive at 11:00 · Deep at 13:00".
        func then(_ items: [(CalendarBlockKind, Int)]) -> String {
            LF("Then {}", items.map { LF("{} at {}", kindName($0.0), clock($0.1)) }.joined(separator: " · "))
        }
        let title = LF("Day plan · {}", L("5 Dec"))
        switch kind {
        case .current:
            return NowStrip(
                state: .current, pill: L("NOW"),
                lineOne: LF("{} · until {} · {} left", work(.deep), clock(660), LF("{} min", "47")),
                lineTwo: then([(.reactive, 660), (.deep, 780), (.admin, 900)]),
                started: 2, cap: 3, railTitle: title,
                blocks: [
                    block("b1", 540, 660, .deep, .committed, "now"),
                    block("b2", 660, 780, .reactive, .flexible, "next"),
                    block("b3", 780, 900, .deep, .committed),
                    block("b4", 900, 960, .admin, .flexible),
                ])
        case .between:
            return NowStrip(
                state: .between, pill: L("NEXT"),
                lineOne: LF("{} · at {} · in {}", work(.deep), clock(780), LF("{} min", "25")),
                lineTwo: then([(.admin, 900)]),
                started: 2, cap: 3, railTitle: title,
                blocks: [
                    block("b1", 540, 660, .deep, .committed),
                    block("b3", 780, 900, .deep, .committed, "next"),
                    block("b4", 900, 960, .admin, .flexible),
                ])
        case .done:
            return NowStrip(
                state: .dayDone, pill: "", lineOne: L("Today's blocks are done"), lineTwo: "",
                started: 4, cap: 3, railTitle: title,
                blocks: [
                    block("b1", 540, 660, .deep, .committed),
                    block("b2", 660, 780, .reactive, .flexible),
                ])
        case .none:
            return NowStrip(state: .noPlan, pill: "", lineOne: L("No blocks planned · ⌘2 to plan"), lineTwo: "",
                            started: 0, cap: 3, railTitle: title, blocks: [])
        }
    }
}
