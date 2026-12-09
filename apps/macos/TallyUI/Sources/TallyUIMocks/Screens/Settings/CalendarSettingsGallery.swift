// Gallery entry for the Calendar settings pane, on `MockCalendarSettingsBackend`.
//
//   TALLY_GALLERY=calendar-settings swift run TallyGallery
//   TALLY_CALENDAR_SETTINGS=granted|notDetermined|denied   (default: granted, with a New calendar)
//   TALLY_GALLERY_APPEARANCE=dark shows any of them in dark.

@testable import TallyUI
import SwiftUI

enum CalendarSettingsGallery {
    @MainActor
    static func make() -> AnyView {
        let access: CalendarAccess
        switch ProcessInfo.processInfo.environment["TALLY_CALENDAR_SETTINGS"] {
        case "notDetermined": access = .notDetermined
        case "denied": access = .denied
        default: access = .granted
        }
        return AnyView(CalendarSettingsView(backend: MockCalendarSettingsBackend.sample(access: access)).frame(width: 520, height: 560))
    }
}
