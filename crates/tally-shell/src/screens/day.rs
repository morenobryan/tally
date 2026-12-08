//! The Day screen's orchestration, moved out of the former Rust UI code:
//!
//! - [`Shell::handle_day`] is `TaskListView::apply_day` (`task_list.rs`): it
//!   drops the app notice, sends the key, and returns to the list on
//!   [`DayAction::Leave`]. A write (`DayAction::Changed`) also rebuilds the
//!   list rows and sidebar counts, so other screens never show a stale plan.
//! - [`Shell::resolve_day_held`] is the same for `DayViewModel::resolve_held`.
//! - [`Shell::open_day_at`] is [`Shell::show_day_at`] reporting
//!   `DayViewModel::open`'s outcome, for callers that mirror that API.
//! - [`day_preview_text`] is the swap preview box's text (`held_preview_box`
//!   in `ui/day.rs`): the target block label, the cost line and each displaced
//!   task's "N min → next block" line.
//! - [`day_date_label`] is the header's long date (`theme::long_date`).
//!
//! The rest of the Day flow already lives in [`Shell`]: `show_day_at` (the
//! startup template notice), the midnight reopen of a view that follows today
//! and the held expiry in `check_wakes`, and `show_list`.

use tally_core::{HeldResolution, LocalDate};

use crate::i18n::{t, tf};
use crate::shell::{AppMode, Shell};
use crate::view_model::{DayAction, DayKey, DayViewModel};

/// The swap preview box's text, already localised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayPreviewText {
    /// The block label the arriving task would enter, or "an open block".
    pub target_label: String,
    /// "Frees N min", or "fits without displacing" when nothing moves.
    pub cost_label: String,
    /// One line per displaced task, in `held_preview_rows` order: the label
    /// of the block it would move to, or "no fit".
    pub next_labels: Vec<String>,
}

/// The header's long date, in the system's regional format.
#[must_use]
pub fn day_date_label(date: LocalDate, today: LocalDate) -> String {
    tally_platform::locale::format_weekday_date(date, today)
}

/// The label of a block on the open day.
fn block_label(day: &DayViewModel, id: tally_core::BlockId) -> Option<String> {
    day.timeline
        .blocks
        .iter()
        .find(|block| block.id == id)
        .map(|block| block.label.clone())
}

/// The open swap preview's text, or `None` when no preview is open.
#[must_use]
pub fn day_preview_text(day: &DayViewModel) -> Option<DayPreviewText> {
    let (_, preview) = day.held_preview.as_ref()?;
    let target_label =
        block_label(day, preview.block_id).unwrap_or_else(|| t("an open block").to_owned());
    let cost_label = if preview.freed_min > 0 {
        tf("Frees {} min", &[&preview.freed_min])
    } else {
        t("fits without displacing").to_owned()
    };
    let next_labels = day
        .held_preview_rows
        .iter()
        .map(|row| {
            row.next_fit
                .and_then(|id| block_label(day, id))
                .unwrap_or_else(|| t("no fit").to_owned())
        })
        .collect();
    Some(DayPreviewText {
        target_label,
        cost_label,
        next_labels,
    })
}

impl Shell {
    /// Opens the Day view at `date` exactly as [`Shell::show_day_at`] does,
    /// and reports `DayViewModel::open`'s outcome: `Ok(true)` when an empty
    /// today or future date received its weekday template, `Ok(false)` when
    /// the date already had blocks or is in the past.
    ///
    /// # Errors
    ///
    /// Returns the notice (also shown in the banner) when a template block
    /// could not be written.
    pub fn open_day_at(&mut self, date: LocalDate) -> Result<bool, String> {
        let materialises = self.controller.as_ref().is_some_and(|controller| {
            date >= controller.today() && controller.blocks(date).is_empty()
        });
        self.show_day_at(date);
        // `show_day_at` shows the startup notice only when nothing
        // materialised, so a notice after a materialisation is its failure.
        match (&self.day.notice, materialises) {
            (Some(notice), true) => Err(notice.clone()),
            (_, materialises) => Ok(materialises),
        }
    }

    /// `TaskListView::apply_day`: one Day key.
    ///
    /// Drops the app notice (undo/redo feedback is stale once the person acts
    /// on the plan), then applies the key. `Leave` shows the list; a write
    /// rebuilds the list rows and sidebar counts as well as the Day cache.
    pub fn handle_day(&mut self, key: DayKey) -> Option<DayAction> {
        self.clear_notice();
        let action = self
            .controller
            .as_mut()
            .and_then(|controller| self.day.handle(key, controller));
        self.after_day_action(action)
    }

