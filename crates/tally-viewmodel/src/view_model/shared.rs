//! Helpers more than one screen uses: pickers' filters, labels, the
//! capture preview and the meta line.

use std::collections::HashMap;

use tally_core::{
    Block, BlockKind, Change, Controller, Flexibility, LocalDate, Person, PersonId, Priority,
    Project, ProjectId, Section, SectionId, State, Task, TaskSink, Timestamp,
};

use super::list::TaskListRow;
use crate::i18n::{t, tf};

/// The task states a fast list shows: everything still open.
pub(super) const OPEN_STATES: [State; 3] = [State::Inbox, State::Active, State::Waiting];

/// Project, section and person names by id, resolved once per list rebuild.
type DisplayNames = (
    HashMap<ProjectId, String>,
    HashMap<SectionId, String>,
    HashMap<PersonId, String>,
);

pub(super) fn display_names<S: TaskSink>(controller: &Controller<S>) -> DisplayNames {
    (
        controller
            .projects()
            .into_iter()
            .map(|project| (project.id, project.name.clone()))
            .collect(),
        controller
            .sections()
            .into_iter()
            .map(|section| (section.id, section.name.clone()))
            .collect(),
        controller
            .persons()
            .into_iter()
            .map(|person| (person.id, person.name.clone()))
            .collect(),
    )
}

/// Adds the block a task is planned into to its list row ("Today 09:00").
pub(super) fn with_block<S: TaskSink>(
    controller: &Controller<S>,
    task: &Task,
    today: LocalDate,
    mut row: TaskListRow,
) -> TaskListRow {
    if let Some(block) = crate::block_plan::task_block(controller, task) {
        row.block_label = crate::block_plan::short_label(block, today);
        row.block_kind = Some(block.kind);
    }
    row
}

/// Whether a hard deadline is close enough for the planner to cite it
/// (overdue, today, or within six days: `score_task`'s deadline buckets).
pub(super) fn in_deadline_window(deadline_on: Option<LocalDate>, today: LocalDate) -> bool {
    deadline_on.is_some_and(|deadline| (deadline - today).get_days() <= 6)
}

/// The task's repeat rule as a short label; empty without a rule.
pub(super) fn repeat_label(task: &Task) -> String {
    task.recurrence.map_or_else(String::new, |rule| {
        crate::i18n::rule_label(crate::i18n::lang(), rule)
    })
}

pub(super) fn block_label(block: &Block) -> String {
    format!(
        "{}–{} · {} · {}",
        clock_time(block.start_min),
        clock_time(block.end_min),
        block_kind_label(block.kind),
        flexibility_label(block.flexibility),
    )
}

pub(super) fn clock_time(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

pub(super) fn block_kind_label(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => t("Deep"),
        BlockKind::Reactive => t("Reactive"),
        BlockKind::Admin => t("Admin"),
    }
}

fn flexibility_label(flexibility: Flexibility) -> &'static str {
    match flexibility {
        Flexibility::Committed => t("Committed"),
        Flexibility::Flexible => t("Flexible"),
    }
}

/// Returns non-archived projects whose names contain `query`, folded with
/// Unicode lowercase and sorted by name.
pub fn filtered_projects<'a, S: TaskSink>(
    controller: &'a Controller<S>,
    query: &str,
) -> Vec<&'a Project> {
    let folded = query.to_lowercase();
    let mut matches: Vec<&Project> = controller
        .projects()
        .into_iter()
        .filter(|project| !project.is_archived() && project.name.to_lowercase().contains(&folded))
        .collect();
    matches.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    matches
}

