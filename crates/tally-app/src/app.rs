//! The GPUI windows, menus, actions and capture panel over [`tally_shell::Shell`].
//!
//! Everything that decides what the app does without a window lives in
//! `tally-shell`; this module wires it to GPUI: the event loop, windows,
//! actions and key bindings, the capture hotkey and overlay, repaint
//! notifications, and the fatal-error window.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use async_channel::Sender;
use gpui::{
    App, Application, AsyncApp, Bounds, Context, Entity, Global, IntoElement, KeyBinding, Menu,
    MenuItem, ParentElement, Render, Styled, Window, WindowBounds, WindowHandle, WindowKind,
    WindowOptions, actions, div, prelude::*, px, size,
};
use tally_platform::FrontmostApp;
use tally_platform::hotkey::{
    DEFAULT_CAPTURE_HOTKEY, HotkeyHandle, HotkeySpec, register as register_hotkey,
};
use tally_shell::{WindowSetupPhases, record_prewarm};
use tally_store::VaultLock;

use crate::i18n::t;
use crate::ui::{CaptureEvent, CaptureOverlayView, ResolveTheme as _, TaskListView, ThemeMode};

pub(crate) use tally_shell::{AppMode, Shell as TallyApp, StartupError};

/// Width of the capture overlay, in points.
const CAPTURE_WIDTH: f32 = 560.0;
/// Height of the capture overlay, in points.
const CAPTURE_HEIGHT: f32 = 112.0;

/// Runs one shell wake tick and repaints the windows when it changed a model.
///
/// Shaped as an [`Entity::update`] callback; returns the delay until the next
/// tick.
pub(crate) fn check_wakes(app: &mut TallyApp, cx: &mut Context<'_, TallyApp>) -> Duration {
    let outcome = app.check_wakes();
    if outcome.changed {
        cx.notify();
    }
    outcome.delay
}

/// Handles Tally → Back Up Vault, synchronously on the UI thread.
///
/// Auto-repeated or held key presses are ignored, like undo and redo, so one
/// physical press writes at most one backup.
fn back_up_vault(cx: &mut App) {
    back_up_vault_with_repeat(cx, tally_platform::native_key_is_repeat());
}

