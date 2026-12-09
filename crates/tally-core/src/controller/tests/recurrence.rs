//! Setting, changing and clearing a repeat rule, and the due-date guard.

use proptest::prelude::*;

use super::*;
use crate::day::PreferredBlockFit;
use crate::day::default_template;
use crate::recurrence::{PreferredBlock, Recurrence};
use crate::recurrence::{WeekdaySet, parse_rule};
use crate::task::Kind;
use crate::test_support::*;

/// Tuesday.
fn today() -> LocalDate {
    date(2026, 12, 8)
}

/// A controller at [`today`] whose stored templates are the defaults.
fn controller(tasks: Vec<Task>) -> Controller<MemSink> {
    controller_with_blocks(tasks, Vec::new())
}

/// [`controller`] with `blocks` already on the calendar.
fn controller_with_blocks(tasks: Vec<Task>, blocks: Vec<Block>) -> Controller<MemSink> {
    controller_at(tasks, blocks, FixedClock::at(today()))
}

/// [`controller_with_blocks`] on `clock`.
fn controller_at(tasks: Vec<Task>, blocks: Vec<Block>, clock: FixedClock) -> Controller<MemSink> {
    let templates = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ]
    .into_iter()
    .map(|day| (day, default_template(day)))
    .collect();
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates,
            tasks: tasks.clone(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: blocks.clone(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: crate::CalendarPrefs::default(),
        },
        MemSink::seeded(tasks, blocks),
        Box::new(clock),
    )
}

fn active(kind: Kind, due_on: Option<LocalDate>) -> Task {
    let now = FixedClock::at(today()).now;
    let mut task = Task::new("water the plants", now).unwrap();
    task.state = State::Active;
    task.activated_at = Some(now);
    task.kind = kind;
    task.due_on = due_on;
    task
}

fn rule(text: &str) -> Recurrence {
    parse_rule(text, today()).unwrap()
}

fn set(
    c: &mut Controller<MemSink>,
    id: TaskId,
    rule: Option<Recurrence>,
    block: Option<PreferredBlock>,
) -> Result<Change, DomainError> {
    c.dispatch(Command::SetRecurrence { id, rule, block })
}

#[test]
fn set_recurrence_snaps_due_and_sets_anchor() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);

    set(&mut c, id, Some(rule("every mon")), None).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.recurrence, Some(rule("every mon")));
    assert_eq!(task.due_on, Some(date(2026, 12, 14)));
    assert_eq!(task.recur_anchor, Some(date(2026, 12, 14)));
    assert_eq!(task.series_id, Some(id));
    assert_eq!(task.state, State::Active);
    assert_eq!(
        c.sink().stored(id).unwrap(),
        &task,
        "the change is persisted"
    );
    assert_eq!(c.undo().unwrap().label, "edit task");
    let task = c.get(id).unwrap();
    assert_eq!(task.recurrence, None);
    assert_eq!(task.due_on, Some(date(2026, 12, 9)));
}

#[test]
fn set_recurrence_on_undated_task_starts_today() {
    let task = active(Kind::Admin, None);
    let id = task.id;
    let mut c = controller(vec![task]);

    set(&mut c, id, Some(rule("every 3 days")), None).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.due_on, Some(today()));
    assert_eq!(task.recur_anchor, Some(today()));
}

#[test]
fn set_recurrence_leaves_an_inbox_task_in_the_inbox() {
    let mut task = active(Kind::Admin, None);
    task.state = State::Inbox;
    task.activated_at = None;
    let id = task.id;
    let mut c = controller(vec![task]);

    set(&mut c, id, Some(rule("every fri")), None).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.state, State::Inbox);
    assert_eq!(task.due_on, Some(date(2026, 12, 11)));
}

#[test]
fn same_rule_with_new_due_does_not_snap() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    set(&mut c, id, Some(rule("every mon")), None).unwrap();

    c.dispatch(Command::SetDueOn {
        id,
        due_on: Some(date(2026, 12, 16)),
    })
    .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(
        task.due_on,
        Some(date(2026, 12, 16)),
        "a moved due date stays"
    );
    assert_eq!(task.recur_anchor, Some(date(2026, 12, 14)));

    let block = PreferredBlock {
        start_min: 900,
        kind: BlockKind::Admin,
    };
    set(&mut c, id, Some(rule("every mon")), Some(block)).unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(task.due_on, Some(date(2026, 12, 16)));
    assert_eq!(task.recur_anchor, Some(date(2026, 12, 14)));
    assert_eq!(task.pref_block, Some(block), "only the block changes");
}

#[test]
fn a_different_rule_resets_the_anchor_from_the_current_due_date() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    set(&mut c, id, Some(rule("every mon")), None).unwrap();

    set(&mut c, id, Some(rule("every thu")), None).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.due_on, Some(date(2026, 12, 17)));
    assert_eq!(task.recur_anchor, Some(date(2026, 12, 17)));
    assert_eq!(task.series_id, Some(id), "the series keeps its id");
}

#[test]
fn clearing_the_rule_keeps_the_series_id_and_the_due_date() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    let block = PreferredBlock {
        start_min: 900,
        kind: BlockKind::Admin,
    };
    set(&mut c, id, Some(rule("every mon")), Some(block)).unwrap();

    set(&mut c, id, None, Some(block)).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.recurrence, None);
    assert_eq!(task.recur_anchor, None);
    assert_eq!(task.pref_block, None);
    assert_eq!(task.series_id, Some(id), "kept for history");
    assert_eq!(task.due_on, Some(date(2026, 12, 14)));
}

#[test]
fn a_block_without_a_rule_is_ignored() {
    let task = active(Kind::Admin, None);
    let id = task.id;
    let mut c = controller(vec![task]);

    set(
        &mut c,
        id,
        None,
        Some(PreferredBlock {
            start_min: 900,
            kind: BlockKind::Admin,
        }),
    )
    .unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.pref_block, None);
    assert_eq!(task.recurrence, None);
    assert_eq!(task.series_id, None);
}

#[test]
fn clearing_due_on_a_recurring_task_is_refused() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    set(&mut c, id, Some(rule("every mon")), None).unwrap();
    let before = c.get(id).unwrap();
    let events = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::SetDueOn { id, due_on: None }),
        Err(DomainError::RecurringNeedsDue)
    );
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), events);

    assert_eq!(
        c.dispatch(Command::EditTask {
            id,
            title: before.title.clone(),
            notes: None,
            project: None,
            section: None,
            priority: before.priority,
            due_on: None,
            deadline_on: None,
        }),
        Err(DomainError::RecurringNeedsDue)
    );
    assert_eq!(c.get(id).unwrap(), before);
    assert_eq!(c.sink().events().len(), events);
}

