//! Tests for the management module.

use super::*;
use crate::view_model::list::{SidebarKind, TaskListViewModel, ViewAction, ViewFilter};
use crate::view_model::test_support::{FIRST, controller_with_project, fixture_task, now};
use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts};
use tally_core::{
    Change, Command, Controller, ControllerSeed, Event, FolderId, Person, PersonId, Project,
    Section, SectionId, SinkError, Task, TaskId, TaskSink, WipCap,
};

#[test]
fn management_input_ignores_command_control_and_alt_keystrokes() {
    assert_eq!(management_text(Some("v"), true, false, false), None);
    assert_eq!(management_text(Some("k"), false, true, false), None);
    assert_eq!(management_text(Some("n"), false, false, true), None);
    assert_eq!(management_text(Some("v"), false, false, false), Some("v"));
    assert_eq!(management_text(Some("\u{7}"), false, false, false), None);
    assert_eq!(management_text(None, false, false, false), None);
}

fn management_controller() -> Controller<MemSink> {
    controller_with(Vec::new(), FixedClock::at(date(2026, 11, 25)))
}

#[test]
fn creating_a_project_adds_it_to_the_sidebar_and_selects_it() {
    let mut controller = management_controller();
    let mut list = TaskListViewModel::on_all();
    list.refresh(&controller, now());
    let mut management = ManagementViewModel::projects();
    management.input = "Work".into();

    management.submit(&mut controller).unwrap();

    let project = controller
        .projects()
        .into_iter()
        .find(|project| project.name == "Work")
        .map(|project| project.id)
        .unwrap();
    assert_eq!(management.mode, ManagementMode::Closed);
    assert_eq!(
        management.created,
        Some(ManagementCreated::Project(project))
    );
    list.refresh(&controller, now());
    assert!(
        list.sidebar
            .iter()
            .any(|item| item.kind == SidebarKind::Project(project))
    );
    assert_eq!(
        list.handle_sidebar(SidebarKind::Project(project), &controller),
        Some(ViewAction::Filter(ViewFilter::Project(project)))
    );
    assert_eq!(list.view_filter, ViewFilter::Project(project));
}

#[test]
fn duplicate_project_name_shows_an_error_and_keeps_input() {
    let mut controller = management_controller();
    let mut management = ManagementViewModel::projects();
    management.input = "Work".into();
    management.submit(&mut controller).unwrap();

    management.open_projects();
    management.input = "work".into();
    let error = management.submit(&mut controller).unwrap_err();

    assert!(
        error.contains("already exists"),
        "expected the duplicate-name message, got {error}"
    );
    let inline = management.error().unwrap();
    assert!(
        inline.contains("already exists"),
        "expected the duplicate-name message inline, got {inline}"
    );
    assert_eq!(management.input, "work");
    assert_eq!(management.mode, ManagementMode::Projects);
    assert_eq!(controller.projects().len(), 1);
}

#[test]
fn editing_the_management_input_clears_the_inline_error() {
    let mut controller = management_controller();
    let mut management = ManagementViewModel::projects();
    management.input = "Work".into();
    management.submit(&mut controller).unwrap();

    management.open_projects();
    management.input = "work".into();
    management.submit(&mut controller).unwrap_err();
    assert!(management.error().is_some());

    management.type_char('s');

    assert!(
        management.error().is_none(),
        "typing must clear the stale duplicate message"
    );
    assert_eq!(management.input, "works");

    management.input = "work".into();
    management.submit(&mut controller).unwrap_err();
    assert!(management.error().is_some());

    management.backspace();

    assert!(
        management.error().is_none(),
        "backspace must clear the stale duplicate message"
    );
    assert_eq!(management.input, "wor");
}

#[test]
fn empty_and_oversized_names_surface_the_controller_error_and_keep_input() {
    let mut controller = management_controller();
    let mut management = ManagementViewModel::projects();
    management.input = "   ".into();

    let error = management.submit(&mut controller).unwrap_err();

    assert!(
        error.contains("Add a name, then try again."),
        "unexpected: {error}"
    );
    assert_eq!(management.input, "   ");
    assert_eq!(management.mode, ManagementMode::Projects);

    management.input = "é".repeat(101);
    let error = management.submit(&mut controller).unwrap_err();

    assert!(
        error.contains("limit 100"),
        "unexpected oversized-name message: {error}"
    );
    assert_eq!(management.input, "é".repeat(101));
    assert_eq!(management.mode, ManagementMode::Projects);
    assert_eq!(controller.projects().len(), 0);
}

