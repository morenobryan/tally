import XCTest
@testable import TallyUI

final class FoundationTests: XCTestCase {
    func testFormatFillsPlaceholdersInOrder() {
        XCTAssertEqual(LF("{} of {}", "1", "3"), "1 of 3")
    }
}
