//! Interface language: detection, a fallback-to-English catalog, plurals and dates.

use std::fmt::Display;
use std::sync::OnceLock;

/// The interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lang {
    /// English, the source language of every string.
    En,
    /// Brazilian Portuguese.
    PtBr,
}

static LANG: OnceLock<Lang> = OnceLock::new();

/// Maps a BCP-47 tag to a language: "pt" or "pt-*" (any case) selects `PtBr`, anything else `En`.
pub(crate) fn lang_for(tag: Option<&str>) -> Lang {
    let Some(tag) = tag else { return Lang::En };
    let primary = tag.split(['-', '_']).next().unwrap_or_default();
    if primary.eq_ignore_ascii_case("pt") {
        Lang::PtBr
    } else {
        Lang::En
    }
}

/// Sets the process language once; later calls are ignored.
#[allow(
    clippy::needless_pass_by_value,
    reason = "callers hand over the platform's owned tag; the signature is the task's interface"
)]
pub(crate) fn init(tag: Option<String>) {
    let _ = LANG.set(lang_for(tag.as_deref()));
}

/// The process language (`En` until `init`).
pub(crate) fn lang() -> Lang {
    LANG.get().copied().unwrap_or(Lang::En)
}

/// Translates a fixed English string.
pub(crate) fn t(en: &'static str) -> &'static str {
    t_in(lang(), en)
}

/// Translates `template` then fills each `{}` in order with `args`.
pub(crate) fn tf(template: &'static str, args: &[&dyn Display]) -> String {
    fill(t(template), args)
}

/// Picks the singular or plural English form, translated, and fills `{}` with `count`.
pub(crate) fn tn(count: u64, one: &'static str, other: &'static str) -> String {
    tn_in(lang(), count, one, other)
}

/// Same as `t` but for an explicit language.
pub(crate) fn t_in(lang: Lang, en: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::PtBr => PT_BR
            .binary_search_by_key(&en, |&(key, _)| key)
            .ok()
            .and_then(|index| PT_BR.get(index))
            .map_or(en, |&(_, pt)| pt),
    }
}

/// Same as `tn` but for an explicit language.
pub(crate) fn tn_in(lang: Lang, count: u64, one: &'static str, other: &'static str) -> String {
    let singular = match lang {
        Lang::En => count == 1,
        Lang::PtBr => count <= 1,
    };
    fill(t_in(lang, if singular { one } else { other }), &[&count])
}

/// Replaces each `{}` in order with the matching argument; extra placeholders stay as written.
fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut args = args.iter();
    let mut rest = template;
    while let Some(at) = rest.find("{}") {
        out.push_str(rest.get(..at).unwrap_or_default());
        match args.next() {
            Some(arg) => out.push_str(&arg.to_string()),
            None => out.push_str("{}"),
        }
        rest = rest.get(at + 2..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

const EN_WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const PT_WEEKDAYS: [&str; 7] = [
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
    "domingo",
];
const EN_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const PT_MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];
const EN_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const PT_MONTHS_SHORT: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];

fn name(names: &'static [&'static str], index: usize) -> &'static str {
    names.get(index).copied().unwrap_or_default()
}

fn month_index(date: jiff::civil::Date) -> usize {
    usize::try_from(date.month() - 1).unwrap_or_default()
}

/// "3 Dec" / "3 dez".
pub(crate) fn short_date(lang: Lang, date: jiff::civil::Date) -> String {
    let months = match lang {
        Lang::En => &EN_MONTHS_SHORT,
        Lang::PtBr => &PT_MONTHS_SHORT,
    };
    format!("{} {}", date.day(), name(months, month_index(date)))
}

/// "Tuesday, 3 December" / "terça-feira, 3 de dezembro".
pub(crate) fn long_date(lang: Lang, date: jiff::civil::Date) -> String {
    let weekday = usize::try_from(date.weekday().to_monday_zero_offset()).unwrap_or_default();
    let (weekdays, months, joiner) = match lang {
        Lang::En => (&EN_WEEKDAYS, &EN_MONTHS, " "),
        Lang::PtBr => (&PT_WEEKDAYS, &PT_MONTHS, " de "),
    };
    format!(
        "{}, {}{joiner}{}",
        name(weekdays, weekday),
        date.day(),
        name(months, month_index(date))
    )
}

/// The pt-BR table: (English, Portuguese) pairs.
///
/// Keep it sorted by English key in plain byte order of `&str` (so `{` sorts after letters),
/// with no duplicate keys: `t_in` binary-searches it and a test enforces this.
pub(crate) static PT_BR: &[(&str, &str)] = &[("{} task", "{} tarefa"), ("{} tasks", "{} tarefas")];

#[cfg(test)]
mod tests {
    use super::{Lang, PT_BR, lang_for, long_date, short_date, t_in, tn_in};
    use jiff::civil::date;
    use std::collections::BTreeSet;
    use std::path::Path;

