//! Setting, changing and clearing a repeat rule, and the due-date guard.

use proptest::prelude::*;

use super::*;
use crate::day::default_template;
use crate::recurrence::{WeekdaySet, parse_rule};
use crate::task::Kind;
use crate::test_support::*;

/// Tuesday.
fn today() -> LocalDate {
    date(2026, 12, 8)
}

/// A controller at [`today`] whose stored templates are the defaults.
fn controller(tasks: Vec<Task>) -> Controller<MemSink> {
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
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        MemSink::seeded(tasks, Vec::new()),
        Box::new(FixedClock::at(today())),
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
}
