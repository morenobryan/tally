//! The user's preferred interface language.

use objc2_foundation::NSLocale;

/// The first entry of `NSLocale.preferredLanguages` (e.g. `"pt-BR"`), or `None`.
#[must_use]
pub fn preferred_language() -> Option<String> {
    NSLocale::preferredLanguages()
        .iter()
        .next()
        .map(|language| language.to_string())
}
