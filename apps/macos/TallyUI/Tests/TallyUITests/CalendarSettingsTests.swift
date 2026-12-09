import XCTest
@testable import TallyUI
@testable import TallyUIMocks

/// The Calendar settings pane: which of its three states shows, that toggles
/// reach the backend by calendar id, and the "New" tag's life.
@MainActor
final class CalendarSettingsTests: XCTestCase {
    private func model(_ access: CalendarAccess) -> (CalendarSettingsModel, MockCalendarSettingsBackend) {
        let backend = MockCalendarSettingsBackend.sample(access: access)
        let model = CalendarSettingsModel(backend: backend)
        model.appear()
        return (model, backend)
    }

    func testDeniedShowsTheSystemSettingsButtonOnly() {
        let (model, backend) = model(.denied)
        XCTAssertEqual(model.state, .denied)
        XCTAssertEqual(model.groups, [])
        model.openPrivacySettings()
        XCTAssertEqual(backend.privacyOpened, 1)
        XCTAssertEqual(model.labels?.deniedButton, "Open System Settings")
    }

    func testNotDeterminedShowsTheAllowButton() {
        let (model, _) = model(.notDetermined)
        XCTAssertEqual(model.state, .notDetermined)
        XCTAssertEqual(model.groups, [])
        XCTAssertEqual(model.labels?.requestButton, "Allow calendar access…")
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

    func testConstructingNeverLoadsAndEachAppearanceLoadsOnce() {
        let backend = MockCalendarSettingsBackend.sample(access: .granted)
        for _ in 0..<5 {
            _ = CalendarSettingsView(backend: backend)
            _ = CalendarSettingsModel(backend: backend)
        }
        XCTAssertEqual(backend.loadCount, 0)
        let model = CalendarSettingsModel(backend: backend)
        model.appear()
        model.appear()
        XCTAssertEqual(backend.loadCount, 1)
        XCTAssertTrue(model.isNew("gym"), "throwaway constructions did not spend the New flags")
        // The Settings scene keeps the model across close and reopen.
        model.disappear()
        model.appear()
        model.appear()
        XCTAssertEqual(backend.loadCount, 2, "a reopened window reads the calendars again")
    }

    func testReopeningShowsOnlyTheSecondLoadsNewTags() {
        let backend = MockCalendarSettingsBackend.sample(access: .granted)
        let model = CalendarSettingsModel(backend: backend)
        model.appear()
        XCTAssertTrue(model.isNew("gym"))
        model.disappear()
        backend.add(CalendarSettingsRow(id: "chess", title: "Chess", color: "#336699", on: false, new: true), to: "iCloud")
        model.appear()
        XCTAssertFalse(model.isNew("gym"), "Gym was new in the last window, not this one")
        XCTAssertTrue(model.isNew("chess"))
        XCTAssertEqual(model.groups[1].calendars.map(\.id), ["personal", "family", "gym", "chess"])
    }

    func testGrantRaceKeepsNewTags() async {
        let backend = MockCalendarSettingsBackend.sample(access: .notDetermined)
        let model = CalendarSettingsModel(backend: backend)
        model.appear()
        // The prompt's grant reaches the app's activation before `requestAccess` resumes.
        backend.access = .granted
        model.refreshAccess()
        await model.requestAccess()
        XCTAssertEqual(model.state, .granted)
        XCTAssertTrue(model.isNew("gym"))
        XCTAssertFalse(model.isNew("family"))
    }

    func testRefreshingAccessReloadsOnlyWhenAccessChanged() {
        let backend = MockCalendarSettingsBackend.sample(access: .denied)
        let model = CalendarSettingsModel(backend: backend)
        model.refreshAccess()
        XCTAssertEqual(backend.loadCount, 0, "nothing loads before the window appears")
        model.appear()
        model.refreshAccess()
        XCTAssertEqual(backend.loadCount, 1, "same access: no reload")

        // Granted in System Settings, then back to the app: the first real load.
        backend.access = .granted
        model.refreshAccess()
        XCTAssertEqual(backend.loadCount, 2)
        XCTAssertEqual(model.state, .granted)
        XCTAssertFalse(model.groups.isEmpty)
        XCTAssertTrue(model.isNew("gym"))

        model.refreshAccess()
        XCTAssertEqual(backend.loadCount, 2)
        XCTAssertTrue(model.isNew("gym"), "an unchanged reactivation keeps the New tags")
    }
}
