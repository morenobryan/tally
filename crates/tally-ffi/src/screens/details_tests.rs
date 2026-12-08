//! Tests for the details exports over seeded temporary dev vaults, driven
//! the way the Swift adapter calls them.

use super::*;
use crate::session::tests::open_seeded;

/// The first visible list row's task.
fn first_task(session: &TallySession) -> DetailsTaskRecord {
    let id = session
        .run(|state| state.shell.view_model.rows.first().map(ToString::to_string))
        .flatten()
        .expect("the seeded vault has rows");
    session.details_task(id).expect("the row's task exists")
}

/// The draft the modal holds right after opening `task`.
fn draft_of_task(task: &DetailsTaskRecord) -> DetailsDraftRecord {
    DetailsDraftRecord {
        task_id: task.id.clone(),
        title: task.title.clone(),
        notes: task.notes.clone().unwrap_or_default(),
        due: task
            .due_on
            .clone()
            .map_or_else(String::new, details_format_date),
        deadline: task
            .deadline_on
            .clone()
            .map_or_else(String::new, details_format_date),
        original_due: task.due_on.clone(),
        original_deadline: task.deadline_on.clone(),
        project_id: task.project_id.clone(),
        section_id: task.section_id.clone(),
        priority: task.priority,
        repeat: task.repeat.clone(),
        repeat_block_start: task.repeat_block_start,
        repeat_block_kind: task.repeat_block_kind.clone(),
    }
}

/// An open (Inbox or Active) task with no dates, so date edits validate.
fn open_undated_task(session: &TallySession) -> DetailsTaskRecord {
    let ids: Vec<String> = session
        .run(|state| {
            state
                .shell
                .view_model
                .rows
                .iter()
                .map(ToString::to_string)
                .collect()
        })
        .unwrap();
    ids.into_iter()
        .filter_map(|id| session.details_task(id))
        .find(|task| {
            matches!(
                task.state,
                DetailsBridgeState::Inbox | DetailsBridgeState::Active
            ) && task.due_on.is_none()
                && task.deadline_on.is_none()
        })
        .expect("the seed has an undated open task")
}

#[test]
fn opening_returns_the_task_and_clears_the_app_notice() {
    let (_temp, session) = open_seeded(30);
    let task = first_task(&session);
    session
        .run(|state| state.shell.notice = Some("Undid: x".into()))
        .unwrap();
    let opened = session.details_open(task.id.clone()).unwrap();
    assert_eq!(opened, task);
    assert!(
        session
            .run(|state| state.shell.notice.clone())
            .unwrap()
            .is_none()
    );
    assert!(
        session
            .details_open("01J0000000000000000000000Z".into())
            .is_none()
    );
    assert!(session.details_open("nope".into()).is_none());
}

#[test]
fn pickers_filter_and_names_resolve() {
    let (_temp, session) = open_seeded(30);
    let projects = session.details_projects(String::new());
    assert_ne!(projects, []);
    let mut sorted = projects.clone();
    sorted.sort_by_key(|project| project.name.to_lowercase());
    assert_eq!(projects, sorted, "projects are sorted by name");

    let first = &projects[0];
    let fragment: String = first.name.to_uppercase().chars().take(3).collect();
    assert!(
        session
            .details_projects(fragment)
            .iter()
            .any(|project| project.id == first.id),
        "the filter folds case"
    );
    assert_eq!(
        session.details_project_name(first.id.clone()).as_deref(),
        Some(first.name.as_str())
    );

    let sections = session.details_sections(first.id.clone(), String::new());
    assert_ne!(sections, []);
    assert_eq!(
        session
            .details_section_name(sections[0].id.clone())
            .as_deref(),
        Some(sections[0].name.as_str())
    );
    assert_eq!(session.details_sections("bad".into(), String::new()), []);

    let persons = session.details_persons(String::new());
    assert_ne!(persons, []);
    assert_eq!(
        session
            .details_person_name(persons[0].id.clone())
            .as_deref(),
        Some(persons[0].name.as_str())
    );
    assert_eq!(session.details_persons("zzzz-nobody".into()), []);
    assert_eq!(session.details_person_picker_refusal(), None);
}

