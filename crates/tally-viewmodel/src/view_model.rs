//! The task list's testable behaviour: filtering, selection, and commands.
//!
//! The window owns widgets and keystrokes; everything that decides *what*
//! happens lives here so it can be tested without a window.
//!
//! Each screen keeps its view model in its own child module; this module
//! re-exports their public items so callers keep one import path.

mod day;
mod focus;
mod list;
mod management;
mod shared;
#[cfg(test)]
mod test_support;
mod triage;
mod waiting;
mod week;

pub use crate::day_events::{BlockEvent, DayEventRow, GapEvent};
pub use day::{
    BLOCK_NUDGE_MIN, DAY_FOOTER_HINTS, DayAction, DayBlockRow, DayItemRow, DayKey, DayTimeline,
    DayViewModel, HELD_FOOTER_HINTS, HeldCost, HeldPreviewRow, HeldRow, day_key_for,
    day_key_for_unplanned,
};
pub use focus::{
    FOCUS_FOOTER_HINTS, FocusAction, FocusBlock, FocusItem, FocusKey, FocusProjectRow,
    FocusSection, FocusViewModel, ProjectPicker, focus_key_for,
};
pub use list::{
    DelegatePickerKey, DueTone, HeadingRow, SidebarItem, SidebarKind, TaskListRow,
    TaskListViewModel, ViewAction, ViewFilter, ViewKey,
};
pub use management::{
    Confirm, IconPicker, ManagementAction, ManagementCreated, ManagementKey, ManagementMode,
    ManagementViewModel,
};
pub use shared::{
    capture_preview, filtered_persons, filtered_projects, filtered_sections, priority_label,
    recurred_notice,
};
pub use triage::{Picker, TriageAction, TriageInput, TriageKey, TriageViewModel, route_triage_key};
pub use waiting::{
    WAITING_FOOTER_HINTS, WaitingAction, WaitingKey, WaitingPersonCount, WaitingRow,
    WaitingViewModel, waiting_key_for,
};
pub use week::{StripDay, WeekBar, WeekColumn, WeekStrip};
