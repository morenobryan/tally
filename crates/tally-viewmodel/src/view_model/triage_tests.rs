//! Tests for the triage module.

use super::*;
use crate::view_model::test_support::{
    FIRST, SECOND, THIRD, UpdateFails, controller, fixture_task,
};
use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts, ts_within};
use tally_core::{
    Command, Controller, ControllerSeed, Person, Priority, Project, Section, State, TaskSink,
    WipCap,
};

fn triage_with<S: TaskSink>(controller: &Controller<S>) -> TriageViewModel {
    let mut triage = TriageViewModel::new();
    triage.refresh(controller);
    triage
}

fn triage_project_controller(projects: Vec<Project>) -> Controller<MemSink> {
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![fixture_task(FIRST, "first")],
            projects,
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    )
}

fn triage_person_controller(persons: Vec<Person>) -> Controller<MemSink> {
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")],
            projects: Vec::new(),
            sections: Vec::new(),
            persons,
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    )
}

#[test]
fn accept_advances_to_the_next_inbox_task() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();
    assert_eq!(first, FIRST.parse().unwrap());

    let action = triage.handle(TriageKey::Accept, &mut controller);

    assert_eq!(action, Some(TriageAction::Changed));
    assert_eq!(controller.get(first).unwrap().state, State::Active);
    assert_ne!(triage.current, Some(first));
    assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
    assert_eq!(triage.remaining, 1);
}

#[test]
fn drop_advances_without_accepting() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();

    let action = triage.handle(TriageKey::Drop, &mut controller);

    assert_eq!(action, Some(TriageAction::Changed));
    let dropped = controller.get(first).unwrap();
    assert_eq!(dropped.state, State::Dropped);
    assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
    assert_eq!(triage.remaining, 1);
}

#[test]
fn dropping_a_recurring_task_leaves_the_next_on_notice() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();
    controller
        .dispatch(Command::SetRecurrence {
            id: first,
            rule: Some(tally_core::Recurrence::EveryDays(3)),
            block: None,
        })
        .unwrap();
    assert_eq!(triage.take_notice(), None);

    triage.handle(TriageKey::Drop, &mut controller);

    let notice = triage.take_notice().unwrap();
    assert!(notice.starts_with("Dropped “"), "{notice}");
    assert!(notice.contains(" · next on "), "{notice}");
    assert_eq!(triage.take_notice(), None, "taken once");

    triage.handle(TriageKey::Drop, &mut controller);
    assert_eq!(triage.take_notice(), None, "a plain drop says nothing");
}

#[test]
fn picker_routes_printable_shortcut_letters_to_the_filter() {
    let personal = Project::new("Personal", ts(1)).unwrap();
    let work = Project::new("Work", ts(2)).unwrap();
    let mut controller = triage_project_controller(vec![work, personal]);
    let mut triage = triage_with(&controller);
    assert_eq!(
        triage.handle(TriageKey::Project, &mut controller),
        Some(TriageAction::Changed)
    );

    // `p`, `s`, and `n` are triage shortcuts with no picker, but they are
    // ordinary filter text while the project picker is open.
    assert_eq!(
        route_triage_key("p", Some("p"), false),
        TriageInput::Command(TriageKey::Project)
    );
    let mut typed = String::new();
    for ch in "personal".chars() {
        let key = ch.to_string();
        let key_char = ch.to_string();
        match route_triage_key(&key, Some(&key_char), true) {
            TriageInput::Text(text) => {
                typed.push_str(text);
                for typed_char in text.chars() {
                    triage.type_char(typed_char);
                }
            }
            other => panic!("expected picker text for {ch:?}, got {other:?}"),
        }
    }

    assert_eq!(typed, "personal");
    let names: Vec<&str> = triage
        .project_matches(&controller)
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    assert_eq!(names, ["Personal"]);
}

#[test]
fn picker_filters_projects_case_insensitively() {
    let work = Project::new("Work", ts(1)).unwrap();
    let home = Project::new("Home", ts(2)).unwrap();
    let work_id = work.id;
    let mut controller = triage_project_controller(vec![work, home]);
    let mut triage = triage_with(&controller);
    assert_eq!(
        triage.handle(TriageKey::Project, &mut controller),
        Some(TriageAction::Changed)
    );
    assert!(matches!(triage.picker, Some(Picker::Project { .. })));

    triage.type_char('w');
    triage.type_char('o');
    let names: Vec<&str> = triage
        .project_matches(&controller)
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    assert_eq!(names, ["Work"]);

    let action = triage.handle(TriageKey::Accept, &mut controller);

    assert_eq!(action, Some(TriageAction::Changed));
    assert!(triage.picker.is_none());
    let task = controller.get(FIRST.parse().unwrap()).unwrap();
    assert_eq!(task.project_id, Some(work_id));
    assert_eq!(
        task.state,
        State::Inbox,
        "Enter in the picker must not accept the task"
    );
    assert_eq!(triage.remaining, 1);
}

