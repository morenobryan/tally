//! Session tests over temporary dev vaults. Nothing here opens the real vault
//! or the Keychain: every session is `open_dev` on a temp dir.

use super::*;
use crate::BridgeError;
use crate::screens::shell::{BridgeAppMode, BridgeNoticeKind};

/// Opens a dev session on a fresh temp dir seeded with `count` tasks
/// (0: an empty vault). Shared by the screen tests.
#[allow(
    clippy::redundant_pub_crate,
    reason = "shared with the screen tests; `unreachable_pub` rejects plain `pub` here"
)]
pub(crate) fn open_seeded(count: u32) -> (tempfile::TempDir, TallySession) {
    let temp = tempfile::tempdir().unwrap();
    let session = TallySession::open_dev(temp.path().display().to_string(), count).unwrap();
    // The app launches on Today; the screen tests drive the full list.
    session
        .run(|state| {
            state.shell.view_model.view_filter = tally_viewmodel::view_model::ViewFilter::All;
            state.shell.view_model.selected = None;
            state.shell.refresh_rows();
        })
        .unwrap();
    (temp, session)
}

fn open_count(session: &TallySession) -> usize {
    session
        .run(|state| {
            // Counts every open task, whatever filter the app launched on.
            state.shell.view_model.view_filter = tally_viewmodel::view_model::ViewFilter::All;
            state.shell.refresh_rows();
            state.shell.view_model.rows.len()
        })
        .unwrap()
}

#[test]
fn a_dev_session_seeds_an_empty_folder_once_and_reopens_it() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().display().to_string();
    let session = TallySession::open_dev(path.clone(), 40).unwrap();
    assert!(session.created_dev_vault());
    assert!(session.dev_vault_path().unwrap().ends_with("tally.db"));
    assert_eq!(open_count(&session), 40);
    assert!(session.startup_trace().starts_with("vault "));
    drop(session);

    let again = TallySession::open_dev(path, 999).unwrap();
    assert!(
        !again.created_dev_vault(),
        "an existing vault is not reseeded"
    );
    assert_eq!(open_count(&again), 40);
}

#[test]
fn an_empty_dev_vault_opens_with_nothing_in_it() {
    let (_temp, session) = open_seeded(0);
    assert_eq!(open_count(&session), 0);
    let snapshot = session.shell_snapshot();
    assert_eq!(snapshot.mode, BridgeAppMode::List);
    assert!(!snapshot.closed);
    assert!(!snapshot.can_undo);
    assert_eq!(snapshot.theme_mode, "system");
    assert_eq!(snapshot.today.len(), 10, "{}", snapshot.today);
    assert_eq!(snapshot.active_sidebar_id.as_deref(), Some("all"));
}

#[test]
fn a_second_session_on_the_same_vault_is_a_startup_error() {
    let (temp, _first) = open_seeded(5);
    let Err(StartupError::Failed {
        message,
        recovery,
        diagnostic,
    }) = TallySession::open_dev(temp.path().display().to_string(), 0)
    else {
        panic!("the vault lock must refuse a second session");
    };
    assert!(message.contains("already running"), "{message}");
    assert_ne!(recovery, "");
    assert!(diagnostic.contains(&message));
}

#[test]
fn the_capture_preview_names_recognised_tokens_and_files_nothing() {
    let (_temp, session) = open_seeded(30);
    let before = session.shell_snapshot().can_undo;
    assert_eq!(
        session.shell_capture_preview("Call Sam !p2 ~tomorrow".to_owned()),
        "P2 · due tomorrow · Inbox"
    );
    assert_eq!(session.shell_capture_preview("Plain words".to_owned()), "");
    assert_eq!(
        session.shell_snapshot().can_undo,
        before,
        "a preview files nothing"
    );
}

