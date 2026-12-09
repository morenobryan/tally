//! Projects, sections, people, the WIP cap, and calendar preferences.

use super::*;

#[test]
fn create_project_and_section_accept_names_with_spaces() {
    let mut c = empty_controller();
    c.dispatch(Command::CreateProject {
        name: "Deep  Work".into(),
    })
    .unwrap();
    let project = c.projects()[0].id;
    assert_eq!(c.projects()[0].name, "Deep Work", "inner runs collapse");
    add_section(&mut c, project, "In Progress");
    assert_eq!(c.sections()[0].name, "In Progress");
    assert_eq!(
        c.dispatch(Command::CreateSection {
            project,
            name: "in  progress".into(),
        }),
        Err(DomainError::DuplicateName { entity: "section" }),
        "duplicates compare after collapsing"
    );
    c.dispatch(Command::RenameProject {
        id: project,
        name: "Deep Work 2027".into(),
    })
    .unwrap();
    assert_eq!(c.projects()[0].name, "Deep Work 2027");
}

fn sidebar_order(c: &Controller<MemSink>, folder: Option<crate::FolderId>) -> Vec<String> {
    let meta = c.project_meta();
    let mut projects: Vec<_> = c
        .projects()
        .into_iter()
        .filter(|project| meta.get(&project.id).and_then(|meta| meta.folder) == folder)
        .collect();
    projects.sort_by_key(|project| (meta.get(&project.id).map_or(0, |m| m.position), project.id));
    projects
        .iter()
        .map(|project| project.name.clone())
        .collect()
}

#[test]
fn new_projects_go_to_the_end_and_move_project_reorders_with_undo() {
    let mut c = empty_controller();
    let a = add_project(&mut c, "A");
    let b = add_project(&mut c, "B");
    let d = add_project(&mut c, "D");
    assert_eq!(sidebar_order(&c, None), ["A", "B", "D"]);

    c.dispatch(Command::MoveProject {
        id: d,
        folder: None,
        before: Some(a),
    })
    .unwrap();
    assert_eq!(sidebar_order(&c, None), ["D", "A", "B"]);
    c.dispatch(Command::MoveProject {
        id: d,
        folder: None,
        before: None,
    })
    .unwrap();
    assert_eq!(sidebar_order(&c, None), ["A", "B", "D"], "None goes last");

    c.dispatch(Command::MoveProject {
        id: b,
        folder: None,
        before: Some(a),
    })
    .unwrap();
    assert_eq!(sidebar_order(&c, None), ["B", "A", "D"]);
    assert_eq!(c.undo().unwrap().label, "move project");
    assert_eq!(sidebar_order(&c, None), ["A", "B", "D"]);
    c.redo().unwrap();
    assert_eq!(sidebar_order(&c, None), ["B", "A", "D"]);

    let before = c.sink().events().len();
    c.dispatch(Command::MoveProject {
        id: b,
        folder: None,
        before: Some(a),
    })
    .unwrap();
    assert_eq!(c.sink().events().len(), before, "no move, no event");
}

#[test]
fn move_project_into_a_folder_files_it_in_place_and_undo_unfiles() {
    let mut c = empty_controller();
    let Change::FolderCreated(work) = c
        .dispatch(Command::CreateFolder {
            name: "Work".into(),
        })
        .unwrap()
    else {
        panic!("expected a folder");
    };
    let hiring = add_project(&mut c, "Hiring");
    let launch = add_project(&mut c, "Launch");
    let garden = add_project(&mut c, "Garden");
    for project in [hiring, launch] {
        c.dispatch(Command::SetProjectFolder {
            project,
            folder: Some(work),
        })
        .unwrap();
    }
    c.dispatch(Command::MoveProject {
        id: garden,
        folder: Some(work),
        before: Some(launch),
    })
    .unwrap();
    assert_eq!(
        sidebar_order(&c, Some(work)),
        ["Hiring", "Garden", "Launch"]
    );
    assert_eq!(sidebar_order(&c, None), Vec::<String>::new());

    c.undo().unwrap();
    assert_eq!(sidebar_order(&c, Some(work)), ["Hiring", "Launch"]);
    assert_eq!(sidebar_order(&c, None), ["Garden"]);

    assert_eq!(
        c.dispatch(Command::MoveProject {
            id: garden,
            folder: None,
            before: Some(hiring),
        }),
        Ok(Change::ProjectFiled(garden)),
        "a neighbour in another folder is ignored"
    );
    assert_eq!(sidebar_order(&c, None), ["Garden"]);
}

