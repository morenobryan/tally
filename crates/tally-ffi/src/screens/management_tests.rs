//! Tests for the management exports over seeded temporary dev vaults, driven
//! the way the Swift adapter drives them.

use super::*;
use crate::session::tests::open_seeded;

fn open() -> (tempfile::TempDir, TallySession) {
    open_seeded(40)
}

fn list_filter(session: &TallySession) -> Option<String> {
    session.list_snapshot(0).active_sidebar_id
}

#[test]
fn the_snapshot_lists_seeded_projects_sections_and_people() {
    let (_dir, session) = open();
    let snap = session.management_snapshot();
    assert_eq!(snap.mode, ManagementPanelMode::Closed);
    assert_ne!(snap.projects.len(), 0);
    let names: Vec<String> = snap
        .projects
        .iter()
        .map(|p| p.name.to_lowercase())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "projects sorted by lowercase name");
    assert_eq!(snap.section_groups.len(), snap.projects.len());
    assert!(snap.section_groups.iter().all(|g| !g.sections.is_empty()));
    assert_ne!(snap.people.len(), 0);
    assert!(snap.projects.iter().all(|p| p.folder_name.is_none()));
}

#[test]
fn creating_a_project_by_enter_closes_and_filters_the_list() {
    let (_dir, session) = open();
    let snap = session.management_open_projects();
    assert_eq!(snap.mode, ManagementPanelMode::Projects);
    session.management_set_input("Garden".into());

    let result = session.management_handle_key(ManagementPanelKey::Enter);

    let Some(ManagementOutcome::CreatedProject { id }) = result.outcome else {
        panic!("{:?}", result.outcome);
    };
    assert_eq!(result.snapshot.mode, ManagementPanelMode::Closed);
    assert!(result.snapshot.projects.iter().any(|p| p.id == id));
    assert_eq!(list_filter(&session), Some(format!("project:{id}")));
}

#[test]
fn reopening_the_projects_tab_after_a_create_keeps_the_new_filter() {
    // The Swift model reopens the tab after a create so the field stays open.
    let (_dir, session) = open();
    session.management_open_projects();
    session.management_set_input("Garden".into());
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    let Some(ManagementOutcome::CreatedProject { id }) = result.outcome else {
        panic!("{:?}", result.outcome);
    };
    let reopened = session.management_open_projects();
    assert_eq!(reopened.mode, ManagementPanelMode::Projects);
    assert_eq!(reopened.input, "");
    assert!(reopened.projects.iter().any(|p| p.id == id));
    assert_eq!(list_filter(&session), Some(format!("project:{id}")));
}

#[test]
fn a_duplicate_keeps_the_input_and_editing_clears_the_error() {
    let (_dir, session) = open();
    let existing = session.management_snapshot().projects[0].name.clone();
    session.management_open_projects();
    session.management_set_input(existing.to_uppercase());
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    assert_eq!(result.outcome, None);
    assert!(result.snapshot.error.is_some());
    assert_eq!(result.snapshot.input, existing.to_uppercase());

    let snap = session.management_set_input("Fresh".into());
    assert_eq!(snap.error, None);
}

#[test]
fn rename_by_id_loads_the_name_and_escape_steps_back() {
    let (_dir, session) = open();
    let project = session.management_snapshot().projects[0].clone();
    let snap = session.management_open_project_rename(project.id.clone());
    assert_eq!(snap.renaming_project.as_deref(), Some(project.id.as_str()));
    assert_eq!(snap.input, project.name);

    let result = session.management_handle_key(ManagementPanelKey::Escape);
    assert_eq!(result.outcome, Some(ManagementOutcome::Closed));
    assert_eq!(result.snapshot.renaming_project, None);

    // Folders: create, rename by id, escape cancels the rename first.
    session.management_open_folders();
    session.management_set_input("Life".into());
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    assert!(matches!(
        result.outcome,
        Some(ManagementOutcome::CreatedFolder { .. })
    ));
    let folder = result.snapshot.folders[0].id.clone();
    session.management_open_folders();
    let snap = session.management_start_rename(folder.clone());
    assert_eq!(snap.renaming_folder.as_deref(), Some(folder.as_str()));
    assert_eq!(snap.input, "Life");
    let result = session.management_handle_key(ManagementPanelKey::Escape);
    assert_eq!(result.outcome, Some(ManagementOutcome::Changed));
    assert_eq!(result.snapshot.renaming_folder, None);
    assert_eq!(result.snapshot.mode, ManagementPanelMode::Folders);
    // Unparseable ids change nothing.
    let snap = session.management_start_rename("nope".into());
    assert_eq!(snap.renaming_folder, None);
}

