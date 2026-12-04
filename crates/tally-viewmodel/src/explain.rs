//! Planner explanations, localised for display (shared by Day and Focus).

use crate::i18n::{Lang, lang, t, tn};

/// Localizes planner-generated explanations without changing the underlying data.
pub fn planning_explanation(text: &str) -> String {
    text.split(" · ")
        .map(|part| {
            let fixed = match part {
                "deadline overdue" => Some(t("deadline overdue")),
                "deadline today" => Some(t("deadline today")),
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
                    // Preserve the planner's exact English text.
                    return if lang() == Lang::En {
                        part.to_owned()
                    } else {
                        match prefix {
                            "deadline in " => {
                                tn(n, "{} day until deadline", "{} days until deadline")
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
