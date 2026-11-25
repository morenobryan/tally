//! Startup, application state, and the fatal-error window.
//!
//! All durable state is loaded once, before the window opens. Reads then come
//! from the controller's in-memory index; writes go through the controller and
//! commit synchronously on the UI thread (1–2 ms measured).

use std::fmt;
use std::path::PathBuf;

use gpui::{
    Application, Bounds, Context, IntoElement, ParentElement, Render, Styled, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, rgb, size,
};
use jiff::Timestamp;
use tally_core::{Controller, SystemClock};
use tally_platform::MacKeychain;
use tally_store::{StoreError, TaskStore, resolve_key};

use crate::ui::TaskListView;
use crate::view_model::TaskListViewModel;

/// A failure that prevents the task list from opening.
#[derive(Debug, Clone)]
pub(crate) struct StartupError {
    /// What went wrong, in one sentence.
    pub(crate) message: String,
    /// What the person can do about it.
    pub(crate) recovery: String,
}

impl StartupError {
    fn new(message: impl Into<String>, recovery: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            recovery: recovery.into(),
        }
    }

    fn from_store(error: &StoreError) -> Self {
        match error {
            StoreError::KeyMissing => Self::new(
                "The task database exists, but its key is missing from your keychain.",
                "Restore the db-key keychain item (service dev.tally) from a backup. If \
                 you restored tally.db from a backup, restore its keychain item too. \
                 Tally will not create a new database over existing data.",
            ),
            StoreError::DanglingKey => Self::new(
                "A database key exists, but the database file is missing.",
                "Restore ~/Library/Application Support/Tally/tally.db from a backup, or \
                 remove the db-key item from your keychain if you intend to start again. \
                 Tally will not quietly replace the missing database.",
            ),
            StoreError::BadKey => Self::new(
                "The database key does not unlock the task database.",
                "Restore the matching keychain item from a backup. If you no longer have \
                 it, the encrypted data cannot be recovered.",
            ),
            StoreError::SchemaTooNew { found, supported } => Self::new(
                format!(
                    "The database was written by a newer Tally (schema {found}; this \
                     build supports {supported})."
                ),
                "Update Tally to a version that understands this database, or restore an \
                 older database backup. Do not let an older build write to it.",
            ),
            StoreError::NotEncrypted => Self::new(
                "This copy of Tally cannot encrypt its database.",
                "Install a Tally build that links SQLCipher. Tally refuses to store tasks \
                 in plaintext.",
            ),
            StoreError::Corrupt { column } => Self::new(
                format!("A task row contains a value this version cannot read ({column})."),
                "Restore the database from a backup. If the problem persists, report it \
                 with the column name above.",
            ),
            StoreError::Keychain(_) => Self::new(
                format!("Tally could not read its database key from the keychain: {error}"),
                "Unlock your login keychain, allow Tally to use the db-key item (service \
                 dev.tally), and relaunch Tally.",
            ),
            StoreError::Io(_) | StoreError::Sqlite(_) => Self::new(
                format!("Tally could not open its database: {error}"),
                "Check that ~/Library/Application Support/Tally is readable and writable, \
                 then relaunch Tally.",
            ),
            StoreError::NotFound { .. } => Self::new(
                format!("Tally could not read its database: {error}"),
                "Restore the database from a backup and relaunch Tally.",
            ),
        }
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Everything the window needs, loaded before the event loop starts.
#[derive(Debug)]
pub(crate) struct TallyApp {
    pub(crate) controller: Controller<TaskStore>,
    pub(crate) view_model: TaskListViewModel,
}

impl TallyApp {
    /// Opens the encrypted store, seeds the controller, and builds the list.
    pub(crate) fn load() -> Result<Self, StartupError> {
        let path = database_path()?;
        let key = resolve_key(&MacKeychain::tally(), path.exists())
            .map_err(|error| StartupError::from_store(&error))?;
        let store =
            TaskStore::open(&path, &key).map_err(|error| StartupError::from_store(&error))?;
        let tasks = store
            .all()
            .map_err(|error| StartupError::from_store(&error))?;
        let controller = Controller::new(tasks, store, Box::new(SystemClock));
        let mut view_model = TaskListViewModel::new();
        view_model.refresh(&controller, Timestamp::now());
        Ok(Self {
            controller,
            view_model,
        })
    }
}

/// Returns `~/Library/Application Support/Tally/tally.db`, creating the folder.
fn database_path() -> Result<PathBuf, StartupError> {
    let home = std::env::var_os("HOME").ok_or_else(|| {
        StartupError::new(
            "Tally could not find your home folder.",
            "Set the HOME environment variable and relaunch Tally.",
        )
    })?;
    let directory = PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("Tally");
    std::fs::create_dir_all(&directory).map_err(|error| {
        StartupError::new(
            format!("Tally could not create {}: {error}", directory.display()),
            "Check that your home folder is writable and has room for the database.",
        )
    })?;
    Ok(directory.join("tally.db"))
}

/// Opens the task-list window and runs until it closes.
pub(crate) fn run(app: TallyApp) {
    Application::new().run(move |cx| {
        let bounds = Bounds::centered(None, size(px(760.0), px(640.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("Tally".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            cx.new(|cx| TaskListView::new(app, window, cx))
        });
        match opened {
            Ok(_) => cx.activate(true),
            Err(error) => {
                eprintln!("tally: could not open the window: {error}");
                std::process::exit(1);
            }
        }
    });
}

/// Shows the startup failure instead of exiting silently.
///
/// Exits non-zero if even the error window cannot be created.
pub(crate) fn run_startup_error(error: StartupError) {
    Application::new().run(move |cx| {
        let bounds = Bounds::centered(None, size(px(640.0), px(280.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("Tally — startup problem".into()),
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
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        let message = self.error.message.clone();
        let recovery = self.error.recovery.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_8()
            .bg(rgb(0x1e_1e_1e))
            .text_color(rgb(0xe6_e6_e6))
            .child(div().text_xl().child("Tally could not start"))
            .child(div().text_lg().child(message))
            .child(div().text_sm().text_color(rgb(0xb4_b4_b4)).child(recovery))
    }
}