#[test]
fn picker_down_selects_the_next_match_and_enter_assigns_it() {
    let work = Project::new("Work", ts(1)).unwrap();
    let workshop = Project::new("Workshop", ts(2)).unwrap();
    let workshop_id = workshop.id;
    let mut controller = triage_project_controller(vec![work, workshop]);
    let mut triage = triage_with(&controller);
    triage.handle(TriageKey::Project, &mut controller);
    for ch in "work".chars() {
        triage.type_char(ch);
    }
    assert_eq!(
        triage.project_matches(&controller).len(),
        2,
        "both names contain the query"
    );
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);

    assert_eq!(
        triage.handle(TriageKey::PickerDown, &mut controller),
        Some(TriageAction::Changed)
    );
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);

    assert_eq!(
        triage.handle(TriageKey::Accept, &mut controller),
        Some(TriageAction::Changed)
    );
    assert!(triage.picker.is_none());
    assert_eq!(
        controller.get(FIRST.parse().unwrap()).unwrap().project_id,
        Some(workshop_id)
    );
}

#[test]
fn picker_up_at_the_top_stays_on_the_first_match() {
    let work = Project::new("Work", ts(1)).unwrap();
    let workshop = Project::new("Workshop", ts(2)).unwrap();
    let mut controller = triage_project_controller(vec![work, workshop]);
    let mut triage = triage_with(&controller);
    triage.handle(TriageKey::Project, &mut controller);
    for ch in "work".chars() {
        triage.type_char(ch);
    }

    assert_eq!(
        triage.handle(TriageKey::PickerUp, &mut controller),
        Some(TriageAction::Changed)
    );
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);

    triage.handle(TriageKey::PickerDown, &mut controller);
    triage.handle(TriageKey::PickerDown, &mut controller);
    assert_eq!(
        triage.picker.as_ref().unwrap().selected(),
        1,
        "down stops at the last match"
    );

    triage.handle(TriageKey::PickerUp, &mut controller);
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);
}

#[test]
fn changing_the_picker_query_resets_the_highlight() {
    let work = Project::new("Work", ts(1)).unwrap();
    let workshop = Project::new("Workshop", ts(2)).unwrap();
    let mut controller = triage_project_controller(vec![work, workshop]);
    let mut triage = triage_with(&controller);
    triage.handle(TriageKey::Project, &mut controller);
    for ch in "work".chars() {
        triage.type_char(ch);
    }
    triage.handle(TriageKey::PickerDown, &mut controller);
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);

    triage.type_char('s');

    assert_eq!(
        triage.picker.as_ref().unwrap().selected(),
        0,
        "a longer query restarts at the first match"
    );
    triage.backspace();
    assert_eq!(
        triage.picker.as_ref().unwrap().selected(),
        0,
        "backspace also restarts at the first match"
    );
}

#[test]
fn escape_cancels_a_picker_without_assigning() {
    let work = Project::new("Work", ts(1)).unwrap();
    let home = Project::new("Home", ts(2)).unwrap();
    let mut controller = triage_project_controller(vec![work, home]);
    let mut triage = triage_with(&controller);
    triage.handle(TriageKey::Project, &mut controller);
    triage.handle(TriageKey::PickerDown, &mut controller);

    assert_eq!(
        triage.handle(TriageKey::Escape, &mut controller),
        Some(TriageAction::Changed)
    );

    assert!(triage.picker.is_none());
    assert_eq!(
        controller.get(FIRST.parse().unwrap()).unwrap().project_id,
        None,
        "Esc must not assign the highlighted project"
    );
}

