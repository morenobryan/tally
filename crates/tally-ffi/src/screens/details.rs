//! The task details modal over the bridge: every call `TallyUI`'s
//! `DetailsBackend` makes.
//!
//! The editor state (focus, open picker, calendar cursor, the raw field
//! text) stays in Swift. Everything that touches the vault goes through
//! `tally_shell::screens::details` on the worker thread:
//!
//! - [`details_open`](TallySession::details_open) is `open_details`: it drops
//!   the app notice and returns the task, `None` when it is gone.
//! - `details_projects`/`sections`/`persons` are `filtered_projects`,
//!   `filtered_sections` and `filtered_persons`; the `*_name` lookups include
//!   archived projects, so a task filed in one still shows its name.
//! - [`details_save`](TallySession::details_save) is `save_details` and
//!   [`details_delegate`](TallySession::details_delegate) is
//!   `delegate_details`. On success the list rows and Waiting are rebuilt
//!   and the list's own notice is dropped, as the former Rust UI did; the caller re-reads
//!   every snapshot it shows.
//!
//! The date and markdown helpers need no vault, so they are free functions
//! (`details_parse_date`, `details_format_date`, `details_format_month_year`,
//! `details_default_chase_date`, `details_parse_title`, `details_parse_notes`,
//! `details_repeat_labels`) that run on the caller's thread. Dates cross as ISO `YYYY-MM-DD`.
//!
//! The Repeat field crosses as its text (the rule's label when unchanged) and
//! the Block field as a start minute plus a kind (`deep`, `reactive`,
//! `admin`); [`details_block_choices`](TallySession::details_block_choices)
//! lists the pairs the task's kind may pick.
//!
//! Notes blocks nest (quotes, list items), so [`DetailsNotes`] sends them as
//! a flat table: each block names its children by index.

use jiff::civil::Weekday;
use tally_core::{
    BlockKind, Flexibility, LocalDate, PersonId, PreferredBlock, Priority, ProjectId, SectionId,
    State, Task, default_chase_date,
};
use tally_shell::Shell;
use tally_shell::screens::details::DetailsSave;
use tally_viewmodel::details::{DetailsDraft, block_choices, repeat_preview};
use tally_viewmodel::i18n::{
    due_label, hard_due_label, lang, numeric_date, parse_date, pref_block_label, rule_label, t, tf,
};
use tally_viewmodel::markdown::{Block, parse_notes, parse_title};
use tally_viewmodel::view_model::{filtered_persons, filtered_projects, filtered_sections};

use crate::common::{BridgeSpan, bridge_spans, iso_date, parse_task_id};
use crate::session::{STOPPED, TallySession};

/// Bridge-side state for this screen, kept in
/// [`Screens::details`](super::Screens::details). The modal keeps its state
/// in Swift, so there is none.
#[derive(Debug, Default)]
pub struct DetailsBridge;

/// The task's lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DetailsBridgeState {
    /// Captured, not triaged.
    Inbox,
    /// Committed to.
    Active,
    /// Delegated.
    Waiting,
    /// Finished.
    Done,
    /// Abandoned.
    Dropped,
}

impl From<State> for DetailsBridgeState {
    fn from(state: State) -> Self {
        match state {
            State::Inbox => Self::Inbox,
            State::Active => Self::Active,
            State::Waiting => Self::Waiting,
            State::Done => Self::Done,
            State::Dropped => Self::Dropped,
        }
    }
}