/// Returns sections of `project` whose names contain `query`, folded with
/// Unicode lowercase and ordered by their position in the project.
pub fn filtered_sections<'a, S: TaskSink>(
    controller: &'a Controller<S>,
    project: ProjectId,
    query: &str,
) -> Vec<&'a Section> {
    let folded = query.to_lowercase();
    let mut matches: Vec<&Section> = controller
        .sections()
        .into_iter()
        .filter(|section| {
            section.project_id == project && section.name.to_lowercase().contains(&folded)
        })
        .collect();
    matches.sort_by(|a, b| {
        a.position
            .cmp(&b.position)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    matches
}

/// Returns people whose names contain `query`, folded with Unicode lowercase
/// and sorted by name.
pub fn filtered_persons<'a, S: TaskSink>(
    controller: &'a Controller<S>,
    query: &str,
) -> Vec<&'a Person> {
    let folded = query.to_lowercase();
    let mut matches: Vec<&Person> = controller
        .persons()
        .into_iter()
        .filter(|person| person.name.to_lowercase().contains(&folded))
        .collect();
    matches.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    matches
}

pub const fn priority_label(priority: Priority) -> &'static str {
    match priority {
        Priority::P1 => "P1",
        Priority::P2 => "P2",
        Priority::P3 => "P3",
        Priority::P4 => "P4",
    }
}

/// The one-line preview of what a capture line would file.
///
/// Built from the capture parser: "P2 · due Fri · Work". Only what the parser recognised is
/// named (default priority and kind are not), a line that names a project says
/// which, and any other recognised token says it files to the Inbox. Tokens
/// the parser leaves in the title are not previewed. Empty when nothing was
/// recognised, or while the line has no title yet.
pub fn capture_preview<S: TaskSink>(controller: &Controller<S>, input: &str) -> String {
    let Ok(draft) = controller.capture_preview(input, None) else {
        return String::new();
    };
    let today = controller.today();
    let lang = crate::i18n::lang();
    let mut parts: Vec<String> = Vec::new();
    if draft.priority != Priority::P4 {
        parts.push(priority_label(draft.priority).to_owned());
    }
    match draft.kind {
        tally_core::Kind::Admin => {}
        tally_core::Kind::Deep => parts.push(t("Deep").to_owned()),
        tally_core::Kind::Reactive => parts.push(t("Reactive").to_owned()),
    }
    if let Some(due) = draft.due_on {
        parts.push(crate::i18n::due_label(lang, due, today));
    }
    if let Some(deadline) = draft.deadline_on {
        parts.push(crate::i18n::hard_due_label(lang, deadline, today));
    }
    if let Some(rule) = draft.recurrence {
        parts.push(crate::i18n::rule_label(lang, rule));
    }
    if let Some(person) = draft
        .assignee_id
        .and_then(|id| controller.persons().into_iter().find(|p| p.id == id))
    {
        parts.push(format!("→ {}", person.name));
    }
    let project = draft
        .project_id
        .and_then(|id| controller.projects().into_iter().find(|p| p.id == id));
    let section = draft
        .section_id
        .and_then(|id| controller.sections().into_iter().find(|s| s.id == id));
    if parts.is_empty() && project.is_none() && section.is_none() {
        return String::new();
    }
    parts.push(project.map_or_else(|| t("Inbox").to_owned(), |p| p.name.clone()));
    if let Some(section) = section {
        parts.push(section.name.clone());
    }
    parts.join(" · ")
}

/// The notice after a recurring copy was completed or dropped.
///
/// "Completed “Water the plants” · next on Sunday, 13 December", plus
/// " (skipped dates already passed)" when late completion passed grid dates.
/// `None` for any other change, so finishing a plain task says nothing new.
pub fn recurred_notice<S: TaskSink>(change: &Change, controller: &Controller<S>) -> Option<String> {
    let &Change::Recurred {
        id,
        next_due,
        skipped,
        dropped,
        ..
    } = change
    else {
        return None;
    };
    let title = controller.get(id)?.title;
    let next = crate::i18n::long_date(crate::i18n::lang(), next_due);
    let mut notice = if dropped {
        tf("Dropped “{}” · next on {}", &[&title, &next])
    } else {
        tf("Completed “{}” · next on {}", &[&title, &next])
    };
    if skipped {
        notice.push_str(t(" (skipped dates already passed)"));
    }
    Some(notice)
}

