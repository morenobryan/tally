//! Focus logic moved out of the former Rust UI code (wave 3).
//!
//! From `on_focus_key` in the former Rust UI's `task_list.rs`: the repeat
//! gate and the typed-text loop; from the former Rust UI's `focus.rs`: the
//! explanation localisation.
//!
//! Navigation stays with the window: [`Shell::focus_key`] returns the
//! [`FocusAction`] and the window applies it with [`Shell::show_day`] (today,
//! list filter unchanged) or [`Shell::show_list`]. Entering Focus goes through
//! [`Shell::show_focus`] (the list's project filter wins over the last picker
//! choice) or [`Shell::show_focus_for`] (Focus's own picker).
//!
//! Wakes: [`Shell::check_wakes`] rebuilds Focus while it is showing when
//! [`Shell::focus_needs_refresh`] holds (a block boundary or a new date); its
//! delay never exceeds one second, so boundaries land on time.

use crate::shell::{AppMode, Shell};
use crate::view_model::{FocusAction, FocusItem, FocusKey};
use tally_viewmodel::explain::planning_explanation;

impl Shell {
    /// Applies one Focus key without leaving the screen.
    ///
    /// Returns `None` for an auto-repeat of a key that does not repeat (only
    /// the picker's ↑/↓ do). [`FocusAction::OpenDay`] and
    /// [`FocusAction::Leave`] are left for the window to apply.
    pub fn focus_key(&mut self, key: FocusKey, repeat: bool) -> Option<FocusAction> {
        if repeat && !key.accepts_repeat() {
            return None;
        }
        let today = self.today();
        let action = match self.controller.as_ref() {
            Some(controller) => self.focus.handle(key, controller, today),
            None => FocusAction::Changed,
        };
        Some(action)
    }

    /// Types `text` into the open project picker, one character at a time,
    /// skipping control characters. Returns whether anything was typed;
    /// nothing is typed while the picker is closed.
    pub fn focus_type(&mut self, text: &str) -> bool {
        if self.focus.picker.is_none() {
            return false;
        }
        let mut typed = false;
        for ch in text.chars().filter(|ch| !ch.is_control()) {
            typed = true;
            let _ = self.focus_key(FocusKey::Char(ch), false);
        }
        typed
    }

    /// Whether the Focus picker owns the keyboard, so Undo and Redo must be
    /// ignored (they already are in [`Shell::undo_shortcut`]).
    pub fn focus_picker_filtering(&self) -> bool {
        self.mode == AppMode::Focus && self.focus.picker.is_some()
    }

    /// Whether the clock crossed the cached block boundary or the date
    /// changed since Focus last rebuilt.
    pub fn focus_needs_refresh(&self) -> bool {
        self.controller.as_ref().is_some_and(|controller| {
            self.focus
                .needs_refresh(controller.now(), controller.today())
        })
    }
}