#[test]
fn edit_task_moving_the_due_date_of_a_recurring_task_does_not_snap() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    set(&mut c, id, Some(rule("every mon")), None).unwrap();
    let before = c.get(id).unwrap();

    c.dispatch(Command::EditTask {
        id,
        title: before.title.clone(),
        notes: None,
        project: None,
        section: None,
        priority: before.priority,
        due_on: Some(date(2026, 12, 16)),
        deadline_on: None,
    })
    .unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.due_on, Some(date(2026, 12, 16)));
    assert_eq!(task.recur_anchor, Some(date(2026, 12, 14)));
}

#[test]
fn clearing_rule_then_due_in_one_group_succeeds() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    set(&mut c, id, Some(rule("every mon")), None).unwrap();
    let recurring = c.get(id).unwrap();

    c.dispatch_group(vec![
        Command::SetRecurrence {
            id,
            rule: None,
            block: None,
        },
        Command::SetDueOn { id, due_on: None },
    ])
    .unwrap();

    let task = c.get(id).unwrap();
    assert_eq!((task.recurrence, task.due_on), (None, None));
    assert!(c.can_undo());
    c.undo().unwrap();
    assert_eq!(c.get(id).unwrap(), recurring, "one undo restores both");
}

#[test]
fn dispatch_then_captures_and_sets_a_rule_as_one_undo_entry() {
    let mut c = controller(Vec::new());

    let changes = c
        .dispatch_then(Command::Capture("water plants".to_owned()), |change| {
            let Change::Captured(id) = change else {
                return Vec::new();
            };
            vec![Command::SetRecurrence {
                id: *id,
                rule: Some(rule("every mon")),
                block: None,
            }]
        })
        .unwrap();

    let Change::Captured(id) = changes[0] else {
        panic!("expected Captured, got {:?}", changes[0]);
    };
    assert_eq!(c.get(id).unwrap().recurrence, Some(rule("every mon")));
    c.undo().unwrap();
    assert!(
        c.get(id).is_none(),
        "one undo removes the capture and the rule"
    );
}

#[test]
fn committed_block_of_other_kind_is_refused() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    let events = c.sink().events().len();

    assert_eq!(
        set(
            &mut c,
            id,
            Some(rule("every mon")),
            Some(PreferredBlock {
                start_min: 540,
                kind: BlockKind::Deep,
            }),
        ),
        Err(DomainError::PreferredBlockWrongKind)
    );
    let task = c.get(id).unwrap();
    assert_eq!((task.recurrence, task.pref_block), (None, None));
    assert_eq!(c.sink().events().len(), events);
}

#[test]
fn matching_flexible_and_unknown_blocks_are_accepted() {
    let deep = active(Kind::Deep, Some(date(2026, 12, 9)));
    let admin = active(Kind::Admin, Some(date(2026, 12, 9)));
    let (deep_id, admin_id) = (deep.id, admin.id);
    let mut c = controller(vec![deep, admin]);
    let every_mon = Some(rule("every mon"));

    for (id, block) in [
        // A Committed block of the task's own kind.
        (deep_id, (540, BlockKind::Deep)),
        // A Flexible block takes any kind.
        (admin_id, (660, BlockKind::Reactive)),
        // A pair in no template: templates may change later.
        (admin_id, (480, BlockKind::Deep)),
    ] {
        let block = PreferredBlock {
            start_min: block.0,
            kind: block.1,
        };
        set(&mut c, id, every_mon, Some(block)).unwrap();
        assert_eq!(c.get(id).unwrap().pref_block, Some(block));
    }
}

#[test]
fn deadline_edits_and_due_today_never_clear_a_recurring_due_date() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    set(&mut c, id, Some(rule("every mon")), None).unwrap();
    // A deadline that has already passed: "due today" would clear the due date.
    let mut past = c.get(id).unwrap();
    past.deadline_on = Some(date(2026, 12, 1));
    let mut c = controller(vec![past.clone()]);
    let events = c.sink().events().len();

    assert_eq!(
        c.dispatch(Command::SetDueToday(id)),
        Err(DomainError::RecurringNeedsDue)
    );
    assert_eq!(c.get(id).unwrap(), past);
    assert_eq!(
        c.dispatch(Command::SetDeadlineOn {
            id,
            deadline_on: Some(date(2026, 12, 10)),
        }),
        Err(DomainError::RecurringNeedsDue),
        "a deadline before the due date would clear it (R17)"
    );
    assert_eq!(c.get(id).unwrap(), past);
    assert_eq!(c.sink().events().len(), events);

    c.dispatch(Command::SetDeadlineOn {
        id,
        deadline_on: Some(date(2026, 12, 20)),
    })
    .unwrap();
    let task = c.get(id).unwrap();
    assert_eq!(
        (task.due_on, task.deadline_on),
        (Some(date(2026, 12, 14)), Some(date(2026, 12, 20))),
        "a later deadline is fine"
    );
}

#[test]
fn snapping_past_the_deadline_is_refused() {
    let mut task = active(Kind::Admin, Some(date(2026, 12, 9)));
    task.deadline_on = Some(date(2026, 12, 11));
    let id = task.id;
    let mut c = controller(vec![task.clone()]);
    let events = c.sink().events().len();

    assert_eq!(
        set(&mut c, id, Some(rule("every mon")), None),
        Err(DomainError::DueAfterDeadline {
            due_on: date(2026, 12, 14),
            deadline_on: date(2026, 12, 11),
        })
    );
    assert_eq!(c.get(id).unwrap(), task);
    assert_eq!(c.sink().events().len(), events);
}

#[test]
fn changing_the_preferred_block_resets_the_offered_marker() {
    let task = active(Kind::Admin, Some(date(2026, 12, 9)));
    let id = task.id;
    let mut c = controller(vec![task]);
    let admin = PreferredBlock {
        start_min: 900,
        kind: BlockKind::Admin,
    };
    let reactive = PreferredBlock {
        start_min: 660,
        kind: BlockKind::Reactive,
    };
    set(&mut c, id, Some(rule("every mon")), Some(admin)).unwrap();
    let offered = |c: &Controller<MemSink>| {
        let mut task = c.get(id).unwrap();
        task.pref_block_offered_on = Some(today());
        controller(vec![task])
    };

    let mut same = offered(&c);
    set(&mut same, id, Some(rule("every mon")), Some(admin)).unwrap();
    assert_eq!(
        same.get(id).unwrap().pref_block_offered_on,
        Some(today()),
        "the same block keeps the marker"
    );

    let mut other = offered(&c);
    set(&mut other, id, Some(rule("every mon")), Some(reactive)).unwrap();
    assert_eq!(other.get(id).unwrap().pref_block_offered_on, None);

    let mut cleared = offered(&c);
    set(&mut cleared, id, Some(rule("every mon")), None).unwrap();
    assert_eq!(cleared.get(id).unwrap().pref_block_offered_on, None);

    c = offered(&c);
    set(&mut c, id, None, None).unwrap();
    assert_eq!(
        c.get(id).unwrap().pref_block_offered_on,
        None,
        "stopping the series"
    );
}

/// An active copy of a series repeating by `text`, anchored and due on `due`.
fn recurring(text: &str, due: LocalDate) -> Task {
    let mut task = active(Kind::Admin, Some(due));
    task.recurrence = Some(rule(text));
    task.recur_anchor = Some(due);
    task.series_id = Some(task.id);
    task
}

