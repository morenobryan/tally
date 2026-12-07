//! App-wide calls: the window's mode, the app notice, undo and redo, backup,
//! the theme, wake ticks, quit, and global capture.
//!
//! Each follows "tally-shell: rules the Swift app must follow" in
//! `docs/superpowers/plans/2026-12-04-swiftui-rewrite-integration-notes.md`.

use std::time::Duration;

use tally_shell::{AppMode, NoticeKind, Shell, ThemeMode};

use tally_viewmodel::now_strip::{NowStrip, NowStripState, RailBlock};
use tally_viewmodel::view_model::{SidebarKind, SidebarSort};

use crate::common::{
    BridgeSidebarItem, PlanningBlockKind, PlanningFlexibility, bridge_sidebar, filter_sidebar_id,
    iso_date, parse_sidebar_id,
};
use crate::error::BridgeError;
use crate::session::{STOPPED, SessionState, TallySession};

/// Which screen the main window shows. Mirrors Swift's `AppMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BridgeAppMode {
    /// The task list.
    List,
    /// The day plan.
    Day,
    /// One project's focus.
    Focus,
    /// Waiting work by person.
    Waiting,
    /// The triage queue.
    Triage,
}

impl From<AppMode> for BridgeAppMode {
    fn from(mode: AppMode) -> Self {
        match mode {
            AppMode::List => Self::List,
            AppMode::Day => Self::Day,
            AppMode::Focus => Self::Focus,
            AppMode::Waiting => Self::Waiting,
            AppMode::Triage => Self::Triage,
        }
    }
}

/// What an app notice says, carried with its text so no screen guesses it from
/// the wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BridgeNoticeKind {
    /// A confirmation: neutral, dismisses itself.
    Info,
    /// A refusal or failure: stays until the next key.
    Error,
}

impl From<NoticeKind> for BridgeNoticeKind {
    fn from(kind: NoticeKind) -> Self {
        match kind {
            NoticeKind::Info => Self::Info,
            NoticeKind::Error => Self::Error,
        }
    }
}

/// How the sidebar orders projects inside each folder. Per session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BridgeSidebarSort {
    /// By name, the order the sidebar always had.
    Manual,
    /// Most overdue first, then most waiting, then name.
    NeedsAttention,
}

impl From<SidebarSort> for BridgeSidebarSort {
    fn from(sort: SidebarSort) -> Self {
        match sort {
            SidebarSort::Manual => Self::Manual,
            SidebarSort::NeedsAttention => Self::NeedsAttention,
        }
    }
}

impl From<BridgeSidebarSort> for SidebarSort {
    fn from(sort: BridgeSidebarSort) -> Self {
        match sort {
            BridgeSidebarSort::Manual => Self::Manual,
            BridgeSidebarSort::NeedsAttention => Self::NeedsAttention,
        }
    }
}

/// Which situation the Now strip describes. Mirrors `NowStripState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BridgeNowStripState {
    /// A block contains now.
    Current,
    /// Before the first block, or in a gap.
    Between,
    /// Every planned block is over.
    DayDone,
    /// No blocks today.
    NoPlan,
}

impl From<NowStripState> for BridgeNowStripState {
    fn from(state: NowStripState) -> Self {
        match state {
            NowStripState::Current => Self::Current,
            NowStripState::Between => Self::Between,
            NowStripState::DayDone => Self::DayDone,
            NowStripState::NoPlan => Self::NoPlan,
        }
    }
}

/// One of today's blocks, as the day-plan rail lists it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeRailBlock {
    /// The block's id.
    pub id: String,
    /// First minute of the block, counted from midnight.
    pub start_min: u16,
    /// One past the last minute.
    pub end_min: u16,
    /// Kind of work.
    pub kind: PlanningBlockKind,
    /// Committed or flexible.
    pub flexibility: PlanningFlexibility,
    /// "09:00–11:00 Deep".
    pub time_label: String,
    /// "Committed · now", "Flexible · next" or "Committed".
    pub detail_label: String,
    /// The kind's glyph: D, R, A (F, R, A in Portuguese).
    pub initial: String,
    /// Whether the block contains now.
    pub is_current: bool,
}

impl From<&RailBlock> for BridgeRailBlock {
    fn from(block: &RailBlock) -> Self {
        Self {
            id: block.id.to_string(),
            start_min: block.start_min,
            end_min: block.end_min,
            kind: block.kind.into(),
            flexibility: block.flexibility.into(),
            time_label: block.time_label.clone(),
            detail_label: block.detail_label.clone(),
            initial: block.initial.clone(),
            is_current: block.is_current,
        }
    }
}

