//! Rename, reorder and safe delete for people and sections, and their journal.

use super::*;
use crate::test_support::*;

fn controller() -> Controller<MemSink> {
    controller_with(Vec::new(), FixedClock::at(date(2026, 11, 25)))
}

fn add_person(c: &mut Controller<MemSink>, name: &str) -> PersonId {
    let Change::PersonCreated(id) = c
        .dispatch(Command::CreatePerson {
            name: name.into(),
            handle: Some("@handle".into()),
        })
        .unwrap()
    else {
        unreachable!()
    };
    id
}

fn add_project(c: &mut Controller<MemSink>, name: &str) -> ProjectId {
    let Change::ProjectCreated(id) = c
        .dispatch(Command::CreateProject { name: name.into() })
        .unwrap()
    else {
        unreachable!()
    };
    id
}

fn add_section(c: &mut Controller<MemSink>, project: ProjectId, name: &str) -> SectionId {
    let Change::SectionCreated(id) = c
        .dispatch(Command::CreateSection {
            project,
            name: name.into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    id
}

fn capture(c: &mut Controller<MemSink>, title: &str) -> TaskId {
    let Change::Captured(id) = c.dispatch(Command::Capture(title.into())).unwrap() else {
        unreachable!()
    };
    id
}

fn person_names(c: &Controller<MemSink>) -> Vec<String> {
    c.persons().iter().map(|p| p.name.clone()).collect()
}

fn section_names(c: &Controller<MemSink>, project: ProjectId) -> Vec<String> {
    let mut sections: Vec<_> = c
        .sections()
        .into_iter()
        .filter(|s| s.project_id == project)
        .collect();
    sections.sort_by_key(|s| s.position);
    sections.iter().map(|s| s.name.clone()).collect()
}

#[test]
fn rename_person_is_undoable() {
    let mut c = controller();
    let id = add_person(&mut c, "Priya");
    add_person(&mut c, "Sam");
    assert_eq!(
        c.dispatch(Command::RenamePerson {
            id,
            name: "sam".into()
        }),
        Err(DomainError::DuplicateName { entity: "person" })
    );
    assert_eq!(
        c.dispatch(Command::RenamePerson {
            id,
            name: "  ".into()
        }),
        Err(DomainError::EmptyName)
    );
    c.dispatch(Command::RenamePerson {
        id,
        name: "Priya Raman".into(),
    })
    .unwrap();
    assert!(person_names(&c).contains(&"Priya Raman".to_owned()));
    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "rename person");
    assert!(person_names(&c).contains(&"Priya".to_owned()));
    c.redo().unwrap();
    assert!(person_names(&c).contains(&"Priya Raman".to_owned()));
}

#[test]
fn undoing_a_person_rename_refuses_when_the_old_name_is_taken() {
    let mut c = controller();
    let id = add_person(&mut c, "Priya");
    c.dispatch(Command::RenamePerson {
        id,
        name: "Priya R".into(),
    })
    .unwrap();
    add_person(&mut c, "Priya");
    assert_eq!(
        c.undo(),
        Err(DomainError::PersonNameTaken {
            name: "Priya".into()
        })
    );
    assert!(c.can_undo(), "the refused entry stays on the undo side");
}

#[test]
fn delete_person_with_waiting_is_refused_with_count() {
    let mut c = controller();
    let person = add_person(&mut c, "Priya");
    for title in ["deck", "report"] {
        let task = capture(&mut c, title);
        c.dispatch(Command::Delegate {
            id: task,
            person,
            chase_on: None,
        })
        .unwrap();
    }
    let events = c.sink().events().len();
    assert_eq!(
        c.dispatch(Command::DeletePerson(person)),
        Err(DomainError::PersonHasWaiting {
            name: "Priya".into(),
            count: 2
        })
    );
    assert_eq!(person_names(&c), ["Priya"]);
    assert_eq!(c.sink().events().len(), events, "a refusal writes nothing");
}

#[test]
fn delete_person_without_waiting_is_undoable() {
    let mut c = controller();
    let person = add_person(&mut c, "Priya");
    let before = c.persons()[0].clone();
    c.dispatch(Command::DeletePerson(person)).unwrap();
    assert_eq!(c.persons(), [] as [&Person; 0]);
    assert_eq!(
        c.dispatch(Command::DeletePerson(person)),
        Err(DomainError::PersonNotFound(person))
    );
    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "delete person");
    assert_eq!(c.persons(), vec![&before]);
    c.redo().unwrap();
    assert_eq!(c.persons(), [] as [&Person; 0]);
}

