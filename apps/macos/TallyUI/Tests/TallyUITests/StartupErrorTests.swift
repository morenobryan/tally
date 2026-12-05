import XCTest
@testable import TallyUI

@MainActor
final class StartupErrorTests: XCTestCase {
    func test_startupError_offersQuitAndRetry() {
        XCTAssertEqual(StartupErrorView.Action.allCases, [.quit, .retry])
        XCTAssertEqual(StartupErrorView.Action.quit.title, "Quit Tally")
        XCTAssertEqual(StartupErrorView.Action.retry.title, "Try Again")
        XCTAssertTrue(StartupErrorView.Action.quit.isPrimary)
        XCTAssertFalse(StartupErrorView.Action.retry.isPrimary)

        var performed: [StartupErrorView.Action] = []
        let view = StartupErrorView(
            error: StartupErrorModel(message: "m", recovery: "r"),
            perform: { performed.append($0) }
        )
        view.perform(.retry)
        view.perform(.quit)
        XCTAssertEqual(performed, [.retry, .quit])
    }

    func test_tooLong_message_isPlain() {
        let backend = MockCaptureBackend()
        let long = String(repeating: "x", count: 612)
        XCTAssertThrowsError(try backend.capture(long)) { error in
            let message = (error as? BackendError)?.message ?? ""
            XCTAssertEqual(message, "Too long: 612 characters, limit 500. Shorten it and press return.")
            XCTAssertFalse(message.contains("grapheme"))
            XCTAssertTrue(message.first?.isUppercase ?? false)
        }
    }
}