/// Shared action body so tests can exercise the repeat guard directly.
fn back_up_vault_with_repeat(cx: &mut App, repeat: bool) {
    let app = cx.global::<ShellState>().app.clone();
    let directory = cx.global::<ShellState>().backup_directory.clone();
    app.update(cx, |app, cx| {
        if app.back_up_vault(directory.as_deref(), repeat) {
            cx.notify();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view_model::{CalendarViewModel, SidebarKind};
    use gpui::{AnyWindowHandle, TestAppContext, WindowId};
    use tally_core::test_support::{FixedClock, date, ts};
    use tally_core::{
        Block, BlockKind, Command, Controller, ControllerSeed, Flexibility, Priority, Project,
        State, Task, TaskId, WipCap,
    };
    use tally_shell::test_support::{
        MovableClock, stored_controller, stored_controller_with, waiting_app,
    };
    use tally_store::TaskStore;

    fn window_ids(cx: &TestAppContext) -> Vec<WindowId> {
        cx.windows()
            .iter()
            .map(AnyWindowHandle::window_id)
            .collect()
    }

    fn list_shell() -> (TestAppContext, AnyWindowHandle) {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            let app = cx.new(|_| TallyApp {
                calendar: CalendarViewModel::default(),
                ..TallyApp::new(None, date(2026, 11, 25))
            });
            cx.set_global(ShellState {
                app,
                list: None,
                shutdown_vault: None,
                backup_directory: None,
            });
            install_menu(cx, true);
            show_list(cx);
        });
        let [list] = cx.windows()[..] else {
            panic!("the shell should start with one list window");
        };
        (cx, list)
    }

    #[test]
    fn back_up_vault_action_posts_the_path_then_a_single_failure_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let controller = stored_controller(&dir);
        let backups = dir.path().join("Backups");
        let (cx, _list) = list_shell_with_backup_directory(controller, Some(backups.clone()));

        // This is the app dispatch entry point GPUI's native menu uses.
        cx.update(|cx| cx.dispatch_action(&BackUpVault));
        cx.update(|cx| {
            let app = cx.global::<ShellState>().app.read(cx);
            let notice = app.notice.clone().expect("the action must post a notice");
            let path = notice
                .strip_prefix("backed up to ")
                .expect("a success notice names the path");
            let path = PathBuf::from(path);
            assert!(path.is_file(), "{notice}");
            assert_eq!(path.parent(), Some(backups.as_path()));
        });

        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, b"not a folder").unwrap();
        cx.update(|cx| {
            cx.global_mut::<ShellState>().backup_directory = Some(blocked);
            cx.dispatch_action(&BackUpVault);
        });
        cx.update(|cx| {
            let app = cx.global::<ShellState>().app.read(cx);
            let notice = app
                .notice
                .clone()
                .expect("the failed action must post a notice");
            assert!(notice.starts_with("could not back up: "), "{notice}");
            assert_eq!(
                notice.matches("could not back up").count(),
                1,
                "the notice must not repeat its prefix: {notice}"
            );
        });
    }

    #[test]
    fn repeated_backup_key_writes_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let controller = stored_controller(&dir);
        let backups = dir.path().join("Backups");
        let (cx, _list) = list_shell_with_backup_directory(controller, Some(backups.clone()));

        // The app action uses this same body with the native repeat flag.
        cx.update(|cx| back_up_vault_with_repeat(cx, false));
        cx.update(|cx| {
            for _ in 0..3 {
                back_up_vault_with_repeat(cx, true);
            }
        });

        let files = std::fs::read_dir(&backups)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".db"))
            .count();
        assert_eq!(files, 1, "held or repeated presses must write one file");
        cx.update(|cx| {
            let app = cx.global::<ShellState>().app.read(cx);
            let notice = app
                .notice
                .as_deref()
                .expect("the first press posts a notice");
            assert!(notice.starts_with("backed up to "), "{notice}");
        });
    }

    fn list_shell_with(controller: Controller<TaskStore>) -> (TestAppContext, AnyWindowHandle) {
        list_shell_with_backup_directory(controller, None)
    }

    fn list_shell_with_backup_directory(
        controller: Controller<TaskStore>,
        backup_directory: Option<PathBuf>,
    ) -> (TestAppContext, AnyWindowHandle) {
        let cx = TestAppContext::single();
        cx.update(|cx| {
            let mut state = TallyApp {
                calendar: CalendarViewModel::default(),
                ..TallyApp::new(Some(controller), date(2026, 11, 25))
            };
            state.refresh_rows();
            if let Some(controller) = state.controller.as_ref() {
                state.triage.refresh(controller);
                state.day.refresh(controller);
            }
            let app = cx.new(|_| state);
            cx.set_global(ShellState {
                app,
                list: None,
                shutdown_vault: None,
                backup_directory,
            });
            install_menu(cx, true);
            show_list(cx);
        });
        let [list] = cx.windows()[..] else {
            panic!("the shell should start with one list window");
        };
        (cx, list)
    }

    #[test]
    fn repeated_clicks_in_composer_keep_text_input_active() {
        let dir = tempfile::tempdir().unwrap();
        let (cx, list) = list_shell_with(stored_controller_with(&dir, vec![]));
        let view = list.downcast::<TaskListView>().unwrap();
        let mut visual = gpui::VisualTestContext::from_window(list, &cx);
        let inside = gpui::point(gpui::px(400.0), gpui::px(660.0));
        visual.simulate_mouse_move(inside, None, gpui::Modifiers::none());
        visual.simulate_click(inside, gpui::Modifiers::none());
        visual.simulate_click(inside, gpui::Modifiers::none());
        visual.simulate_input("hello");
        cx.update(|cx| {
            view.update(cx, |view, _, _| {
                assert_eq!(view.composer_state().text, "hello");
            })
            .unwrap();
        });
    }

    #[test]
    fn details_backdrop_closes_but_clicking_inside_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("draft", ts(1)).unwrap();
        let id = task.id;
        let (cx, list) = list_shell_with(stored_controller_with(&dir, vec![task]));
        let view = list.downcast::<TaskListView>().unwrap();
        cx.update(|cx| {
            view.update(cx, |view, window, cx| view.open_details(id, window, cx))
                .unwrap();
        });
        let mut visual = gpui::VisualTestContext::from_window(list, &cx);
        let inside = gpui::point(gpui::px(512.0), gpui::px(150.0));
        visual.simulate_mouse_move(inside, None, gpui::Modifiers::none());
        visual.simulate_click(inside, gpui::Modifiers::none());
        assert!(cx.update(|cx| view.update(cx, |view, _, _| view.details_open()).unwrap()));
        let outside = gpui::point(gpui::px(20.0), gpui::px(150.0));
        visual.simulate_mouse_move(outside, None, gpui::Modifiers::none());
        visual.simulate_click(outside, gpui::Modifiers::none());
        assert!(!cx.update(|cx| view.update(cx, |view, _, _| view.details_open()).unwrap()));
    }

    #[test]
    fn clicking_elsewhere_in_details_closes_an_open_picker_but_keeps_the_modal() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("draft", ts(1)).unwrap();
        let id = task.id;
        let (cx, list) = list_shell_with(stored_controller_with(&dir, vec![task]));
        let view = list.downcast::<TaskListView>().unwrap();
        cx.update(|cx| {
            view.update(cx, |view, window, cx| {
                view.open_details(id, window, cx);
                view.open_details_project_picker(cx);
            })
            .unwrap();
        });
        let picker_open = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                view.update(cx, |view, _, _| view.details_picker_open())
                    .unwrap()
            })
        };
        assert!(picker_open(&mut cx.clone()));

        let mut visual = gpui::VisualTestContext::from_window(list, &cx);
        let inside = gpui::point(gpui::px(512.0), gpui::px(150.0));
        visual.simulate_mouse_move(inside, None, gpui::Modifiers::none());
        visual.simulate_click(inside, gpui::Modifiers::none());

        assert!(!picker_open(&mut cx.clone()));
        assert!(cx.update(|cx| view.update(cx, |view, _, _| view.details_open()).unwrap()));
    }

    #[test]
    fn the_details_modal_is_fully_keyboard_driven() {
        use crate::ui::DetailsField;
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("draft", ts(1)).unwrap();
        let id = task.id;
        let (mut cx, list) = list_shell_with(stored_controller_with(&dir, vec![task]));
        let view = list.downcast::<TaskListView>().unwrap();
        cx.update(|cx| {
            view.update(cx, |view, window, cx| view.open_details(id, window, cx))
                .unwrap();
        });
        let today = cx.update(|cx| {
            cx.global::<ShellState>()
                .app
                .read(cx)
                .controller
                .as_ref()
                .unwrap()
                .today()
        });
        let draft = |cx: &mut TestAppContext| {
            cx.update(|cx| view.update(cx, |view, _, _| view.details_draft().unwrap()))
                .unwrap()
        };

        // Title → Notes → Due; ↓ opens the month grid on today, → moves a
        // day, ↵ picks it and closes the grid.
        cx.simulate_keystrokes(list, "tab tab");
        assert_eq!(draft(&mut cx).1, DetailsField::Due);
        cx.simulate_keystrokes(list, "down right enter");
        assert_eq!(
            draft(&mut cx).0.due,
            crate::i18n::numeric_date(today.tomorrow().unwrap())
        );

        // Deadline → Project; ↵ opens its picker and esc closes it again.
        cx.simulate_keystrokes(list, "tab tab");
        assert_eq!(draft(&mut cx).1, DetailsField::Project);
        cx.simulate_keystrokes(list, "enter");
        assert!(cx.update(|cx| {
            view.update(cx, |view, _, _| view.details_picker_open())
                .unwrap()
        }));
        cx.simulate_keystrokes(list, "escape");
        assert!(!cx.update(|cx| {
            view.update(cx, |view, _, _| view.details_picker_open())
                .unwrap()
        }));
        assert!(cx.update(|cx| view.update(cx, |view, _, _| view.details_open()).unwrap()));

        // Section → Person → Priority; digits and arrows choose a priority.
        cx.simulate_keystrokes(list, "tab tab tab");
        assert_eq!(draft(&mut cx).1, DetailsField::Priority);
        cx.simulate_keystrokes(list, "1");
        assert_eq!(draft(&mut cx).0.priority, Priority::P1);
        cx.simulate_keystrokes(list, "right right");
        assert_eq!(draft(&mut cx).0.priority, Priority::P3);

        // Tab wraps back to the title, which still holds its text.
        cx.simulate_keystrokes(list, "tab");
        let (draft, focus) = draft(&mut cx);
        assert_eq!(focus, DetailsField::Title);
        assert_eq!(draft.title, "draft");
    }

    #[test]
    fn details_fields_receive_modified_arrow_keys() {
        let dir = tempfile::tempdir().unwrap();
        let mut task = Task::new("alpha beta", ts(1)).unwrap();
        task.notes = Some("alpha beta".into());
        task.due_on = Some(date(2026, 12, 18));
        task.deadline_on = Some(date(2026, 12, 19));
        let id = task.id;
        let (mut cx, list) = list_shell_with(stored_controller_with(&dir, vec![task]));
        let view = list.downcast::<TaskListView>().unwrap();
        cx.update(|cx| {
            view.update(cx, |view, window, cx| view.open_details(id, window, cx))
                .unwrap();
        });
        for state in [
            TaskListView::details_title_state
                as fn(&TaskListView) -> &crate::ui::text_field::TextFieldState,
            TaskListView::details_notes_state,
            TaskListView::details_due_state,
            TaskListView::details_deadline_state,
        ] {
            cx.simulate_keystrokes(list, "cmd-right cmd-shift-left");
            cx.update(|cx| {
                view.update(cx, |view, _, _| {
                    let state = state(view);
                    assert_eq!(state.selection, 0..state.text.len());
                })
                .unwrap();
            });
            cx.simulate_keystrokes(list, "right alt-left");
            cx.update(|cx| {
                view.update(cx, |view, _, _| {
                    let state = state(view);
                    assert!(state.selection.is_empty());
                    assert!(state.selection.start < state.text.len());
                })
                .unwrap();
            });
            cx.simulate_keystrokes(list, "alt-shift-right");
            cx.update(|cx| {
                view.update(cx, |view, _, _| {
                    let state = state(view);
                    assert!(
                        !state.selection.is_empty(),
                        "Option-Shift-Right selects a word"
                    );
                })
                .unwrap();
            });
            cx.simulate_keystrokes(list, "tab");
        }
    }

    /// A shell whose list shows one accepted task, selected.
    fn one_active_task_shell() -> (
        tempfile::TempDir,
        TestAppContext,
        AnyWindowHandle,
        Entity<TallyApp>,
        TaskId,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let mut controller = stored_controller(&dir);
        controller
            .dispatch(Command::Capture("finish the draft".to_owned()))
            .unwrap();
        let id = controller.inbox_queue()[0].id;
        controller.dispatch(Command::Accept(id)).unwrap();
        let (cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        cx.update(|cx| {
            app.update(cx, |app, _| app.view_model.selected = Some(id));
        });
        (dir, cx, list, app, id)
    }

    #[test]
    fn enter_completes_the_task_once_the_animation_has_played() {
        let (_dir, mut cx, list, app, id) = one_active_task_shell();

        cx.simulate_keystrokes(list, "enter");
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Done
            );
            assert_eq!(app.view_model.rows, []);
            assert_eq!(app.view_model.completing(), []);
        });
    }

    #[test]
    fn undo_during_the_completion_animation_commits_it_and_then_reverses_it() {
        let (_dir, mut cx, list, app, id) = one_active_task_shell();

        cx.simulate_keystrokes(list, "enter");
        cx.simulate_keystrokes(list, "cmd-z");
        // The animation's timer still fires; it must not complete the task
        // a second time behind the undo.
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.notice.as_deref(), Some("undid: complete task"));
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Active
            );
            assert_eq!(app.view_model.rows, [id]);
        });
    }

    #[test]
    fn undo_shortcut_restores_rows_and_triage_and_names_the_entry() {
        let dir = tempfile::tempdir().unwrap();
        let mut controller = stored_controller(&dir);
        controller
            .dispatch(Command::Capture("inbox task".to_owned()))
            .unwrap();
        let id = controller.inbox_queue()[0].id;
        controller.dispatch(Command::Accept(id)).unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        cx.update(|cx| {
            let app = app.read(cx);
            assert!(app.controller.as_ref().unwrap().can_undo());
            assert_eq!(app.triage.current, None);
        });

        cx.simulate_keystrokes(list, "cmd-z");

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.notice.as_deref(), Some("undid: accept task"));
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Inbox
            );
            assert_eq!(app.view_model.rows, [id]);
            assert_eq!(app.view_model.sidebar[0].count, 1, "Inbox badge refreshed");
            assert_eq!(app.triage.current, Some(id));
            assert!(app.controller.as_ref().unwrap().can_redo());
        });
    }

    #[test]
    fn redo_shortcut_reapplies_the_entry_and_refreshes_the_models() {
        let dir = tempfile::tempdir().unwrap();
        let mut controller = stored_controller(&dir);
        controller
            .dispatch(Command::Capture("inbox task".to_owned()))
            .unwrap();
        let id = controller.inbox_queue()[0].id;
        controller.dispatch(Command::Accept(id)).unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());

        cx.simulate_keystrokes(list, "cmd-z");
        cx.simulate_keystrokes(list, "cmd-shift-z");

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.notice.as_deref(), Some("redid: accept task"));
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Active
            );
            assert_eq!(app.view_model.rows, [id]);
            assert_eq!(app.triage.current, None);
            assert!(app.controller.as_ref().unwrap().can_undo());
            assert!(!app.controller.as_ref().unwrap().can_redo());
        });
    }

    #[test]
    fn undo_refreshes_the_day_timeline_for_a_completed_planned_task() {
        let day = date(2026, 11, 25);
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[4u8; 32]).unwrap();
        let block = Block::new(
            day,
            540,
            600,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap();
        let block_id = block.id;
        let mut task = Task::new("planned task", ts(1)).unwrap();
        task.state = State::Active;
        task.kind = tally_core::Kind::Deep;
        task.estimate_min = Some(30);
        task.plan(Some(block_id), Some(0), ts(1));
        let id = task.id;
        store.insert_block(&block).unwrap();
        store.insert(&task).unwrap();
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: vec![block],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(FixedClock::at(day)),
        );
        controller.dispatch(Command::Complete(id)).unwrap();
        let (cx, _) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        assert!(cx.update(|cx| {
            app.read(cx).day.timeline.blocks[0]
                .items
                .iter()
                .all(|item| item.task_id != id)
        }));

        assert!(cx.update(|cx| app.update(cx, |app, _| app.undo())));

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().block_id,
                Some(block_id)
            );
            assert!(
                app.day.timeline.blocks[0]
                    .items
                    .iter()
                    .any(|item| item.task_id == id),
                "the Day timeline is rebuilt, not just the list"
            );
        });
    }

    #[test]
    fn repeated_or_empty_undo_changes_nothing_and_reports_the_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("inbox task", ts(1)).unwrap();
        let id = task.id;
        let mut controller = stored_controller_with(&dir, vec![task]);
        controller.dispatch(Command::Accept(id)).unwrap();
        let (cx, _) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());

        let repeated = cx.update(|cx| app.update(cx, |app, _| app.undo_shortcut(true)));
        assert!(!repeated);
        cx.update(|cx| {
            let app = app.read(cx);
            assert!(app.notice.is_none(), "a repeated press is silently ignored");
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Active
            );
        });

        assert!(cx.update(|cx| app.update(cx, |app, _| app.undo_shortcut(false))));
        assert!(!cx.update(|cx| app.update(cx, |app, _| app.undo_shortcut(false))));
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(
                app.notice.as_deref(),
                Some("could not undo: there is nothing to undo")
            );
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Inbox
            );
        });
    }

    #[test]
    fn undo_and_redo_menu_actions_follow_the_journal() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("inbox task", ts(1)).unwrap();
        let id = task.id;
        let mut controller = stored_controller_with(&dir, vec![task]);
        controller.dispatch(Command::Accept(id)).unwrap();
        let (mut cx, list) = list_shell_with(controller);
        cx.update(|cx| {
            list.update(cx, |_, window, _| window.activate_window())
                .unwrap();
        });

        assert!(cx.update(|cx| cx.is_action_available(&Undo)));
        assert!(!cx.update(|cx| cx.is_action_available(&Redo)));

        cx.simulate_keystrokes(list, "cmd-z");

        assert!(
            !cx.update(|cx| cx.is_action_available(&Undo)),
            "an emptied undo side greys out Undo"
        );
        assert!(
            cx.update(|cx| cx.is_action_available(&Redo)),
            "the undone entry enables Redo"
        );
    }

    #[test]
    fn undo_is_ignored_while_search_management_or_a_triage_picker_has_text_focus() {
        let dir = tempfile::tempdir().unwrap();
        let first = Task::new("first", ts(1)).unwrap();
        let second = Task::new("second", ts(2)).unwrap();
        let first_id = first.id;
        let second_id = second.id;
        let mut controller = stored_controller_with(&dir, vec![first, second]);
        controller.dispatch(Command::Accept(first_id)).unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let view = list.downcast::<TaskListView>().expect("list window");
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());

        // Search field.
        cx.simulate_keystrokes(list, "cmd-k");
        cx.simulate_keystrokes(list, "cmd-z");
        assert!(!cx.update(|cx| {
            view.update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                .unwrap()
        }));
        cx.simulate_keystrokes(list, "escape");

        // Management name field.
        cx.update(|cx| {
            view.update(cx, |view, _, cx| view.open_projects(cx))
                .unwrap();
        });
        cx.simulate_keystrokes(list, "cmd-z");
        assert!(!cx.update(|cx| {
            view.update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                .unwrap()
        }));
        cx.simulate_keystrokes(list, "escape");

        // Triage picker filter.
        cx.simulate_keystrokes(list, "tab");
        cx.simulate_keystrokes(list, "p");
        cx.simulate_keystrokes(list, "cmd-z");
        assert!(!cx.update(|cx| {
            view.update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                .unwrap()
        }));

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(
                app.controller
                    .as_ref()
                    .unwrap()
                    .get(first_id)
                    .unwrap()
                    .state,
                State::Active,
                "undo must not fire behind an active text editor"
            );
            assert!(app.controller.as_ref().unwrap().can_undo());
            assert!(app.notice.is_none());
            assert_eq!(app.triage.current, Some(second_id));
            assert!(
                app.triage.picker.is_some(),
                "the test must still be in the picker context"
            );
        });
    }

    #[test]
    fn undo_is_ignored_while_the_list_delegate_picker_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("delegate me", ts(1)).unwrap();
        let id = task.id;
        let mut controller = stored_controller_with(&dir, vec![task]);
        controller.dispatch(Command::Accept(id)).unwrap();
        controller
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let view = list.downcast::<TaskListView>().expect("list window");
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());

        cx.simulate_keystrokes(list, "d");
        assert!(
            cx.update(|cx| app.read(cx).view_model.delegate_picker.is_some()),
            "d opens the list delegate picker"
        );
        assert!(!cx.update(|cx| {
            view.update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                .unwrap()
        }));
        cx.simulate_keystrokes(list, "cmd-z");

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Active,
                "undo must not fire behind the delegate picker"
            );
            assert!(app.controller.as_ref().unwrap().can_undo());
            assert!(app.view_model.delegate_picker.is_some());
        });
    }

    #[test]
    fn switching_modes_closes_the_list_delegate_picker() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("delegate me", ts(1)).unwrap();
        let id = task.id;
        let mut controller = stored_controller_with(&dir, vec![task]);
        controller.dispatch(Command::Accept(id)).unwrap();
        controller
            .dispatch(Command::CreatePerson {
                name: "Priya".into(),
                handle: None,
            })
            .unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());

        cx.simulate_keystrokes(list, "d");
        assert!(cx.update(|cx| app.read(cx).view_model.delegate_picker.is_some()));

        cx.simulate_keystrokes(list, "tab");
        cx.simulate_keystrokes(list, "tab");
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.mode, AppMode::List);
            assert!(
                app.view_model.delegate_picker.is_none(),
                "the picker does not survive the mode switch"
            );
        });
    }

    #[test]
    fn undo_is_ignored_while_the_focus_picker_filters() {
        let day = date(2026, 11, 25);
        let dir = tempfile::tempdir().unwrap();
        let alpha = Project::new("Alpha", ts(1)).unwrap();
        let beta = Project::new("Beta", ts(2)).unwrap();
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: vec![alpha, beta],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            TaskStore::open(&dir.path().join("tally.db"), &[6u8; 32]).unwrap(),
            Box::new(FixedClock::at(day)),
        );
        let (mut cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        let view = list.downcast::<TaskListView>().expect("list window");

        // Give the journal something an unguarded ⌘Z would undo.
        cx.update(|cx| {
            app.update(cx, |app, _| {
                app.controller
                    .as_mut()
                    .unwrap()
                    .dispatch(Command::Capture("undoable task".to_owned()))
                    .unwrap();
            });
        });

        cx.simulate_keystrokes(list, "cmd-4");
        cx.simulate_keystrokes(list, "p");
        cx.simulate_keystrokes(list, "j");
        cx.simulate_keystrokes(list, "cmd-z");

        assert!(!cx.update(|cx| {
            view.update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                .unwrap()
        }));
        cx.update(|cx| {
            let app = app.read(cx);
            let picker = app.focus.picker.as_ref().expect("picker stays open");
            assert_eq!(picker.query, "j", "j filters instead of moving");
            assert_eq!(picker.selected, 0);
            assert!(
                app.controller.as_ref().unwrap().can_undo(),
                "⌘Z must not undo behind the picker filter"
            );
            assert!(app.notice.is_none());
        });
    }

    #[test]
    fn capture_overlay_exposes_undo_and_redo_and_forwards_them() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("inbox task", ts(1)).unwrap();
        let id = task.id;
        let mut controller = stored_controller_with(&dir, vec![task]);
        controller.dispatch(Command::Accept(id)).unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        let (events, _receiver) = async_channel::unbounded();
        let overlay = cx.update(|cx| {
            let app = cx.global::<ShellState>().app.clone();
            open_overlay(cx, &app, &events).expect("the capture overlay should open")
        });

        cx.update(|cx| {
            list.update(cx, |_, window, _| window.activate_window())
                .unwrap();
        });
        assert!(cx.update(|cx| cx.is_action_available(&Undo)));

        cx.update(|cx| {
            overlay
                .update(cx, |_, window, _| window.activate_window())
                .unwrap();
        });
        cx.run_until_parked();
        assert!(
            cx.update(|cx| cx.is_action_available(&Undo)),
            "the overlay must expose Undo while the journal can undo"
        );

        // A non-empty draft owns the undo keys.
        cx.simulate_input(overlay.into(), "draft");
        cx.simulate_keystrokes(overlay.into(), "cmd-z");
        cx.update(|cx| {
            let app = app.read(cx);
            assert!(
                app.notice.is_none(),
                "undo must not fire while the overlay has text"
            );
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Active
            );
            assert!(app.controller.as_ref().unwrap().can_undo());
        });
        assert!(!cx.update(|cx| {
            overlay
                .update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                .unwrap()
        }));

        // Clearing the draft hands the action back to Tally.
        cx.simulate_keystrokes(
            overlay.into(),
            "backspace backspace backspace backspace backspace",
        );
        assert!(cx.update(|cx| {
            overlay
                .update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                .unwrap()
        }));
        cx.simulate_keystrokes(overlay.into(), "cmd-z");

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.notice.as_deref(), Some("undid: accept task"));
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Inbox
            );
        });
        cx.update(|cx| {
            overlay
                .update(cx, |_, window, _| {
                    window.refresh();
                    window.activate_window();
                })
                .unwrap();
        });
        cx.run_until_parked();
        assert!(
            cx.update(|cx| {
                overlay
                    .update(cx, |_, window, cx| window.is_action_available(&Redo, cx))
                    .unwrap()
            }),
            "the overlay menu follows the undo journal after an action"
        );
        cx.update(|cx| {
            list.update(cx, |_, window, _| window.refresh()).unwrap();
        });
        cx.run_until_parked();
        assert!(cx.update(|cx| {
            list.update(cx, |_, window, cx| window.is_action_available(&Redo, cx))
                .unwrap()
        }));
    }

    #[test]
    fn non_undo_mutations_and_mouse_actions_clear_stale_undo_feedback() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("inbox task", ts(1)).unwrap();
        let id = task.id;
        let mut controller = stored_controller_with(&dir, vec![task]);
        controller.dispatch(Command::Accept(id)).unwrap();
        let (cx, list) = list_shell_with(controller);
        let view = list.downcast::<TaskListView>().expect("list window");
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());

        // Row click.
        cx.update(|cx| {
            app.update(cx, |app, _| {
                app.notice = Some("undid: accept task".to_owned());
            });
            view.update(cx, |view, _, cx| view.select(id, cx)).unwrap();
        });
        assert!(cx.update(|cx| app.read(cx).notice.is_none()));

        // Sidebar filter.
        cx.update(|cx| {
            app.update(cx, |app, _| {
                app.notice = Some("undid: accept task".to_owned());
            });
            view.update(cx, |view, _, cx| {
                view.select_sidebar(crate::view_model::SidebarKind::All, cx);
            })
            .unwrap();
        });
        assert!(cx.update(|cx| app.read(cx).notice.is_none()));

        // Management submit: the newer inline error must not be masked.
        cx.update(|cx| {
            view.update(cx, |view, _, cx| view.open_projects(cx))
                .unwrap();
            app.update(cx, |app, _| {
                app.notice = Some("undid: accept task".to_owned());
            });
            view.update(cx, |view, _, cx| view.submit_management(cx))
                .unwrap();
        });
        cx.update(|cx| {
            let app = app.read(cx);
            assert!(app.notice.is_none());
            assert!(
                app.management.error().is_some(),
                "the newer management error owns the banner"
            );
        });
    }

    #[test]
    fn show_list_menu_action_reuses_the_active_list() {
        let (cx, list) = list_shell();
        cx.update(|cx| {
            list.update(cx, |_, window, _| window.activate_window())
                .unwrap();
        });
        assert!(cx.read(App::active_window) == Some(list));

        // The GPUI test platform has no native menus. This is the app dispatch
        // entry point that GPUI's native menu callback uses.
        cx.update(|cx| cx.dispatch_action(&ShowList));

        assert_eq!(window_ids(&cx), [list.window_id()]);
    }

    #[test]
    fn show_list_shortcut_reuses_the_list_receiving_the_keystroke() {
        let (mut cx, list) = list_shell();
        cx.simulate_keystrokes(list, "cmd-1");

        assert_eq!(window_ids(&cx), [list.window_id()]);
        assert!(cx.read(App::active_window) == Some(list));
    }

    #[test]
    fn cmd_2_opens_the_day_and_cmd_1_returns_to_the_list() {
        let (mut cx, list) = list_shell();
        cx.simulate_keystrokes(list, "cmd-2");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::Day
        );
        assert_eq!(window_ids(&cx), [list.window_id()]);

        cx.simulate_keystrokes(list, "cmd-1");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::List
        );
    }

    #[test]
    fn cmd_3_cmd_4_and_cmd_5_route_to_calendar_focus_and_overview() {
        let (mut cx, list) = list_shell();

        cx.simulate_keystrokes(list, "cmd-3");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::Calendar
        );
        cx.simulate_keystrokes(list, "cmd-4");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::Focus
        );
        cx.simulate_keystrokes(list, "cmd-5");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::Overview
        );

        cx.simulate_keystrokes(list, "escape");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::List,
            "escape returns a stub screen to the list"
        );
        assert_eq!(window_ids(&cx), [list.window_id()]);
    }

    #[test]
    fn calendar_enter_opens_the_selected_date_and_t_returns_to_today() {
        let day = date(2026, 11, 25);
        let dir = tempfile::tempdir().unwrap();
        let controller = stored_controller_with(&dir, Vec::new());
        let (mut cx, list) = list_shell_with(controller);
        assert_eq!(day, date(2026, 11, 25));

        cx.simulate_keystrokes(list, "cmd-3");
        cx.simulate_keystrokes(list, "l");
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.mode, AppMode::Calendar);
            assert_eq!(app.calendar.week_start, date(2026, 11, 30));
            assert_eq!(app.calendar.selected_date(), date(2026, 12, 2));
        });

        cx.simulate_keystrokes(list, "enter");
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.mode, AppMode::Day);
            assert_eq!(app.day.date, date(2026, 12, 2));
            assert!(!app.day.follows_today, "the calendar pins another date");
        });

        cx.simulate_keystrokes(list, "cmd-3");
        cx.simulate_keystrokes(list, "l");
        cx.simulate_keystrokes(list, "t");
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.calendar.week_start, date(2026, 11, 23));
            assert_eq!(app.calendar.selected_date(), day);
            assert!(app.calendar.following);
        });
        cx.simulate_keystrokes(list, "escape");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::List
        );
    }

    #[test]
    fn overview_enter_opens_focus_for_the_selected_project() {
        let day = date(2026, 11, 25);
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[7u8; 32]).unwrap();
        let project = Project::new("Alpha", ts(1)).unwrap();
        let project_id = project.id;
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: vec![project],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(FixedClock::at(day)),
        );
        let (mut cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());

        cx.simulate_keystrokes(list, "cmd-5");
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.mode, AppMode::Overview);
            assert_eq!(app.overview.rows.len(), 1);
            assert_eq!(app.overview.selected_project(), Some(project_id));
        });
        cx.simulate_keystrokes(list, "enter");
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.mode, AppMode::Focus);
            assert_eq!(app.focus.project, Some(project_id));
            assert_eq!(app.focus.project_name.as_deref(), Some("Alpha"));
        });

        cx.simulate_keystrokes(list, "enter");
        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.mode, AppMode::Day);
            assert_eq!(app.day.date, day);
            assert_eq!(
                app.view_model.view_filter,
                crate::view_model::ViewFilter::All,
                "Focus Enter does not change the persistent list filter"
            );
        });
    }

    #[test]
    fn opening_day_from_search_focus_leaves_undo_available() {
        let dir = tempfile::tempdir().unwrap();
        let task = Task::new("inbox task", ts(1)).unwrap();
        let id = task.id;
        let mut controller = stored_controller_with(&dir, vec![task]);
        controller.dispatch(Command::Accept(id)).unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        let view = list.downcast::<TaskListView>().expect("list window");
        cx.update(|cx| {
            list.update(cx, |_, window, _| window.activate_window())
                .unwrap();
        });

        // Type into the search field, then switch screens with the menu
        // shortcut instead of the sidebar (which resets the flag itself).
        cx.simulate_keystrokes(list, "cmd-k");
        cx.simulate_keystrokes(list, "cmd-2");

        assert_eq!(
            cx.update(|cx| app.read(cx).mode),
            AppMode::Day,
            "the test must be on the Day screen"
        );
        assert!(
            cx.update(|cx| {
                view.update(cx, |_, window, cx| window.is_action_available(&Undo, cx))
                    .unwrap()
            }),
            "stale search focus must not grey out Undo on Day"
        );

        cx.simulate_keystrokes(list, "cmd-z");

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.notice.as_deref(), Some("undid: accept task"));
            assert_eq!(
                app.controller.as_ref().unwrap().get(id).unwrap().state,
                State::Inbox
            );
        });
    }

    #[test]
    fn show_day_clears_a_stale_undo_notice_before_showing_a_template_error() {
        let (mut cx, list) = list_shell();
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        cx.update(|cx| {
            app.update(cx, |app, _| {
                app.notice = Some("undid: accept task".to_owned());
                app.template_notice = Some("template failed".to_owned());
            });
        });

        cx.simulate_keystrokes(list, "cmd-2");

        cx.update(|cx| {
            let app = app.read(cx);
            assert!(app.notice.is_none(), "Show Day clears stale undo feedback");
            assert_eq!(app.day.notice.as_deref(), Some("template failed"));
        });
    }

    #[test]
    fn show_day_menu_action_notifies_the_open_app() {
        let (mut cx, list) = list_shell();
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        let notified = Rc::new(std::cell::Cell::new(0_u32));
        let counter = Rc::clone(&notified);
        let _subscription = cx.update(|cx| {
            cx.observe(&app, move |_, _| {
                counter.set(counter.get().saturating_add(1));
            })
        });
        cx.run_until_parked();
        notified.set(0);

        cx.simulate_keystrokes(list, "cmd-2");

        assert!(
            notified.get() > 0,
            "the app must notify its window so the Day screen repaints"
        );
    }

    #[test]
    fn entering_day_or_triage_closes_the_management_panel() {
        let (mut cx, list) = list_shell();
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        cx.update(|cx| app.update(cx, |app, _| app.management.open_projects()));

        cx.simulate_keystrokes(list, "cmd-2");
        assert!(!cx.update(|cx| app.read(cx).management.is_open()));

        cx.update(|cx| app.update(cx, |app, _| app.management.open_people()));
        cx.update(|cx| app.update(cx, |app, _| app.toggle_triage()));
        assert!(
            !cx.update(|cx| app.read(cx).management.is_open()),
            "entering triage must not leave the list-only modal open"
        );
    }

    #[test]
    fn show_list_menu_action_reopens_a_closed_list() {
        let (cx, list) = list_shell();
        cx.update(|cx| {
            list.update(cx, |_, window, _| window.remove_window())
                .unwrap();
        });
        assert!(cx.windows().is_empty());
        assert!(cx.read(App::active_window).is_none());

        cx.update(|cx| cx.dispatch_action(&ShowList));

        let [reopened] = cx.windows()[..] else {
            panic!("Show List should open exactly one window after close");
        };
        assert_ne!(reopened.window_id(), list.window_id());
    }

    #[test]
    fn hotkey_wake_is_coalesced_without_losing_local_requests() {
        let (events, receiver) = async_channel::unbounded();
        let requests = CaptureRequests::new(events.clone());
        requests.hotkey();
        requests.hotkey();
        events.try_send(CaptureEvent::Local).unwrap();
        assert_eq!(receiver.try_recv(), Ok(CaptureEvent::Hotkey));
        assert_eq!(receiver.try_recv(), Ok(CaptureEvent::Local));
        assert!(receiver.try_recv().is_err());
        requests.acknowledge_hotkey();
        requests.hotkey();
        assert_eq!(receiver.try_recv(), Ok(CaptureEvent::Hotkey));
    }

    #[test]
    fn late_close_cannot_forget_a_newer_panel() {
        let mut visible = Some(2);
        assert!(!clear_if_current(&mut visible, &1));
        assert_eq!(visible, Some(2));
        assert!(clear_if_current(&mut visible, &2));
        assert_eq!(visible, None);
    }

    #[test]
    fn pending_prewarm_never_creates_a_second_panel() {
        assert!(should_prewarm(None::<u8>, None));
        assert!(!should_prewarm(Some(1), None));
        assert!(!should_prewarm(None, Some(2)));
    }

    #[test]
    fn cmd_6_opens_waiting_and_escape_returns_to_the_list() {
        let (mut cx, list) = list_shell();
        cx.simulate_keystrokes(list, "cmd-6");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::Waiting
        );

        cx.simulate_keystrokes(list, "escape");
        assert_eq!(
            cx.update(|cx| cx.global::<ShellState>().app.read(cx).mode),
            AppMode::List
        );
    }

    #[test]
    fn clicking_the_active_waiting_sidebar_row_leaves_waiting_mode() {
        let day = date(2026, 11, 25);
        let (app, _dir, _) = waiting_app(MovableClock::at(day), day, AppMode::List);
        let controller = app.controller.unwrap();
        let (mut cx, list) = list_shell_with(controller);
        let view = list.downcast::<TaskListView>().expect("list window");
        let app = cx.update(|cx| cx.global::<ShellState>().app.clone());
        cx.update(|cx| {
            app.update(cx, |app, _| {
                app.view_model.view_filter = crate::view_model::ViewFilter::Waiting;
                app.refresh_rows();
                app.show_waiting();
            });
        });

        // The row is already the active filter, so no Filter action is
        // returned; the mode change alone must still repaint the list.
        let notified = Rc::new(std::cell::Cell::new(false));
        let flag = notified.clone();
        cx.update(|cx| {
            view.update(cx, |_, _, cx| {
                let entity = cx.entity();
                cx.observe(&entity, move |_, _, _| flag.set(true)).detach();
            })
            .unwrap();
        });
        cx.update(|cx| {
            view.update(cx, |view, _, cx| {
                view.select_sidebar(SidebarKind::Waiting, cx);
            })
            .unwrap();
        });
        cx.run_until_parked();
        assert!(
            notified.get(),
            "the list view was notified when the mode changed"
        );

        cx.update(|cx| {
            let app = app.read(cx);
            assert_eq!(app.mode, AppMode::List);
            assert_eq!(
                app.view_model.view_filter,
                crate::view_model::ViewFilter::Waiting
            );
        });
    }
}

