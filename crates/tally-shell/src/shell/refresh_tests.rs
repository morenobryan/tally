//! Writes rebuild only the list, the sidebar and the visible screen
//! ([`Shell::refresh_after_write`]); every other screen is rebuilt by the
//! `show_*` that brings it on screen. These tests pin "current when shown"
//! for every screen after completion, undo, redo, a sidebar drop, a capture
//! and a wake tick.

use super::*;
use tally_core::test_support::{FixedClock, date, ts};
use tally_core::{Block, BlockKind, Flexibility, Kind, Person, Project, State, Task, WipCap};
use tally_viewmodel::drag::DropTarget;

use crate::screens::list::DropOutcome;

/// The screens a write can leave hidden.
const NAMED_SCREENS: [AppMode; 6] = [
    AppMode::Day,
    AppMode::Calendar,
    AppMode::Focus,
    AppMode::Overview,
    AppMode::Waiting,
    AppMode::Triage,
];

/// A list-mode shell on 2026-11-25 where every screen has data to change:
/// an active Alpha task due today and planned in today's block (Day,
/// Calendar, Focus, Overview), an inbox task (triage) and an Alpha task waiting on Priya
/// (Waiting). Every screen's cache is built first, as if each had been
/// visited.
fn every_screen_app(dir: &tempfile::TempDir) -> (Shell, [TaskId; 3]) {
    let day = date(2026, 11, 25);
    let mut store = TaskStore::open(&dir.path().join("tally.db"), &[6u8; 32]).unwrap();
    let project = Project::new("Alpha", ts(1)).unwrap();
    let person = Person::new("Priya", None, ts(1)).unwrap();
    let block = Block::new(
        day,
        600,
        720,
        BlockKind::Deep,
        Flexibility::Committed,
        ts(1),
    )
    .unwrap();
    let mut planned = Task::new("planned alpha task", ts(1)).unwrap();
    planned.state = State::Active;
    planned.kind = Kind::Deep;
    planned.estimate_min = Some(30);
    planned.project_id = Some(project.id);
    // Due today, so the calendar's open count moves with it.
    planned.due_on = Some(day);
    planned.plan(Some(block.id), Some(0), ts(1));
    let inbox = Task::new("sort me", ts(2)).unwrap();
    let mut waiting = Task::new("reply from Priya", ts(3)).unwrap();
    waiting.state = State::Waiting;
    waiting.project_id = Some(project.id);
    waiting.assignee_id = Some(person.id);
    waiting.delegated_at = Some(ts(3));
    waiting.chase_on = Some(day);
    let ids = [planned.id, inbox.id, waiting.id];
    store.insert_project(&project).unwrap();
    store.insert_person(&person).unwrap();
    store.insert_block(&block).unwrap();
    for task in [&planned, &inbox, &waiting] {
        store.insert(task).unwrap();
    }
    let project_id = project.id;
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![planned, inbox, waiting],
            projects: vec![project],
            sections: Vec::new(),
            persons: vec![person],
            blocks: vec![block],
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
        },
        store,
        Box::new(FixedClock::at(day)),
    );
    let mut app = Shell::new(Some(controller), day);
    app.focus.show(Some(project_id));
    app.refresh_all_screens();
    (app, ids)
}

/// What `mode` paints, as text: the public fields its screen reads.
fn painted(app: &Shell, mode: AppMode) -> String {
    match mode {
        AppMode::List => format!("{:?} {:?}", app.view_model.rows, app.view_model.sidebar),
        AppMode::Day => format!(
            "{:?} {:?} {:?} {:?}",
            app.day.proposal, app.day.timeline, app.day.held, app.day.wip
        ),
        AppMode::Calendar => format!("{:?}", app.calendar.days),
        AppMode::Focus => format!(
            "{:?} {:?} {:?} {:?} {:?}",
            app.focus.project_name,
            app.focus.current_block,
            app.focus.next,
            app.focus.sections,
            app.focus.wip
        ),
        AppMode::Overview => format!(
            "{:?} {:?} {:?} {:?}",
            app.overview.rows, app.overview.wip, app.overview.week, app.overview.unscheduled
        ),
        AppMode::Waiting => format!("{:?}", app.waiting.rows),
        AppMode::Triage => format!("{:?} {:?}", app.triage.current, app.triage.remaining),
    }
}

/// Brings `mode` on screen the way the window does.
fn show(app: &mut Shell, mode: AppMode) {
    match mode {
        AppMode::List => app.show_list(),
        AppMode::Day => app.show_day(),
        AppMode::Calendar => app.show_calendar(),
        AppMode::Focus => app.show_focus(),
        AppMode::Overview => app.show_overview(),
        AppMode::Waiting => app.show_waiting(),
        AppMode::Triage => {
            if app.mode != AppMode::Triage {
                app.show_list();
                app.toggle_triage();
            }
        }
    }
}

/// What `mode` would paint if its cache were rebuilt from the controller now.
fn rebuilt(app: &mut Shell, mode: AppMode) -> String {
    let controller = app.controller.as_ref().unwrap();
    let today = controller.today();
    match mode {
        AppMode::List => app.view_model.refresh(controller, controller.now()),
        AppMode::Day => app.day.refresh(controller),
        AppMode::Calendar => app.calendar.refresh(controller, today),
        AppMode::Focus => app.focus.refresh(controller, today),
        AppMode::Overview => app.overview.refresh(controller, today),
        AppMode::Waiting => app.waiting.refresh(controller, today),
        AppMode::Triage => app.triage.refresh(controller),
    }
    painted(app, mode)
}