#[test]
fn move_section_to_places_it_and_clamps() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let a = add_section(&mut c, project, "A");
    add_section(&mut c, project, "B");
    let d = add_section(&mut c, project, "D");
    c.dispatch(Command::MoveSectionTo { id: d, position: 0 })
        .unwrap();
    assert_eq!(section_names(&c, project), ["D", "A", "B"]);
    c.dispatch(Command::MoveSectionTo {
        id: a,
        position: 99,
    })
    .unwrap();
    assert_eq!(section_names(&c, project), ["D", "B", "A"]);
    assert_eq!(c.undo().unwrap().label, "move section");
    assert_eq!(section_names(&c, project), ["D", "A", "B"]);
}

#[test]
fn create_project_trims_the_name_and_persists_it() {
    let mut c = empty_controller();
    let id = add_project(&mut c, "  Work  ");
    let projects = c.projects();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].name, "Work");
    assert_eq!(projects[0].id, id);
    assert_eq!(c.sink().projects()[0].name, "Work");
    assert_eq!(c.sink().events()[0].kind, EventKind::ProjectCreated);
    assert_eq!(c.sink().events()[0].task_id, None);
}

#[test]
fn project_names_are_unique_ignoring_case_but_archived_names_are_reusable() {
    let mut c = empty_controller();
    let work = add_project(&mut c, "Work");
    assert_eq!(
        c.dispatch(Command::CreateProject {
            name: "wOrK".into()
        }),
        Err(DomainError::DuplicateName { entity: "project" })
    );

    c.dispatch(Command::ArchiveProject(work)).unwrap();
    let replacement = add_project(&mut c, "work");
    assert_ne!(replacement, work);
    assert_eq!(c.projects().len(), 2);
}

#[test]
fn create_project_rejects_blank_and_overlong_names() {
    let mut c = empty_controller();
    assert_eq!(
        c.dispatch(Command::CreateProject { name: "   ".into() }),
        Err(DomainError::EmptyName)
    );
    assert!(matches!(
        c.dispatch(Command::CreateProject {
            name: "é".repeat(101)
        }),
        Err(DomainError::NameTooLong { .. })
    ));
    assert_eq!(c.projects().len(), 0);
    assert_eq!(c.sink().events().len(), 0);
}

#[test]
fn create_section_requires_an_active_project_and_a_unique_name() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let first = add_section(&mut c, project, "Now");
    let second = add_section(&mut c, project, "Later");
    let sections = c.sections();
    assert_eq!(sections.len(), 2);
    assert_eq!(sections[0].position, 0);
    assert_eq!(sections[1].position, 1);
    assert_eq!(sections[0].id, first);
    assert_eq!(sections[1].id, second);

    assert_eq!(
        c.dispatch(Command::CreateSection {
            project,
            name: "nOW".into()
        }),
        Err(DomainError::DuplicateName { entity: "section" })
    );

    let ghost = ProjectId::new();
    assert_eq!(
        c.dispatch(Command::CreateSection {
            project: ghost,
            name: "Now".into()
        }),
        Err(DomainError::ProjectNotFound(ghost))
    );

    c.dispatch(Command::ArchiveProject(project)).unwrap();
    assert_eq!(
        c.dispatch(Command::CreateSection {
            project,
            name: "Now".into()
        }),
        Err(DomainError::ArchivedProject)
    );
}