#[test]
fn archived_projects_leave_the_picker_but_keep_their_name() {
    let (_temp, session) = open_seeded(30);
    let project = session.details_projects(String::new())[0].clone();
    let id: ProjectId = project.id.parse().unwrap();
    session
        .run(move |state| {
            state
                .shell
                .controller
                .as_mut()
                .unwrap()
                .dispatch(tally_core::Command::ArchiveProject(id))
                .unwrap();
        })
        .unwrap();
    assert!(
        !session
            .details_projects(String::new())
            .iter()
            .any(|row| row.id == project.id)
    );
    assert_eq!(session.details_project_name(project.id), Some(project.name));
}

#[test]
fn an_empty_vault_refuses_the_person_picker() {
    let (_temp, session) = open_seeded(0);
    assert_eq!(
        session.details_person_picker_refusal().as_deref(),
        Some("There is no one to delegate to. Add someone in People first.")
    );
}

#[test]
fn an_unchanged_save_dispatches_nothing() {
    let (_temp, session) = open_seeded(30);
    let task = first_task(&session);
    assert_eq!(
        session.details_save(draft_of_task(&task)),
        DetailsSaveOutcome::Unchanged
    );
    assert!(!session.run(|state| state.shell.can_undo()).unwrap());
}

#[test]
fn a_save_dispatches_rebuilds_rows_and_clears_the_list_notice() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let before = session.list_snapshot(0);
    let _ = session.list_handle_key(crate::screens::list::ListKey::Down, false);

    let mut draft = draft_of_task(&task);
    draft.title = "  Renamed over the bridge  ".into();
    draft.due = "tomorrow".into();
    draft.priority = 1;
    assert_eq!(session.details_save(draft), DetailsSaveOutcome::Saved);

    let saved = session.details_task(task.id).unwrap();
    assert_eq!(saved.title, "Renamed over the bridge");
    assert_eq!(saved.priority, 1);
    let tomorrow = details_parse_date("tomorrow".into(), session.details_today()).unwrap();
    assert_eq!(saved.due_on.as_deref(), Some(tomorrow.as_str()));

    let after = session.list_snapshot(before.rows_revision);
    assert_ne!(after.rows_revision, before.rows_revision, "rows rebuilt");
    assert!(after.notice.is_none());
    assert!(session.run(|state| state.shell.can_undo()).unwrap());
}

#[test]
fn a_picked_date_is_kept_exactly() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let mut draft = draft_of_task(&task);
    // The grid picked a date far in the past; the field shows its short form,
    // which alone could resolve to another century.
    draft.original_due = Some("1950-12-18".into());
    draft.due = details_format_date("1950-12-18".into());
    assert_eq!(session.details_save(draft), DetailsSaveOutcome::Saved);
    assert_eq!(
        session.details_task(task.id).unwrap().due_on.as_deref(),
        Some("1950-12-18")
    );
}

#[test]
fn refusals_come_back_on_the_modal() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);

    let mut draft = draft_of_task(&task);
    draft.title = "   ".into();
    assert_eq!(
        session.details_save(draft),
        DetailsSaveOutcome::Refused {
            message: "Add a title, then try again.".into()
        }
    );

    let mut draft = draft_of_task(&task);
    draft.deadline = "someday".into();
    assert_eq!(
        session.details_save(draft),
        DetailsSaveOutcome::Refused {
            message: "“someday” is not a date".into()
        }
    );

    let mut draft = draft_of_task(&task);
    draft.due = "2026-12-20".into();
    draft.deadline = "2026-12-10".into();
    assert_eq!(
        session.details_save(draft),
        DetailsSaveOutcome::Refused {
            message: "The due date is after the hard due date.".into()
        }
    );

    let mut draft = draft_of_task(&task);
    draft.task_id = "01J0000000000000000000000Z".into();
    assert!(matches!(
        session.details_save(draft),
        DetailsSaveOutcome::Refused { .. }
    ));
    assert!(!session.run(|state| state.shell.can_undo()).unwrap());
}

#[test]
fn delegating_saves_a_changed_draft_then_moves_the_task_to_waiting() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let person = session.details_persons(String::new())[0].clone();

    let mut draft = draft_of_task(&task);
    draft.title = "Edited, then delegated".into();
    assert_eq!(session.details_delegate(draft, person.id.clone()), None);

    let delegated = session.details_task(task.id.clone()).unwrap();
    assert_eq!(delegated.title, "Edited, then delegated");
    assert_eq!(delegated.state, DetailsBridgeState::Waiting);
    assert_eq!(delegated.assignee_id, Some(person.id));
    let id = task.id;
    assert!(
        session
            .run(move |state| state
                .shell
                .waiting
                .rows
                .iter()
                .any(|row| row.task_id.to_string() == id))
            .unwrap(),
        "Waiting rebuilt"
    );
}