#[test]
fn section_picker_down_selects_the_next_section() {
    let work = Project::new("Work", ts(1)).unwrap();
    let work_id = work.id;
    let ops = Section::new(work_id, "Ops", 0).unwrap();
    let admin = Section::new(work_id, "Admin", 1).unwrap();
    let admin_id = admin.id;
    let mut task = fixture_task(FIRST, "first");
    task.project_id = Some(work_id);
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: vec![work],
            sections: vec![ops, admin],
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut triage = triage_with(&controller);
    triage.handle(TriageKey::Section, &mut controller);

    triage.handle(TriageKey::PickerDown, &mut controller);
    triage.handle(TriageKey::Accept, &mut controller);

    assert_eq!(
        controller.get(FIRST.parse().unwrap()).unwrap().section_id,
        Some(admin_id)
    );
}

#[test]
fn picker_navigation_is_ignored_without_a_picker() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();

    assert_eq!(triage.handle(TriageKey::PickerDown, &mut controller), None);
    assert_eq!(triage.handle(TriageKey::PickerUp, &mut controller), None);
    assert!(triage.picker.is_none());
    assert_eq!(triage.current, Some(first));
}

#[test]
fn project_picker_omits_archived_projects() {
    let live = Project::new("Live", ts(1)).unwrap();
    let mut archived = Project::new("Archive", ts(2)).unwrap();
    archived.archive(ts(3));
    let mut controller = triage_project_controller(vec![live, archived]);
    let mut triage = triage_with(&controller);

    triage.handle(TriageKey::Project, &mut controller);

    let names: Vec<&str> = triage
        .project_matches(&controller)
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    assert_eq!(names, ["Live"]);
}

#[test]
fn escape_closes_the_picker_then_leaves_triage() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();
    triage.handle(TriageKey::Project, &mut controller);
    assert!(triage.picker.is_some());

    assert_eq!(
        triage.handle(TriageKey::Escape, &mut controller),
        Some(TriageAction::Changed)
    );
    assert!(triage.picker.is_none());
    assert_eq!(triage.current, Some(first));

    assert_eq!(
        triage.handle(TriageKey::Escape, &mut controller),
        Some(TriageAction::Exit)
    );
}

#[test]
fn section_picker_without_a_project_asks_for_a_project_first() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);

    let action = triage.handle(TriageKey::Section, &mut controller);

    assert_eq!(action, None);
    assert!(triage.picker.is_none());
    assert_eq!(
        triage.error(),
        Some("Pick a project first, then press return.")
    );
}

#[test]
fn section_picker_lists_only_the_current_project_s_sections() {
    let work = Project::new("Work", ts(1)).unwrap();
    let other = Project::new("Other", ts(2)).unwrap();
    let work_id = work.id;
    let ops = Section::new(work_id, "Ops", 0).unwrap();
    let ops_id = ops.id;
    let admin = Section::new(work_id, "Admin", 1).unwrap();
    let elsewhere = Section::new(other.id, "Review", 0).unwrap();
    let mut task = fixture_task(FIRST, "first");
    task.project_id = Some(work_id);
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![task],
            projects: vec![work, other],
            sections: vec![ops, admin, elsewhere],
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut triage = triage_with(&controller);

    assert_eq!(
        triage.handle(TriageKey::Section, &mut controller),
        Some(TriageAction::Changed)
    );
    let names: Vec<&str> = triage
        .section_matches(&controller)
        .iter()
        .map(|section| section.name.as_str())
        .collect();
    assert_eq!(names, ["Ops", "Admin"], "only this project's sections");

    triage.type_char('o');
    assert_eq!(
        triage.handle(TriageKey::Accept, &mut controller),
        Some(TriageAction::Changed)
    );
    assert!(triage.picker.is_none());
    assert_eq!(
        controller.get(FIRST.parse().unwrap()).unwrap().section_id,
        Some(ops_id)
    );
}

#[test]
fn priority_and_due_today_change_one_field_without_advancing() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();

    assert_eq!(
        triage.handle(TriageKey::Priority(Priority::P2), &mut controller),
        Some(TriageAction::Changed)
    );
    assert_eq!(controller.get(first).unwrap().priority, Priority::P2);
    assert_eq!(triage.current, Some(first));
    assert_eq!(triage.remaining, 2);

    assert_eq!(
        triage.handle(TriageKey::DueToday, &mut controller),
        Some(TriageAction::Changed)
    );
    assert_eq!(
        controller.get(first).unwrap().due_on,
        Some(date(2026, 11, 25))
    );
    assert_eq!(triage.current, Some(first));
}

