//! The details modal's testable model: a draft of a task's editable fields and
//! the commands that save it (`Command::EditTask`, plus `Command::SetRecurrence`
//! when the repeat rule or its block changed).

use jiff::civil::Weekday;
use tally_core::{
    Command, DomainError, Flexibility, Kind, LocalDate, MAX_NOTES_GRAPHEMES, MAX_TITLE_GRAPHEMES,
    PreferredBlock, Priority, ProjectId, Recurrence, SectionId, Task, TaskId, TemplateBlock,
    parse_rule,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::i18n::{
    Lang, lang, localized_error, numeric_date, parse_date, rule_label, short_date, t, t_in, tf,
    tf_in, weekday_short,
};

/// A task's editable fields as the details modal holds them before Save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailsDraft {
    id: TaskId,
    pub original_due: Option<LocalDate>,
    pub original_deadline: Option<LocalDate>,
    pub title: String,
    pub notes: String,
    pub due: String,
    pub deadline: String,
    pub project: Option<ProjectId>,
    pub section: Option<SectionId>,
    pub priority: Priority,
    /// The Repeat field's text; empty means no rule.
    pub repeat: String,
    /// The task's rule when the modal opened; the field showing its label keeps it exactly.
    pub original_repeat: Option<Recurrence>,
    /// The picked preferred block, or `None` for "No block".
    pub repeat_block: Option<PreferredBlock>,
    original_repeat_block: Option<PreferredBlock>,
}

impl DetailsDraft {
    pub fn from_task(task: &Task) -> Self {
        Self {
            id: task.id,
            original_due: task.due_on,
            original_deadline: task.deadline_on,
            title: task.title.clone(),
            notes: task.notes.clone().unwrap_or_default(),
            due: format_date(task.due_on),
            deadline: format_date(task.deadline_on),
            project: task.project_id,
            section: task.section_id,
            priority: task.priority,
            repeat: format_rule(task.recurrence),
            original_repeat: task.recurrence,
            repeat_block: task.pref_block,
            original_repeat_block: task.pref_block,
        }
    }

    /// The task this draft edits.
    #[must_use]
    pub const fn id(&self) -> TaskId {
        self.id
    }

    /// Builds the commands that save this draft, in dispatch order, for one
    /// journal entry (`Controller::dispatch_group`).
    ///
    /// `[EditTask]` alone while the rule and block are unchanged;
    /// `[SetRecurrence(None), EditTask]` when the rule is cleared, so a cleared
    /// due date is no longer refused as a recurring task's; and
    /// `[EditTask, SetRecurrence]` when it is set or changed, so the new rule
    /// snaps the edited due date.
    ///
    /// # Errors
    ///
    /// Returns the localized notice to show when a field fails validation.
    pub fn commands(&self, today: LocalDate) -> Result<Vec<Command>, String> {
        let edit = self.command(today)?;
        let Command::EditTask { due_on, .. } = &edit else {
            return Ok(vec![edit]);
        };
        let rule = self.rule(due_on.unwrap_or(today))?;
        let block = rule.and(self.repeat_block);
        let original_block = self.original_repeat.and(self.original_repeat_block);
        if rule == self.original_repeat && block == original_block {
            return Ok(vec![edit]);
        }
        let set = Command::SetRecurrence {
            id: self.id,
            rule,
            block,
        };
        Ok(if rule.is_none() {
            vec![set, edit]
        } else {
            vec![edit, set]
        })
    }

    /// The Repeat field as a rule: the original while it still shows its label.
    fn rule(&self, default_date: LocalDate) -> Result<Option<Recurrence>, String> {
        let input = self.repeat.trim();
        if input.is_empty() {
            return Ok(None);
        }
        if self.original_repeat.is_some() && input == format_rule(self.original_repeat) {
            return Ok(self.original_repeat);
        }
        parse_repeat(input, default_date).map(Some)
    }

