import AppKit
import XCTest
@testable import TallyUI

@MainActor
private final class FakeTarget: CaptureFocusTarget {
    let name: String
    var isTerminated = false
    var activations = 0
    var accepts = true
    init(_ name: String) { self.name = name }
    func activate() -> Bool { activations += 1; return accepts }
}

@MainActor
private final class FakeSurface: CaptureSurface {
    var draft = ""
    var isComposing = false
    var isKey = false
    var notice: String?
    var info: String?
    var warmed = 0, presented: [CaptureRequest] = [], dismissed = 0, resets = 0
    var previewSource: (@Sendable (String) -> String)?
    func setPreviewSource(_ source: @escaping @Sendable (String) -> String) { previewSource = source }
    let onKey: (CaptureKey, CaptureSurface) -> Bool
    init(onKey: @escaping (CaptureKey, CaptureSurface) -> Bool) { self.onKey = onKey }

    func warm() { warmed += 1 }
    func present(for request: CaptureRequest) { presented.append(request); isKey = true }
    func dismiss() { dismissed += 1; isKey = false }
    func reset() { resets += 1; draft = ""; notice = nil; info = nil }

    @discardableResult
    func press(_ key: CaptureKey) -> Bool { onKey(key, self) }
}

@MainActor
private final class FakeEnvironment: CaptureEnvironment {
    var surfaces: [FakeSurface] = []
    var front: FakeTarget?
    var listReturns = 0
    var lines: [String] = []

    func makeSurface(onKey: @escaping (CaptureKey, CaptureSurface) -> Bool) -> CaptureSurface {
        let surface = FakeSurface(onKey: onKey)
        surfaces.append(surface)
        return surface
    }
    func frontmostOtherApp() -> CaptureFocusTarget? { front }
    func returnToList() { listReturns += 1 }
    func log(_ line: String) { lines.append(line) }
}

@MainActor
final class CaptureControllerTests: XCTestCase {
    private var environment: FakeEnvironment!
    private var backend: MockCaptureBackend!
    private var controller: CaptureController!

    override func setUp() async throws {
        environment = FakeEnvironment()
        backend = MockCaptureBackend()
        // Deliver requests synchronously.
        controller = CaptureController(backend: backend, environment: environment, schedule: { $0() },
                                       afterConfirmation: { $0() })
    }

    private var visible: FakeSurface? { controller.visible as? FakeSurface }

    func testPrewarmBuildsOneHiddenPanelAndTheFirstPressUsesIt() {
        controller.prewarm()
        controller.prewarm()
        XCTAssertEqual(environment.surfaces.count, 1)
        XCTAssertEqual(environment.surfaces[0].warmed, 1)
        controller.requestFromHotkey()
        XCTAssertTrue(visible === environment.surfaces[0])
        XCTAssertNil(controller.ready)
        controller.prewarm()
        XCTAssertEqual(environment.surfaces.count, 1, "no prewarm while a panel is visible")
    }

    // L11
    func testEveryPanelPreviewsThroughTheBackendsParser() {
        controller.prewarm()
        let source = environment.surfaces[0].previewSource
        XCTAssertEqual(source?("Call Sam !p2 ~fri"), "P2 · due Fri · Inbox")
        XCTAssertEqual(source?("Plain words"), "")
    }

    func testPressWithoutPrewarmBuildsOnDemand() {
        controller.requestFromHotkey()
        XCTAssertEqual(environment.surfaces.count, 1)
        XCTAssertEqual(visible?.presented.count, 1)
    }

    func testHotkeyRemembersTheFrontmostAppAndEscReturnsToIt() {
        let finder = FakeTarget("Finder")
        environment.front = finder
        controller.prewarm()
        controller.requestFromHotkey()
        XCTAssertTrue(controller.previous === finder)
        let panel = visible!
        panel.draft = "half a thought"
        XCTAssertTrue(panel.press(CaptureKey(name: .escape)))
        XCTAssertFalse(controller.isVisible)
        XCTAssertEqual(finder.activations, 1)
        XCTAssertEqual(environment.listReturns, 0)
        XCTAssertTrue(backend.captured.isEmpty, "esc never files")
        // Reset and kept ready: the next press is fast and starts empty.
        XCTAssertEqual(panel.resets, 1)
        XCTAssertEqual(panel.draft, "")
        XCTAssertTrue(controller.ready === panel)
        XCTAssertEqual(environment.surfaces.count, 1)
    }

    func testLocalCaptureReturnsToTheList() {
        environment.front = FakeTarget("Finder") // ignored for local requests
        controller.requestLocal()
        XCTAssertNil(controller.previous)
        visible!.press(CaptureKey(name: .escape))
        XCTAssertEqual(environment.listReturns, 1)
    }

    func testPressFromTallyItselfReturnsToTheList() {
        environment.front = nil // frontmostOtherApp filters this process
        controller.requestFromHotkey()
        visible!.press(CaptureKey(name: .escape))
        XCTAssertEqual(environment.listReturns, 1)
    }

