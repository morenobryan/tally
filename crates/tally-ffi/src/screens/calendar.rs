//! The bridge for the Settings window's Calendar section
//! (`tally_shell::screens::calendar`) and the calendar events the app reads
//! for the Day screen.
//!
//! - [`calendar_settings`](TallySession::calendar_settings) is
//!   `Shell::calendar_settings`: the window passes the calendars on this Mac
//!   each time it opens; calendars never offered before come back `new`.
//! - The three setters write the preferences and answer with the whole
//!   section over the list the last `calendar_settings` call passed.
//! - [`event`] turns a [`CalendarEventInput`] into the core event that
//!   `day_set_calendar_events` hands to the shell.

use tally_core::{CalendarEvent, CalendarRef, Timestamp};
use tally_shell::screens::calendar::{
    AvailableCalendar, CalendarSettingsLabels, CalendarSettingsView, calendar_settings_labels,
};

use crate::session::TallySession;

/// A calendar on this Mac, as `EventKit` lists it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarInfo {
    /// `calendarIdentifier`.
    pub id: String,
    /// The account (source) title.
    pub account: String,
    /// The calendar's title.
    pub title: String,
    /// Its colour as sRGB `#RRGGBB`.
    pub color: String,
}

impl CalendarInfo {
    fn calendar(&self) -> CalendarRef {
        CalendarRef {
            id: self.id.clone(),
            account: self.account.clone(),
            title: self.title.clone(),
        }
    }
}

/// One event `EventKit` returned for the open day.
#[allow(clippy::struct_field_names, reason = "mirrors the Swift side")]
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarEventInput {
    /// Its calendar's `calendarIdentifier`.
    pub calendar_id: String,
    /// Its calendar's account (source) title.
    pub calendar_account: String,
    /// Its calendar's title.
    pub calendar_title: String,
    /// Its calendar's colour as sRGB `#RRGGBB`.
    pub calendar_color: String,
    /// The event's title.
    pub title: String,
    /// First instant, in seconds since the Unix epoch.
    pub start_epoch_s: i64,
    /// One past the last instant, in seconds since the Unix epoch.
    pub end_epoch_s: i64,
    /// An all-day event.
    pub all_day: bool,
    /// The person declined it.
    pub declined: bool,
}

/// The core event for `input`, or `None` when either instant is out of range.
pub(crate) fn event(input: CalendarEventInput) -> Option<CalendarEvent> {
    let start = Timestamp::from_second(input.start_epoch_s).ok()?;
    let end = Timestamp::from_second(input.end_epoch_s).ok()?;
    Some(CalendarEvent {
        calendar: CalendarRef {
            id: input.calendar_id,
            account: input.calendar_account,
            title: input.calendar_title,
        },
        calendar_color: input.calendar_color,
        title: input.title,
        start,
        end,
        all_day: input.all_day,
        declined: input.declined,
    })
}

/// One calendar's checkbox.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarRow {
    /// `calendarIdentifier`, as last seen.
    pub id: String,
    /// The calendar's title.
    pub title: String,
    /// Its colour as `#RRGGBB`.
    pub color: String,
    /// Its events show on the Day screen.
    pub on: bool,
    /// Tally had not offered it before this read: show the "New" tag.
    pub new: bool,
}

/// The calendars of one account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarGroup {
    /// The account (source) title.
    pub account: String,
    /// Its calendars in title order.
    pub calendars: Vec<CalendarRow>,
}

/// The section's text, translated.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarSettingsText {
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
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CalendarSettingsSnapshot {
    /// Accounts in name order.
    pub groups: Vec<CalendarGroup>,
    /// Whether all-day events show.
    pub show_all_day: bool,
    /// Whether declined events show.
    pub show_declined: bool,
    /// The section's text.
    pub labels: CalendarSettingsText,
}

fn text(labels: CalendarSettingsLabels) -> CalendarSettingsText {
    CalendarSettingsText {
        title: labels.title,
        show_all_day: labels.show_all_day,
        show_declined: labels.show_declined,
        new: labels.new,
        footnote: labels.footnote,
        request_explanation: labels.request_explanation,
        request_button: labels.request_button,
        denied_explanation: labels.denied_explanation,
        denied_button: labels.denied_button,
    }
}

fn snapshot(view: CalendarSettingsView) -> CalendarSettingsSnapshot {
    CalendarSettingsSnapshot {
        groups: view
            .groups
            .into_iter()
            .map(|group| CalendarGroup {
                account: group.account,
                calendars: group
                    .calendars
                    .into_iter()
                    .map(|row| CalendarRow {
                        id: row.calendar.id,
                        title: row.calendar.title,
                        color: row.color,
                        on: row.on,
                        new: row.new,
                    })
                    .collect(),
            })
            .collect(),
        show_all_day: view.show_all_day,
        show_declined: view.show_declined,
        labels: text(view.labels),
    }
}

/// The section returned when the worker has stopped: no calendars.
fn stopped_snapshot() -> CalendarSettingsSnapshot {
    CalendarSettingsSnapshot {
        groups: Vec::new(),
        show_all_day: false,
        show_declined: false,
        labels: text(calendar_settings_labels()),
    }
}

// `UniFFI` passes records by value; `#[must_use]` means nothing to Swift.
#[allow(clippy::needless_pass_by_value, clippy::must_use_candidate)]
#[uniffi::export]
impl TallySession {
    /// Opens the Calendar section over `calendars`, the calendars on this
    /// Mac. Each one not offered before comes back `new` and off, and is
    /// known from then on.
    pub fn calendar_settings(&self, calendars: Vec<CalendarInfo>) -> CalendarSettingsSnapshot {
        self.run(move |state| {
            let available = calendars
                .into_iter()
                .map(|info| AvailableCalendar {
                    calendar: info.calendar(),
                    color: info.color,
                })
                .collect();
            snapshot(state.shell.calendar_settings(available))
        })
        .unwrap_or_else(stopped_snapshot)
    }

    /// Turns `calendar`'s events on or off on the Day screen.
    pub fn calendar_set_enabled(
        &self,
        calendar: CalendarInfo,
        on: bool,
    ) -> CalendarSettingsSnapshot {
        self.run(move |state| snapshot(state.shell.set_calendar_enabled(&calendar.calendar(), on)))
            .unwrap_or_else(stopped_snapshot)
    }

    /// The "Show all-day events" switch.
    pub fn calendar_set_show_all_day(&self, on: bool) -> CalendarSettingsSnapshot {
        self.run(move |state| snapshot(state.shell.set_calendar_show_all_day(on)))
            .unwrap_or_else(stopped_snapshot)
    }

    /// The "Show events I declined" switch.
    pub fn calendar_set_show_declined(&self, on: bool) -> CalendarSettingsSnapshot {
        self.run(move |state| snapshot(state.shell.set_calendar_show_declined(on)))
            .unwrap_or_else(stopped_snapshot)
    }
}

#[cfg(test)]
#[path = "calendar_tests.rs"]
mod tests;