/// An item's planner explanation in the app language; empty stays empty.
pub fn focus_explanation(item: &FocusItem) -> String {
    if item.explanation.is_empty() {
        String::new()
    } else {
        planning_explanation(&item.explanation)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use tally_core::test_support::{FixedClock, date, ts};
    use tally_core::{Command, Controller, ControllerSeed, Project, ProjectId, WipCap};
    use tally_store::TaskStore;

    use crate::shell::{AppMode, Shell};
    use crate::view_model::{FocusAction, FocusKey, ViewFilter};

    #[allow(
        clippy::redundant_pub_crate,
        reason = "shared with the focus tests; `unreachable_pub` rejects plain `pub` here"
    )]
    pub(crate) fn shell_with_projects(
        names: &[&str],
    ) -> (Shell, Vec<ProjectId>, tempfile::TempDir) {
        let day = date(2026, 11, 25);
        let dir = tempfile::tempdir().unwrap();
        let projects: Vec<Project> = names
            .iter()
            .enumerate()
            .map(|(index, name)| Project::new(name, ts(i64::try_from(index).unwrap() + 1)).unwrap())
            .collect();
        let ids = projects.iter().map(|project| project.id).collect();
        let store = TaskStore::open(&dir.path().join("tally.db"), &[6u8; 32]).unwrap();
        for project in &projects {
            store.insert_project(project).unwrap();
        }
        let controller = Controller::new(
            ControllerSeed {
                undo_entries: Vec::new(),
                templates: Vec::new(),
                tasks: Vec::new(),
                projects,
                sections: Vec::new(),
                persons: Vec::new(),
                blocks: Vec::new(),
                held: Vec::new(),
                cap: WipCap::default(),
                cap_persisted: false,
                calendar_prefs: tally_core::CalendarPrefs::default(),
            },
            store,
            Box::new(FixedClock::at(day)),
        );
        (Shell::new(Some(controller), day), ids, dir)
    }

    #[test]
    fn opening_focus_prefers_the_list_project_then_the_last_choice() {
        let (mut shell, ids, _dir) = shell_with_projects(&["Alpha", "Beta"]);
        shell.show_focus();
        assert_eq!(shell.mode, AppMode::Focus);
        assert_eq!(shell.focus.project, None, "a brand-new Focus prompts");

        // Choose Beta in the picker.
        shell.focus_key(FocusKey::OpenPicker, false);
        assert!(shell.focus_type("bet"));
        assert_eq!(
            shell.focus_key(FocusKey::Confirm, false),
            Some(FocusAction::Changed)
        );
        assert_eq!(shell.focus.project, Some(ids[1]));

        // Leaving and coming back without a list project keeps Beta.
        shell.show_list();
        shell.show_focus();
        assert_eq!(shell.focus.project, Some(ids[1]));

        // A project filter in the list wins over the last choice.
        shell.show_list();
        shell.view_model.view_filter = ViewFilter::Project(ids[0]);
        shell.show_focus();
        assert_eq!(shell.focus.project, Some(ids[0]));
        assert_eq!(shell.focus.project_name.as_deref(), Some("Alpha"));

        // A caller can name the project outright.
        shell.show_focus_for(Some(ids[1]));
        assert_eq!(shell.focus.project, Some(ids[1]));
    }

    #[test]
    fn focus_keys_leave_navigation_to_the_window_and_held_keys_fire_once() {
        let (mut shell, ids, _dir) = shell_with_projects(&["Alpha"]);
        shell.show_focus_for(Some(ids[0]));
        assert_eq!(shell.focus_key(FocusKey::Confirm, true), None);
        assert_eq!(shell.focus_key(FocusKey::Escape, true), None);
        assert_eq!(
            shell.focus_key(FocusKey::Confirm, false),
            Some(FocusAction::OpenDay)
        );
        assert_eq!(shell.mode, AppMode::Focus, "the window opens Day");
        shell.show_day();
        assert_eq!(shell.mode, AppMode::Day);
        assert!(shell.day.follows_today);
        assert_eq!(
            shell.view_model.view_filter,
            ViewFilter::All,
            "Focus ↵ does not change the list filter"
        );

        shell.show_focus_for(Some(ids[0]));
        assert_eq!(
            shell.focus_key(FocusKey::Escape, false),
            Some(FocusAction::Leave)
        );
    }

    #[test]
    fn typing_needs_an_open_picker_and_skips_control_characters() {
        let (mut shell, _ids, _dir) = shell_with_projects(&["Alpha", "Beta"]);
        shell.show_focus();
        assert!(!shell.focus_type("a"), "the picker is closed");
        shell.focus_key(FocusKey::OpenPicker, false);
        assert!(!shell.focus_type("\u{1b}\r"));
        assert_eq!(shell.focus.picker.as_ref().unwrap().query, "");
        // Picker arrows repeat.
        assert!(shell.focus_key(FocusKey::PickerDown, true).is_some());
        assert_eq!(shell.focus.picker.as_ref().unwrap().selected, 1);
        assert!(shell.focus_type("A\tl"));
        let picker = shell.focus.picker.as_ref().unwrap();
        assert_eq!(picker.query, "Al");
        assert_eq!(picker.selected, 0, "typing resets the highlight");
        assert_eq!(shell.focus.picker_rows.len(), 1);
    }

    #[test]
    fn undo_is_ignored_while_the_focus_picker_filters() {
        let (mut shell, _ids, _dir) = shell_with_projects(&["Alpha", "Beta"]);
        shell
            .controller
            .as_mut()
            .unwrap()
            .dispatch(Command::Capture("undoable task".to_owned()))
            .unwrap();
        shell.show_focus();
        shell.focus_key(FocusKey::OpenPicker, false);
        assert!(shell.focus_picker_filtering());
        assert!(shell.app_text_editor_open());
        assert!(!shell.undo_shortcut(false), "the picker owns the keyboard");
        assert!(shell.can_undo(), "nothing was undone");

        shell.focus_key(FocusKey::Escape, false);
        assert!(!shell.focus_picker_filtering());
        assert_eq!(shell.mode, AppMode::Focus, "esc closes only the picker");
        assert!(shell.undo_shortcut(false));
    }
}