    /// `DayViewModel::resolve_held` with the same notice and refresh rules as
    /// [`Shell::handle_day`]. Does nothing unless the held panel is open.
    pub fn resolve_day_held(&mut self, resolution: HeldResolution) -> Option<DayAction> {
        self.clear_notice();
        let action = self
            .controller
            .as_mut()
            .and_then(|controller| self.day.resolve_held(resolution, controller));
        self.after_day_action(action)
    }

    /// The block editor's ↵ ([`DayViewModel::edit_block`]) with the same
    /// notice and refresh rules as [`Shell::handle_day`].
    pub fn edit_day_block(
        &mut self,
        block: tally_core::BlockId,
        start_min: u16,
        end_min: u16,
        kind: tally_core::BlockKind,
        flexibility: tally_core::Flexibility,
    ) -> Option<DayAction> {
        self.clear_notice();
        let action = self.controller.as_mut().and_then(|controller| {
            self.day
                .edit_block(controller, block, start_min, end_min, kind, flexibility)
        });
        self.after_day_action(action)
    }

    /// "Save as template" ([`DayViewModel::save_template`]). The Day notice
    /// confirms it or says why not.
    pub fn save_day_template(&mut self, every_weekday: bool) -> Option<DayAction> {
        self.clear_notice();
        let action = self
            .controller
            .as_mut()
            .and_then(|controller| self.day.save_template(controller, every_weekday));
        self.after_day_action(action)
    }

    /// The block picker's rows for `task` on `date` (`b` in the list and
    /// triage). An empty today or future day gets its weekday template first,
    /// as opening it in Day does, so the picker offers the day's real blocks.
    /// `None` while quitting.
    pub fn block_choices(
        &mut self,
        task: tally_core::TaskId,
        date: LocalDate,
    ) -> Option<crate::block_plan::BlockChoices> {
        let controller = self.controller.as_mut()?;
        if date >= controller.today() && controller.blocks(date).is_empty() {
            // A failed template write leaves the day empty: it says so.
            let _ = controller.materialise_day(date);
        }
        Some(crate::block_plan::block_choices(controller, task, date))
    }

    /// Plans `task` into `block` (the block picker, a drop on a Day block),
    /// then rebuilds what shows the plan.
    ///
    /// # Errors
    ///
    /// The localized refusal (a full block, another kind, a past day).
    pub fn plan_task_into(
        &mut self,
        task: tally_core::TaskId,
        block: tally_core::BlockId,
    ) -> Result<(), String> {
        self.clear_notice();
        let controller = self
            .controller
            .as_mut()
            .ok_or_else(|| t("Tally is quitting").to_owned())?;
        crate::block_plan::plan_into(controller, task, block)?;
        self.refresh_after_write();
        Ok(())
    }

    /// Takes `task` out of its block (the block picker's "Not planned").
    ///
    /// # Errors
    ///
    /// The localized refusal.
    pub fn unplan_task(&mut self, task: tally_core::TaskId) -> Result<(), String> {
        self.clear_notice();
        let controller = self
            .controller
            .as_mut()
            .ok_or_else(|| t("Tally is quitting").to_owned())?;
        crate::block_plan::unplan(controller, task)?;
        self.refresh_after_write();
        Ok(())
    }

    /// The WIP meter's `+` and `−` on the Day screen: moves the cap by
    /// `delta` through the same write as the list's meter and brings the
    /// Day meter along. A refusal becomes the Day notice. `Changed` when the
    /// cap moved.
    pub fn day_adjust_wip_cap(&mut self, delta: i8) -> Option<DayAction> {
        let changed = self.list_adjust_wip_cap(delta);
        self.day.wip = self.view_model.wip;
        if let Some(error) = self.view_model.error() {
            self.day.notice = Some(error.to_owned());
        }
        changed.then_some(DayAction::Changed)
    }

    /// Replaces the Day banner's own notice (the startup template notice).
    pub fn set_day_notice(&mut self, notice: Option<String>) {
        self.day.notice = notice;
    }

    /// Rebuilds the Day cache for the open date, as after a management
    /// change. Clears the Day notice and any swap preview.
    pub fn refresh_day(&mut self) {
        if let Some(controller) = &self.controller {
            self.day.refresh(controller);
        }
    }

    /// Shows the calendar events read for `date` (in the system zone) on the
    /// Day timeline. `false`, and nothing changes, when `date` is no longer
    /// the open date: the person moved on before the read returned.
    pub fn set_day_calendar_events(
        &mut self,
        date: LocalDate,
        events: Vec<tally_core::CalendarEvent>,
    ) -> bool {
        let accepted = self
            .day
            .set_calendar_events(date, events, jiff::tz::TimeZone::system());
        if accepted {
            self.refresh_day_display();
        }
        accepted
    }