/// Unpacks a [`Change::Recurred`], failing on any other change.
fn recurred(change: Change) -> (TaskId, TaskId, LocalDate, bool, bool) {
    match change {
        Change::Recurred {
            id,
            next,
            next_due,
            skipped,
            dropped,
        } => (id, next, next_due, skipped, dropped),
        other => panic!("expected Recurred, got {other:?}"),
    }
}

/// Open (non-terminal) copies of `series`, including future ones.
fn open_copies(c: &Controller<MemSink>, series: TaskId) -> Vec<Task> {
    let query = Query {
        include_snoozed: true,
        ..Query::new(c.now())
    };
    c.tasks(&query)
        .into_iter()
        .filter(|task| task.series_id == Some(series) && !task.is_terminal())
        .cloned()
        .collect()
}

#[test]
fn completing_a_recurring_task_creates_the_next_copy() {
    let mut task = recurring("every 3 days", today());
    task.notes = Some("the fern too".into());
    task.priority = Priority::P2;
    task.estimate_min = Some(15);
    let id = task.id;
    let mut c = controller(vec![task]);

    let (done, next, next_due, skipped, dropped) =
        recurred(c.dispatch(Command::Complete(id)).unwrap());

    assert_eq!(done, id);
    assert_ne!(next, id);
    assert_eq!(next_due, date(2026, 12, 11));
    assert!(!skipped);
    assert!(!dropped);
    assert_eq!(c.get(id).unwrap().state, State::Done);

    let copy = c.get(next).unwrap();
    assert_eq!(copy.state, State::Active);
    assert_eq!(copy.activated_at, Some(c.now()));
    assert_eq!(copy.started_at, None);
    assert_eq!(copy.due_on, Some(date(2026, 12, 11)));
    assert_eq!(copy.deadline_on, None);
    assert_eq!(copy.series_id, Some(id));
    assert_eq!(copy.recur_anchor, Some(today()));
    assert_eq!(copy.recurrence, Some(rule("every 3 days")));
    assert_eq!(copy.title, "water the plants");
    assert_eq!(copy.notes.as_deref(), Some("the fern too"));
    assert_eq!(copy.priority, Priority::P2);
    assert_eq!(copy.estimate_min, Some(15));
    assert_eq!(c.sink().stored(next), Some(&copy), "the copy is persisted");
    let captured = c
        .sink()
        .events()
        .iter()
        .find(|event| event.task_id == Some(next))
        .unwrap();
    assert_eq!(captured.kind, EventKind::Captured);
}

#[test]
fn late_completion_skips_and_flags() {
    let task = recurring("every 3 days", date(2026, 12, 1));
    let id = task.id;
    let mut c = controller(vec![task]);

    let (_, next, next_due, skipped, _) = recurred(c.dispatch(Command::Complete(id)).unwrap());

    assert_eq!(next_due, date(2026, 12, 10));
    assert!(skipped);
    assert_eq!(c.get(next).unwrap().due_on, Some(date(2026, 12, 10)));
}

#[test]
fn dropping_a_recurring_task_also_continues() {
    let task = recurring("every 3 days", today());
    let id = task.id;
    let mut c = controller(vec![task]);

    let (done, next, next_due, skipped, dropped) = recurred(c.dispatch(Command::Drop(id)).unwrap());

    assert_eq!(done, id);
    assert!(dropped);
    assert!(!skipped);
    assert_eq!(next_due, date(2026, 12, 11));
    assert_eq!(c.get(id).unwrap().state, State::Dropped);
    assert_eq!(c.get(next).unwrap().state, State::Active);
}

#[test]
fn undo_removes_next_copy_and_restores_the_finished_one() {
    let task = recurring("every 3 days", today());
    let id = task.id;
    let mut c = controller(vec![task.clone()]);

    let (_, next, ..) = recurred(c.dispatch(Command::Complete(id)).unwrap());
    let copy = c.get(next).unwrap();

    c.undo().unwrap();
    assert!(c.get(next).is_none());
    assert!(c.sink().stored(next).is_none());
    assert_eq!(c.get(id).unwrap(), task, "the original is open again");
    assert_eq!(open_copies(&c, id).len(), 1);

    c.redo().unwrap();
    assert_eq!(c.get(next).unwrap(), copy, "the same copy, same id");
    assert_eq!(c.get(id).unwrap().state, State::Done);
    assert_eq!(open_copies(&c, id).len(), 1);
}

#[test]
fn deadline_offset_is_kept() {
    let mut task = recurring("every 7 days", today());
    task.deadline_on = Some(date(2026, 12, 10));
    let id = task.id;
    let mut c = controller(vec![task]);

    let (_, next, next_due, ..) = recurred(c.dispatch(Command::Complete(id)).unwrap());

    assert_eq!(next_due, date(2026, 12, 15));
    assert_eq!(c.get(next).unwrap().deadline_on, Some(date(2026, 12, 17)));
}

#[test]
fn completing_a_started_waiting_copy_yields_a_plain_active_copy() {
    let now = FixedClock::at(today()).now;
    let mut started = recurring("every 3 days", today());
    started.started_at = Some(now);
    let mut waiting = recurring("every 3 days", today());
    waiting
        .delegate(PersonId::new(), today(), today(), now)
        .unwrap();

    for task in [started, waiting] {
        let id = task.id;
        let mut c = controller(vec![task]);
        let wip_before = c.wip().0;

        let (_, next, ..) = recurred(c.dispatch(Command::Complete(id)).unwrap());

        let copy = c.get(next).unwrap();
        assert_eq!(copy.state, State::Active);
        assert_eq!(copy.started_at, None);
        assert_eq!(copy.assignee_id, None);
        assert_eq!(copy.delegated_at, None);
        assert_eq!(copy.chase_on, None);
        assert_eq!(c.wip().0, wip_before.saturating_sub(1));
    }
}

#[test]
fn next_copy_with_p1_is_not_held_while_upcoming() {
    let block = Block::new(
        today(),
        540,
        660,
        BlockKind::Admin,
        Flexibility::Committed,
        FixedClock::at(today()).now,
    )
    .unwrap();
    let mut task = recurring("every 3 days", today());
    task.priority = Priority::P1;
    let id = task.id;
    let mut c = controller_with_blocks(vec![task], vec![block]);

    let (_, next, ..) = recurred(c.dispatch(Command::Complete(id)).unwrap());

    assert_eq!(c.get(next).unwrap().priority, Priority::P1);
    assert_eq!(c.held(), [] as [&HeldItem; 0]);

    // Control: the same day does hold the copy once it is made P1 while due.
    let mut due_today = c.get(next).unwrap();
    due_today.due_on = Some(today());
    due_today.priority = Priority::P2;
    let mut c = controller_with_blocks(
        vec![due_today],
        c.blocks(today()).into_iter().cloned().collect(),
    );
    c.dispatch(Command::SetPriority {
        id: next,
        priority: Priority::P1,
    })
    .unwrap();
    assert_eq!(c.held().len(), 1);
}