#[test]
fn shows_follow_the_notice_rule() {
    let (_temp, session) = open_seeded(30);
    session
        .shell_capture("Call the plumber".to_owned())
        .unwrap();
    assert!(session.shell_undo(false));
    assert!(session.shell_snapshot().notice.is_some());
    // ⌘1 keeps the notice.
    let list = session.shell_show(BridgeAppMode::List);
    assert!(list.notice.is_some());
    // ⌘2 drops it.
    let day = session.shell_show(BridgeAppMode::Day);
    assert_eq!(day.mode, BridgeAppMode::Day);
    assert_eq!(day.notice, None);
    for mode in [
        BridgeAppMode::Focus,
        BridgeAppMode::Waiting,
        BridgeAppMode::List,
    ] {
        assert_eq!(session.shell_show(mode).mode, mode);
    }
    let triage = session.shell_toggle_triage();
    assert_eq!(triage.mode, BridgeAppMode::Triage);
    assert_eq!(
        session.shell_show(BridgeAppMode::Triage).mode,
        BridgeAppMode::Triage,
        "showing triage in triage keeps it"
    );
    assert_eq!(session.shell_leave_triage().mode, BridgeAppMode::List);
    assert_eq!(session.shell_leave_triage().mode, BridgeAppMode::List);
}

#[test]
fn capture_undo_and_redo_round_trip_with_notices() {
    let (_temp, session) = open_seeded(0);
    assert!(!session.shell_undo(false), "nothing to undo yet");
    session.shell_capture("Buy stamps".to_owned()).unwrap();
    assert_eq!(open_count(&session), 1);
    let snapshot = session.shell_snapshot();
    assert!(snapshot.can_undo);
    assert!(!snapshot.can_redo);

    assert!(!session.shell_undo(true), "an auto-repeat is ignored");
    assert!(session.shell_undo(false));
    assert_eq!(open_count(&session), 0);
    let snapshot = session.shell_snapshot();
    assert_eq!(snapshot.notice_kind, BridgeNoticeKind::Info);
    assert!(snapshot.notice.unwrap().starts_with("Undid: "));
    assert!(snapshot.can_redo);

    assert!(session.shell_redo(false));
    assert_eq!(open_count(&session), 1);
    assert!(
        session
            .shell_snapshot()
            .notice
            .unwrap()
            .starts_with("Redid: ")
    );

    let Err(BridgeError::Refused { message }) = session.shell_capture("   ".to_owned()) else {
        panic!("blank capture text must be refused");
    };
    assert!(message == "Add a title, then try again.", "{message}");
}

#[test]
fn wakes_report_a_delay_and_the_theme_is_saved_in_the_dev_folder() {
    let (temp, session) = open_seeded(10);
    let wake = session.shell_check_wakes();
    assert!(wake.delay_ms > 0);
    assert!(
        !session.shell_check_wakes().changed,
        "nothing changes between ticks"
    );

    session.shell_set_theme_mode("dark".to_owned());
    assert_eq!(session.shell_snapshot().theme_mode, "dark");
    assert_eq!(
        std::fs::read_to_string(temp.path().join("appearance")).unwrap(),
        "dark"
    );
    session.shell_set_theme_mode("sepia".to_owned());
    assert_eq!(session.shell_snapshot().theme_mode, "system");
}

#[test]
fn backups_of_a_dev_vault_land_beside_it() {
    let (temp, session) = open_seeded(5);
    assert!(
        !session.shell_back_up_vault(true),
        "an auto-repeat is ignored"
    );
    assert!(session.shell_back_up_vault(false));
    let notice = session.shell_snapshot().notice.unwrap();
    assert!(notice.starts_with("Backed up to "), "{notice}");
    let backups = std::fs::read_dir(temp.path().join("Backups"))
        .unwrap()
        .count();
    assert_eq!(backups, 1);
}

#[test]
fn quitting_closes_the_vault_but_keeps_the_lock_until_the_session_drops() {
    let (temp, session) = open_seeded(5);
    let path = temp.path().display().to_string();
    session.shell_close_for_quit();
    session.shell_close_for_quit();
    let snapshot = session.shell_snapshot();
    assert!(snapshot.closed);
    let Err(BridgeError::Refused { message }) = session.shell_capture("late".to_owned()) else {
        panic!("a closed vault refuses capture");
    };
    assert_eq!(message, "Tally is quitting");
    assert!(
        TallySession::open_dev(path.clone(), 0).is_err(),
        "the lock is held until the session drops"
    );
    drop(session);
    let reopened = TallySession::open_dev(path, 0).unwrap();
    assert_eq!(open_count(&reopened), 5);
}

