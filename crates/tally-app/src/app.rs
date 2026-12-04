//! Startup, application state, and the fatal-error window.
//!
//! All durable state is loaded once, before the window opens. Reads then come
//! from the controller's in-memory index; writes go through the controller and
//! commit synchronously on the UI thread, before success is reported.

use std::cell::RefCell;
use std::fmt;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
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
use jiff::civil::Weekday;
use tally_core::{
    Command, Controller, ControllerSeed, LocalDate, SystemClock, TaskSink, TemplateBlock,
    UNDO_LIMIT, parse_stored_cap, settings_key,
};
use tally_platform::hotkey::{
    DEFAULT_CAPTURE_HOTKEY, HotkeyHandle, HotkeySpec, register as register_hotkey,
};
use tally_platform::{FrontmostApp, MacKeychain};
use tally_store::{StoreError, TaskStore, VaultLock};

use crate::i18n::{localized_error, t, tf};
use crate::startup::{StartupTrace, WindowSetupPhases, record_prewarm};
use crate::ui::{CaptureEvent, CaptureOverlayView, TaskListView, ThemeMode};
use crate::view_model::{
    CalendarAction, CalendarKey, CalendarViewModel, DayViewModel, FocusAction, FocusKey,
    FocusViewModel, ManagementViewModel, OverviewKey, OverviewViewModel, TaskListViewModel,
    TriageViewModel, WaitingAction, WaitingKey, WaitingViewModel,
};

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
    pub(crate) diagnostic: String,
}

impl StartupError {
    fn new(message: impl Into<String>, recovery: impl Into<String>) -> Self {
        let message = message.into();
        let recovery = recovery.into();
        Self {
            diagnostic: format!("{message}\n{recovery}"),
            message,
            recovery,
        }
    }

    fn from_store(error: &StoreError) -> Self {
        Self::from_store_in(crate::i18n::lang(), error)
    }

    fn from_store_in(language: crate::i18n::Lang, error: &StoreError) -> Self {
        let mut result = Self::format_store_in(language, error);
        result.diagnostic = Self::format_store_in(crate::i18n::Lang::En, error).diagnostic;
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one flat arm per StoreError variant keeps the match exhaustive and easy to audit"
    )]
    fn format_store_in(language: crate::i18n::Lang, error: &StoreError) -> Self {
        match error {
            StoreError::AlreadyRunning => Self::new(
                crate::i18n::t_in(language, "Tally is already running for this database."),
                crate::i18n::t_in(
                    language,
                    "Switch to the running copy of Tally, or quit it with Command-Q before launching another copy. Do not delete the vault lock file.",
                ),
            ),
            StoreError::KeyMissing => Self::new(
                crate::i18n::t_in(
                    language,
                    "The task database exists, but its key is missing from your keychain.",
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the db-key keychain item (service dev.tally) from a backup. If you restored tally.db from a backup, restore its keychain item too. Tally will not create a new database over existing data.",
                ),
            ),
            StoreError::DanglingKey => Self::new(
                crate::i18n::t_in(
                    language,
                    "A database key exists, but the database file is missing.",
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the matching encrypted database from a backup. If you are certain the first launch was interrupted and no tasks were ever saved, quit Tally and remove the orphaned db-key item (service dev.tally) to retry first setup. Tally will not quietly replace missing data.",
                ),
            ),
            StoreError::BadKey => Self::new(
                crate::i18n::t_in(
                    language,
                    "The database key does not unlock the task database.",
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the matching keychain item from a backup. If you no longer have it, the encrypted data cannot be recovered.",
                ),
            ),
            StoreError::SchemaTooNew { found, supported } => Self::new(
                crate::i18n::tf_in(
                    language,
                    "The database was written by a newer Tally (schema {}; this build supports {}).",
                    &[found, supported],
                ),
                crate::i18n::t_in(
                    language,
                    "Update Tally to a version that understands this database, or restore an older database backup. Do not let an older build write to it.",
                ),
            ),
            StoreError::NotAVault => Self::new(
                crate::i18n::tf_in(
                    language,
                    "Tally found a file that is not a Tally vault: {}.",
                    &[error],
                ),
                crate::i18n::t_in(
                    language,
                    "Move the file aside and relaunch Tally to create a new vault.",
                ),
            ),
            StoreError::SchemaTooOld { .. } => Self::new(
                crate::i18n::tf_in(language, "Tally could not open its database: {}.", &[error]),
                crate::i18n::t_in(language, "Relaunch Tally to finish updating the database."),
            ),
            StoreError::NotEncrypted => Self::new(
                crate::i18n::t_in(language, "This copy of Tally cannot encrypt its database."),
                crate::i18n::t_in(
                    language,
                    "Install a Tally build that links SQLCipher. Tally refuses to store tasks in plaintext.",
                ),
            ),
            StoreError::PlaintextDatabase => Self::new(
                crate::i18n::t_in(
                    language,
                    "Tally found a plaintext SQLite database where its encrypted vault belongs.",
                ),
                crate::i18n::t_in(
                    language,
                    "Move the plaintext file aside and restore the encrypted vault and its matching key from a backup, or relaunch Tally to create a new vault.",
                ),
            ),
            StoreError::NoBackupSource
            | StoreError::BackupTargetIsLive
            | StoreError::BackupInvalidTarget
            | StoreError::BackupBusy
            | StoreError::BackupUnhealthy { .. } => Self::backup_error(language, error),
            StoreError::Corrupt { column } => Self::new(
                crate::i18n::tf_in(
                    language,
                    "A task row contains a value this version cannot read ({}).",
                    &[column],
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the database from a backup. If the problem persists, report it with the column name above.",
                ),
            ),
            StoreError::Keychain(_) => Self::new(
                crate::i18n::tf_in(
                    language,
                    "Tally could not read its database key from the keychain: {}",
                    &[error],
                ),
                crate::i18n::t_in(
                    language,
                    "Unlock your login keychain, allow Tally to use the db-key item (service dev.tally), and relaunch Tally.",
                ),
            ),
            StoreError::Io(_) | StoreError::Sqlite(_) => Self::new(
                crate::i18n::tf_in(language, "Tally could not open its database: {}", &[error]),
                crate::i18n::t_in(
                    language,
                    "Check that ~/Library/Application Support/Tally is readable and writable, then relaunch Tally.",
                ),
            ),
            StoreError::NotFound { .. } => Self::new(
                crate::i18n::tf_in(language, "Tally could not read its database: {}", &[error]),
                crate::i18n::t_in(
                    language,
                    "Restore the database from a backup and relaunch Tally.",
                ),
            ),
            StoreError::DuplicateName { entity } => Self::new(
                match *entity {
                    "folder" => crate::i18n::t_in(
                        language,
                        "Tally could not save the folder: that name is already in use.",
                    )
                    .to_owned(),
                    "person" => crate::i18n::t_in(
                        language,
                        "Tally could not save the person: that name is already in use.",
                    )
                    .to_owned(),
                    "project" => crate::i18n::t_in(
                        language,
                        "Tally could not save the project: that name is already in use.",
                    )
                    .to_owned(),
                    "section" => crate::i18n::t_in(
                        language,
                        "Tally could not save the section: that name is already in use.",
                    )
                    .to_owned(),
                    other => {
                        format!("Tally could not save the {other}: that name is already in use.")
                    }
                },
                crate::i18n::t_in(language, "Choose a different name and try again."),
            ),
            StoreError::SectionProjectMismatch => Self::new(
                crate::i18n::tf_in(language, "Tally could not save a task: {}.", &[error]),
                crate::i18n::t_in(
                    language,
                    "Reload Tally and choose a section inside the task's project. If the problem persists, restore the database from a backup.",
                ),
            ),
            StoreError::InvalidBlockTime
            | StoreError::BlockOverlap
            | StoreError::BlockNotEmpty
            | StoreError::BlockOrderRequiresBlock
            | StoreError::BlockOrderConflict => Self::new(
                crate::i18n::tf_in(language, "Tally could not read its day plan: {}.", &[error]),
                crate::i18n::t_in(
                    language,
                    "Reload Tally. If the problem persists, restore the database from a backup.",
                ),
            ),
        }
    }
}

