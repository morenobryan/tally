//! The pure model behind dragging a task onto a sidebar project: which rows
//! accept a drop and which command a drop dispatches.

use crate::i18n::tf;
use crate::markdown::InlineSpan;
use crate::view_model::SidebarKind;
use tally_core::{Command, ProjectId, Task, TaskId};

/// The payload carried while a task row is dragged.
#[derive(Debug, Clone)]
pub(crate) struct DraggedTask {
    /// The task being dragged.
    pub(crate) id: TaskId,
    /// The task's title, pre-parsed for the drag preview.
    pub(crate) title_spans: Vec<InlineSpan>,
}

/// Where a dragged task can land.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropTarget {
    /// A project; the task is filed into it.
    Project(ProjectId),
    /// The inbox; the task is removed from its project.
    Inbox,
}

/// Maps a sidebar row to a drop target; only Project and Inbox accept drops.
pub(crate) const fn drop_target(kind: SidebarKind) -> Option<DropTarget> {
    match kind {
        SidebarKind::Project(id) => Some(DropTarget::Project(id)),
        SidebarKind::Inbox => Some(DropTarget::Inbox),
        SidebarKind::Today
        | SidebarKind::Waiting
        | SidebarKind::All
        | SidebarKind::Folder(_)
        | SidebarKind::Heading => None,
    }
}

/// The command a drop dispatches, or None when the task is gone or already there.
pub(crate) fn drop_command(task: Option<&Task>, target: DropTarget) -> Option<Command> {
    let task = task?;
    let project = match target {
        DropTarget::Project(id) => Some(id),
        DropTarget::Inbox => None,
    };
    (task.project_id != project).then_some(Command::AssignProject {
        id: task.id,
        project,
    })
}

/// The notice after a drop on Inbox removed a task from `previous_project`. Inbox lists only `State::Inbox` tasks, so an
/// active task leaves its project view without appearing in Inbox.
pub(crate) fn inbox_drop_notice(previous_project: &str) -> String {
    tf(
        "Removed from {}; still open under All",
        &[&previous_project],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tally_core::FolderId;
    use tally_core::test_support::ts;

    fn task_in(project: Option<ProjectId>) -> Task {
        let mut task = Task::new("Write report", ts(0)).expect("valid title");
        task.project_id = project;
        task
    }

    #[test]
    fn only_projects_and_inbox_accept_drops() {
        let project = ProjectId::new();
        assert_eq!(
            drop_target(SidebarKind::Project(project)),
            Some(DropTarget::Project(project))
        );
        assert_eq!(drop_target(SidebarKind::Inbox), Some(DropTarget::Inbox));
        for kind in [
            SidebarKind::Today,
            SidebarKind::Waiting,
            SidebarKind::All,
            SidebarKind::Folder(FolderId::new()),
            SidebarKind::Heading,
        ] {
            assert_eq!(drop_target(kind), None);
        }
    }

    #[test]
    fn dropping_on_another_project_assigns_it() {
        let (a, b) = (ProjectId::new(), ProjectId::new());
        let task = task_in(Some(a));
        assert_eq!(
            drop_command(Some(&task), DropTarget::Project(b)),
            Some(Command::AssignProject {
                id: task.id,
                project: Some(b)
            })
        );
    }

    #[test]
    fn dropping_on_inbox_clears_the_project() {
        let task = task_in(Some(ProjectId::new()));
        assert_eq!(
            drop_command(Some(&task), DropTarget::Inbox),
            Some(Command::AssignProject {
                id: task.id,
                project: None
            })
        );
    }

    #[test]
    fn dropping_where_the_task_already_is_does_nothing() {
        let a = ProjectId::new();
        assert_eq!(
            drop_command(Some(&task_in(Some(a))), DropTarget::Project(a)),
            None
        );
        assert_eq!(drop_command(Some(&task_in(None)), DropTarget::Inbox), None);
    }

    #[test]
    fn dropping_a_missing_task_does_nothing() {
        assert_eq!(
            drop_command(None, DropTarget::Project(ProjectId::new())),
            None
        );
    }

    #[test]
    fn inbox_notice_names_the_previous_project() {
        assert_eq!(
            inbox_drop_notice("Home"),
            "Removed from Home; still open under All"
        );
    }
}