#[test]
fn an_invalid_draft_never_delegates() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let person = session.details_persons(String::new())[0].clone();
    let mut draft = draft_of_task(&task);
    draft.title = String::new();
    assert_eq!(
        session.details_delegate(draft, person.id).as_deref(),
        Some("Add a title, then try again.")
    );
    assert!(
        session
            .details_delegate(draft_of_task(&task), "bad".into())
            .is_some()
    );
    assert_eq!(
        session.details_task(task.id).unwrap().state,
        task.state,
        "nothing was delegated"
    );
}

#[test]
fn dates_cross_as_iso() {
    let today = "2026-12-04".to_owned();
    assert_eq!(
        details_parse_date("tomorrow".into(), today.clone()).as_deref(),
        Some("2026-12-05")
    );
    assert_eq!(
        details_parse_date("next friday".into(), today.clone()).as_deref(),
        Some("2026-12-11")
    );
    assert_eq!(
        details_parse_date("dec 18".into(), today.clone()).as_deref(),
        Some("2026-12-18")
    );
    assert_eq!(details_parse_date("someday".into(), today.clone()), None);
    assert_eq!(details_parse_date("tomorrow".into(), "bad".into()), None);
    // The short form round-trips through the system's own format.
    let short = details_format_date("2026-12-18".into());
    assert_eq!(
        details_parse_date(short, today.clone()).as_deref(),
        Some("2026-12-18")
    );
    assert_ne!(details_format_month_year(today.clone()), "");
    // A Friday is chased the following Tuesday; Thursday on Monday.
    assert_eq!(details_default_chase_date(today), "2026-12-08");
}

#[test]
fn markdown_crosses_as_spans_and_a_flat_block_table() {
    let spans = details_parse_title("**bold** and `code`".into());
    assert_eq!(spans[0].text, "bold");
    assert!(spans[0].bold);
    assert!(spans.iter().any(|span| span.code && span.text == "code"));

    let notes = details_parse_notes(
        "# Head\n\npara [link](https://x.test) [bad](file:///x)\n\n> quoted\n\n- [ ] todo\n- [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---"
            .into(),
    );
    let roots: Vec<&DetailsBlock> = notes
        .roots
        .iter()
        .map(|at| &notes.blocks[*at as usize])
        .collect();
    assert!(matches!(roots[0], DetailsBlock::Heading { level: 1, .. }));
    let DetailsBlock::Paragraph { spans } = roots[1] else {
        panic!("paragraph");
    };
    let links: Vec<_> = spans
        .iter()
        .filter_map(|span| span.link.as_deref())
        .collect();
    assert_eq!(links, ["https://x.test"], "only safe links survive");
    let DetailsBlock::Quote { children } = roots[2] else {
        panic!("quote");
    };
    assert!(matches!(
        &notes.blocks[children[0] as usize],
        DetailsBlock::Paragraph { .. }
    ));
    let DetailsBlock::List { start, items } = roots[3] else {
        panic!("list");
    };
    assert_eq!(*start, None);
    assert_eq!(
        items.iter().map(|item| item.checked).collect::<Vec<_>>(),
        [Some(false), Some(true)]
    );
    let DetailsBlock::Table { header, rows } = roots[4] else {
        panic!("table");
    };
    assert_eq!((header.len(), rows.len()), (2, 1));
    assert_eq!(roots[5], &DetailsBlock::Rule);
}

#[test]
fn dates_carry_relative_tooltips_while_fields_stay_absolute() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let mut draft = draft_of_task(&task);
    let today = session.details_today();
    draft.original_due = Some(today.clone());
    draft.due = details_format_date(today);
    assert_eq!(session.details_save(draft), DetailsSaveOutcome::Saved);
    let saved = session.details_task(task.id).unwrap();
    assert_eq!(saved.due_relative.as_deref(), Some("due today"));
    assert_eq!(saved.deadline_relative, None);
}

#[test]
fn relative_dates_use_the_core_vocabulary() {
    assert_eq!(
        details_relative_date("2026-09-12".into(), "2026-12-04".into()),
        "12 Sep"
    );
    assert_eq!(
        details_relative_date("2026-12-05".into(), "2026-12-04".into()),
        "tomorrow"
    );
    assert_eq!(
        details_relative_date("2026-12-08".into(), "2026-12-04".into()),
        "Tue"
    );
}

