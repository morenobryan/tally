//! Delegating, resuming, and chasing waiting work.

use super::*;

fn person(name: &str) -> Person {
    Person::new(name, None, ts(1)).unwrap()
}

#[test]
fn delegating_a_held_task_removes_the_held_row() {
    let day = date(2026, 11, 25);
    let mut c = controller_with(vec![], FixedClock::at(day));
    c.dispatch(Command::CreateBlock {
        date: day,
        start_min: 540,
        end_min: 600,
        kind: BlockKind::Admin,
        flexibility: Flexibility::Flexible,
        project: None,
        section: None,
    })
    .unwrap();
    let Change::Captured(id) = c.dispatch(Command::Capture("urgent !p1".into())).unwrap() else {
        unreachable!()
    };
    assert_eq!(c.held().len(), 1, "P1 capture enters the held lane");

    let Change::PersonCreated(person) = c
        .dispatch(Command::CreatePerson {
            name: "Priya".into(),
            handle: None,
        })
        .unwrap()
    else {
        unreachable!()
    };
    c.dispatch(Command::Delegate {
        id,
        person,
        chase_on: None,
    })
    .unwrap();

    assert!(
        c.held().is_empty(),
        "delegation frees the held slot in the same transaction"
    );
    assert_eq!(c.get(id).unwrap().state, State::Waiting);
}

#[test]
fn delegate_defaults_the_chase_and_writes_one_event() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    let events_before = c.sink().events().len();

    let change = c
        .dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        })
        .unwrap();

    assert_eq!(change, Change::Updated(id));
    let task = c.get(id).unwrap();
    assert_eq!(task.state, State::Waiting);
    assert_eq!(task.assignee_id, Some(person_id));
    assert_eq!(task.chase_on, Some(crate::default_chase_date(day)));
    assert_eq!(task.delegated_at, Some(test_clock().now));
    assert_eq!(c.sink().stored(id).unwrap(), &task);

    let events = c.sink().events();
    assert_eq!(events.len(), events_before + 1);
    let event = events.last().unwrap();
    assert_eq!(event.kind, EventKind::Delegated);
    assert_eq!(event.before.as_ref().unwrap()["state"], "inbox");
    assert_eq!(event.after.as_ref().unwrap()["state"], "waiting");
    assert_eq!(
        event.after.as_ref().unwrap()["chase_on"],
        task.chase_on.unwrap().to_string()
    );
}

#[test]
fn delegate_accepts_an_explicit_chase_and_rejects_an_unknown_person() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    let before = c.get(id).unwrap();
    let events_before = c.sink().events().len();
    let missing = PersonId::new();

    assert_eq!(
        c.dispatch(Command::Delegate {
            id,
            person: missing,
            chase_on: None,
        }),
        Err(DomainError::PersonNotFound(missing))
    );
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), events_before);

    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: Some(date(2026, 12, 9)),
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().chase_on, Some(date(2026, 12, 9)));
}

#[test]
fn starting_a_waiting_task_is_refused_and_keeps_its_delegation() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    let waiting = c.get(id).unwrap();
    let events_before = c.sink().events().len();
    let wip_before = c.wip();

    assert_eq!(
        c.dispatch(Command::Start(id)),
        Err(DomainError::InvalidTransition {
            action: "start",
            state: State::Waiting,
        })
    );
    assert_eq!(c.get(id).unwrap(), waiting);
    assert_eq!(c.get(id).unwrap().assignee_id, Some(person_id));
    assert_eq!(c.sink().events().len(), events_before);
    assert_eq!(c.wip(), wip_before);
}

#[test]
fn delegating_started_work_keeps_started_at_but_frees_wip_and_resume_restores_it() {
    let person = person("Sam");
    let person_id = person.id;
    let task = started_task();
    let id = task.id;
    let started_at = task.started_at;
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: vec![person],
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );
    assert_eq!(c.wip().0, 1);

    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    let waiting = c.get(id).unwrap();
    assert_eq!(waiting.state, State::Waiting);
    assert_eq!(waiting.started_at, started_at);
    assert_eq!(c.wip().0, 0, "waiting work never counts against WIP");

    c.dispatch(Command::ResumeWaiting(id)).unwrap();
    let resumed = c.get(id).unwrap();
    assert_eq!(resumed.state, State::Active);
    assert_eq!(resumed.started_at, started_at);
    assert_eq!(resumed.assignee_id, None);
    assert_eq!(c.wip().0, 1, "resuming restores WIP counting");
}

#[test]
fn resuming_started_work_at_the_wip_cap_is_refused_until_a_slot_frees() {
    let person = person("Priya");
    let person_id = person.id;
    let first = started_task();
    let first_id = first.id;
    let started_at = first.started_at;
    let mut second = Task::new("second", ts(10)).unwrap();
    second.state = State::Active;
    second.activated_at = Some(ts(10));
    let second_id = second.id;
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![first, second],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: vec![person],
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::new(1).unwrap(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );
    c.dispatch(Command::Delegate {
        id: first_id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    c.dispatch(Command::Start(second_id)).unwrap();
    assert_eq!(c.wip().0, 1);
    let waiting = c.get(first_id).unwrap();
    let events_before = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::ResumeWaiting(first_id)),
        Err(DomainError::WipLimit { cap: 1, started: 1 })
    );
    assert_eq!(c.get(first_id).unwrap(), waiting);
    assert_eq!(c.get(first_id).unwrap().state, State::Waiting);
    assert_eq!(c.sink().stored(first_id).unwrap(), &waiting);
    assert_eq!(c.sink().events().len(), events_before, "no write happened");

    c.dispatch(Command::Complete(second_id)).unwrap();
    assert_eq!(c.wip().0, 0);
    c.dispatch(Command::ResumeWaiting(first_id)).unwrap();
    let resumed = c.get(first_id).unwrap();
    assert_eq!(resumed.state, State::Active);
    assert_eq!(resumed.started_at, started_at);
    assert_eq!(c.wip().0, 1);
}

