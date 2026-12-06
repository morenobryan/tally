//! Management orchestration over a stored vault: the panel's lists, the
//! id-only entry points, the `ManagementEdit` dispatch with its refusals and
//! the list side effects of a key.

use super::*;
use crate::test_support::stored_controller;
use crate::view_model::{ManagementMode, ViewFilter};
use tally_core::test_support::date;
use tally_core::{Change, Command, FolderId, IconTarget, PersonId, ProjectId, SectionId};

fn shell(dir: &tempfile::TempDir) -> Shell {
    let mut app = Shell::new(Some(stored_controller(dir)), date(2026, 11, 25));
    app.refresh_rows();
    app
}

fn dispatch(app: &mut Shell, command: Command) -> Change {
    app.controller.as_mut().unwrap().dispatch(command).unwrap()
}

fn project(app: &mut Shell, name: &str) -> ProjectId {
    match dispatch(app, Command::CreateProject { name: name.into() }) {
        Change::ProjectCreated(id) => id,
        other => panic!("{other:?}"),
    }
}

fn folder(app: &mut Shell, name: &str) -> FolderId {
    match dispatch(app, Command::CreateFolder { name: name.into() }) {
        Change::FolderCreated(id) => id,
        other => panic!("{other:?}"),
    }
}

fn section(app: &mut Shell, project: ProjectId, name: &str) -> SectionId {
    match dispatch(
        app,
        Command::CreateSection {
            project,
            name: name.into(),
        },
    ) {
        Change::SectionCreated(id) => id,
        other => panic!("{other:?}"),
    }
}

#[test]
fn lists_hold_active_projects_by_lowercase_name_with_folder_names_and_sections() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let zeta = project(&mut app, "zeta");
    let alpha = project(&mut app, "Alpha");
    let gone = project(&mut app, "beta");
    let life = folder(&mut app, "Life");
    let work = folder(&mut app, "Work");
    dispatch(
        &mut app,
        Command::SetProjectFolder {
            project: zeta,
            folder: Some(life),
        },
    );
    let ops = section(&mut app, alpha, "Ops");
    section(&mut app, gone, "Hidden");
    dispatch(&mut app, Command::ArchiveProject(gone));
    dispatch(
        &mut app,
        Command::SetIcon {
            target: IconTarget::Section(ops),
            icon: Some("tabler:bolt".into()),
        },
    );
    dispatch(
        &mut app,
        Command::CreatePerson {
            name: "Priya".into(),
            handle: None,
        },
    );

    let lists = app.management_lists();

    let names: Vec<_> = lists.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Alpha", "zeta"], "archived projects are left out");
    assert_eq!(lists.projects[0].folder, None);
    assert_eq!(lists.projects[0].folder_name, None);
    assert_eq!(lists.projects[1].folder, Some(life));
    assert_eq!(lists.projects[1].folder_name.as_deref(), Some("Life"));
    let folders: Vec<_> = lists.folders.iter().map(|f| f.id).collect();
    assert_eq!(folders, [life, work]);
    let groups: Vec<_> = lists
        .section_groups
        .iter()
        .map(|g| (g.project, g.project_name.as_str(), g.sections.len()))
        .collect();
    assert_eq!(groups, [(alpha, "Alpha", 1), (zeta, "zeta", 0)]);
    assert_eq!(lists.section_groups[0].sections[0].name, "Ops");
    assert_eq!(
        lists.section_groups[0].sections[0].icon.as_deref(),
        Some("tabler:bolt")
    );
    assert_eq!(lists.people.len(), 1);
    assert_eq!(lists.people[0].name, "Priya");
}

#[test]
fn rename_entry_points_look_up_the_current_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let work = project(&mut app, "Work");
    let life = folder(&mut app, "Life");

    app.open_project_rename(work);
    assert_eq!(app.management.mode, ManagementMode::Projects);
    assert_eq!(app.management.renaming_project, Some(work));
    assert_eq!(app.management.input, "Work");

    app.management.open_folders();
    app.start_folder_rename(life);
    assert_eq!(app.management.renaming, Some(life));
    assert_eq!(app.management.input, "Life");

    // Unknown ids change nothing.
    app.management.close();
    app.open_project_rename(ProjectId::new());
    assert!(!app.management.is_open());
    app.management.open_folders();
    app.start_folder_rename(FolderId::new());
    assert_eq!(app.management.renaming, None);
    assert_eq!(app.management.input, "");
}

fn person(app: &mut Shell, name: &str) -> PersonId {
    match dispatch(
        app,
        Command::CreatePerson {
            name: name.into(),
            handle: None,
        },
    ) {
        Change::PersonCreated(id) => id,
        other => panic!("{other:?}"),
    }
}