#[test]
fn details_save_with_repeat_is_one_undo() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    assert_eq!(task.repeat, "");
    assert_eq!(task.repeat_block_start, None);
    let draft = DetailsDraftRecord {
        title: format!("{} (weekly)", task.title),
        repeat: "every 3 days".into(),
        repeat_block_start: Some(900),
        repeat_block_kind: Some("admin".into()),
        ..draft_of_task(&task)
    };
    assert_eq!(session.details_save(draft), DetailsSaveOutcome::Saved);

    let saved = session.details_task(task.id.clone()).unwrap();
    assert_eq!(saved.repeat, "every 3 days");
    assert_eq!(saved.repeat_block_start, Some(900));
    assert_eq!(saved.repeat_block_kind.as_deref(), Some("admin"));
    assert_eq!(
        saved.due_on,
        Some(session.details_today()),
        "undated snaps to today"
    );
    assert!(saved.title.ends_with("(weekly)"));
    assert_eq!(
        session.details_save(draft_of_task(&saved)),
        DetailsSaveOutcome::Unchanged,
        "the reopened draft is unchanged"
    );

    assert!(session.shell_undo(false));
    let restored = session.details_task(task.id.clone()).unwrap();
    assert_eq!(restored, task, "one undo reverses the edit and the rule");
}

#[test]
fn details_save_clears_a_rule_and_its_due_date_together() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let draft = DetailsDraftRecord {
        repeat: "every mon".into(),
        ..draft_of_task(&task)
    };
    assert_eq!(session.details_save(draft), DetailsSaveOutcome::Saved);
    let recurring = session.details_task(task.id.clone()).unwrap();
    assert_eq!(recurring.repeat, "every Mon");

    let cleared = DetailsDraftRecord {
        repeat: String::new(),
        due: String::new(),
        original_due: None,
        ..draft_of_task(&recurring)
    };
    assert_eq!(session.details_save(cleared), DetailsSaveOutcome::Saved);
    let saved = session.details_task(task.id).unwrap();
    assert_eq!(saved.repeat, "");
    assert_eq!(saved.due_on, None);
}

#[test]
fn details_repeat_preview_reports_the_rule_or_the_refusal() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let today: LocalDate = session.details_today().parse().unwrap();
    let due = today.saturating_add(jiff::ToSpan::days(2));
    assert_eq!(
        session.details_repeat_preview(task.id.clone(), "  ".into(), None),
        DetailsRepeatPreview {
            ok: true,
            text: String::new()
        }
    );
    assert_eq!(
        session.details_repeat_preview(task.id.clone(), "every 3 days".into(), Some(iso_date(due))),
        DetailsRepeatPreview {
            ok: true,
            text: repeat_preview("every 3 days", Some(due), today, None)
                .unwrap()
                .unwrap()
        }
    );
    assert_eq!(
        session.details_repeat_preview(task.id, "every blursday".into(), None),
        DetailsRepeatPreview {
            ok: false,
            text: "Not a repeat rule. Try “every 3 days”, “every mon thu”, “monthly on the 1st”."
                .into()
        }
    );
}

#[test]
fn details_repeat_preview_of_an_untouched_rule_follows_the_stored_anchor() {
    let (_temp, session) = open_seeded(30);
    let task = open_undated_task(&session);
    let draft = DetailsDraftRecord {
        repeat: "every 3 days".into(),
        ..draft_of_task(&task)
    };
    assert_eq!(session.details_save(draft), DetailsSaveOutcome::Saved);
    let today: LocalDate = session.details_today().parse().unwrap();
    // Anchored today; the due date moved off the grid to today + 4.
    let off_grid = today.saturating_add(jiff::ToSpan::days(4));
    let preview =
        session.details_repeat_preview(task.id, "every 3 days".into(), Some(iso_date(off_grid)));
    let anchored = tally_viewmodel::details::anchored_dates(
        tally_core::Recurrence::EveryDays(3),
        today,
        off_grid,
    );
    assert_eq!(anchored[0], today.saturating_add(jiff::ToSpan::days(6)));
    assert_eq!(
        preview,
        DetailsRepeatPreview {
            ok: true,
            text: repeat_preview(
                "every 3 days",
                Some(off_grid),
                today,
                Some((tally_core::Recurrence::EveryDays(3), today))
            )
            .unwrap()
            .unwrap()
        }
    );
    assert_ne!(
        Some(preview.text),
        repeat_preview("every 3 days", Some(off_grid), today, None).unwrap(),
        "not re-anchored at the moved due date"
    );
    assert!(
        !session
            .details_repeat_preview("nope".into(), "every 3 days".into(), None)
            .ok,
        "a missing task previews nothing"
    );
}

