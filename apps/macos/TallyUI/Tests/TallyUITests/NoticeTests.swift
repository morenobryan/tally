import XCTest
@testable import TallyUI
@testable import TallyUIMocks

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

    func testNoticeKindIsExplicitNotGuessedFromWording() {
        // No producer falls back to prefix sniffing: a screen with no kind says error.
        XCTAssertEqual(MockShellBackend().snapshot.noticeStyle, .error)
        let shell = MockShellBackend()
        shell.post("Undid: looks like a confirmation")
        XCTAssertEqual(shell.snapshot.noticeStyle, .error, "the wording decides nothing")
    }
}