/// The task as the modal opens it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsTaskRecord {
    /// The task's ULID.
    pub id: String,
    /// The title as typed.
    pub title: String,
    /// The notes, if any.
    pub notes: Option<String>,
    /// ISO due date.
    pub due_on: Option<String>,
    /// ISO deadline.
    pub deadline_on: Option<String>,
    /// The due date relative to today ("due Fri"), for a tooltip.
    pub due_relative: Option<String>,
    /// The deadline relative to today, worded "hard due Mon", for a tooltip.
    pub deadline_relative: Option<String>,
    /// The project's ULID.
    pub project_id: Option<String>,
    /// The section's ULID.
    pub section_id: Option<String>,
    /// 1 (P1) to 4 (P4).
    pub priority: u8,
    /// Lifecycle state.
    pub state: DetailsBridgeState,
    /// The person it is delegated to.
    pub assignee_id: Option<String>,
    /// The repeat rule's label ("every 3 days"), empty when it does not repeat.
    pub repeat: String,
    /// The preferred block's start, minutes after midnight.
    pub repeat_block_start: Option<u16>,
    /// The preferred block's kind: `deep`, `reactive` or `admin`.
    pub repeat_block_kind: Option<String>,
}

impl DetailsTaskRecord {
    fn new(task: &Task, today: LocalDate) -> Self {
        Self {
            id: task.id.to_string(),
            title: task.title.clone(),
            notes: task.notes.clone(),
            due_on: task.due_on.map(iso_date),
            deadline_on: task.deadline_on.map(iso_date),
            due_relative: task.due_on.map(|date| due_label(lang(), date, today)),
            deadline_relative: task
                .deadline_on
                .map(|date| hard_due_label(lang(), date, today)),
            project_id: task.project_id.map(|id| id.to_string()),
            section_id: task.section_id.map(|id| id.to_string()),
            priority: task.priority as u8,
            state: task.state.into(),
            assignee_id: task.assignee_id.map(|id| id.to_string()),
            repeat: task
                .recurrence
                .map_or_else(String::new, |rule| rule_label(lang(), rule)),
            repeat_block_start: task.pref_block.map(|block| block.start_min),
            repeat_block_kind: task
                .pref_block
                .map(|block| kind_code(block.kind).to_owned()),
        }
    }
}

/// A block kind as it crosses the bridge.
const fn kind_code(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => "deep",
        BlockKind::Reactive => "reactive",
        BlockKind::Admin => "admin",
    }
}

fn kind_of(code: &str) -> Option<BlockKind> {
    match code {
        "deep" => Some(BlockKind::Deep),
        "reactive" => Some(BlockKind::Reactive),
        "admin" => Some(BlockKind::Admin),
        _ => None,
    }
}

/// The line under the Repeat field: `ok` with the preview text (empty for an
/// empty field), or not `ok` with the inline refusal.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsRepeatPreview {
    /// Whether the text is empty or a rule.
    pub ok: bool,
    /// The preview, or the refusal when not `ok`.
    pub text: String,
}

/// One Block picker row.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsBlockChoice {
    /// Minutes after midnight.
    pub start_min: u16,
    /// `deep`, `reactive` or `admin`.
    pub kind: String,
    /// "15:00 Admin".
    pub label: String,
    /// Whether no template commits this pair (the planner may move it).
    pub flexible: bool,
}

/// The Repeat and Block field labels, localized.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsRepeatLabels {
    /// "Repeat".
    pub repeat: String,
    /// "Block".
    pub block: String,
    /// The picker's empty choice, "No block".
    pub no_block: String,
}

/// A picker row: a project, section or person.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsNamed {
    /// The ULID.
    pub id: String,
    /// Display name.
    pub name: String,
}

/// The modal's fields before Save (`DetailsDraft`). Dates are the raw text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsDraftRecord {
    /// The task's ULID.
    pub task_id: String,
    /// Raw title.
    pub title: String,
    /// Raw notes.
    pub notes: String,
    /// Due field text.
    pub due: String,
    /// Deadline field text.
    pub deadline: String,
    /// The picked (or original) due date, ISO, kept exactly while the field
    /// still shows its formatted text.
    pub original_due: Option<String>,
    /// As `original_due`, for the deadline.
    pub original_deadline: Option<String>,
    /// The project's ULID.
    pub project_id: Option<String>,
    /// The section's ULID.
    pub section_id: Option<String>,
    /// 1 (P1) to 4 (P4).
    pub priority: u8,
    /// Repeat field text; empty clears the rule.
    pub repeat: String,
    /// The picked block's start, or `None` for "No block".
    pub repeat_block_start: Option<u16>,
    /// The picked block's kind, with `repeat_block_start`.
    pub repeat_block_kind: Option<String>,
}

