// The mock details backend follows the Rust rules it stands in for:
// `DetailsDraft::command`/`is_unchanged`, `filtered_*`, `parse_date_input`,
// `parse_title`/`parse_notes` and `safe_link`.

import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class DetailsMockBackendTests: XCTestCase {
    private let today = DetailsDate(year: 2026, month: 12, day: 1) // a Tuesday

    private func backend(_ task: DetailsTask = DetailsTask(id: "t", title: "Write report")) -> MockDetailsBackend {
        MockDetailsBackend(today: today, tasks: [task])
    }

    private func draft(_ backend: MockDetailsBackend, _ change: (inout DetailsDraft) -> Void) -> DetailsDraft {
        var draft = DetailsEditor(backend: backend, taskID: "t")!.draft
        change(&draft)
        return draft
    }

    func testFiltersFoldCaseAndSort() {
        let backend = backend()
        XCTAssertEqual(backend.projects(matching: "").map(\.name), ["Garden", "Home", "Sync engine", "Travel 2027", "Work"],
                       "archived projects are left out")
        XCTAssertEqual(backend.projects(matching: "WO").map(\.name), ["Work"])
        XCTAssertEqual(backend.sections(of: "work", matching: "").map(\.name), ["Planning", "Reviews", "Hiring"],
                       "sections keep their position order")
        XCTAssertEqual(backend.persons(matching: "LÉA").map(\.name), ["Léa Martin"])
        XCTAssertEqual(backend.projectName(id: "old"), "Old plans", "labels still find archived projects")
    }

    func testSaveTrimsTextAndParsesDatesAgainstToday() {
        let backend = backend()
        let result = backend.save(draft(backend) {
            $0.title = "  Ship it  "
            $0.notes = "  line one\n\nline two  "
            $0.due = " tomorrow "
            $0.deadline = "2026-12-31"
            $0.priority = 1
        })
        XCTAssertEqual(result, .saved)
        let task = backend.task(id: "t")!
        XCTAssertEqual(task.title, "Ship it")
        XCTAssertEqual(task.notes, "line one\n\nline two")
        XCTAssertEqual(task.dueOn, DetailsDate(year: 2026, month: 12, day: 2))
        XCTAssertEqual(task.deadlineOn, DetailsDate(year: 2026, month: 12, day: 31))
        XCTAssertEqual(task.priority, 1)
    }

    func testRefusals() {
        let backend = backend()
        XCTAssertEqual(backend.save(draft(backend) { $0.title = " " }), .refused("Add a title, then try again."))
        XCTAssertEqual(backend.save(draft(backend) { $0.title = String(repeating: "é", count: 501) }),
                       .refused("Too long: 501 characters, limit 500. Shorten it and press return."))
        XCTAssertEqual(backend.save(draft(backend) { $0.notes = String(repeating: "x", count: 10_001) }),
                       .refused("Notes are too long: 10001 characters, limit 10000. Shorten them and try again."))
        XCTAssertEqual(backend.save(draft(backend) { $0.due = "someday" }), .refused("“someday” is not a date"))
        XCTAssertEqual(backend.save(draft(backend) { $0.due = "2026-12-10"; $0.deadline = "2026-12-09" }),
                       .refused("The due date is after the hard due date."))
        backend.refuseNextDispatch = "disk full"
        XCTAssertEqual(backend.save(draft(backend) { $0.title = "x" }), .refused("disk full"))
        XCTAssertEqual(backend.dispatched, [])
    }

    func testUnchangedDraftsDispatchNothingButRelativeWordsCountAsChanges() {
        var task = DetailsTask(id: "t", title: "Write report")
        task.dueOn = DetailsDate(year: 2026, month: 12, day: 3)
        let backend = backend(task)
        XCTAssertEqual(backend.save(draft(backend) { _ in }), .unchanged)
        XCTAssertEqual(backend.save(draft(backend) { $0.title = "  Write report " }), .unchanged, "whitespace is trimmed")
        XCTAssertEqual(backend.save(draft(backend) { $0.due = "thursday" }), .saved)
        XCTAssertEqual(backend.task(id: "t")?.dueOn, DetailsDate(year: 2026, month: 12, day: 3))
    }

    func testAPickedDateSurvivesItsFormattedText() {
        let backend = backend()
        let picked = DetailsDate(year: 2027, month: 4, day: 2)
        XCTAssertEqual(backend.save(draft(backend) {
            $0.due = backend.formatDate(picked)
            $0.originalDue = picked
        }), .saved)
        XCTAssertEqual(backend.task(id: "t")?.dueOn, picked)
    }

    func testDateParsing() {
        let backend = backend()
        func parse(_ text: String) -> DetailsDate? { backend.parseDate(text, today: today) }
        XCTAssertEqual(parse("today"), today)
        XCTAssertEqual(parse("Tomorrow"), DetailsDate(year: 2026, month: 12, day: 2))
        XCTAssertEqual(parse("day after tomorrow"), DetailsDate(year: 2026, month: 12, day: 3))
        XCTAssertEqual(parse("in 2 weeks"), DetailsDate(year: 2026, month: 12, day: 15))
        XCTAssertEqual(parse("tuesday"), today, "a weekday includes today")
        XCTAssertEqual(parse("friday"), DetailsDate(year: 2026, month: 12, day: 4))
        XCTAssertEqual(parse("next friday"), DetailsDate(year: 2026, month: 12, day: 11))
        XCTAssertEqual(parse("jan 5"), DetailsDate(year: 2027, month: 1, day: 5), "a yearless date is the next one")
        XCTAssertEqual(parse("5 march 2028"), DetailsDate(year: 2028, month: 3, day: 5))
        XCTAssertNil(parse("2026-04-31"))
        XCTAssertNil(parse("soon"))
        let formatted = backend.formatDate(DetailsDate(year: 2027, month: 2, day: 14))
        XCTAssertEqual(parse(formatted), DetailsDate(year: 2027, month: 2, day: 14), "the short format round-trips")
    }

    func testDefaultChaseDateSkipsTheWeekend() {
        let backend = backend()
        XCTAssertEqual(backend.defaultChaseDate(today: DetailsDate(year: 2026, month: 11, day: 27)),
                       DetailsDate(year: 2026, month: 12, day: 1))
    }

    func testTitleMarkdown() {
        let spans = backend().parseTitle("a **b** `c` ~~d~~ *e* [f](https://x.test)")
        XCTAssertEqual(spans.map(\.text).joined(), "a b c d e [f](https://x.test)", "titles have no links")
        XCTAssertTrue(spans.first { $0.text == "b" }!.bold)
        XCTAssertTrue(spans.first { $0.text == "c" }!.code)
        XCTAssertTrue(spans.first { $0.text == "d" }!.strike)
        XCTAssertTrue(spans.first { $0.text == "e" }!.italic)
    }

    func testNotesMarkdownBlocks() {
        let blocks = backend().parseNotes("""
        # Head
        Some [link](https://x.test) text.

        - [x] done
        - [ ] open

        1. one
        2. two

        > quoted

        ```
        code
        ```

        | a | b |
        | - | - |
        | 1 | 2 |

        ---
        """)
        guard blocks.count == 8 else { return XCTFail("got \(blocks)") }
        XCTAssertEqual(blocks[0], .heading(level: 1, spans: [InlineSpanModel(text: "Head")]))
        guard case .paragraph(let spans) = blocks[1] else { return XCTFail("paragraph") }
        XCTAssertEqual(spans.first { $0.link != nil }?.link, "https://x.test")
        guard case .list(nil, let tasks) = blocks[2] else { return XCTFail("task list") }
        XCTAssertEqual(tasks.map(\.checked), [true, false])
        guard case .list(1, let ordered) = blocks[3] else { return XCTFail("ordered list") }
        XCTAssertEqual(ordered.count, 2)
        XCTAssertEqual(blocks[4], .quote([.paragraph([InlineSpanModel(text: "quoted")])]))
        XCTAssertEqual(blocks[5], .codeBlock("code"))
        guard case .table(let header, let rows) = blocks[6] else { return XCTFail("table") }
        XCTAssertEqual(header.count, 2)
        XCTAssertEqual(rows.count, 1)
        XCTAssertEqual(blocks[7], .rule)
    }

    func testOnlySafeLinksOpen() {
        XCTAssertNotNil(DetailsInline.safeLink("https://x.test"))
        XCTAssertNotNil(DetailsInline.safeLink("MAILTO:a@b.c"))
        XCTAssertNil(DetailsInline.safeLink("file:///etc/passwd"))
        XCTAssertNil(DetailsInline.safeLink("javascript:alert(1)"))
        let attributed = DetailsInline.attributed(
            [InlineSpanModel(text: "bad", link: "file:///x"), InlineSpanModel(text: "ok", link: "https://x.test")],
            look: DetailsTextLook(size: 13))
        let links = attributed.runs.compactMap(\.link)
        XCTAssertEqual(links, [URL(string: "https://x.test")!])
    }
}