actions!(
    tally,
    [
        #[derive(Eq)]
        ShowList,
        #[derive(Eq)]
        ShowDay,
        #[derive(Eq)]
        ShowCalendar,
        #[derive(Eq)]
        ShowFocus,
        #[derive(Eq)]
        ShowOverview,
        #[derive(Eq)]
        ShowWaiting,
        #[derive(Eq)]
        Capture,
        #[derive(Eq)]
        BackUpVault,
        #[derive(Eq)]
        ShowShortcuts,
        #[derive(Eq)]
        Undo,
        #[derive(Eq)]
        Redo,
        #[derive(Eq)]
        ThemeSystem,
        #[derive(Eq)]
        ThemeLight,
        #[derive(Eq)]
        ThemeDark,
        #[derive(Eq)]
        Quit
    ]
);

struct ShellState {
    app: Entity<TallyApp>,
    list: Option<WindowHandle<TaskListView>>,
    shutdown_vault: Option<VaultLock>,
    /// Where the backup action writes; `None` uses Application Support.
    ///
    /// Tests set this to a temporary folder so dispatching `BackUpVault`
    /// never touches the real home folder.
    backup_directory: Option<PathBuf>,
}

impl Global for ShellState {}

/// Opens the list and installs app-level capture and reopen entry points.
pub(crate) fn run(app: TallyApp) {
    let trace = Rc::clone(&app.trace);
    let init_started = Instant::now();
    let application = Application::new().with_assets(crate::ui::icons::TallyAssets);
    application.on_reopen(|cx| {
        if cx.has_global::<ShellState>() {
            show_list(cx);
        }
    });
    let gpui_init = init_started.elapsed();
    let run_started = Instant::now();
    application.run(move |cx| {
        install_fonts(cx);
        let gpui_ready = run_started.elapsed();
        let app = cx.new(|_| app);
        cx.set_global(ShellState {
            app: app.clone(),
            list: None,
            shutdown_vault: None,
            backup_directory: None,
        });
        let shutdown = app.clone();
        cx.on_app_quit(move |cx| {
            // AppKit may terminate without dropping the application globals.
            // Close the connection now but retain the process lock until exit.
            let vault = shutdown.update(cx, |app, _| app.close_for_quit());
            cx.global_mut::<ShellState>().shutdown_vault = vault;
            async {}
        })
        .detach();
        let window_started = Instant::now();
        show_list(cx);
        let list_window = window_started.elapsed();
        let capture_started = Instant::now();
        let events = install_capture(cx, app.clone());
        schedule_prewarm(cx, events);
        let capture_setup = capture_started.elapsed();
        watch_snooze_wakes(cx, &app);
        cx.activate(true);
        let mut trace = trace.borrow_mut();
        if trace.finish_setup(WindowSetupPhases {
            gpui_init,
            gpui_ready,
            list_window,
            capture_setup,
        }) {
            trace.record();
        }
    });
}