impl StartupError {
    /// Describes a backup refusal truthfully; these are menu-time errors that
    /// only reach the startup window in unusual reopens.
    fn backup_error(language: crate::i18n::Lang, error: &StoreError) -> Self {
        match error {
            StoreError::NoBackupSource => Self::new(
                crate::i18n::t_in(
                    language,
                    "This Tally session opened the vault read-only, so it cannot back it up.",
                ),
                crate::i18n::t_in(
                    language,
                    "Quit and relaunch Tally to open the vault for writing, then try the backup again.",
                ),
            ),
            StoreError::BackupTargetIsLive => Self::new(
                crate::i18n::t_in(
                    language,
                    "A backup was asked to overwrite the live database or one of its files.",
                ),
                crate::i18n::t_in(language, "Choose a different backup folder and try again."),
            ),
            StoreError::BackupInvalidTarget => Self::new(
                crate::i18n::t_in(
                    language,
                    "The backup destination could not be resolved to a regular file.",
                ),
                crate::i18n::t_in(language, "Choose a different backup folder and try again."),
            ),
            StoreError::BackupBusy => Self::new(
                crate::i18n::t_in(language, "The database was busy, so Tally did not copy it."),
                crate::i18n::t_in(
                    language,
                    "Try the backup again once any reader, such as the MCP server, or writer has finished.",
                ),
            ),
            StoreError::BackupUnhealthy { .. } => Self::new(
                crate::i18n::tf_in(
                    language,
                    "Tally refused to back up the vault: {}.",
                    &[error],
                ),
                crate::i18n::t_in(
                    language,
                    "Restore the database from an earlier backup instead of continuing with a damaged vault.",
                ),
            ),
            other => Self::new(
                crate::i18n::tf_in(language, "Tally could not run a backup: {}.", &[other]),
                crate::i18n::t_in(language, "Try Tally → Back Up Vault again."),
            ),
        }
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Which screen the main window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppMode {
    /// The task list.
    List,
    /// The day plan.
    Day,
    /// The read-only week calendar.
    Calendar,
    /// One project's current focus.
    Focus,
    /// The big-picture project overview.
    Overview,
    /// Tasks delegated to people, grouped by person.
    Waiting,
    /// The one-task-at-a-time triage queue.
    Triage,
}

/// App-owned state, loaded before the event loop and shared by both windows.
#[derive(Debug)]
pub(crate) struct TallyApp {
    pub(crate) controller: Option<Controller<TaskStore>>,
    pub(crate) view_model: TaskListViewModel,
    pub(crate) day: DayViewModel,
    pub(crate) calendar: CalendarViewModel,
    pub(crate) focus: FocusViewModel,
    pub(crate) overview: OverviewViewModel,
    pub(crate) waiting: WaitingViewModel,
    pub(crate) triage: TriageViewModel,
    pub(crate) management: ManagementViewModel,
    pub(crate) mode: AppMode,
    /// Whether to follow the system appearance or pin one scheme.
    pub(crate) theme_mode: ThemeMode,
    /// The local date of the last wake, so a rollover runs exactly once per day.
    pub(crate) last_date: LocalDate,
    /// A template materialisation failure to report when the Day view opens.
    pub(crate) template_notice: Option<String>,
    /// Undo/redo feedback, or the error from a refused undo/redo.
    ///
    /// This is app-wide because the shortcut works from every screen. The
    /// visible screen prefers it to its own stale notice.
    pub(crate) notice: Option<String>,
    /// Shared by the list render and the window setup code on the app thread.
    pub(crate) trace: Rc<RefCell<StartupTrace>>,
}

impl TallyApp {
    /// Opens the encrypted store, seeds the controller, and builds the list.
    ///
    /// `started` is when `main` began; each phase is timed as it runs, and the
    /// view records entry into its first render.
    #[allow(
        clippy::too_many_lines,
        reason = "startup reads the vault in one traceable sequence"
    )]
    pub(crate) fn load(started: Instant) -> Result<Self, StartupError> {
        let mut trace = StartupTrace::new(started);

        let vault_started = Instant::now();
        let path = database_path()?;
        let vault = VaultLock::acquire(&path).map_err(|error| StartupError::from_store(&error))?;
        trace.vault_ms = vault_started.elapsed().as_millis();
        let key_started = Instant::now();
        let key = vault
            .resolve_key(&MacKeychain::tally())
            .map_err(|error| StartupError::from_store(&error))?;
        trace.key_ms = key_started.elapsed().as_millis();

        let open_started = Instant::now();
        let store = vault
            .open(&key)
            .map_err(|error| StartupError::from_store(&error))?;
        trace.open_ms = open_started.elapsed().as_millis();

        // The default day template is stored data: seed it when the vault has
        // none, then load all seven weekdays so a rollover can pick the right
        // day without inventing one in the Day view.
        let templates = store
            .day_templates()
            .map_err(|error| StartupError::from_store(&error))?;
        // The journal is part of startup state: undo and redo work across
        // restarts, and a new command still clears the store's redo side.
        let undo_entries = store
            .undo_entries(UNDO_LIMIT)
            .map_err(|error| StartupError::from_store(&error))?;

        let index_started = Instant::now();
        let tasks = store
            .all()
            .map_err(|error| StartupError::from_store(&error))?;
        let projects = store
            .all_projects()
            .map_err(|error| StartupError::from_store(&error))?;
        let sections = store
            .all_sections()
            .map_err(|error| StartupError::from_store(&error))?;
        let persons = store
            .all_persons()
            .map_err(|error| StartupError::from_store(&error))?;
        let blocks = store
            .all_blocks()
            .map_err(|error| StartupError::from_store(&error))?;
        let held = store
            .held_items()
            .map_err(|error| StartupError::from_store(&error))?;
        // A stored value this build cannot parse is treated as unset rather
        // than blocking startup; the default cap keeps the app usable. Keep
        // whether a row existed so undo can remove it again.
        let stored_cap = store
            .get_setting(settings_key())
            .map_err(|error| StartupError::from_store(&error))?;
        let cap_persisted = stored_cap.is_some();
        let cap = parse_stored_cap(stored_cap.as_deref());
        let folders = store
            .all_folders()
            .map_err(|error| StartupError::from_store(&error))?;
        let project_meta = store
            .project_meta()
            .map_err(|error| StartupError::from_store(&error))?;
        let section_icons = store
            .section_icons()
            .map_err(|error| StartupError::from_store(&error))?;
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries,
                templates: templates.clone(),
                tasks,
                projects,
                sections,
                persons,
                blocks,
                held,
                cap,
                cap_persisted,
            },
            store,
            Box::new(SystemClock),
        );
        controller.load_entity_meta(folders, project_meta, section_icons);
        // Index construction ends before the template's fsyncs: those are a
        // separate startup phase, not part of reading tasks.
        trace.index_ms = index_started.elapsed().as_millis();
        // Clear any plan stored for another date before the new day's blocks
        // exist, so yesterday's plan cannot leak into today's proposal.
        let last_date = controller.today();
        if let Err(error) = controller.rollover(last_date) {
            eprintln!("tally: could not clear the previous day's plan: {error}");
        }
        // Materialise today's template before expiry, so an overnight held item
        // can defer into the new morning blocks. A partial failure leaves the
        // blocks already created.
        let template_started = Instant::now();
        let template_notice = materialise_day(&mut controller, &templates)
            .err()
            .map(|error| {
                let (diagnostic, notice) = template_failure_in(crate::i18n::lang(), &error);
                eprintln!("tally: {diagnostic}");
                notice
            });
        trace.template_ms = template_started.elapsed().as_millis();
        // Held items expire even if the first wake tick is delayed or the Day
        // screen is opened immediately after launch.
        expire_held_now(&mut controller);

        let view_model_started = Instant::now();
        let mut view_model = TaskListViewModel::new();
        view_model.refresh(&controller, controller.now());
        trace.view_model_ms = view_model_started.elapsed().as_millis();
        Ok(Self {
            controller: Some(controller),
            view_model,
            day: DayViewModel::new(),
            calendar: CalendarViewModel::new(last_date),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode: AppMode::List,
            theme_mode: load_theme_mode(),
            last_date,
            template_notice,
            notice: None,
            trace: Rc::new(RefCell::new(trace)),
        })
    }

    /// Files one line of capture text, into `project` when the composer sits
    /// inside one and the text names no other.
    pub(crate) fn capture(
        &mut self,
        text: &str,
        project: Option<tally_core::ProjectId>,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), String> {
        // Filing is a new mutation, so any earlier undo feedback is stale.
        self.notice = None;
        let controller = self
            .controller
            .as_mut()
            .ok_or_else(|| t("Tally is quitting").to_owned())?;
        capture_into(
            controller,
            &mut self.view_model,
            &mut self.day,
            &mut self.triage,
            &mut self.waiting,
            self.mode,
            capture_command(text, project),
        )?;
        self.refresh_calendar();
        self.refresh_focus();
        self.refresh_overview();
        cx.notify();
        Ok(())
    }

    pub(crate) fn refresh_rows(&mut self) {
        if let Some(controller) = &self.controller {
            self.view_model.refresh(controller, controller.now());
        }
    }

    /// Returns whether the journal has an entry that can be undone.
    #[must_use]
    pub(crate) fn can_undo(&self) -> bool {
        self.controller.as_ref().is_some_and(Controller::can_undo)
    }

    /// Returns whether the journal has an undone entry that can be redone.
    #[must_use]
    pub(crate) fn can_redo(&self) -> bool {
        self.controller.as_ref().is_some_and(Controller::can_redo)
    }

    /// Returns whether an app-level text editor currently owns the keyboard.
    ///
    /// Search focus is tracked by the list view, so it is added there; this
    /// covers the editors that live in shared app state: the management panel,
    /// the triage picker, and the Focus project picker.
    #[must_use]
    pub(crate) fn app_text_editor_open(&self) -> bool {
        self.management.is_open()
            || self.triage.picker.is_some()
            || self.view_model.delegate_picker.is_some()
            || (self.mode == AppMode::Focus && self.focus.picker.is_some())
    }

    /// Drops undo/redo feedback before a new, unrelated message can be shown.
    pub(crate) fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// Switches the window scheme and remembers the choice.
    pub(crate) fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme_mode = mode;
        save_theme_mode(mode);
    }

    /// Undoes the newest journal entry and refreshes every cached screen.
    ///
    /// A refusal changes no row and rebuilds nothing; the error joins the
    /// entry label as a notice. Returns whether an entry was undone.
    pub(crate) fn undo(&mut self) -> bool {
        // An animating completion is the person's most recent action, so it
        // commits first and becomes the entry undo reverses.
        self.flush_completions();
        let Some(controller) = self.controller.as_mut() else {
            return false;
        };
        match controller.undo() {
            Ok(outcome) => {
                self.notice = Some(crate::i18n::journal_notice("undid: {}", &outcome.label));
                self.refresh_all_screens();
                true
            }
            Err(error) => {
                self.notice = Some(tf("could not undo: {}", &[&localized_error(&error)]));
                false
            }
        }
    }

    /// Redoes the oldest undone journal entry and refreshes every screen.
    ///
    /// Redo is the mirror of [`undo`](Self::undo): refusals change nothing.
    pub(crate) fn redo(&mut self) -> bool {
        self.flush_completions();
        let Some(controller) = self.controller.as_mut() else {
            return false;
        };
        match controller.redo() {
            Ok(outcome) => {
                self.notice = Some(crate::i18n::journal_notice("redid: {}", &outcome.label));
                self.refresh_all_screens();
                true
            }
            Err(error) => {
                self.notice = Some(tf("could not redo: {}", &[&localized_error(&error)]));
                false
            }
        }
    }

    /// Commits one completion whose animation has finished.
    ///
    /// Does nothing when the completion was already committed by
    /// [`flush_completions`](Self::flush_completions). Returns the error
    /// notice when the controller refuses, for example because the task was
    /// dropped while its row animated.
    pub(crate) fn finish_completion(&mut self, id: tally_core::TaskId) -> Option<String> {
        if !self.view_model.take_completing(id) {
            return None;
        }
        let controller = self.controller.as_mut()?;
        let result = controller.dispatch(Command::Complete(id));
        self.refresh_all_screens();
        result.err().map(|error| {
            tf(
                "could not complete the task: {}",
                &[&localized_error(&error)],
            )
        })
    }

    /// Commits every animating completion now, oldest first.
    pub(crate) fn flush_completions(&mut self) {
        let pending = self.view_model.take_all_completing();
        if pending.is_empty() {
            return;
        }
        if let Some(controller) = self.controller.as_mut() {
            for id in pending {
                // A refused completion leaves its task open and visible,
                // which is the honest state; nothing else needs undoing.
                let _ = controller.dispatch(Command::Complete(id));
            }
        }
        self.refresh_all_screens();
    }

    /// Ignores an auto-repeated press or an open text editor, then undoes.
    ///
    /// Management names and triage picker filters own their own text keys;
    /// undo must not fire behind them. The list adds search focus to this gate.
    pub(crate) fn undo_shortcut(&mut self, repeat: bool) -> bool {
        if repeat || self.app_text_editor_open() {
            return false;
        }
        self.undo()
    }

    /// Ignores an auto-repeated press or an open text editor, then redoes.
    pub(crate) fn redo_shortcut(&mut self, repeat: bool) -> bool {
        if repeat || self.app_text_editor_open() {
            return false;
        }
        self.redo()
    }

    /// Writes a timestamped encrypted backup into `directory`.
    ///
    /// The folder is created private to this user. Nothing in memory is
    /// reloaded: the backup is a file copy of the store, so the models stay
    /// exactly as they were. It runs synchronously on the UI thread between
    /// commands; the app is the only writer, so no command can commit between
    /// the store's WAL checkpoint and the copy.
    ///
    /// # Errors
    ///
    /// Returns a message for the notice banner when the folder cannot be
    /// created or the store refuses or fails the copy. The caller adds the
    /// single `could not back up:` prefix.
    pub(crate) fn back_up(&self, directory: &Path) -> Result<PathBuf, String> {
        self.back_up_at(directory, jiff::ZonedDateTime::now().datetime())
    }

    fn back_up_at(&self, directory: &Path, now: jiff::civil::DateTime) -> Result<PathBuf, String> {
        let controller = self
            .controller
            .as_ref()
            .ok_or_else(|| t("Tally is quitting").to_owned())?;
        ensure_private_directory(directory)
            .map_err(|error| tf("could not create {}: {}", &[&directory.display(), &error]))?;
        sweep_stale_backup_temps(directory);
        let destination = next_backup_path(directory, now);
        controller
            .sink()
            .backup_to(&destination)
            .map_err(|error| error.to_string())?;
        Ok(destination)
    }

    /// Rebuilds the list, sidebar, triage queue, Day timeline, calendar, focus,
    /// and overview after undo, redo, or a drag-and-drop refile.
    ///
    /// All of them are refreshed because the shortcut is available from every
    /// screen, and an undo of a plan or held change can affect any of them.
    pub(crate) fn refresh_all_screens(&mut self) {
        let Some(controller) = &self.controller else {
            return;
        };
        self.view_model.refresh(controller, controller.now());
        self.triage.refresh(controller);
        self.day.refresh(controller);
        self.calendar.refresh(controller, controller.today());
        self.focus.refresh(controller, controller.today());
        self.overview.refresh(controller, controller.today());
        self.waiting.refresh(controller, controller.today());
    }

    /// Shows the list, rebuilding its rows.
    pub(crate) fn show_list(&mut self) {
        // Leaving Waiting by any route drops its refusal so the list never
        // inherits a message about a screen it is not showing.
        self.waiting.clear_error();
        self.mode = AppMode::List;
        self.refresh_rows();
    }

    /// Shows the day plan for today, rebuilding its timeline from the controller.
    ///
    /// Opening the day applies the stored weekday template when the date has
    /// no blocks yet. The guard is "empty date", so a day with blocks is never
    /// duplicated and an emptied day gets the template back. Encoding the
    /// date's weekday means a day opened after midnight uses that day's
    /// template. The management modal belongs to the list, so entering the day
    /// closes it instead of leaving an unreachable panel open.
    pub(crate) fn show_day(&mut self) {
        let today = self
            .controller
            .as_ref()
            .map_or(self.last_date, Controller::today);
        self.show_day_at(today);
    }

    /// Opens the Day view at `date`.
    ///
    /// Used by the calendar's Enter key. The view model materialises only that
    /// date's template and pins the view when `date` is not today.
    pub(crate) fn show_day_at(&mut self, date: LocalDate) {
        self.management.close();
        self.view_model.close_delegate_picker();
        let startup_notice = self.template_notice.take();
        let notice = match self.controller.as_mut() {
            Some(controller) => match self.day.open(date, controller) {
                Ok(true) => None,
                Ok(false) => startup_notice,
                Err(error) => Some(error),
            },
            None => startup_notice,
        };
        self.day.notice = notice;
        self.mode = AppMode::Day;
    }

    /// Shows the read-only week calendar, anchored to today's week.
    pub(crate) fn show_calendar(&mut self) {
        self.management.close();
        self.view_model.close_delegate_picker();
        let today = self
            .controller
            .as_ref()
            .map_or(self.last_date, Controller::today);
        self.calendar.follow_today(today);
        self.refresh_calendar();
        self.mode = AppMode::Calendar;
    }

    /// Applies one calendar key, opening Day or leaving for the list as asked.
    pub(crate) fn handle_calendar(&mut self, key: CalendarKey) {
        let today = self
            .controller
            .as_ref()
            .map_or(self.last_date, Controller::today);
        match self.calendar.handle(key, today) {
            CalendarAction::Changed => self.refresh_calendar(),
            // The week's data is unchanged when only the cursor moves.
            CalendarAction::SelectionChanged => {}
            CalendarAction::OpenDay(date) => self.show_day_at(date),
            CalendarAction::Leave => self.show_list(),
        }
    }

    fn refresh_calendar(&mut self) {
        if let Some(controller) = &self.controller {
            self.calendar.refresh(controller, controller.today());
        }
    }

    /// Shows one project's focus view.
    ///
    /// A project selected in the list takes precedence. With no project filter,
    /// the last picker selection is kept so `⌘4` and Escape do not throw it
    /// away; a brand-new Focus view still shows the prompt.
    pub(crate) fn show_focus(&mut self) {
        self.management.close();
        self.view_model.close_delegate_picker();
        let project = match self.view_model.view_filter {
            crate::view_model::ViewFilter::Project(id) => Some(id),
            crate::view_model::ViewFilter::All
            | crate::view_model::ViewFilter::Inbox
            | crate::view_model::ViewFilter::Today
            | crate::view_model::ViewFilter::Waiting => self.focus.project,
        };
        self.show_focus_for(project);
    }

    /// Shows `project`'s focus, or the no-project prompt for [`None`].
    pub(crate) fn show_focus_for(&mut self, project: Option<tally_core::ProjectId>) {
        self.management.close();
        self.view_model.close_delegate_picker();
        self.focus.show(project);
        self.refresh_focus();
        self.mode = AppMode::Focus;
    }

    /// Applies one Focus key and performs the screen change it asked for.
    pub(crate) fn handle_focus(&mut self, key: FocusKey) {
        let today = self
            .controller
            .as_ref()
            .map_or(self.last_date, Controller::today);
        let action = match self.controller.as_mut() {
            Some(controller) => self.focus.handle(key, controller, today),
            None => FocusAction::Changed,
        };
        match action {
            FocusAction::Changed => {}
            FocusAction::OpenDay => self.show_day(),
            FocusAction::Leave => self.show_list(),
        }
    }

    fn refresh_focus(&mut self) {
        if let Some(controller) = &self.controller {
            self.focus.refresh(controller, controller.today());
        }
    }

    /// Shows the big-picture overview, refreshing its counts first.
    pub(crate) fn show_overview(&mut self) {
        self.management.close();
        self.view_model.close_delegate_picker();
        self.refresh_overview();
        self.mode = AppMode::Overview;
    }

    /// Applies one overview key.
    pub(crate) fn handle_overview(&mut self, key: OverviewKey) {
        match key {
            OverviewKey::Next => self.overview.move_selection(1),
            OverviewKey::Prev => self.overview.move_selection(-1),
            OverviewKey::Open => {
                if let Some(project) = self.overview.selected_project() {
                    self.show_focus_for(Some(project));
                }
            }
            OverviewKey::Escape => self.show_list(),
        }
    }

    fn refresh_overview(&mut self) {
        if let Some(controller) = &self.controller {
            self.overview.refresh(controller, controller.today());
        }
    }

    /// Shows waiting work grouped by person, refreshing its cache first.
    pub(crate) fn show_waiting(&mut self) {
        self.management.close();
        self.view_model.close_delegate_picker();
        // A fresh entry never reuses a refusal from an earlier visit.
        self.waiting.clear_error();
        // R16: the sidebar/list cache may lag a triage delegation that has just
        // happened, so rebuild it before the screen shows its counts.
        self.refresh_rows();
        self.refresh_waiting();
        self.mode = AppMode::Waiting;
    }

    /// Applies one Waiting key: select, resume, push the chase, or leave.
    ///
    /// Resume and push go through the controller; a refusal leaves the rows
    /// untouched and its message becomes the screen's notice.
    pub(crate) fn handle_waiting(&mut self, key: WaitingKey) {
        if key == WaitingKey::Escape {
            self.show_list();
            return;
        }
        let today = self
            .controller
            .as_ref()
            .map_or(self.last_date, Controller::today);
        let action = match self.controller.as_mut() {
            Some(controller) => self.waiting.handle(key, controller, today),
            None => WaitingAction::Changed,
        };
        if action == WaitingAction::Leave {
            self.show_list();
            return;
        }
        // R16: a successful resume or push changes the Waiting counts and the
        // due badge, so rebuild the list/sidebar cache with the screen.
        if matches!(key, WaitingKey::Resume | WaitingKey::Push) && self.waiting.error().is_none() {
            self.refresh_rows();
        }
    }

    /// Rebuilds the Waiting rows for the current controller date.
    pub(crate) fn refresh_waiting(&mut self) {
        if let Some(controller) = &self.controller {
            self.waiting.refresh(controller, controller.today());
        }
    }

    /// Switches between the keyboard triage screen and the previous list.
    ///
    /// Entering triage starts from a fresh inbox queue; leaving it rebuilds
    /// the list so accepted, dropped, and snoozed tasks are reflected there.
    pub(crate) fn toggle_triage(&mut self) {
        if self.mode == AppMode::Triage {
            self.leave_triage();
            return;
        }
        // Triage does not render the management modal; close it so a hidden
        // panel cannot swallow keys or keep a stale draft.
        self.management.close();
        self.view_model.close_delegate_picker();
        let Some(controller) = &self.controller else {
            return;
        };
        self.triage.refresh(controller);
        self.mode = AppMode::Triage;
    }

    /// Returns to the task list, closing any picker and rebuilding rows.
    pub(crate) fn leave_triage(&mut self) {
        if self.mode != AppMode::Triage {
            return;
        }
        self.mode = AppMode::List;
        self.triage.picker = None;
        self.refresh_rows();
    }

    /// Rebuilds the triage queue after a snooze or a time wake.
    pub(crate) fn refresh_triage(&mut self) {
        if self.mode != AppMode::Triage {
            return;
        }
        if let Some(controller) = &self.controller {
            self.triage.refresh(controller);
        }
    }

    pub(crate) fn check_wakes(&mut self, cx: &mut Context<'_, Self>) -> Duration {
        let Some(controller) = self.controller.as_mut() else {
            return Duration::from_secs(1);
        };
        let now = controller.now();
        let today = controller.today();
        let date_changed = self.last_date != today;
        if date_changed {
            self.last_date = today;
            // Undo feedback from yesterday no longer describes anything the
            // person can see; a new day starts without a stale banner.
            self.notice = None;
            // The rollover runs in every mode, not only Day: a plan left from
            // yesterday would otherwise keep the list's proposals stale.
            if let Err(error) = controller.rollover(today) {
                eprintln!("tally: could not clear the previous day's plan: {error}");
            }
            // The new day's template exists before expiry and any screen
            // refresh, whichever screen is open. This is the same
            // journal-suppressed empty-day path the Day view uses; a pinned
            // Day view still does not move to today.
            if let Err(error) = controller.materialise_day(today) {
                self.template_notice = Some(tf(
                    "could not create today's template blocks: {}",
                    &[&localized_error(&error)],
                ));
            }
        }
        // Only a Day view opened on today follows the clock. A view pinned to
        // any other date stays there across any number of midnights.
        let day_stale = self.mode == AppMode::Day && date_changed && self.day.follows_today;
        let template_notice = if day_stale {
            let startup_notice = self.template_notice.take();
            match self.day.open(today, controller) {
                Ok(true) => None,
                Ok(false) => startup_notice,
                Err(error) => Some(error),
            }
        } else {
            None
        };
        // Expiry runs after the new day's template exists, so an overnight
        // held item can defer into the morning blocks.
        let expired = expire_held_now(controller);
        let refreshed = self.view_model.refresh_for_time(controller, now) || date_changed;
        let focus_stale = self.mode == AppMode::Focus && self.focus.needs_refresh(now, today);
        let delay = self.view_model.delay_until_recheck(now);
        if wake_requires_refresh(refreshed, day_stale, expired) || focus_stale {
            if self.mode == AppMode::Triage {
                self.triage.refresh(controller);
            }
            if self.mode == AppMode::Day && !day_stale {
                self.day.refresh(controller);
            }
            if day_stale {
                // `open` ran before the expiry sweep so an overnight held item
                // could defer into the new morning. Rebuild once more now that
                // expiry has changed the plan and the held lane.
                self.day.refresh(controller);
                self.day.notice = template_notice;
            }
            if self.mode == AppMode::Calendar {
                self.calendar.refresh(controller, today);
            }
            if self.mode == AppMode::Focus {
                self.focus.refresh(controller, today);
            }
            if self.mode == AppMode::Overview {
                self.overview.refresh(controller, today);
            }
            // The Waiting cache is rebuilt on every wake that changes data, so
            // entering the screen later never shows a stale chase.
            self.waiting.refresh(controller, today);
            cx.notify();
        }
        delay
    }

    fn close_for_quit(&mut self) -> Option<VaultLock> {
        self.flush_completions();
        let (vault, closed) = self.controller.take()?.into_sink().close();
        if let Err(error) = closed {
            eprintln!("tally: database close reported an error; keep all SQLite sidecars: {error}");
        }
        vault
    }
}

