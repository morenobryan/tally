//! Startup, application state, and the fatal-error window.
//!
//! All durable state is loaded once, before the window opens. Reads then come
//! from the controller's in-memory index; writes go through the controller and
//! commit synchronously on the UI thread (1–2 ms measured).

use std::cell::RefCell;
use std::fmt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use async_channel::Sender;
use gpui::{
    App, Application, AsyncApp, Bounds, Context, Entity, IntoElement, ParentElement, Render,
    Styled, WeakEntity, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use jiff::Timestamp;
use tally_core::{Controller, SystemClock};
use tally_platform::hotkey::{
    DEFAULT_CAPTURE_HOTKEY, HotkeyHandle, HotkeySpec, register as register_hotkey,
};
use tally_platform::{FrontmostApp, MacKeychain};
use tally_store::{StoreError, TaskStore, VaultLock};

use crate::startup::{StartupTrace, WindowSetupPhases};
use crate::ui::{CaptureEvent, CaptureOverlayView, TaskListView};
use crate::view_model::TaskListViewModel;

/// Width of the capture overlay, in points.
const CAPTURE_WIDTH: f32 = 560.0;
/// Height of the capture overlay, in points.
const CAPTURE_HEIGHT: f32 = 112.0;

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
            StoreError::AlreadyRunning => Self::new(
                "Tally is already running for this database.",
                "Switch to the running copy of Tally, or quit it with Command-Q before \
                 launching another copy. Do not delete the vault lock file.",
            ),
            StoreError::KeyMissing => Self::new(
                "The task database exists, but its key is missing from your keychain.",
                "Restore the db-key keychain item (service dev.tally) from a backup. If \
                 you restored tally.db from a backup, restore its keychain item too. \
                 Tally will not create a new database over existing data.",
            ),
            StoreError::DanglingKey => Self::new(
                "A database key exists, but the database file is missing.",
                "Restore the matching encrypted database from a backup. If you are \
                 certain the first launch was interrupted and no tasks were ever saved, \
                 quit Tally and remove the orphaned db-key item (service dev.tally) to \
                 retry first setup. Tally will not quietly replace missing data.",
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
    /// Shared by the list render and the window setup code on the app thread.
    pub(crate) trace: Rc<RefCell<StartupTrace>>,
}

impl TallyApp {
    /// Opens the encrypted store, seeds the controller, and builds the list.
    ///
    /// `started` is when `main` began; each phase is timed as it runs, and the
    /// view records entry into its first render.
    pub(crate) fn load(started: Instant) -> Result<Self, StartupError> {
        let mut trace = StartupTrace::new(started);

        let path = database_path()?;
        let key_started = Instant::now();
        let vault = VaultLock::acquire(&path).map_err(|error| StartupError::from_store(&error))?;
        let key = vault
            .resolve_key(&MacKeychain::tally())
            .map_err(|error| StartupError::from_store(&error))?;
        trace.key_ms = key_started.elapsed().as_millis();

        let open_started = Instant::now();
        let store = vault
            .open(&key)
            .map_err(|error| StartupError::from_store(&error))?;
        trace.open_ms = open_started.elapsed().as_millis();

        let index_started = Instant::now();
        let tasks = store
            .all()
            .map_err(|error| StartupError::from_store(&error))?;
        let controller = Controller::new(tasks, store, Box::new(SystemClock));
        trace.index_ms = index_started.elapsed().as_millis();

        let view_model_started = Instant::now();
        let mut view_model = TaskListViewModel::new();
        view_model.refresh(&controller, Timestamp::now());
        trace.view_model_ms = view_model_started.elapsed().as_millis();
        Ok(Self {
            controller,
            view_model,
            trace: Rc::new(RefCell::new(trace)),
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

/// Opens the task-list window, registers the capture hotkey, and runs the
/// GPUI event loop.
///
/// The loop keeps running after the list window closes: the hidden capture
/// window (and the app itself) outlive it, so "last window" is not a quit
/// condition here.
pub(crate) fn run(app: TallyApp) {
    let trace = Rc::clone(&app.trace);
    let init_started = Instant::now();
    let application = Application::new();
    let gpui_init = init_started.elapsed();
    let run_started = Instant::now();
    application.run(move |cx| {
        let gpui_ready = run_started.elapsed();
        let window_started = Instant::now();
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
        let list_window = window_started.elapsed();
        match opened {
            Ok(window) => match window.update(cx, |_, _, cx| cx.entity()) {
                Ok(list) => {
                    let hotkey_started = Instant::now();
                    install_hotkey(cx, &list);
                    let hotkey_overlay = hotkey_started.elapsed();
                    cx.activate(true);
                    let mut trace = trace.borrow_mut();
                    if trace.finish_setup(WindowSetupPhases {
                        gpui_init,
                        gpui_ready,
                        list_window,
                        hotkey_overlay,
                    }) {
                        trace.record();
                    }
                }
                Err(error) => {
                    eprintln!("tally: could not reach the task list view: {error}");
                    std::process::exit(1);
                }
            },
            Err(error) => {
                eprintln!("tally: could not open the window: {error}");
                std::process::exit(1);
            }
        }
    });
}

/// Registers `Option+Space` and spawns the task that manages the overlay.
///
/// Registration failures (usually another app already owns the combination)
/// are reported and the list stays usable. The hotkey callback runs on a
/// background thread; it only wakes this task through a channel, so all GPUI
/// work stays on the app thread.
///
/// One overlay window is created hidden at startup. A press focuses and
/// orders it front; its close sends [`CaptureEvent::Closed`], which creates
/// the next hidden window. Window creation thus stays off the hotkey path.
fn install_hotkey(cx: &mut App, list: &Entity<TaskListView>) {
    let (sender, receiver) = async_channel::unbounded::<CaptureEvent>();
    let handle = register_capture_hotkey(sender.clone());
    let target = list.downgrade();
    let mut ready = open_overlay(cx, &target, &sender, false);

    cx.spawn(async move |cx| {
        // Keeping the handle in the task keeps the Carbon registration alive.
        let _hotkey = handle;
        let mut visible: Option<WindowHandle<CaptureOverlayView>> = None;
        while let Ok(event) = receiver.recv().await {
            match event {
                CaptureEvent::Hotkey => {
                    if let Some(existing) = visible {
                        if existing
                            .update(cx, |_, window, _| window.activate_window())
                            .is_ok()
                        {
                            if cx.update(|app| app.activate(true)).is_err() {
                                break;
                            }
                            // A second hotkey can arrive while another app is
                            // active. Activating Tally can leave the list window
                            // key, so make the panel key again exactly as the
                            // first-show path does; otherwise typing lands in
                            // the list's search field.
                            if existing
                                .update(cx, |_, window, _| window.activate_window())
                                .is_err()
                            {
                                visible = None;
                            }
                            continue;
                        }
                        visible = None;
                    }

                    let handle = ready
                        .take()
                        .map_or_else(|| open_overlay_async(cx, &target, &sender, true), Some);
                    let Some(handle) = handle else {
                        continue;
                    };

                    // Record the app to return to before Tally takes focus.
                    let previous = FrontmostApp::current();
                    // Order the panel front first; this is what the person
                    // sees, and it does not require activating Tally.
                    let prepared = handle.update(cx, |view, window, cx| {
                        view.prepare(window, cx, previous);
                        window.activate_window();
                    });
                    if prepared.is_err() {
                        continue;
                    }
                    // Input methods need an active app, so activate Tally
                    // after the panel is visible.
                    if cx.update(|app| app.activate(true)).is_err() {
                        break;
                    }
                    // Activating may move key status to the main list window.
                    if handle
                        .update(cx, |_, window, _| window.activate_window())
                        .is_err()
                    {
                        visible = None;
                        continue;
                    }
                    visible = Some(handle);
                }
                CaptureEvent::Closed => {
                    visible = None;
                    if ready.is_none() {
                        ready = open_overlay_async(cx, &target, &sender, false);
                    }
                }
            }
        }
    })
    .detach();
}

/// Creates the overlay window on the app thread.
///
/// `visible == false` creates it off screen with neither focus nor an order
/// front; a later `Window::activate_window` shows it.
fn open_overlay(
    cx: &mut App,
    target: &WeakEntity<TaskListView>,
    events: &Sender<CaptureEvent>,
    visible: bool,
) -> Option<WindowHandle<CaptureOverlayView>> {
    let options = capture_window_options(cx, visible);
    let target = target.clone();
    let events = events.clone();
    match cx.open_window(options, move |window, cx| {
        cx.new(|cx| CaptureOverlayView::new(target, events, window, cx))
    }) {
        Ok(handle) => Some(handle),
        Err(error) => {
            eprintln!("tally: could not create the capture overlay: {error}");
            None
        }
    }
}

/// [`open_overlay`] for the foreground task that owns the app context.
fn open_overlay_async(
    cx: &AsyncApp,
    target: &WeakEntity<TaskListView>,
    events: &Sender<CaptureEvent>,
    visible: bool,
) -> Option<WindowHandle<CaptureOverlayView>> {
    let Ok(options) = cx.update(|app| capture_window_options(app, visible)) else {
        return None;
    };
    let target = target.clone();
    let events = events.clone();
    match cx.open_window(options, move |window, cx| {
        cx.new(|cx| CaptureOverlayView::new(target, events, window, cx))
    }) {
        Ok(handle) => Some(handle),
        Err(error) => {
            eprintln!("tally: could not create the capture overlay: {error}");
            None
        }
    }
}

/// Parses and registers the default hotkey, reporting why it is unavailable.
fn register_capture_hotkey(sender: Sender<CaptureEvent>) -> Option<HotkeyHandle> {
    let result = HotkeySpec::parse(DEFAULT_CAPTURE_HOTKEY).and_then(|spec| {
        register_hotkey(spec, move || {
            // A full channel means a press is already pending; one is enough.
            let _ = sender.try_send(CaptureEvent::Hotkey);
        })
    });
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
/// panel) so input methods can compose; see [`install_hotkey`].
fn capture_window_options(cx: &App, visible: bool) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(CAPTURE_WIDTH), px(CAPTURE_HEIGHT)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: visible,
        show: visible,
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
