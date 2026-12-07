// TallyUI's QuickDateService over the bridge: the same parser and wording
// Details uses (`i18n::parse_date`, `relative_date`, `format_month_year`), so
// the quick date picker reads "fri" or "dec 18" exactly like the editor.

import Foundation
import TallyFFI
import TallyUI

@MainActor
final class QuickDateAdapter: QuickDateService {
    private let core: TallyCore

    init(core: TallyCore) {
        self.core = core
    }

    var today: DetailsDate { DetailsDate(detailsISO: core.session.detailsToday()) ?? .today() }

    func parseDate(_ input: String, today: DetailsDate) -> DetailsDate? {
        detailsParseDate(input: input, today: today.description).flatMap(DetailsDate.init(detailsISO:))
    }

    func formatDate(_ date: DetailsDate) -> String { detailsFormatDate(date: date.description) }

    func relativeDate(_ date: DetailsDate, today: DetailsDate) -> String {
        detailsRelativeDate(date: date.description, today: today.description)
    }

    func formatMonthYear(_ date: DetailsDate) -> String { detailsFormatMonthYear(date: date.description) }
}