    #[test]
    fn portuguese_tags_select_pt_br() {
        for tag in ["pt-BR", "pt", "PT-pt"] {
            assert_eq!(lang_for(Some(tag)), Lang::PtBr, "{tag}");
        }
        for tag in [Some("en-US"), Some("es"), None] {
            assert_eq!(lang_for(tag), Lang::En, "{tag:?}");
        }
    }

    #[test]
    fn untranslated_text_falls_back_to_english() {
        assert_eq!(t_in(Lang::PtBr, "zz-not-in-table"), "zz-not-in-table");
        for (key, _) in PT_BR {
            assert_eq!(t_in(Lang::En, key), *key);
        }
    }

    #[test]
    fn plurals_follow_each_language() {
        let en = |n| tn_in(Lang::En, n, "{} task", "{} tasks");
        assert_eq!(
            [en(0), en(1), en(2)],
            ["0 tasks", "1 task", "2 tasks"].map(String::from)
        );
        let pt = |n| tn_in(Lang::PtBr, n, "{} task", "{} tasks");
        assert_eq!(
            [pt(0), pt(1), pt(2)],
            ["0 tarefa", "1 tarefa", "2 tarefas"].map(String::from)
        );
    }

    #[test]
    fn dates_use_the_language() {
        assert_eq!(short_date(Lang::En, date(2026, 12, 3)), "3 Dec");
        assert_eq!(short_date(Lang::PtBr, date(2026, 12, 3)), "3 dez");
        assert_eq!(
            long_date(Lang::En, date(2026, 12, 1)),
            "Tuesday, 1 December"
        );
        assert_eq!(
            long_date(Lang::PtBr, date(2026, 12, 1)),
            "terça-feira, 1 de dezembro"
        );
        assert_eq!(
            long_date(Lang::PtBr, date(2026, 12, 5)),
            "sábado, 5 de dezembro"
        );
        assert_eq!(short_date(Lang::PtBr, date(2027, 1, 1)), "1 jan");
    }

    /// Reads one string literal at the start of `text` (after whitespace); returns it and the rest.
    fn literal(text: &str) -> Option<(String, &str)> {
        let rest = text.trim_start().strip_prefix('"')?;
        let mut out = String::new();
        let mut chars = rest.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => return Some((out, &rest[at + 1..])),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    other => out.push(other),
                },
                other => out.push(other),
            }
        }
        None
    }

    /// Literal arguments of calls to the identifier `name` in `source`.
    fn calls(source: &str, name: &str, skip: usize, literals: usize) -> Vec<String> {
        let mut found = Vec::new();
        let pattern = format!("{name}(");
        for (at, _) in source.match_indices(&pattern) {
            let before = source[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let mut rest = &source[at + pattern.len()..];
            for _ in 0..skip {
                let Some((_, after)) = rest.split_once(',') else {
                    break;
                };
                rest = after;
            }
            for index in 0..literals {
                if index > 0 {
                    let Some(after) = rest.trim_start().strip_prefix(',') else {
                        break;
                    };
                    rest = after;
                }
                let Some((text, after)) = literal(rest) else {
                    break;
                };
                found.push(text);
                rest = after;
            }
        }
        found
    }

    fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn catalog_matches_the_source() {
        let mut files = Vec::new();
        rust_files(
            Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
            &mut files,
        );
        let mut used = BTreeSet::new();
        let mut needed = BTreeSet::new();
        for path in files {
            let source = std::fs::read_to_string(&path).unwrap();
            let is_self = path.ends_with("i18n.rs");
            let (code, tests) = if is_self {
                source.split_once("#[cfg(test)]").unwrap()
            } else {
                (source.as_str(), "")
            };
            for (name, literals) in [("t", 1), ("tf", 1), ("tn", 2)] {
                let found = calls(code, name, 0, literals);
                needed.extend(found.iter().cloned());
                used.extend(found);
            }
            // The real call sites of the plural entries arrive in later tasks; until then
            // this file's own tests are allowed to keep entries in use (usage only).
            for (name, skip, literals) in [("t_in", 1, 1), ("tn_in", 2, 2)] {
                used.extend(calls(tests, name, skip, literals));
            }
        }
        let keys: Vec<&str> = PT_BR.iter().map(|&(key, _)| key).collect();
        assert!(
            keys.windows(2).all(|pair| pair[0] < pair[1]),
            "PT_BR must be sorted by English key (byte order) with no duplicates"
        );
        for text in &needed {
            assert!(
                keys.contains(&text.as_str()),
                "missing from PT_BR: {text:?}"
            );
        }
        for key in keys {
            assert!(used.contains(key), "unused PT_BR key: {key:?}");
        }
        for (en, pt) in PT_BR {
            assert_eq!(
                en.matches("{}").count(),
                pt.matches("{}").count(),
                "placeholder mismatch: {en:?}"
            );
        }
    }
}
