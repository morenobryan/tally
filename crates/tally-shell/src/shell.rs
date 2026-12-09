//! The app-wide state every window shares, and the orchestration around it.
//!
//! All durable state is loaded once, before any window opens. Reads then come
//! from the controller's in-memory index; writes go through the controller and
//! commit synchronously on the calling thread, before success is reported.
//!
//! [`Shell`] owns the controller and every per-screen view model. Each public
//! method is one thing a window can ask for (capture, undo, a mode switch, a
//! wake tick); it updates the models and reports what changed, and the window
//! toolkit decides how to repaint.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::civil::Weekday;
use tally_core::{
    CALENDAR_PREFS_KEY, CalendarPrefs, Command, Controller, ControllerSeed, LocalDate, ProjectId,
    SystemClock, TaskId, TaskSink, TemplateBlock, UNDO_LIMIT, parse_stored_cap, settings_key,
};
use tally_platform::MacKeychain;
use tally_store::{KeyProvider, TaskStore, VaultLock};

use crate::backup::{
    backup_notice, backups_directory, ensure_private_directory, next_backup_path,
    sweep_stale_backup_temps,
};
use crate::error::{
    StartupError, database_directory_error, database_home_error, template_failure_in,
};
use crate::i18n::{localized_error, t, tf};
use crate::startup::StartupTrace;
use crate::theme::{ThemeMode, appearance_path, load_theme_mode, save_theme_mode};
use tally_viewmodel::now_strip::{NowStrip, now_strip, now_strip_boundary};

use crate::view_model::{
    DayViewModel, FocusViewModel, ManagementViewModel, TaskListViewModel, TriageViewModel,
    ViewFilter, WaitingAction, WaitingKey, WaitingViewModel, recurred_notice,
};

#[cfg(test)]
mod recurring_tests;
#[cfg(test)]
mod refresh_tests;
#[cfg(test)]
mod tests;

/// Which screen the main window is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    /// The task list.
    List,
    /// The day plan.
    Day,
    /// One project's current focus.
    Focus,
    /// Tasks delegated to people, grouped by person.
    Waiting,
    /// The one-task-at-a-time triage queue.
    Triage,
}

/// What one wake tick did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WakeOutcome {
    /// When to run the next tick.
    pub delay: Duration,
    /// Whether any cached model was rebuilt, so the window must repaint.
    pub changed: bool,
}

/// App-owned state, loaded before the event loop and shared by every window.
#[derive(Debug)]
pub struct Shell {
    /// The controller, or `None` once the vault has been closed for quit.
    pub controller: Option<Controller<TaskStore>>,
    /// The task list and sidebar.
    pub view_model: TaskListViewModel,
    /// The day plan.
    pub day: DayViewModel,
    /// One project's focus.
    pub focus: FocusViewModel,
    /// Waiting work grouped by person.
    pub waiting: WaitingViewModel,
    /// The triage queue.
    pub triage: TriageViewModel,
    /// The Now strip the List, Focus and Waiting headers show. Cached: it is
    /// rebuilt on a refresh and when the clock reaches
    /// [`now_strip_wake`](Self::now_strip_wake), never per frame.
    pub now_strip: NowStrip,
    /// When the cached strip's text next changes (the next minute or block
    /// edge), or `None` when it has no countdown.
    pub now_strip_wake: Option<Timestamp>,
    /// The projects, folders, sections and people panel.
    pub management: ManagementViewModel,
    /// The screen the main window shows.
    pub mode: AppMode,
    /// Whether to follow the system appearance or pin one scheme.
    pub theme_mode: ThemeMode,
    /// Where [`set_theme_mode`](Self::set_theme_mode) saves the preference;
    /// `None` keeps it in memory only.
    pub appearance_path: Option<PathBuf>,
    /// The local date of the last wake, so a rollover runs exactly once per day.
    pub last_date: LocalDate,
    /// A template materialisation failure to report when the Day view opens.
    pub template_notice: Option<String>,
    /// Undo/redo feedback, the backup result, or the error from a refused
    /// undo/redo.
    ///
    /// This is app-wide because the shortcut works from every screen. The
    /// visible screen prefers it to its own stale notice.
    pub notice: Option<String>,
    /// Whether [`notice`](Self::notice) confirms something that happened or
    /// refuses something. Set with the text, so a screen never has to guess it
    /// from the wording.
    pub notice_kind: NoticeKind,
    /// Shared by the first render and the window setup code on the app thread.
    pub trace: Rc<RefCell<StartupTrace>>,
    /// The calendars on this Mac as the last
    /// [`calendar_settings`](Self::calendar_settings) read listed them, so a
    /// later switch can answer with the whole Settings view.
    pub calendars: Vec<crate::screens::calendar::AvailableCalendar>,
}

