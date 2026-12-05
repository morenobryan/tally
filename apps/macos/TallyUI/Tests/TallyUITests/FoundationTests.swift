import XCTest
@testable import TallyUI

final class FoundationTests: XCTestCase {
    func testFormatFillsPlaceholdersInOrder() {
        XCTAssertEqual(LF("{} of {}", "1", "3"), "1 of 3")
    }

    func testPluralUsesTheEnglishRuleByDefault() {
        XCTAssertEqual(LN(1, "{} task", "{} tasks"), "1 task")
        XCTAssertEqual(LN(0, "{} task", "{} tasks"), "0 tasks")
    }
}