/// Returns the template rows for `weekday`, or an empty slice when the cache
/// has no entry.
fn template_for(templates: &[(Weekday, Vec<TemplateBlock>)], weekday: Weekday) -> &[TemplateBlock] {
    templates
        .iter()
        .find(|(day, _)| *day == weekday)
        .map_or(&[], |(_, rows)| rows.as_slice())
}

/// Applies today's stored template when the date has no blocks.
///
/// Startup uses this before the window opens. The Day view and midnight wake
/// use the controller-owned equivalent through `DayViewModel::open`, so the
/// empty-day rule lives in one place. The guard is "the date is empty", not a
/// once-per-date marker: a day with blocks is left alone, while an emptied day
/// gets the template back the next time this runs. An empty weekend template is
/// still a successful application that creates nothing.
///
/// Returns [`Ok(true)`](Ok) when the empty date was applied (including an empty
/// template), `Ok(false)` when the date already had blocks, and the notice to
/// show when a block write failed partway, leaving earlier blocks in place.
fn materialise_day<S: TaskSink>(
    controller: &mut Controller<S>,
    templates: &[(Weekday, Vec<TemplateBlock>)],
) -> Result<bool, tally_core::DomainError> {
    let today = controller.today();
    if !controller.blocks(today).is_empty() {
        return Ok(false);
    }
    controller
        .materialise_template(today, template_for(templates, today.weekday()))
        .map(|_| true)
}