    /// Builds the `EditTask` command that saves this draft's plain fields.
    ///
    /// # Errors
    ///
    /// Returns the localized notice to show when a field fails validation.
    pub fn command(&self, today: LocalDate) -> Result<Command, String> {
        let (title, notes) = self.text()?;
        let due_on = parse_optional_date(&self.due, today, self.original_due)?;
        let deadline_on = parse_optional_date(&self.deadline, today, self.original_deadline)?;
        if due_on
            .zip(deadline_on)
            .is_some_and(|(due, deadline)| due > deadline)
        {
            return Err(t("The due date is after the hard due date.").to_owned());
        }
        Ok(Command::EditTask {
            id: self.id,
            title,
            notes,
            project: self.project,
            section: self.section,
            priority: self.priority,
            due_on,
            deadline_on,
        })
    }

    /// Dates compare as formatted strings because this takes no `today`, so a
    /// relative word such as "tomorrow" counts as a change; the core's no-op
    /// guard then keeps the save harmless.
    pub fn is_unchanged(&self, task: &Task) -> bool {
        let Ok((title, notes)) = self.text() else {
            return false;
        };
        title == task.title
            && notes == task.notes
            && self.original_due == task.due_on
            && self.original_deadline == task.deadline_on
            && self.due.trim() == format_date(task.due_on)
            && self.deadline.trim() == format_date(task.deadline_on)
            && self.project == task.project_id
            && self.section == task.section_id
            && self.priority == task.priority
            && self.original_repeat == task.recurrence
            && self.repeat.trim() == format_rule(task.recurrence)
            && self.repeat_block == task.pref_block
    }

    fn text(&self) -> Result<(String, Option<String>), String> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err(localized_error(&DomainError::EmptyTitle));
        }
        let graphemes = title.graphemes(true).count();
        if graphemes > MAX_TITLE_GRAPHEMES {
            return Err(localized_error(&DomainError::TitleTooLong {
                graphemes,
                max: MAX_TITLE_GRAPHEMES,
            }));
        }

        let notes = self.notes.trim();
        let notes = if notes.is_empty() {
            None
        } else {
            let graphemes = notes.graphemes(true).count();
            if graphemes > MAX_NOTES_GRAPHEMES {
                return Err(localized_error(&DomainError::NotesTooLong {
                    graphemes,
                    max: MAX_NOTES_GRAPHEMES,
                }));
            }
            Some(notes.to_owned())
        };
        Ok((title.to_owned(), notes))
    }
}

fn parse_optional_date(
    input: &str,
    today: LocalDate,
    original: Option<LocalDate>,
) -> Result<Option<LocalDate>, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    if original.is_some() && input == format_date(original) {
        return Ok(original);
    }
    parse_date(input, today)
        .map(Some)
        .ok_or_else(|| tf("“{}” is not a date", &[&input]))
}

fn format_date(date: Option<LocalDate>) -> String {
    date.map_or_else(String::new, numeric_date)
}

fn format_rule(rule: Option<Recurrence>) -> String {
    rule.map_or_else(String::new, |rule| rule_label(lang(), rule))
}

fn parse_repeat(input: &str, default_date: LocalDate) -> Result<Recurrence, String> {
    parse_repeat_in(lang(), input, default_date)
}

fn parse_repeat_in(
    language: Lang,
    input: &str,
    default_date: LocalDate,
) -> Result<Recurrence, String> {
    parse_rule(input, default_date).ok_or_else(|| {
        t_in(
            language,
            "Not a repeat rule. Try “every 3 days”, “every mon thu”, “monthly on the 1st”.",
        )
        .to_owned()
    })
}

/// The first three dates a rule set now would land on: the anchor it would
/// snap to (from `due`, or `today` when undated), then the next two grid dates.
#[must_use]
pub fn repeat_dates(rule: Recurrence, due: Option<LocalDate>, today: LocalDate) -> [LocalDate; 3] {
    let anchor = rule.snap(due.unwrap_or(today));
    anchored_dates(rule, anchor, anchor)
}

/// The first three grid dates of `rule` counted from `anchor`, on or after `from`.
#[must_use]
pub fn anchored_dates(rule: Recurrence, anchor: LocalDate, from: LocalDate) -> [LocalDate; 3] {
    let first = rule.first_on_or_after(anchor, from);
    let second = rule.next_after(anchor, first);
    [first, second, rule.next_after(anchor, second)]
}