/// What a save did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum DetailsSaveOutcome {
    /// Dispatched; re-read every snapshot.
    Saved,
    /// Nothing changed and nothing was dispatched.
    Unchanged,
    /// Refused; show the message on the modal.
    Refused {
        /// Localized.
        message: String,
    },
}

/// One notes block. Children are indices into [`DetailsNotes::blocks`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum DetailsBlock {
    /// A run of inline text.
    Paragraph {
        /// The runs.
        spans: Vec<BridgeSpan>,
    },
    /// A heading, `level` 1 to 6.
    Heading {
        /// 1 to 6.
        level: u8,
        /// The runs.
        spans: Vec<BridgeSpan>,
    },
    /// Code, trailing newline trimmed.
    CodeBlock {
        /// The code.
        text: String,
    },
    /// A quote of other blocks.
    Quote {
        /// Child block indices.
        children: Vec<u32>,
    },
    /// A list; `start` is set for ordered lists.
    List {
        /// The first number of an ordered list.
        start: Option<u64>,
        /// The items.
        items: Vec<DetailsListItem>,
    },
    /// A table of inline cells.
    Table {
        /// Header cells.
        header: Vec<Vec<BridgeSpan>>,
        /// Body rows of cells.
        rows: Vec<Vec<Vec<BridgeSpan>>>,
    },
    /// A thematic break.
    Rule,
}

/// One list item.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsListItem {
    /// Task-list state, when the item is a task.
    pub checked: Option<bool>,
    /// Child block indices.
    pub children: Vec<u32>,
}

/// Parsed notes as a flat block table.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DetailsNotes {
    /// Every block, children before their parents.
    pub blocks: Vec<DetailsBlock>,
    /// The top-level blocks, in order.
    pub roots: Vec<u32>,
}

/// Flattens `blocks` into `table`, returning their indices.
fn flatten(blocks: &[Block], table: &mut Vec<DetailsBlock>) -> Vec<u32> {
    blocks
        .iter()
        .map(|block| {
            let flat = match block {
                Block::Paragraph(spans) => DetailsBlock::Paragraph {
                    spans: bridge_spans(spans),
                },
                Block::Heading { level, spans } => DetailsBlock::Heading {
                    level: *level,
                    spans: bridge_spans(spans),
                },
                Block::CodeBlock(text) => DetailsBlock::CodeBlock { text: text.clone() },
                Block::Quote(children) => DetailsBlock::Quote {
                    children: flatten(children, table),
                },
                Block::List { start, items } => DetailsBlock::List {
                    start: *start,
                    items: items
                        .iter()
                        .map(|item| DetailsListItem {
                            checked: item.checked,
                            children: flatten(&item.blocks, table),
                        })
                        .collect(),
                },
                Block::Table { header, rows } => DetailsBlock::Table {
                    header: header.iter().map(|cell| bridge_spans(cell)).collect(),
                    rows: rows
                        .iter()
                        .map(|row| row.iter().map(|cell| bridge_spans(cell)).collect())
                        .collect(),
                },
                Block::Rule => DetailsBlock::Rule,
            };
            table.push(flat);
            u32::try_from(table.len().saturating_sub(1)).unwrap_or(u32::MAX)
        })
        .collect()
}

fn parse_iso(date: &str) -> Option<tally_core::LocalDate> {
    date.parse().ok()
}

const fn priority_of(level: u8) -> Priority {
    match level {
        1 => Priority::P1,
        2 => Priority::P2,
        3 => Priority::P3,
        _ => Priority::P4,
    }
}

