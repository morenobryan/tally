import AppKit
import XCTest
@testable import TallyUI

/// The real panel and NSTextField, driven through the field editor the way
/// AppKit and input methods drive it (never shown, never key).
@MainActor
final class CaptureFieldTests: XCTestCase {
    private var keys: [CaptureKey] = []
    private var panel: CapturePanel!

    override func setUp() async throws {
        keys = []
        panel = CapturePanel(onKey: { [unowned self] key, _ in
            keys.append(key)
            return key.name == .returnKey || key.name == .escape
        })
        panel.focusField()
    }

    override func tearDown() async throws {
        panel.orderOut(nil)
        panel = nil
    }

    private func editor() throws -> NSTextView {
        try XCTUnwrap(panel.firstResponder as? NSTextView)
    }

    private func type(_ text: String) throws {
        try editor().insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
    }

    func testFieldIsFocusedWhileHidden() throws {
        XCTAssertFalse(panel.isVisible)
        XCTAssertNotNil(panel.model.field)
        XCTAssertTrue(try editor().isFieldEditor)
        XCTAssertEqual(panel.draft, "")
    }

    func testReturnWhileComposingInsertsNothing() throws {
        let editor = try editor()
        try type("a")
        editor.setMarkedText("にほん", selectedRange: NSRange(location: 3, length: 0),
                             replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(panel.isComposing)
        XCTAssertEqual(panel.draft, "aにほん")
        editor.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        XCTAssertEqual(keys.map(\.name), [.returnKey])
        XCTAssertEqual(panel.draft, "aにほん", "no line break inserted")
        try type("日本")
        XCTAssertFalse(panel.isComposing)
        XCTAssertEqual(panel.draft, "a日本")
    }

    func testLineBreakAndTabCommandsNeverInsertText() throws {
        let editor = try editor()
        try type("x")
        for selector in [#selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)),
                         #selector(NSResponder.insertLineBreak(_:)),
                         #selector(NSResponder.insertTab(_:))] {
            editor.doCommand(by: selector)
        }
        XCTAssertEqual(panel.draft, "x")
        XCTAssertTrue(panel.firstResponder === editor, "Tab keeps focus in the field")
    }

    func testEscapeIsRouted() throws {
        try editor().doCommand(by: #selector(NSResponder.cancelOperation(_:)))
        XCTAssertEqual(keys.map(\.name), [.escape])
    }

    func testPastedLineBreaksBecomeSpaces() throws {
        try type("a\r\nb\nc\u{2028}d")
        XCTAssertEqual(panel.draft, "a b c d")
        XCTAssertEqual(try editor().selectedRange().location, 7)
    }

    func testPasteboardTextIsMadeOneLine() throws {
        let board = NSPasteboard(name: NSPasteboard.Name("dev.tally.capture-tests"))
        board.clearContents()
        board.setString("buy\r\nmilk\tnow", forType: .string)
        XCTAssertTrue(try editor().readSelection(from: board, type: .string))
        XCTAssertEqual(panel.draft, "buy milk now")
        board.releaseGlobally()
    }

    func testBackspaceRemovesAGraphemeCluster() throws {
        try type("e\u{301}👨‍👩‍👧‍👦")
        try editor().deleteBackward(nil)
        XCTAssertEqual(panel.draft, "e\u{301}")
        try editor().deleteBackward(nil)
        XCTAssertEqual(panel.draft, "")
    }

    func testResetEmptiesTheFieldAndNotice() throws {
        try type("draft")
        panel.notice = "could not capture the task: x"
        panel.reset()
        XCTAssertEqual(panel.draft, "")
        XCTAssertNil(panel.notice)
        XCTAssertTrue(try editor().isFieldEditor)
    }
}
