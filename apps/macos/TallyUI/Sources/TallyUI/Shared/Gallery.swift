// The gallery's screen registry. Owned by the lead; each screen agent fills in
// its own `<Name>Gallery.make()` in Screens/<Name>/.

import SwiftUI

public enum Gallery {
    @MainActor
    public static func view(named name: String) -> AnyView {
        switch name {
        case "list": ListGallery.make()
        case "details": DetailsGallery.make()
        case "management": ManagementGallery.make()
        case "triage": TriageGallery.make()
        case "waiting": WaitingGallery.make()
        case "day": DayGallery.make()
        case "calendar": CalendarGallery.make()
        case "focus": FocusGallery.make()
        case "overview": OverviewGallery.make()
        case "capture": CaptureGallery.make()
        default: ShellGallery.make()
        }
    }
}
