//! Completion, drop, snooze, triage, start, WIP, and project and section assignment.

use super::*;

#[test]
fn completion_persists_before_returning() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::Complete(id)).unwrap();
    assert_eq!(c.sink().stored(id).unwrap().state, State::Done);
}

#[test]
fn persistence_failure_surfaces_and_does_not_mutate_the_index() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    c.sink_mut().fail_next_insert();
    let err = c.dispatch(Command::Capture("x".into()));
    assert!(matches!(err, Err(DomainError::Persistence(_))));
    assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
    assert_eq!(c.sink().events().len(), 0);
}

#[test]
fn completion_records_one_event_with_before_and_after_snapshots() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };

    let change = c.dispatch(Command::Complete(id)).unwrap();
    assert_eq!(change, Change::Completed(id));

    let events = c.sink().events();
    assert_eq!(events.len(), 2);
    let event = &events[1];
    assert_eq!(event.task_id, Some(id));
    assert_eq!(event.kind, EventKind::Completed);
    assert_eq!(event.before.as_ref().unwrap()["state"], "inbox");
    assert_eq!(event.after.as_ref().unwrap()["state"], "done");
    assert_eq!(c.get(id).unwrap().state, State::Done);
}

#[test]
fn drop_persists_and_records_one_event() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };

    let change = c.dispatch(Command::Drop(id)).unwrap();
    assert_eq!(change, Change::Dropped(id));
    assert_eq!(c.sink().stored(id).unwrap().state, State::Dropped);

    let events = c.sink().events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, EventKind::Dropped);
    assert!(events[1].before.is_some());
    assert!(events[1].after.is_some());
}

#[test]
fn snooze_uses_the_clock_instant_and_hides_the_task_until_then() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };
    let until = ts_within(date(2026, 11, 26), 9, 0);

    let change = c.dispatch(Command::Snooze { id, until }).unwrap();
    assert_eq!(change, Change::Snoozed(id));

    let stored = c.sink().stored(id).unwrap();
    assert_eq!(stored.snooze_until, Some(until));
    assert_eq!(stored.state, State::Inbox);
    assert_eq!(stored.updated_at, clock.now);
    assert_eq!(c.tasks(&q_at(clock.now)).len(), 0);
    assert_eq!(c.get(id).unwrap().snooze_until, Some(until));

    let events = c.sink().events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, EventKind::Snoozed);
}

#[test]
fn wake_clears_the_snooze_and_undo_restores_it() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::Accept(id)).unwrap();
    c.dispatch(Command::SnoozeTomorrow(id)).unwrap();
    let until = c.get(id).unwrap().snooze_until;
    assert!(until.is_some());
    assert_eq!(c.tasks(&q_at(clock.now)).len(), 0);

    assert_eq!(c.dispatch(Command::Wake(id)).unwrap(), Change::Woken(id));
    assert_eq!(c.get(id).unwrap().snooze_until, None);
    assert_eq!(c.tasks(&q_at(clock.now)).len(), 1);
    assert_eq!(c.sink().events().last().unwrap().kind, EventKind::Woken);

    c.undo().unwrap();
    assert_eq!(c.get(id).unwrap().snooze_until, until);
    assert_eq!(c.tasks(&q_at(clock.now)).len(), 0);
}

#[test]
fn start_clears_a_pending_snooze_and_one_undo_restores_both() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::Accept(id)).unwrap();
    c.dispatch(Command::SnoozeTomorrow(id)).unwrap();
    let until = c.get(id).unwrap().snooze_until;
    assert!(until.is_some());

    c.dispatch(Command::Start(id)).unwrap();
    let started = c.get(id).unwrap();
    assert!(started.started_at.is_some());
    assert_eq!(started.snooze_until, None);

    c.undo().unwrap();
    let undone = c.get(id).unwrap();
    assert_eq!(undone.started_at, None);
    assert_eq!(undone.snooze_until, until);
}

