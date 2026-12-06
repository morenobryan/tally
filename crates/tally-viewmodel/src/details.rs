//! The details modal's testable model: a draft of a task's editable fields and
//! the `Command::EditTask` that saves it.

use tally_core::{
    Command, DomainError, LocalDate, MAX_NOTES_GRAPHEMES, MAX_TITLE_GRAPHEMES, Priority, ProjectId,
    SectionId, Task, TaskId,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::i18n::{localized_error, numeric_date, parse_date, t, tf};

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
        }
    }

    /// The task this draft edits.
    #[must_use]
    pub const fn id(&self) -> TaskId {
        self.id
    }

    /// Builds the `EditTask` command that saves this draft.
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

#[cfg(test)]
mod tests {
    use super::*;
    use tally_core::test_support::{date, ts};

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
}
