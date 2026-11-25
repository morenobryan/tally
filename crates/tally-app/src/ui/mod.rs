//! GPUI widgets. Business decisions live in the view model, not here.

mod capture_overlay;
mod task_list;
mod theme;

pub(crate) use capture_overlay::CaptureOverlayView;
pub(crate) use task_list::TaskListView;