fn schedule_prewarm(cx: &mut App, events: Sender<CaptureEvent>) {
    if let Some(list) = cx.global::<ShellState>().list {
        let _ = list.update(cx, |_, window, _| {
            // GPUI runs queued frame callbacks before the next draw/present.
            // Allow a list draw/present attempt on that tick, then enqueue
            // warming on the following tick. This is not a pixels milestone.
            window.on_next_frame(move |window, _| {
                window.refresh();
                window.on_next_frame(move |_, _| {
                    let _ = events.try_send(CaptureEvent::Prewarm);
                });
            });
        });
    }
}

const fn should_prewarm<T: Copy>(ready: Option<T>, visible: Option<T>) -> bool {
    ready.is_none() && visible.is_none()
}

fn activate_existing_list(cx: &mut App) -> bool {
    cx.global::<ShellState>().list.is_some_and(|handle| {
        handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    })
}

/// Registers the bundled Newsreader and Instrument Sans faces before any
/// window shapes text.
///
/// GPUI resolves families through the platform text system; adding the faces at
/// launch makes "Newsreader" and "Instrument Sans" available exactly like
/// system families.
fn install_fonts(cx: &App) {
    use std::borrow::Cow;
    let fonts = vec![
        Cow::Borrowed(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/Newsreader.ttf"
        )) as &'static [u8]),
        Cow::Borrowed(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/Newsreader-Italic.ttf"
        )) as &'static [u8]),
        Cow::Borrowed(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/InstrumentSans.ttf"
        )) as &'static [u8]),
        Cow::Borrowed(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/fonts/InstrumentSans-Italic.ttf"
        )) as &'static [u8]),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("tally: could not load the bundled faces: {error}");
    }
}

