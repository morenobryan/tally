import SwiftUI
import XCTest
@testable import TallyUI

final class DockBadgeLabelTests: XCTestCase {
    func testTheBadgeShowsOnlyWhenSomethingIsLateAndStaysShort() {
        XCTAssertNil(DockBadgeLabel.text(overdue: 0))
        XCTAssertEqual(DockBadgeLabel.text(overdue: 1), "1")
        XCTAssertEqual(DockBadgeLabel.text(overdue: 99), "99")
        XCTAssertEqual(DockBadgeLabel.text(overdue: 140), "99+")
    }
}

/// Backspace arrives from macOS as DEL (U+007F), not SwiftUI's `.delete`.
final class KeyNameTests: XCTestCase {
    func testBackspaceIsNamedWhicheverCodeItArrivesAs() {
        XCTAssertEqual(CalendarChrome.KeyInput.name(KeyEquivalent("\u{7f}")), "backspace")
        XCTAssertEqual(CalendarChrome.KeyInput.name(.delete), "backspace")
        XCTAssertEqual(CalendarChrome.KeyInput.name(KeyEquivalent("j")), "j")
        let route = FocusKeyRouting.route(pickerOpen: true, CalendarChrome.KeyInput(key: "backspace", characters: "\u{7f}"))
        XCTAssertEqual(route, .run([.backspace]))
    }
}