#[test]
fn creating_a_section_targets_the_filtered_project() {
    let (mut controller, project) = controller_with_project("Work");
    let mut management = ManagementViewModel::projects();

    management.open_section(project);
    assert_eq!(management.mode, ManagementMode::Projects);
    assert_eq!(management.target(), Some(project));
    management.input = "Ops".into();
    management.submit(&mut controller).unwrap();

    let section = controller
        .sections()
        .into_iter()
        .find(|section| section.name == "Ops")
        .unwrap();
    assert_eq!(section.project_id, project);
    assert_eq!(
        management.created,
        Some(ManagementCreated::Section(section.id))
    );
    assert_eq!(management.mode, ManagementMode::Closed);

    management.open_section(project);
    management.input = "ops".into();
    let error = management.submit(&mut controller).unwrap_err();

    assert!(error.contains("already exists"), "unexpected: {error}");
    assert_eq!(management.input, "ops");
    assert_eq!(controller.sections().len(), 1);
}

#[test]
fn a_section_for_an_archived_project_reports_the_domain_error_inline() {
    let (mut controller, project) = controller_with_project("Work");
    let mut management = ManagementViewModel::projects();
    management.open_section(project);
    controller
        .dispatch(Command::ArchiveProject(project))
        .unwrap();
    management.input = "Ops".into();

    let error = management.submit(&mut controller).unwrap_err();

    assert!(
        error.contains("archived"),
        "expected the ArchivedProject message, got {error}"
    );
    assert!(management.error().unwrap().contains("archived"));
    assert_eq!(management.input, "Ops");
    assert_eq!(management.mode, ManagementMode::Projects);
    assert_eq!(management.target(), Some(project));
    assert_eq!(controller.sections().len(), 0);
}

#[test]
fn creating_a_person_lists_it_and_rejects_a_duplicate() {
    let mut controller = management_controller();
    let mut management = ManagementViewModel::people();
    management.input = "Priya".into();

    management.submit(&mut controller).unwrap();

    let person = controller
        .persons()
        .into_iter()
        .find(|person| person.name == "Priya")
        .unwrap();
    assert_eq!(
        management.created,
        Some(ManagementCreated::Person(person.id))
    );
    assert_eq!(management.mode, ManagementMode::Closed);

    management.open_people();
    management.input = "priya".into();
    let error = management.submit(&mut controller).unwrap_err();

    assert!(error.contains("already exists"), "unexpected: {error}");
    assert_eq!(management.input, "priya");
    assert_eq!(controller.persons().len(), 1);
}

#[test]
fn enter_submits_and_escape_closes_the_management_modal() {
    let mut controller = management_controller();
    let mut management = ManagementViewModel::projects();
    management.input = "Work".into();

    let action = management.handle_key(ManagementKey::Enter, &mut controller);

    assert!(matches!(
        action,
        Some(ManagementAction::Created(ManagementCreated::Project(_)))
    ));
    assert_eq!(management.mode, ManagementMode::Closed);

    management.open_people();
    assert_eq!(
        management.handle_key(ManagementKey::Escape, &mut controller),
        Some(ManagementAction::Closed)
    );
    assert_eq!(management.mode, ManagementMode::Closed);
    assert_eq!(management.input, "");
}