/// Applies an appearance choice from the menu and repaints the list window.
fn set_appearance(cx: &mut App, mode: ThemeMode) {
    let app = cx.global::<ShellState>().app.clone();
    app.update(cx, |app, cx| {
        app.set_theme_mode(mode);
        cx.notify();
    });
}

fn show_list(cx: &mut App) {
    let app = cx.global::<ShellState>().app.clone();
    app.update(cx, |app, cx| {
        app.show_list();
        // `Entity::update` does not notify by itself. Without this an already
        // open window keeps painting the previous screen until another event.
        cx.notify();
    });
    open_list(cx, app);
}

fn show_day(cx: &mut App) {
    let app = cx.global::<ShellState>().app.clone();
    app.update(cx, |app, cx| {
        // A template failure replaces this banner; do not let stale undo
        // feedback mask it before materialisation runs.
        app.clear_notice();
        app.show_day();
        cx.notify();
    });
    open_list(cx, app);
}

fn show_calendar(cx: &mut App) {
    let app = cx.global::<ShellState>().app.clone();
    app.update(cx, |app, cx| {
        app.clear_notice();
        app.show_calendar();
        cx.notify();
    });
    open_list(cx, app);
}

fn show_focus(cx: &mut App) {
    let app = cx.global::<ShellState>().app.clone();
    app.update(cx, |app, cx| {
        app.clear_notice();
        app.show_focus();
        cx.notify();
    });
    open_list(cx, app);
}