/// Rebuilds the Rust draft over the task, or `None` when the task is gone.
fn draft_of(shell: &Shell, record: &DetailsDraftRecord) -> Option<DetailsDraft> {
    let task = shell.details_task(parse_task_id(&record.task_id)?)?;
    let mut draft = DetailsDraft::from_task(&task);
    draft.title.clone_from(&record.title);
    draft.notes.clone_from(&record.notes);
    draft.due.clone_from(&record.due);
    draft.deadline.clone_from(&record.deadline);
    draft.original_due = record.original_due.as_deref().and_then(parse_iso);
    draft.original_deadline = record.original_deadline.as_deref().and_then(parse_iso);
    draft.project = record
        .project_id
        .as_deref()
        .and_then(|id| id.parse::<ProjectId>().ok());
    draft.section = record
        .section_id
        .as_deref()
        .and_then(|id| id.parse::<SectionId>().ok());
    draft.priority = priority_of(record.priority);
    draft.repeat.clone_from(&record.repeat);
    draft.repeat_block = record
        .repeat_block_start
        .zip(record.repeat_block_kind.as_deref().and_then(kind_of))
        .map(|(start_min, kind)| PreferredBlock { start_min, kind });
    Some(draft)
}

fn named(id: &impl ToString, name: &str) -> DetailsNamed {
    DetailsNamed {
        id: id.to_string(),
        name: name.to_owned(),
    }
}

