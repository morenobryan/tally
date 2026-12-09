//! Capture: parsing, name resolution, and the composer variants.

use super::*;

#[test]
fn capture_parses_persists_and_indexes() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let change = c
        .dispatch(Command::Capture("fix bug !p2 ~tomorrow".into()))
        .unwrap();
    let Change::Captured(id) = change else {
        panic!("wrong change")
    };
    let t = c.get(id).unwrap();
    assert_eq!(t.priority, Priority::P2);
    assert_eq!(t.due_on, Some(date(2026, 11, 26)));
    assert_eq!(c.sink().events().len(), 1);
}

#[test]
fn captured_rule_sets_anchor_and_stays_in_inbox() {
    // 2026-11-25 is a Wednesday; the weekly Monday rule snaps forward.
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let Change::Captured(id) = c
        .dispatch(Command::Capture("Review *every mon".into()))
        .unwrap()
    else {
        panic!("wrong change")
    };
    let t = c.get(id).unwrap();
    assert_eq!(t.title, "Review");
    assert_eq!(t.state, State::Inbox);
    assert!(t.recurrence.is_some());
    assert_eq!(t.recur_anchor, Some(date(2026, 11, 30)));
    assert_eq!(t.due_on, Some(date(2026, 11, 30)));
    assert_eq!(t.series_id, Some(id));
}

#[test]
fn routine_debug_never_prints_task_text_or_event_snapshots() {
    let private = "PRIVATE_TALLY_CANARY";
    let clock = FixedClock::at(date(2026, 11, 25));
    let command = Command::Capture(private.to_owned());
    let mut c = controller_with(vec![], clock);
    let command_debug = format!("{command:?}");
    let Change::Captured(id) = c.dispatch(command).unwrap() else {
        panic!("expected capture");
    };
    let mut task = c.get(id).unwrap();
    task.notes = Some(private.to_owned());
    let query = Query {
        text: Some(private.to_owned()),
        ..q_at(clock.now)
    };
    let parse = crate::parse_capture(
        &format!("title @{private}"),
        clock.date,
        &crate::test_support::FakeResolver::empty(),
    )
    .unwrap();
    let event = &c.sink().events()[0];
    let edit_command = Command::EditTask {
        id,
        title: private.to_owned(),
        notes: Some(private.to_owned()),
        project: None,
        section: None,
        priority: Priority::P4,
        due_on: None,
        deadline_on: None,
    };
    let edit_debug = format!("{edit_command:?}");
    for output in [
        command_debug,
        edit_debug,
        format!("{c:?}"),
        format!("{task:?}"),
        format!("{event:?}"),
        format!("{query:?}"),
        format!("{parse:?}"),
    ] {
        assert!(!output.contains(private), "Debug printed private text");
    }
}

#[test]
fn capture_and_tomorrow_snooze_use_the_same_command_instant_and_local_calendar() {
    use crate::{Clock, LocalDate, Timestamp};
    use jiff::tz::TimeZone;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // 23:30 in New York, on the eve of a DST change. Every second sample
    // crosses midnight, so a command must not use two independent reads.
    struct MidnightClock(AtomicUsize);
    impl Clock for MidnightClock {
        fn now_utc(&self) -> Timestamp {
            let sample = self.0.fetch_add(1, Ordering::Relaxed);
            ts_within(
                date(2026, 3, 8),
                if sample.is_multiple_of(2) { 4 } else { 5 },
                30,
            )
        }

        fn local_calendar(&self, instant: Timestamp) -> (LocalDate, TimeZone) {
            let zone = TimeZone::get("America/New_York").unwrap();
            (instant.to_zoned_datetime(zone.clone()).date(), zone)
        }
    }
    let fresh_clock = || Box::new(MidnightClock(AtomicUsize::new(0)));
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
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        fresh_clock(),
    );
    let Change::Captured(id) = controller
        .dispatch(Command::Capture("local ~today".into()))
        .unwrap()
    else {
        panic!("expected capture");
    };
    let task = controller.get(id).unwrap();
    let instant = ts_within(date(2026, 3, 8), 4, 30);
    assert_eq!(task.created_at, instant);
    assert_eq!(task.due_on, Some(date(2026, 3, 7)));

    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        fresh_clock(),
    );
    assert_eq!(
        controller.dispatch(Command::SnoozeTomorrow(id)).unwrap(),
        Change::Snoozed(id)
    );
    let task = controller.get(id).unwrap();
    assert_eq!(task.updated_at, instant);
    assert_eq!(task.snooze_until, Some(ts_within(date(2026, 3, 8), 13, 0)));
}