/// The finished Now strip: strings Swift draws as they are.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BridgeNowStrip {
    /// Which copy the strip carries.
    pub state: BridgeNowStripState,
    /// "NOW", "NEXT", or empty.
    pub pill: String,
    /// "Deep work · until 11:00 · 47 min left" and its siblings.
    pub line_one: String,
    /// "Then Reactive at 11:00 · Deep at 13:00"; empty when nothing follows.
    pub line_two: String,
    /// Started tasks, the same count as the List's WIP meter.
    pub started: u32,
    /// The WIP cap.
    pub cap: u8,
    /// The rail heading, "Day plan · 5 Dec".
    pub rail_title: String,
    /// Today's blocks in start order.
    pub blocks: Vec<BridgeRailBlock>,
}

impl BridgeNowStrip {
    /// Converts the strip, taking the counts the List's WIP meter shows so the
    /// two can never disagree between refreshes.
    fn new(strip: &NowStrip, wip: (u32, u8)) -> Self {
        Self {
            state: strip.state.into(),
            pill: strip.pill.clone(),
            line_one: strip.line_one.clone(),
            line_two: strip.line_two.clone(),
            started: wip.0,
            cap: wip.1,
            rail_title: strip.rail_title.clone(),
            blocks: strip.blocks.iter().map(Into::into).collect(),
        }
    }

    /// The strip of a stopped session: nothing planned, nothing started.
    fn stopped() -> Self {
        Self::new(&NowStrip::default(), (0, tally_core::WIP_CAP_DEFAULT))
    }
}

/// The window-level state every screen shares.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts the menus read; a flat record keeps the Swift side simple"
)]
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ShellSnapshot {
    /// The screen the window shows.
    pub mode: BridgeAppMode,
    /// The app-wide notice (undo/redo feedback, backup result). The list,
    /// Day and triage prefer it to their own notice.
    pub notice: Option<String>,
    /// Whether `notice` is a confirmation or a refusal.
    pub notice_kind: BridgeNoticeKind,
    /// The banner Focus and Waiting paint
    /// (`Shell::named_screen_notice`).
    pub named_screen_notice: Option<String>,
    /// Whether `named_screen_notice` is a confirmation or a refusal.
    pub named_screen_notice_kind: BridgeNoticeKind,
    /// Whether Undo has an entry. Enable the menu item only when this holds
    /// and no text editor is focused.
    pub can_undo: bool,
    /// Whether Redo has an entry.
    pub can_redo: bool,
    /// Whether an editor in shared state owns the keyboard (management, a
    /// picker). The window adds its own text focus to this.
    pub app_text_editor_open: bool,
    /// `"system"`, `"light"` or `"dark"`.
    pub theme_mode: String,
    /// Today's date, `YYYY-MM-DD`.
    pub today: String,
    /// Sidebar rows, in order.
    pub sidebar: Vec<BridgeSidebarItem>,
    /// How the sidebar orders projects inside each folder.
    pub sidebar_sort: BridgeSidebarSort,
    /// The sidebar row matching the list's filter.
    pub active_sidebar_id: Option<String>,
    /// Whether the vault has been closed for quit; every command now refuses.
    pub closed: bool,
    /// Whether the management panel is open in shared state, so the window
    /// hosts its overlay (it can be opened from the list's project menu and
    /// is closed by every `show_*` but the list's).
    pub management_open: bool,
    /// The Now strip the List, Focus and Waiting headers draw, cached by the
    /// shell and rebuilt on refresh and at the clock's next boundary.
    pub now_strip: BridgeNowStrip,
}

/// What one wake tick did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct WakeResult {
    /// Milliseconds until the next tick.
    pub delay_ms: u64,
    /// Whether any screen's data changed: re-read snapshots and repaint.
    pub changed: bool,
}

/// Builds the shell snapshot.
pub fn shell_snapshot(shell: &Shell) -> ShellSnapshot {
    ShellSnapshot {
        mode: shell.mode.into(),
        notice: shell.notice.clone(),
        notice_kind: shell.notice_kind.into(),
        named_screen_notice: shell.named_screen_notice().map(str::to_owned),
        named_screen_notice_kind: shell.named_screen_notice_kind().into(),
        can_undo: shell.can_undo(),
        can_redo: shell.can_redo(),
        app_text_editor_open: shell.app_text_editor_open(),
        theme_mode: shell.theme_mode.as_str().to_owned(),
        today: iso_date(shell.today()),
        sidebar: bridge_sidebar(&shell.view_model.sidebar),
        sidebar_sort: shell.view_model.sidebar_sort().into(),
        active_sidebar_id: Some(filter_sidebar_id(shell.view_model.view_filter)),
        closed: shell.controller.is_none(),
        management_open: shell.management.is_open(),
        now_strip: BridgeNowStrip::new(&shell.now_strip, shell.view_model.wip),
    }
}