/// The message for a task that disappeared under the modal.
fn gone(task_id: &str) -> String {
    tf("no task with id {}", &[&task_id])
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The controller's today, ISO.
    pub fn details_today(&self) -> String {
        self.run(|state| iso_date(state.shell.today()))
            .unwrap_or_default()
    }

    /// Opens the modal on a task: drops the app notice and returns the task,
    /// or `None` when it no longer exists (open nothing then).
    pub fn details_open(&self, id: String) -> Option<DetailsTaskRecord> {
        self.run(move |state| {
            let id = parse_task_id(&id)?;
            let today = state.shell.today();
            state
                .shell
                .open_details(id)
                .as_ref()
                .map(|task| DetailsTaskRecord::new(task, today))
        })
        .flatten()
    }

    /// The task as it stands, or `None`. Changes nothing.
    pub fn details_task(&self, id: String) -> Option<DetailsTaskRecord> {
        self.run(move |state| {
            let id = parse_task_id(&id)?;
            let today = state.shell.today();
            state
                .shell
                .details_task(id)
                .as_ref()
                .map(|task| DetailsTaskRecord::new(task, today))
        })
        .flatten()
    }

    /// Non-archived projects containing `query`, sorted by name.
    pub fn details_projects(&self, query: String) -> Vec<DetailsNamed> {
        self.run(move |state| {
            state
                .shell
                .controller
                .as_ref()
                .map_or_else(Vec::new, |controller| {
                    filtered_projects(controller, &query)
                        .into_iter()
                        .map(|project| named(&project.id, &project.name))
                        .collect()
                })
        })
        .unwrap_or_default()
    }

    /// The project's sections containing `query`, by position.
    pub fn details_sections(&self, project_id: String, query: String) -> Vec<DetailsNamed> {
        self.run(move |state| {
            let (Some(controller), Ok(project)) = (
                state.shell.controller.as_ref(),
                project_id.parse::<ProjectId>(),
            ) else {
                return Vec::new();
            };
            filtered_sections(controller, project, &query)
                .into_iter()
                .map(|section| named(&section.id, &section.name))
                .collect()
        })
        .unwrap_or_default()
    }

    /// People containing `query`, sorted by name.
    pub fn details_persons(&self, query: String) -> Vec<DetailsNamed> {
        self.run(move |state| {
            state
                .shell
                .controller
                .as_ref()
                .map_or_else(Vec::new, |controller| {
                    filtered_persons(controller, &query)
                        .into_iter()
                        .map(|person| named(&person.id, &person.name))
                        .collect()
                })
        })
        .unwrap_or_default()
    }

    /// A project's name, archived ones included.
    pub fn details_project_name(&self, id: String) -> Option<String> {
        self.run(move |state| {
            let id = id.parse::<ProjectId>().ok()?;
            state
                .shell
                .controller
                .as_ref()?
                .projects()
                .into_iter()
                .find(|project| project.id == id)
                .map(|project| project.name.clone())
        })
        .flatten()
    }

    /// A section's name.
    pub fn details_section_name(&self, id: String) -> Option<String> {
        self.run(move |state| {
            let id = id.parse::<SectionId>().ok()?;
            state
                .shell
                .controller
                .as_ref()?
                .sections()
                .into_iter()
                .find(|section| section.id == id)
                .map(|section| section.name.clone())
        })
        .flatten()
    }

    /// A person's name.
    pub fn details_person_name(&self, id: String) -> Option<String> {
        self.run(move |state| {
            let id = id.parse::<PersonId>().ok()?;
            state
                .shell
                .controller
                .as_ref()?
                .persons()
                .into_iter()
                .find(|person| person.id == id)
                .map(|person| person.name.clone())
        })
        .flatten()
    }

    /// Why the person picker may not open ("There is no one to delegate to. Add someone in People first."), or
    /// `None` when it may.
    pub fn details_person_picker_refusal(&self) -> Option<String> {
        self.run(|state| state.shell.open_details_person_picker().err())
            .unwrap_or_else(|| Some(STOPPED.to_owned()))
    }

    /// The Block picker's choices for the task: the saved templates' distinct
    /// start and kind pairs its kind may use, by start. Empty for a missing task.
    pub fn details_block_choices(&self, task_id: String) -> Vec<DetailsBlockChoice> {
        self.run(move |state| {
            let controller = state.shell.controller.as_ref()?;
            let task = controller.get(parse_task_id(&task_id)?)?;
            let templates: Vec<(Weekday, Vec<tally_core::TemplateBlock>)> = WEEKDAYS
                .into_iter()
                .filter_map(|day| Some((day, controller.template(day)?.to_vec())))
                .collect();
            let choices = block_choices(&templates, task.kind)
                .into_iter()
                .map(|pair| DetailsBlockChoice {
                    start_min: pair.start_min,
                    kind: kind_code(pair.kind).to_owned(),
                    label: pref_block_label(lang(), pair),
                    flexible: !templates
                        .iter()
                        .flat_map(|(_, blocks)| blocks)
                        .any(|entry| {
                            entry.start_min == pair.start_min
                                && entry.kind == pair.kind
                                && entry.flexibility == Flexibility::Committed
                        }),
                })
                .collect();
            Some(choices)
        })
        .flatten()
        .unwrap_or_default()
    }

    /// The line under the Repeat field for `input`, against the due date the
    /// field set shows (ISO, `None` when undated) and the controller's today.
    /// An untouched rule previews from the task's stored anchor. A missing
    /// task is not `ok`, with the not-found message.
    pub fn details_repeat_preview(
        &self,
        task_id: String,
        input: String,
        due: Option<String>,
    ) -> DetailsRepeatPreview {
        self.run(move |state| {
            let Some(task) = parse_task_id(&task_id).and_then(|id| state.shell.details_task(id))
            else {
                return DetailsRepeatPreview {
                    ok: false,
                    text: gone(&task_id),
                };
            };
            let original = task.recurrence.zip(task.recur_anchor);
            let due = due.as_deref().and_then(parse_iso);
            match repeat_preview(&input, due, state.shell.today(), original) {
                Ok(text) => DetailsRepeatPreview {
                    ok: true,
                    text: text.unwrap_or_default(),
                },
                Err(text) => DetailsRepeatPreview { ok: false, text },
            }
        })
        .unwrap_or_else(|| DetailsRepeatPreview {
            ok: false,
            text: STOPPED.to_owned(),
        })
    }

    /// Validates and dispatches the draft as one journal entry (the edit and
    /// any repeat change, `dispatch_group`). On `Saved` the list rows and
    /// Waiting are rebuilt and the list notice dropped: re-read snapshots.
    pub fn details_save(&self, draft: DetailsDraftRecord) -> DetailsSaveOutcome {
        self.run(move |state| {
            let Some(draft) = draft_of(&state.shell, &draft) else {
                return DetailsSaveOutcome::Refused {
                    message: gone(&draft.task_id),
                };
            };
            match state.shell.save_details(&draft) {
                DetailsSave::Saved => {
                    state.screens.list.clear_notice();
                    DetailsSaveOutcome::Saved
                }
                DetailsSave::Unchanged => DetailsSaveOutcome::Unchanged,
                DetailsSave::Refused(message) => DetailsSaveOutcome::Refused { message },
            }
        })
        .unwrap_or_else(|| DetailsSaveOutcome::Refused {
            message: STOPPED.to_owned(),
        })
    }

    /// Delegates the draft's task to `person_id`, saving a changed draft
    /// first. Returns the refusal, or `None` on success (rows, Waiting and
    /// the list notice as for [`Self::details_save`]).
    pub fn details_delegate(&self, draft: DetailsDraftRecord, person_id: String) -> Option<String> {
        self.run(move |state| {
            let Some(draft) = draft_of(&state.shell, &draft) else {
                return Some(gone(&draft.task_id));
            };
            let Ok(person) = person_id.parse::<PersonId>() else {
                return Some(tf("no person with id {}", &[&person_id]));
            };
            match state.shell.delegate_details(&draft, person) {
                Ok(()) => {
                    state.screens.list.clear_notice();
                    None
                }
                Err(message) => Some(message),
            }
        })
        .unwrap_or_else(|| Some(STOPPED.to_owned()))
    }
}