    func testRepressWhileOpenKeepsTheDraftAndRefreshesTheReturnTarget() {
        let finder = FakeTarget("Finder"), notes = FakeTarget("Notes")
        environment.front = finder
        controller.requestFromHotkey()
        let panel = visible!
        panel.draft = "keep me"

        // From another app: replace the target.
        environment.front = notes
        controller.requestFromHotkey()
        XCTAssertTrue(visible === panel)
        XCTAssertEqual(panel.draft, "keep me")
        XCTAssertTrue(controller.previous === notes)

        // From Tally while the panel is key: keep the target.
        environment.front = nil
        controller.requestFromHotkey()
        XCTAssertTrue(controller.previous === notes)

        // From Tally while the panel is not key (the list was clicked): list.
        panel.isKey = false
        controller.requestFromHotkey()
        XCTAssertNil(controller.previous)

        // Local always replaces with the list.
        environment.front = finder
        controller.requestFromHotkey()
        XCTAssertTrue(controller.previous === finder)
        controller.requestLocal()
        XCTAssertNil(controller.previous)
        XCTAssertEqual(panel.presented.count, 6)
    }

    func testReturnFilesAndClosesOnlyOnSuccess() {
        let finder = FakeTarget("Finder")
        environment.front = finder
        controller.requestFromHotkey()
        let panel = visible!

        panel.draft = "   "
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertTrue(controller.isVisible, "blank ↵ keeps the panel")
        XCTAssertNil(panel.notice)

        panel.draft = "にほん"
        panel.isComposing = true
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertTrue(controller.isVisible)
        XCTAssertTrue(backend.captured.isEmpty, "composing text never files")
        panel.isComposing = false

        backend.refuseNext = "the disk is full"
        panel.draft = " buy milk "
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertTrue(controller.isVisible)
        XCTAssertEqual(panel.notice, "the disk is full")
        XCTAssertEqual(panel.draft, " buy milk ", "a refusal keeps the exact draft")

        panel.press(CaptureKey(name: .returnKey))
        XCTAssertFalse(controller.isVisible)
        XCTAssertEqual(backend.captured, [" buy milk "])
        XCTAssertEqual(finder.activations, 1)
        XCTAssertNil(panel.notice, "a reopened panel has no notice")
    }

    func testFilingShowsAddedToInboxForABeatThenCloses() {
        var finishes: [@MainActor () -> Void] = []
        controller = CaptureController(backend: backend, environment: environment, schedule: { $0() },
                                       afterConfirmation: { finishes.append($0) })
        controller.requestFromHotkey()
        let panel = visible!
        panel.draft = "buy milk"
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertEqual(panel.info, "Added to Inbox")
        XCTAssertTrue(controller.isVisible, "the panel stays for the beat")
        XCTAssertEqual(backend.captured, ["buy milk"])
        // ↵ again must not file the same draft twice.
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertEqual(backend.captured, ["buy milk"])
        finishes.forEach { $0() }
        XCTAssertFalse(controller.isVisible)
        XCTAssertNil(panel.info, "the panel resets for the next capture")
    }

    func testEscDuringTheBeatClosesAtOnceAndTheLateTimerChangesNothing() {
        var finishes: [@MainActor () -> Void] = []
        controller = CaptureController(backend: backend, environment: environment, schedule: { $0() },
                                       afterConfirmation: { finishes.append($0) })
        controller.requestFromHotkey()
        let panel = visible!
        panel.draft = "one"
        panel.press(CaptureKey(name: .returnKey))
        panel.press(CaptureKey(name: .escape))
        XCTAssertFalse(controller.isVisible)
        controller.requestFromHotkey()
        XCTAssertTrue(controller.isVisible)
        finishes.forEach { $0() }
        XCTAssertTrue(controller.isVisible, "the stale timer must not close the reopened panel")
    }

    func testFilingClearsTheFieldAtOnceSoTheBeatShowsAnEmptyField() {
        var finishes: [@MainActor () -> Void] = []
        controller = CaptureController(backend: backend, environment: environment, schedule: { $0() },
                                       afterConfirmation: { finishes.append($0) })
        controller.requestFromHotkey()
        let panel = visible!
        panel.draft = "buy milk"
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertEqual(panel.draft, "")
        XCTAssertEqual(panel.info, "Added to Inbox")
    }

    func testTypingDuringTheBeatKeepsThePanelOpenWithTheText() {
        var finishes: [@MainActor () -> Void] = []
        controller = CaptureController(backend: backend, environment: environment, schedule: { $0() },
                                       afterConfirmation: { finishes.append($0) })
        controller.requestFromHotkey()
        let panel = visible!
        panel.draft = "one"
        panel.press(CaptureKey(name: .returnKey))
        panel.draft = "two"  // typed straight into the field during the beat
        finishes.forEach { $0() }
        XCTAssertTrue(controller.isVisible, "the timer must not close a panel holding new text")
        XCTAssertEqual(panel.draft, "two")
        XCTAssertNil(panel.info, "the confirmation ends once the user types")
        // ↵ now files the new text.
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertEqual(backend.captured, ["one", "two"])
    }