fn show_overview(cx: &mut App) {
    let app = cx.global::<ShellState>().app.clone();
    app.update(cx, |app, cx| {
        app.clear_notice();
        app.show_overview();
        cx.notify();
    });
    open_list(cx, app);
}

fn show_waiting(cx: &mut App) {
    let app = cx.global::<ShellState>().app.clone();
    app.update(cx, |app, cx| {
        app.clear_notice();
        app.show_waiting();
        cx.notify();
    });
    open_list(cx, app);
}

fn open_list(cx: &mut App, app: Entity<TallyApp>) {
    if activate_existing_list(cx) {
        return;
    }
    app.update(cx, check_wakes);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1040.0), px(720.0)),
            cx,
        ))),
        window_min_size: Some(size(px(760.0), px(560.0))),
        // The sidebar and content paint to the top edge; the traffic lights
        // float on the sidebar instead of a system title bar.
        titlebar: Some(gpui::TitlebarOptions {
            title: Some("Tally".into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(px(16.0), px(14.0))),
        }),
        ..Default::default()
    };
    match cx.open_window(options, |window, cx| {
        cx.new(|cx| TaskListView::new(app, window, cx))
    }) {
        Ok(handle) => cx.global_mut::<ShellState>().list = Some(handle),
        Err(error) => eprintln!("tally: could not open the task list: {error}"),
    }
}

