import XCTest
@testable import TallyUI

final class ListKeyRoutingTests: XCTestCase {
    private func list(_ event: ListKeyEvent, picker: Bool = false) -> ListKeyCommand {
        ListKeyRouting.routeList(event, pickerOpen: picker)
    }

    func testNavigationKeysMoveAndAcceptRepeat() {
        XCTAssertEqual(list(ListKeyEvent(.up)), .view(.up))
        XCTAssertEqual(list(ListKeyEvent(.down)), .view(.down))
        XCTAssertEqual(list(.char("j")), .view(.down))
        XCTAssertEqual(list(.char("k")), .view(.up))
        XCTAssertEqual(list(ListKeyEvent(.down, isRepeat: true)), .view(.down))
        XCTAssertEqual(list(.char("j", isRepeat: true)), .view(.down))
    }

    func testDestructiveKeysActOncePerPress() {
        XCTAssertEqual(list(ListKeyEvent(.returnKey)), .view(.enter))
        XCTAssertEqual(list(ListKeyEvent(.space, characters: " ")), .view(.start))
        XCTAssertEqual(list(.char("s")), .view(.snooze))
        XCTAssertEqual(list(.char("x")), .view(.drop))
        XCTAssertEqual(list(.char("d")), .view(.delegate))
        for event in [ListKeyEvent(.returnKey, isRepeat: true), ListKeyEvent(.space, characters: " ", isRepeat: true),
                      .char("s", isRepeat: true), .char("x", isRepeat: true), .char("d", isRepeat: true)] {
            XCTAssertEqual(list(event), .swallow, "\(event)")
        }
    }

    func testDigitKeysSetPriorityOncePerPress() {
        for level in 1...4 {
            XCTAssertEqual(list(.char("\(level)")), .view(.priority(level)))
            XCTAssertEqual(list(.char("\(level)", isRepeat: true)), .swallow)
        }
        XCTAssertEqual(list(.char("5")), .pass)
        XCTAssertEqual(list(.char("0")), .pass)
        // The delegate picker still owns digits.
        XCTAssertEqual(list(.char("1"), picker: true), .picker(.char("1")))
    }

    func testDigitsTypedInSearchNeverBecomePriorityKeys() {
        for level in 1...4 { XCTAssertEqual(ListKeyRouting.routeSearch(.char("\(level)")), .pass) }
    }

    func testFocusAndShellKeys() {
        XCTAssertEqual(list(.char("n")), .focusComposer)
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "?", shift: true)), .toggleShortcuts)
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "k", command: true)), .view(.cmdK))
        XCTAssertEqual(list(ListKeyEvent(.escape)), .view(.escape))
        XCTAssertEqual(list(ListKeyEvent(.tab, characters: "\t")), .toggleTriage)
        XCTAssertEqual(list(ListKeyEvent(.tab, characters: "\t", isRepeat: true)), .swallow)
    }

    func testModifiedKeysPassThrough() {
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "z", command: true)), .pass)
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "1", command: true)), .pass)
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "s", control: true)), .pass)
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "x", option: true)), .pass)
        XCTAssertEqual(list(.char("q")), .pass)
    }

    func testDelegatePickerOwnsTheKeyboard() {
        XCTAssertEqual(list(ListKeyEvent(.escape), picker: true), .picker(.cancel))
        XCTAssertEqual(list(ListKeyEvent(.returnKey), picker: true), .picker(.confirm))
        XCTAssertEqual(list(ListKeyEvent(.up), picker: true), .picker(.prev))
        XCTAssertEqual(list(ListKeyEvent(.down), picker: true), .picker(.next))
        XCTAssertEqual(list(ListKeyEvent(.delete, characters: "\u{7f}"), picker: true), .picker(.backspace))
        XCTAssertEqual(list(.char("j"), picker: true), .picker(.char("j")))
        XCTAssertEqual(list(.char("n"), picker: true), .picker(.char("n")))
        XCTAssertEqual(list(ListKeyEvent(.space, characters: " "), picker: true), .picker(.char(" ")))
        XCTAssertEqual(list(.char("ab"), picker: true), .pickerText("ab"))
        // Confirm and cancel ignore auto-repeat; arrows repeat.
        XCTAssertEqual(list(ListKeyEvent(.returnKey, isRepeat: true), picker: true), .swallow)
        XCTAssertEqual(list(ListKeyEvent(.escape, isRepeat: true), picker: true), .swallow)
        XCTAssertEqual(list(ListKeyEvent(.down, isRepeat: true), picker: true), .picker(.next))
        // Function keys and modified letters never reach the filter.
        XCTAssertEqual(list(ListKeyEvent(.left, characters: "\u{F702}"), picker: true), .swallow)
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "a", control: true), picker: true), .swallow)
        // ⌘K and tab still work while the picker is open.
        XCTAssertEqual(list(ListKeyEvent(.other, characters: "k", command: true), picker: true), .view(.cmdK))
        XCTAssertEqual(list(ListKeyEvent(.tab, characters: "\t"), picker: true), .toggleTriage)
    }

    func testSearchForwardsOnlyArrowsAndCmdK() {
        XCTAssertEqual(ListKeyRouting.routeSearch(ListKeyEvent(.up)), .view(.up))
        XCTAssertEqual(ListKeyRouting.routeSearch(ListKeyEvent(.down, isRepeat: true)), .view(.down))
        XCTAssertEqual(ListKeyRouting.routeSearch(ListKeyEvent(.other, characters: "k", command: true)), .view(.cmdK))
        XCTAssertEqual(ListKeyRouting.routeSearch(.char("j")), .pass)
        XCTAssertEqual(ListKeyRouting.routeSearch(.char("n")), .pass)
        XCTAssertEqual(ListKeyRouting.routeSearch(ListKeyEvent(.up, shift: true)), .pass)
    }

    func testComposerKeepsTabFromTheShell() {
        XCTAssertTrue(ListKeyRouting.composerSwallows(ListKeyEvent(.tab, characters: "\t")))
        XCTAssertTrue(ListKeyRouting.composerSwallows(ListKeyEvent(.tab, characters: "\t", shift: true)))
        XCTAssertFalse(ListKeyRouting.composerSwallows(.char("a")))
        XCTAssertFalse(ListKeyRouting.composerSwallows(ListKeyEvent(.tab, characters: "\t", command: true)))
    }

    func testViewKeyRepeatMatchesRust() {
        XCTAssertEqual(TaskList.ViewKey.allCases.filter(\.acceptsRepeat), [.up, .down, .cmdK, .escape])
        XCTAssertEqual(TaskList.ViewKey.allCases.count, 13)
    }
}