/// The line under the Repeat field: what the text means and where it lands,
/// "Every 3 days · next Thu 10 Dec, then Sun 13, Wed 16". A date names its
/// month only when it differs from the date before it.
///
/// `original` is the task's stored rule and anchor. Text that shows its label
/// (in any language) or parses to the same rule keeps that anchor, so the
/// dates are the series' own; a new or changed rule anchors where saving
/// would snap it, from `due` or `today`.
///
/// # Errors
///
/// Text that is not a rule returns the inline refusal.
pub fn repeat_preview(
    input: &str,
    due: Option<LocalDate>,
    today: LocalDate,
    original: Option<(Recurrence, LocalDate)>,
) -> Result<Option<String>, String> {
    repeat_preview_in(lang(), input, due, today, original)
}

/// [`repeat_preview`] in an explicit language.
///
/// # Errors
///
/// Text that is not a rule returns the inline refusal.
pub fn repeat_preview_in(
    language: Lang,
    input: &str,
    due: Option<LocalDate>,
    today: LocalDate,
    original: Option<(Recurrence, LocalDate)>,
) -> Result<Option<String>, String> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    let from = due.unwrap_or(today);
    let untouched = original.filter(|(rule, _)| input == rule_label(language, *rule));
    let (rule, [first, second, third]) = if let Some((rule, anchor)) = untouched {
        (rule, anchored_dates(rule, anchor, from))
    } else {
        let rule = parse_repeat_in(language, input, from)?;
        match original {
            Some((same, anchor)) if same == rule => (rule, anchored_dates(rule, anchor, from)),
            _ => (rule, repeat_dates(rule, due, today)),
        }
    };
    let day = |date: LocalDate, previous: Option<LocalDate>| {
        let weekday = weekday_short(language, date.weekday());
        if previous.is_some_and(|previous| {
            (previous.year(), previous.month()) == (date.year(), date.month())
        }) {
            format!("{weekday} {}", date.day())
        } else {
            format!("{weekday} {}", short_date(language, date))
        }
    };
    let label = capitalized(&rule_label(language, rule));
    Ok(Some(tf_in(
        language,
        "{} · next {}, then {}, {}",
        &[
            &label,
            &day(first, None),
            &day(second, Some(first)),
            &day(third, Some(second)),
        ],
    )))
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The Block picker's choices: the templates' distinct start and kind pairs.
///
/// Sorted by start. A pair a template commits to another kind of work than
/// the task's is left out, as `SetRecurrence` would refuse it.
#[must_use]
pub fn block_choices(
    templates: &[(Weekday, Vec<TemplateBlock>)],
    kind: Kind,
) -> Vec<PreferredBlock> {
    let entries = || templates.iter().flat_map(|(_, blocks)| blocks);
    let mut choices: Vec<PreferredBlock> = entries()
        .map(|entry| PreferredBlock {
            start_min: entry.start_min,
            kind: entry.kind,
        })
        .filter(|pair| {
            pair.kind.as_u8() == kind.as_u8()
                || !entries().any(|entry| {
                    entry.start_min == pair.start_min
                        && entry.kind == pair.kind
                        && entry.flexibility == Flexibility::Committed
                })
        })
        .collect();
    choices.sort_by_key(|pair| (pair.start_min, pair.kind));
    choices.dedup();
    choices
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use tally_core::default_template;
    use tally_core::test_support::{FixedClock, controller_with, date, ts, ts_within};

    const TODAY: LocalDate = date(2026, 12, 1);

    fn task() -> Task {
        let mut task = Task::new("Write report", ts(0)).expect("valid title");
        task.notes = Some("First draft".to_owned());
        task.project_id = Some(ProjectId::new());
        task.section_id = Some(SectionId::new());
        task.priority = Priority::P2;
        task.due_on = Some(date(2026, 12, 3));
        task.deadline_on = Some(date(2026, 12, 10));
        task
    }

    fn save(draft: &DetailsDraft) -> Command {
        draft.command(TODAY).expect("draft should validate")
    }

    #[test]
    fn draft_from_task_round_trips_every_field() {
        let task = task();
        let draft = DetailsDraft::from_task(&task);

        assert_eq!(draft.title, "Write report");
        assert_eq!(draft.notes, "First draft");
        assert_eq!(draft.due, numeric_date(date(2026, 12, 3)));
        assert_eq!(draft.deadline, numeric_date(date(2026, 12, 10)));
        assert_eq!(draft.project, task.project_id);
        assert_eq!(draft.section, task.section_id);
        assert_eq!(draft.priority, Priority::P2);

        let Command::EditTask {
            id,
            title,
            notes,
            project,
            section,
            priority,
            due_on,
            deadline_on,
        } = save(&draft)
        else {
            panic!("save should produce EditTask");
        };
        assert_eq!(id, task.id);
        assert_eq!(title, "Write report");
        assert_eq!(notes.as_deref(), Some("First draft"));
        assert_eq!(project, task.project_id);
        assert_eq!(section, task.section_id);
        assert_eq!(priority, Priority::P2);
        assert_eq!(due_on, Some(date(2026, 12, 3)));
        assert_eq!(deadline_on, Some(date(2026, 12, 10)));
    }

    #[test]
    fn save_trims_text_and_parses_dates_against_today() {
        let task = task();
        let draft = DetailsDraft {
            title: "  Ship it  ".to_owned(),
            notes: "  line one\n\nline two  ".to_owned(),
            due: " tomorrow ".to_owned(),
            deadline: "2026-12-31".to_owned(),
            priority: Priority::P1,
            project: None,
            section: None,
            ..DetailsDraft::from_task(&task)
        };

        let Command::EditTask {
            title,
            notes,
            due_on,
            deadline_on,
            priority,
            project,
            ..
        } = save(&draft)
        else {
            panic!("save should produce EditTask");
        };
        assert_eq!(title, "Ship it");
        assert_eq!(notes.as_deref(), Some("line one\n\nline two"));
        assert_eq!(due_on, Some(date(2026, 12, 2)));
        assert_eq!(deadline_on, Some(date(2026, 12, 31)));
        assert_eq!(priority, Priority::P1);
        assert_eq!(project, None);
    }

    #[test]
    fn unchanged_localized_dates_preserve_the_original_century() {
        let mut task = Task::new("draft", ts(1)).unwrap();
        task.due_on = Some(date(1950, 12, 18));
        let mut draft = DetailsDraft::from_task(&task);
        draft.title = "changed".into();
        let Command::EditTask { due_on, .. } = draft.command(TODAY).unwrap() else {
            panic!("expected edit")
        };
        assert_eq!(due_on, task.due_on);
    }

    #[test]
    fn save_parses_natural_language_dates() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut draft = DetailsDraft::from_task(&task);
        draft.due = "next Friday".into();
        draft.deadline = "dec 18".into();
        let Command::EditTask {
            due_on,
            deadline_on,
            ..
        } = draft.command(TODAY).unwrap()
        else {
            panic!("expected edit")
        };
        assert_eq!(due_on, Some(date(2026, 12, 11)));
        assert_eq!(deadline_on, Some(date(2026, 12, 18)));
    }

    #[test]
    fn save_refuses_empty_title_long_notes_and_bad_dates() {
        let base = DetailsDraft::from_task(&task());

        let blank_title = DetailsDraft {
            title: "   ".to_owned(),
            ..base.clone()
        };
        assert_eq!(
            blank_title.command(TODAY).unwrap_err(),
            "Add a title, then try again."
        );

        let long_title = DetailsDraft {
            title: "x".repeat(501),
            ..base.clone()
        };
        assert_eq!(
            long_title.command(TODAY).unwrap_err(),
            "Too long: 501 characters, limit 500. Shorten it and press return."
        );

        let long_notes = DetailsDraft {
            notes: "n".repeat(10_001),
            ..base.clone()
        };
        assert_eq!(
            long_notes.command(TODAY).unwrap_err(),
            "Notes are too long: 10001 characters, limit 10000. Shorten them and try again."
        );

        let bad_due = DetailsDraft {
            due: "someday".to_owned(),
            ..base.clone()
        };
        assert_eq!(
            bad_due.command(TODAY).unwrap_err(),
            "“someday” is not a date"
        );

        let bad_deadline = DetailsDraft {
            deadline: "2026-02-30".to_owned(),
            ..base
        };
        assert_eq!(
            bad_deadline.command(TODAY).unwrap_err(),
            "“2026-02-30” is not a date"
        );
    }

    #[test]
    fn save_refuses_due_after_deadline_and_allows_equal_dates() {
        let base = DetailsDraft::from_task(&task());

        let after = DetailsDraft {
            due: "2026-12-11".to_owned(),
            deadline: "2026-12-10".to_owned(),
            ..base.clone()
        };
        assert_eq!(
            after.command(TODAY).unwrap_err(),
            "The due date is after the hard due date."
        );

        let equal = DetailsDraft {
            due: "2026-12-10".to_owned(),
            deadline: "2026-12-10".to_owned(),
            ..base
        };
        let Command::EditTask {
            due_on,
            deadline_on,
            ..
        } = save(&equal)
        else {
            panic!("save should produce EditTask");
        };
        assert_eq!(due_on, Some(date(2026, 12, 10)));
        assert_eq!(deadline_on, Some(date(2026, 12, 10)));
    }

    #[test]
    fn blank_notes_and_blank_dates_save_as_none() {
        let draft = DetailsDraft {
            notes: "   ".to_owned(),
            due: "  ".to_owned(),
            deadline: String::new(),
            ..DetailsDraft::from_task(&task())
        };

        let Command::EditTask {
            notes,
            due_on,
            deadline_on,
            ..
        } = save(&draft)
        else {
            panic!("save should produce EditTask");
        };
        assert_eq!(notes, None);
        assert_eq!(due_on, None);
        assert_eq!(deadline_on, None);
    }

    #[test]
    fn draft_is_unchanged_only_after_normalizing() {
        let task = task();
        let base = DetailsDraft::from_task(&task);
        assert!(base.is_unchanged(&task));

        let padded = DetailsDraft {
            title: "  Write report  ".to_owned(),
            ..base.clone()
        };
        assert!(padded.is_unchanged(&task));

        let mut no_notes = task.clone();
        no_notes.notes = None;
        let blank_notes = DetailsDraft {
            notes: "   ".to_owned(),
            ..DetailsDraft::from_task(&no_notes)
        };
        assert!(blank_notes.is_unchanged(&no_notes));

        let retitled = DetailsDraft {
            title: "Write the report".to_owned(),
            ..base.clone()
        };
        assert!(!retitled.is_unchanged(&task));

        let redated = DetailsDraft {
            due: "2026-12-04".to_owned(),
            ..base.clone()
        };
        assert!(!redated.is_unchanged(&task));

        let garbled = DetailsDraft {
            due: "garbage".to_owned(),
            ..base.clone()
        };
        assert!(!garbled.is_unchanged(&task));

        let blank_title = DetailsDraft {
            title: " ".to_owned(),
            ..base.clone()
        };
        assert!(!blank_title.is_unchanged(&task));

        let over_limit = DetailsDraft {
            title: "x".repeat(501),
            ..base
        };
        assert!(!over_limit.is_unchanged(&task));
    }

    fn admin_task_every(rule: Recurrence, due: LocalDate) -> Task {
        let mut task = Task::new("Water plants", ts(0)).expect("valid title");
        task.state = tally_core::State::Active;
        task.due_on = Some(due);
        task.recurrence = Some(rule);
        task.recur_anchor = Some(due);
        task.series_id = Some(task.id);
        task
    }

    const ADMIN_15: PreferredBlock = PreferredBlock {
        start_min: 900,
        kind: tally_core::BlockKind::Admin,
    };

    #[test]
    fn non_recurring_save_emits_exactly_the_old_edit() {
        let task = task();
        let base = DetailsDraft::from_task(&task);
        assert_eq!(base.repeat, "");
        assert_eq!(base.commands(TODAY).unwrap(), vec![save(&base)]);

        let retitled = DetailsDraft {
            title: "Write the report".to_owned(),
            due: "tomorrow".to_owned(),
            ..base
        };
        assert_eq!(retitled.commands(TODAY).unwrap(), vec![save(&retitled)]);

        // A block without a rule means nothing, so it adds no command either.
        let stray_block = DetailsDraft {
            repeat_block: Some(ADMIN_15),
            ..retitled.clone()
        };
        assert_eq!(stray_block.commands(TODAY).unwrap(), vec![save(&retitled)]);
    }

    #[test]
    fn draft_with_new_rule_emits_edit_then_set_recurrence() {
        let task = task();
        let draft = DetailsDraft {
            repeat: "  Every 3 days ".to_owned(),
            repeat_block: Some(ADMIN_15),
            ..DetailsDraft::from_task(&task)
        };
        assert!(!draft.is_unchanged(&task));
        assert_eq!(
            draft.commands(TODAY).unwrap(),
            vec![
                save(&draft),
                Command::SetRecurrence {
                    id: task.id,
                    rule: Some(Recurrence::EveryDays(3)),
                    block: Some(ADMIN_15),
                },
            ]
        );
    }

    #[test]
    fn changing_the_rule_emits_edit_then_set_recurrence() {
        let task = admin_task_every(Recurrence::EveryDays(3), date(2026, 12, 3));
        let draft = DetailsDraft {
            repeat: "every 2 days".to_owned(),
            ..DetailsDraft::from_task(&task)
        };
        assert_eq!(
            draft.commands(TODAY).unwrap(),
            vec![
                save(&draft),
                Command::SetRecurrence {
                    id: task.id,
                    rule: Some(Recurrence::EveryDays(2)),
                    block: None,
                },
            ]
        );
    }

    #[test]
    fn clearing_repeat_and_due_emits_set_recurrence_first() {
        let task = admin_task_every(Recurrence::EveryDays(3), date(2026, 12, 3));
        let draft = DetailsDraft {
            repeat: "   ".to_owned(),
            due: String::new(),
            ..DetailsDraft::from_task(&task)
        };
        let commands = draft.commands(TODAY).unwrap();
        assert_eq!(
            commands,
            vec![
                Command::SetRecurrence {
                    id: task.id,
                    rule: None,
                    block: None,
                },
                save(&draft),
            ]
        );

        let clock = FixedClock {
            now: ts_within(TODAY, 9, 0),
            date: TODAY,
        };
        let mut controller = controller_with(vec![task.clone()], clock);
        controller
            .dispatch_group(commands)
            .expect("clearing the rule first lets the due date go");
        let saved = controller.get(task.id).expect("task exists");
        assert_eq!(saved.recurrence, None);
        assert_eq!(saved.due_on, None);
        // One journal entry: a single undo restores both the rule and the date.
        controller.undo().expect("the save can be undone");
        let restored = controller.get(task.id).expect("task exists");
        assert_eq!(restored.recurrence, task.recurrence);
        assert_eq!(restored.due_on, task.due_on);
    }

    #[test]
    fn unchanged_repeat_is_unchanged() {
        let mut task = admin_task_every(Recurrence::EveryDays(3), date(2026, 12, 3));
        task.pref_block = Some(ADMIN_15);
        let base = DetailsDraft::from_task(&task);
        assert_eq!(base.repeat, "every 3 days");
        assert_eq!(base.repeat_block, Some(ADMIN_15));
        assert!(base.is_unchanged(&task));
        assert_eq!(base.commands(TODAY).unwrap(), vec![save(&base)]);

        // Retyping the same rule differently is still the same rule.
        let retyped = DetailsDraft {
            repeat: "every 3 day".to_owned(),
            ..base.clone()
        };
        assert_eq!(retyped.commands(TODAY).unwrap(), vec![save(&base)]);

        let reworded = DetailsDraft {
            repeat: "every 4 days".to_owned(),
            ..base.clone()
        };
        assert!(!reworded.is_unchanged(&task));

        let unblocked = DetailsDraft {
            repeat_block: None,
            ..base.clone()
        };
        assert!(!unblocked.is_unchanged(&task));
        assert_eq!(
            unblocked.commands(TODAY).unwrap(),
            vec![
                save(&base),
                Command::SetRecurrence {
                    id: task.id,
                    rule: Some(Recurrence::EveryDays(3)),
                    block: None,
                },
            ]
        );
    }

    #[test]
    fn repeat_preview_lists_three_next_dates() {
        let today = date(2026, 12, 8);
        assert_eq!(repeat_preview("  ", None, today, None), Ok(None));
        assert_eq!(
            repeat_preview("every 3 days", Some(date(2026, 12, 10)), today, None),
            Ok(Some(
                "Every 3 days · next Thu 10 Dec, then Sun 13, Wed 16".to_owned()
            ))
        );
        // Undated: anchored on the first grid date from today; a new month names itself.
        assert_eq!(
            repeat_preview("every mon", None, date(2026, 12, 24), None),
            Ok(Some(
                "Every Mon · next Mon 28 Dec, then Mon 4 Jan, Mon 11".to_owned()
            ))
        );
        // A due date off the grid snaps forward, as saving does.
        assert_eq!(
            repeat_preview("monthly on the 1st", Some(date(2026, 12, 9)), today, None),
            Ok(Some(
                "Monthly on the 1st · next Fri 1 Jan, then Mon 1 Feb, Mon 1 Mar".to_owned()
            ))
        );
    }

    #[test]
    fn untouched_pt_br_label_previews_the_stored_rule() {
        let rule = Recurrence::EveryWeeks {
            interval: 1,
            days: tally_core::WeekdaySet::from_days(&[Weekday::Monday, Weekday::Thursday]),
        };
        let label = rule_label(Lang::PtBr, rule);
        assert_eq!(label, "toda semana: seg e qui");
        let anchor = date(2026, 12, 7);
        assert_eq!(
            repeat_preview_in(
                Lang::PtBr,
                &label,
                Some(date(2026, 12, 10)),
                date(2026, 12, 8),
                Some((rule, anchor)),
            ),
            Ok(Some(
                "Toda semana: seg e qui · próxima em qui 10 dez, depois seg 14, qui 17".to_owned()
            ))
        );
    }

    #[test]
    fn an_edited_pt_br_rule_parses() {
        let original = Some((Recurrence::EveryDays(3), date(2026, 12, 7)));
        assert_eq!(
            repeat_preview_in(
                Lang::PtBr,
                "a cada 4 dias",
                Some(date(2026, 12, 10)),
                date(2026, 12, 8),
                original,
            ),
            Ok(Some(
                "A cada 4 dias · próxima em qui 10 dez, depois seg 14, sex 18".to_owned()
            ))
        );
    }

    #[test]
    fn an_off_grid_due_with_the_same_rule_previews_the_anchor_grid() {
        let rule = Recurrence::EveryDays(3);
        let original = Some((rule, date(2026, 12, 3)));
        let due = Some(date(2026, 12, 7));
        let expected = Ok(Some(
            "Every 3 days · next Wed 9 Dec, then Sat 12, Tue 15".to_owned(),
        ));
        // The untouched label and a retyped spelling of the same rule agree.
        assert_eq!(
            repeat_preview("every 3 days", due, TODAY, original),
            expected
        );
        assert_eq!(
            repeat_preview("Every 3 day", due, TODAY, original),
            expected
        );
    }

    #[test]
    fn a_changed_rule_still_anchors_at_the_snapped_due() {
        let original = Some((Recurrence::EveryDays(3), date(2026, 12, 3)));
        assert_eq!(
            repeat_preview("every 2 days", Some(date(2026, 12, 7)), TODAY, original),
            Ok(Some(
                "Every 2 days · next Mon 7 Dec, then Wed 9, Fri 11".to_owned()
            ))
        );
    }

    #[test]
    fn a_changed_rule_does_not_keep_the_old_anchor() {
        let original = Some((Recurrence::EveryDays(3), date(2026, 12, 3)));
        assert_eq!(
            repeat_preview("every 5 days", Some(date(2026, 12, 7)), TODAY, original),
            Ok(Some(
                "Every 5 days · next Mon 7 Dec, then Sat 12, Thu 17".to_owned()
            ))
        );
    }

    #[test]
    fn invalid_repeat_is_refused_inline() {
        let copy = "Not a repeat rule. Try “every 3 days”, “every mon thu”, “monthly on the 1st”.";
        assert_eq!(
            repeat_preview("every blursday", None, TODAY, None),
            Err(copy.to_owned())
        );
        let draft = DetailsDraft {
            repeat: "every blursday".to_owned(),
            ..DetailsDraft::from_task(&task())
        };
        assert_eq!(draft.commands(TODAY), Err(copy.to_owned()));
    }

    #[test]
    fn block_choices_hide_committed_other_kind() {
        use tally_core::BlockKind::{Admin, Deep, Reactive};
        let templates: Vec<(Weekday, Vec<TemplateBlock>)> =
            [Weekday::Monday, Weekday::Tuesday, Weekday::Saturday]
                .into_iter()
                .map(|day| (day, default_template(day)))
                .collect();
        let pair = |start_min, kind| PreferredBlock { start_min, kind };
        assert_eq!(
            block_choices(&templates, Kind::Admin),
            vec![pair(660, Reactive), pair(900, Admin)]
        );
        assert_eq!(
            block_choices(&templates, Kind::Deep),
            vec![
                pair(540, Deep),
                pair(660, Reactive),
                pair(780, Deep),
                pair(900, Admin)
            ]
        );
        assert_eq!(block_choices(&[], Kind::Admin), vec![]);
    }

    #[test]
    fn block_choices_judge_each_start_on_its_own() {
        use tally_core::BlockKind::Deep;
        let entry = |start_min: u16, flexibility| TemplateBlock {
            start_min,
            end_min: start_min + 60,
            kind: Deep,
            flexibility,
            position: 0,
        };
        let templates = vec![(
            Weekday::Monday,
            vec![
                entry(540, Flexibility::Committed),
                entry(780, Flexibility::Flexible),
            ],
        )];
        assert_eq!(
            block_choices(&templates, Kind::Admin),
            vec![PreferredBlock {
                start_min: 780,
                kind: Deep
            }],
            "a committed 09:00 Deep does not make the flexible 13:00 Deep rigid"
        );
    }

    fn rule_text() -> impl Strategy<Value = String> {
        let day = prop::sample::select(vec!["mon", "tue", "wed", "thu", "fri", "sat", "sun"]);
        prop_oneof![
            Just("daily".to_owned()),
            Just("weekly".to_owned()),
            Just("monthly".to_owned()),
            (1u16..=365).prop_map(|n| format!("every {n} days")),
            prop::collection::vec(day.clone(), 1..=7)
                .prop_map(|d| format!("every {}", d.join(" "))),
            (1u8..=52, prop::collection::vec(day, 1..=7))
                .prop_map(|(n, d)| format!("every {n} weeks on {}", d.join(" "))),
            (1u8..=31).prop_map(|d| format!("monthly on the {d}")),
        ]
    }

    proptest! {
        #[test]
        fn any_valid_rule_previews_three_increasing_dates(
            text in rule_text(),
            today_offset in 0i32..3000,
            due_offset in prop::option::of(-400i32..400),
        ) {
            let today = date(2020, 1, 1).saturating_add(jiff::ToSpan::days(today_offset));
            let due = due_offset.map(|d| today.saturating_add(jiff::ToSpan::days(d)));
            let preview = repeat_preview(&text, due, today, None);
            prop_assert!(matches!(preview, Ok(Some(_))), "{text}: {preview:?}");
            let rule = parse_rule(&text, due.unwrap_or(today)).expect("strategy yields valid rules");
            let [first, second, third] = repeat_dates(rule, due, today);
            prop_assert!(first >= due.unwrap_or(today));
            prop_assert!(first < second && second < third, "{text}: {first} {second} {third}");
        }
    }
}