fn watch_snooze_wakes(cx: &App, app: &Entity<TallyApp>) {
    let app = app.downgrade();
    cx.spawn(async move |cx| {
        while let Ok(delay) = app.update(cx, check_wakes) {
            cx.background_executor().timer(delay).await;
        }
    })
    .detach();
}

fn clear_if_current<T: Eq>(current: &mut Option<T>, closed: &T) -> bool {
    if current.as_ref() == Some(closed) {
        *current = None;
        true
    } else {
        false
    }
}

/// Coalesce global wakes only; local requests and close events must not be
/// dropped because a wake is waiting to be processed.
struct CaptureRequests {
    events: Sender<CaptureEvent>,
    pending: AtomicBool,
}

impl CaptureRequests {
    const fn new(events: Sender<CaptureEvent>) -> Self {
        Self {
            events,
            pending: AtomicBool::new(false),
        }
    }

    fn hotkey(&self) {
        if !self.pending.swap(true, Ordering::Relaxed) {
            let _ = self.events.try_send(CaptureEvent::Hotkey);
        }
    }

    fn acknowledge_hotkey(&self) {
        self.pending.store(false, Ordering::Relaxed);
    }
}

/// Registers global and local capture independently of window prewarming.
fn install_capture(cx: &mut App, app: Entity<TallyApp>) -> Sender<CaptureEvent> {
    let (sender, receiver) = async_channel::unbounded::<CaptureEvent>();
    let local = sender.clone();
    cx.on_action(move |_: &Capture, _| {
        let _ = local.try_send(CaptureEvent::Local);
    });
    install_menu(cx, true);
    let requests = Arc::new(CaptureRequests::new(sender.clone()));
    let handle = register_capture_hotkey(Arc::clone(&requests));
    let events = sender.clone();

    cx.spawn(async move |cx| {
        // Keeping the handle in the task keeps the Carbon registration alive.
        let _hotkey = handle;
        let mut ready = None;
        let mut visible = None;
        while let Ok(event) = receiver.recv().await {
            match event {
                CaptureEvent::Prewarm => {
                    if should_prewarm(ready, visible) {
                        let started = Instant::now();
                        ready = cx
                            .update(|cx| open_overlay(cx, &app, &sender))
                            .ok()
                            .flatten();
                        record_prewarm(started.elapsed(), ready.is_some());
                    }
                }
                CaptureEvent::Hotkey | CaptureEvent::Local => {
                    let local = event == CaptureEvent::Local;
                    // Snapshot before even the on-demand window creation path.
                    let previous = (!local)
                        .then(FrontmostApp::current)
                        .flatten()
                        .filter(|app| !app.is_current_process());
                    if !local {
                        requests.acknowledge_hotkey();
                    }
                    if let Some(handle) = visible
                        && show_overlay(cx, handle, previous.clone(), local)
                    {
                        continue;
                    }
                    visible = ready
                        .take()
                        .or_else(|| {
                            cx.update(|cx| open_overlay(cx, &app, &sender))
                                .ok()
                                .flatten()
                        })
                        .filter(|handle| show_overlay(cx, *handle, previous, true));
                }
                CaptureEvent::Closed {
                    panel,
                    return_to_list,
                } => {
                    if clear_if_current(&mut visible, &panel) {
                        if return_to_list {
                            let _ = cx.update(activate_existing_list);
                        }
                        ready = cx
                            .update(|cx| open_overlay(cx, &app, &sender))
                            .ok()
                            .flatten();
                    }
                }
            }
        }
    })
    .detach();
    events
}