#[test]
fn wake_on_a_task_that_is_not_snoozed_is_an_error() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };
    let events = c.sink().events().len();
    assert_eq!(c.dispatch(Command::Wake(id)), Err(DomainError::NotSnoozed));
    assert_eq!(c.sink().events().len(), events);
    let ghost = TaskId::new();
    assert_eq!(
        c.dispatch(Command::Wake(ghost)),
        Err(DomainError::NotFound(ghost))
    );
}

#[test]
fn a_waiting_task_cannot_be_snoozed_and_keeps_its_chase() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("waiting work".into())).unwrap() else {
        unreachable!()
    };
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
    let before = c.get(id).unwrap();
    let events_before = c.sink().events().len();

    let err = c.dispatch(Command::Snooze {
        id,
        until: ts_within(date(2026, 11, 26), 9, 0),
    });

    assert_eq!(err, Err(DomainError::SnoozeWaiting));
    assert_eq!(c.get(id).unwrap(), before, "the chase row is unchanged");
    assert_eq!(c.sink().events().len(), events_before);
    assert_eq!(
        DomainError::SnoozeWaiting.to_string(),
        "Waiting tasks keep their chase date. Change the chase date instead."
    );
}

#[test]
fn a_started_task_cannot_be_snoozed_and_keeps_its_wip_and_rows() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = controller_with(vec![], clock);
    let Change::Captured(id) = c.dispatch(Command::Capture("started work".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::Start(id)).unwrap();
    let wip_before = c.wip();
    let rows_before = c.tasks(&q_at(clock.now)).len();
    let events_before = c.sink().events().len();
    let before = c.get(id).unwrap();

    let err = c.dispatch(Command::Snooze {
        id,
        until: ts_within(date(2026, 11, 26), 9, 0),
    });

    assert_eq!(err, Err(DomainError::SnoozeStarted));
    assert_eq!(c.wip(), wip_before);
    assert_eq!(c.tasks(&q_at(clock.now)).len(), rows_before);
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), events_before);
}

#[test]
fn a_failed_update_leaves_the_index_and_the_event_log_untouched() {
    let clock = FixedClock::at(date(2026, 11, 25));
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        UpdateFails::default(),
        Box::new(clock),
    );
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };

    let err = c.dispatch(Command::Complete(id));
    assert!(matches!(err, Err(DomainError::Persistence(_))));
    assert_eq!(c.get(id).unwrap().state, State::Inbox);
    assert_eq!(c.sink().inner().stored(id).unwrap().state, State::Inbox);
    assert_eq!(c.sink().inner().events().len(), 1);
}

#[test]
fn commands_naming_an_unknown_task_are_not_found() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let ghost = TaskId::new();

    assert_eq!(
        c.dispatch(Command::Complete(ghost)),
        Err(DomainError::NotFound(ghost))
    );
    assert_eq!(
        c.dispatch(Command::Drop(ghost)),
        Err(DomainError::NotFound(ghost))
    );
    assert_eq!(
        c.dispatch(Command::Snooze {
            id: ghost,
            until: ts(100)
        }),
        Err(DomainError::NotFound(ghost))
    );
    assert_eq!(c.sink().events().len(), 0);
    assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
}

#[test]
fn an_invalid_transition_changes_nothing() {
    let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::Complete(id)).unwrap();

    let err = c.dispatch(Command::Complete(id));
    assert!(matches!(err, Err(DomainError::InvalidTransition { .. })));
    assert_eq!(c.sink().stored(id).unwrap().state, State::Done);
    assert_eq!(c.sink().events().len(), 2);
}

#[test]
fn new_seeds_the_index_and_tasks_delegates_to_the_index() {
    let mut done = Task::new("done", ts(1)).unwrap();
    done.complete(ts(2)).unwrap();
    let inbox = Task::new("inbox", ts(1)).unwrap();
    let c = controller_with(
        vec![done.clone(), inbox.clone()],
        FixedClock::at(date(2026, 11, 25)),
    );

    assert_eq!(c.get(inbox.id), Some(inbox));
    assert_eq!(c.get(TaskId::new()), None);

    let q = Query {
        states: vec![State::Done],
        ..q_at(ts(10))
    };
    let titles: Vec<&str> = c.tasks(&q).iter().map(|task| task.title.as_str()).collect();
    assert_eq!(titles, ["done"]);
}