fn admin_block_today() -> Block {
    Block::new(
        today(),
        540,
        660,
        BlockKind::Admin,
        Flexibility::Committed,
        FixedClock::at(today()).now,
    )
    .unwrap()
}

#[test]
fn p1_on_an_upcoming_copy_does_not_hold_it() {
    let task = recurring("every 3 days", date(2026, 12, 11));
    let id = task.id;
    let mut c = controller_with_blocks(vec![task], vec![admin_block_today()]);

    c.dispatch(Command::SetPriority {
        id,
        priority: Priority::P1,
    })
    .unwrap();

    assert_eq!(c.get(id).unwrap().priority, Priority::P1);
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
}

#[test]
fn accepting_a_p1_rule_due_later_does_not_hold_it() {
    let mut c = controller_with_blocks(Vec::new(), vec![admin_block_today()]);

    let Change::Captured(id) = c
        .dispatch(Command::Capture("Pay rent *monthly on the 1st !p1".into()))
        .unwrap()
    else {
        panic!("expected Captured");
    };
    c.dispatch(Command::Accept(id)).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.due_on, Some(date(2027, 1, 1)));
    assert!(task.is_upcoming(today()));
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
}

fn arb_rule() -> impl Strategy<Value = Recurrence> {
    let weekdays = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];
    prop_oneof![
        (1u16..=365).prop_map(Recurrence::EveryDays),
        (1u8..=52, 1u8..128).prop_map(move |(interval, bits)| {
            let days: Vec<Weekday> = weekdays
                .iter()
                .enumerate()
                .filter(|(i, _)| bits & (1 << i) != 0)
                .map(|(_, d)| *d)
                .collect();
            Recurrence::EveryWeeks {
                interval,
                days: WeekdaySet::from_days(&days),
            }
        }),
        (1u8..=31).prop_map(|day| Recurrence::Monthly { day }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn any_rule_on_any_due_date_puts_due_on_its_own_anchor(
        rule in arb_rule(),
        due in proptest::option::of(-400i32..400),
    ) {
        let due_on = due.map(|n| today().saturating_add(n.days()));
        let task = active(Kind::Admin, due_on);
        let id = task.id;
        let mut c = controller(vec![task]);

        set(&mut c, id, Some(rule), None).unwrap();

        let task = c.get(id).unwrap();
        let anchor = task.recur_anchor.unwrap();
        prop_assert_eq!(task.due_on, Some(anchor));
        prop_assert!(anchor >= due_on.unwrap_or_else(today));
        prop_assert_eq!(rule.first_on_or_after(anchor, anchor), anchor);
        prop_assert_eq!(task.series_id, Some(id));
    }

    #[test]
    fn completing_any_copy_leaves_exactly_one_open_copy_on_the_grid(
        rule in arb_rule(),
        anchor_offset in -400i32..60,
        due_step in 0i32..400,
        drop in any::<bool>(),
    ) {
        let anchor = rule.snap(today().saturating_add(anchor_offset.days()));
        let due = rule.first_on_or_after(anchor, anchor.saturating_add(due_step.days()));
        let mut task = active(Kind::Admin, Some(due));
        task.recurrence = Some(rule);
        task.recur_anchor = Some(anchor);
        task.series_id = Some(task.id);
        let id = task.id;
        let mut c = controller(vec![task]);

        let cmd = if drop { Command::Drop(id) } else { Command::Complete(id) };
        let (_, next, next_due, skipped, dropped) = recurred(c.dispatch(cmd).unwrap());

        prop_assert!(next_due > due.max(today()));
        prop_assert_eq!(rule.first_on_or_after(anchor, next_due), next_due);
        prop_assert_eq!(skipped, next_due != rule.next_after(anchor, due));
        prop_assert_eq!(dropped, drop);
        let open = open_copies(&c, id);
        prop_assert_eq!(open.len(), 1);
        prop_assert_eq!(open[0].id, next);
        prop_assert_eq!(open[0].due_on, Some(next_due));
        prop_assert_eq!(open[0].recur_anchor, Some(anchor));
    }
}

/// Every task id the proposal for `date` mentions, placed or not.
fn proposed(c: &Controller<MemSink>, date: LocalDate) -> Vec<TaskId> {
    let proposal = c.proposal(date);
    proposal
        .blocks
        .iter()
        .flat_map(|block| block.items.iter())
        .chain(proposal.unplanned.iter())
        .map(|item| item.task_id)
        .collect()
}

#[test]
fn upcoming_copy_is_not_a_planning_candidate() {
    let due = date(2026, 12, 11);
    let copy = recurring("every 3 days", due);
    let id = copy.id;
    let c = controller(vec![copy.clone()]);

    assert!(!proposed(&c, today()).contains(&id));
    assert!(
        !proposed(&c, due).contains(&id),
        "the clock decides, not the date planned"
    );
    assert!(!c.unscheduled_active().iter().any(|task| task.id == id));
    assert_eq!(c.tasks(&Query::new(c.now())).len(), 0);

    let c = controller_with(vec![copy], FixedClock::at(due));
    assert!(proposed(&c, due).contains(&id));
    assert!(c.unscheduled_active().iter().any(|task| task.id == id));
}

#[test]
fn a_non_recurring_task_due_later_is_still_a_candidate() {
    let task = active(Kind::Admin, Some(date(2026, 12, 11)));
    let id = task.id;
    let c = controller(vec![task]);

    assert!(proposed(&c, today()).contains(&id));
    assert!(c.unscheduled_active().iter().any(|task| task.id == id));
    assert_eq!(c.tasks(&Query::new(c.now())).len(), 1);
}

#[test]
fn rollover_still_sees_an_upcoming_copy() {
    let block = Block::new(
        date(2026, 12, 7),
        540,
        660,
        BlockKind::Admin,
        Flexibility::Committed,
        FixedClock::at(today()).now,
    )
    .unwrap();
    let mut copy = recurring("every 3 days", date(2026, 12, 11));
    copy.block_id = Some(block.id);
    copy.planned_order = Some(0);
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![block]);

    assert_eq!(c.rollover(today()).unwrap(), [id]);
}

/// The 15:00 Admin block of the default template.
fn admin_at_three() -> PreferredBlock {
    PreferredBlock {
        start_min: 900,
        kind: BlockKind::Admin,
    }
}

/// A recurring copy due `due` that prefers the 15:00 Admin block.
fn preferring(due: LocalDate) -> Task {
    let mut task = recurring("every 3 days", due);
    task.pref_block = Some(admin_at_three());
    task
}

/// The id of the block on `date` starting at `start_min`.
fn block_at(c: &Controller<MemSink>, date: LocalDate, start_min: u16) -> BlockId {
    c.blocks(date)
        .into_iter()
        .find(|block| block.start_min == start_min)
        .unwrap()
        .id
}

