import XCTest
@testable import TallyUI

@MainActor
final class CaptureLogicTests: XCTestCase {
    // MARK: Request coalescing (`hotkey_wake_is_coalesced_without_losing_local_requests`)

    func testHotkeyWakeIsCoalescedWithoutLosingLocalRequests() {
        var pending: [() -> Void] = []
        var delivered: [CaptureRequest] = []
        let queue = CaptureRequestQueue(schedule: { pending.append($0) }, deliver: { delivered.append($0) })
        func drain() { let work = pending; pending.removeAll(); work.forEach { $0() } }

        queue.hotkey(eventTime: 1)
        queue.hotkey(eventTime: 2)
        queue.local()
        drain()
        XCTAssertEqual(delivered, [.hotkey(eventTime: 1), .local])

        // Still pending until acknowledged: further presses are absorbed.
        queue.hotkey(eventTime: 3)
        drain()
        XCTAssertEqual(delivered.count, 2)

        queue.acknowledgeHotkey()
        queue.hotkey(eventTime: 4)
        drain()
        XCTAssertEqual(delivered.last, .hotkey(eventTime: 4))
    }

    func testLocalRequestsAreNeverCoalesced() {
        var delivered: [CaptureRequest] = []
        let queue = CaptureRequestQueue(schedule: { $0() }, deliver: { delivered.append($0) })
        queue.local()
        queue.local()
        XCTAssertEqual(delivered, [.local, .local])
    }

    // MARK: `pending_prewarm_never_creates_a_second_panel`

    func testPendingPrewarmNeverCreatesASecondPanel() {
        let panel = NSObject()
        XCTAssertTrue(shouldPrewarm(ready: nil, visible: nil))
        XCTAssertFalse(shouldPrewarm(ready: panel, visible: nil))
        XCTAssertFalse(shouldPrewarm(ready: nil, visible: panel))
    }

    // MARK: `single_line_paste_preserves_words_and_backspace_removes_graphemes`

    func testSingleLinePastePreservesWords() {
        XCTAssertEqual(singleLine("a\r\nb\nc\u{2028}e\u{301}👨‍👩‍👧‍👦"), "a b c e\u{301}👨‍👩‍👧‍👦")
        XCTAssertEqual(singleLine("x\u{0B}y\u{0C}z\u{85}w\u{2029}v\tu\rt"), "x y z w v u t")
        XCTAssertEqual(singleLine("plain"), "plain")
    }

    // MARK: Submit gate (`CaptureState::submit`)

    func testCompositionBlocksCommit() {
        let backend = MockCaptureBackend()
        XCTAssertEqual(submitCapture(text: "a😀にほん終", isComposing: true, backend: backend), .ignored)
        XCTAssertTrue(backend.captured.isEmpty, "composing text reached persistence")
    }

    func testBlankTextIsRejectedAndKept() {
        let backend = MockCaptureBackend()
        XCTAssertEqual(submitCapture(text: "   ", isComposing: false, backend: backend), .ignored)
        XCTAssertEqual(submitCapture(text: "", isComposing: false, backend: backend), .ignored)
        XCTAssertTrue(backend.captured.isEmpty)
    }

    func testFailedSubmissionReportsAndSuccessFilesTheExactDraft() {
        let backend = MockCaptureBackend()
        backend.refuseNext = "disk full"
        XCTAssertEqual(
            submitCapture(text: "  buy  milk  ", isComposing: false, backend: backend),
            .refused("could not capture the task: disk full")
        )
        XCTAssertTrue(backend.captured.isEmpty)
        XCTAssertEqual(submitCapture(text: "  buy  milk  ", isComposing: false, backend: backend), .filed)
        XCTAssertEqual(backend.captured, ["  buy  milk  "], "the draft goes to Rust untrimmed")
    }

    func testMockRefusesOverlongTitlesLikeTallyCore() {
        let backend = MockCaptureBackend()
        let long = String(repeating: "é", count: 501)
        XCTAssertEqual(
            submitCapture(text: long, isComposing: false, backend: backend),
            .refused("could not capture the task: title is 501 graphemes; the maximum is 500")
        )
        XCTAssertEqual(submitCapture(text: String(repeating: "é", count: 500), isComposing: false, backend: backend), .filed)
    }

    // MARK: Key routing (`on_key_down`, `undo_keys_available`)

    private func route(_ key: CaptureKey, text: String = "", composing: Bool = false,
                       canUndo: Bool = true, canRedo: Bool = true) -> CaptureKeyAction {
        CaptureKeyRouter.route(key, text: text, isComposing: composing, canUndo: canUndo, canRedo: canRedo)
    }

    func testReturnSubmitsEscapeCancels() {
        XCTAssertEqual(route(CaptureKey(name: .returnKey), text: "x"), .submit)
        XCTAssertEqual(route(CaptureKey(name: .returnKey, shift: true), text: "x"), .submit)
        XCTAssertEqual(route(CaptureKey(name: .escape), text: "x"), .cancel)
    }

    func testRepeatedOrModifiedReturnDoesNothing() {
        XCTAssertEqual(route(CaptureKey(name: .returnKey, isRepeat: true), text: "x"), .swallow)
        XCTAssertEqual(route(CaptureKey(name: .returnKey, command: true), text: "x"), .swallow)
        XCTAssertEqual(route(CaptureKey(name: .returnKey, option: true), text: "x"), .swallow)
        XCTAssertEqual(route(CaptureKey(name: .returnKey, control: true), text: "x"), .swallow)
    }

    func testComposingOwnsEveryKey() {
        XCTAssertEqual(route(CaptureKey(name: .returnKey), text: "にほん", composing: true), .passThrough)
        XCTAssertEqual(route(CaptureKey(name: .escape), text: "にほん", composing: true), .passThrough)
        XCTAssertEqual(route(CaptureKey(name: .character("z"), command: true), composing: true), .passThrough)
    }

    func testUndoKeysForwardOnlyWithAnEmptyDraft() {
        let undo = CaptureKey(name: .character("z"), command: true)
        let redo = CaptureKey(name: .character("Z"), command: true, shift: true)
        XCTAssertEqual(route(undo), .undo(isRepeat: false))
        XCTAssertEqual(route(redo), .redo(isRepeat: false))
        XCTAssertEqual(route(CaptureKey(name: .character("z"), command: true, isRepeat: true)), .undo(isRepeat: true))
        // A non-empty draft owns the undo keys.
        XCTAssertEqual(route(undo, text: "draft"), .passThrough)
        XCTAssertEqual(route(redo, text: "draft"), .passThrough)
        // Nothing to undo or redo: the action is not offered.
        XCTAssertEqual(route(undo, canUndo: false), .passThrough)
        XCTAssertEqual(route(redo, canRedo: false), .passThrough)
        XCTAssertTrue(CaptureKeyRouter.undoKeysAvailable(text: "", isComposing: false))
        XCTAssertFalse(CaptureKeyRouter.undoKeysAvailable(text: "", isComposing: true))
        XCTAssertFalse(CaptureKeyRouter.undoKeysAvailable(text: "a", isComposing: false))
    }

    func testOtherKeysStayWithTheField() {
        XCTAssertEqual(route(CaptureKey(name: .character("a")), text: "x"), .passThrough)
        XCTAssertEqual(route(CaptureKey(name: .character("v"), command: true), text: "x"), .passThrough)
        XCTAssertEqual(route(CaptureKey(name: .other)), .passThrough)
    }
}