#[test]
fn row_edits_file_move_delete_colour_and_icon() {
    let (_dir, session) = open();
    for name in ["Life", "Later"] {
        session.management_open_folders();
        session.management_set_input(name.into());
        session.management_handle_key(ManagementPanelKey::Enter);
    }
    let snap = session.management_open_projects();
    let project = snap.projects[0].id.clone();
    let life = snap.folders[0].id.clone();
    let later = snap.folders[1].id.clone();

    let snap = session.management_open_folder_picker(project.clone());
    assert_eq!(snap.folder_picker.as_deref(), Some(project.as_str()));
    let snap = session.management_file_project(project.clone(), Some(life.clone()));
    assert_eq!(snap.folder_picker, None);
    assert_eq!(snap.projects[0].folder_name.as_deref(), Some("Life"));
    let sidebar = session.list_snapshot(0).sidebar;
    assert!(
        sidebar
            .iter()
            .any(|item| item.id == format!("folder:{life}"))
    );

    let snap = session.management_move_folder(later.clone(), 0);
    let order: Vec<_> = snap.folders.iter().map(|f| f.id.clone()).collect();
    assert_eq!(order, [later, life.clone()]);

    let snap = session.management_request_folder_delete(life.clone());
    assert_eq!(snap.folder_confirm.as_deref(), Some(life.as_str()));
    let snap = session.management_cancel_folder_delete();
    assert_eq!(snap.folder_confirm, None);
    session.management_request_folder_delete(life.clone());
    let snap = session.management_delete_folder(life);
    assert_eq!(snap.folder_confirm, None);
    assert_eq!(snap.folders.len(), 1);
    assert_eq!(snap.projects[0].folder, None);

    let snap = session.management_set_project_color(project.clone(), Some("#42647F".into()));
    assert_eq!(snap.projects[0].color.as_deref(), Some("#42647F"));
    assert_eq!(snap.error, None);
    let snap = session.management_set_project_color(project.clone(), Some("blue".into()));
    assert!(snap.error.is_some(), "an invalid colour is refused inline");

    let target = ManagementIconRef::Project { id: project };
    let snap = session.management_open_icon_picker(target.clone());
    assert_eq!(
        snap.icon_picker.as_ref().map(|p| p.target.clone()),
        Some(target.clone())
    );
    session.management_icon_query_append("st".into());
    let snap = session.management_icon_move(1, 1, 16, 40);
    let picker = snap.icon_picker.unwrap();
    assert_eq!(picker.query, "st");
    assert_eq!(picker.selected, 17);
    let snap = session.management_icon_query_backspace();
    assert_eq!(snap.icon_picker.as_ref().unwrap().query, "s");
    assert_eq!(snap.icon_picker.as_ref().unwrap().selected, 0);
    let snap = session.management_set_icon_category(Some("Animals".into()));
    assert_eq!(
        snap.icon_picker.as_ref().unwrap().category.as_deref(),
        Some("Animals")
    );
    let snap = session.management_assign_icon(target, Some("tabler:star".into()));
    assert!(snap.icon_picker.is_none());
    assert_eq!(snap.recents, ["tabler:star"]);
    assert_eq!(snap.projects[0].icon.as_deref(), Some("tabler:star"));
}