#[test]
fn materialising_a_day_plans_a_due_copy_into_its_block() {
    let due = date(2026, 12, 11);
    let copy = preferring(due);
    let id = copy.id;
    let mut c = controller(vec![copy]);

    c.materialise_day(due).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.block_id, Some(block_at(&c, due, 900)));
    assert_eq!(task.planned_order, Some(0));
    assert_eq!(task.pref_block_offered_on, Some(due));
    assert_eq!(c.sink().stored(id), Some(&task), "the plan is persisted");
    let planned = c
        .sink()
        .events()
        .iter()
        .rev()
        .find(|event| event.task_id == Some(id))
        .unwrap();
    assert_eq!(planned.kind, EventKind::TaskPlanned);
}

#[test]
fn materialising_a_later_day_leaves_an_earlier_copy_alone() {
    let copy = preferring(today());
    let id = copy.id;
    let mut c = controller(vec![copy.clone()]);

    c.materialise_day(date(2026, 12, 11)).unwrap();

    assert_eq!(
        c.get(id).unwrap(),
        copy,
        "only today offers an overdue or earlier copy a block"
    );
}

#[test]
fn full_block_leaves_copy_unplanned_but_marked() {
    let now = FixedClock::at(today()).now;
    let block = Block::new(
        today(),
        900,
        1020,
        BlockKind::Admin,
        Flexibility::Flexible,
        now,
    )
    .unwrap();
    let mut filler = active(Kind::Admin, None);
    filler.estimate_min = Some(120);
    filler.block_id = Some(block.id);
    filler.planned_order = Some(0);
    let copy = preferring(today());
    let id = copy.id;
    let mut c = controller_with_blocks(vec![filler, copy], vec![block]);

    assert_eq!(c.plan_recurring(today()).unwrap(), Vec::<TaskId>::new());

    let task = c.get(id).unwrap();
    assert_eq!(task.block_id, None);
    assert_eq!(task.pref_block_offered_on, Some(today()));
    assert_eq!(c.sink().stored(id), Some(&task), "the marker is persisted");
    let marked = c.sink().events().last().unwrap();
    assert_eq!(marked.task_id, Some(id));
    assert_eq!(marked.kind, EventKind::TaskEdited);
}

#[test]
fn a_moved_or_missing_block_leaves_copy_unplanned_but_marked() {
    let mut copy = preferring(today());
    copy.pref_block = Some(PreferredBlock {
        start_min: 600,
        kind: BlockKind::Admin,
    });
    let id = copy.id;
    let mut c = controller(vec![copy]);

    c.materialise_day(today()).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.block_id, None);
    assert_eq!(task.pref_block_offered_on, Some(today()));
}

#[test]
fn unplanned_by_hand_is_not_replanned_same_day() {
    let copy = preferring(today());
    let id = copy.id;
    let mut c = controller(vec![copy]);
    c.materialise_day(today()).unwrap();
    assert!(c.get(id).unwrap().block_id.is_some());

    c.dispatch(Command::UnplanTask(id)).unwrap();
    assert_eq!(c.plan_recurring(today()).unwrap(), Vec::<TaskId>::new());

    let task = c.get(id).unwrap();
    assert_eq!(task.block_id, None);
    assert_eq!(task.pref_block_offered_on, Some(today()));
}

#[test]
fn overdue_copy_is_offered_todays_block() {
    let copy = preferring(date(2026, 12, 7));
    let id = copy.id;
    let mut c = controller(Vec::new());
    c.materialise_day(today()).unwrap();
    let mut c =
        controller_with_blocks(vec![copy], c.blocks(today()).into_iter().cloned().collect());

    assert_eq!(c.plan_recurring(today()).unwrap(), [id]);

    let task = c.get(id).unwrap();
    assert_eq!(task.block_id, Some(block_at(&c, today(), 900)));
    assert_eq!(task.pref_block_offered_on, Some(today()));
}

#[test]
fn waiting_held_planned_and_plain_tasks_are_left_alone() {
    let mut waiting = preferring(today());
    waiting.state = State::Waiting;
    let mut plain = active(Kind::Admin, Some(today()));
    plain.series_id = None;
    let mut c = controller(vec![waiting.clone(), plain.clone()]);

    c.materialise_day(today()).unwrap();

    assert_eq!(c.get(waiting.id).unwrap(), waiting);
    assert_eq!(c.get(plain.id).unwrap(), plain);
}

#[test]
fn undo_of_completion_removes_an_auto_planned_next_copy() {
    let next_day = date(2026, 12, 11);
    let task = preferring(today());
    let id = task.id;
    let mut c = controller(vec![task.clone()]);
    c.materialise_day(next_day).unwrap();
    let block = block_at(&c, next_day, 900);

    let (_, next, next_due, ..) = recurred(c.dispatch(Command::Complete(id)).unwrap());
    assert_eq!(next_due, next_day);
    let copy = c.get(next).unwrap();
    assert_eq!(copy.block_id, Some(block), "planned during the completion");
    assert_eq!(copy.pref_block_offered_on, Some(next_day));
    assert_eq!(c.block_used_min(block), 30);

    c.undo().unwrap();
    assert!(c.get(next).is_none());
    assert!(c.sink().stored(next).is_none());
    assert_eq!(c.block_used_min(block), 0);
    assert_eq!(c.get(id).unwrap(), task);

    c.redo().unwrap();
    assert_eq!(c.get(next).unwrap(), copy, "the same copy, still planned");
    assert_eq!(c.block_used_min(block), 30);
}

/// An Admin block today from `start_min` to `end_min`.
fn admin_block(start_min: u16, end_min: u16) -> Block {
    let now = FixedClock::at(today()).now;
    Block::new(
        today(),
        start_min,
        end_min,
        BlockKind::Admin,
        Flexibility::Flexible,
        now,
    )
    .unwrap()
}

/// A copy due today preferring the Admin block at `start_min`.
fn preferring_at(start_min: u16) -> Task {
    let mut copy = preferring(today());
    copy.pref_block = Some(PreferredBlock {
        start_min,
        kind: BlockKind::Admin,
    });
    copy
}

/// A clock at `hour:minute` today.
fn clock_at(hour: i8, minute: i8) -> FixedClock {
    FixedClock {
        now: ts_within(today(), hour, minute),
        date: today(),
    }
}

#[test]
fn a_block_that_already_ended_today_is_not_a_target() {
    let copy = preferring_at(540);
    let id = copy.id;
    let mut c = controller_at(vec![copy], vec![admin_block(540, 600)], clock_at(17, 0));

    assert_eq!(c.plan_recurring(today()).unwrap(), Vec::<TaskId>::new());

    let task = c.get(id).unwrap();
    assert_eq!(task.block_id, None);
    assert_eq!(task.pref_block_offered_on, Some(today()), "still offered");
}

#[test]
fn a_block_ending_at_the_current_minute_has_ended() {
    let copy = preferring_at(960);
    let id = copy.id;
    let mut c = controller_at(vec![copy], vec![admin_block(960, 1020)], clock_at(17, 0));

    assert_eq!(c.plan_recurring(today()).unwrap(), Vec::<TaskId>::new());
    assert_eq!(c.get(id).unwrap().block_id, None);
}