/// Whether the WIP meter counts the task as started.
pub(super) fn is_started(task: &Task) -> bool {
    task.state == State::Active && task.started_at.is_some()
}

/// Whether the task is dated before today. Undated work is never overdue.
pub(super) fn is_overdue(task: &Task, today: LocalDate) -> bool {
    task.due_on.is_some_and(|due| due < today)
}

/// Whether the task is out of sight at `now`: snoozed into the future, or an
/// upcoming recurring copy. The snoozed list and its count include both.
pub(super) fn is_snoozed(task: &Task, now: Timestamp, today: LocalDate) -> bool {
    task.snooze_until.is_some_and(|until| until > now) || task.is_upcoming(today)
}

/// "snoozed until Mon 09:00" for a task snoozed at `now`; "next on Friday,
/// 11 December · 09:00 Admin" for an upcoming copy; else empty.
pub(super) fn snoozed_label<S: TaskSink>(
    controller: &Controller<S>,
    task: &Task,
    now: Timestamp,
    today: LocalDate,
) -> String {
    let Some(until) = task.snooze_until.filter(|&until| until > now) else {
        return upcoming_label(task, today);
    };
    let at = controller.local_datetime(until);
    let day = crate::i18n::relative_date(crate::i18n::lang(), at.date(), today);
    let time = format!("{:02}:{:02}", at.hour(), at.minute());
    tf("snoozed until {} {}", &[&day, &time])
}

/// "next on Friday, 11 December", plus " · 09:00 Admin" when the series has a
/// preferred block, for an upcoming copy; else empty.
fn upcoming_label(task: &Task, today: LocalDate) -> String {
    let Some(due) = task.due_on.filter(|_| task.is_upcoming(today)) else {
        return String::new();
    };
    let day = crate::i18n::long_date(crate::i18n::lang(), due);
    let label = tf("next on {}", &[&day]);
    match task.pref_block {
        Some(block) => format!(
            "{label} · {}",
            crate::i18n::pref_block_label(crate::i18n::lang(), block)
        ),
        None => label,
    }
}

/// Whether the Today filter and its sidebar count include the task: due today
/// or earlier, or started.
pub(super) fn in_today(task: &Task, today: LocalDate) -> bool {
    is_started(task) || task.due_on.is_some_and(|due| due <= today)
}

/// Whether an open task is past its due date or its hard deadline: the
/// sidebar's overdue count.
pub(super) fn is_past_due(task: &Task, today: LocalDate) -> bool {
    task.deadline_on.is_some_and(|deadline| deadline < today)
        || task.due_on.is_some_and(|due| due < today)
}

/// Converts a collection length to the `u32` the badges use.
pub(super) fn count(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

pub(super) fn meta_line(
    task: &Task,
    project: Option<&str>,
    section: Option<&str>,
    person: Option<&str>,
    today: LocalDate,
) -> String {
    // The priority is the ring's job: the meta starts with the deadline, else the project.
    let mut meta = String::new();
    let mut push = |text: &str| {
        if !meta.is_empty() {
            meta.push_str(" · ");
        }
        meta.push_str(text);
    };
    if let Some(deadline) = task.deadline_on {
        let when = crate::i18n::relative_date(crate::i18n::lang(), deadline, today);
        push(&tf("by {}", &[&when]));
    }
    if let Some(project) = project {
        push(project);
    }
    if let Some(section) = section {
        push(section);
    }
    if task.state == State::Waiting {
        if let Some(person) = person {
            push(&format!("→ {person}"));
        }
        // The table entries keep their " · " lead; `push` supplies the separator.
        match task.chase_on {
            Some(chase_on) if chase_on < today => push(t(" · to chase").trim_start_matches(" · ")),
            Some(chase_on) if chase_on == today => {
                push(t(" · chase today").trim_start_matches(" · "));
            }
            _ => {}
        }
    }
    meta
}
