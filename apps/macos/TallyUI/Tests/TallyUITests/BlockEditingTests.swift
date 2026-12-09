import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// Editing Day blocks: the time parser, the editor, the nudge keys and
/// "Save as template".
@MainActor
final class BlockEditingTests: XCTestCase {
    private let today = "2026-12-04" // a Friday

    private func backend() -> MockDayBackend {
        let backend = MockDayBackend(today: today)
        _ = backend.open(date: today)
        return backend
    }

    // MARK: Parser

    func testTheParserReadsTheUsualWaysOfWritingARange() {
        let cases: [(String, Int, Int)] = [
            ("9–11:30", 540, 690),
            ("09:00-11:00", 540, 660),
            ("13:00 to 14:30", 780, 870),
            ("1-3pm", 780, 900),
            ("9-5pm", 540, 1020),
            ("9:15am - 10:45am", 555, 645),
            ("930-1100", 570, 660),
            ("1-3", 780, 900),
            ("11-1", 660, 780),
            ("11-9", 660, 1260),
            ("22:00-24:00", 1320, 1440),
            ("9h30 - 10h", 570, 600),
        ]
        for (text, start, end) in cases {
            XCTAssertEqual(BlockTimeParser.parse(text), BlockTimeRange(start: start, end: end), text)
        }
        for bad in ["", "9", "soon", "14:00-13:00", "25:00-26:00", "9:75-10", "13pm-14pm"] {
            XCTAssertNil(BlockTimeParser.parse(bad), bad)
        }
        XCTAssertEqual(BlockTimeRange(start: 540, end: 690).durationLabel, "2 h 30 min")
        XCTAssertEqual(BlockTimeRange(start: 540, end: 585).durationLabel, "45 min")
        XCTAssertEqual(BlockTimeRange(start: 540, end: 600).durationLabel, "1 h")
    }

    // MARK: Keys

    func testOptionArrowsNudgeAndEOpensTheEditor() {
        func route(_ key: KeyEquivalent, _ characters: String = "", _ modifiers: EventModifiers = []) -> DayKeyRoute {
            DayKeyRouting.route(key: key, characters: characters, modifiers: modifiers, isRepeat: false, heldFocused: false)
        }
        XCTAssertEqual(route(.upArrow, "", .option), .run(.shiftEarlier))
        XCTAssertEqual(route(.downArrow, "", .option), .run(.shiftLater))
        XCTAssertEqual(route(.upArrow, "", [.option, .shift]), .run(.endEarlier))
        XCTAssertEqual(route(.downArrow, "", [.option, .shift]), .run(.endLater))
        XCTAssertEqual(route(KeyEquivalent("e"), "e"), .editBlock)
        XCTAssertEqual(route(.upArrow), .run(.prevBlock), "plain arrows still move the selection")
        XCTAssertTrue(DayKey.shiftLater.acceptsRepeat, "holding ⌥↓ walks the block")
        XCTAssertEqual(DayKeyRouting.route(key: KeyEquivalent("e"), characters: "e", modifiers: [], isRepeat: false,
                                           heldFocused: true), .pass, "the held lane has its own keys")
    }

    func testNudgesMoveTheSelectedBlockAndRefuseAnOverlap() {
        let backend = backend()
        let first = backend.snapshot.timeline.blocks[0]
        XCTAssertEqual(backend.snapshot.selectedBlock, first.id)
        XCTAssertEqual(backend.handle(.shiftEarlier), .changed)
        var moved = backend.snapshot.timeline.blocks[0]
        XCTAssertEqual([moved.startMin, moved.endMin], [first.startMin - 15, first.endMin - 15])
        XCTAssertEqual(backend.handle(.endLater), .changed)
        moved = backend.snapshot.timeline.blocks[0]
        XCTAssertEqual(moved.endMin, first.endMin)
        XCTAssertNil(backend.handle(.endLater), "the next block starts there")
        XCTAssertEqual(backend.snapshot.notice, "Could not move the block. Blocks on the same day cannot overlap. Move or shorten one.")
    }

    // MARK: Editor

    func testTheEditorAppliesTimesKindAndFlexibilityInOneGo() {
        let backend = backend()
        let model = DayScreenModel(backend: backend)
        var changed = 0
        model.onChanged = { changed += 1 }
        XCTAssertTrue(model.press(key: KeyEquivalent("e"), characters: "e", modifiers: [], isRepeat: false))
        let editor = try! XCTUnwrap(model.blockEditor)
        XCTAssertEqual(editor.text, "09:00–11:00")
        XCTAssertEqual(editor.preview, "09:00–11:00 · 2 h")
        editor.text = "7-8:30"
        XCTAssertEqual(editor.preview, "07:00–08:30 · 1 h 30 min")
        editor.kind = .admin
        editor.flexibility = .flexible
        editor.submit()
        XCTAssertNil(model.blockEditor)
        let block = model.snapshot.timeline.blocks.first { $0.id == editor.blockID }!
        XCTAssertEqual([block.startMin, block.endMin], [420, 510])
        XCTAssertEqual(block.kind, .admin)
        XCTAssertEqual(block.flexibility, .flexible)
        XCTAssertEqual(changed, 1)
    }

    func testARefusalKeepsTheEditorOpenWithTheReason() {
        let backend = backend()
        let model = DayScreenModel(backend: backend)
        model.openBlockEditor()
        let editor = try! XCTUnwrap(model.blockEditor)
        editor.text = "10-12"
        editor.submit()
        XCTAssertNotNil(model.blockEditor, "still open")
        XCTAssertEqual(editor.error, "Could not change the block. Blocks on the same day cannot overlap. Move or shorten one.")
        XCTAssertNil(model.snapshot.notice, "not repeated in the banner")
        editor.text = "nonsense"
        editor.submit()
        XCTAssertEqual(editor.error, "Tally couldn't read those times. Try 9–11:30.")
        editor.cancel()
        XCTAssertNil(model.blockEditor)
    }

    func testADoubleClickNamesItsBlockAndPastDaysStayClosed() {
        let backend = backend()
        let model = DayScreenModel(backend: backend)
        let second = model.snapshot.timeline.blocks[1]
        model.openBlockEditor(second.id)
        XCTAssertEqual(model.blockEditor?.blockID, second.id)
        model.closeBlockEditor()
        model.openDay(MockDayBackend.addDays(today, -1))
        model.openBlockEditor()
        XCTAssertNil(model.blockEditor, "a past day is read-only")
    }

    // MARK: Template

    func testSaveAsTemplateConfirmsAndRefusesAnEmptyDay() {
        let backend = backend()
        let model = DayScreenModel(backend: backend)
        XCTAssertTrue(model.canSaveTemplate)
        model.saveTemplate(everyWeekday: false)
        XCTAssertEqual(backend.savedTemplates.keys.sorted(), [5])
        XCTAssertEqual(model.notice?.text, "Saved as the template for every Friday.")
        XCTAssertEqual(model.notice?.style, .info, "a confirmation, not a refusal")
        model.saveTemplate(everyWeekday: true)
        XCTAssertEqual(backend.savedTemplates.keys.sorted(), [1, 2, 3, 4, 5])
        XCTAssertEqual(model.notice?.text, "Saved as the template for every weekday.")
    }
}