#[test]
fn undoing_a_person_delete_refuses_when_the_name_is_taken() {
    let mut c = controller();
    let person = add_person(&mut c, "Priya");
    c.dispatch(Command::DeletePerson(person)).unwrap();
    add_person(&mut c, "priya");
    // The new person cleared nothing: the delete is still on the undo side.
    assert_eq!(
        c.undo(),
        Err(DomainError::PersonNameTaken {
            name: "Priya".into()
        })
    );
}

#[test]
fn rename_section_is_undoable() {
    let mut c = controller();
    let project = add_project(&mut c, "Website");
    let ops = add_section(&mut c, project, "Ops");
    add_section(&mut c, project, "Design");
    assert_eq!(
        c.dispatch(Command::RenameSection {
            id: ops,
            name: "design".into()
        }),
        Err(DomainError::DuplicateName { entity: "section" })
    );
    assert_eq!(
        c.dispatch(Command::RenameSection {
            id: ops,
            name: "two words".into()
        }),
        Err(DomainError::NameContainsWhitespace)
    );
    c.dispatch(Command::RenameSection {
        id: ops,
        name: "Operations".into(),
    })
    .unwrap();
    assert_eq!(section_names(&c, project), ["Operations", "Design"]);
    assert_eq!(c.undo().unwrap().label, "rename section");
    assert_eq!(section_names(&c, project), ["Ops", "Design"]);
    c.redo().unwrap();
    assert_eq!(section_names(&c, project), ["Operations", "Design"]);
}

#[test]
fn move_section_reorders_and_undoes() {
    let mut c = controller();
    let project = add_project(&mut c, "Website");
    let other_project = add_project(&mut c, "Home");
    let a = add_section(&mut c, project, "A");
    let b = add_section(&mut c, project, "B");
    let d = add_section(&mut c, project, "D");
    add_section(&mut c, other_project, "Z");

    c.dispatch(Command::MoveSection { id: d, up: true })
        .unwrap();
    assert_eq!(section_names(&c, project), ["A", "D", "B"]);
    assert_eq!(c.undo().unwrap().label, "move section");
    assert_eq!(section_names(&c, project), ["A", "B", "D"]);
    c.redo().unwrap();
    assert_eq!(section_names(&c, project), ["A", "D", "B"]);

    // At the ends a move is a quiet no-op that journals nothing.
    c.dispatch(Command::MoveSection { id: a, up: true })
        .unwrap();
    c.dispatch(Command::MoveSection { id: b, up: false })
        .unwrap();
    assert_eq!(section_names(&c, project), ["A", "D", "B"]);
    assert_eq!(
        c.undo().unwrap().label,
        "move section",
        "the no-op moves left no entries"
    );
    c.dispatch(Command::MoveSection { id: a, up: false })
        .unwrap();
    assert_eq!(section_names(&c, project), ["B", "A", "D"]);
}