/// What an app notice says: a confirmation that dismisses itself, or a refusal
/// that stays until the next key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoticeKind {
    /// "Undid: complete task", "Backed up to …", "Removed from Work; …".
    Info,
    /// A refusal or failure.
    #[default]
    Error,
}

impl Shell {
    /// Builds a shell over `controller` with every screen empty, the list
    /// showing All tasks, the system scheme, and no preference file.
    ///
    /// The launch path replaces the list model with one that opens on Today.
    ///
    /// Nothing is refreshed: call [`refresh_all_screens`](Self::refresh_all_screens)
    /// or a `show_*` method to fill the models.
    pub fn new(controller: Option<Controller<TaskStore>>, last_date: LocalDate) -> Self {
        Self {
            controller,
            view_model: TaskListViewModel::showing(ViewFilter::All),
            day: DayViewModel::new(),
            focus: FocusViewModel::new(),
            waiting: WaitingViewModel::new(),
            triage: TriageViewModel::new(),
            now_strip: NowStrip::default(),
            now_strip_wake: None,
            management: ManagementViewModel::new(),
            mode: AppMode::List,
            theme_mode: ThemeMode::System,
            appearance_path: None,
            last_date,
            template_notice: None,
            notice: None,
            notice_kind: NoticeKind::Error,
            trace: Rc::new(RefCell::new(StartupTrace::new(Instant::now()))),
            calendars: Vec::new(),
        }
    }

    /// Opens the real vault in Application Support with the Keychain key.
    ///
    /// `started` is when `main` began; each phase is timed as it runs, and the
    /// window records entry into its first render.
    ///
    /// # Errors
    ///
    /// Returns the localized [`StartupError`] for the first failing phase.
    pub fn load(started: Instant) -> Result<Self, StartupError> {
        let vault_started = Instant::now();
        let path = database_path()?;
        let vault_prepare = vault_started.elapsed();
        let shell = Self::load_from(&path, &MacKeychain::tally(), appearance_path(), started)?;
        // The folder creation is part of the vault phase.
        shell.trace.borrow_mut().vault += vault_prepare;
        Ok(shell)
    }

