//! Priority, due and deadline dates, and the full task editor.

use super::*;

#[test]
fn set_priority_persists_a_priority_changed_event() {
    let (mut c, id) = one_inbox_task();
    assert_eq!(
        c.dispatch(Command::SetPriority {
            id,
            priority: Priority::P1
        })
        .unwrap(),
        Change::Updated(id)
    );
    assert_eq!(c.get(id).unwrap().priority, Priority::P1);
    assert_eq!(c.sink().stored(id).unwrap().priority, Priority::P1);

    let events = c.sink().events();
    assert_eq!(events[1].kind, EventKind::PriorityChanged);
    assert_eq!(events[1].before.as_ref().unwrap()["priority"], "P4");
    assert_eq!(events[1].after.as_ref().unwrap()["priority"], "P1");
}

#[test]
fn set_due_today_uses_the_same_local_calendar_as_the_command_instant() {
    let (mut c, id) = one_inbox_task();
    assert_eq!(
        c.dispatch(Command::SetDueToday(id)).unwrap(),
        Change::Updated(id)
    );
    let task = c.get(id).unwrap();
    assert_eq!(task.due_on, Some(date(2026, 11, 25)));
    assert_eq!(task.updated_at, test_clock().now);
    assert_eq!(c.sink().events()[1].kind, EventKind::DueChanged);
}

#[test]
fn set_due_today_yields_to_an_earlier_deadline() {
    let mut c = empty_controller();
    let Change::Captured(overdue) = c
        .dispatch(Command::Capture("overdue ^2026-11-24".into()))
        .unwrap()
    else {
        unreachable!()
    };
    c.dispatch(Command::SetDueToday(overdue)).unwrap();
    let task = c.get(overdue).unwrap();
    assert_eq!(task.due_on, None, "an earlier deadline wins (R17)");
    assert_eq!(task.deadline_on, Some(date(2026, 11, 24)));
    assert_eq!(
        c.sink().events().last().unwrap().after.as_ref().unwrap()["due_on"],
        serde_json::Value::Null
    );

    let Change::Captured(future) = c
        .dispatch(Command::Capture("future ^2026-12-01".into()))
        .unwrap()
    else {
        unreachable!()
    };
    c.dispatch(Command::SetDueToday(future)).unwrap();
    let task = c.get(future).unwrap();
    assert_eq!(task.due_on, Some(date(2026, 11, 25)));
    assert_eq!(task.deadline_on, Some(date(2026, 12, 1)));
}