fn template_failure_in(
    language: crate::i18n::Lang,
    error: &tally_core::DomainError,
) -> (String, String) {
    (
        format!("could not create today's template blocks: {error}"),
        crate::i18n::tf_in(
            language,
            "could not create today's template blocks: {}",
            &[&crate::i18n::localized_error_in(language, error)],
        ),
    )
}

/// Builds the capture command for `text`, filed in `project` when given.
fn capture_command(text: &str, project: Option<tally_core::ProjectId>) -> Command {
    project.map_or_else(
        || Command::Capture(text.to_owned()),
        |project| Command::CaptureIn {
            input: text.to_owned(),
            project,
        },
    )
}

/// Captures through any controller and refreshes every visible screen.
///
/// Extracted from [`TallyApp::capture`] so the triage-visible refresh can be
/// tested with an in-memory sink.
fn capture_into<S: TaskSink>(
    controller: &mut Controller<S>,
    view_model: &mut TaskListViewModel,
    day: &mut DayViewModel,
    triage: &mut TriageViewModel,
    waiting: &mut WaitingViewModel,
    mode: AppMode,
    command: Command,
) -> Result<(), String> {
    controller.dispatch(command).map_err(|error| {
        tf(
            "could not capture the task: {}",
            &[&localized_error(&error)],
        )
    })?;
    view_model.refresh(controller, controller.now());
    waiting.refresh(controller, controller.today());
    match mode {
        AppMode::Day => day.refresh(controller),
        AppMode::Triage => triage.refresh(controller),
        AppMode::List
        | AppMode::Calendar
        | AppMode::Focus
        | AppMode::Overview
        | AppMode::Waiting => {}
    }
    Ok(())
}

/// Returns `~/Library/Application Support/Tally/tally.db`, creating the folder.
fn database_path() -> Result<PathBuf, StartupError> {
    let home = std::env::var_os("HOME").ok_or_else(|| database_home_error(crate::i18n::lang()))?;
    let home = PathBuf::from(home);
    let directory = tally_platform::support_directory(&home);
    std::fs::create_dir_all(&directory)
        .map_err(|error| database_directory_error(crate::i18n::lang(), &directory, &error))?;
    Ok(tally_platform::vault_path(&home))
}

fn database_home_error(language: crate::i18n::Lang) -> StartupError {
    let format = |language| {
        StartupError::new(
            crate::i18n::t_in(language, "Tally could not find your home folder."),
            crate::i18n::t_in(
                language,
                "Set the HOME environment variable and relaunch Tally.",
            ),
        )
    };
    let mut result = format(language);
    result.diagnostic = format(crate::i18n::Lang::En).diagnostic;
    result
}

fn database_directory_error(
    language: crate::i18n::Lang,
    directory: &Path,
    error: &std::io::Error,
) -> StartupError {
    let format = |language| {
        StartupError::new(
            crate::i18n::tf_in(
                language,
                "Tally could not create {}: {}",
                &[&directory.display(), error],
            ),
            crate::i18n::t_in(
                language,
                "Check that your home folder is writable and has room for the database.",
            ),
        )
    };
    let mut result = format(language);
    result.diagnostic = format(crate::i18n::Lang::En).diagnostic;
    result
}

/// Resolves `~/Library/Application Support/Tally/appearance`, Tally's one-word
/// preference for the window scheme.
fn appearance_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(tally_platform::support_directory(Path::new(&home)).join("appearance"))
}

/// Reads the stored appearance, treating anything unreadable as "follow the
/// system". The preference is chrome, not data: a missing file must never keep
/// the app from starting.
fn load_theme_mode() -> ThemeMode {
    appearance_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or(ThemeMode::System, |stored| ThemeMode::parse(&stored))
}

/// Writes the appearance preference. Failure is not fatal: the choice still
/// applies to this session.
fn save_theme_mode(mode: ThemeMode) {
    let Some(path) = appearance_path() else {
        return;
    };
    if let Err(error) = std::fs::write(&path, mode.as_str()) {
        eprintln!("tally: could not save the appearance preference: {error}");
    }
}

/// Resolves `~/Library/Application Support/Tally/Backups`, creating it private.
fn backups_directory() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| t("Tally could not find your home folder").to_owned())?;
    let directory = tally_platform::backup_directory(Path::new(&home));
    ensure_private_directory(&directory)
        .map_err(|error| tf("could not create {}: {}", &[&directory.display(), &error]))?;
    Ok(directory)
}

/// Creates `directory` if needed and makes it readable only by this user.
fn ensure_private_directory(directory: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(directory)?;
    std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700))
}

