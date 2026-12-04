//! GPUI widgets. Business decisions live in the view model, not here.

mod calendar;
mod capture_overlay;
mod controls;
mod day;
mod details;
pub(crate) mod drag_preview;
mod focus;
pub(crate) mod icons;
mod management;
pub(crate) mod markdown;
mod overview;
mod shortcuts;
mod sidebar;
mod task_list;
pub(crate) mod text_field;
pub(crate) mod theme;
mod triage;
mod waiting;

pub(crate) use calendar::calendar_screen;
pub(crate) use capture_overlay::{CaptureEvent, CaptureOverlayView};
#[cfg(test)]
pub(crate) use details::DetailsField;
pub(crate) use focus::focus_screen;
pub(crate) use overview::overview_screen;
pub(crate) use task_list::TaskListView;
#[cfg(test)]
pub(crate) use task_list::named_screen_notice;
pub(crate) use theme::ThemeMode;
pub(crate) use waiting::waiting_screen;