#[test]
fn archive_confirmation_names_the_project_and_clears_the_filter() {
    let (_dir, session) = open();
    let project = session.management_snapshot().projects[0].clone();
    session.list_choose_sidebar(format!("project:{}", project.id));
    assert_eq!(
        list_filter(&session),
        Some(format!("project:{}", project.id))
    );

    let snap = session.management_request_archive(project.id.clone());
    let confirm = snap.confirm.unwrap();
    assert_eq!(confirm.name.as_deref(), Some(project.name.as_str()));

    // A bare return cancels: confirmations default to Cancel.
    let cancelled = session.management_handle_key(ManagementPanelKey::Enter);
    assert!(cancelled.snapshot.confirm.is_none());
    assert!(
        cancelled
            .snapshot
            .projects
            .iter()
            .any(|p| p.id == project.id)
    );
    session.management_request_archive(project.id.clone());

    let result = session.management_handle_key(ManagementPanelKey::Confirm);
    assert_eq!(
        result.outcome,
        Some(ManagementOutcome::Archived {
            id: project.id.clone()
        })
    );
    assert!(result.snapshot.confirm.is_none());
    assert!(!result.snapshot.projects.iter().any(|p| p.id == project.id));
    assert_eq!(list_filter(&session), Some("all".into()));
}

#[test]
fn a_section_target_creates_a_section() {
    let (_dir, session) = open();
    let project = session.management_snapshot().projects[0].id.clone();
    let snap = session.management_open_section(project.clone());
    assert_eq!(snap.section_target.as_deref(), Some(project.as_str()));
    assert_eq!(snap.mode, ManagementPanelMode::Projects);
    session.management_set_input("Ops".into());
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    assert!(matches!(
        result.outcome,
        Some(ManagementOutcome::CreatedSection { .. })
    ));
    let group = result
        .snapshot
        .section_groups
        .iter()
        .find(|g| g.project == project)
        .unwrap();
    assert!(group.sections.iter().any(|s| s.name == "Ops"));
}

#[test]
fn openers_clear_the_app_notice() {
    let (_dir, session) = open();
    session.run(|state| state.shell.notice = Some("undid: x".into()));
    session.management_open_people();
    let notice = session.run(|state| state.shell.notice.clone()).unwrap();
    assert_eq!(notice, None);
}

/// Creates a person through the panel the way the Swift model does.
fn new_person(session: &TallySession, name: &str) -> String {
    session.management_open_people();
    session.management_set_input(name.into());
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    let Some(ManagementOutcome::CreatedPerson { id }) = result.outcome else {
        panic!("{:?}", result.outcome);
    };
    id
}

#[test]
fn people_rows_carry_waiting_counts_and_refuse_a_delete_that_would_orphan_work() {
    let (_dir, session) = open();
    let snap = session.management_snapshot();
    let busy = snap
        .people
        .iter()
        .find(|person| person.waiting > 0)
        .expect("the seeded vault delegates work to someone");

    let snap = session.management_request_person_delete(busy.id.clone());
    assert_eq!(
        snap.person_confirm, None,
        "no confirmation for a refused delete"
    );
    let error = snap.error.expect("the refusal shows inline");
    assert!(error.contains(&busy.name), "{error}");
    assert!(
        error.contains(&busy.waiting.to_string()) || busy.waiting == 1,
        "{error}"
    );
    assert!(error.contains("Reassign"), "{error}");
    assert!(
        snap.people.iter().any(|person| person.id == busy.id),
        "the person stays"
    );
}