#[test]
fn details_block_choices_follow_the_task_kind() {
    let (_temp, session) = open_seeded(30);
    let admin = session
        .run(|state| {
            let controller = state.shell.controller.as_ref()?;
            state
                .shell
                .view_model
                .rows
                .iter()
                .filter_map(|id| controller.get(*id))
                .find(|task| task.kind == tally_core::Kind::Admin)
                .map(|task| task.id.to_string())
        })
        .flatten()
        .expect("the seed has an admin task");
    let choices = session.details_block_choices(admin);
    let labels: Vec<(u16, &str, &str, bool)> = choices
        .iter()
        .map(|c| (c.start_min, c.kind.as_str(), c.label.as_str(), c.flexible))
        .collect();
    assert_eq!(
        labels,
        [
            (660, "reactive", "11:00 Reactive", true),
            (900, "admin", "15:00 Admin", true)
        ]
    );
    assert_eq!(session.details_block_choices("nope".into()), []);
}

#[test]
fn details_block_choices_flag_only_their_own_committed_pair() {
    let (_temp, session) = open_seeded(30);
    let admin = session
        .run(|state| {
            let controller = state.shell.controller.as_mut()?;
            let block = |start_min: u16, kind, flexibility| tally_core::TemplateBlock {
                start_min,
                end_min: start_min + 60,
                kind,
                flexibility,
                position: 0,
            };
            // Monday: a flexible 09:00 Admin and a committed 14:00 Admin.
            // Every other day: a committed 09:00 Deep. Neither committed
            // entry makes the 09:00 Admin pair rigid.
            controller
                .dispatch(tally_core::Command::SetTemplate {
                    weekdays: vec![Weekday::Monday],
                    blocks: vec![
                        block(540, BlockKind::Admin, Flexibility::Flexible),
                        block(840, BlockKind::Admin, Flexibility::Committed),
                    ],
                })
                .ok()?;
            controller
                .dispatch(tally_core::Command::SetTemplate {
                    weekdays: WEEKDAYS[1..].to_vec(),
                    blocks: vec![block(540, BlockKind::Deep, Flexibility::Committed)],
                })
                .ok()?;
            state
                .shell
                .view_model
                .rows
                .iter()
                .filter_map(|id| controller.get(*id))
                .find(|task| task.kind == tally_core::Kind::Admin)
                .map(|task| task.id.to_string())
        })
        .flatten()
        .expect("the seed has an admin task");
    let choices: Vec<(u16, String, bool)> = session
        .details_block_choices(admin)
        .into_iter()
        .map(|c| (c.start_min, c.kind, c.flexible))
        .collect();
    assert_eq!(
        choices,
        [
            (540, "admin".to_owned(), true),
            (840, "admin".to_owned(), false)
        ]
    );
}

#[test]
fn block_kind_codes_round_trip() {
    for kind in [BlockKind::Deep, BlockKind::Reactive, BlockKind::Admin] {
        assert_eq!(kind_of(kind_code(kind)), Some(kind));
    }
    assert_eq!(kind_of("nap"), None);
}

#[test]
fn details_repeat_field_labels_come_from_rust() {
    assert_eq!(
        details_repeat_labels(),
        DetailsRepeatLabels {
            repeat: "Repeat".into(),
            block: "Block".into(),
            no_block: "No block".into(),
        }
    );
}

#[test]
fn details_block_label_names_any_stored_pair() {
    assert_eq!(details_block_label(900, "admin".into()), "15:00 Admin");
    assert_eq!(details_block_label(545, "deep".into()), "09:05 Deep");
    assert_eq!(
        details_block_label(660, "nap".into()),
        "11:00",
        "an unknown kind still names the time"
    );
}

#[test]
fn the_block_picker_header_is_in_the_catalog() {
    assert_eq!(
        tally_viewmodel::i18n::t_in(tally_viewmodel::i18n::Lang::PtBr, "Block: {}"),
        "Bloco: {}"
    );
}
