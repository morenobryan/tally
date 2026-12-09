// The repeat element on Focus and Waiting rows: the Tabler repeat icon and
// the rule's label, drawn only for a task with a rule.

import AppKit
import SwiftUI
import XCTest
@testable import TallyUI
@testable import TallyUIMocks

@MainActor
final class RepeatTagTests: XCTestCase {
    private func size(_ view: some View) -> NSSize {
        let host = NSHostingView(rootView: view)
        host.layoutSubtreeIfNeeded()
        return host.fittingSize
    }

    func testTheTagDrawsTheIconAndRuleAndNothingWithoutARule() {
        XCTAssertGreaterThan(size(RepeatTag(label: "every 3 days")).width, RepeatTag.iconSize)
        XCTAssertEqual(size(RepeatTag(label: "")), .zero, "no rule, no element")
        XCTAssertEqual(RepeatTag.iconSize, 12)
        XCTAssertNotNil(TablerIcons.image(TaskRowCell.repeatIcon))
    }

    func testFocusRowsCarryTheRuleAndShowTheTagOnlyWithOne() {
        let water = FocusItem(taskId: "a", title: "Water the plants", repeatLabel: "every 3 days")
        let taxes = FocusItem(taskId: "b", title: "File the taxes")
        XCTAssertEqual(taxes.repeatLabel, "")
        XCTAssertTrue(FocusNextPanel.showsRepeat(water))
        XCTAssertFalse(FocusNextPanel.showsRepeat(taxes))
        let with = size(FocusNextPanel(next: [water], selected: nil).frame(width: 500))
        let without = size(FocusNextPanel(next: [taxes], selected: nil).frame(width: 500))
        XCTAssertGreaterThan(with.height, 0)
        XCTAssertGreaterThan(without.height, 0)
    }

    func testTheFocusMockPassesTheRuleThrough() {
        let backend = MockFocusBackend.sample()
        backend.show(project: "P1")
        let items = backend.snapshot.next + backend.snapshot.sections.flatMap(\.tasks)
        XCTAssertTrue(items.contains { $0.repeatLabel == "every mon" }, "the sample has a repeating task")
        XCTAssertTrue(items.contains { $0.repeatLabel.isEmpty })
    }

    func testWaitingRowsCarryTheRuleAndShowTheTagOnlyWithOne() {
        let water = WaitingRowModel(id: "a", title: "Water the plants", person: "Sam", daysWaiting: 1,
                                    chase: .none, due: false, repeatLabel: "every 3 days")
        let taxes = WaitingRowModel(id: "b", title: "File the taxes", person: "Sam", daysWaiting: 1,
                                    chase: .none, due: false)
        XCTAssertEqual(taxes.repeatLabel, "")
        XCTAssertTrue(WaitingRowView.showsRepeat(water))
        XCTAssertFalse(WaitingRowView.showsRepeat(taxes))
        XCTAssertGreaterThan(size(WaitingRowView(row: water, selected: false).frame(width: 800)).height, 0)
    }

    func testTheWaitingMockPassesTheRuleThrough() {
        let rows = MockWaitingBackend.sample().refresh().rows
        XCTAssertTrue(rows.contains { $0.repeatLabel == "every 2 weeks" })
        XCTAssertTrue(rows.contains { $0.repeatLabel.isEmpty })
    }
}
