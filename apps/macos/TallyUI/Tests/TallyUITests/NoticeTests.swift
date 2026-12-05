import XCTest
@testable import TallyUI

@MainActor
final class NoticeTests: XCTestCase {
    func test_infoNotice_autoDismisses() async {
        var waited: [Duration] = []
        var dismissed = 0
        await NoticeAutoDismiss.run(style: .info, sleep: { waited.append($0) }, onDismiss: { dismissed += 1 })
        XCTAssertEqual(waited, [.seconds(3)])
        XCTAssertEqual(dismissed, 1)
    }

    func testErrorNoticeNeverDismissesItself() async {
        var waited = 0
        var dismissed = 0
        await NoticeAutoDismiss.run(style: .error, sleep: { _ in waited += 1 }, onDismiss: { dismissed += 1 })
        XCTAssertEqual(waited, 0)
        XCTAssertEqual(dismissed, 0)
    }

    func testCancelledWaitDismissesNothing() async {
        struct Cancelled: Error {}
        var dismissed = 0
        await NoticeAutoDismiss.run(style: .info, sleep: { _ in throw Cancelled() }, onDismiss: { dismissed += 1 })
        XCTAssertEqual(dismissed, 0)
    }

    func testOnlyShellConfirmationsAreInfo() {
        XCTAssertEqual(NoticeStyle.forAppNotice("undid: complete task"), .info)
        XCTAssertEqual(NoticeStyle.forAppNotice("redid: complete task"), .info)
        XCTAssertEqual(NoticeStyle.forAppNotice("backed up to ~/x"), .info)
        XCTAssertEqual(NoticeStyle.forAppNotice("That project is archived. Restore it first."), .error)
        XCTAssertEqual(NoticeStyle.forAppNotice("Could not back up: disk full. Check the folder and try again."), .error)
    }
}
