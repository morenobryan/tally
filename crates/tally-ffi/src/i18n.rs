//! Translation for the Swift side, backed by `tally_viewmodel::i18n`, so the
//! Rust pt-BR catalog stays the single source of translations.

use tally_viewmodel::i18n::{Lang, lang, t_in, tn_in};

/// Sets the interface language from a BCP-47 tag (Swift passes
/// `Locale.preferredLanguages.first`). Call once, before opening a session;
/// later calls are ignored. `None` or an unknown tag means English.
#[uniffi::export]
pub fn init_i18n(language_tag: Option<String>) {
    tally_viewmodel::i18n::init(language_tag);
}

/// The interface language: `"en"` or `"pt-BR"`.
#[uniffi::export]
pub fn interface_language() -> String {
    match lang() {
        Lang::En => "en",
        Lang::PtBr => "pt-BR",
    }
    .to_owned()
}

/// Translates one English UI string; unknown strings come back unchanged.
/// Backs Swift's `Localization.translator`.
// `UniFFI` passes strings by value.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn translate(english: String) -> String {
    t_in(lang(), &english).to_owned()
}

/// Picks the singular or plural English form for `count`, translates it and
/// fills `{}` with the count (pt-BR treats 0 as singular). Backs Swift's
/// `Localization.pluralizer`. A negative count is treated as 0.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn plural(count: i64, one: String, other: String) -> String {
    tn_in(lang(), u64::try_from(count).unwrap_or(0), &one, &other)
}

/// The short weekday name in the interface language ("Mon" / "seg"), for a
/// weekday counted from Monday = 0. Values past 6 wrap.
#[uniffi::export]
pub fn weekday_short(monday_offset: u8) -> String {
    let weekday = jiff::civil::Weekday::from_monday_zero_offset(
        i8::try_from(monday_offset % 7).unwrap_or_default(),
    )
    .unwrap_or(jiff::civil::Weekday::Monday);
    tally_viewmodel::i18n::weekday_short(lang(), weekday).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_passes_through_and_plurals_fill_the_count() {
        // The process language is English unless a test initialises it, and
        // no test in this crate does.
        assert_eq!(translate("Inbox".to_owned()), "Inbox");
        assert_eq!(
            translate("not in the catalog".to_owned()),
            "not in the catalog"
        );
        assert_eq!(plural(1, "{} task".into(), "{} tasks".into()), "1 task");
        assert_eq!(plural(0, "{} task".into(), "{} tasks".into()), "0 tasks");
        assert_eq!(plural(-3, "{} task".into(), "{} tasks".into()), "0 tasks");
        assert_eq!(weekday_short(0), "Mon");
        assert_eq!(weekday_short(6), "Sun");
        assert_eq!(weekday_short(7), "Mon");
        assert_eq!(interface_language(), "en");
    }
}