#[test]
fn a_later_or_running_block_today_still_takes_the_copy() {
    for (start, end) in [(1080, 1140), (960, 1021)] {
        let copy = preferring_at(start);
        let id = copy.id;
        let block = admin_block(start, end);
        let block_id = block.id;
        let mut c = controller_at(vec![copy], vec![block], clock_at(17, 0));

        assert_eq!(c.plan_recurring(today()).unwrap(), [id]);
        assert_eq!(c.get(id).unwrap().block_id, Some(block_id));
    }
}

#[test]
fn an_ended_block_on_another_day_is_judged_by_that_day() {
    // At 17:00 today, tomorrow's 09:00 block has not ended.
    let tomorrow = date(2026, 12, 9);
    let mut copy = preferring(tomorrow);
    copy.pref_block = Some(PreferredBlock {
        start_min: 540,
        kind: BlockKind::Admin,
    });
    let id = copy.id;
    let now = FixedClock::at(today()).now;
    let block = Block::new(
        tomorrow,
        540,
        600,
        BlockKind::Admin,
        Flexibility::Flexible,
        now,
    )
    .unwrap();
    let mut c = controller_at(vec![copy], vec![block], clock_at(17, 0));

    assert_eq!(c.plan_recurring(tomorrow).unwrap(), [id]);
}

#[test]
fn preferred_block_fit_names_each_reason() {
    let clock = clock_at(12, 0);
    let fit = |tasks: Vec<Task>, blocks: Vec<Block>, id: TaskId| {
        let c = controller_at(tasks, blocks, clock);
        c.preferred_block_fit(&c.get(id).unwrap(), today())
    };
    let copy = preferring_at(900);
    let id = copy.id;

    let mut plain = copy.clone();
    plain.pref_block = None;
    assert_eq!(fit(vec![plain], Vec::new(), id), None);
    assert_eq!(
        fit(vec![copy.clone()], vec![admin_block(600, 660)], id),
        Some(PreferredBlockFit::Missing)
    );

    let now = FixedClock::at(today()).now;
    let deep = Block::new(
        today(),
        900,
        960,
        BlockKind::Deep,
        Flexibility::Committed,
        now,
    )
    .unwrap();
    assert_eq!(
        fit(vec![copy.clone()], vec![deep.clone()], id),
        Some(PreferredBlockFit::OtherKind(BlockKind::Deep))
    );
    let admin = admin_block(900, 960);
    assert_eq!(
        fit(vec![copy.clone()], vec![deep, admin.clone()], id),
        Some(PreferredBlockFit::Takes(admin.id)),
        "a block of the preferred kind wins at a shared start"
    );

    let mut committed = admin_block(900, 960);
    committed.flexibility = Flexibility::Committed;
    let mut deep_task = copy.clone();
    deep_task.kind = Kind::Deep;
    assert_eq!(
        fit(vec![deep_task], vec![committed], id),
        Some(PreferredBlockFit::Refuses)
    );

    let mut big = copy.clone();
    big.estimate_min = Some(61);
    assert_eq!(
        fit(vec![big], vec![admin_block(900, 960)], id),
        Some(PreferredBlockFit::Full)
    );
    let mut exact = copy.clone();
    exact.estimate_min = Some(60);
    let block = admin_block(900, 960);
    assert_eq!(
        fit(vec![exact], vec![block.clone()], id),
        Some(PreferredBlockFit::Takes(block.id)),
        "a task that fills the block exactly fits"
    );

    let mut morning = copy;
    morning.pref_block = Some(PreferredBlock {
        start_min: 540,
        kind: BlockKind::Admin,
    });
    assert_eq!(
        fit(vec![morning.clone()], vec![admin_block(540, 600)], id),
        Some(PreferredBlockFit::Ended)
    );

    // The block's kind rule lasts every day; its ending only today.
    let mut ended_committed = admin_block(540, 600);
    ended_committed.flexibility = Flexibility::Committed;
    morning.kind = Kind::Deep;
    assert_eq!(
        fit(vec![morning], vec![ended_committed], id),
        Some(PreferredBlockFit::Refuses),
        "a refusal wins over an ended block"
    );
}

/// A P1 recurring copy due `due` with no preferred block.
fn urgent_copy(due: LocalDate) -> Task {
    let mut task = recurring("every 3 days", due);
    task.priority = Priority::P1;
    task
}

#[test]
fn hold_due_recurring_holds_a_due_urgent_copy_once() {
    let copy = urgent_copy(today());
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);

    assert_eq!(c.hold_due_recurring().unwrap(), [id]);
    assert_eq!(c.held().len(), 1);
    assert_eq!(c.held()[0].task_id, id);
    assert_eq!(
        c.hold_due_recurring().unwrap(),
        Vec::<TaskId>::new(),
        "already held"
    );
    assert_eq!(c.held().len(), 1);
    assert!(c.sink().journal().is_empty(), "not a user command");
}

#[test]
fn hold_due_recurring_holds_an_overdue_copy() {
    let copy = urgent_copy(date(2026, 12, 7));
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);

    assert_eq!(c.hold_due_recurring().unwrap(), [id]);
}

#[test]
fn hold_due_recurring_leaves_everything_else_alone() {
    let upcoming = urgent_copy(date(2026, 12, 9));
    let mut calm = urgent_copy(today());
    calm.priority = Priority::P2;
    let mut plain = urgent_copy(today());
    plain.recurrence = None;
    plain.series_id = None;
    let mut planned = urgent_copy(today());
    let block = admin_block_today();
    planned.block_id = Some(block.id);
    planned.planned_order = Some(0);
    let mut waiting = urgent_copy(today());
    waiting.state = State::Waiting;
    let mut snoozed = urgent_copy(today());
    snoozed.snooze_until = Some(ts_within(today(), 15, 0));
    let mut c = controller_with_blocks(
        vec![upcoming, calm, plain, planned, waiting, snoozed],
        vec![block],
    );

    assert_eq!(c.hold_due_recurring().unwrap(), Vec::<TaskId>::new());
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
}

#[test]
fn hold_due_recurring_holds_a_copy_whose_snooze_has_elapsed() {
    let mut copy = urgent_copy(today());
    copy.snooze_until = Some(FixedClock::at(today()).now);
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);

    assert_eq!(c.hold_due_recurring().unwrap(), [id]);
}

#[test]
fn hold_due_recurring_checks_each_copy_once() {
    let copy = urgent_copy(today());
    let id = copy.id;
    let mut calm = urgent_copy(today());
    calm.priority = Priority::P2;
    let calm_id = calm.id;
    let mut c = controller_with_blocks(vec![copy, calm], vec![admin_block_today()]);

    assert_eq!(c.hold_due_recurring().unwrap(), [id]);
    for checked in [id, calm_id] {
        let task = c.get(checked).unwrap();
        assert_eq!(
            task.due_hold_checked_on,
            Some(today()),
            "marked when checked"
        );
        assert_eq!(c.sink().stored(checked), Some(&task), "and persisted");
    }
    assert!(c.sink().journal().is_empty(), "not a user command");

    // Dismissed, it is not held again by the next launch or midnight.
    let held = c.held()[0].id;
    c.dispatch(Command::ResolveHeld {
        id: held,
        action: HeldResolution::Dismiss,
    })
    .unwrap();
    assert_eq!(c.hold_due_recurring().unwrap(), Vec::<TaskId>::new());
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
}