#[test]
fn set_due_on_sets_clears_refuses_past_the_deadline_and_undoes() {
    let mut c = empty_controller();
    let Change::Captured(id) = c
        .dispatch(Command::Capture("pay rent ^2026-12-05".into()))
        .unwrap()
    else {
        unreachable!()
    };
    c.dispatch(Command::SetDueOn {
        id,
        due_on: Some(date(2026, 12, 3)),
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().due_on, Some(date(2026, 12, 3)));
    assert_eq!(
        c.dispatch(Command::SetDueOn {
            id,
            due_on: Some(date(2026, 12, 9)),
        }),
        Err(DomainError::DueAfterDeadline {
            due_on: date(2026, 12, 9),
            deadline_on: date(2026, 12, 5),
        })
    );
    assert_eq!(
        c.get(id).unwrap().due_on,
        Some(date(2026, 12, 3)),
        "a refusal changes nothing"
    );
    c.dispatch(Command::SetDueOn { id, due_on: None }).unwrap();
    assert_eq!(c.get(id).unwrap().due_on, None);
    assert_eq!(c.undo().unwrap().label, "set due date");
    assert_eq!(c.get(id).unwrap().due_on, Some(date(2026, 12, 3)));

    let events = c.sink().events().len();
    c.dispatch(Command::SetDueOn {
        id,
        due_on: Some(date(2026, 12, 3)),
    })
    .unwrap();
    assert_eq!(
        c.sink().events().len(),
        events,
        "the same date writes nothing"
    );
}

#[test]
fn set_deadline_on_clears_a_later_due_date_and_can_be_cleared() {
    let mut c = empty_controller();
    let Change::Captured(id) = c
        .dispatch(Command::Capture("ship ~2026-12-10".into()))
        .unwrap()
    else {
        unreachable!()
    };
    c.dispatch(Command::SetDeadlineOn {
        id,
        deadline_on: Some(date(2026, 12, 20)),
    })
    .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(
        (task.due_on, task.deadline_on),
        (Some(date(2026, 12, 10)), Some(date(2026, 12, 20)))
    );
    c.dispatch(Command::SetDeadlineOn {
        id,
        deadline_on: Some(date(2026, 12, 4)),
    })
    .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(
        (task.due_on, task.deadline_on),
        (None, Some(date(2026, 12, 4))),
        "an earlier deadline wins (R17)"
    );
    c.dispatch(Command::SetDeadlineOn {
        id,
        deadline_on: None,
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().deadline_on, None);
    assert_eq!(c.undo().unwrap().label, "set hard due date");
    assert_eq!(c.get(id).unwrap().deadline_on, Some(date(2026, 12, 4)));
}

#[test]
fn edit_task_writes_one_event_and_one_undo_entry() {
    let task = active_candidate("draft", Priority::P4, Kind::Admin);
    let original = task.clone();
    let id = task.id;
    let mut c = controller_with(vec![task], test_clock());
    let project = add_project(&mut c, "Home");
    let section = add_section(&mut c, project, "Kitchen");
    let events_before = c.sink().events().len();

    c.dispatch(Command::EditTask {
        id,
        title: "  rewrite the draft  ".into(),
        notes: Some("  two paragraphs\n\nwith detail  ".into()),
        project: Some(project),
        section: Some(section),
        priority: Priority::P1,
        due_on: Some(date(2026, 12, 2)),
        deadline_on: Some(date(2026, 12, 4)),
    })
    .unwrap();

    let edited = c.get(id).unwrap();
    assert_eq!(edited.title, "rewrite the draft");
    assert_eq!(
        edited.notes.as_deref(),
        Some("two paragraphs\n\nwith detail")
    );
    assert_eq!(edited.project_id, Some(project));
    assert_eq!(edited.section_id, Some(section));
    assert_eq!(edited.priority, Priority::P1);
    assert_eq!(edited.due_on, Some(date(2026, 12, 2)));
    assert_eq!(edited.deadline_on, Some(date(2026, 12, 4)));
    assert_eq!(c.sink().events().len(), events_before + 1);
    assert_eq!(
        c.sink().events().last().unwrap().kind,
        EventKind::TaskEdited
    );
    assert_eq!(c.sink().undo_entries(10).len(), 1);
    c.undo().unwrap();
    assert_eq!(c.get(id).unwrap(), original);
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one refusal case per block reads clearest as a single table of the command's guards"
)]
fn edit_task_refuses_invalid_input_and_writes_nothing() {
    fn fresh() -> (Controller<MemSink>, TaskId, Task) {
        let task = active_candidate("draft", Priority::P4, Kind::Admin);
        let id = task.id;
        let original = task.clone();
        (controller_with(vec![task], test_clock()), id, original)
    }

    // Empty or whitespace-only title.
    let (mut c, id, original) = fresh();
    assert_eq!(
        c.dispatch(Command::EditTask {
            id,
            title: "   ".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::EmptyTitle)
    );
    assert_eq!(c.get(id).unwrap(), original);

    // A 501-grapheme title.
    let (mut c, id, original) = fresh();
    assert!(matches!(
        c.dispatch(Command::EditTask {
            id,
            title: "x".repeat(501),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::TitleTooLong { .. })
    ));
    assert_eq!(c.get(id).unwrap(), original);

    // 10_001-grapheme notes.
    let (mut c, id, original) = fresh();
    assert!(matches!(
        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: Some("x".repeat(10_001)),
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::NotesTooLong { .. })
    ));
    assert_eq!(c.get(id).unwrap(), original);

    // A 500-emoji title is accepted; a 501-emoji title is refused. The
    // family emoji is one grapheme cluster but many bytes, proving the
    // count is graphemes, not bytes.
    let (mut c, id, _) = fresh();
    c.dispatch(Command::EditTask {
        id,
        title: "👨‍👩‍👧‍👦".repeat(500),
        notes: None,
        project: None,
        section: None,
        priority: Priority::P4,
        due_on: None,
        deadline_on: None,
    })
    .unwrap();
    let (mut c, id, original) = fresh();
    assert!(matches!(
        c.dispatch(Command::EditTask {
            id,
            title: "👨‍👩‍👧‍👦".repeat(501),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::TitleTooLong { .. })
    ));
    assert_eq!(c.get(id).unwrap(), original);

    // An archived project.
    let (mut c, id, original) = fresh();
    let project = add_project(&mut c, "Old");
    c.dispatch(Command::ArchiveProject(project)).unwrap();
    assert_eq!(
        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: None,
            project: Some(project),
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::ArchivedProject)
    );
    assert_eq!(c.get(id).unwrap(), original);

    // A section belonging to another project.
    let (mut c, id, original) = fresh();
    let alpha = add_project(&mut c, "Alpha");
    let beta = add_project(&mut c, "Beta");
    let section = add_section(&mut c, alpha, "Ops");
    assert_eq!(
        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: None,
            project: Some(beta),
            section: Some(section),
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::SectionProjectMismatch)
    );
    assert_eq!(c.get(id).unwrap(), original);

    // A due date after the deadline.
    let (mut c, id, original) = fresh();
    assert_eq!(
        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: Some(date(2026, 12, 5)),
            deadline_on: Some(date(2026, 12, 4)),
        }),
        Err(DomainError::DueAfterDeadline {
            due_on: date(2026, 12, 5),
            deadline_on: date(2026, 12, 4),
        })
    );
    assert_eq!(c.get(id).unwrap(), original);

    // An unknown task id.
    let mut c = empty_controller();
    assert!(matches!(
        c.dispatch(Command::EditTask {
            id: TaskId::new(),
            title: "draft".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::NotFound(_))
    ));
}