/// Completes the three fixture tasks from the list, as the window does.
fn complete_from_the_list(app: &mut Shell, ids: [TaskId; 3]) {
    for id in ids {
        assert!(app.begin_completion(id), "{id:?} is a visible row");
        assert_eq!(app.finish_completion(id), None);
    }
}

#[test]
fn completions_from_the_list_are_current_on_every_screen_when_it_is_shown() {
    for mode in NAMED_SCREENS {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ids) = every_screen_app(&dir);
        let before = painted(&app, mode);

        complete_from_the_list(&mut app, ids);
        assert!(
            app.view_model.rows.is_empty(),
            "the list is rebuilt at once"
        );

        show(&mut app, mode);
        let shown = painted(&app, mode);
        assert_ne!(
            shown, before,
            "{mode:?}: the completions change this screen"
        );
        assert_eq!(
            shown,
            rebuilt(&mut app, mode),
            "{mode:?} is current when shown"
        );
    }
}

#[test]
fn undo_and_redo_from_the_list_are_current_on_every_screen_when_it_is_shown() {
    for mode in NAMED_SCREENS {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ids) = every_screen_app(&dir);
        complete_from_the_list(&mut app, ids);
        show(&mut app, mode);
        let completed = painted(&app, mode);
        app.show_list();

        for _ in 0..3 {
            assert!(app.undo());
        }
        assert_eq!(app.view_model.rows.len(), 3, "the list is rebuilt at once");
        show(&mut app, mode);
        let undone = painted(&app, mode);
        assert_ne!(undone, completed, "{mode:?}: undo changes this screen");
        assert_eq!(
            undone,
            rebuilt(&mut app, mode),
            "{mode:?} is current after undo"
        );

        app.show_list();
        for _ in 0..3 {
            assert!(app.redo());
        }
        show(&mut app, mode);
        let redone = painted(&app, mode);
        assert_eq!(redone, completed, "{mode:?}: redo restores the completions");
        assert_eq!(
            redone,
            rebuilt(&mut app, mode),
            "{mode:?} is current after redo"
        );
    }
}

#[test]
fn undo_on_a_visible_screen_rebuilds_it_at_once() {
    for mode in NAMED_SCREENS {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, ids) = every_screen_app(&dir);
        complete_from_the_list(&mut app, ids);
        show(&mut app, mode);
        let completed = painted(&app, mode);

        for _ in 0..3 {
            assert!(app.undo());
        }
        assert_eq!(app.mode, mode, "undo does not change screens");
        let undone = painted(&app, mode);
        assert_ne!(undone, completed, "{mode:?} repaints without a show");
        assert_eq!(undone, rebuilt(&mut app, mode), "{mode:?} is current");
        assert_eq!(
            painted(&app, AppMode::List),
            rebuilt(&mut app, AppMode::List),
            "the sidebar counts are current at once"
        );
    }
}

#[test]
fn a_sidebar_drop_from_any_screen_is_current_everywhere_when_shown() {
    for visible in NAMED_SCREENS {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, [planned, ..]) = every_screen_app(&dir);
        show(&mut app, visible);
        let outcome = app.list_drop_task(planned, DropTarget::Inbox);
        assert!(matches!(outcome, DropOutcome::Moved { .. }), "{outcome:?}");
        assert_eq!(
            painted(&app, visible),
            rebuilt(&mut app, visible),
            "{visible:?}, where the drop happened, is current at once"
        );
        assert_eq!(
            painted(&app, AppMode::List),
            rebuilt(&mut app, AppMode::List),
            "the sidebar counts are current at once"
        );
        for mode in NAMED_SCREENS {
            show(&mut app, mode);
            assert_eq!(
                painted(&app, mode),
                rebuilt(&mut app, mode),
                "{mode:?} is current when shown after a drop from {visible:?}"
            );
        }
    }
}

#[test]
fn a_capture_from_any_screen_is_current_everywhere_when_shown() {
    for visible in NAMED_SCREENS {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, _) = every_screen_app(&dir);
        show(&mut app, visible);
        app.capture("ask Priya /to:Priya", None).unwrap();
        assert_eq!(
            painted(&app, visible),
            rebuilt(&mut app, visible),
            "{visible:?}, where the capture happened, is current at once"
        );
        assert_eq!(
            painted(&app, AppMode::List),
            rebuilt(&mut app, AppMode::List),
            "the sidebar counts are current at once"
        );
        for mode in NAMED_SCREENS {
            show(&mut app, mode);
            assert_eq!(
                painted(&app, mode),
                rebuilt(&mut app, mode),
                "{mode:?} is current when shown after a capture from {visible:?}"
            );
        }
    }
}

#[test]
fn a_capture_does_not_rebuild_hidden_screens() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _) = every_screen_app(&dir);
    let waiting = painted(&app, AppMode::Waiting);
    let overview = painted(&app, AppMode::Overview);

    app.capture("ask Priya /to:Priya", None).unwrap();

    assert_eq!(painted(&app, AppMode::Waiting), waiting);
    assert_eq!(painted(&app, AppMode::Overview), overview);
    assert_ne!(
        rebuilt(&mut app, AppMode::Waiting),
        waiting,
        "the capture did change Waiting"
    );
}

#[test]
fn a_write_does_not_rebuild_hidden_screens() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = every_screen_app(&dir);
    let overview = painted(&app, AppMode::Overview);
    let calendar = painted(&app, AppMode::Calendar);

    complete_from_the_list(&mut app, ids);

    // The cost this saves at 50k: hidden caches wait for their `show_*`.
    assert_eq!(painted(&app, AppMode::Overview), overview);
    assert_eq!(painted(&app, AppMode::Calendar), calendar);
}