#[test]
fn today_delegates_to_the_injected_clock() {
    let c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
    assert_eq!(c.today(), date(2026, 11, 25));
}

#[test]
fn local_minute_of_day_uses_the_clock_zone() {
    let day = date(2026, 11, 25);
    let c = controller_with(
        vec![],
        FixedClock {
            now: ts_within(day, 13, 45),
            date: day,
        },
    );
    assert_eq!(c.local_minute_of_day(), 13 * 60 + 45);
    assert_eq!(
        c.local_instant_at(day, 13 * 60 + 45),
        Some(ts_within(day, 13, 45))
    );
    assert_eq!(
        c.local_instant_at(day, u16::MAX),
        Some(ts_within(day, 23, 59))
    );
}

#[test]
fn inbox_queue_is_oldest_first_and_hides_future_snoozes() {
    let clock = SharedClock::at(date(2026, 11, 25));
    let mut c = Controller::new(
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
        Box::new(clock.clone()),
    );

    let Change::Captured(_) = c.dispatch(Command::Capture("oldest".into())).unwrap() else {
        panic!("expected capture");
    };

    clock.advance(ts_within(date(2026, 11, 26), 9, 0), date(2026, 11, 26));
    let Change::Captured(snoozed) = c.dispatch(Command::Capture("snoozed".into())).unwrap() else {
        panic!("expected capture");
    };

    clock.advance(ts_within(date(2026, 11, 27), 9, 0), date(2026, 11, 27));
    let Change::Captured(_) = c.dispatch(Command::Capture("newest".into())).unwrap() else {
        panic!("expected capture");
    };

    c.dispatch(Command::Snooze {
        id: snoozed,
        until: ts_within(date(2026, 11, 28), 9, 0),
    })
    .unwrap();

    let titles: Vec<&str> = c
        .inbox_queue()
        .iter()
        .map(|task| task.title.as_str())
        .collect();
    assert_eq!(titles, ["oldest", "newest"]);

    clock.advance(ts_within(date(2026, 11, 28), 9, 0), date(2026, 11, 28));
    let titles: Vec<&str> = c
        .inbox_queue()
        .iter()
        .map(|task| task.title.as_str())
        .collect();
    assert_eq!(titles, ["oldest", "snoozed", "newest"]);
}

#[test]
fn accept_moves_inbox_to_active_without_starting() {
    let (mut c, id) = one_inbox_task();
    assert_eq!(
        c.dispatch(Command::Accept(id)).unwrap(),
        Change::Accepted(id)
    );

    let task = c.get(id).unwrap();
    assert_eq!(task.state, State::Active);
    assert_eq!(task.started_at, None);
    assert_eq!(task.updated_at, test_clock().now);

    let events = c.sink().events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, EventKind::Triaged);
    assert_eq!(events[1].before.as_ref().unwrap()["state"], "inbox");
    assert_eq!(events[1].after.as_ref().unwrap()["state"], "active");
}

#[test]
fn accept_rejects_a_task_that_is_not_in_the_inbox() {
    let (mut c, id) = one_inbox_task();
    c.dispatch(Command::Accept(id)).unwrap();
    let before = c.get(id).unwrap();

    let err = c.dispatch(Command::Accept(id));
    assert!(matches!(
        err,
        Err(DomainError::InvalidTransition {
            action: "accept",
            ..
        })
    ));
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), 2);
}

#[test]
fn start_activates_and_records_the_first_start() {
    let (mut c, id) = one_inbox_task();
    assert_eq!(c.dispatch(Command::Start(id)).unwrap(), Change::Started(id));

    let task = c.get(id).unwrap();
    assert_eq!(task.state, State::Active);
    assert_eq!(task.started_at, Some(test_clock().now));
    assert_eq!(task.updated_at, test_clock().now);
    assert_eq!(c.sink().events()[1].kind, EventKind::Started);
    assert_eq!(c.wip(), (1, WipCap::default()));
}

