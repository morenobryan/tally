//! The Settings window's Calendar section: which calendars on this Mac show
//! their events on the Day screen, and the two switches.
//!
//! - [`Shell::calendar_settings`] reads the calendars the window lists,
//!   refreshes stored ids that changed (matched by account and title), marks
//!   the calendars never offered before as new, and from then on knows them.
//! - [`Shell::set_calendar_enabled`], [`Shell::set_calendar_show_all_day`]
//!   and [`Shell::set_calendar_show_declined`] write the preferences and
//!   rebuild the open Day.
//!
//! The preferences never enter undo; each write is one audit event.

use tally_core::{CalendarPrefs, CalendarRef, Command};

use crate::i18n::t;
use crate::shell::Shell;

/// A calendar on this Mac, as the Settings window lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableCalendar {
    /// Which calendar.
    pub calendar: CalendarRef,
    /// Its colour as `#RRGGBB`.
    pub color: String,
}

/// One calendar's checkbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSettingsRow {
    /// Which calendar, with its current id.
    pub calendar: CalendarRef,
    /// Its colour as `#RRGGBB`.
    pub color: String,
    /// Its events show on the Day screen.
    pub on: bool,
    /// Tally had not offered it before this read.
    pub new: bool,
}

/// The calendars of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSettingsGroup {
    /// Account (source) title.
    pub account: String,
    /// Its calendars in title order.
    pub calendars: Vec<CalendarSettingsRow>,
}

/// The section's text, translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSettingsLabels {
    /// The section title.
    pub title: String,
    /// The all-day switch.
    pub show_all_day: String,
    /// The declined switch.
    pub show_declined: String,
    /// The tag on a calendar not offered before.
    pub new: String,
    /// The read-only promise under the list.
    pub footnote: String,
    /// Before access is decided: what Tally does with it.
    pub request_explanation: String,
    /// Before access is decided: the button.
    pub request_button: String,
    /// After a refusal: where to turn it on.
    pub denied_explanation: String,
    /// After a refusal: the button that opens that pane.
    pub denied_button: String,
}

/// Everything the Calendar section paints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSettingsView {
    /// Accounts in name order.
    pub groups: Vec<CalendarSettingsGroup>,
    /// Whether all-day events show.
    pub show_all_day: bool,
    /// Whether declined events show.
    pub show_declined: bool,
    /// The section's text.
    pub labels: CalendarSettingsLabels,
}

/// The section's text in the app language.
#[must_use]
pub fn calendar_settings_labels() -> CalendarSettingsLabels {
    CalendarSettingsLabels {
        title: t("Calendar").to_owned(),
        show_all_day: t("Show all-day events").to_owned(),
        show_declined: t("Show events I declined").to_owned(),
        new: t("New").to_owned(),
        footnote: t(
            "Events are only shown. Tally never changes your calendar, and the planner doesn't count them.",
        )
        .to_owned(),
        request_explanation: t(
            "Tally can show events from the calendars on this Mac next to your blocks. It only reads them.",
        )
        .to_owned(),
        request_button: t("Allow calendar access…").to_owned(),
        denied_explanation: t(
            "Calendar access is off. Turn it on in System Settings › Privacy & Security › Calendars.",
        )
        .to_owned(),
        denied_button: t("Open System Settings").to_owned(),
    }
}

/// Case-insensitive order, ties broken by the exact text.
fn sort_key(text: &str) -> (String, String) {
    (text.to_lowercase(), text.to_owned())
}