fn stopped_snapshot() -> ShellSnapshot {
    ShellSnapshot {
        mode: BridgeAppMode::List,
        notice: Some(STOPPED.to_owned()),
        notice_kind: BridgeNoticeKind::Error,
        named_screen_notice: Some(STOPPED.to_owned()),
        named_screen_notice_kind: BridgeNoticeKind::Error,
        can_undo: false,
        can_redo: false,
        app_text_editor_open: false,
        theme_mode: ThemeMode::System.as_str().to_owned(),
        today: String::new(),
        sidebar: Vec::new(),
        sidebar_sort: BridgeSidebarSort::Manual,
        active_sidebar_id: None,
        closed: true,
        management_open: false,
        now_strip: BridgeNowStrip::stopped(),
    }
}

/// Switches the window to `mode` with the app's notice rule.
///
/// Day, Focus and Waiting drop the app notice first (menu and ⌘2–⌘4);
/// the list (⌘1) keeps it; triage is entered as by its toggle, which drops
/// the notice, and showing triage while in triage changes nothing.
pub fn show(state: &mut SessionState, mode: BridgeAppMode) {
    let shell = &mut state.shell;
    match mode {
        BridgeAppMode::List => shell.show_list(),
        BridgeAppMode::Day => {
            shell.clear_notice();
            shell.show_day();
        }
        BridgeAppMode::Focus => {
            shell.clear_notice();
            shell.show_focus();
        }
        BridgeAppMode::Waiting => {
            shell.clear_notice();
            shell.show_waiting();
        }
        BridgeAppMode::Triage => {
            if shell.mode != AppMode::Triage {
                toggle_triage(state);
            }
        }
    }
}

/// The list's triage toggle: drops the app notice and the list notice, then
/// enters or leaves triage.
fn toggle_triage(state: &mut SessionState) {
    state.shell.clear_notice();
    state.shell.toggle_triage();
    state.screens.list.clear_notice();
}