fn section_names(c: &Controller<MemSink>, project: ProjectId) -> Vec<String> {
    let mut sections: Vec<&Section> = c
        .sections()
        .into_iter()
        .filter(|section| section.project_id == project)
        .collect();
    sections.sort_by_key(|section| (section.position, section.id));
    sections
        .iter()
        .map(|section| section.name.clone())
        .collect()
}

#[test]
fn insert_section_places_the_new_section_after_its_neighbour() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let now = add_section(&mut c, project, "Now");
    let later = add_section(&mut c, project, "Later");

    c.dispatch(Command::InsertSection {
        project,
        name: "Soon".into(),
        after: Some(now),
    })
    .unwrap();
    assert_eq!(section_names(&c, project), ["Now", "Soon", "Later"]);

    c.dispatch(Command::InsertSection {
        project,
        name: "Inbox".into(),
        after: None,
    })
    .unwrap();
    c.dispatch(Command::InsertSection {
        project,
        name: "Someday".into(),
        after: Some(later),
    })
    .unwrap();
    assert_eq!(
        section_names(&c, project),
        ["Inbox", "Now", "Soon", "Later", "Someday"]
    );
    let mut positions: Vec<u32> = c
        .sections()
        .into_iter()
        .map(|section| section.position)
        .collect();
    positions.sort_unstable();
    assert_eq!(positions, [0, 1, 2, 3, 4], "renumbered densely");
}

#[test]
fn insert_section_refuses_duplicates_and_a_missing_neighbour() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    add_section(&mut c, project, "Now");
    assert_eq!(
        c.dispatch(Command::InsertSection {
            project,
            name: "now".into(),
            after: None,
        }),
        Err(DomainError::DuplicateName { entity: "section" })
    );
    let ghost = SectionId::new();
    assert_eq!(
        c.dispatch(Command::InsertSection {
            project,
            name: "Later".into(),
            after: Some(ghost),
        }),
        Err(DomainError::SectionNotFound(ghost))
    );
    assert_eq!(section_names(&c, project), ["Now"]);
}

#[test]
fn the_same_section_name_is_allowed_in_another_project() {
    let mut c = empty_controller();
    let alpha = add_project(&mut c, "Alpha");
    let beta = add_project(&mut c, "Beta");
    add_section(&mut c, alpha, "Ops");
    add_section(&mut c, beta, "ops");
    assert_eq!(c.sections().len(), 2);
}

#[test]
fn create_person_persists_the_handle_and_rejects_duplicates() {
    let mut c = empty_controller();
    let Change::PersonCreated(id) = c
        .dispatch(Command::CreatePerson {
            name: "  Priya  ".into(),
            handle: Some("@priya".into()),
        })
        .unwrap()
    else {
        unreachable!()
    };
    let persons = c.persons();
    assert_eq!(persons.len(), 1);
    assert_eq!(persons[0].id, id);
    assert_eq!(persons[0].name, "Priya");
    assert_eq!(persons[0].handle.as_deref(), Some("@priya"));
    assert_eq!(c.sink().persons()[0].name, "Priya");
    assert_eq!(c.sink().events()[0].kind, EventKind::PersonCreated);

    assert_eq!(
        c.dispatch(Command::CreatePerson {
            name: "PRIYA".into(),
            handle: None
        }),
        Err(DomainError::DuplicateName { entity: "person" })
    );
    assert_eq!(c.persons().len(), 1);
}

#[test]
fn archive_project_marks_it_archived_and_keeps_tasks_attached() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::AssignProject {
        id,
        project: Some(project),
    })
    .unwrap();

    assert_eq!(
        c.dispatch(Command::ArchiveProject(project)).unwrap(),
        Change::ProjectArchived(project)
    );
    assert_eq!(c.projects()[0].archived_at, Some(test_clock().now));
    assert_eq!(c.get(id).unwrap().project_id, Some(project));
    assert_eq!(
        c.sink().projects().last().unwrap().archived_at,
        Some(test_clock().now)
    );

    let events = c.sink().events();
    assert_eq!(events.last().unwrap().kind, EventKind::ProjectArchived);
    assert!(events.last().unwrap().before.is_some());
    assert!(events.last().unwrap().after.is_some());
}