#[test]
fn delete_section_moves_tasks_to_no_section_and_undo_restores_both() {
    let mut c = controller();
    let project = add_project(&mut c, "Website");
    let ops = add_section(&mut c, project, "Ops");
    c.dispatch(Command::SetIcon {
        target: IconTarget::Section(ops),
        icon: Some("tabler:star".into()),
    })
    .unwrap();
    let first = capture(&mut c, "patch servers");
    let second = capture(&mut c, "rotate keys");
    let bystander = capture(&mut c, "unrelated");
    for id in [first, second] {
        c.dispatch(Command::AssignProject {
            id,
            project: Some(project),
        })
        .unwrap();
        c.dispatch(Command::AssignSection {
            id,
            section: Some(ops),
        })
        .unwrap();
    }

    c.dispatch(Command::DeleteSection(ops)).unwrap();
    assert_eq!(c.sections(), [] as [&Section; 0]);
    assert_eq!(c.section_icon(ops), None);
    for id in [first, second] {
        let task = c.get(id).unwrap();
        assert_eq!(task.section_id, None);
        assert_eq!(task.project_id, Some(project), "the project stays");
    }
    assert_eq!(c.get(bystander).unwrap().section_id, None);

    // One entry restores the section and both tasks.
    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "delete section");
    assert_eq!(c.sections().len(), 1);
    assert_eq!(c.section_icon(ops), Some("tabler:star"));
    for id in [first, second] {
        assert_eq!(c.get(id).unwrap().section_id, Some(ops));
    }
    assert_eq!(
        c.undo().unwrap().label,
        "assign section",
        "the delete was exactly one journal entry"
    );
    c.redo().unwrap();
    c.redo().unwrap();
    for id in [first, second] {
        assert_eq!(c.get(id).unwrap().section_id, None);
    }
    assert_eq!(c.sections(), [] as [&Section; 0]);
}

#[test]
fn delete_empty_section_is_undoable_and_redo_is_cleared_by_new_commands() {
    let mut c = controller();
    let project = add_project(&mut c, "Website");
    let ops = add_section(&mut c, project, "Ops");
    c.dispatch(Command::DeleteSection(ops)).unwrap();
    assert_eq!(
        c.dispatch(Command::DeleteSection(ops)),
        Err(DomainError::SectionNotFound(ops))
    );
    c.undo().unwrap();
    assert_eq!(section_names(&c, project), ["Ops"]);
    assert!(c.can_redo());
    add_section(&mut c, project, "Later");
    assert!(!c.can_redo(), "a new command clears redo");
}

#[test]
fn undoing_a_section_delete_refuses_when_the_name_is_taken() {
    let mut c = controller();
    let project = add_project(&mut c, "Website");
    let ops = add_section(&mut c, project, "Ops");
    c.dispatch(Command::DeleteSection(ops)).unwrap();
    add_section(&mut c, project, "ops");
    assert_eq!(
        c.undo(),
        Err(DomainError::SectionNameTaken { name: "Ops".into() })
    );
}

#[test]
fn single_pass_counts_match_the_per_call_counts() {
    let mut c = controller();
    let project = add_project(&mut c, "Website");
    let sections = [
        add_section(&mut c, project, "Ops"),
        add_section(&mut c, project, "Design"),
        add_section(&mut c, project, "Empty"),
    ];
    let people = [add_person(&mut c, "Priya"), add_person(&mut c, "Sam")];
    for (n, title) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
        let id = capture(&mut c, title);
        c.dispatch(Command::AssignProject {
            id,
            project: Some(project),
        })
        .unwrap();
        c.dispatch(Command::AssignSection {
            id,
            section: Some(sections[n % 2]),
        })
        .unwrap();
        if n < 3 {
            c.dispatch(Command::Delegate {
                id,
                person: people[0],
                chase_on: None,
            })
            .unwrap();
        }
    }
    let (section_counts, waiting_counts) = c.section_and_waiting_counts();
    for section in sections {
        assert_eq!(
            section_counts.get(&section).copied().unwrap_or(0),
            c.tasks_in_section(section)
        );
    }
    for person in people {
        assert_eq!(
            waiting_counts.get(&person).copied().unwrap_or(0),
            c.waiting_on(person)
        );
    }
    assert_eq!(waiting_counts.get(&people[0]), Some(&3));
    assert_eq!(waiting_counts.get(&people[1]), None);
    assert_eq!(section_counts.get(&sections[0]), Some(&3));
    assert_eq!(section_counts.get(&sections[2]), None);
}