// `UniFFI` passes strings by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// The window-level state.
    pub fn shell_snapshot(&self) -> ShellSnapshot {
        self.run(|state| shell_snapshot(&state.shell))
            .unwrap_or_else(stopped_snapshot)
    }

    /// Shows `mode`, applying the notice rule (see [`show`]).
    pub fn shell_show(&self, mode: BridgeAppMode) -> ShellSnapshot {
        self.run(move |state| {
            show(state, mode);
            shell_snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Enters triage from the list, or leaves it.
    pub fn shell_toggle_triage(&self) -> ShellSnapshot {
        self.run(|state| {
            toggle_triage(state);
            shell_snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Leaves triage for the list; does nothing in any other mode.
    pub fn shell_leave_triage(&self) -> ShellSnapshot {
        self.run(|state| {
            state.shell.leave_triage();
            shell_snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Commits every animating completion now. The window calls it before a
    /// mode switch, so a completion started in the list is never lost with
    /// the list's animation timer (undo, redo and quit flush in Rust).
    pub fn shell_flush_completions(&self) {
        let _ = self.run(|state| state.shell.flush_completions());
    }

    /// A sidebar row was clicked (`select_sidebar`): returns to the list,
    /// then a folder toggles and a filter row applies its filter. The list's
    /// own screen uses `list_choose_sidebar`; this is the shell's path for
    /// when the list screen is not built.
    pub fn shell_choose_sidebar(&self, id: String) -> ShellSnapshot {
        self.run(move |state| {
            state.screens.list.choose_sidebar(&mut state.shell, &id);
            shell_snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Picks how the sidebar orders projects inside each folder. The choice
    /// lasts for the session; the sidebar starts on manual (name) order.
    pub fn shell_set_sidebar_sort(&self, sort: BridgeSidebarSort) -> ShellSnapshot {
        self.run(move |state| {
            state.shell.view_model.set_sidebar_sort(sort.into());
            state.shell.refresh_rows();
            shell_snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Collapses or expands one folder (by ULID) without changing screens.
    pub fn shell_toggle_folder(&self, id: String) -> ShellSnapshot {
        self.run(move |state| {
            if let Some(SidebarKind::Folder(folder)) = parse_sidebar_id(&format!("folder:{id}")) {
                state.shell.view_model.toggle_folder(folder);
                state.shell.refresh_rows();
            }
            shell_snapshot(&state.shell)
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// The remembered sidebar width in points (`parse_sidebar_width`).
    pub fn shell_sidebar_width(&self) -> f64 {
        self.run(|state| f64::from(state.shell.sidebar_width()))
            .unwrap_or_else(|| f64::from(tally_shell::screens::app::SIDEBAR_WIDTH))
    }

    /// Remembers the sidebar width after a resize.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a width in points; the value is clamped to 150..=440"
    )]
    pub fn shell_save_sidebar_width(&self, width: f64) {
        let width = width as f32;
        let _ = self.run(move |state| state.shell.save_sidebar_width(width));
    }

    /// Drops the app notice (undo/redo feedback) before another message.
    pub fn shell_clear_notice(&self) {
        let _ = self.run(|state| state.shell.clear_notice());
    }

    /// Shows `text` as the app notice (a modal's closing message).
    pub fn shell_post_notice(&self, text: String) {
        let _ = self.run(move |state| state.shell.post_notice(text));
    }

    /// ⌘Z: ignored for an auto-repeat or an open app editor. Returns whether
    /// an entry was undone; the notice says what happened either way.
    pub fn shell_undo(&self, repeat: bool) -> bool {
        self.run(move |state| state.shell.undo_shortcut(repeat))
            .unwrap_or(false)
    }

    /// ⇧⌘Z: the mirror of [`Self::shell_undo`].
    pub fn shell_redo(&self, repeat: bool) -> bool {
        self.run(move |state| state.shell.redo_shortcut(repeat))
            .unwrap_or(false)
    }

    /// ⇧⌘B: writes one backup and reports it as the app notice. A dev vault
    /// backs up into `<dev dir>/Backups`. Returns whether the notice changed.
    pub fn shell_back_up_vault(&self, repeat: bool) -> bool {
        self.run(move |state| {
            let directory = state.backup_dir.clone();
            state.shell.back_up_vault(directory.as_deref(), repeat)
        })
        .unwrap_or(false)
    }

    /// Sets the window scheme (`"system"`, `"light"`, `"dark"`; anything
    /// else means system) and saves it.
    pub fn shell_set_theme_mode(&self, mode: String) {
        let _ = self.run(move |state| state.shell.set_theme_mode(ThemeMode::parse(&mode)));
    }

    /// One wake tick. Call when the window first opens, whenever it becomes
    /// active, and again after `delay_ms`; re-read snapshots when `changed`.
    pub fn shell_check_wakes(&self) -> WakeResult {
        self.run(|state| {
            let outcome = state.shell.check_wakes();
            WakeResult {
                delay_ms: u64::try_from(outcome.delay.as_millis()).unwrap_or(u64::MAX),
                changed: outcome.changed,
            }
        })
        .unwrap_or_else(|| WakeResult {
            delay_ms: u64::try_from(Duration::from_secs(60).as_millis()).unwrap_or(u64::MAX),
            changed: false,
        })
    }

    /// Commits animating completions and closes the database. The vault lock
    /// stays held by the session until it drops (at process exit), so no
    /// second copy can open the vault while this one finishes quitting.
    /// Every later command reports "Tally is quitting". Safe to call twice.
    pub fn shell_close_for_quit(&self) {
        let _ = self.run(|state| {
            if let Some(lock) = state.shell.close_for_quit() {
                state.quit_lock = Some(lock);
            }
        });
    }

    /// The one-line preview of what the capture line would file, for the
    /// panel while it is typed. Empty when the line names nothing.
    pub fn shell_capture_preview(&self, text: String) -> String {
        self.run(move |state| state.shell.capture_preview(&text))
            .unwrap_or_default()
    }

    /// Files one line from the global capture panel into the inbox.
    ///
    /// # Errors
    ///
    /// Returns [`BridgeError::Refused`] with the app's wording when the text
    /// is refused or the vault is closed; nothing is filed then.
    pub fn shell_capture(&self, text: String) -> Result<(), BridgeError> {
        self.run(move |state| state.shell.capture(&text, None))
            .unwrap_or_else(|| Err(STOPPED.to_owned()))
            .map_err(BridgeError::refused)
    }
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