#[test]
fn archive_project_is_undoable() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::AssignProject {
        id,
        project: Some(project),
    })
    .unwrap();
    c.dispatch(Command::ArchiveProject(project)).unwrap();
    assert!(c.projects()[0].is_archived());

    assert_eq!(c.undo().unwrap().label, "archive project");
    assert!(!c.projects()[0].is_archived());
    assert_eq!(c.get(id).unwrap().project_id, Some(project));
    assert!(!c.sink().projects().last().unwrap().is_archived());

    c.redo().unwrap();
    assert!(c.projects()[0].is_archived());
}

#[test]
fn undoing_an_archive_after_the_name_was_reused_is_refused_then_succeeds() {
    let mut c = empty_controller();
    let work = add_project(&mut c, "Work");
    c.dispatch(Command::ArchiveProject(work)).unwrap();
    let other = add_project(&mut c, "work");
    let journal_before = c.undo.clone();
    let events_before = c.sink().events().len();

    let error = c.undo().unwrap_err();
    assert_eq!(
        error,
        DomainError::ProjectNameTaken {
            name: "Work".into()
        }
    );
    assert!(error.to_string().contains("Rename it, then undo again"));
    // Nothing moved: the project stays archived, the entry stays undoable.
    assert!(
        c.projects()
            .iter()
            .find(|p| p.id == work)
            .unwrap()
            .is_archived()
    );
    assert_eq!(c.undo, journal_before);
    assert_eq!(c.sink().events().len(), events_before);

    c.dispatch(Command::RenameProject {
        id: other,
        name: "Home".into(),
    })
    .unwrap();
    assert_eq!(c.undo().unwrap().label, "archive project");
    assert!(
        !c.projects()
            .iter()
            .find(|p| p.id == work)
            .unwrap()
            .is_archived()
    );
}

#[test]
fn archiving_an_unknown_or_already_archived_project_is_safe() {
    let mut c = empty_controller();
    let ghost = ProjectId::new();
    assert_eq!(
        c.dispatch(Command::ArchiveProject(ghost)),
        Err(DomainError::ProjectNotFound(ghost))
    );

    let project = add_project(&mut c, "Work");
    c.dispatch(Command::ArchiveProject(project)).unwrap();
    let events = c.sink().events().len();
    assert_eq!(
        c.dispatch(Command::ArchiveProject(project)).unwrap(),
        Change::ProjectArchived(project)
    );
    assert_eq!(c.sink().events().len(), events);
    assert_eq!(c.projects()[0].archived_at, Some(test_clock().now));
}