    /// Rebuilds the open Day after a display-only change (calendar events or
    /// preferences). Unlike [`Shell::refresh_day`] it keeps the Day notice
    /// and the swap preview, since the plan they describe did not change. A
    /// view never opened stays unopened.
    pub(crate) fn refresh_day_display(&mut self) {
        let Some(controller) = &self.controller else {
            return;
        };
        if self.day.date == LocalDate::MAX {
            return;
        }
        let notice = self.day.notice.take();
        let preview = self.day.held_preview.take();
        let preview_rows = std::mem::take(&mut self.day.held_preview_rows);
        self.day.refresh(controller);
        self.day.notice = notice;
        self.day.held_preview = preview;
        self.day.held_preview_rows = preview_rows;
    }

    /// The Day banner: the app notice wins over the view's own notice.
    #[must_use]
    pub fn day_banner(&self) -> Option<&str> {
        self.notice.as_deref().or(self.day.notice.as_deref())
    }

    fn after_day_action(&mut self, action: Option<DayAction>) -> Option<DayAction> {
        match action {
            Some(DayAction::Leave) => self.show_list(),
            Some(DayAction::Changed) => {
                // The Day view model refreshed itself; the list's proposals,
                // WIP and sidebar counts read the same plan.
                if self.mode == AppMode::Day {
                    self.refresh_rows();
                }
            }
            None => {}
        }
        action
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]

    use tally_core::test_support::{date, ts};
    use tally_core::{
        BlockKind, Command, Flexibility, HeldResolution, Kind, Priority, State, Task,
    };

    use super::*;
    use crate::test_support::{MovableClock, wake_app_with};

    /// Friday 2026-12-04.
    fn friday() -> LocalDate {
        date(2026, 12, 4)
    }

    fn active(title: &str, priority: Priority, minutes: u16) -> Task {
        let mut task = Task::new(title, ts(1)).unwrap();
        task.state = State::Active;
        task.priority = priority;
        task.kind = Kind::Deep;
        task.estimate_min = Some(minutes);
        task
    }

    fn day_app(tasks: Vec<Task>) -> (Shell, tempfile::TempDir) {
        let today = friday();
        wake_app_with(
            MovableClock::at(today),
            today,
            AppMode::List,
            tasks,
            Vec::new(),
        )
    }

    #[test]
    fn opening_a_weekday_materialises_once_and_a_weekend_or_past_date_does_not() {
        let (mut app, _dir) = day_app(Vec::new());
        assert_eq!(app.open_day_at(friday()), Ok(true));
        assert_eq!(app.mode, AppMode::Day);
        assert!(app.day.follows_today);
        assert_eq!(app.day.timeline.blocks.len(), 4);
        assert_eq!(app.open_day_at(friday()), Ok(false), "a day with blocks");
        assert_eq!(app.day.timeline.blocks.len(), 4);

        // Saturday: the empty weekend template still counts as applied.
        assert_eq!(app.open_day_at(date(2026, 12, 5)), Ok(true));
        assert!(!app.day.follows_today, "another date is pinned");
        assert_eq!(app.day.timeline.blocks, []);

        // Monday next week gets the weekday template; a past Thursday nothing.
        assert_eq!(app.open_day_at(date(2026, 12, 7)), Ok(true));
        assert_eq!(app.day.timeline.blocks.len(), 4);
        assert_eq!(app.open_day_at(date(2026, 12, 3)), Ok(false));
        assert_eq!(app.day.timeline.blocks, []);
    }

    #[test]
    fn opening_an_occupied_day_shows_the_startup_template_notice_once() {
        let (mut app, _dir) = day_app(Vec::new());
        app.controller
            .as_mut()
            .unwrap()
            .dispatch(Command::CreateBlock {
                date: friday(),
                start_min: 540,
                end_min: 600,
                kind: BlockKind::Deep,
                flexibility: Flexibility::Committed,
                project: None,
                section: None,
            })
            .unwrap();
        app.template_notice = Some("startup template failed".to_owned());
        assert_eq!(app.open_day_at(friday()), Ok(false));
        assert_eq!(app.day_banner(), Some("startup template failed"));
        assert!(app.template_notice.is_none());
        app.refresh_day();
        assert_eq!(app.day_banner(), None, "a refresh clears the notice");
    }

    #[test]
    fn escape_leaves_for_the_list_and_drops_the_app_notice() {
        let (mut app, _dir) = day_app(Vec::new());
        app.open_day_at(friday()).unwrap();
        app.notice = Some("Undid: something".to_owned());
        assert_eq!(app.day_banner(), Some("Undid: something"));
        assert_eq!(app.handle_day(DayKey::Escape), Some(DayAction::Leave));
        assert_eq!(app.mode, AppMode::List);
        assert!(app.notice.is_none());
    }

