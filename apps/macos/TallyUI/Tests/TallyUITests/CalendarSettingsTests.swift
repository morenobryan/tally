import XCTest
@testable import TallyUI

/// The Calendar settings pane: which of its three states shows, that toggles
/// reach the backend by calendar id, and the "New" tag's life.
@MainActor
final class CalendarSettingsTests: XCTestCase {
    private func model(_ access: CalendarAccess) -> (CalendarSettingsModel, MockCalendarSettingsBackend) {
        let backend = MockCalendarSettingsBackend.sample(access: access)
        return (CalendarSettingsModel(backend: backend), backend)
    }

    func testDeniedShowsTheSystemSettingsButtonOnly() {
        let (model, backend) = model(.denied)
        XCTAssertEqual(model.state, .denied)
        XCTAssertEqual(model.groups, [])
        model.openPrivacySettings()
        XCTAssertEqual(backend.privacyOpened, 1)
        XCTAssertEqual(model.labels.deniedButton, "Open System Settings")
    }

    func testNotDeterminedShowsTheAllowButton() {
        let (model, _) = model(.notDetermined)
        XCTAssertEqual(model.state, .notDetermined)
        XCTAssertEqual(model.groups, [])
        XCTAssertEqual(model.labels.requestButton, "Allow calendar access…")
    }

    func testGrantedListsGroupsInSnapshotOrder() {
        let (model, _) = model(.granted)
        XCTAssertEqual(model.state, .granted)
        XCTAssertEqual(model.groups.map(\.account), ["Google · work account", "iCloud"])
        XCTAssertEqual(model.groups[1].calendars.map(\.title), ["Personal", "Family", "Gym"])
    }

    func testRequestingAccessLoadsTheListOnceGranted() async {
        let (model, backend) = model(.notDetermined)
        backend.accessAfterRequest = .granted
        await model.requestAccess()
        XCTAssertEqual(model.state, .granted)
        XCTAssertFalse(model.groups.isEmpty)
    }

    func testRequestingAccessThatIsRefusedShowsTheDeniedState() async {
        let (model, backend) = model(.notDetermined)
        backend.accessAfterRequest = .denied
        await model.requestAccess()
        XCTAssertEqual(model.state, .denied)
    }

    func testToggleCallsBackendWithCalendarId() {
        let (model, backend) = model(.granted)
        model.setEnabled("family", true)
        XCTAssertEqual(backend.enabledCalls, [.init(id: "family", on: true)])
        XCTAssertEqual(model.groups[1].calendars[1].on, true)
    }

    func testTheTwoSwitchesReachTheBackend() {
        let (model, backend) = model(.granted)
        model.setShowAllDay(false)
        model.setShowDeclined(true)
        XCTAssertEqual(backend.allDayCalls, [false])
        XCTAssertEqual(backend.declinedCalls, [true])
        XCTAssertFalse(model.showAllDay)
        XCTAssertTrue(model.showDeclined)
    }

    func testNewTagShowsOnlyForNewCalendars() {
        let (model, _) = model(.granted)
        XCTAssertTrue(model.isNew("gym"))
        XCTAssertFalse(model.isNew("family"))
    }

    func testNewTagSurvivesAToggle() {
        let (model, backend) = model(.granted)
        model.setEnabled("gym", true)
        // The core reports `new = false` once the load is past; the window keeps the tag.
        XCTAssertEqual(backend.lastSnapshot.groups[1].calendars[2].new, false)
        XCTAssertTrue(model.isNew("gym"))
        model.setShowAllDay(false)
        XCTAssertTrue(model.isNew("gym"))
        XCTAssertFalse(model.isNew("family"))
    }
}