#[test]
fn set_wip_cap_validates_persists_and_takes_effect_immediately() {
    let mut c = empty_controller();
    assert_eq!(
        c.dispatch(Command::SetWipCap(0)),
        Err(DomainError::WipCapOutOfRange { value: 0 })
    );
    assert_eq!(
        c.dispatch(Command::SetWipCap(33)),
        Err(DomainError::WipCapOutOfRange { value: 33 })
    );
    assert_eq!(c.sink().events().len(), 0);

    assert_eq!(
        c.dispatch(Command::SetWipCap(1)).unwrap(),
        Change::WipCapSet(WipCap::new(1).unwrap())
    );
    assert_eq!(c.wip().1, WipCap::new(1).unwrap());
    assert_eq!(c.sink().setting(settings_key()), Some("1"));
    let event = &c.sink().events()[0];
    assert_eq!(event.kind, EventKind::SettingChanged);
    assert_eq!(event.before.as_ref().unwrap()["key"], settings_key());
    assert_eq!(
        event.before.as_ref().unwrap()["value"],
        WipCap::default().get()
    );
    assert_eq!(event.after.as_ref().unwrap()["key"], settings_key());
    assert_eq!(event.after.as_ref().unwrap()["value"], 1);

    let Change::Captured(first) = c.dispatch(Command::Capture("first".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::Start(first)).unwrap();
    let Change::Captured(second) = c.dispatch(Command::Capture("second".into())).unwrap() else {
        unreachable!()
    };
    assert!(matches!(
        c.dispatch(Command::Start(second)),
        Err(DomainError::WipLimit { cap: 1, started: 1 })
    ));
}

fn sample_calendar_prefs() -> CalendarPrefs {
    CalendarPrefs {
        enabled: vec![crate::calendar_events::CalendarRef {
            id: "a".into(),
            account: "G".into(),
            title: "Work".into(),
        }],
        known: Vec::new(),
        show_all_day: true,
        show_declined: false,
    }
}

#[test]
fn set_calendar_prefs_persists_and_takes_effect() {
    let mut c = empty_controller();
    let prefs = sample_calendar_prefs();
    assert_eq!(
        c.dispatch(Command::SetCalendarPrefs(prefs.clone()))
            .unwrap(),
        Change::CalendarPrefsSet
    );
    assert_eq!(c.calendar_prefs(), &prefs);
    assert_eq!(
        c.sink().setting(CALENDAR_PREFS_KEY),
        Some(prefs.to_stored().as_str())
    );
    let event = &c.sink().events()[0];
    assert_eq!(event.kind, EventKind::SettingChanged);
    assert_eq!(event.after.as_ref().unwrap()["key"], CALENDAR_PREFS_KEY);
}

#[test]
fn set_calendar_prefs_adds_no_undo_entry() {
    let mut c = empty_controller();
    c.dispatch(Command::Capture("first".into())).unwrap();
    let journal = c.sink().undo_entries(crate::undo::UNDO_LIMIT).len();
    let prefs = sample_calendar_prefs();
    c.dispatch(Command::SetCalendarPrefs(prefs.clone()))
        .unwrap();
    assert_eq!(
        c.sink().undo_entries(crate::undo::UNDO_LIMIT).len(),
        journal
    );
    c.undo().unwrap();
    assert_eq!(c.calendar_prefs(), &prefs);
}

#[test]
fn set_calendar_prefs_keeps_redo() {
    let mut c = empty_controller();
    let Change::Captured(id) = c.dispatch(Command::Capture("first".into())).unwrap() else {
        unreachable!()
    };
    c.undo().unwrap();
    assert!(c.get(id).is_none());
    c.dispatch(Command::SetCalendarPrefs(sample_calendar_prefs()))
        .unwrap();
    c.redo().unwrap();
    assert!(c.get(id).is_some());
}

#[test]
fn a_failed_entity_write_leaves_the_controller_lists_unchanged() {
    let mut c = empty_controller();
    c.sink_mut().fail_next_entity();
    assert!(matches!(
        c.dispatch(Command::CreateProject {
            name: "Work".into()
        }),
        Err(DomainError::Persistence(_))
    ));
    assert_eq!(c.projects().len(), 0);
    assert_eq!(c.sink().events().len(), 0);

    c.sink_mut().fail_next_entity();
    assert!(matches!(
        c.dispatch(Command::SetWipCap(3)),
        Err(DomainError::Persistence(_))
    ));
    assert_eq!(c.wip().1, WipCap::default());
    assert_eq!(c.sink().setting(settings_key()), None);
}

#[test]
fn routine_debug_redacts_entity_names() {
    let private = "PRIVATE_TALLY_CANARY";
    for command in [
        Command::CreateProject {
            name: private.into(),
        },
        Command::CreateSection {
            project: ProjectId::new(),
            name: private.into(),
        },
        Command::CreatePerson {
            name: private.into(),
            handle: Some(private.into()),
        },
    ] {
        assert!(!format!("{command:?}").contains(private));
    }
}