    #[test]
    fn a_write_refreshes_the_list_and_a_past_date_refuses_it() {
        let task = active("write the report", Priority::P2, 60);
        let id = task.id;
        let (mut app, _dir) = day_app(vec![task]);
        app.refresh_rows();
        app.open_day_at(friday()).unwrap();
        let proposed = app
            .day
            .timeline
            .blocks
            .iter()
            .flat_map(|block| &block.items)
            .filter(|item| item.proposed)
            .count();
        assert_eq!(proposed, 1, "the planner proposes the task");
        let rows_before = std::rc::Rc::clone(&app.view_model.display_rows);
        assert_eq!(app.handle_day(DayKey::AcceptAll), Some(DayAction::Changed));
        assert!(
            !std::rc::Rc::ptr_eq(&rows_before, &app.view_model.display_rows),
            "a write rebuilds the list rows"
        );
        let task = app.controller.as_ref().unwrap().get(id).unwrap();
        assert!(task.block_id.is_some(), "accepted into a block");

        app.open_day_at(date(2026, 12, 3)).unwrap();
        assert_eq!(app.handle_day(DayKey::NewBlock), None);
        assert_eq!(
            app.day_banner(),
            Some("Past days are read-only. Nothing was changed.")
        );
        assert_eq!(app.day.timeline.blocks, []);
        assert_eq!(app.handle_day(DayKey::NextBlock), None, "navigation works");
    }

    #[test]
    fn the_wip_cap_moves_from_the_day_screen_and_the_meter_follows() {
        let (mut app, _dir) = day_app(Vec::new());
        app.open_day_at(friday()).unwrap();
        let (_, cap) = app.day.wip;
        assert_eq!(app.day_adjust_wip_cap(1), Some(DayAction::Changed));
        assert_eq!(app.day.wip.1, cap + 1, "the Day meter reads the new cap");
        assert_eq!(app.view_model.wip.1, cap + 1, "so does the list's");
        assert_eq!(app.day_adjust_wip_cap(-1), Some(DayAction::Changed));
        assert_eq!(app.day.wip.1, cap);
        assert_eq!(app.mode, AppMode::Day, "the screen does not change");
    }

    #[test]
    fn clamping_the_wip_cap_from_day_shows_no_stale_notice() {
        let (mut app, _dir) = day_app(Vec::new());
        app.open_day_at(friday()).unwrap();
        while app.day_adjust_wip_cap(1).is_some() {}
        assert_eq!(app.day.wip.1, 32);
        assert_eq!(app.day_adjust_wip_cap(1), None, "clamped at the ceiling");
        assert_eq!(app.day.notice, None, "no stale List error on Day");
    }

    #[test]
    fn the_held_lane_swaps_defers_and_dismisses_with_preview_text() {
        let tasks: Vec<Task> = ["call the bank", "fix the outage", "sign the form"]
            .into_iter()
            .map(|title| active(title, Priority::P1, 30))
            .collect();
        let ids: Vec<_> = tasks.iter().map(|task| task.id).collect();
        let (mut app, _dir) = day_app(tasks);
        app.open_day_at(friday()).unwrap();
        let controller = app.controller.as_mut().unwrap();
        for id in &ids {
            controller.dispatch(Command::Hold(*id)).unwrap();
        }
        app.refresh_day();
        assert_eq!(app.day.held_count, 3);

        assert_eq!(app.handle_day(DayKey::HoldSelected), None);
        assert!(app.day.held_focused);
        // `s` previews, with the preview box's text built here.
        assert_eq!(app.handle_day(DayKey::ResolveSwap), None);
        let text = day_preview_text(&app.day).unwrap();
        assert!(text.target_label.contains("Deep"), "{text:?}");
        assert_eq!(text.cost_label, "fits without displacing");
        assert_eq!(text.next_labels.len(), app.day.held_preview_rows.len());
        // A second `s` confirms.
        assert_eq!(
            app.handle_day(DayKey::ResolveSwap),
            Some(DayAction::Changed)
        );
        assert_eq!(app.day.held_count, 2);
        assert!(day_preview_text(&app.day).is_none());
        assert!(
            app.controller
                .as_ref()
                .unwrap()
                .get(ids[0])
                .unwrap()
                .block_id
                .is_some()
        );

        assert_eq!(
            app.resolve_day_held(HeldResolution::Defer),
            Some(DayAction::Changed)
        );
        assert_eq!(app.day.held_count, 1);
        assert_eq!(
            app.handle_day(DayKey::ResolveDismiss),
            Some(DayAction::Changed)
        );
        assert_eq!(app.day.held_count, 0);
        assert!(
            app.controller
                .as_ref()
                .unwrap()
                .get(ids[2])
                .unwrap()
                .block_id
                .is_none()
        );
    }

    #[test]
    fn the_date_label_is_the_regional_full_date() {
        assert_eq!(
            day_date_label(friday(), friday()),
            tally_platform::locale::format_weekday_date(friday(), friday())
        );
        assert_ne!(day_date_label(friday(), friday()), "");
    }
}