#[test]
fn capture_records_one_event_with_a_post_change_snapshot() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("fix bug !p2".into())).unwrap() else {
        unreachable!()
    };

    let events = c.sink().events();
    assert_eq!(events.len(), 1);
    let event = &events[0];
    assert_eq!(event.task_id, Some(id));
    assert_eq!(event.kind, EventKind::Captured);
    assert_eq!(event.at, clock.now);
    assert_eq!(event.before, None);
    let after = event.after.as_ref().unwrap();
    assert_eq!(after["title"], "fix bug");
    assert_eq!(after["priority"], "P2");
}

#[test]
fn capture_files_into_spaced_project_and_section_names() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Deep work");
    let section = add_section(&mut c, project, "Next week");
    let Change::Captured(id) = c
        .dispatch(Command::Capture(
            "@deep work outline the talk #next week".into(),
        ))
        .unwrap()
    else {
        panic!("expected a capture");
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "outline the talk");
    assert_eq!(task.project_id, Some(project));
    assert_eq!(task.section_id, Some(section));
}

#[test]
fn a_rejected_capture_persists_nothing() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));

    let err = c.dispatch(Command::Capture(" !p1 ".into()));
    assert_eq!(err, Err(DomainError::EmptyTitle));
    assert_eq!(c.sink().events().len(), 0);
    assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
}

#[test]
fn capture_today_dates_the_task_today_unless_the_text_dates_it() {
    let mut c = empty_controller();
    let capture = |c: &mut Controller<MemSink>, text: &str| {
        let Change::Captured(id) = c.dispatch(Command::CaptureToday(text.into())).unwrap() else {
            unreachable!()
        };
        c.get(id).unwrap()
    };
    let plain = capture(&mut c, "call the bank");
    assert_eq!(plain.due_on, Some(date(2026, 11, 25)), "today by default");
    assert_eq!(plain.title, "call the bank");
    let dated = capture(&mut c, "call the bank ~fri");
    assert_eq!(
        dated.due_on,
        Some(date(2026, 11, 27)),
        "the text's own date wins"
    );
    let late = capture(&mut c, "file taxes ^2026-11-24");
    assert_eq!(late.due_on, None, "an earlier hard due date wins (R17)");
    let ahead = capture(&mut c, "file taxes again ^2026-12-01");
    assert_eq!(ahead.due_on, Some(date(2026, 11, 25)));

    let Change::Captured(id) = c.dispatch(Command::Capture("no default".into())).unwrap() else {
        unreachable!()
    };
    assert_eq!(
        c.get(id).unwrap().due_on,
        None,
        "plain capture stays undated"
    );
}

#[test]
fn capture_in_files_the_task_in_the_composer_s_project_and_keeps_it_in_triage() {
    let mut c = empty_controller();
    let work = add_project(&mut c, "Work");
    let Change::Captured(id) = c
        .dispatch(Command::CaptureIn {
            input: "write plan !p2".into(),
            project: work,
        })
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "write plan");
    assert_eq!(task.project_id, Some(work));
    assert_eq!(task.state, State::Inbox);
}

#[test]
fn capture_in_lets_an_explicit_project_token_win() {
    let mut c = empty_controller();
    let work = add_project(&mut c, "Work");
    let home = add_project(&mut c, "Home");
    let Change::Captured(id) = c
        .dispatch(Command::CaptureIn {
            input: "buy milk @home".into(),
            project: work,
        })
        .unwrap()
    else {
        unreachable!()
    };
    assert_eq!(c.get(id).unwrap().project_id, Some(home));
}

#[test]
fn capture_in_resolves_sections_inside_the_default_project() {
    let mut c = empty_controller();
    let work = add_project(&mut c, "Work");
    let home = add_project(&mut c, "Home");
    let ops = add_section(&mut c, work, "Ops");
    add_section(&mut c, home, "Ops");
    let Change::Captured(id) = c
        .dispatch(Command::CaptureIn {
            input: "rotate keys #ops".into(),
            project: work,
        })
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "rotate keys");
    assert_eq!(task.project_id, Some(work));
    assert_eq!(task.section_id, Some(ops));
}

#[test]
fn capture_in_refuses_archived_and_unknown_projects() {
    let mut c = empty_controller();
    let work = add_project(&mut c, "Work");
    c.dispatch(Command::ArchiveProject(work)).unwrap();
    assert_eq!(
        c.dispatch(Command::CaptureIn {
            input: "x".into(),
            project: work,
        }),
        Err(DomainError::ArchivedProject)
    );
    let ghost = ProjectId::new();
    assert_eq!(
        c.dispatch(Command::CaptureIn {
            input: "x".into(),
            project: ghost,
        }),
        Err(DomainError::ProjectNotFound(ghost))
    );
}

