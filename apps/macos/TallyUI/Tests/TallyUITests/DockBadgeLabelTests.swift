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
