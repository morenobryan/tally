//! Records and conversions more than one screen uses.
//!
//! Id formats are stable strings so Swift can keep them in `Identifiable`
//! models and hand them back:
//!
//! - tasks, projects, folders, sections, people: their ULID as text;
//! - sidebar rows: `"inbox"`, `"today"`, `"waiting"`, `"all"`,
//!   `"project:<ulid>"`, `"folder:<ulid>"`, `"heading:<n>"`;
//! - dates: ISO `YYYY-MM-DD`.

use tally_core::{BlockKind, Flexibility, FolderId, LocalDate, ProjectId, TaskId};
use tally_viewmodel::markdown::InlineSpan;
use tally_viewmodel::view_model::{SidebarItem, SidebarKind, ViewFilter};

/// One run of inline markdown, as `tally_viewmodel::markdown` parses it.
/// Mirrors Swift's `InlineSpanModel`.
#[allow(clippy::struct_excessive_bools, reason = "independent style flags")]
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeSpan {
    /// The visible text.
    pub text: String,
    /// Strong emphasis.
    pub bold: bool,
    /// Emphasis.
    pub italic: bool,
    /// Inline code.
    pub code: bool,
    /// Strikethrough.
    pub strike: bool,
    /// The link target, when the run is a link.
    pub link: Option<String>,
}

/// Converts parsed spans for the bridge.
pub fn bridge_spans(spans: &[InlineSpan]) -> Vec<BridgeSpan> {
    spans
        .iter()
        .map(|span| BridgeSpan {
            text: span.text.clone(),
            bold: span.style.bold,
            italic: span.style.italic,
            code: span.style.code,
            strike: span.style.strike,
            link: span.link.clone(),
        })
        .collect()
}

/// Kind of work a block holds (tally-core `BlockKind`). Day and Focus share
/// it; it is named apart from Swift's own types so the generated module never
/// collides with `TallyUI`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlanningBlockKind {
    /// Focused, uninterrupted work.
    Deep,
    /// Messages, requests, interruptions.
    Reactive,
    /// Small chores.
    Admin,
}

impl From<BlockKind> for PlanningBlockKind {
    fn from(kind: BlockKind) -> Self {
        match kind {
            BlockKind::Deep => Self::Deep,
            BlockKind::Reactive => Self::Reactive,
            BlockKind::Admin => Self::Admin,
        }
    }
}

/// Whether the planner may move a block (tally-core `Flexibility`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PlanningFlexibility {
    /// Fixed.
    Committed,
    /// May move.
    Flexible,
}

impl From<Flexibility> for PlanningFlexibility {
    fn from(flexibility: Flexibility) -> Self {
        match flexibility {
            Flexibility::Committed => Self::Committed,
            Flexibility::Flexible => Self::Flexible,
        }
    }
}

/// What a sidebar row is.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BridgeSidebarKind {
    /// The triage queue.
    Inbox,
    /// Due today or earlier.
    Today,
    /// Delegated and waiting.
    Waiting,
    /// Every open task.
    All,
    /// One project, by ULID.
    Project {
        /// The project's ULID.
        id: String,
    },
    /// One folder, by ULID; choosing it toggles its projects.
    Folder {
        /// The folder's ULID.
        id: String,
    },
    /// A non-clickable heading: "Projects" above the tree, "Ungrouped"
    /// above the projects in no folder.
    Heading,
}

/// One sidebar row, from `TaskListViewModel::sidebar`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeSidebarItem {
    /// Stable id (see the module docs).
    pub id: String,
    /// What choosing the row does.
    pub kind: BridgeSidebarKind,
    /// Display name.
    pub label: String,
    /// Open tasks the row covers; 0 hides the badge.
    pub count: u32,
    /// Chases due today or earlier; only the Waiting row uses it.
    pub due: u32,
    /// Open tasks past their due date or deadline; project rows only.
    pub overdue: u32,
    /// Open tasks waiting on someone; project rows only.
    pub waiting: u32,
    /// Icon reference, or `None` for no glyph.
    pub icon: Option<String>,
    /// 0 for fixed rows and folders, 1 for projects.
    pub depth: u8,
    /// Whether this folder's projects are hidden.
    pub collapsed: bool,
    /// Optional project colour, `#RRGGBB`.
    pub color: Option<String>,
}