#[test]
fn snooze_asks_the_view_to_snooze_and_then_the_queue_advances() {
    let mut controller = controller();
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();

    assert_eq!(
        triage.handle(TriageKey::Snooze, &mut controller),
        Some(TriageAction::Snooze(first))
    );
    assert_eq!(
        controller.get(first).unwrap().snooze_until,
        None,
        "the view model must not dispatch snooze"
    );

    controller.dispatch(Command::SnoozeTomorrow(first)).unwrap();
    triage.refresh(&controller);

    assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
    assert_eq!(triage.remaining, 1);
}

#[test]
fn a_failed_triage_command_keeps_the_task_and_reports_the_error() {
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![fixture_task(FIRST, "first")],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        UpdateFails::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();

    assert_eq!(triage.handle(TriageKey::Accept, &mut controller), None);

    assert_eq!(triage.current, Some(first));
    assert_eq!(triage.remaining, 1);
    assert_eq!(controller.get(first).unwrap().state, State::Inbox);
    let message = triage.error().unwrap();
    assert!(
        message.contains("Could not keep the task"),
        "unexpected: {message}"
    );
}

#[test]
fn a_failed_drop_keeps_the_task_and_does_not_advance() {
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        UpdateFails::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();

    assert_eq!(triage.handle(TriageKey::Drop, &mut controller), None);

    assert_eq!(triage.current, Some(first));
    assert_eq!(triage.remaining, 2);
    assert_eq!(controller.get(first).unwrap().state, State::Inbox);
    let message = triage.error().unwrap();
    assert!(message.contains("Could not drop"), "unexpected: {message}");
}

#[test]
fn a_failed_picker_assign_keeps_the_picker_and_highlight() {
    let work = Project::new("Work", ts(1)).unwrap();
    let workshop = Project::new("Workshop", ts(2)).unwrap();
    let mut controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![fixture_task(FIRST, "first")],
            projects: vec![work, workshop],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        UpdateFails::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    let mut triage = triage_with(&controller);
    triage.handle(TriageKey::Project, &mut controller);
    for ch in "work".chars() {
        triage.type_char(ch);
    }
    triage.handle(TriageKey::PickerDown, &mut controller);
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);

    assert_eq!(triage.handle(TriageKey::Accept, &mut controller), None);

    assert!(triage.picker.is_some(), "the picker stays open");
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);
    assert_eq!(
        controller.get(FIRST.parse().unwrap()).unwrap().project_id,
        None
    );
    let message = triage.error().unwrap();
    assert!(
        message.contains("Could not assign the project"),
        "unexpected: {message}"
    );
}

#[test]
fn triage_starts_at_the_oldest_visible_inbox_task() {
    let mut newer = fixture_task(FIRST, "newer");
    newer.created_at = ts(20);
    let mut hidden = fixture_task(SECOND, "hidden");
    hidden
        .snooze(ts(10), ts_within(date(2026, 11, 26), 9, 0))
        .unwrap();
    let mut oldest = fixture_task(THIRD, "oldest");
    oldest.created_at = ts(5);
    let controller = controller_with(
        vec![newer, hidden, oldest],
        FixedClock::at(date(2026, 11, 25)),
    );

    let triage = triage_with(&controller);

    assert_eq!(triage.current, Some(THIRD.parse().unwrap()));
    assert_eq!(triage.remaining, 2, "the future snooze is hidden");
}

#[test]
fn project_picker_folds_unicode_case() {
    let project = Project::new("Équipe", ts(1)).unwrap();
    let mut controller = triage_project_controller(vec![project]);
    let mut triage = triage_with(&controller);
    triage.handle(TriageKey::Project, &mut controller);

    for ch in "éq".chars() {
        triage.type_char(ch);
    }

    let names: Vec<&str> = triage
        .project_matches(&controller)
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    assert_eq!(names, ["Équipe"]);
}

