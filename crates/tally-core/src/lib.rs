#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

//! Pure domain logic for Tally: tasks, capture grammar, calendar math, the
//! in-memory index, and the command controller.
//!
//! This crate performs no IO. Time and persistence are injected through ports,
//! which keeps every rule testable without a clock, a database, or a display.

pub mod calendar;
pub mod calendar_events;
pub mod capture;
pub mod controller;
pub mod day;
pub mod entities;
pub mod error;
pub mod held;
pub mod ids;
pub mod index;
mod journal;
pub mod key;
pub mod planner;
pub mod ports;
pub mod query;
pub mod recurrence;
pub mod search;
pub mod task;
pub mod time;
pub mod undo;
pub mod wip;

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use calendar::{add_working_days, is_working_day, parse_weekday};
pub use calendar_events::{
    CALENDAR_PREFS_KEY, CalendarEvent, CalendarPrefs, CalendarRef, DayEvents, Placement, place,
};
pub use capture::{
    CaptureDraft, CaptureParse, NameResolver, Resolved, parse_capture, parse_capture_in,
    parse_date_input,
};
pub use controller::{Change, Command, Controller, ControllerSeed, UndoOutcome};
pub use day::{
    Block, BlockId, BlockKind, Flexibility, HeldId, HeldItem, PreferredBlockFit, ProposedAction,
    TemplateBlock, blocks_overlap, default_template,
};
pub use entities::{
    Folder, FolderId, IconTarget, MAX_NAME_GRAPHEMES, Person, PersonId, Project, ProjectId,
    ProjectMeta, Section, SectionId, validate_color, validate_icon, validate_name,
};
pub use error::DomainError;
pub use held::{ExpireHeldError, HELD_MAX, HeldResolution, SwapPreview, should_hold};
pub use ids::TaskId;
pub use index::TaskIndex;
pub use key::{KeyError, KeyProvider};
pub use planner::{
    BlockProposal, DayProposal, ProposalItem, ScoredTask, explain, find_slot, next_fit, propose,
    score_task, sort_key, task_fits,
};
pub use ports::{Event, EventKind, SinkError, TaskSink};
pub use query::Query;
pub use recurrence::{PreferredBlock, Recurrence, WeekdaySet, parse_rule};
pub use task::{
    Kind, MAX_NOTES_GRAPHEMES, MAX_TITLE_GRAPHEMES, Priority, State, Task, default_chase_date,
};
pub use time::{Clock, LocalDate, SystemClock, Timestamp, week_days, week_start};
pub use undo::{UNDO_LIMIT, UndoEntry, UndoId, UndoOp};
pub use wip::{WIP_CAP_DEFAULT, WipCap, can_start, parse_stored_cap, settings_key, started_count};

#[cfg(any(test, feature = "test-support"))]
pub use time::FixedClock;