#[test]
fn a_bare_return_cancels_a_person_delete_and_only_confirm_deletes_and_undo_restores() {
    let (_dir, session) = open();
    let id = new_person(&session, "Zelda Quinn");
    let before = session.management_snapshot().people.len();

    let snap = session.management_request_person_delete(id.clone());
    assert_eq!(snap.person_confirm.as_deref(), Some(id.as_str()));
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    assert_eq!(result.outcome, Some(ManagementOutcome::Changed));
    assert_eq!(result.snapshot.person_confirm, None);
    assert_eq!(result.snapshot.people.len(), before, "Enter never deletes");

    session.management_request_person_delete(id.clone());
    let result = session.management_handle_key(ManagementPanelKey::Confirm);
    assert_eq!(result.outcome, Some(ManagementOutcome::Changed));
    assert_eq!(result.snapshot.people.len(), before - 1);

    assert!(session.shell_undo(false), "the delete is on the journal");
    let people = session.management_snapshot().people;
    assert_eq!(people.len(), before);
    assert!(people.iter().any(|person| person.id == id));
}

#[test]
fn renaming_a_person_loads_the_name_and_enter_renames_it() {
    let (_dir, session) = open();
    let id = new_person(&session, "Zelda Quinn");
    session.management_open_people();

    let snap = session.management_start_person_rename(id.clone());
    assert_eq!(snap.renaming_person.as_deref(), Some(id.as_str()));
    assert_eq!(snap.input, "Zelda Quinn");
    session.management_set_input("Zelda Q".into());
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    assert_eq!(result.snapshot.renaming_person, None);
    assert!(result.snapshot.people.iter().any(|p| p.name == "Zelda Q"));

    session.management_start_person_rename(id);
    let result = session.management_handle_key(ManagementPanelKey::Escape);
    assert_eq!(result.outcome, Some(ManagementOutcome::Changed));
    assert_eq!(result.snapshot.renaming_person, None);
    assert_eq!(result.snapshot.input, "");
}

#[test]
fn section_rows_rename_move_and_delete_with_one_undo() {
    let (_dir, session) = open();
    let snap = session.management_snapshot();
    let group = snap
        .section_groups
        .iter()
        .find(|group| group.sections.len() >= 2)
        .expect("a seeded project has two sections");
    let first = group.sections[0].clone();
    let second = group.sections[1].clone();
    let project = group.project.clone();
    let order = |snap: &ManagementPanelSnapshot| -> Vec<String> {
        snap.section_groups
            .iter()
            .find(|group| group.project == project)
            .unwrap()
            .sections
            .iter()
            .map(|section| section.id.clone())
            .collect()
    };

    let snap = session.management_move_section(second.id.clone(), true);
    assert_eq!(order(&snap)[0], second.id, "up puts it first");
    let snap = session.management_move_section(second.id.clone(), true);
    assert_eq!(
        order(&snap)[0],
        second.id,
        "at the top a move changes nothing"
    );
    assert!(session.shell_undo(false));
    assert_eq!(order(&session.management_snapshot())[0], first.id);

    session.management_open_sections();
    let snap = session.management_start_section_rename(first.id.clone());
    assert_eq!(snap.renaming_section.as_deref(), Some(first.id.as_str()));
    assert_eq!(snap.input, first.name);
    session.management_set_input("Renamed".into());
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    assert_eq!(result.snapshot.renaming_section, None);
    assert!(
        result
            .snapshot
            .section_groups
            .iter()
            .flat_map(|group| &group.sections)
            .any(|section| section.name == "Renamed")
    );

    let snap = session.management_request_section_delete(first.id.clone());
    assert_eq!(snap.section_confirm.as_deref(), Some(first.id.as_str()));
    let result = session.management_handle_key(ManagementPanelKey::Enter);
    assert_eq!(result.snapshot.section_confirm, None);
    session.management_request_section_delete(first.id.clone());
    let result = session.management_handle_key(ManagementPanelKey::Confirm);
    assert!(
        !result
            .snapshot
            .section_groups
            .iter()
            .flat_map(|group| &group.sections)
            .any(|section| section.id == first.id)
    );
    // ⌘Z is gated while the panel is open, so close it first.
    session.management_close();
    assert!(session.shell_undo(false));
    assert!(
        session
            .management_snapshot()
            .section_groups
            .iter()
            .flat_map(|group| &group.sections)
            .any(|section| section.id == first.id)
    );
}