#[test]
fn a_session_is_send_and_sync() {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<TallySession>();
}

#[test]
fn an_mcp_write_while_the_app_runs_lands_on_the_live_controller() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Counter(AtomicUsize);
    impl crate::app_bridge::VaultObserver for Counter {
        fn vault_changed(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let (temp, session) = open_seeded(0);
    let counter = Arc::new(Counter(AtomicUsize::new(0)));
    session.set_vault_observer(counter.clone());
    let socket = tally_mcp::app_bridge::socket_path(&crate::dev::db_path(temp.path()));
    assert!(socket.exists(), "the bridge listens beside the vault");

    let payload = tally_mcp::app_bridge::forward(
        &socket,
        "create_task",
        &serde_json::json!({"text": "from claude"}),
    )
    .expect("the app answers")
    .expect("the write succeeds");
    let id: tally_core::TaskId = payload["id"].as_str().unwrap().parse().unwrap();
    let title = session
        .run(move |state| {
            state
                .shell
                .controller
                .as_ref()?
                .get(id)
                .map(|task| task.title)
        })
        .flatten();
    assert_eq!(title.as_deref(), Some("from claude"));
    assert_eq!(
        counter.0.load(Ordering::SeqCst),
        1,
        "the window hears about it"
    );
    assert!(
        session.run(|state| state.shell.can_undo()).unwrap(),
        "undoable in Tally"
    );

    let refused = tally_mcp::app_bridge::forward(
        &socket,
        "complete_task",
        &serde_json::json!({"id": "01ARZ3NDEKTSV4RRFFQ69G5FAV"}),
    )
    .unwrap();
    assert!(refused.is_err());
    assert_eq!(
        counter.0.load(Ordering::SeqCst),
        1,
        "a refusal changes nothing"
    );

    session.shell_close_for_quit();
    assert!(!socket.exists(), "quitting stops the bridge");
}

#[test]
fn a_refused_mcp_write_that_still_wrote_tells_the_window() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Counter(AtomicUsize);
    impl crate::app_bridge::VaultObserver for Counter {
        fn vault_changed(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let (temp, session) = open_seeded(0);
    let counter = Arc::new(Counter(AtomicUsize::new(0)));
    session.set_vault_observer(counter.clone());
    let socket = tally_mcp::app_bridge::socket_path(&crate::dev::db_path(temp.path()));
    // A coming day with no blocks yet whose weekday template has some.
    let date = session
        .run(|state| {
            let controller = state.shell.controller.as_ref()?;
            let today = controller.today();
            (1..=14)
                .filter_map(|days| today.checked_add(jiff::Span::new().days(days)).ok())
                .find(|date| {
                    controller.blocks(*date).is_empty()
                        && controller
                            .template(date.weekday())
                            .is_some_and(|template| !template.is_empty())
                })
        })
        .flatten()
        .expect("a weekday with a template");

    // Planning by date opens the day's template blocks first; no block
    // starts at 06:00, so the plan itself is refused.
    let refused = tally_mcp::app_bridge::forward(
        &socket,
        "plan_task",
        &serde_json::json!({
            "id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "date": date.to_string(),
            "start": "06:00",
        }),
    )
    .expect("the app answers");
    assert!(refused.is_err());
    let blocks = session
        .run(move |state| {
            state
                .shell
                .controller
                .as_ref()
                .map(|c| c.blocks(date).len())
        })
        .flatten();
    assert!(blocks.is_some_and(|count| count > 0), "the day was opened");
    assert_eq!(
        counter.0.load(Ordering::SeqCst),
        1,
        "the window hears about the opened day"
    );

    session.shell_close_for_quit();
}
