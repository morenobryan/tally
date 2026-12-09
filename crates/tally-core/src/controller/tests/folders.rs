//! Folders, project filing, and icons, with their undo.

use super::*;
use crate::entities::IconTarget;
use crate::entities::{Project, Section};
use crate::test_support::*;

fn controller() -> (Controller<MemSink>, ProjectId, SectionId) {
    let project = Project::new("Website", ts(1)).unwrap();
    let project_id = project.id;
    let section = Section::new(project_id, "Copy", 0).unwrap();
    let section_id = section.id;
    let controller = Controller::new(
        ControllerSeed {
            tasks: Vec::new(),
            projects: vec![project],
            sections: vec![section],
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
            undo_entries: Vec::new(),
            templates: Vec::new(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    (controller, project_id, section_id)
}

fn names(controller: &Controller<MemSink>) -> Vec<String> {
    controller
        .folders()
        .iter()
        .map(|folder| folder.name.clone())
        .collect()
}

#[test]
fn folders_are_created_in_order_and_reject_duplicate_names() {
    let (mut controller, _, _) = controller();
    controller
        .dispatch(Command::CreateFolder {
            name: "Work".into(),
        })
        .unwrap();
    controller
        .dispatch(Command::CreateFolder {
            name: "Side Projects".into(),
        })
        .unwrap();
    assert_eq!(names(&controller), ["Work", "Side Projects"]);
    assert_eq!(controller.folders()[1].position, 1);

    assert!(matches!(
        controller.dispatch(Command::CreateFolder {
            name: "work".into()
        }),
        Err(DomainError::DuplicateName { entity: "folder" })
    ));
    assert!(matches!(
        controller.dispatch(Command::CreateFolder { name: "  ".into() }),
        Err(DomainError::EmptyName)
    ));
}

#[test]
fn create_folder_undoes_and_redoes() {
    let (mut controller, _, _) = controller();
    controller
        .dispatch(Command::CreateFolder {
            name: "Work".into(),
        })
        .unwrap();
    let id = controller.folders()[0].id;
    assert_eq!(controller.undo().unwrap().label, "create folder");
    assert_eq!(controller.folders(), [] as [Folder; 0]);
    controller.redo().unwrap();
    assert_eq!(controller.folders()[0].id, id);
}

#[test]
fn move_folder_reorders_densely_and_undo_restores_the_old_order() {
    let (mut controller, _, _) = controller();
    for name in ["Work", "Personal", "Later"] {
        controller
            .dispatch(Command::CreateFolder { name: name.into() })
            .unwrap();
    }
    let later = controller.folders()[2].id;
    controller
        .dispatch(Command::MoveFolder {
            id: later,
            position: 0,
        })
        .unwrap();
    assert_eq!(names(&controller), ["Later", "Work", "Personal"]);
    assert_eq!(
        controller
            .folders()
            .iter()
            .map(|folder| folder.position)
            .collect::<Vec<_>>(),
        [0, 1, 2]
    );

    controller.undo().unwrap();
    assert_eq!(names(&controller), ["Work", "Personal", "Later"]);
}

#[test]
fn rename_folder_rejects_duplicates_and_undoes() {
    let (mut controller, _, _) = controller();
    for name in ["Work", "Personal"] {
        controller
            .dispatch(Command::CreateFolder { name: name.into() })
            .unwrap();
    }
    let work = controller.folders()[0].id;
    assert!(matches!(
        controller.dispatch(Command::RenameFolder {
            id: work,
            name: "personal".into()
        }),
        Err(DomainError::DuplicateName { entity: "folder" })
    ));
    controller
        .dispatch(Command::RenameFolder {
            id: work,
            name: "Clients".into(),
        })
        .unwrap();
    assert_eq!(names(&controller), ["Clients", "Personal"]);
    controller.undo().unwrap();
    assert_eq!(names(&controller), ["Work", "Personal"]);
}

#[test]
fn deleting_a_folder_unfiles_projects_and_undo_restores_them() {
    let (mut controller, project, _) = controller();
    controller
        .dispatch(Command::CreateFolder {
            name: "Work".into(),
        })
        .unwrap();
    let folder = controller.folders()[0].id;
    controller
        .dispatch(Command::SetProjectFolder {
            project,
            folder: Some(folder),
        })
        .unwrap();
    assert_eq!(controller.project_folder(project), Some(folder));

    controller.dispatch(Command::DeleteFolder(folder)).unwrap();
    assert_eq!(controller.folders(), [] as [Folder; 0]);
    assert_eq!(controller.project_folder(project), None);
    assert_eq!(controller.projects.len(), 1, "the project survives");

    controller.undo().unwrap();
    assert_eq!(controller.folders().len(), 1);
    assert_eq!(controller.project_folder(project), Some(folder));
}

#[test]
fn projects_file_and_unfile_with_undo() {
    let (mut controller, project, _) = controller();
    controller
        .dispatch(Command::CreateFolder {
            name: "Work".into(),
        })
        .unwrap();
    let folder = controller.folders()[0].id;
    controller
        .dispatch(Command::SetProjectFolder {
            project,
            folder: Some(folder),
        })
        .unwrap();
    controller
        .dispatch(Command::SetProjectFolder {
            project,
            folder: None,
        })
        .unwrap();
    assert_eq!(controller.project_folder(project), None);
    controller.undo().unwrap();
    assert_eq!(controller.project_folder(project), Some(folder));
    assert!(matches!(
        controller.dispatch(Command::SetProjectFolder {
            project,
            folder: Some(FolderId::new())
        }),
        Err(DomainError::FolderNotFound(_))
    ));
}

#[test]
fn icons_set_and_clear_on_every_target_with_undo() {
    let (mut controller, project, section) = controller();
    controller
        .dispatch(Command::CreateFolder {
            name: "Work".into(),
        })
        .unwrap();
    let folder = controller.folders()[0].id;
    let targets = [
        IconTarget::Folder(folder),
        IconTarget::Project(project),
        IconTarget::Section(section),
    ];
    for target in targets {
        controller
            .dispatch(Command::SetIcon {
                target,
                icon: Some("tabler:book".into()),
            })
            .unwrap();
        let stored = match target {
            IconTarget::Folder(id) => controller
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .and_then(|folder| folder.icon.clone()),
            IconTarget::Project(id) => controller.project_icon(id).map(str::to_owned),
            IconTarget::Section(id) => controller.section_icon(id).map(str::to_owned),
        };
        assert_eq!(stored.as_deref(), Some("tabler:book"));
    }

    controller.undo().unwrap();
    assert_eq!(controller.section_icon(section), None);
    controller.redo().unwrap();
    assert_eq!(controller.section_icon(section), Some("tabler:book"));

    assert!(matches!(
        controller.dispatch(Command::SetIcon {
            target: IconTarget::Project(project),
            icon: Some("home".into())
        }),
        Err(DomainError::InvalidIcon { .. })
    ));
}

#[test]
fn existing_entity_commands_still_record_no_undo_entry() {
    let (mut controller, _, _) = controller();
    controller
        .dispatch(Command::CreateProject {
            name: "Second".into(),
        })
        .unwrap();
    assert!(matches!(controller.undo(), Err(DomainError::NothingToUndo)));
}
