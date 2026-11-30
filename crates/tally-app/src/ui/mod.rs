//! GPUI widgets. Business decisions live in the view model, not here.

mod capture_overlay;
mod day;
mod management;
mod sidebar;
mod task_list;
mod theme;
mod triage;

pub(crate) use capture_overlay::{CaptureEvent, CaptureOverlayView};
pub(crate) use task_list::TaskListView;