/// Builds `tally-YYYYMMDD-HHMMSS.db` from local wall-clock time.
fn backup_stem(now: jiff::civil::DateTime) -> String {
    format!(
        "tally-{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        now.month(),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

/// Returns the first free backup path for `now`, adding `-1`, `-2`, and so on
/// when the timestamped name is already taken.
fn next_backup_path(directory: &Path, now: jiff::civil::DateTime) -> PathBuf {
    let stem = backup_stem(now);
    let mut suffix = 0_u32;
    loop {
        let name = if suffix == 0 {
            format!("{stem}.db")
        } else {
            format!("{stem}-{suffix}.db")
        };
        let candidate = directory.join(name);
        if !candidate.exists() {
            return candidate;
        }
        suffix += 1;
    }
}

/// Removes leftover `tally-*.db.tmp` files from an interrupted backup.
///
/// Only Tally's timestamped temp names are swept; unrelated files are left
/// alone and a failure to remove one is ignored.
fn sweep_stale_backup_temps(directory: &Path) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.starts_with("tally-") && name.ends_with(".db.tmp") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The one notice both backup outcomes post.
fn backup_notice(result: Result<PathBuf, String>) -> String {
    match result {
        Ok(path) => tf("backed up to {}", &[&path.display()]),
        Err(error) => tf("could not back up: {}", &[&error]),
    }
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
    if repeat {
        return;
    }
    let app = cx.global::<ShellState>().app.clone();
    let directory = cx
        .global::<ShellState>()
        .backup_directory
        .clone()
        .map_or_else(backups_directory, Ok);
    app.update(cx, |app, cx| {
        app.notice = Some(backup_notice(directory.and_then(|path| app.back_up(&path))));
        cx.notify();
    });
}

/// Resolves held items whose expiry has passed, returning whether any moved.
///
/// The held lane is swept on startup and on every wake tick, so the panel can
/// never show an item that has already expired. A sink failure is reported but
/// does not stop the app; the item stays in the lane for the next tick.
fn expire_held_now<S: TaskSink>(controller: &mut Controller<S>) -> bool {
    match controller.expire_held(controller.now()) {
        Ok(resolved) => !resolved.is_empty(),
        Err(error) => {
            eprintln!("tally: could not expire the held lane: {error}");
            // Items resolved before the failure still need a repaint.
            !error.resolved.is_empty()
        }
    }
}

/// Whether a wake step has anything to repaint.
///
/// An expiry sweep that resolved nothing is not a reason to rebuild the Day
/// view (or hold its selection) on the next tick.
const fn wake_requires_refresh(refreshed: bool, day_stale: bool, expired: bool) -> bool {
    refreshed || day_stale || expired
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view_model::SidebarKind;
    use gpui::{AnyWindowHandle, TestAppContext, WindowId};
    use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts, ts_within};
    use tally_core::{
        Block, BlockKind, Change, Clock, ControllerSeed, EventKind, Flexibility, HeldId, HeldItem,
        Kind, LocalDate, Person, Priority, Project, ProjectId, ProposedAction, State, Task, TaskId,
        TemplateBlock, Timestamp, WipCap, default_template,
    };

    #[test]
    fn diagnostics_remain_english_while_user_messages_are_portuguese() {
        let error =
            StartupError::from_store_in(crate::i18n::Lang::PtBr, &StoreError::AlreadyRunning);
        assert_eq!(
            error.diagnostic,
            "Tally is already running for this database.\nSwitch to the running copy of Tally, or quit it with Command-Q before launching another copy. Do not delete the vault lock file."
        );
        assert_ne!(error.message, "Tally is already running for this database.");
        assert_ne!(
            error.recovery,
            "Switch to the running copy of Tally, or quit it with Command-Q before launching another copy. Do not delete the vault lock file."
        );
        let error = StartupError::from_store_in(crate::i18n::Lang::PtBr, &StoreError::KeyMissing);
        assert_eq!(
            error.diagnostic,
            "The task database exists, but its key is missing from your keychain.\nRestore the db-key keychain item (service dev.tally) from a backup. If you restored tally.db from a backup, restore its keychain item too. Tally will not create a new database over existing data."
        );
        assert_ne!(
            error.message,
            "The task database exists, but its key is missing from your keychain."
        );
        assert_ne!(
            error.recovery,
            "Restore the db-key keychain item (service dev.tally) from a backup. If you restored tally.db from a backup, restore its keychain item too. Tally will not create a new database over existing data."
        );
        let template_error = tally_core::DomainError::EmptyTitle;
        let (diagnostic, notice) = template_failure_in(crate::i18n::Lang::PtBr, &template_error);
        assert_eq!(
            diagnostic,
            "could not create today's template blocks: a task title is required"
        );
        assert_ne!(notice, diagnostic);
    }

    #[test]
    fn database_path_failures_keep_english_recovery_in_diagnostics() {
        let home = database_home_error(crate::i18n::Lang::PtBr);
        assert_eq!(
            home.diagnostic,
            "Tally could not find your home folder.\nSet the HOME environment variable and relaunch Tally."
        );
        assert_ne!(
            home.recovery,
            "Set the HOME environment variable and relaunch Tally."
        );

        let io = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let directory =
            database_directory_error(crate::i18n::Lang::PtBr, Path::new("/example"), &io);
        assert!(
            directory
                .diagnostic
                .starts_with("Tally could not create /example: ")
        );
        assert!(
            directory.diagnostic.ends_with(
                "\nCheck that your home folder is writable and has room for the database."
            )
        );
        assert_ne!(
            directory.recovery,
            "Check that your home folder is writable and has room for the database."
        );
    }

    /// A clock a test can move while the controller holds a shared handle.
    #[derive(Debug, Clone)]
    struct MovableClock(Arc<std::sync::Mutex<FixedClock>>);

    impl MovableClock {
        fn at(day: LocalDate) -> Self {
            Self(Arc::new(std::sync::Mutex::new(FixedClock::at(day))))
        }

        fn advance(&self, to: Timestamp, day: LocalDate) {
            *self.0.lock().unwrap() = FixedClock { now: to, date: day };
        }
    }

    impl Clock for MovableClock {
        fn now_utc(&self) -> Timestamp {
            self.0.lock().unwrap().now
        }

        fn local_calendar(&self, _instant: Timestamp) -> (LocalDate, jiff::tz::TimeZone) {
            (self.0.lock().unwrap().date, jiff::tz::TimeZone::UTC)
        }
    }

    #[test]
    fn stored_cap_parsing_falls_back_for_missing_malformed_or_out_of_range_values() {
        for stored in [
            None,
            Some("0".to_owned()),
            Some("33".to_owned()),
            Some("abc".to_owned()),
            Some("  ".to_owned()),
        ] {
            assert_eq!(
                parse_stored_cap(stored.as_deref()),
                WipCap::default(),
                "stored value {stored:?} should fall back to the default"
            );
        }
        assert_eq!(parse_stored_cap(Some("12")).get(), 12);
        assert_eq!(parse_stored_cap(Some(" 12 ")).get(), 12);
    }

    #[test]
    fn materialising_today_applies_the_template_and_restores_an_emptied_day() {
        let day = date(2026, 11, 25);
        let templates = vec![(Weekday::Wednesday, default_template(Weekday::Wednesday))];
        let mut controller = controller_with(vec![], FixedClock::at(day));

        assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
        assert_eq!(controller.blocks(day).len(), 4);

        assert_eq!(
            materialise_day(&mut controller, &templates),
            Ok(false),
            "a day with blocks is left alone"
        );
        assert_eq!(
            controller.blocks(day).len(),
            4,
            "reopening a day with blocks must not duplicate them"
        );

        let ids: Vec<_> = controller
            .blocks(day)
            .iter()
            .map(|block| block.id)
            .collect();
        for id in ids {
            controller.dispatch(Command::DeleteBlock(id)).unwrap();
        }
        assert_eq!(
            materialise_day(&mut controller, &templates),
            Ok(true),
            "the template is a default for an empty day, not a one-time marker"
        );
        assert_eq!(controller.blocks(day).len(), 4);

        let saturday = date(2026, 11, 28);
        let templates = vec![(Weekday::Saturday, default_template(Weekday::Saturday))];
        let mut weekend = controller_with(vec![], FixedClock::at(saturday));
        assert_eq!(materialise_day(&mut weekend, &templates), Ok(true));
        assert_eq!(
            weekend.blocks(saturday).len(),
            0,
            "a weekend template is empty"
        );
    }

    #[test]
    fn a_real_store_seeds_and_materialises_the_default_template() {
        let day = date(2026, 11, 25);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let store = TaskStore::open(&path, &[9u8; 32]).unwrap();
        let templates = store.day_templates().unwrap();
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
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

        assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
        assert_eq!(controller.blocks(day).len(), 4);
        let shape: Vec<(u16, u16, BlockKind, Flexibility)> = controller
            .blocks(day)
            .iter()
            .map(|block| {
                (
                    block.start_min,
                    block.end_min,
                    block.kind,
                    block.flexibility,
                )
            })
            .collect();
        assert_eq!(
            shape,
            vec![
                (540, 660, BlockKind::Deep, Flexibility::Committed),
                (660, 720, BlockKind::Reactive, Flexibility::Flexible),
                (780, 900, BlockKind::Deep, Flexibility::Committed),
                (900, 1020, BlockKind::Admin, Flexibility::Flexible),
            ]
        );
        let store = controller.into_sink();
        assert_eq!(store.all_blocks().unwrap().len(), 4);
        assert_eq!(
            store
                .events()
                .unwrap()
                .iter()
                .filter(|event| event.kind == EventKind::BlockCreated)
                .count(),
            4
        );

        let saturday = date(2026, 11, 28);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let store = TaskStore::open(&path, &[9u8; 32]).unwrap();
        let templates = store.day_templates().unwrap();
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(FixedClock::at(saturday)),
        );

        assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
        assert_eq!(controller.blocks(saturday).len(), 0);
        let store = controller.into_sink();
        assert_eq!(store.events().unwrap().len(), 0);
    }

    #[test]
    fn a_focus_wake_refreshes_at_the_next_block_boundary() {
        let day = date(2026, 11, 25);
        let clock = MovableClock::at(day);
        clock.advance(ts_within(day, 10, 59), day);
        let dir = tempfile::tempdir().unwrap();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[6u8; 32]).unwrap();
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
                blocks: vec![
                    Block::new(
                        day,
                        540,
                        660,
                        BlockKind::Deep,
                        Flexibility::Committed,
                        ts(1),
                    )
                    .unwrap(),
                    Block::new(
                        day,
                        780,
                        900,
                        BlockKind::Deep,
                        Flexibility::Committed,
                        ts(1),
                    )
                    .unwrap(),
                ],
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(clock.clone()),
        );
        let mut focus = FocusViewModel::new();
        focus.show(Some(project_id));
        focus.refresh(&controller, day);
        assert_eq!(
            focus.current_block.as_ref().map(|block| block.start_min),
            Some(540)
        );
        let app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::default(),
            focus,
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode: AppMode::Focus,
            theme_mode: ThemeMode::System,
            last_date: day,
            template_notice: None,
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        cx.update(|cx| {
            clock.advance(ts_within(day, 11, 0), day);
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });
        cx.update(|cx| {
            let app = handle.read(cx);
            assert_eq!(
                app.focus
                    .current_block
                    .as_ref()
                    .map(|block| block.start_min),
                Some(780),
                "the one-second tick rebuilt Focus at 11:00"
            );
        });
    }

    #[test]
    fn a_midnight_wake_materialises_the_new_day_once() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let store = TaskStore::open(&path, &[8u8; 32]).unwrap();
        let templates = store.day_templates().unwrap();
        let clock = MovableClock::at(day1);
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: templates.clone(),
                tasks: Vec::new(),
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(clock.clone()),
        );
        assert_eq!(materialise_day(&mut controller, &templates), Ok(true));
        let mut app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::default(),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode: AppMode::Day,
            theme_mode: ThemeMode::System,
            last_date: day1,
            template_notice: None,
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };
        let controller = app.controller.as_mut().unwrap();
        assert_eq!(app.day.open(day1, controller), Ok(false));
        app.notice = Some("undid: accept task".to_owned());

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        cx.update(|cx| {
            clock.advance(ts_within(day2, 0, 1), day2);
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });

        cx.update(|cx| {
            let app = handle.read(cx);
            assert!(app.notice.is_none(), "a date change clears the notice");
            assert_eq!(app.day.date, day2);
            assert_eq!(app.day.timeline.blocks.len(), 4);
            let controller = app.controller.as_ref().unwrap();
            assert_eq!(controller.blocks(day2).len(), 4);
            assert_eq!(controller.blocks(day1).len(), 4);
        });
        cx.update(|cx| {
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });
        cx.update(|cx| {
            assert_eq!(
                handle
                    .read(cx)
                    .controller
                    .as_ref()
                    .unwrap()
                    .blocks(day2)
                    .len(),
                4
            );
        });
    }

    #[test]
    fn a_midnight_wake_materialises_today_from_calendar_and_focus() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        for mode in [AppMode::Calendar, AppMode::Focus] {
            let (app, _dir, clock, project) = midnight_screen_app(mode, day1);
            let before_week = app.overview.week.block_count;
            assert_eq!(before_week, 4);
            assert_eq!(
                app.controller.as_ref().unwrap().blocks(day2).len(),
                0,
                "only yesterday's blocks exist before the wake"
            );

            let cx = TestAppContext::single();
            let handle = cx.update(|cx| cx.new(|_| app));
            cx.update(|cx| {
                clock.advance(ts_within(day2, 0, 1), day2);
                handle.update(cx, |app, cx| {
                    app.check_wakes(cx);
                });
            });

            cx.update(|cx| {
                let app = handle.read(cx);
                assert_eq!(
                    app.controller.as_ref().unwrap().blocks(day2).len(),
                    4,
                    "{mode:?} wake must materialise today's template"
                );
                assert!(app.notice.is_none());
            });

            // Every screen, when reopened, sees today's blocks and counts.
            cx.update(|cx| {
                handle.update(cx, |app, _| app.show_focus_for(Some(project)));
            });
            cx.update(|cx| {
                let app = handle.read(cx);
                assert_eq!(
                    app.focus
                        .current_block
                        .as_ref()
                        .map(|block| block.start_min),
                    Some(540),
                    "{mode:?} wake must give Focus a current block"
                );
            });
            cx.update(|cx| {
                handle.update(cx, |app, _| app.show_calendar());
            });
            cx.update(|cx| {
                let app = handle.read(cx);
                let today = app
                    .calendar
                    .days
                    .iter()
                    .find(|day| day.date == day2)
                    .expect("today is in the calendar week");
                assert_eq!(
                    today.block_count, 4,
                    "{mode:?} calendar counts today's blocks"
                );
            });
            cx.update(|cx| {
                handle.update(cx, |app, _| app.show_overview());
            });
            cx.update(|cx| {
                let app = handle.read(cx);
                assert_eq!(
                    app.overview.week.block_count,
                    before_week + 4,
                    "{mode:?} overview totals include today's blocks"
                );
            });
        }
    }

    #[test]
    fn a_following_day_view_advances_across_two_midnights() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let day3 = date(2026, 11, 27);
        let clock = MovableClock::at(day1);
        let (mut app, _dir) = wake_app(clock.clone(), day1, AppMode::Day);
        assert_eq!(
            app.day.open(day1, app.controller.as_mut().unwrap()),
            Ok(true)
        );
        assert!(app.day.follows_today);

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        for day in [day2, day3] {
            cx.update(|cx| {
                clock.advance(ts_within(day, 0, 1), day);
                handle.update(cx, |app, cx| {
                    app.check_wakes(cx);
                });
            });
            cx.update(|cx| {
                let app = handle.read(cx);
                assert_eq!(app.day.date, day, "a following view advances");
                assert!(app.day.follows_today);
                assert_eq!(
                    app.controller.as_ref().unwrap().blocks(day).len(),
                    4,
                    "the new day's template exists"
                );
            });
        }
    }

    #[test]
    fn a_pinned_day_view_survives_two_midnights() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let day3 = date(2026, 11, 27);
        let pinned = day2;
        let clock = MovableClock::at(day1);
        let (mut app, _dir) = wake_app(clock.clone(), day1, AppMode::Day);
        assert_eq!(
            app.day.open(pinned, app.controller.as_mut().unwrap()),
            Ok(true)
        );
        assert!(!app.day.follows_today);

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        for day in [day2, day3] {
            cx.update(|cx| {
                clock.advance(ts_within(day, 0, 1), day);
                handle.update(cx, |app, cx| {
                    app.check_wakes(cx);
                });
            });
            cx.update(|cx| {
                let app = handle.read(cx);
                assert_eq!(app.day.date, pinned, "a pinned date never follows midnight");
                assert!(!app.day.follows_today);
            });
        }
    }

    #[test]
    fn a_midnight_wake_refreshes_day_after_an_expired_item_defers() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let mut task = Task::new("expired interruption", ts_within(day1, 8, 0)).unwrap();
        task.state = State::Active;
        task.priority = Priority::P1;
        task.kind = Kind::Deep;
        task.estimate_min = Some(30);
        let task_id = task.id;
        let held = HeldItem {
            id: HeldId::new(),
            task_id,
            arrived_at: ts_within(day1, 8, 0),
            expires_at: ts_within(day1, 23, 0),
            proposed_action: ProposedAction::Defer,
            created_at: ts_within(day1, 8, 0),
        };
        let clock = MovableClock::at(day1);
        let (mut app, _dir) =
            wake_app_with(clock.clone(), day1, AppMode::Day, vec![task], vec![held]);
        assert_eq!(
            app.day.open(day1, app.controller.as_mut().unwrap()),
            Ok(true)
        );
        assert_eq!(app.day.held.len(), 1);

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        cx.update(|cx| {
            clock.advance(ts_within(day2, 0, 1), day2);
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });

        cx.update(|cx| {
            let app = handle.read(cx);
            let controller = app.controller.as_ref().unwrap();
            assert_eq!(app.day.date, day2);
            assert!(app.day.follows_today);
            assert_eq!(controller.held().len(), 0, "expiry resolved the held item");
            assert_eq!(
                app.day.held.len(),
                controller.held().len(),
                "the cached held lane matches the controller"
            );
            assert_eq!(app.day.held_count, 0);

            let planned = controller.get(task_id).unwrap();
            let block = planned.block_id.expect("the expired item deferred");
            let day2_blocks = controller.blocks(day2);
            let morning = day2_blocks
                .iter()
                .find(|candidate| candidate.id == block)
                .expect("the deferred task is planned on the new day");
            assert_eq!((morning.start_min, morning.end_min), (540, 660));

            let cached: Vec<_> = app.day.timeline.blocks.iter().map(|row| row.id).collect();
            let expected: Vec<_> = day2_blocks.iter().map(|candidate| candidate.id).collect();
            assert_eq!(
                cached, expected,
                "the cached timeline matches the controller"
            );
            assert!(
                app.day
                    .timeline
                    .blocks
                    .iter()
                    .flat_map(|row| row.items.iter())
                    .any(|item| item.task_id == task_id && !item.proposed),
                "the refreshed timeline shows the deferred task"
            );
        });
    }

    #[test]
    fn calendar_follows_today_across_a_monday_boundary() {
        let sunday = date(2026, 11, 29);
        let monday = date(2026, 11, 30);
        let clock = MovableClock::at(sunday);
        let (mut app, _dir) = wake_app(clock.clone(), sunday, AppMode::Calendar);
        app.show_calendar();
        assert_eq!(app.calendar.week_start, date(2026, 11, 23));
        assert!(app.calendar.following);

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        cx.update(|cx| {
            clock.advance(ts_within(monday, 0, 1), monday);
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });

        cx.update(|cx| {
            let calendar = &handle.read(cx).calendar;
            assert_eq!(calendar.week_start, monday);
            assert_eq!(calendar.days[0].date, monday);
            assert!(calendar.days[0].is_today);
            assert!(calendar.following);
        });
    }

    #[test]
    fn calendar_wake_refreshes_stale_counts() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let clock = MovableClock::at(day1);
        let (mut app, _dir) = wake_app(clock.clone(), day1, AppMode::Calendar);
        app.show_calendar();
        let before = app
            .calendar
            .days
            .iter()
            .find(|day| day.date == day2)
            .unwrap()
            .block_count;
        assert_eq!(before, 0);

        app.controller
            .as_mut()
            .unwrap()
            .dispatch(Command::CreateBlock {
                date: day2,
                start_min: 540,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            })
            .unwrap();

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        cx.update(|cx| {
            clock.advance(ts_within(day2, 0, 1), day2);
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });

        cx.update(|cx| {
            let calendar = &handle.read(cx).calendar;
            let day = calendar.days.iter().find(|day| day.date == day2).unwrap();
            assert_eq!(day.block_count, 1, "the wake rebuilt the cached counts");
            assert!(day.is_today);
        });
    }

    #[test]
    fn a_list_mode_wake_clears_a_plan_from_the_previous_day() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let mut store = TaskStore::open(&path, &[6u8; 32]).unwrap();
        let clock = MovableClock::at(day1);
        let block = Block::new(
            day1,
            540,
            660,
            BlockKind::Admin,
            Flexibility::Committed,
            ts_within(day1, 8, 0),
        )
        .unwrap();
        let mut task = Task::new("carried", ts_within(day1, 8, 0)).unwrap();
        task.state = State::Active;
        task.activated_at = Some(ts_within(day1, 8, 0));
        task.priority = Priority::P2;
        task.estimate_min = Some(30);
        task.plan(Some(block.id), Some(0), ts_within(day1, 8, 0));
        store.insert_block(&block).unwrap();
        store.insert(&task).unwrap();
        let task_id = task.id;
        let controller = Controller::new(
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
            Box::new(clock.clone()),
        );
        let mut app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::default(),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode: AppMode::List,
            theme_mode: ThemeMode::System,
            last_date: day1,
            template_notice: None,
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };
        app.refresh_rows();

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        cx.update(|cx| {
            clock.advance(ts_within(day2, 0, 1), day2);
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });

        cx.update(|cx| {
            let app = handle.read(cx);
            let controller = app.controller.as_ref().unwrap();
            let cleared = controller.get(task_id).unwrap();
            assert_eq!(cleared.block_id, None, "a List-mode wake rolls over too");
            assert_eq!(cleared.planned_order, None);
            assert_eq!(app.last_date, day2);
        });
        cx.update(|cx| {
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });
        cx.update(|cx| {
            let app = handle.read(cx);
            assert_eq!(
                app.controller
                    .as_ref()
                    .unwrap()
                    .get(task_id)
                    .unwrap()
                    .block_id,
                None,
                "the cleared plan is not restored by a later tick"
            );
        });
    }

    #[test]
    fn only_a_successful_materialisation_clears_a_stale_startup_notice() {
        let day = date(2026, 11, 25);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let store = TaskStore::open(&path, &[7u8; 32]).unwrap();
        let templates = store.day_templates().unwrap();
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks: Vec::new(),
                projects: Vec::new(),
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
        let mut app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::default(),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode: AppMode::List,
            theme_mode: ThemeMode::System,
            last_date: day,
            template_notice: Some("startup template failed".to_owned()),
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };
        app.show_day();
        assert!(app.day.notice.is_none());
        assert!(app.template_notice.is_none());
        assert_eq!(app.day.timeline.blocks.len(), 4);

        // An occupied day is not a materialisation: the startup notice is
        // still shown, then removed.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tally.db");
        let store = TaskStore::open(&path, &[7u8; 32]).unwrap();
        let templates = store.day_templates().unwrap();
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks: Vec::new(),
                projects: Vec::new(),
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
        controller
            .dispatch(Command::CreateBlock {
                date: day,
                start_min: 540,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            })
            .unwrap();
        let mut app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::default(),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode: AppMode::List,
            theme_mode: ThemeMode::System,
            last_date: day,
            template_notice: Some("startup template failed".to_owned()),
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };
        app.show_day();
        assert_eq!(app.day.notice.as_deref(), Some("startup template failed"));
        assert!(app.template_notice.is_none());
    }

    #[test]
    fn a_partial_template_failure_reports_a_notice_and_keeps_the_created_block() {
        let day = date(2026, 11, 25);
        let templates = vec![(
            Weekday::Wednesday,
            vec![
                TemplateBlock {
                    start_min: 540,
                    end_min: 660,
                    kind: BlockKind::Deep,
                    flexibility: Flexibility::Committed,
                    position: 0,
                },
                TemplateBlock {
                    start_min: 600,
                    end_min: 660,
                    kind: BlockKind::Admin,
                    flexibility: Flexibility::Flexible,
                    position: 1,
                },
            ],
        )];
        let mut controller = controller_with(vec![], FixedClock::at(day));

        let notice = materialise_day(&mut controller, &templates).unwrap_err();

        assert_eq!(controller.blocks(day).len(), 1);
        assert_eq!(notice, tally_core::DomainError::BlocksOverlap);
    }

    #[test]
    fn the_wake_tick_expires_held_items_whose_deadline_passed() {
        let day = date(2026, 11, 25);
        let mut task = Task::new("urgent interruption", ts(10)).unwrap();
        task.state = State::Active;
        task.priority = Priority::P1;
        let task_id = task.id;
        let expired = HeldItem {
            id: HeldId::new(),
            task_id,
            arrived_at: ts(10),
            expires_at: ts_within(day, 8, 0),
            proposed_action: ProposedAction::Defer,
            created_at: ts(10),
        };
        let expired_id = expired.id;
        let sink = MemSink::seeded(vec![task.clone()], Vec::new()).with_held(vec![expired.clone()]);
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: vec![expired],
                cap: WipCap::default(),
                cap_persisted: false,
            },
            sink,
            Box::new(FixedClock::at(day)),
        );
        assert_eq!(controller.held().len(), 1);

        assert!(expire_held_now(&mut controller));

        assert_eq!(controller.held(), Vec::<&HeldItem>::new());
        assert!(controller.get(task_id).is_some());
        assert!(!expire_held_now(&mut controller), "nothing left to expire");
        assert_eq!(
            controller
                .held()
                .iter()
                .filter(|item| item.id == expired_id)
                .count(),
            0
        );
    }

    #[test]
    fn an_expiry_with_nothing_resolved_does_not_refresh_the_day() {
        assert!(
            !wake_requires_refresh(false, false, false),
            "an empty sweep must not rebuild the Day view"
        );
        assert!(wake_requires_refresh(false, false, true));
        assert!(wake_requires_refresh(true, false, false));
        assert!(wake_requires_refresh(false, true, false));
    }

    #[test]
    fn capture_while_triage_is_active_refreshes_an_empty_queue() {
        let mut controller = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let mut view_model = TaskListViewModel::new();
        let mut day = DayViewModel::new();
        let mut triage = TriageViewModel::new();
        let mut waiting = WaitingViewModel::new();
        view_model.refresh(&controller, controller.now());
        triage.refresh(&controller);
        assert_eq!(triage.current, None);
        assert_eq!(triage.remaining, 0);

        capture_into(
            &mut controller,
            &mut view_model,
            &mut day,
            &mut triage,
            &mut waiting,
            AppMode::Triage,
            Command::Capture("new task".into()),
        )
        .unwrap();

        let id = controller
            .inbox_queue()
            .first()
            .map(|task| task.id)
            .unwrap();
        assert_eq!(triage.current, Some(id));
        assert_eq!(triage.remaining, 1);
        assert_eq!(view_model.rows, [id]);
    }

    #[test]
    fn composer_capture_in_a_project_view_files_the_task_there_and_keeps_it_visible() {
        let mut controller = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::ProjectCreated(work) = controller
            .dispatch(Command::CreateProject {
                name: "Work".into(),
            })
            .unwrap()
        else {
            unreachable!()
        };
        let mut view_model = TaskListViewModel::new();
        view_model.view_filter = crate::view_model::ViewFilter::Project(work);
        let mut day = DayViewModel::new();
        let mut triage = TriageViewModel::new();
        let mut waiting = WaitingViewModel::new();

        capture_into(
            &mut controller,
            &mut view_model,
            &mut day,
            &mut triage,
            &mut waiting,
            AppMode::List,
            capture_command("draft roadmap", Some(work)),
        )
        .unwrap();

        let task = (*controller.inbox_queue().first().unwrap()).clone();
        assert_eq!(task.project_id, Some(work));
        assert_eq!(task.state, State::Inbox, "it still waits for triage");
        assert_eq!(view_model.rows, [task.id]);
    }

    #[test]
    fn capture_without_a_project_stays_a_plain_capture() {
        assert_eq!(capture_command("x", None), Command::Capture("x".to_owned()));
    }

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
                controller: None,
                view_model: TaskListViewModel::new(),
                day: DayViewModel::new(),
                calendar: CalendarViewModel::default(),
                focus: FocusViewModel::new(),
                overview: OverviewViewModel::new(),
                waiting: WaitingViewModel::new(),
                triage: TriageViewModel::new(),
                management: ManagementViewModel::new(),
                mode: AppMode::List,
                theme_mode: ThemeMode::System,
                last_date: date(2026, 11, 25),
                template_notice: None,
                notice: None,
                trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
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

    fn stored_controller(dir: &tempfile::TempDir) -> Controller<TaskStore> {
        stored_controller_with(dir, Vec::new())
    }

    fn stored_controller_with(dir: &tempfile::TempDir, tasks: Vec<Task>) -> Controller<TaskStore> {
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[3u8; 32]).unwrap();
        for task in &tasks {
            store.insert(task).unwrap();
        }
        Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(FixedClock::at(date(2026, 11, 25))),
        )
    }

    /// Builds an app over a fresh temporary store and the given movable clock.
    ///
    /// The returned directory keeps the database alive for the test.
    fn wake_app(
        clock: MovableClock,
        today: LocalDate,
        mode: AppMode,
    ) -> (TallyApp, tempfile::TempDir) {
        wake_app_with(clock, today, mode, Vec::new(), Vec::new())
    }

    /// Builds a wake-test app with seeded tasks and held rows.
    fn wake_app_with(
        clock: MovableClock,
        today: LocalDate,
        mode: AppMode,
        tasks: Vec<Task>,
        held: Vec<HeldItem>,
    ) -> (TallyApp, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[5u8; 32]).unwrap();
        for task in &tasks {
            store.insert(task).unwrap();
        }
        for item in &held {
            store.insert_held(item).unwrap();
        }
        let templates = store.day_templates().unwrap();
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks,
                projects: Vec::new(),
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held,
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(clock),
        );
        let app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::new(today),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode,
            theme_mode: ThemeMode::System,
            last_date: today,
            template_notice: None,
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };
        (app, dir)
    }

    #[test]
    fn backup_writes_a_private_timestamped_copy_and_suffixes_collisions() {
        use std::os::unix::fs::PermissionsExt as _;

        const CANARY: &str = "PLAINTEXT-CANARY-APP-4K9Z";
        let day = date(2026, 11, 25);
        let task = Task::new(CANARY, ts(1)).unwrap();
        let (app, dir) = wake_app_with(
            MovableClock::at(day),
            day,
            AppMode::List,
            vec![task.clone()],
            vec![],
        );
        let backups = dir.path().join("Backups");
        let now = day.at(12, 30, 5, 0);

        let first = app.back_up_at(&backups, now).unwrap();
        assert_eq!(
            first.file_name().and_then(|name| name.to_str()),
            Some("tally-20261125-123005.db")
        );
        let mode = std::fs::metadata(&backups).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "the backup folder must be private");
        let bytes = std::fs::read(&first).unwrap();
        assert!(
            !bytes
                .windows(CANARY.len())
                .any(|window| window == CANARY.as_bytes()),
            "the backup must hold no plaintext canary"
        );

        let second = app.back_up_at(&backups, now).unwrap();
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("tally-20261125-123005-1.db"),
            "a collision within the same second must not overwrite"
        );

        let reopened = TaskStore::open(&first, &[5u8; 32]).unwrap();
        assert_eq!(reopened.all().unwrap(), vec![task]);
    }

    #[test]
    fn backup_sweeps_only_its_own_stale_temps() {
        let day = date(2026, 11, 25);
        let (app, dir) = wake_app_with(
            MovableClock::at(day),
            day,
            AppMode::List,
            Vec::new(),
            Vec::new(),
        );
        let backups = dir.path().join("Backups");
        std::fs::create_dir(&backups).unwrap();
        let stale = backups.join("tally-20260101-000000.db.tmp");
        let unrelated = backups.join("notes.txt");
        std::fs::write(&stale, b"stale").unwrap();
        std::fs::write(&unrelated, b"keep").unwrap();

        app.back_up_at(&backups, day.at(12, 0, 0, 0)).unwrap();

        assert!(!stale.exists(), "a stale tally temp must be swept");
        assert!(unrelated.exists(), "unrelated files must be left alone");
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

    /// Builds an app on a screen with only `day`'s blocks materialised.
    fn midnight_screen_app(
        mode: AppMode,
        day: LocalDate,
    ) -> (TallyApp, tempfile::TempDir, MovableClock, ProjectId) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[9u8; 32]).unwrap();
        let templates = store.day_templates().unwrap();
        let project = Project::new("Alpha", ts(1)).unwrap();
        let project_id = project.id;
        let mut task = Task::new("focus task", ts_within(day, 8, 0)).unwrap();
        task.state = State::Active;
        task.project_id = Some(project_id);
        store.insert_project(&project).unwrap();
        store.insert(&task).unwrap();
        let clock = MovableClock::at(day);
        let mut controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks: vec![task],
                projects: vec![project],
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(clock.clone()),
        );
        assert_eq!(controller.materialise_day(day).unwrap().len(), 4);
        let mut app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::new(day),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode,
            theme_mode: ThemeMode::System,
            last_date: day,
            template_notice: None,
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };
        app.focus.show(Some(project_id));
        let controller = app.controller.as_ref().unwrap();
        app.focus.refresh(controller, day);
        app.calendar.refresh(controller, day);
        app.overview.refresh(controller, day);
        (app, dir, clock, project_id)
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
                controller: Some(controller),
                view_model: TaskListViewModel::new(),
                day: DayViewModel::new(),
                calendar: CalendarViewModel::default(),
                focus: FocusViewModel::new(),
                overview: OverviewViewModel::new(),
                waiting: WaitingViewModel::new(),
                triage: TriageViewModel::new(),
                management: ManagementViewModel::new(),
                mode: AppMode::List,
                theme_mode: ThemeMode::System,
                last_date: date(2026, 11, 25),
                template_notice: None,
                notice: None,
                trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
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
    fn named_screens_receive_the_app_undo_notice() {
        let day = date(2026, 11, 25);
        let (mut app, _dir) = wake_app(MovableClock::at(day), day, AppMode::Calendar);
        app.notice = Some("undid: accept plan".to_owned());

        assert_eq!(
            crate::ui::named_screen_notice(&app),
            Some("undid: accept plan"),
            "calendar, focus, and overview share the app-wide banner"
        );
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

    /// Builds a Waiting-mode app with one task delegated to Priya, due today.
    fn waiting_app(
        clock: MovableClock,
        day: LocalDate,
        mode: AppMode,
    ) -> (TallyApp, tempfile::TempDir, TaskId) {
        waiting_app_with_start(clock, day, mode, false)
    }

    /// Like [`waiting_app`], optionally marking the waiting task as started.
    fn waiting_app_with_start(
        clock: MovableClock,
        day: LocalDate,
        mode: AppMode,
        started: bool,
    ) -> (TallyApp, tempfile::TempDir, TaskId) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = TaskStore::open(&dir.path().join("tally.db"), &[7u8; 32]).unwrap();
        let person = Person::new("Priya", None, ts(1)).unwrap();
        store.insert_person(&person).unwrap();
        let delegated_at = day
            .at(12, 0, 0, 0)
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .unwrap()
            .timestamp();
        let mut task = Task::new("reply to Priya", ts_within(day, 8, 0)).unwrap();
        task.state = State::Waiting;
        task.assignee_id = Some(person.id);
        task.delegated_at = Some(delegated_at);
        task.chase_on = Some(day);
        if started {
            task.started_at = Some(ts_within(day, 8, 0));
        }
        let id = task.id;
        store.insert(&task).unwrap();
        let templates = store.day_templates().unwrap();
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates,
                tasks: vec![task],
                projects: Vec::new(),
                sections: Vec::new(),
                persons: vec![person],
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
            },
            store,
            Box::new(clock),
        );
        let mut app = TallyApp {
            controller: Some(controller),
            view_model: TaskListViewModel::new(),
            day: DayViewModel::new(),
            calendar: CalendarViewModel::new(day),
            focus: FocusViewModel::new(),
            overview: OverviewViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            management: ManagementViewModel::new(),
            mode,
            theme_mode: ThemeMode::System,
            last_date: day,
            template_notice: None,
            notice: None,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
        };
        app.refresh_rows();
        app.refresh_waiting();
        (app, dir, id)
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
    fn undo_of_a_resume_restores_the_waiting_row_and_selection() {
        let day = date(2026, 11, 25);
        let (mut app, _dir, id) = waiting_app(MovableClock::at(day), day, AppMode::Waiting);
        assert_eq!(app.waiting.rows.len(), 1);
        assert_eq!(app.waiting.selected, Some(id));
        assert_eq!(waiting_sidebar_count(&app), (1, 1));

        app.handle_waiting(WaitingKey::Resume);
        assert_eq!(app.waiting.rows, [] as [crate::view_model::WaitingRow; 0]);
        assert_eq!(app.waiting.selected, None);
        assert_eq!(
            waiting_sidebar_count(&app),
            (0, 0),
            "R16: the badge follows the resumed row immediately"
        );
        assert!(app.can_undo(), "resume is journaled");

        app.undo();
        assert_eq!(app.waiting.rows.len(), 1, "undo rebuilt the Waiting cache");
        assert_eq!(app.waiting.selected, Some(id));
        assert_eq!(waiting_sidebar_count(&app), (1, 1));
        assert_eq!(
            app.controller.as_ref().unwrap().get(id).unwrap().state,
            State::Waiting
        );
    }

    /// Returns the sidebar Waiting `(total, due)` counts.
    fn waiting_sidebar_count(app: &TallyApp) -> (u32, u32) {
        app.view_model
            .sidebar
            .iter()
            .find(|item| item.kind == SidebarKind::Waiting)
            .map_or((0, 0), |item| (item.count, item.due))
    }

    #[test]
    fn resume_at_the_wip_cap_shows_on_waiting_and_does_not_leak_to_the_list() {
        let day = date(2026, 11, 25);
        let (mut app, _dir, id) =
            waiting_app_with_start(MovableClock::at(day), day, AppMode::Waiting, true);
        {
            let controller = app.controller.as_mut().unwrap();
            controller.dispatch(Command::SetWipCap(1)).unwrap();
            let Change::Captured(blocker) = controller
                .dispatch(Command::Capture("blocker".into()))
                .unwrap()
            else {
                unreachable!()
            };
            controller.dispatch(Command::Start(blocker)).unwrap();
        }
        app.show_waiting();

        app.handle_waiting(WaitingKey::Resume);
        assert_eq!(app.waiting.rows.len(), 1, "the task stays waiting");
        assert_eq!(
            app.controller.as_ref().unwrap().get(id).unwrap().state,
            State::Waiting
        );
        assert!(
            app.waiting.error().is_some(),
            "the refusal is recorded on the model"
        );
        let notice = crate::ui::named_screen_notice(&app).unwrap();
        assert!(
            notice.contains("could not resume the task"),
            "the Waiting screen paints the refusal: {notice}"
        );
        assert!(
            app.notice.is_none(),
            "the refusal is not an app-wide notice"
        );

        app.handle_waiting(WaitingKey::Escape);
        assert_eq!(app.mode, AppMode::List);
        assert!(app.waiting.error().is_none(), "leaving clears the refusal");
        assert!(
            crate::ui::named_screen_notice(&app).is_none(),
            "the list does not inherit the Waiting refusal"
        );
    }

    #[test]
    fn triage_delegation_then_waiting_shows_the_new_count() {
        let day = date(2026, 11, 25);
        let (mut app, _dir, _) = waiting_app(MovableClock::at(day), day, AppMode::List);
        {
            let controller = app.controller.as_mut().unwrap();
            controller
                .dispatch(Command::Capture("delegate me".into()))
                .unwrap();
        }
        app.toggle_triage();
        {
            let controller = app.controller.as_mut().unwrap();
            assert!(app.triage.current.is_some());
            app.triage
                .handle(crate::view_model::TriageKey::Delegate, controller);
            app.triage
                .handle(crate::view_model::TriageKey::Accept, controller);
        }
        assert_eq!(
            waiting_sidebar_count(&app),
            (1, 1),
            "the list cache has not seen the delegation yet"
        );

        app.show_waiting();
        assert_eq!(app.waiting.rows.len(), 2, "the new waiting task appears");
        assert_eq!(
            waiting_sidebar_count(&app),
            (2, 1),
            "entering Waiting rebuilds the list and badge"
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

    #[test]
    fn a_waiting_wake_rebuilds_the_chase_and_days_waiting() {
        let day1 = date(2026, 11, 25);
        let day2 = date(2026, 11, 26);
        let clock = MovableClock::at(day1);
        let (app, _dir, id) = waiting_app(clock.clone(), day1, AppMode::Waiting);
        assert_eq!(app.waiting.rows.len(), 1);
        assert_eq!(app.waiting.rows[0].days_waiting, 0);
        assert!(app.waiting.rows[0].due, "the chase is today");

        let cx = TestAppContext::single();
        let handle = cx.update(|cx| cx.new(|_| app));
        cx.update(|cx| {
            clock.advance(ts_within(day2, 0, 1), day2);
            handle.update(cx, |app, cx| {
                app.check_wakes(cx);
            });
        });

        cx.update(|cx| {
            let waiting = &handle.read(cx).waiting;
            assert_eq!(waiting.rows.len(), 1);
            assert_eq!(waiting.rows[0].task_id, id);
            assert_eq!(waiting.rows[0].days_waiting, 1, "a day passed");
            assert!(waiting.rows[0].due, "yesterday's chase is overdue");
            assert_eq!(waiting.rows[0].chase_on, Some(day1));
        });
    }

    #[test]
    fn capture_refreshes_the_waiting_cache_for_a_delegated_task() {
        let day = date(2026, 11, 25);
        let (mut app, _dir, _) = waiting_app(MovableClock::at(day), day, AppMode::List);
        let mut view_model = TaskListViewModel::new();
        let mut day_view = DayViewModel::new();
        let mut triage = TriageViewModel::new();
        let mut waiting = WaitingViewModel::new();

        capture_into(
            app.controller.as_mut().unwrap(),
            &mut view_model,
            &mut day_view,
            &mut triage,
            &mut waiting,
            AppMode::List,
            Command::Capture("reply now /to:Priya".into()),
        )
        .unwrap();

        assert_eq!(waiting.rows.len(), 2, "the captured task waits on Priya");
        assert!(
            waiting
                .rows
                .iter()
                .any(|row| row.title == "reply now" && row.person == "Priya")
        );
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
    app.update(cx, TallyApp::check_wakes);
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
        while let Ok(delay) = app.update(cx, TallyApp::check_wakes) {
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