/// The section for `available` under `prefs`: a calendar is new when `prefs`
/// does not know it, or when it is in `fresh` (offered for the first time by
/// this read, though `prefs` already records it as known).
fn settings_view(
    prefs: &CalendarPrefs,
    available: &[AvailableCalendar],
    fresh: &[CalendarRef],
) -> CalendarSettingsView {
    let mut groups: Vec<CalendarSettingsGroup> = Vec::new();
    for item in available {
        let row = CalendarSettingsRow {
            calendar: item.calendar.clone(),
            color: item.color.clone(),
            on: prefs.is_enabled(&item.calendar),
            new: fresh.contains(&item.calendar) || !prefs.is_known(&item.calendar),
        };
        match groups
            .iter_mut()
            .find(|group| group.account == item.calendar.account)
        {
            Some(group) => group.calendars.push(row),
            None => groups.push(CalendarSettingsGroup {
                account: item.calendar.account.clone(),
                calendars: vec![row],
            }),
        }
    }
    groups.sort_by_cached_key(|group| sort_key(&group.account));
    for group in &mut groups {
        group
            .calendars
            .sort_by_cached_key(|row| sort_key(&row.calendar.title));
    }
    CalendarSettingsView {
        groups,
        show_all_day: prefs.show_all_day,
        show_declined: prefs.show_declined,
        labels: calendar_settings_labels(),
    }
}

impl Shell {
    /// Opens the Calendar section over the calendars on this Mac.
    ///
    /// Refreshes stored ids that changed, marks calendars never offered
    /// before as new (they start off), then records every listed calendar as
    /// known, in one write when anything changed. The list is kept for the
    /// switches' answers.
    pub fn calendar_settings(&mut self, available: Vec<AvailableCalendar>) -> CalendarSettingsView {
        self.calendars = available;
        let Some(controller) = &self.controller else {
            return settings_view(&CalendarPrefs::default(), &self.calendars, &[]);
        };
        let mut prefs = controller.calendar_prefs().clone();
        let refs: Vec<CalendarRef> = self
            .calendars
            .iter()
            .map(|item| item.calendar.clone())
            .collect();
        let mut changed = prefs.reconcile(&refs);
        // Known by exact id before the view reads `on`, so a new calendar
        // sharing a stored one's account and title is not taken for it.
        let fresh: Vec<CalendarRef> = refs
            .into_iter()
            .filter(|calendar| !prefs.is_known(calendar))
            .collect();
        prefs.known.extend(fresh.iter().cloned());
        changed |= !fresh.is_empty();
        let view = settings_view(&prefs, &self.calendars, &fresh);
        if changed {
            self.write_calendar_prefs(prefs);
        }
        view
    }

    /// Turns `calendar`'s events on or off.
    pub fn set_calendar_enabled(
        &mut self,
        calendar: &CalendarRef,
        on: bool,
    ) -> CalendarSettingsView {
        self.update_calendar_prefs(|prefs| prefs.set_enabled(calendar, on))
    }

    /// The "Show all-day events" switch.
    pub fn set_calendar_show_all_day(&mut self, on: bool) -> CalendarSettingsView {
        self.update_calendar_prefs(|prefs| prefs.show_all_day = on)
    }

    /// The "Show events I declined" switch.
    pub fn set_calendar_show_declined(&mut self, on: bool) -> CalendarSettingsView {
        self.update_calendar_prefs(|prefs| prefs.show_declined = on)
    }

    /// Applies `change` to the stored preferences, writes them, and answers
    /// with the section over the last listed calendars.
    fn update_calendar_prefs(
        &mut self,
        change: impl FnOnce(&mut CalendarPrefs),
    ) -> CalendarSettingsView {
        if let Some(controller) = &self.controller {
            let mut prefs = controller.calendar_prefs().clone();
            change(&mut prefs);
            self.write_calendar_prefs(prefs);
        }
        match &self.controller {
            Some(controller) => settings_view(controller.calendar_prefs(), &self.calendars, &[]),
            None => settings_view(&CalendarPrefs::default(), &self.calendars, &[]),
        }
    }

    /// Stores `prefs` and rebuilds the open Day. A refused write leaves the
    /// stored preferences as they were, which the next view shows.
    fn write_calendar_prefs(&mut self, prefs: CalendarPrefs) {
        let Some(controller) = self.controller.as_mut() else {
            return;
        };
        if let Err(error) = controller.dispatch(Command::SetCalendarPrefs(prefs)) {
            eprintln!("tally: could not save the calendar settings: {error}");
            return;
        }
        self.refresh_day_display();
    }
}

#[cfg(test)]
#[path = "calendar_tests.rs"]
mod tests;