#[test]
fn people_rows_count_their_waiting_tasks_and_section_rows_their_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let priya = person(&mut app, "Priya");
    let sam = person(&mut app, "Sam");
    let work = project(&mut app, "Work");
    let ops = section(&mut app, work, "Ops");
    for title in ["send deck", "send report"] {
        let Change::Captured(task) = dispatch(&mut app, Command::Capture(title.into())) else {
            unreachable!()
        };
        dispatch(
            &mut app,
            Command::Delegate {
                id: task,
                person: priya,
                chase_on: None,
            },
        );
    }
    let Change::Captured(task) = dispatch(&mut app, Command::Capture("patch".into())) else {
        unreachable!()
    };
    dispatch(
        &mut app,
        Command::AssignProject {
            id: task,
            project: Some(work),
        },
    );
    dispatch(
        &mut app,
        Command::AssignSection {
            id: task,
            section: Some(ops),
        },
    );

    let lists = app.management_lists();
    let waiting = |id| lists.people.iter().find(|p| p.id == id).unwrap().waiting;
    assert_eq!((waiting(priya), waiting(sam)), (2, 0));
    assert_eq!(lists.section_groups[0].sections[0].tasks, 1);
}

#[test]
fn person_and_section_entry_points_rename_move_and_gate_deletes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let priya = person(&mut app, "Priya");
    let work = project(&mut app, "Work");
    let first = section(&mut app, work, "First");
    let second = section(&mut app, work, "Second");

    app.management.open_people();
    app.start_person_rename(priya);
    assert_eq!(app.management.renaming_person, Some(priya));
    assert_eq!(app.management.input, "Priya");
    app.start_person_rename(PersonId::new());
    assert_eq!(
        app.management.renaming_person,
        Some(priya),
        "unknown id changes nothing"
    );

    app.management.open_sections();
    app.start_section_rename(second);
    assert_eq!(app.management.renaming_section, Some(second));
    assert_eq!(app.management.input, "Second");

    app.manage_edit(ManagementEdit::MoveSection {
        id: second,
        up: true,
    })
    .unwrap();
    let names: Vec<String> = app.management_lists().section_groups[0]
        .sections
        .iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(names, ["Second", "First"]);

    app.request_section_delete(first);
    assert_eq!(app.management.section_confirm, Some(first));
    let action = app.handle_management_key(ManagementKey::Confirm);
    assert_eq!(action, Some(ManagementAction::Changed));
    assert_eq!(app.management_lists().section_groups[0].sections.len(), 1);

    app.request_person_delete(priya);
    assert_eq!(app.management.person_confirm, Some(priya));
    assert_eq!(
        app.handle_management_key(ManagementKey::Enter),
        Some(ManagementAction::Changed),
        "a bare return cancels"
    );
    assert_eq!(app.management_lists().people.len(), 1);
}

#[test]
fn the_archive_confirmation_counts_open_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let work = project(&mut app, "Work");
    app.management.request_archive(work);
    assert_eq!(app.management_confirm_open_tasks(), 0);
    let controller = app.controller.as_mut().unwrap();
    for title in ["one", "two", "three"] {
        let tally_core::Change::Captured(id) = controller
            .dispatch(tally_core::Command::Capture(title.into()))
            .unwrap()
        else {
            unreachable!()
        };
        controller
            .dispatch(tally_core::Command::AssignProject {
                id,
                project: Some(work),
            })
            .unwrap();
        if title == "three" {
            controller.dispatch(tally_core::Command::Drop(id)).unwrap();
        }
    }
    assert_eq!(app.management_confirm_open_tasks(), 2);
}

#[test]
fn the_archive_confirmation_names_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let work = project(&mut app, "Work");
    app.management.request_archive(work);
    assert_eq!(app.management_confirm_name().as_deref(), Some("Work"));
    app.management.request_archive(ProjectId::new());
    assert_eq!(app.management_confirm_name(), None);
}