fn install_menu(cx: &mut App, live: bool) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    let mut items = Vec::new();
    if live {
        // During action dispatch GPUI temporarily takes the dispatching window
        // out of its slot. Check the list handle after GPUI puts it back.
        cx.on_action(|_: &ShowList, cx| cx.defer(show_list));
        cx.on_action(|_: &ShowDay, cx| cx.defer(show_day));
        cx.on_action(|_: &ShowCalendar, cx| cx.defer(show_calendar));
        cx.on_action(|_: &ShowFocus, cx| cx.defer(show_focus));
        cx.on_action(|_: &ShowOverview, cx| cx.defer(show_overview));
        cx.on_action(|_: &ShowWaiting, cx| cx.defer(show_waiting));
        cx.on_action(|_: &BackUpVault, cx| back_up_vault(cx));
        cx.on_action(|_: &ShowShortcuts, cx| {
            if let Some(list) = cx.global::<ShellState>().list {
                let _ = list.update(cx, |view, _, cx| view.toggle_shortcuts(cx));
            }
        });
        cx.on_action(|_: &ThemeSystem, cx| set_appearance(cx, ThemeMode::System));
        cx.on_action(|_: &ThemeLight, cx| set_appearance(cx, ThemeMode::Light));
        cx.on_action(|_: &ThemeDark, cx| set_appearance(cx, ThemeMode::Dark));
        cx.bind_keys([
            KeyBinding::new("cmd-shift-n", Capture, None),
            KeyBinding::new("cmd-shift-b", BackUpVault, None),
            KeyBinding::new("cmd-/", ShowShortcuts, None),
            KeyBinding::new("cmd-1", ShowList, None),
            KeyBinding::new("cmd-2", ShowDay, None),
            KeyBinding::new("cmd-3", ShowCalendar, None),
            KeyBinding::new("cmd-4", ShowFocus, None),
            KeyBinding::new("cmd-5", ShowOverview, None),
            KeyBinding::new("cmd-6", ShowWaiting, None),
            KeyBinding::new("cmd-z", Undo, None),
            KeyBinding::new("cmd-shift-z", Redo, None),
        ]);
        items.extend([
            MenuItem::action(t("Undo"), Undo),
            MenuItem::action(t("Redo"), Redo),
            MenuItem::separator(),
            MenuItem::action(t("Show List"), ShowList),
            MenuItem::action(t("Show Day"), ShowDay),
            MenuItem::action(t("Show Calendar"), ShowCalendar),
            MenuItem::action(t("Show Focus"), ShowFocus),
            MenuItem::action(t("Show Overview"), ShowOverview),
            MenuItem::action(t("Show Waiting"), ShowWaiting),
            MenuItem::action(t("Capture…"), Capture),
            MenuItem::action(t("Back Up Vault"), BackUpVault),
            MenuItem::action(t("Keyboard Shortcuts"), ShowShortcuts),
            MenuItem::separator(),
            MenuItem::submenu(Menu {
                name: t("Appearance").into(),
                items: vec![
                    MenuItem::action(ThemeMode::System.label(), ThemeSystem),
                    MenuItem::action(ThemeMode::Light.label(), ThemeLight),
                    MenuItem::action(ThemeMode::Dark.label(), ThemeDark),
                ],
            }),
            MenuItem::separator(),
        ]);
    }
    items.push(MenuItem::action(t("Quit Tally"), Quit));
    cx.set_menus(vec![Menu {
        name: "Tally".into(),
        items,
    }]);
}

fn show_overlay(
    cx: &mut AsyncApp,
    handle: WindowHandle<CaptureOverlayView>,
    previous: Option<FrontmostApp>,
    replace_invoker: bool,
) -> bool {
    if handle
        .update(cx, |view, window, cx| {
            view.prepare(
                window,
                cx,
                previous,
                replace_invoker || !window.is_window_active(),
            );
            window.activate_window();
        })
        .is_err()
    {
        return false;
    }
    // Show first, then activate for IME, then reassert key status in case
    // activation made the list the key window.
    cx.update(|cx| cx.activate(true)).is_ok()
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
}

/// Create off-screen with no focus; `show_overlay` orders it front.
fn open_overlay(
    cx: &mut App,
    app: &Entity<TallyApp>,
    events: &Sender<CaptureEvent>,
) -> Option<WindowHandle<CaptureOverlayView>> {
    let app = app.clone();
    let events = events.clone();
    match cx.open_window(capture_window_options(cx), move |window, cx| {
        cx.new(|cx| CaptureOverlayView::new(app, events, window, cx))
    }) {
        Ok(handle) => Some(handle),
        Err(error) => {
            eprintln!("tally: could not create the capture overlay: {error}");
            None
        }
    }
}

/// Parses and registers the default hotkey, reporting why it is unavailable.
fn register_capture_hotkey(requests: Arc<CaptureRequests>) -> Option<HotkeyHandle> {
    let result = HotkeySpec::parse(DEFAULT_CAPTURE_HOTKEY)
        .and_then(|spec| register_hotkey(spec, move || requests.hotkey()));
    match result {
        Ok(handle) => Some(handle),
        Err(error) => {
            eprintln!("tally: global hotkey {DEFAULT_CAPTURE_HOTKEY} is unavailable: {error}");
            None
        }
    }
}

/// The borderless, always-on-top, focused panel that capture opens over the
/// current app.
///
/// `WindowKind::PopUp` is GPUI 0.2.2's closest option to a borderless panel:
/// it uses `NSPanel` at pop-up level and joins all spaces. `titlebar: None`
/// hides the title bar; the window is not movable or resizable so only the
/// field is visible. The app itself is activated after showing (not by the
/// panel) so input methods can compose; see [`show_overlay`].
fn capture_window_options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(CAPTURE_WIDTH), px(CAPTURE_HEIGHT)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

/// Shows the startup failure instead of exiting silently.
///
/// Exits non-zero if even the error window cannot be created.
pub(crate) fn run_startup_error(error: StartupError) {
    Application::new()
        .with_assets(crate::ui::icons::TallyAssets)
        .run(move |cx| {
            install_menu(cx, false);
            let bounds = Bounds::centered(None, size(px(640.0), px(280.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(t("Tally — startup problem").into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let opened = cx.open_window(options, |_, cx| cx.new(|_| StartupErrorView { error }));
            if let Err(open_error) = opened {
                eprintln!("tally: could not open the error window: {open_error}");
                std::process::exit(1);
            }
            cx.activate(true);
        });
}

/// A minimal window that reports why Tally could not start.
struct StartupErrorView {
    error: StartupError,
}

impl Render for StartupErrorView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = ThemeMode::System.resolve(window.appearance());
        let message = self.error.message.clone();
        let recovery = self.error.recovery.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_8()
            .bg(theme.background)
            .font_family(crate::ui::theme::SANS)
            .text_color(theme.text)
            .child(
                div()
                    .font_family(crate::ui::theme::SERIF)
                    .text_size(px(28.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(t("Tally could not start")),
            )
            .child(div().text_lg().child(message))
            .child(div().text_sm().text_color(theme.muted).child(recovery))
    }
}
