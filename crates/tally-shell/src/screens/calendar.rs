//! Calendar logic moved out of the GPUI view code (wave 3): the key gate of
//! `on_calendar_key` in `crates/tally-app/src/ui/task_list.rs` and the labels
//! `crates/tally-app/src/ui/calendar.rs` formats.
//!
//! Navigation stays with the window: [`Shell::calendar_key`] returns the
//! [`CalendarAction`] and the window applies it with
//! [`Shell::show_day_at`] (pinned when the date is not today) or
//! [`Shell::show_list`]. [`Shell::handle_calendar`] is the same thing in one
//! call, kept for the GPUI app.
//!
//! Wakes: [`Shell::check_wakes`] rebuilds the calendar while it is showing
//! whenever the date changes (midnight) or a snooze wakes, and the shell's
//! undo, redo, drops and capture rebuild it with every other screen, so the
//! window only re-reads the snapshot after a tick that reports `changed`.

use jiff::ToSpan as _;
use tally_core::LocalDate;

use crate::i18n::{lang, numeric_date, weekday_short};
use crate::shell::Shell;
use crate::view_model::{CalendarAction, CalendarKey};

impl Shell {
    /// Applies one calendar key without leaving the screen.
    ///
    /// Returns `None` for an auto-repeat of a key that does not repeat (only
    /// the four movement keys do), so a held ↵, esc or `t` fires once. A week
    /// move or `t` rebuilds the week; a day move only moves the cursor.
    /// [`CalendarAction::OpenDay`] and [`CalendarAction::Leave`] are left for
    /// the window to apply.
    pub fn calendar_key(&mut self, key: CalendarKey, repeat: bool) -> Option<CalendarAction> {
        if repeat && !key.accepts_repeat() {
            return None;
        }
        let today = self.today();
        let action = self.calendar.handle(key, today);
        if action == CalendarAction::Changed
            && let Some(controller) = &self.controller
        {
            self.calendar.refresh(controller, controller.today());
        }
        Some(action)
    }

    /// The header label: "<week start> – <week end>" as numeric dates in the
    /// app language.
    pub fn calendar_week_label(&self) -> String {
        let start = self.calendar.week_start;
        let end = start.saturating_add(6.days());
        format!("{} – {}", numeric_date(start), numeric_date(end))
    }
}

/// A column's weekday in the app language ("Mon" / "seg"), as GPUI draws it
/// before uppercasing.
pub fn calendar_weekday_label(date: LocalDate) -> String {
    weekday_short(lang(), date.weekday()).to_owned()
}

/// A column's month and day in the system's regional format ("Dec 3").
pub fn calendar_month_day_label(date: LocalDate) -> String {
    tally_platform::locale::format_month_day(date)
}

#[cfg(test)]
mod tests {
    use tally_core::test_support::date;

    use crate::shell::AppMode;
    use crate::test_support::{MovableClock, wake_app};
    use crate::view_model::{CalendarAction, CalendarKey};

    use super::calendar_weekday_label;

    #[test]
    fn calendar_keys_move_without_navigating_and_held_keys_fire_once() {
        let day = date(2026, 11, 25);
        let (mut shell, _dir) = wake_app(MovableClock::at(day), day, AppMode::List);
        shell.show_calendar();
        assert_eq!(shell.mode, AppMode::Calendar);

        assert_eq!(
            shell.calendar_key(CalendarKey::NextWeek, false),
            Some(CalendarAction::Changed)
        );
        assert_eq!(shell.calendar.week_start, date(2026, 11, 30));
        assert_eq!(shell.calendar.selected_date(), date(2026, 12, 2));
        assert!(!shell.calendar.following);
        // Movement repeats; a held day move clamps at Sunday.
        for _ in 0..9 {
            assert!(shell.calendar_key(CalendarKey::NextDay, true).is_some());
        }
        assert_eq!(shell.calendar.selected_date(), date(2026, 12, 6));

        // A held ↵, esc or t does nothing.
        assert_eq!(shell.calendar_key(CalendarKey::Open, true), None);
        assert_eq!(shell.calendar_key(CalendarKey::Escape, true), None);
        assert_eq!(shell.calendar_key(CalendarKey::Today, true), None);
        assert_eq!(shell.calendar.week_start, date(2026, 11, 30));

        assert_eq!(
            shell.calendar_key(CalendarKey::Open, false),
            Some(CalendarAction::OpenDay(date(2026, 12, 6)))
        );
        assert_eq!(
            shell.mode,
            AppMode::Calendar,
            "the window applies the navigation"
        );
        assert_eq!(
            shell.calendar_key(CalendarKey::Escape, false),
            Some(CalendarAction::Leave)
        );

        assert_eq!(
            shell.calendar_key(CalendarKey::Today, false),
            Some(CalendarAction::Changed)
        );
        assert_eq!(shell.calendar.week_start, date(2026, 11, 23));
        assert_eq!(shell.calendar.selected_date(), day);
        assert!(shell.calendar.following);
    }

    #[test]
    fn calendar_enter_opens_the_selected_date_pinned_and_today_follows() {
        let day = date(2026, 11, 25);
        let (mut shell, _dir) = wake_app(MovableClock::at(day), day, AppMode::List);
        shell.show_calendar();
        shell.calendar_key(CalendarKey::NextWeek, false);
        let Some(CalendarAction::OpenDay(target)) = shell.calendar_key(CalendarKey::Open, false)
        else {
            panic!("enter opens a day");
        };
        shell.show_day_at(target);
        assert_eq!(shell.mode, AppMode::Day);
        assert_eq!(shell.day.date, date(2026, 12, 2));
        assert!(!shell.day.follows_today, "the calendar pins another date");

        shell.show_calendar();
        let Some(CalendarAction::OpenDay(target)) = shell.calendar_key(CalendarKey::Open, false)
        else {
            panic!("enter opens a day");
        };
        assert_eq!(target, day, "a fresh calendar selects today");
        shell.show_day_at(target);
        assert!(shell.day.follows_today, "today's Day follows the clock");

        shell.show_calendar();
        assert_eq!(
            shell.calendar_key(CalendarKey::Escape, false),
            Some(CalendarAction::Leave)
        );
        shell.show_list();
        assert_eq!(shell.mode, AppMode::List);
    }

    #[test]
    fn calendar_labels_use_numeric_dates_and_the_app_weekday() {
        let day = date(2026, 11, 25);
        let (mut shell, _dir) = wake_app(MovableClock::at(day), day, AppMode::List);
        shell.show_calendar();
        let label = shell.calendar_week_label();
        let start = crate::i18n::numeric_date(date(2026, 11, 23));
        let end = crate::i18n::numeric_date(date(2026, 11, 29));
        assert_eq!(label, format!("{start} – {end}"));
        // The tests run in English.
        assert_eq!(calendar_weekday_label(date(2026, 11, 23)), "Mon");
        assert_eq!(calendar_weekday_label(date(2026, 11, 29)), "Sun");
    }
}