#[test]
fn start_at_cap_writes_nothing() {
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: started_tasks(8),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::new(8).unwrap(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );
    let Change::Captured(id) = c.dispatch(Command::Capture("next".into())).unwrap() else {
        unreachable!()
    };
    let before = c.get(id).unwrap();
    let events_before = c.sink().events().len();

    assert!(matches!(
        c.dispatch(Command::Start(id)),
        Err(DomainError::WipLimit { cap: 8, started: 8 })
    ));
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), events_before);
}

#[test]
fn start_below_the_cap_is_allowed() {
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: started_tasks(7),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::new(8).unwrap(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );
    let Change::Captured(id) = c.dispatch(Command::Capture("next".into())).unwrap() else {
        unreachable!()
    };

    assert_eq!(c.dispatch(Command::Start(id)).unwrap(), Change::Started(id));
    assert_eq!(c.wip(), (8, WipCap::new(8).unwrap()));
}

#[test]
fn start_reports_a_terminal_state_before_the_cap() {
    let mut done = started_task();
    done.complete(ts(30)).unwrap();
    let done_id = done.id;
    let mut tasks = started_tasks(8);
    tasks.push(done);
    let mut c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::new(8).unwrap(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );

    assert_eq!(
        c.dispatch(Command::Start(done_id)),
        Err(DomainError::InvalidTransition {
            action: "start",
            state: State::Done
        })
    );
    assert_eq!(c.sink().events().len(), 0);
    assert_eq!(c.get(done_id).unwrap().state, State::Done);
}

#[test]
fn wip_ignores_unstarted_and_finished_tasks() {
    let mut unstarted = Task::new("active but unstarted", ts(10)).unwrap();
    unstarted.state = State::Active;
    let mut done = started_task();
    done.complete(ts(30)).unwrap();
    let c = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![started_task(), started_task(), unstarted, done],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::new(4).unwrap(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    );
    assert_eq!(c.wip(), (2, WipCap::new(4).unwrap()));
}

#[test]
fn section_from_another_project_is_rejected() {
    let mut c = empty_controller();
    let alpha = add_project(&mut c, "Alpha");
    let beta = add_project(&mut c, "Beta");
    let alpha_ops = add_section(&mut c, alpha, "Ops");
    let beta_ops = add_section(&mut c, beta, "Ops");
    let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::AssignProject {
        id,
        project: Some(alpha),
    })
    .unwrap();
    let before = c.get(id).unwrap();
    let events_before = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::AssignSection {
            id,
            section: Some(beta_ops)
        }),
        Err(DomainError::SectionProjectMismatch)
    );
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), events_before);

    c.dispatch(Command::AssignSection {
        id,
        section: Some(alpha_ops),
    })
    .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(task.project_id, Some(alpha));
    assert_eq!(task.section_id, Some(alpha_ops));
}

#[test]
fn assigning_a_section_needs_the_task_in_that_project() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let section = add_section(&mut c, project, "Ops");
    let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
        unreachable!()
    };

    assert_eq!(
        c.dispatch(Command::AssignSection {
            id,
            section: Some(section)
        }),
        Err(DomainError::SectionProjectMismatch)
    );
    assert_eq!(c.get(id).unwrap().project_id, None);
}

#[test]
fn assigning_an_unknown_section_is_reported() {
    let (mut c, id) = one_inbox_task();
    let ghost = SectionId::new();
    assert_eq!(
        c.dispatch(Command::AssignSection {
            id,
            section: Some(ghost)
        }),
        Err(DomainError::SectionNotFound(ghost))
    );
}