#[test]
fn hold_due_recurring_skips_a_copy_checked_on_an_earlier_day() {
    let mut copy = urgent_copy(date(2026, 12, 7));
    copy.due_hold_checked_on = Some(date(2026, 12, 7));
    let mut c = controller_with_blocks(vec![copy.clone()], vec![admin_block_today()]);

    assert_eq!(c.hold_due_recurring().unwrap(), Vec::<TaskId>::new());
    assert_eq!(c.get(copy.id).unwrap(), copy, "left untouched");
}

#[test]
fn hold_due_recurring_leaves_unchecked_what_it_could_not_check() {
    // No blocks today, an upcoming copy, and a snoozed copy are checked later.
    let upcoming = urgent_copy(date(2026, 12, 9));
    let mut snoozed = urgent_copy(today());
    snoozed.snooze_until = Some(ts_within(today(), 15, 0));
    let mut c = controller_with_blocks(
        vec![upcoming.clone(), snoozed.clone()],
        vec![admin_block_today()],
    );
    c.hold_due_recurring().unwrap();
    assert_eq!(c.get(upcoming.id).unwrap(), upcoming);
    assert_eq!(c.get(snoozed.id).unwrap(), snoozed);

    let copy = urgent_copy(today());
    let mut c = controller(vec![copy.clone()]);
    c.hold_due_recurring().unwrap();
    assert_eq!(
        c.get(copy.id).unwrap(),
        copy,
        "a day without blocks checks nothing"
    );
}

#[test]
fn the_next_copy_starts_unchecked() {
    let mut task = urgent_copy(today());
    task.due_hold_checked_on = Some(today());
    let id = task.id;
    let mut c = controller_with_blocks(vec![task], vec![admin_block_today()]);

    let (_, next, ..) = recurred(c.dispatch(Command::Complete(id)).unwrap());

    assert_eq!(c.get(next).unwrap().due_hold_checked_on, None);
}

/// Builds a command for a task id.
type MakeCommand = Box<dyn Fn(TaskId) -> Command>;

/// A checked P2 copy due today, so no command path holds it.
fn checked_copy() -> Task {
    let mut copy = urgent_copy(today());
    copy.priority = Priority::P2;
    copy.due_hold_checked_on = Some(today());
    copy
}

#[test]
fn moving_the_due_date_clears_the_due_check() {
    let tomorrow = date(2026, 12, 9);
    let edit =
        |id: TaskId, due_on: Option<LocalDate>, deadline_on: Option<LocalDate>| Command::EditTask {
            id,
            title: "water the plants".into(),
            notes: None,
            project: None,
            section: None,
            priority: Priority::P2,
            due_on,
            deadline_on,
        };
    let cases: Vec<(&str, MakeCommand)> = vec![
        (
            "set due on",
            Box::new(move |id| Command::SetDueOn {
                id,
                due_on: Some(tomorrow),
            }),
        ),
        ("edit", Box::new(move |id| edit(id, Some(tomorrow), None))),
        (
            "new rule",
            Box::new(|id| Command::SetRecurrence {
                id,
                rule: Some(rule("every 2 weeks on fri")),
                block: None,
            }),
        ),
    ];
    for (name, command) in cases {
        let copy = checked_copy();
        let id = copy.id;
        let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);
        c.dispatch(command(id)).unwrap();
        let task = c.get(id).unwrap();
        assert_ne!(task.due_on, Some(today()), "{name}");
        assert_eq!(task.due_hold_checked_on, None, "{name}");
    }

    // Moving the due date to today, from another day, clears it too.
    let mut later = checked_copy();
    later.due_on = Some(tomorrow);
    let id = later.id;
    let mut c = controller_with_blocks(vec![later], vec![admin_block_today()]);
    c.dispatch(Command::SetDueToday(id)).unwrap();
    assert_eq!(c.get(id).unwrap().due_hold_checked_on, None);
}

#[test]
fn edits_that_keep_the_due_date_keep_the_due_check() {
    let copy = checked_copy();
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);
    c.dispatch(Command::SetDueOn {
        id,
        due_on: Some(today()),
    })
    .unwrap();
    c.dispatch(Command::SetPriority {
        id,
        priority: Priority::P3,
    })
    .unwrap();
    c.dispatch(Command::SetDeadlineOn {
        id,
        deadline_on: Some(date(2026, 12, 20)),
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().due_hold_checked_on, Some(today()));
}

#[test]
fn a_command_that_holds_a_due_copy_marks_it_checked() {
    let mut copy = urgent_copy(today());
    copy.priority = Priority::P2;
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);

    c.dispatch(Command::SetPriority {
        id,
        priority: Priority::P1,
    })
    .unwrap();
    assert_eq!(c.held().len(), 1, "the command holds it");
    assert_eq!(c.get(id).unwrap().due_hold_checked_on, Some(today()));
    assert_eq!(
        c.sink().stored(id).unwrap().due_hold_checked_on,
        Some(today()),
        "persisted"
    );

    // Dismissed there, the next launch or midnight leaves it alone.
    let held = c.held()[0].id;
    c.dispatch(Command::ResolveHeld {
        id: held,
        action: HeldResolution::Dismiss,
    })
    .unwrap();
    assert_eq!(c.hold_due_recurring().unwrap(), Vec::<TaskId>::new());
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
}

#[test]
fn a_command_that_holds_an_overdue_copy_marks_it_checked() {
    let mut copy = urgent_copy(date(2026, 12, 7));
    copy.priority = Priority::P2;
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);

    c.dispatch(Command::SetPriority {
        id,
        priority: Priority::P1,
    })
    .unwrap();

    assert_eq!(c.held().len(), 1);
    assert_eq!(c.get(id).unwrap().due_hold_checked_on, Some(today()));
}

#[test]
fn a_copy_already_checked_today_is_not_marked_twice() {
    let copy = urgent_copy(today());
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);
    assert_eq!(c.hold_due_recurring().unwrap(), [id]);
    let marks = |c: &Controller<MemSink>| {
        c.sink()
            .events()
            .iter()
            .filter(|event| event.task_id == Some(id) && event.kind == EventKind::TaskEdited)
            .count()
    };
    assert_eq!(marks(&c), 1);

    // A command that finds it still urgent and held writes no second marker.
    c.dispatch(Command::SetDueToday(id)).unwrap();
    assert_eq!(c.held().len(), 1);
    assert_eq!(c.get(id).unwrap().due_hold_checked_on, Some(today()));
    assert_eq!(marks(&c), 1);
}

