// The gallery's screen registry. Owned by the lead; each screen agent fills in
// its own `<Name>Gallery.make()` in Screens/<Name>/.

@testable import TallyUI
import SwiftUI

public enum Gallery {
    @MainActor
    public static func view(named name: String) -> AnyView {
        switch name {
        case "list": ListGallery.make()
        case "details": DetailsGallery.make()
        case "details-sheet": DetailsGallery.makeWithSheet()
        case "management": ManagementGallery.make()
        case "triage": TriageGallery.make()
        case "waiting": WaitingGallery.make()
        case "day": DayGallery.make()
        case "calendar-settings": CalendarSettingsGallery.make()
        case "focus": FocusGallery.make()
        case "capture": CaptureGallery.make()
        case "rings": RingsGallery.make()
        case "chrome": ChromeGallery.make()
        default: ShellGallery.make()
        }
    }
}