/// Converts the view model's sidebar, numbering headings in order.
pub fn bridge_sidebar(items: &[SidebarItem]) -> Vec<BridgeSidebarItem> {
    let mut headings = 0_u32;
    items
        .iter()
        .map(|item| {
            let (id, kind) = match item.kind {
                SidebarKind::Inbox => ("inbox".to_owned(), BridgeSidebarKind::Inbox),
                SidebarKind::Today => ("today".to_owned(), BridgeSidebarKind::Today),
                SidebarKind::Waiting => ("waiting".to_owned(), BridgeSidebarKind::Waiting),
                SidebarKind::All => ("all".to_owned(), BridgeSidebarKind::All),
                SidebarKind::Project(id) => (
                    format!("project:{id}"),
                    BridgeSidebarKind::Project { id: id.to_string() },
                ),
                SidebarKind::Folder(id) => (
                    format!("folder:{id}"),
                    BridgeSidebarKind::Folder { id: id.to_string() },
                ),
                SidebarKind::Heading => {
                    let id = format!("heading:{headings}");
                    headings = headings.saturating_add(1);
                    (id, BridgeSidebarKind::Heading)
                }
            };
            BridgeSidebarItem {
                id,
                kind,
                label: item.label.clone(),
                count: item.count,
                due: item.due,
                overdue: item.overdue,
                waiting: item.waiting,
                icon: item.icon.clone(),
                depth: item.depth,
                collapsed: item.collapsed,
                color: item.color.clone(),
            }
        })
        .collect()
}

/// The sidebar id of the row matching `filter`.
pub fn filter_sidebar_id(filter: ViewFilter) -> String {
    match filter {
        ViewFilter::All => "all".to_owned(),
        ViewFilter::Inbox => "inbox".to_owned(),
        ViewFilter::Today => "today".to_owned(),
        ViewFilter::Waiting => "waiting".to_owned(),
        ViewFilter::Project(id) => format!("project:{id}"),
    }
}

/// Parses a sidebar id. Headings and malformed ids choose nothing.
pub fn parse_sidebar_id(id: &str) -> Option<SidebarKind> {
    match id {
        "inbox" => Some(SidebarKind::Inbox),
        "today" => Some(SidebarKind::Today),
        "waiting" => Some(SidebarKind::Waiting),
        "all" => Some(SidebarKind::All),
        _ => match id.split_once(':') {
            Some(("project", project)) => {
                project.parse::<ProjectId>().ok().map(SidebarKind::Project)
            }
            Some(("folder", folder)) => folder.parse::<FolderId>().ok().map(SidebarKind::Folder),
            _ => None,
        },
    }
}

/// Parses a task ULID.
pub fn parse_task_id(id: &str) -> Option<TaskId> {
    id.parse().ok()
}

/// Formats a date as ISO `YYYY-MM-DD`.
pub fn iso_date(date: LocalDate) -> String {
    date.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_ids_round_trip() {
        let project = ProjectId::new();
        let folder = FolderId::new();
        for kind in [
            SidebarKind::Inbox,
            SidebarKind::Today,
            SidebarKind::Waiting,
            SidebarKind::All,
            SidebarKind::Project(project),
            SidebarKind::Folder(folder),
        ] {
            let item = SidebarItem {
                kind,
                label: String::new(),
                count: 0,
                due: 0,
                overdue: 0,
                waiting: 0,
                icon: None,
                depth: 0,
                collapsed: false,
                color: None,
            };
            let id = bridge_sidebar(std::slice::from_ref(&item))[0].id.clone();
            assert_eq!(parse_sidebar_id(&id), Some(kind), "{id}");
            if let Some(filter) = kind.filter() {
                assert_eq!(filter_sidebar_id(filter), id);
            }
        }
        assert_eq!(parse_sidebar_id("heading:0"), None);
        assert_eq!(parse_sidebar_id("project:nope"), None);
    }

    #[test]
    fn dates_are_iso() {
        assert_eq!(iso_date(jiff::civil::date(2026, 12, 4)), "2026-12-04");
    }
}