#[test]
fn edits_dispatch_refresh_the_sidebar_and_report_refusals_inline() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let work = project(&mut app, "Work");
    let life = folder(&mut app, "Life");
    let later = folder(&mut app, "Later");
    app.management.open_projects();

    app.manage_edit(ManagementEdit::SetProjectColor {
        project: work,
        color: Some("#B4552C".into()),
    })
    .unwrap();
    assert_eq!(
        app.management_lists().projects[0].color.as_deref(),
        Some("#B4552C")
    );
    let sidebar = app
        .view_model
        .sidebar
        .iter()
        .find(|item| item.label == "Work")
        .unwrap();
    assert_eq!(
        sidebar.color.as_deref(),
        Some("#B4552C"),
        "the sidebar refreshed"
    );

    let refused = app
        .manage_edit(ManagementEdit::SetProjectColor {
            project: work,
            color: Some("red".into()),
        })
        .unwrap_err();
    assert_eq!(app.management.error.as_deref(), Some(refused.as_str()));
    assert!(!refused.starts_with("could not"), "unprefixed: {refused}");

    app.manage_edit(ManagementEdit::MoveFolder {
        id: later,
        position: 0,
    })
    .unwrap();
    assert!(app.management.error.is_none(), "success clears the error");
    let order: Vec<_> = app
        .management_lists()
        .folders
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(order, [later, life]);
    // The controller clamps a position past the end.
    app.manage_edit(ManagementEdit::MoveFolder {
        id: later,
        position: 9,
    })
    .unwrap();
    let order: Vec<_> = app
        .management_lists()
        .folders
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(order, [life, later]);

    app.open_folder_picker_for_test(work);
    app.file_project(work, Some(life)).unwrap();
    assert_eq!(
        app.management.folder_picker, None,
        "choosing closes the chooser"
    );
    assert_eq!(
        app.management_lists().projects[0].folder_name.as_deref(),
        Some("Life")
    );

    app.management.folder_confirm = Some(life);
    app.delete_folder(life).unwrap();
    assert_eq!(app.management.folder_confirm, None);
    let lists = app.management_lists();
    assert_eq!(lists.folders.len(), 1);
    assert_eq!(
        lists.projects[0].folder, None,
        "its projects become unfiled"
    );

    let missing = app
        .manage_edit(ManagementEdit::DeleteFolder(FolderId::new()))
        .unwrap_err();
    assert_eq!(app.management.error.as_deref(), Some(missing.as_str()));
}

#[test]
fn assigning_an_icon_remembers_it_closes_the_picker_and_sets_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let work = project(&mut app, "Work");
    app.management.open_icon_picker(IconTarget::Project(work));

    app.assign_icon(IconTarget::Project(work), Some("tabler:star".into()))
        .unwrap();

    assert!(app.management.icon_picker.is_none());
    assert_eq!(app.management.recents, ["tabler:star"]);
    assert_eq!(
        app.management_lists().projects[0].icon.as_deref(),
        Some("tabler:star")
    );

    app.management.open_icon_picker(IconTarget::Project(work));
    app.assign_icon(IconTarget::Project(work), None).unwrap();
    assert_eq!(app.management_lists().projects[0].icon, None);
    assert_eq!(
        app.management.recents,
        ["tabler:star"],
        "clearing is not a recent"
    );
}

#[test]
fn creating_a_project_by_key_filters_the_list_to_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    app.notice = Some("Undid: something".into());
    app.management.open_projects();
    app.management.set_input("Garden");

    let action = app.handle_management_key(ManagementKey::Enter);

    let Some(ManagementAction::Created(ManagementCreated::Project(id))) = action else {
        panic!("{action:?}");
    };
    assert_eq!(app.view_model.view_filter, ViewFilter::Project(id));
    assert!(!app.management.is_open());
    assert_eq!(app.notice, None, "a management key clears the app notice");
}

#[test]
fn archiving_the_filtered_project_clears_the_filter() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let work = project(&mut app, "Work");
    let home = project(&mut app, "Home");
    app.refresh_rows();
    app.view_model.view_filter = ViewFilter::Project(work);

    app.management.request_archive(work);
    assert_eq!(
        app.handle_management_key(ManagementKey::Confirm),
        Some(ManagementAction::Archived(work))
    );
    assert_eq!(app.view_model.view_filter, ViewFilter::All);
    assert!(
        !app.view_model
            .sidebar
            .iter()
            .any(|item| item.label == "Work"),
        "the sidebar drops the archived project"
    );

    // Archiving another project keeps the filter.
    app.view_model.view_filter = ViewFilter::Project(home);
    let third = project(&mut app, "Third");
    app.management.request_archive(third);
    app.handle_management_key(ManagementKey::Confirm);
    assert_eq!(app.view_model.view_filter, ViewFilter::Project(home));
}

#[test]
fn redoing_an_archive_clears_a_filter_pointing_at_that_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = shell(&dir);
    let work = project(&mut app, "Work");
    app.refresh_rows();
    app.management.request_archive(work);
    assert_eq!(
        app.handle_management_key(ManagementKey::Confirm),
        Some(ManagementAction::Archived(work))
    );
    assert!(app.undo(), "the archive is undoable");
    // The project is back; the person filters on it, then redoes the archive.
    app.view_model.view_filter = ViewFilter::Project(work);
    app.refresh_rows();
    assert!(app.redo());
    assert_eq!(
        app.view_model.view_filter,
        ViewFilter::All,
        "the list must not stay on an archived project"
    );
}

#[test]
fn entering_day_or_triage_closes_the_panel_and_a_pending_rename() {
    for enter in [Shell::show_day, Shell::toggle_triage] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = shell(&dir);
        let work = project(&mut app, "Work");
        app.open_project_rename(work);
        enter(&mut app);
        assert!(!app.management.is_open());
        assert_eq!(app.management.renaming_project, None);
    }
}

impl Shell {
    fn open_folder_picker_for_test(&mut self, project: ProjectId) {
        self.management.open_folder_picker(project);
        assert_eq!(self.management.folder_picker, Some(project));
    }
}