#[test]
fn enter_cancels_an_open_confirmation_and_only_confirm_archives() {
    let (mut controller, project) = controller_with_project("Work");
    let mut management = ManagementViewModel::new();

    management.request_archive(project);
    assert_eq!(
        management.handle_key(ManagementKey::Enter, &mut controller),
        Some(ManagementAction::Cancelled)
    );
    assert_eq!(management.confirm, None);
    assert!(!controller.projects()[0].is_archived());

    management.request_archive(project);
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        Some(ManagementAction::Archived(project))
    );
    assert!(controller.projects()[0].is_archived());
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        None,
        "Confirm with nothing pending does nothing"
    );

    let folder = FolderId::new();
    management.folder_confirm = Some(folder);
    assert_eq!(
        management.handle_key(ManagementKey::Enter, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert_eq!(management.folder_confirm, None);
}

#[test]
fn confirm_key_deletes_a_folder_and_enter_only_cancels() {
    let mut controller = management_controller();
    controller
        .dispatch(Command::CreateFolder {
            name: "Life".into(),
        })
        .unwrap();
    let folder = controller.folders()[0].id;
    let mut management = ManagementViewModel::new();

    management.folder_confirm = Some(folder);
    assert_eq!(
        management.handle_key(ManagementKey::Enter, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert_eq!(controller.folders().len(), 1, "enter cancels");

    management.folder_confirm = Some(folder);
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert_eq!(controller.folders(), []);
    assert_eq!(management.folder_confirm, None);
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        None,
        "Confirm with nothing pending does nothing"
    );
}

fn people_and_sections_controller() -> (Controller<MemSink>, PersonId, SectionId) {
    let mut controller = management_controller();
    let Change::PersonCreated(person) = controller
        .dispatch(Command::CreatePerson {
            name: "Priya".into(),
            handle: None,
        })
        .unwrap()
    else {
        unreachable!()
    };
    let Change::ProjectCreated(project) = controller
        .dispatch(Command::CreateProject {
            name: "Work".into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    let Change::SectionCreated(section) = controller
        .dispatch(Command::CreateSection {
            project,
            name: "Ops".into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    (controller, person, section)
}

#[test]
fn enter_cancels_a_person_or_section_delete_and_only_confirm_deletes() {
    let (mut controller, person, section) = people_and_sections_controller();
    let mut management = ManagementViewModel::new();

    management.request_person_delete(person, &controller);
    assert_eq!(management.person_confirm, Some(person));
    assert_eq!(
        management.handle_key(ManagementKey::Enter, &mut controller),
        Some(ManagementAction::Changed),
        "a bare return cancels"
    );
    assert_eq!(management.person_confirm, None);
    assert_eq!(controller.persons().len(), 1);

    management.request_person_delete(person, &controller);
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert_eq!(controller.persons(), [] as [&Person; 0]);

    management.request_section_delete(section);
    assert_eq!(
        management.handle_key(ManagementKey::Enter, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert_eq!(management.section_confirm, None);
    assert_eq!(controller.sections().len(), 1);

    management.request_section_delete(section);
    assert_eq!(
        management.handle_key(ManagementKey::Escape, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert_eq!(controller.sections().len(), 1);

    management.request_section_delete(section);
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert_eq!(controller.sections(), [] as [&Section; 0]);
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        None,
        "Confirm with nothing pending does nothing"
    );
}

#[test]
fn deleting_a_person_with_waiting_tasks_refuses_inline_and_opens_no_confirmation() {
    let (mut controller, person, _) = people_and_sections_controller();
    let Change::Captured(task) = controller
        .dispatch(Command::Capture("send the deck".into()))
        .unwrap()
    else {
        unreachable!()
    };
    controller
        .dispatch(Command::Delegate {
            id: task,
            person,
            chase_on: None,
        })
        .unwrap();
    let mut management = ManagementViewModel::new();
    management.open_people();

    management.request_person_delete(person, &controller);

    assert_eq!(management.person_confirm, None);
    assert_eq!(
        management.error(),
        Some("Priya has 1 waiting task. Reassign it first.")
    );
    assert_eq!(controller.persons().len(), 1);
}

#[test]
fn renaming_a_person_and_a_section_goes_through_enter_and_escape_cancels() {
    let (mut controller, person, section) = people_and_sections_controller();
    let mut management = ManagementViewModel::new();
    management.open_people();

    management.start_rename_person(person, "Priya");
    assert_eq!(management.input, "Priya");
    assert!(management.is_renaming());
    assert_eq!(
        management.handle_key(ManagementKey::Escape, &mut controller),
        Some(ManagementAction::Changed)
    );
    assert!(!management.is_renaming());
    assert_eq!(management.input, "");

    management.start_rename_person(person, "Priya");
    management.set_input("Priya Raman");
    management.submit(&mut controller).unwrap();
    assert_eq!(controller.persons()[0].name, "Priya Raman");
    assert!(!management.is_renaming());

    management.open_sections();
    management.start_rename_section(section, "Ops");
    management.set_input(&"x".repeat(101));
    let error = management.submit(&mut controller).unwrap_err();
    assert!(
        error.starts_with("Could not rename the section."),
        "{error}"
    );
    assert!(management.is_renaming(), "a refusal keeps the rename open");
    management.set_input("Operations");
    management.submit(&mut controller).unwrap();
    assert_eq!(controller.sections()[0].name, "Operations");

    management.start_rename_section(section, "Operations");
    management.open_people();
    assert!(!management.is_renaming(), "a tab switch drops the rename");
}

#[test]
fn close_drops_a_pending_project_rename() {
    let (mut controller, project) = controller_with_project("Work");
    let mut management = ManagementViewModel::new();
    management.open_project_rename(project, "Work");
    management.close();
    assert_eq!(management.renaming_project, None);

    // Reopening + Project after closing creates instead of renaming.
    management.open_projects();
    management.input = "Home".into();
    assert!(matches!(
        management.handle_key(ManagementKey::Enter, &mut controller),
        Some(ManagementAction::Created(ManagementCreated::Project(_)))
    ));
    assert_eq!(controller.projects().len(), 2);
    assert!(
        controller
            .projects()
            .iter()
            .any(|known| known.name == "Work")
    );
}

#[test]
fn opening_projects_drops_pending_renames_and_choosers() {
    let (mut controller, project) = controller_with_project("Work");
    controller
        .dispatch(Command::CreateFolder {
            name: "Life".into(),
        })
        .unwrap();
    let folder = controller.folders()[0].id;
    let mut management = ManagementViewModel::new();

    management.open_project_rename(project, "Work");
    management.open_projects();
    assert_eq!(management.renaming_project, None);
    assert_eq!(management.input, "");

    management.open_folders();
    management.start_rename(folder, "Life");
    management.folder_confirm = Some(folder);
    management.open_folder_picker(project);
    management.open_icon_picker(tally_core::IconTarget::Folder(folder));
    management.open_projects();
    assert_eq!(management.renaming, None);
    assert_eq!(management.folder_confirm, None);
    assert_eq!(management.folder_picker, None);
    assert_eq!(management.icon_picker, None);

    // Enter on the fresh Projects tab creates a project; the folder keeps
    // its name.
    management.input = "Errands".into();
    assert!(matches!(
        management.handle_key(ManagementKey::Enter, &mut controller),
        Some(ManagementAction::Created(ManagementCreated::Project(_)))
    ));
    assert_eq!(controller.folders()[0].name, "Life");

    management.open_projects();
    management.open_folder_picker(project);
    management.open_projects();
    assert_eq!(management.folder_picker, None);
}

#[test]
fn every_tab_switch_drops_a_pending_project_rename() {
    let (_controller, project) = controller_with_project("Work");
    let mut management = ManagementViewModel::new();
    for open in [
        ManagementViewModel::open_folders,
        ManagementViewModel::open_sections,
        ManagementViewModel::open_people,
        ManagementViewModel::open_projects,
    ] {
        management.open_project_rename(project, "Work");
        open(&mut management);
        assert_eq!(management.renaming_project, None);
    }
}

#[test]
fn set_input_replaces_the_text_and_clears_the_error() {
    let mut controller = management_controller();
    let mut management = ManagementViewModel::projects();
    management.input = "   ".into();
    management.submit(&mut controller).unwrap_err();
    assert!(management.error().is_some());

    management.set_input("Work");

    assert_eq!(management.input, "Work");
    assert!(management.error().is_none());
}

#[test]
fn typing_and_backspace_edit_the_input_by_grapheme() {
    let mut management = ManagementViewModel::projects();
    management.type_char('a');
    management.type_char('b');
    assert_eq!(management.input, "ab");

    management.handle_key(ManagementKey::Backspace, &mut management_controller());
    assert_eq!(management.input, "a");

    management.input = "a👨‍👩‍👧‍👦".into();
    management.backspace();
    assert_eq!(
        management.input, "a",
        "backspace must delete the whole grapheme"
    );
}

#[test]
fn archiving_needs_confirmation_and_keeps_the_project_tasks() {
    let project = Project::new("Work", ts(1)).unwrap();
    let project_id = project.id;
    let mut task = fixture_task(FIRST, "still here");
    task.project_id = Some(project_id);
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: vec![project],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut management = ManagementViewModel::new();
    management.request_archive(project_id);
    assert_eq!(
        management.confirm,
        Some(Confirm {
            project: project_id
        })
    );

    assert_eq!(
        management.handle_key(ManagementKey::Escape, &mut controller),
        Some(ManagementAction::Cancelled)
    );
    assert!(management.confirm.is_none());
    assert!(!controller.projects()[0].is_archived());

    management.request_archive(project_id);
    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        Some(ManagementAction::Archived(project_id))
    );
    assert!(management.confirm.is_none());
    assert!(controller.projects()[0].is_archived());
    assert_eq!(
        controller.get(FIRST.parse().unwrap()).unwrap().project_id,
        Some(project_id),
        "archiving must not detach the project's tasks"
    );
}

/// A sink whose project writes fail, to exercise the archive error path.
#[derive(Debug, Default)]
struct ProjectWriteFails {
    inner: MemSink,
}

impl TaskSink for ProjectWriteFails {
    fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_insert(task, event)
    }

    fn commit_update(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_update(task, event)
    }

    fn commit_update_unhold(
        &mut self,
        task: &Task,
        held: Option<tally_core::HeldId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_update_unhold(task, held, event)
    }

    fn commit_project(&mut self, _project: &Project, _event: &Event) -> Result<(), SinkError> {
        Err(SinkError::Backend("injected project failure".into()))
    }

    fn commit_section(&mut self, section: &Section, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_section(section, event)
    }

    fn commit_person(
        &mut self,
        person: &tally_core::Person,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_person(person, event)
    }

    fn delete_person(&mut self, id: tally_core::PersonId, event: &Event) -> Result<(), SinkError> {
        self.inner.delete_person(id, event)
    }

    fn commit_sections(
        &mut self,
        sections: &[tally_core::Section],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_sections(sections, event)
    }

    fn delete_section(
        &mut self,
        id: tally_core::SectionId,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.delete_section(id, event)
    }

    fn commit_folders(
        &mut self,
        folders: &[tally_core::Folder],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_folders(folders, event)
    }

    fn delete_folder(&mut self, id: tally_core::FolderId, event: &Event) -> Result<(), SinkError> {
        self.inner.delete_folder(id, event)
    }

    fn set_project_folder(
        &mut self,
        project: tally_core::ProjectId,
        folder: Option<tally_core::FolderId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.set_project_folder(project, folder, event)
    }

    fn set_icon(
        &mut self,
        target: tally_core::IconTarget,
        icon: Option<&str>,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.set_icon(target, icon, event)
    }

    fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
        self.inner.set_setting(key, value, event)
    }

    fn commit_plan(
        &mut self,
        assignments: &[(TaskId, tally_core::BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_plan(assignments, event)
    }

    fn commit_block(&mut self, block: &tally_core::Block, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_block(block, event)
    }

    fn delete_block(&mut self, id: tally_core::BlockId, event: &Event) -> Result<(), SinkError> {
        self.inner.delete_block(id, event)
    }

    fn commit_hold(&mut self, item: &tally_core::HeldItem, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_hold(item, event)
    }

    fn commit_held_resolution(
        &mut self,
        id: tally_core::HeldId,
        unplan: &[TaskId],
        assignments: &[(TaskId, tally_core::BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner
            .commit_held_resolution(id, unplan, assignments, event)
    }

    fn push_undo(
        &mut self,
        entry: &tally_core::UndoEntry,
    ) -> Result<tally_core::UndoEntry, SinkError> {
        self.inner.push_undo(entry)
    }

    fn clear_redo(&mut self) -> Result<(), SinkError> {
        self.inner.clear_redo()
    }

    fn commit_undo(
        &mut self,
        entry: &tally_core::UndoEntry,
        event: &Event,
    ) -> Result<tally_core::UndoEntry, SinkError> {
        self.inner.commit_undo(entry, event)
    }

    fn apply_undo(
        &mut self,
        id: tally_core::UndoId,
        undone: bool,
        ops: &[tally_core::UndoOp],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.apply_undo(id, undone, ops, event)
    }
}

#[test]
fn a_failed_archive_keeps_the_confirmation_and_reports_the_error() {
    let project = Project::new("Work", ts(1)).unwrap();
    let project_id = project.id;
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: vec![project],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        ProjectWriteFails::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut management = ManagementViewModel::new();
    management.request_archive(project_id);

    assert_eq!(
        management.handle_key(ManagementKey::Confirm, &mut controller),
        None
    );

    assert_eq!(
        management.confirm,
        Some(Confirm {
            project: project_id
        })
    );
    assert!(management.error().unwrap().contains("Could not archive"));
    assert!(!controller.projects()[0].is_archived());
}

#[test]
fn a_failed_create_keeps_the_input_and_reports_the_error() {
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        ProjectWriteFails::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut management = ManagementViewModel::projects();
    management.input = "Work".into();

    let error = management.submit(&mut controller).unwrap_err();

    assert!(
        error.contains("Could not create the project"),
        "unexpected: {error}"
    );
    assert_eq!(management.input, "Work");
    assert_eq!(management.mode, ManagementMode::Projects);
    assert_eq!(controller.projects().len(), 0);
}