    /// Opens the vault at `path` with keys from `keys`, then prepares today.
    ///
    /// The sequence: acquire the process lock, resolve the key (creating one
    /// only for a brand-new vault), open and migrate, load the templates, the
    /// undo journal and the index, roll over yesterday's plan, materialise
    /// today's template, expire held items, and build the list. The folder
    /// holding `path` must exist. `appearance` is the theme preference file.
    ///
    /// # Errors
    ///
    /// Returns the localized [`StartupError`] for the first failing phase.
    #[allow(
        clippy::too_many_lines,
        reason = "startup reads the vault in one traceable sequence"
    )]
    pub fn load_from(
        path: &Path,
        keys: &dyn KeyProvider,
        appearance: Option<PathBuf>,
        started: Instant,
    ) -> Result<Self, StartupError> {
        let mut trace = StartupTrace::new(started);

        let vault_started = Instant::now();
        let vault = VaultLock::acquire(path).map_err(|error| StartupError::from_store(&error))?;
        trace.vault = vault_started.elapsed();
        let key_started = Instant::now();
        let key = vault
            .resolve_key(keys)
            .map_err(|error| StartupError::from_store(&error))?;
        trace.key = key_started.elapsed();

        let open_started = Instant::now();
        let store = vault
            .open(&key)
            .map_err(|error| StartupError::from_store(&error))?;
        trace.open = open_started.elapsed();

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
        let calendar_prefs = CalendarPrefs::parse(
            store
                .get_setting(CALENDAR_PREFS_KEY)
                .map_err(|error| StartupError::from_store(&error))?
                .as_deref(),
        );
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
                calendar_prefs,
            },
            store,
            Box::new(SystemClock),
        );
        controller.load_entity_meta(folders, project_meta, section_icons);
        // Index construction ends before the template's fsyncs: those are a
        // separate startup phase, not part of reading tasks.
        trace.index = index_started.elapsed();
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
        trace.template = template_started.elapsed();
        // An overdue recurring copy is offered today's preferred block once
        // today's blocks exist; materialising them already offered copies due
        // today.
        if let Err(error) = controller.plan_recurring(last_date) {
            eprintln!("tally: could not plan recurring tasks: {error}");
        }
        // A copy that fell due while Tally was closed gets the auto-hold rule
        // it skipped while upcoming; one planned into its block is not held.
        if let Err(error) = controller.hold_due_recurring() {
            eprintln!("tally: could not check due recurring tasks: {error}");
        }
        // Held items expire even if the first wake tick is delayed or the Day
        // screen is opened immediately after launch.
        expire_held_now(&mut controller);

        let view_model_started = Instant::now();
        let mut view_model = TaskListViewModel::new();
        view_model.refresh(&controller, controller.now());
        trace.view_model = view_model_started.elapsed();
        let theme_mode = load_theme_mode(appearance.as_deref());
        trace.finish();
        let mut shell = Self {
            view_model,
            theme_mode,
            appearance_path: appearance,
            template_notice,
            trace: Rc::new(RefCell::new(trace)),
            ..Self::new(Some(controller), last_date)
        };
        shell.refresh_now_strip();
        Ok(shell)
    }

    /// Rebuilds the cached Now strip and the instant it next goes stale.
    ///
    /// One pass over today's blocks and the WIP count: cheap enough for every
    /// refresh, and the only place the strip is computed.
    pub fn refresh_now_strip(&mut self) {
        let Some(controller) = &self.controller else {
            return;
        };
        let (now, today) = (controller.now(), controller.today());
        self.now_strip = now_strip(controller, now, today);
        self.now_strip_wake = now_strip_boundary(controller, now, today);
    }

    /// Today's local date: the controller's, or the last wake's once closed.
    pub fn today(&self) -> LocalDate {
        self.controller
            .as_ref()
            .map_or(self.last_date, Controller::today)
    }

    /// Files one line of capture text, into `project` when the composer sits
    /// inside one and the text names no other.
    ///
    /// Clears the app notice first: filing is a new mutation, so earlier undo
    /// feedback is stale. On success the list, the sidebar and the visible
    /// screen are rebuilt ([`refresh_after_write`](Self::refresh_after_write));
    /// hidden screens catch up when shown.
    ///
    /// # Errors
    ///
    /// Returns the notice to show when the vault is closed or the controller
    /// refuses the capture; nothing is filed then.
    pub fn capture(&mut self, text: &str, project: Option<ProjectId>) -> Result<(), String> {
        self.notice = None;
        let controller = self
            .controller
            .as_mut()
            .ok_or_else(|| t("Tally is quitting").to_owned())?;
        controller
            .dispatch(capture_command(text, project))
            .map_err(|error| localized_error(&error))?;
        self.refresh_after_write();
        Ok(())
    }

    /// The list composer's capture: into the viewed project, or due today on
    /// the Today list (unless the text gives a due date), else to the inbox.
    /// The global capture overlay uses [`Self::capture`] and never dates.
    ///
    /// # Errors
    ///
    /// The localized refusal.
    pub fn capture_from_list(
        &mut self,
        text: &str,
        project: Option<ProjectId>,
    ) -> Result<(), String> {
        if project.is_none() && self.view_model.view_filter == ViewFilter::Today {
            self.notice = None;
            let controller = self
                .controller
                .as_mut()
                .ok_or_else(|| t("Tally is quitting").to_owned())?;
            controller
                .dispatch(Command::CaptureToday(text.to_owned()))
                .map_err(|error| localized_error(&error))?;
            self.refresh_after_write();
            return Ok(());
        }
        self.capture(text, project)
    }

    /// The one-line preview of what `text` would file ("P2 · due Fri · Work"),
    /// from the capture parser; empty when it names nothing, or when the vault
    /// is closed. Files nothing.
    #[must_use]
    pub fn capture_preview(&self, text: &str) -> String {
        self.controller
            .as_ref()
            .map_or_else(String::new, |controller| {
                tally_viewmodel::view_model::capture_preview(controller, text)
            })
    }

    /// The project the list composer files into: the viewed project, if any.
    ///
    /// The global capture overlay ignores this and always files to the inbox.
    pub const fn composer_project(&self) -> Option<ProjectId> {
        match self.view_model.view_filter {
            ViewFilter::Project(project) => Some(project),
            ViewFilter::All | ViewFilter::Inbox | ViewFilter::Today | ViewFilter::Waiting => None,
        }
    }

    /// Captures from the list composer, into the viewed project.
    ///
    /// # Errors
    ///
    /// As [`capture`](Self::capture).
    pub fn capture_from_composer(&mut self, text: &str) -> Result<(), String> {
        self.capture(text, self.composer_project())
    }

    /// Rebuilds the list rows and sidebar.
    pub fn refresh_rows(&mut self) {
        if let Some(controller) = &self.controller {
            self.view_model.refresh(controller, controller.now());
        }
        self.refresh_now_strip();
    }

    /// Rebuilds the list rows after the search text changed. The sidebar,
    /// the counts and the Now strip never depend on the search, so a
    /// keystroke leaves them be
    /// ([`refresh_for_query`](tally_viewmodel::view_model::TaskListViewModel::refresh_for_query)).
    pub fn refresh_query_rows(&mut self) {
        if let Some(controller) = &self.controller {
            self.view_model
                .refresh_for_query(controller, controller.now());
        }
    }

    /// Returns whether the journal has an entry that can be undone.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.controller.as_ref().is_some_and(Controller::can_undo)
    }

    /// Returns whether the journal has an undone entry that can be redone.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.controller.as_ref().is_some_and(Controller::can_redo)
    }

    /// Returns whether an app-level text editor currently owns the keyboard.
    ///
    /// Search, composer and details focus are tracked by the window, which
    /// adds them; this covers the editors that live in shared app state: the
    /// management panel, the triage picker, the list delegate picker, and the
    /// Focus project picker.
    #[must_use]
    pub fn app_text_editor_open(&self) -> bool {
        self.management.is_open()
            || self.triage.picker.is_some()
            || self.view_model.delegate_picker.is_some()
            || (self.mode == AppMode::Focus && self.focus.picker.is_some())
    }

    /// Shows `text` as the app notice, for a message a native modal raises as
    /// it closes (the details modal's "Changes discarded").
    pub fn post_notice(&mut self, text: String) {
        self.set_notice(text, NoticeKind::Info);
    }

    /// Posts `text` as the app notice, with its kind.
    pub fn set_notice(&mut self, text: String, kind: NoticeKind) {
        self.notice = Some(text);
        self.notice_kind = kind;
    }

    /// Drops undo/redo feedback before a new, unrelated message can be shown.
    pub fn clear_notice(&mut self) {
        self.notice = None;
    }

    /// Returns the app-wide banner a named screen paints above its content.
    ///
    /// Focus shares the undo/redo notice with the list, Day, and triage
    /// screens; it is app state, not per-screen state. The
    /// Waiting screen also paints its own refusal from the waiting model.
    pub fn named_screen_notice(&self) -> Option<&str> {
        self.notice.as_deref().or_else(|| {
            if self.mode == AppMode::Waiting {
                self.waiting.error()
            } else {
                None
            }
        })
    }

    /// The kind of [`named_screen_notice`](Self::named_screen_notice): the app
    /// notice's own kind, or an error for Waiting's refusal.
    #[must_use]
    pub const fn named_screen_notice_kind(&self) -> NoticeKind {
        if self.notice.is_some() {
            self.notice_kind
        } else {
            NoticeKind::Error
        }
    }

    /// Switches the window scheme and remembers the choice.
    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme_mode = mode;
        save_theme_mode(self.appearance_path.as_deref(), mode);
    }

    /// Undoes the newest journal entry and refreshes the list, sidebar and
    /// visible screen ([`refresh_after_write`](Self::refresh_after_write)).
    ///
    /// A refusal changes no row and rebuilds nothing; the error joins the
    /// entry label as a notice. Returns whether an entry was undone.
    pub fn undo(&mut self) -> bool {
        // An animating completion is the person's most recent action, so it
        // commits first and becomes the entry undo reverses.
        self.flush_completions();
        let Some(controller) = self.controller.as_mut() else {
            return false;
        };
        match controller.undo() {
            Ok(outcome) => {
                self.set_notice(
                    crate::i18n::journal_notice("Undid: {}", &outcome.label),
                    NoticeKind::Info,
                );
                self.refresh_after_write();
                true
            }
            Err(error) => {
                self.set_notice(
                    tf("Could not undo. {}", &[&localized_error(&error)]),
                    NoticeKind::Error,
                );
                false
            }
        }
    }

    /// Redoes the oldest undone journal entry, refreshing as undo does.
    ///
    /// Redo is the mirror of [`undo`](Self::undo): refusals change nothing.
    pub fn redo(&mut self) -> bool {
        self.flush_completions();
        let Some(controller) = self.controller.as_mut() else {
            return false;
        };
        match controller.redo() {
            Ok(outcome) => {
                self.set_notice(
                    crate::i18n::journal_notice("Redid: {}", &outcome.label),
                    NoticeKind::Info,
                );
                self.refresh_after_write();
                true
            }
            Err(error) => {
                self.set_notice(
                    tf("Could not redo. {}", &[&localized_error(&error)]),
                    NoticeKind::Error,
                );
                false
            }
        }
    }

    /// Starts the completion animation for a visible row without committing.
    ///
    /// The cursor moves on at once. Call
    /// [`finish_completion`](Self::finish_completion) when the animation ends;
    /// undo, redo and quit commit it earlier. Returns `false` for a row that is
    /// not visible or already completing.
    pub fn begin_completion(&mut self, id: TaskId) -> bool {
        self.view_model.begin_complete(id)
    }

    /// Commits one completion whose animation has finished.
    ///
    /// Does nothing when the completion was already committed by
    /// [`flush_completions`](Self::flush_completions). Returns the error
    /// notice when the controller refuses, for example because the task was
    /// dropped while its row animated.
    pub fn finish_completion(&mut self, id: TaskId) -> Option<String> {
        if !self.view_model.take_completing(id) {
            return None;
        }
        let controller = self.controller.as_mut()?;
        let result = controller.dispatch(Command::Complete(id));
        let notice = result
            .as_ref()
            .ok()
            .and_then(|change| recurred_notice(change, controller));
        self.refresh_after_write();
        if let Some(notice) = notice {
            self.set_notice(notice, NoticeKind::Info);
        }
        result.err().map(|error| {
            tf(
                "Could not complete the task. {}",
                &[&localized_error(&error)],
            )
        })
    }

    /// Commits every animating completion now, oldest first.
    pub fn flush_completions(&mut self) {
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
        self.refresh_after_write();
    }

    /// Ignores an auto-repeated press or an open text editor, then undoes.
    ///
    /// Management names and triage picker filters own their own text keys;
    /// undo must not fire behind them. The window adds its own text focus
    /// (search, composer, details) to this gate.
    pub fn undo_shortcut(&mut self, repeat: bool) -> bool {
        if repeat || self.app_text_editor_open() {
            return false;
        }
        self.undo()
    }

    /// Ignores an auto-repeated press or an open text editor, then redoes.
    pub fn redo_shortcut(&mut self, repeat: bool) -> bool {
        if repeat || self.app_text_editor_open() {
            return false;
        }
        self.redo()
    }

    /// Writes a timestamped encrypted backup into `directory`.
    ///
    /// The folder is created private to this user. Nothing in memory is
    /// reloaded: the backup is a file copy of the store, so the models stay
    /// exactly as they were. It runs synchronously between commands; the app
    /// is the only writer, so no command can commit between the store's WAL
    /// checkpoint and the copy.
    ///
    /// # Errors
    ///
    /// Returns a message for the notice banner when the folder cannot be
    /// created or the store refuses or fails the copy. The caller adds the
    /// single `could not back up:` prefix.
    pub fn back_up(&self, directory: &Path) -> Result<PathBuf, String> {
        self.back_up_at(directory, jiff::ZonedDateTime::now().datetime())
    }

    pub(crate) fn back_up_at(
        &self,
        directory: &Path,
        now: jiff::civil::DateTime,
    ) -> Result<PathBuf, String> {
        let controller = self
            .controller
            .as_ref()
            .ok_or_else(|| t("Tally is quitting").to_owned())?;
        ensure_private_directory(directory)
            .map_err(|error| tf("Could not create {}. {}", &[&directory.display(), &error]))?;
        sweep_stale_backup_temps(directory);
        let destination = next_backup_path(directory, now);
        controller
            .sink()
            .backup_to(&destination)
            .map_err(|error| error.to_string())?;
        Ok(destination)
    }

    /// Handles Tally → Back Up Vault: one backup, reported as the app notice.
    ///
    /// An auto-repeated or held key press is ignored, like undo and redo, so
    /// one physical press writes at most one backup. `directory` overrides the
    /// default `Application Support/Tally/Backups` folder. The notice is
    /// `Backed up to <path>` or `could not back up: <reason>`. Returns whether
    /// the notice changed.
    pub fn back_up_vault(&mut self, directory: Option<&Path>, repeat: bool) -> bool {
        if repeat {
            return false;
        }
        let directory = directory.map_or_else(backups_directory, |path| Ok(path.to_owned()));
        let result = directory.and_then(|path| self.back_up(&path));
        let kind = if result.is_ok() {
            NoticeKind::Info
        } else {
            NoticeKind::Error
        };
        self.set_notice(backup_notice(result), kind);
        true
    }

    /// Rebuilds the list, sidebar, triage queue, Day timeline, focus and
    /// Waiting.
    ///
    /// Writes use [`refresh_after_write`](Self::refresh_after_write), which
    /// rebuilds only what is visible; this remains for callers that need
    /// every cache current at once (tests and measurements).
    pub fn refresh_all_screens(&mut self) {
        let Some(controller) = &self.controller else {
            return;
        };
        self.view_model.refresh(controller, controller.now());
        self.triage.refresh(controller);
        self.day.refresh(controller);
        self.focus.refresh(controller, controller.today());
        self.waiting.refresh(controller, controller.today());
        self.refresh_now_strip();
    }

    /// Rebuilds what a write can change on screen right now: the list rows,
    /// the sidebar counts, and the screen the window is showing.
    ///
    /// Completion, drop, undo and redo call this instead of
    /// [`refresh_all_screens`](Self::refresh_all_screens): at 50k tasks most
    /// of a commit went into rebuilding screens nobody could see. A hidden
    /// screen is rebuilt by its `show_*` method (and triage by
    /// [`toggle_triage`](Self::toggle_triage)) before it appears, so every
    /// screen still shows current data the moment it is shown.
    pub fn refresh_after_write(&mut self) {
        let Some(controller) = &self.controller else {
            return;
        };
        // Undo or redo of an archive can leave the list on an archived project.
        if !self
            .view_model
            .clear_filter_if_project_unavailable(controller)
        {
            self.view_model.refresh(controller, controller.now());
        }
        let today = controller.today();
        match self.mode {
            AppMode::List => {}
            AppMode::Day => self.day.refresh(controller),
            AppMode::Focus => self.focus.refresh(controller, today),
            AppMode::Waiting => self.waiting.refresh(controller, today),
            AppMode::Triage => self.triage.refresh(controller),
        }
        self.refresh_now_strip();
    }

    /// Shows the list, rebuilding its rows.
    pub fn show_list(&mut self) {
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
    pub fn show_day(&mut self) {
        self.show_day_at(self.today());
    }

    /// Opens the Day view at `date`.
    ///
    /// Used by the Day week strip's cells and ↵. The view model materialises only that
    /// date's template and pins the view when `date` is not today.
    pub fn show_day_at(&mut self, date: LocalDate) {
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

    /// Shows one project's focus view.
    ///
    /// A project selected in the list takes precedence. With no project filter,
    /// the last picker selection is kept so `⌘3` and Escape do not throw it
    /// away; a brand-new Focus view still shows the prompt.
    pub fn show_focus(&mut self) {
        self.management.close();
        self.view_model.close_delegate_picker();
        let project = match self.view_model.view_filter {
            ViewFilter::Project(id) => Some(id),
            ViewFilter::All | ViewFilter::Inbox | ViewFilter::Today | ViewFilter::Waiting => {
                self.focus.project
            }
        };
        self.show_focus_for(project);
    }

    /// Shows `project`'s focus, or the no-project prompt for [`None`].
    pub fn show_focus_for(&mut self, project: Option<ProjectId>) {
        self.management.close();
        self.view_model.close_delegate_picker();
        self.focus.show(project);
        self.refresh_focus();
        self.mode = AppMode::Focus;
    }

    fn refresh_focus(&mut self) {
        if let Some(controller) = &self.controller {
            self.focus.refresh(controller, controller.today());
        }
    }

    /// Shows waiting work grouped by person, refreshing its cache first.
    pub fn show_waiting(&mut self) {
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
    pub fn handle_waiting(&mut self, key: WaitingKey) {
        if key == WaitingKey::Escape {
            self.show_list();
            return;
        }
        let today = self.today();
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
        if matches!(
            key,
            WaitingKey::Resume | WaitingKey::Push | WaitingKey::PushWeek
        ) && self.waiting.error().is_none()
        {
            self.refresh_rows();
        }
    }

    /// Rebuilds the Waiting rows for the current controller date.
    pub fn refresh_waiting(&mut self) {
        if let Some(controller) = &self.controller {
            self.waiting.refresh(controller, controller.today());
        }
    }

    /// Switches between the keyboard triage screen and the previous list.
    ///
    /// Entering triage starts from a fresh inbox queue; leaving it rebuilds
    /// the list so accepted, dropped, and snoozed tasks are reflected there.
    pub fn toggle_triage(&mut self) {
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
    pub fn leave_triage(&mut self) {
        if self.mode != AppMode::Triage {
            return;
        }
        self.mode = AppMode::List;
        self.triage.picker = None;
        self.refresh_rows();
    }

    /// Rebuilds the triage queue after a snooze or a time wake.
    pub fn refresh_triage(&mut self) {
        if self.mode != AppMode::Triage {
            return;
        }
        if let Some(controller) = &self.controller {
            self.triage.refresh(controller);
        }
    }

    /// Runs one wake tick: midnight rollover, held expiry, snooze wakes and
    /// block boundaries, rebuilding only the models that went stale.
    ///
    /// Call it once at startup, whenever the main window becomes active, and
    /// again after each returned [`WakeOutcome::delay`]. Repaint when
    /// [`WakeOutcome::changed`] is true.
    pub fn check_wakes(&mut self) -> WakeOutcome {
        let Some(controller) = self.controller.as_mut() else {
            return WakeOutcome {
                delay: Duration::from_secs(1),
                changed: false,
            };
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
                    "Could not create today's template blocks. {}",
                    &[&localized_error(&error)],
                ));
            }
            // After the rollover unplans yesterday, an overdue recurring copy
            // is offered today's preferred block again.
            if let Err(error) = controller.plan_recurring(today) {
                eprintln!("tally: could not plan recurring tasks: {error}");
            }
            // A copy that fell due today gets the auto-hold rule it skipped
            // while upcoming, after the offer so a planned copy is not held.
            if let Err(error) = controller.hold_due_recurring() {
                eprintln!("tally: could not check due recurring tasks: {error}");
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
        let changed = wake_requires_refresh(refreshed, day_stale, expired) || focus_stale;
        let strip_stale =
            date_changed || changed || self.now_strip_wake.is_some_and(|wake| now >= wake);
        if changed {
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
            if self.mode == AppMode::Focus {
                self.focus.refresh(controller, today);
            }
            // Hidden, Waiting catches up in `show_waiting`, as after a write.
            if self.mode == AppMode::Waiting {
                self.waiting.refresh(controller, today);
            }
        }
        // The strip's minute count and block edges move with the clock alone, so
        // a wake that crosses its boundary repaints too.
        if strip_stale {
            self.refresh_now_strip();
        }
        let strip_moved = strip_stale && !changed;
        let delay = self
            .now_strip_wake
            .and_then(|wake| Duration::try_from(wake.duration_since(now)).ok())
            .map_or(delay, |until| {
                delay.min(until.max(Duration::from_millis(50)))
            });
        WakeOutcome {
            delay,
            changed: changed || strip_moved,
        }
    }

    /// Commits animating completions, closes the database, and hands back the
    /// process lock so the caller can hold it until the process exits.
    ///
    /// Afterwards the shell has no controller: every command reports
    /// "Tally is quitting". Returns `None` when already closed.
    pub fn close_for_quit(&mut self) -> Option<VaultLock> {
        self.flush_completions();
        let (vault, closed) = self.controller.take()?.into_sink().close();
        if let Err(error) = closed {
            eprintln!("tally: database close reported an error; keep all SQLite sidecars: {error}");
        }
        vault
    }
}

/// Returns `~/Library/Application Support/Tally/tally.db`, creating the folder.
///
/// # Errors
///
/// Returns the localized [`StartupError`] when there is no home folder or the
/// folder cannot be created.
pub fn database_path() -> Result<PathBuf, StartupError> {
    let home = std::env::var_os("HOME").ok_or_else(|| database_home_error(crate::i18n::lang()))?;
    let home = PathBuf::from(home);
    let directory = tally_platform::support_directory(&home);
    std::fs::create_dir_all(&directory)
        .map_err(|error| database_directory_error(crate::i18n::lang(), &directory, &error))?;
    Ok(tally_platform::vault_path(&home))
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
/// template), `Ok(false)` when the date already had blocks, and the error
/// when a block write failed partway, leaving earlier blocks in place.
pub(crate) fn materialise_day<S: TaskSink>(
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

/// Builds the capture command for `text`, filed in `project` when given.
pub(crate) fn capture_command(text: &str, project: Option<ProjectId>) -> Command {
    project.map_or_else(
        || Command::Capture(text.to_owned()),
        |project| Command::CaptureIn {
            input: text.to_owned(),
            project,
        },
    )
}

/// Resolves held items whose expiry has passed, returning whether any moved.
///
/// The held lane is swept on startup and on every wake tick, so the panel can
/// never show an item that has already expired. A sink failure is reported but
/// does not stop the app; the item stays in the lane for the next tick.
pub(crate) fn expire_held_now<S: TaskSink>(controller: &mut Controller<S>) -> bool {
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
pub(crate) const fn wake_requires_refresh(refreshed: bool, day_stale: bool, expired: bool) -> bool {
    refreshed || day_stale || expired
}