/// Natural-language, ISO or short-date text against `today` (ISO), as ISO.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_parse_date(input: String, today: String) -> Option<String> {
    parse_date(&input, parse_iso(&today)?).map(iso_date)
}

/// The short numeric date the fields show, from ISO; malformed input comes
/// back unchanged.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_format_date(date: String) -> String {
    parse_iso(&date).map_or(date, numeric_date)
}

/// A date as every other label names it ("tomorrow", "Fri", "12 Sep"), from
/// ISO dates; malformed input comes back unchanged.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_relative_date(date: String, today: String) -> String {
    match (parse_iso(&date), parse_iso(&today)) {
        (Some(d), Some(t)) => tally_viewmodel::i18n::relative_date(lang(), d, t),
        _ => date,
    }
}

/// The calendar's month title, from ISO.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_format_month_year(date: String) -> String {
    parse_iso(&date).map_or(date, tally_platform::locale::format_month_year)
}

/// When a task delegated on `today` (ISO) is chased by default, ISO.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_default_chase_date(today: String) -> String {
    parse_iso(&today).map_or(today, |today| iso_date(default_chase_date(today)))
}

const WEEKDAYS: [Weekday; 7] = [
    Weekday::Monday,
    Weekday::Tuesday,
    Weekday::Wednesday,
    Weekday::Thursday,
    Weekday::Friday,
    Weekday::Saturday,
    Weekday::Sunday,
];

/// The Repeat and Block field labels.
#[uniffi::export]
pub fn details_repeat_labels() -> DetailsRepeatLabels {
    DetailsRepeatLabels {
        repeat: t("Repeat").to_owned(),
        block: t("Block").to_owned(),
        no_block: t("No block").to_owned(),
    }
}

/// A stored preferred block's label ("15:00 Admin"), for a pair the Block
/// picker no longer offers; an unknown kind code names only the time.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_block_label(start_min: u16, kind: String) -> String {
    kind_of(&kind).map_or_else(
        || format!("{:02}:{:02}", start_min / 60, start_min % 60),
        |kind| pref_block_label(lang(), PreferredBlock { start_min, kind }),
    )
}

/// A title's inline markdown.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_parse_title(raw: String) -> Vec<BridgeSpan> {
    bridge_spans(&parse_title(&raw))
}

/// Notes' block markdown, as a flat table.
#[allow(clippy::needless_pass_by_value)]
#[uniffi::export]
pub fn details_parse_notes(raw: String) -> DetailsNotes {
    let mut blocks = Vec::new();
    let roots = flatten(&parse_notes(&raw), &mut blocks);
    DetailsNotes { blocks, roots }
}

#[cfg(test)]
#[path = "details_tests.rs"]
mod tests;