    func testReturnAfterTypingDuringTheBeatFilesTheNewText() {
        var finishes: [@MainActor () -> Void] = []
        controller = CaptureController(backend: backend, environment: environment, schedule: { $0() },
                                       afterConfirmation: { finishes.append($0) })
        controller.requestFromHotkey()
        let panel = visible!
        panel.draft = "one"
        panel.press(CaptureKey(name: .returnKey))
        panel.draft = "two"
        panel.press(CaptureKey(name: .returnKey))
        XCTAssertEqual(backend.captured, ["one", "two"])
    }

    func testHotkeyDuringTheBeatReopensAndTheTimerDoesNotCloseIt() {
        var finishes: [@MainActor () -> Void] = []
        controller = CaptureController(backend: backend, environment: environment, schedule: { $0() },
                                       afterConfirmation: { finishes.append($0) })
        controller.requestFromHotkey()
        let panel = visible!
        panel.draft = "one"
        panel.press(CaptureKey(name: .returnKey))
        controller.requestFromHotkey()
        XCTAssertNil(panel.info, "a reopened panel drops the confirmation")
        finishes.forEach { $0() }
        XCTAssertTrue(controller.isVisible, "the pending timer must not close the reopened panel")
    }

    func testRepeatedReturnDoesNotFile() {
        controller.requestFromHotkey()
        visible!.draft = "x"
        XCTAssertTrue(visible!.press(CaptureKey(name: .returnKey, isRepeat: true)))
        XCTAssertTrue(controller.isVisible)
        XCTAssertTrue(backend.captured.isEmpty)
    }

    /// `capture_overlay_exposes_undo_and_redo_and_forwards_them`.
    func testOverlayForwardsUndoAndRedoOnlyWithAnEmptyDraft() {
        try? backend.capture("inbox task")
        controller.requestFromHotkey()
        let panel = visible!
        XCTAssertTrue(controller.undoKeysAvailable)

        // A non-empty draft owns the undo keys.
        panel.draft = "draft"
        XCTAssertFalse(controller.undoKeysAvailable)
        XCTAssertFalse(panel.press(CaptureKey(name: .character("z"), command: true)))
        controller.undo()
        XCTAssertEqual(backend.captured, ["inbox task"], "undo must not fire while the overlay has text")
        XCTAssertTrue(backend.shortcutCalls.isEmpty)

        // Clearing the draft hands the action back to Tally.
        panel.draft = ""
        XCTAssertTrue(panel.press(CaptureKey(name: .character("z"), command: true)))
        XCTAssertTrue(backend.captured.isEmpty)
        XCTAssertEqual(backend.lastNotice, "Undid: capture task")
        XCTAssertTrue(controller.isVisible, "undo leaves the overlay open")

        XCTAssertTrue(panel.press(CaptureKey(name: .character("Z"), command: true, shift: true)))
        XCTAssertEqual(backend.captured, ["inbox task"])

        // Auto-repeat is passed through; the Rust side ignores it.
        XCTAssertTrue(panel.press(CaptureKey(name: .character("z"), command: true, isRepeat: true)))
        XCTAssertEqual(backend.shortcutCalls.last?.0, "undo")
        XCTAssertEqual(backend.shortcutCalls.last?.1, true)
        XCTAssertEqual(backend.captured, ["inbox task"])
    }

    func testLateCloseCannotForgetANewerPanel() {
        controller.requestFromHotkey()
        let first = visible!
        first.press(CaptureKey(name: .escape))
        controller.requestFromHotkey()
        XCTAssertTrue(visible === first, "the reset panel is reused")
        // A stale close from a panel that is not current is ignored.
        let stray = FakeSurface(onKey: { _, _ in false })
        controller.finish(stray)
        XCTAssertTrue(controller.isVisible)
        XCTAssertEqual(stray.dismissed, 0)
    }

    func testRefusedFocusReturnIsLogged() {
        let gone = FakeTarget("Gone")
        gone.isTerminated = true
        environment.front = gone
        controller.requestFromHotkey()
        controller.cancel()
        XCTAssertEqual(environment.lines, ["tally: could not return focus to the previous application"])
        XCTAssertEqual(environment.listReturns, 0)
    }

    func testUnparsableHotkeyLeavesLocalCaptureWorking() {
        controller.registerHotkey("hyper+space")
        XCTAssertEqual(controller.hotkeyStatus, .unavailable("unknown hotkey name: hyper"))
        controller.requestLocal()
        XCTAssertTrue(controller.isVisible)
    }

    func testAPressConfirmsTheHotkey() throws {
        let spec = try HotkeySpec.parse("ctrl+alt+cmd+space")
        controller.registerHotkey(nil)
        XCTAssertEqual(controller.hotkeyStatus, .none)
        // Registration itself needs a running event loop; simulate its result.
        controller.setHotkeyStatusForTesting(.registered(spec))
        controller.requestFromHotkey()
        XCTAssertEqual(controller.hotkeyStatus, .registered(spec), "an in-process trigger proves nothing")
        controller.carbonHotkeyPressed(eventTime: 0)
        XCTAssertEqual(controller.hotkeyStatus, .confirmed(spec))
    }
}