#[test]
fn undoing_the_holding_command_clears_the_due_check() {
    let mut copy = urgent_copy(today());
    copy.priority = Priority::P2;
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);
    c.dispatch(Command::SetPriority {
        id,
        priority: Priority::P1,
    })
    .unwrap();
    assert_eq!(c.get(id).unwrap().due_hold_checked_on, Some(today()));

    c.undo().unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.priority, Priority::P2);
    assert_eq!(task.due_hold_checked_on, None);
    assert_eq!(c.sink().stored(id).unwrap().due_hold_checked_on, None);
    assert_eq!(c.held(), [] as [&HeldItem; 0]);
}

#[test]
fn a_plain_task_held_by_a_command_gets_no_due_check() {
    let mut plain = urgent_copy(today());
    plain.priority = Priority::P2;
    plain.recurrence = None;
    plain.series_id = None;
    let mut upcoming = urgent_copy(date(2026, 12, 9));
    upcoming.priority = Priority::P2;
    let ids = [plain.id, upcoming.id];
    let mut c = controller_with_blocks(vec![plain, upcoming], vec![admin_block_today()]);
    for id in ids {
        c.dispatch(Command::SetPriority {
            id,
            priority: Priority::P1,
        })
        .unwrap();
        assert_eq!(c.get(id).unwrap().due_hold_checked_on, None);
    }
    assert_eq!(c.held().len(), 1, "only the plain task is held");
}

#[test]
fn hold_due_recurring_needs_a_day_with_blocks() {
    let mut c = controller(vec![urgent_copy(today())]);
    assert_eq!(c.hold_due_recurring().unwrap(), Vec::<TaskId>::new());
}

#[test]
fn hold_due_recurring_holds_a_copy_near_its_deadline() {
    let mut copy = urgent_copy(today());
    copy.priority = Priority::P3;
    copy.deadline_on = Some(date(2026, 12, 9));
    let id = copy.id;
    let mut c = controller_with_blocks(vec![copy], vec![admin_block_today()]);

    assert_eq!(c.hold_due_recurring().unwrap(), [id]);
}

#[test]
fn past_date_plans_nothing() {
    let yesterday = date(2026, 12, 7);
    let copy = preferring(yesterday);
    let id = copy.id;
    let mut c = controller(vec![copy.clone()]);

    c.materialise_day(yesterday).unwrap();
    assert_eq!(c.plan_recurring(yesterday).unwrap(), Vec::<TaskId>::new());

    assert_eq!(c.get(id).unwrap(), copy);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn plan_recurring_never_overfills_and_always_marks(
        used in 0u16..=120,
        estimates in proptest::collection::vec(1u16..=150, 1..5),
    ) {
        let now = FixedClock::at(today()).now;
        let block = Block::new(
            today(),
            900,
            1020,
            BlockKind::Admin,
            Flexibility::Flexible,
            now,
        )
        .unwrap();
        let mut filler = active(Kind::Admin, None);
        filler.estimate_min = Some(used);
        filler.block_id = Some(block.id);
        filler.planned_order = Some(0);
        let copies: Vec<Task> = estimates
            .iter()
            .map(|&estimate| {
                let mut copy = preferring(today());
                copy.estimate_min = Some(estimate);
                copy
            })
            .collect();
        let mut tasks = copies.clone();
        tasks.push(filler);
        let mut c = controller_with_blocks(tasks, vec![block.clone()]);

        let planned = c.plan_recurring(today()).unwrap();

        prop_assert!(c.block_used_min(block.id) <= block.duration_min());
        for copy in &copies {
            let task = c.get(copy.id).unwrap();
            prop_assert_eq!(task.pref_block_offered_on, Some(today()));
            prop_assert_eq!(task.block_id.is_some(), planned.contains(&copy.id));
        }
        prop_assert_eq!(c.plan_recurring(today()).unwrap(), Vec::<TaskId>::new());
    }
}

#[test]
fn completing_before_the_next_day_exists_leaves_the_copy_for_that_day() {
    let next_day = date(2026, 12, 11);
    let task = preferring(today());
    let mut c = controller(vec![task.clone()]);
    assert_eq!(c.blocks(next_day), Vec::<&Block>::new());

    let (_, next, next_due, ..) = recurred(c.dispatch(Command::Complete(task.id)).unwrap());
    assert_eq!(next_due, next_day);
    let copy = c.get(next).unwrap();
    assert_eq!(copy.block_id, None);
    assert_eq!(
        copy.pref_block_offered_on, None,
        "not offered a day without blocks"
    );

    c.materialise_day(next_day).unwrap();
    assert_eq!(
        c.get(next).unwrap().block_id,
        Some(block_at(&c, next_day, 900)),
        "opening the day plans the copy"
    );
}

#[test]
fn snapping_onto_the_deadline_itself_is_allowed() {
    let mut task = active(Kind::Admin, Some(date(2026, 12, 9)));
    task.deadline_on = Some(date(2026, 12, 14));
    let id = task.id;
    let mut c = controller(vec![task]);

    set(&mut c, id, Some(rule("every mon")), None).unwrap();

    let task = c.get(id).unwrap();
    assert_eq!(task.due_on, Some(date(2026, 12, 14)));
    assert_eq!(task.deadline_on, Some(date(2026, 12, 14)));
}

#[test]
fn set_recurrence_debug_shows_the_rule() {
    let id = active(Kind::Admin, None).id;
    let shown = format!(
        "{:?}",
        Command::SetRecurrence {
            id,
            rule: Some(rule("every 3 days")),
            block: Some(admin_at_three()),
        }
    );
    assert!(shown.starts_with("SetRecurrence"), "{shown}");
    assert!(shown.contains("EveryDays(3)"), "{shown}");
    assert!(shown.contains("start_min: 900"), "{shown}");
}

#[test]
fn tasks_with_next_wake_returns_the_tasks_and_the_next_wake() {
    let now = FixedClock::at(today()).now;
    let open = active(Kind::Admin, None);
    let mut snoozed = active(Kind::Admin, None);
    let wake = now + jiff::SignedDuration::from_hours(2);
    snoozed.snooze_until = Some(wake);
    let open_id = open.id;
    let c = controller(vec![open, snoozed]);

    let query = Query {
        include_snoozed: false,
        ..all_tasks_query(now)
    };
    let (tasks, next_wake) = c.tasks_with_next_wake(&query);

    assert_eq!(
        tasks.iter().map(|task| task.id).collect::<Vec<_>>(),
        [open_id]
    );
    assert_eq!(next_wake, Some(wake));
}

#[test]
fn query_debug_shows_its_filters() {
    let query = Query {
        today: Some(today()),
        ..all_tasks_query(FixedClock::at(today()).now)
    };
    let shown = format!("{query:?}");
    assert!(shown.starts_with("Query"), "{shown}");
    assert!(shown.contains("include_snoozed: true"), "{shown}");
    assert!(shown.contains("today: Some(2026-12-08)"), "{shown}");
}
