// Routes TallyUI's L / LF / LN through the Rust catalog
// (tally-viewmodel's PT_BR), so translations have one source.

import Foundation
import TallyFFI
import TallyUI

enum RustLocalization {
    /// Sets the interface language from the system's preferred languages and
    /// installs the Rust-backed translator and pluralizer. Call once, before
    /// opening the session (startup errors are localized too).
    static func install() {
        initI18n(languageTag: Locale.preferredLanguages.first)
        Localization.translator = { english in translate(english: english) }
        Localization.pluralizer = { count, one, other in
            plural(count: Int64(count), one: one, other: other)
        }
        let tag = interfaceLanguage()
        Localization.languageTag = { tag }
    }
}