#[test]
fn resume_returns_to_active_clears_delegation_and_writes_one_event() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    let waiting = c.get(id).unwrap();
    let events_before = c.sink().events().len();

    let change = c.dispatch(Command::ResumeWaiting(id)).unwrap();

    assert_eq!(change, Change::Updated(id));
    let task = c.get(id).unwrap();
    assert_eq!(task.state, State::Active);
    assert_eq!(task.assignee_id, None);
    assert_eq!(task.delegated_at, None);
    assert_eq!(task.chase_on, None);
    assert_eq!(c.sink().stored(id).unwrap(), &task);
    let events = c.sink().events();
    assert_eq!(events.len(), events_before + 1);
    let event = events.last().unwrap();
    assert_eq!(event.kind, EventKind::Resumed);
    assert_eq!(event.before.as_ref().unwrap()["state"], "waiting");
    assert_eq!(event.after.as_ref().unwrap()["state"], "active");
    assert_eq!(waiting.state, State::Waiting);
}

#[test]
fn push_chase_updates_only_a_waiting_task_and_writes_one_event() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    let waiting = c.get(id).unwrap();
    let events_before = c.sink().events().len();

    let change = c
        .dispatch(Command::PushChase { id, chase_on: None })
        .unwrap();

    assert_eq!(change, Change::Updated(id));
    let task = c.get(id).unwrap();
    assert_eq!(task.state, State::Waiting);
    assert_eq!(task.chase_on, Some(crate::default_chase_date(day)));
    assert_eq!(c.sink().stored(id).unwrap(), &task);
    let events = c.sink().events();
    assert_eq!(events.len(), events_before + 1);
    let event = events.last().unwrap();
    assert_eq!(event.kind, EventKind::ChasePushed);
    assert_eq!(
        event.before.as_ref().unwrap()["chase_on"],
        waiting.chase_on.unwrap().to_string()
    );
    assert_eq!(
        event.after.as_ref().unwrap()["chase_on"],
        task.chase_on.unwrap().to_string()
    );

    c.dispatch(Command::PushChase {
        id,
        chase_on: Some(date(2026, 12, 10)),
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().chase_on, Some(date(2026, 12, 10)));

    c.dispatch(Command::ResumeWaiting(id)).unwrap();
    let events_before = c.sink().events().len();
    assert_eq!(
        c.dispatch(Command::PushChase { id, chase_on: None }),
        Err(DomainError::NotWaiting)
    );
    assert_eq!(c.sink().events().len(), events_before);
}

#[test]
fn undoing_a_delegation_restores_the_inbox_row_and_redo_reapplies_it() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    let before = c.get(id).unwrap();
    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    let delegated = c.get(id).unwrap();

    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "delegate task");
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().stored(id).unwrap(), &before);

    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), delegated);
    assert_eq!(c.sink().stored(id).unwrap(), &delegated);
}

#[test]
fn undoing_a_resume_restores_the_waiting_row_and_redo_reapplies_it() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    let waiting = c.get(id).unwrap();
    c.dispatch(Command::ResumeWaiting(id)).unwrap();
    let resumed = c.get(id).unwrap();

    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "resume task");
    assert_eq!(c.get(id).unwrap(), waiting);
    assert_eq!(c.sink().stored(id).unwrap(), &waiting);

    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), resumed);
    assert_eq!(c.sink().stored(id).unwrap(), &resumed);
}

#[test]
fn undoing_a_push_chase_restores_the_previous_date_and_redo_reapplies_it() {
    let day = date(2026, 11, 25);
    let person = person("Priya");
    let person_id = person.id;
    let mut c = controller_with_people(vec![person], FixedClock::at(day));
    let id = capture_one(&mut c, "hand off the deck");
    c.dispatch(Command::Delegate {
        id,
        person: person_id,
        chase_on: None,
    })
    .unwrap();
    let waiting = c.get(id).unwrap();
    c.dispatch(Command::PushChase {
        id,
        chase_on: Some(date(2026, 12, 10)),
    })
    .unwrap();
    let pushed = c.get(id).unwrap();

    let outcome = c.undo().unwrap();
    assert_eq!(outcome.label, "push chase");
    assert_eq!(c.get(id).unwrap(), waiting);
    assert_eq!(c.sink().stored(id).unwrap(), &waiting);

    c.redo().unwrap();
    assert_eq!(c.get(id).unwrap(), pushed);
    assert_eq!(c.sink().stored(id).unwrap(), &pushed);
}

#[test]
fn a_failed_delegation_write_leaves_the_index_and_log_untouched() {
    let person = person("Priya");
    let person_id = person.id;
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: vec![person],
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        UpdateFails::default(),
        Box::new(test_clock()),
    );
    let Change::Captured(id) = c
        .dispatch(Command::Capture("hand off the deck".into()))
        .unwrap()
    else {
        unreachable!()
    };
    let before = c.get(id).unwrap();
    let events_before = c.sink().inner().events().len();

    assert!(matches!(
        c.dispatch(Command::Delegate {
            id,
            person: person_id,
            chase_on: None,
        }),
        Err(DomainError::Persistence(SinkError::Backend(_)))
    ));
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().inner().stored(id).unwrap(), &before);
    assert_eq!(c.sink().inner().events().len(), events_before);
}
