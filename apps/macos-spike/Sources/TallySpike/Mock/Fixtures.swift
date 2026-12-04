// Deterministic fixture data for the mock backend: folders, projects with
// sections, people, and a task generator that scales from a handful of rows to
// 50,000 without slowing launch much.

import Foundation

struct MockFolder {
    let id: String
    let name: String
}

struct MockProject {
    let id: String
    let name: String
    /// Index into `Fixtures.folders`, or nil for an unfiled project.
    let folder: Int?
    let color: String
    let sections: [String]
    /// Task titles typical for this project; the generator varies them.
    let titles: [String]
}

enum Fixtures {
    static let folders = [
        MockFolder(id: "work", name: "Work"),
        MockFolder(id: "personal", name: "Personal"),
    ]

    static let projects = [
        MockProject(
            id: "planning", name: "Planning", folder: 0, color: "#42647F",
            sections: ["Roadmap", "Reviews", "Hiring"],
            titles: [
                "Draft the Q1 roadmap for sync", "Review the onboarding metrics",
                "Write up the planning retro", "Prepare the board update",
                "Agree OKRs with the platform team", "Reply to the design review",
                "Shortlist candidates for the iOS role", "Schedule interviews for Thursday",
                "Update the hiring scorecard", "Collect feedback on the pricing memo",
            ]
        ),
        MockProject(
            id: "sync", name: "Sync", folder: 0, color: "#6F8F72",
            sections: ["Protocol", "Conflict UI", "Testing"],
            titles: [
                "Spec the merge rules for recurring tasks", "Fix the clock skew test",
                "Sketch the conflict banner", "Benchmark the delta encoder",
                "Write the key rotation note", "Add a fuzz target for the decoder",
                "Pair on the vector clock refactor", "Profile the cold sync path",
                "Review Dmitri's CRDT branch", "Document the wire format",
            ]
        ),
        MockProject(
            id: "support", name: "Support", folder: 0, color: "#8C611F",
            sections: ["Escalations", "Docs"],
            titles: [
                "Answer the import bug report", "Call back about the license transfer",
                "Update the FAQ on encryption", "Triage this week's crash reports",
                "Write the backup restore guide", "Follow up on the refund request",
                "Record a screencast of quick capture", "Check the keyboard shortcuts page",
            ]
        ),
        MockProject(
            id: "home", name: "Home", folder: 1, color: "#A9483A",
            sections: ["Repairs", "Errands"],
            titles: [
                "Book the boiler service", "Fix the bathroom tap",
                "Order a new desk lamp", "Pick up the dry cleaning",
                "Renew the parking permit", "Return the library books",
                "Buy birthday present for Sam", "Clear out the garage",
            ]
        ),
        MockProject(
            id: "health", name: "Health", folder: 1, color: "#9CBB9C",
            sections: ["Appointments", "Routine"],
            titles: [
                "Book the dentist", "Refill the prescription",
                "Schedule the eye test", "Plan three runs this week",
                "Sign up for the climbing course", "Stretch after work",
            ]
        ),
        MockProject(
            id: "writing", name: "Writing", folder: nil, color: "#67635C",
            sections: ["Essays", "Talks"],
            titles: [
                "Outline the essay on local-first software", "Edit the second draft",
                "Send the talk proposal", "Make slides for the meetup",
                "Read the three papers on CRDTs", "Pitch the piece to the newsletter",
            ]
        ),
    ]

    static let people = ["Ana", "Ben Ortiz", "Chloé", "Dmitri", "Priya", "Sam"]

    static let inboxTitles = [
        "Look into the flaky CI job", "Idea: weekly review template",
        "Ask Priya about the offsite dates", "Cancel the unused SaaS trial",
        "Check the electricity bill", "Read the article on calm software",
        "Find a gift for the team lead", "Note: the tax deadline moved",
        "Try the new coffee place", "Sort the photo backups",
    ]

    /// Varies repeated titles so large fixtures do not read as copy-paste.
    static let qualifiers = [
        "", "", "", "", " for Monday", " before the offsite", " (part 2)",
        " again", " with Ana", " for the client", " — quick pass", " this week",
    ]
}

/// SplitMix64: tiny, fast, deterministic.
struct SeededRandom {
    private var state: UInt64

    init(seed: UInt64) { state = seed }

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }

    /// Uniform in 0..<bound.
    mutating func below(_ bound: Int) -> Int {
        Int(next() % UInt64(bound))
    }
}

/// ULID-shaped ids (26 Crockford base32 characters), deterministic per index.
enum MockID {
    private static let alphabet = Array("0123456789ABCDEFGHJKMNPQRSTVWXYZ".utf8)

    static func make(index: Int, random: inout SeededRandom) -> String {
        // 48-bit millisecond time near December 2026, one ms per task.
        let time = UInt64(1_796_000_000_000 + index)
        let entropy = random.next()
        var bytes = [UInt8](repeating: 0, count: 26)
        var value = time
        for position in stride(from: 9, through: 0, by: -1) {
            bytes[position] = alphabet[Int(value & 31)]
            value >>= 5
        }
        var noise = entropy
        for position in 10..<26 {
            bytes[position] = alphabet[Int(noise & 31)]
            noise = (noise >> 5) | (noise << 59)
        }
        return String(decoding: bytes, as: UTF8.self)
    }
}

/// "Fri 11 Dec" for each day offset from today, formatted once.
struct DayLabels {
    let range: ClosedRange<Int>
    private let labels: [String]

    init(range: ClosedRange<Int>) {
        self.range = range
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_GB")
        formatter.dateFormat = "EEE d MMM"
        let calendar = Calendar.current
        let today = calendar.startOfDay(for: Date())
        labels = range.map { offset in
            formatter.string(from: calendar.date(byAdding: .day, value: offset, to: today) ?? today)
        }
    }

    func label(_ offset: Int) -> String {
        labels[offset - range.lowerBound]
    }
}