#[test]
fn delegate_key_opens_a_person_picker_and_delegates_with_the_default_chase() {
    let priya = Person::new("Priya", None, ts(1)).unwrap();
    let priya_id = priya.id;
    let sam = Person::new("Sam", None, ts(2)).unwrap();
    let mut controller = triage_person_controller(vec![priya, sam]);
    let mut triage = triage_with(&controller);

    assert_eq!(
        triage.handle(TriageKey::Delegate, &mut controller),
        Some(TriageAction::Changed)
    );
    assert!(matches!(triage.picker, Some(Picker::Person { .. })));
    let names: Vec<&str> = triage
        .person_matches(&controller)
        .iter()
        .map(|person| person.name.as_str())
        .collect();
    assert_eq!(names, ["Priya", "Sam"]);

    triage.type_char('p');
    let names: Vec<&str> = triage
        .person_matches(&controller)
        .iter()
        .map(|person| person.name.as_str())
        .collect();
    assert_eq!(names, ["Priya"]);

    assert_eq!(
        triage.handle(TriageKey::Accept, &mut controller),
        Some(TriageAction::Changed)
    );
    assert!(triage.picker.is_none());
    let task = controller.get(FIRST.parse().unwrap()).unwrap();
    assert_eq!(task.state, State::Waiting);
    assert_eq!(task.assignee_id, Some(priya_id));
    assert_eq!(
        task.chase_on,
        Some(tally_core::default_chase_date(date(2026, 11, 25)))
    );
    assert_eq!(triage.current, Some(SECOND.parse().unwrap()));
    assert_eq!(triage.remaining, 1);
}

#[test]
fn delegate_without_people_prompts_to_add_someone() {
    let mut controller = triage_person_controller(Vec::new());
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();

    assert_eq!(triage.handle(TriageKey::Delegate, &mut controller), None);

    assert!(triage.picker.is_none());
    assert_eq!(
        triage.error(),
        Some("There is no one to delegate to. Add someone in People first.")
    );
    assert_eq!(controller.get(first).unwrap().state, State::Inbox);
    assert_eq!(triage.current, Some(first));
}

#[test]
fn person_picker_filters_navigates_and_escape_cancels() {
    let priya = Person::new("Priya", None, ts(1)).unwrap();
    let sam = Person::new("Sam", None, ts(2)).unwrap();
    let mut controller = triage_person_controller(vec![priya, sam]);
    let mut triage = triage_with(&controller);
    let first = triage.current.unwrap();
    triage.handle(TriageKey::Delegate, &mut controller);

    triage.type_char('s');
    let names: Vec<&str> = triage
        .person_matches(&controller)
        .iter()
        .map(|person| person.name.as_str())
        .collect();
    assert_eq!(names, ["Sam"]);
    triage.backspace();
    assert_eq!(triage.person_matches(&controller).len(), 2);

    assert_eq!(
        triage.handle(TriageKey::PickerDown, &mut controller),
        Some(TriageAction::Changed)
    );
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 1);
    assert_eq!(
        triage.handle(TriageKey::PickerUp, &mut controller),
        Some(TriageAction::Changed)
    );
    assert_eq!(triage.picker.as_ref().unwrap().selected(), 0);

    assert_eq!(
        triage.handle(TriageKey::Escape, &mut controller),
        Some(TriageAction::Changed)
    );
    assert!(triage.picker.is_none());
    assert_eq!(controller.get(first).unwrap().state, State::Inbox);
    assert_eq!(controller.get(first).unwrap().assignee_id, None);
}

#[test]
fn d_is_bound_to_delegate_without_colliding_with_existing_triage_keys() {
    assert_eq!(
        route_triage_key("d", Some("d"), false),
        TriageInput::Command(TriageKey::Delegate)
    );
    for (key, expected) in [
        ("p", TriageKey::Project),
        ("g", TriageKey::Section),
        ("t", TriageKey::DueToday),
        ("s", TriageKey::Snooze),
        ("x", TriageKey::Drop),
    ] {
        assert_eq!(
            route_triage_key(key, Some(key), false),
            TriageInput::Command(expected)
        );
    }
    assert_eq!(
        route_triage_key("d", Some("d"), true),
        TriageInput::Text("d")
    );
}

#[test]
fn triage_s_snoozes_g_section_n_unbound() {
    assert_eq!(
        route_triage_key("s", Some("s"), false),
        TriageInput::Command(TriageKey::Snooze)
    );
    assert_eq!(
        route_triage_key("g", Some("g"), false),
        TriageInput::Command(TriageKey::Section)
    );
    assert_eq!(route_triage_key("n", Some("n"), false), TriageInput::Idle);
    // An open picker still owns every printable letter.
    assert_eq!(
        route_triage_key("g", Some("g"), true),
        TriageInput::Text("g")
    );
}

#[test]
fn empty_triage_has_no_current_task() {
    let controller = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));

    let triage = triage_with(&controller);

    assert_eq!(triage.current, None);
    assert_eq!(triage.remaining, 0);
}