#[test]
fn edit_task_auto_holds_an_urgent_edit_like_set_priority() {
    let day = date(2026, 11, 25);
    let block = block_on(day, 540, 660, BlockKind::Admin);
    let task = active_candidate("urgent", Priority::P2, Kind::Admin);
    let mut c = controller_with_templates(
        vec![task.clone()],
        vec![block],
        Vec::new(),
        Vec::new(),
        SharedClock::at(day),
    );

    c.dispatch(Command::EditTask {
        id: task.id,
        title: "urgent".into(),
        notes: None,
        project: None,
        section: None,
        priority: Priority::P1,
        due_on: None,
        deadline_on: None,
    })
    .unwrap();

    assert_eq!(c.held().len(), 1);
    assert_eq!(c.held()[0].task_id, task.id);
    let kinds: Vec<EventKind> = c.sink().events().iter().map(|event| event.kind).collect();
    assert!(kinds.contains(&EventKind::TaskEdited));
    assert!(kinds.contains(&EventKind::HeldArrived));

    c.undo().unwrap();
    assert_eq!(c.get(task.id).unwrap().priority, Priority::P2);
    assert_eq!(c.held(), [] as [&HeldItem; 0]);

    c.redo().unwrap();
    assert_eq!(c.get(task.id).unwrap().priority, Priority::P1);
    assert_eq!(c.held().len(), 1);
    assert_eq!(c.held()[0].task_id, task.id);
}

#[test]
fn saving_an_unchanged_edit_writes_nothing() {
    let task = active_candidate("draft", Priority::P4, Kind::Admin);
    let id = task.id;
    let mut c = controller_with(vec![task], test_clock());
    let events_before = c.sink().events().len();
    let journal_before = c.sink().journal().len();
    let updated_before = c.get(id).unwrap().updated_at;

    assert_eq!(
        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        })
        .unwrap(),
        Change::Updated(id)
    );
    assert_eq!(c.sink().events().len(), events_before);
    assert_eq!(c.sink().journal().len(), journal_before);
    assert_eq!(c.get(id).unwrap().updated_at, updated_before);
}

#[test]
fn saving_an_unchanged_edit_after_the_clock_moves_writes_nothing() {
    let task = active_candidate("draft", Priority::P4, Kind::Admin);
    let id = task.id;
    // The task's `updated_at` is 09:00 (from `active_candidate`); make the
    // controller's now later so a timestamp-blind comparison would wrongly
    // report a change and write a spurious event and undo entry.
    let clock = FixedClock {
        now: ts_within(date(2026, 11, 25), 11, 0),
        date: date(2026, 11, 25),
    };
    let mut c = controller_with(vec![task], clock);
    let events_before = c.sink().events().len();
    let journal_before = c.sink().journal().len();
    let updated_before = c.get(id).unwrap().updated_at;

    assert_eq!(
        c.dispatch(Command::EditTask {
            id,
            title: "draft".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P4,
            due_on: None,
            deadline_on: None,
        })
        .unwrap(),
        Change::Updated(id)
    );
    assert_eq!(c.sink().events().len(), events_before);
    assert_eq!(c.sink().journal().len(), journal_before);
    assert_eq!(c.get(id).unwrap().updated_at, updated_before);
}

#[test]
fn edit_task_clears_project_and_section_with_none() {
    let task = active_candidate("draft", Priority::P4, Kind::Admin);
    let id = task.id;
    let mut c = controller_with(vec![task], test_clock());
    let project = add_project(&mut c, "Home");
    let section = add_section(&mut c, project, "Kitchen");

    c.dispatch(Command::EditTask {
        id,
        title: "draft".into(),
        notes: None,
        project: Some(project),
        section: Some(section),
        priority: Priority::P4,
        due_on: None,
        deadline_on: None,
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().project_id, Some(project));
    assert_eq!(c.get(id).unwrap().section_id, Some(section));

    c.dispatch(Command::EditTask {
        id,
        title: "draft".into(),
        notes: None,
        project: None,
        section: None,
        priority: Priority::P4,
        due_on: None,
        deadline_on: None,
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().project_id, None);
    assert_eq!(c.get(id).unwrap().section_id, None);
}
