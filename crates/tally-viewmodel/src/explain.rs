//! Planner explanations, localised for display (shared by Day and Focus).

use crate::i18n::{Lang, lang, t, tn};

/// Localizes planner-generated explanations without changing the underlying data.
pub fn planning_explanation(text: &str) -> String {
    text.split(" · ")
        .map(|part| {
            let fixed = match part {
                // A hard deadline reads "hard due"; the row's `hard_deadline` adds the flag.
                "deadline overdue" => Some(t("hard due date passed")),
                "deadline today" => Some(t("hard due today")),
                "due today" => Some(t("due today")),
                "due date passed" => Some(t("due date passed")),
                "project focus" => Some(t("project focus")),
                "snoozed less than a day ago" => Some(t("snoozed less than a day ago")),
                "snoozed over a day ago" => Some(t("snoozed over a day ago")),
                _ => None,
            };
            if let Some(value) = fixed {
                return value.to_owned();
            }
            for prefix in [
                "deadline in ",
                "due in ",
                "project idle for ",
                "active for ",
            ] {
                if let Some(n) = part
                    .strip_prefix(prefix)
                    .and_then(|s| s.strip_suffix(" days").or_else(|| s.strip_suffix(" day")))
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    // The planner's English text, except that a hard deadline says "hard due".
                    return if lang() == Lang::En {
                        part.replacen("deadline in ", "hard due in ", 1)
                    } else {
                        match prefix {
                            "deadline in " => {
                                tn(n, "{} day until hard due", "{} days until hard due")
                            }
                            "due in " => tn(n, "{} day until due", "{} days until due"),
                            "project idle for " => {
                                tn(n, "{} day project idle", "{} days project idle")
                            }
                            _ => tn(n, "{} day active", "{} days active"),
                        }
                    };
                }
            }
            part.to_owned()
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, t_in};

    #[test]
    fn day_reason_uses_due_not_deadline() {
        assert_eq!(
            planning_explanation("deadline overdue"),
            "hard due date passed"
        );
        assert_eq!(planning_explanation("deadline today"), "hard due today");
        assert_eq!(
            planning_explanation("deadline in 3 days · project focus"),
            "hard due in 3 days · project focus"
        );
        assert_eq!(
            planning_explanation("deadline in 1 day"),
            "hard due in 1 day"
        );
        assert_eq!(planning_explanation("due today"), "due today");
        for text in ["deadline overdue", "deadline today", "deadline in 2 days"] {
            assert!(
                !planning_explanation(text).contains("deadline"),
                "{text} still says deadline"
            );
        }
        assert_eq!(t_in(Lang::PtBr, "hard due today"), "vencimento fixo hoje");
        assert_eq!(
            t_in(Lang::PtBr, "hard due date passed"),
            "vencimento fixo já passou"
        );
    }
}