#[test]
fn clearing_a_section_keeps_the_project() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let section = add_section(&mut c, project, "Ops");
    let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::AssignProject {
        id,
        project: Some(project),
    })
    .unwrap();
    c.dispatch(Command::AssignSection {
        id,
        section: Some(section),
    })
    .unwrap();

    c.dispatch(Command::AssignSection { id, section: None })
        .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(task.project_id, Some(project));
    assert_eq!(task.section_id, None);
}

#[test]
fn assign_project_clears_the_section_and_archived_projects_are_refused() {
    let mut c = empty_controller();
    let work = add_project(&mut c, "Work");
    let home = add_project(&mut c, "Home");
    let ops = add_section(&mut c, work, "Ops");
    let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::AssignProject {
        id,
        project: Some(work),
    })
    .unwrap();
    c.dispatch(Command::AssignSection {
        id,
        section: Some(ops),
    })
    .unwrap();
    c.dispatch(Command::AssignProject {
        id,
        project: Some(home),
    })
    .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(task.project_id, Some(home));
    assert_eq!(task.section_id, None);

    c.dispatch(Command::ArchiveProject(home)).unwrap();
    let before = c.get(id).unwrap();
    assert_eq!(
        c.dispatch(Command::AssignProject {
            id,
            project: Some(home)
        }),
        Err(DomainError::ArchivedProject)
    );
    assert_eq!(c.get(id).unwrap(), before);
}

#[test]
fn assigning_a_project_that_does_not_exist_is_reported() {
    let (mut c, id) = one_inbox_task();
    let ghost = ProjectId::new();
    assert_eq!(
        c.dispatch(Command::AssignProject {
            id,
            project: Some(ghost)
        }),
        Err(DomainError::ProjectNotFound(ghost))
    );
}

#[test]
fn clearing_the_project_clears_the_section() {
    let mut c = empty_controller();
    let project = add_project(&mut c, "Work");
    let section = add_section(&mut c, project, "Ops");
    let Change::Captured(id) = c.dispatch(Command::Capture("plan".into())).unwrap() else {
        unreachable!()
    };
    c.dispatch(Command::AssignProject {
        id,
        project: Some(project),
    })
    .unwrap();
    c.dispatch(Command::AssignSection {
        id,
        section: Some(section),
    })
    .unwrap();

    c.dispatch(Command::AssignProject { id, project: None })
        .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(task.project_id, None);
    assert_eq!(task.section_id, None);
}

#[test]
fn new_task_commands_on_an_unknown_task_are_not_found() {
    let mut c = empty_controller();
    let ghost = TaskId::new();
    for command in [
        Command::Accept(ghost),
        Command::Start(ghost),
        Command::AssignProject {
            id: ghost,
            project: None,
        },
        Command::AssignSection {
            id: ghost,
            section: None,
        },
        Command::SetPriority {
            id: ghost,
            priority: Priority::P2,
        },
        Command::SetDueToday(ghost),
    ] {
        assert_eq!(
            c.dispatch(command),
            Err(DomainError::NotFound(ghost)),
            "command should report the unknown task"
        );
    }
    assert_eq!(c.sink().events().len(), 0);
}

#[test]
fn start_from_none_stamps_activation() {
    let (mut c, id) = one_inbox_task();
    assert_eq!(c.get(id).unwrap().activated_at, None);

    c.dispatch(Command::Start(id)).unwrap();
    assert_eq!(c.get(id).unwrap().activated_at, Some(test_clock().now));
}

#[test]
fn accept_and_start_stamp_activation_only_when_absent() {
    let (mut c, id) = one_inbox_task();
    c.dispatch(Command::Accept(id)).unwrap();
    assert_eq!(c.get(id).unwrap().activated_at, Some(test_clock().now));

    let mut already = active_candidate("already", Priority::P4, Kind::Admin);
    already.activated_at = Some(ts(5));
    let mut c = controller_with(vec![already.clone()], test_clock());
    c.dispatch(Command::Start(already.id)).unwrap();
    let task = c.get(already.id).unwrap();
    assert_eq!(task.activated_at, Some(ts(5)));
    assert_eq!(task.started_at, Some(test_clock().now));
}