#[test]
fn capture_in_redacts_its_text_in_debug_output() {
    let project = ProjectId::new();
    let shown = format!(
        "{:?}",
        Command::CaptureIn {
            input: "private salary review".into(),
            project,
        }
    );
    assert!(!shown.contains("salary"), "{shown}");
}

#[test]
fn capture_resolves_project_and_section_names_from_the_controller() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let section = add_section(&mut c, project, "Ops");
    let Change::Captured(id) = c
        .dispatch(Command::Capture("plan @WORK #oPs".into()))
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "plan");
    assert_eq!(task.project_id, Some(project));
    assert_eq!(task.section_id, Some(section));
}

#[test]
fn capture_keeps_unknown_and_ambiguous_names_in_the_title() {
    let mut c = empty_controller();
    let Change::Captured(unknown) = c.dispatch(Command::Capture("mail @ghost".into())).unwrap()
    else {
        unreachable!()
    };
    assert_eq!(c.get(unknown).unwrap().title, "mail @ghost");
    assert_eq!(c.get(unknown).unwrap().project_id, None);

    let mut ambiguous = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: vec![
                Project::new("Work", ts(1)).unwrap(),
                Project::new("work", ts(1)).unwrap(),
            ],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );
    let Change::Captured(id) = ambiguous
        .dispatch(Command::Capture("plan @work".into()))
        .unwrap()
    else {
        unreachable!()
    };
    assert_eq!(ambiguous.get(id).unwrap().title, "plan @work");
    assert_eq!(ambiguous.get(id).unwrap().project_id, None);
}

#[test]
fn capture_with_a_person_delegates_on_the_default_chase_date() {
    let person = Person::new("Élodie", None, ts(1)).unwrap();
    let clock = FixedClock::at(date(2026, 11, 27)); // Friday.
    let now = clock.now;
    let mut c = controller_with_people(vec![person.clone()], clock);

    let Change::Captured(id) = c
        .dispatch(Command::Capture("send the deck /to:ÉLODIE".into()))
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "send the deck");
    assert_eq!(task.state, State::Waiting);
    assert_eq!(task.assignee_id, Some(person.id));
    assert_eq!(task.delegated_at, Some(now));
    assert_eq!(task.chase_on, Some(date(2026, 12, 1)));

    let events = c.sink().events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::Captured);
    assert_eq!(
        events[0]
            .after
            .as_ref()
            .and_then(|snapshot| snapshot.get("state")),
        Some(&serde_json::json!("waiting"))
    );
}

#[test]
fn capture_keeps_an_unknown_person_token_in_the_title() {
    let mut c = empty_controller();
    let Change::Captured(id) = c
        .dispatch(Command::Capture("mail /to:ghost".into()))
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "mail /to:ghost");
    assert_eq!(task.state, State::Inbox);
    assert_eq!(task.assignee_id, None);
    assert_eq!(c.sink().events().len(), 1);
}

#[test]
fn capture_rejects_a_person_name_shared_by_two_records() {
    let mut persons = vec![
        Person::new("Priya", None, ts(1)).unwrap(),
        Person::new("PRIYA", None, ts(1)).unwrap(),
    ];
    // Distinct records with names that fold to the same key: the resolver
    // must report ambiguity rather than pick one.
    persons[1].name = "priya".into();
    let mut c = controller_with_people(persons, test_clock());

    let Change::Captured(id) = c
        .dispatch(Command::Capture("mail /to:priya".into()))
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "mail /to:priya");
    assert_eq!(task.state, State::Inbox);
    assert_eq!(task.assignee_id, None);
}

#[test]
fn capture_ignores_archived_projects_and_their_sections() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    add_section(&mut c, project, "Ops");
    c.dispatch(Command::ArchiveProject(project)).unwrap();

    let Change::Captured(id) = c
        .dispatch(Command::Capture("plan @work #ops".into()))
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.title, "plan @work #ops");
    assert_eq!(task.project_id, None);
    assert_eq!(task.section_id, None);
}

#[test]
fn set_resolver_source_replaces_the_entities_capture_resolves() {
    let mut c = empty_controller();
    let project = Project::new("Work", ts(1)).unwrap();
    let section = Section::new(project.id, "Ops", 0).unwrap();
    c.set_resolver_source(vec![project.clone()], vec![section.clone()]);

    let Change::Captured(id) = c
        .dispatch(Command::Capture("plan @work #ops".into()))
        .unwrap()
    else {
        unreachable!()
    };
    let task = c.get(id).unwrap();
    assert_eq!(task.project_id, Some(project.id));
    assert_eq!(task.section_id, Some(section.id));
}
