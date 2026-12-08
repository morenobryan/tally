#![allow(clippy::unwrap_used, reason = "tests")]

use std::time::Instant;

use jiff::ToSpan as _;
use jiff::tz::TimeZone;
use tally_core::test_support::date;
use tally_core::{CalendarEvent, CalendarPrefs, CalendarRef, Command, LocalDate, Timestamp};

use super::*;
use crate::shell::{AppMode, Shell};
use crate::test_support::{MovableClock, wake_app_with};

/// Tuesday 2026-11-24.
fn tuesday() -> LocalDate {
    date(2026, 11, 24)
}

fn app() -> (Shell, tempfile::TempDir) {
    wake_app_with(
        MovableClock::at(tuesday()),
        tuesday(),
        AppMode::List,
        Vec::new(),
        Vec::new(),
    )
}

fn calendar(id: &str, account: &str, title: &str) -> CalendarRef {
    CalendarRef {
        id: id.into(),
        account: account.into(),
        title: title.into(),
    }
}

fn available(calendar: &CalendarRef, color: &str) -> AvailableCalendar {
    AvailableCalendar {
        calendar: calendar.clone(),
        color: color.into(),
    }
}

/// Local midnight starting `day` in the system zone, as the shell reads it.
fn midnight(day: LocalDate) -> Timestamp {
    day.at(0, 0, 0, 0)
        .to_zoned_datetime(TimeZone::system())
        .unwrap()
        .timestamp()
}

fn all_day_event(calendar: &CalendarRef, day: LocalDate, title: &str) -> CalendarEvent {
    CalendarEvent {
        calendar: calendar.clone(),
        calendar_color: "#3366CC".into(),
        title: title.into(),
        start: midnight(day),
        end: midnight(day.saturating_add(1.day())),
        all_day: true,
        declined: false,
    }
}

fn prefs(app: &Shell) -> CalendarPrefs {
    app.controller.as_ref().unwrap().calendar_prefs().clone()
}

fn enable(app: &mut Shell, calendar: &CalendarRef) {
    let mut prefs = prefs(app);
    prefs.set_enabled(calendar, true);
    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::SetCalendarPrefs(prefs))
        .unwrap();
}

#[test]
fn stale_calendar_events_are_ignored() {
    let (mut app, _dir) = app();
    let work = calendar("work", "me@example.com", "Work");
    enable(&mut app, &work);
    app.show_day_at(tuesday());
    let monday = date(2026, 11, 23);
    assert!(!app.set_day_calendar_events(monday, vec![all_day_event(&work, monday, "Old")]));
    app.set_calendar_show_all_day(true);
    assert_eq!(app.day.timeline.all_day, Vec::<String>::new());
    assert_eq!(app.day.timeline.gap_events, []);
}

#[test]
fn accepted_events_keep_the_day_notice() {
    let (mut app, _dir) = app();
    let work = calendar("work", "me@example.com", "Work");
    enable(&mut app, &work);
    app.show_day_at(tuesday());
    app.set_day_notice(Some("Template notice".into()));
    let mut event = all_day_event(&work, tuesday(), "Standup");
    event.all_day = false;
    event.end = event.start.saturating_add(30.minutes()).unwrap();
    assert!(app.set_day_calendar_events(tuesday(), vec![event]));
    assert_eq!(app.day.timeline.gap_events.len(), 1, "refreshed");
    assert_eq!(app.day.notice.as_deref(), Some("Template notice"));
}

#[test]
fn settings_snapshot_marks_unseen_calendars_new_then_known() {
    let (mut app, _dir) = app();
    let work = calendar("work", "me@example.com", "Work");
    let home = calendar("home", "iCloud", "Home");
    let birthdays = calendar("bday", "iCloud", "Birthdays");
    let list = vec![
        available(&work, "#3366CC"),
        available(&home, "#FF0000"),
        available(&birthdays, "#00FF00"),
    ];

    let first = app.calendar_settings(list.clone());
    let accounts: Vec<&str> = first.groups.iter().map(|g| g.account.as_str()).collect();
    assert_eq!(accounts, ["iCloud", "me@example.com"], "account order");
    let icloud: Vec<&str> = first.groups[0]
        .calendars
        .iter()
        .map(|row| row.calendar.title.as_str())
        .collect();
    assert_eq!(icloud, ["Birthdays", "Home"], "title order");
    assert_eq!(first.groups[0].calendars[1].color, "#FF0000");
    for row in first.groups.iter().flat_map(|g| &g.calendars) {
        assert!(row.new, "{} is unseen", row.calendar.title);
        assert!(!row.on, "{} starts off", row.calendar.title);
    }
    assert!(!first.show_all_day);
    assert!(!first.show_declined);
    assert_eq!(first.labels.title, "Calendar");
    assert_eq!(prefs(&app).known.len(), 3, "every listed calendar is known");
    assert_eq!(prefs(&app).enabled, []);

    let second = app.calendar_settings(list);
    assert!(
        second
            .groups
            .iter()
            .flat_map(|g| &g.calendars)
            .all(|row| !row.new)
    );
}

#[test]
fn settings_snapshot_updates_a_changed_id() {
    let (mut app, _dir) = app();
    let old = calendar("old-id", "Exchange", "Team");
    enable(&mut app, &old);
    let mut stored = prefs(&app);
    stored.known.push(old.clone());
    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::SetCalendarPrefs(stored))
        .unwrap();

    let renamed = calendar("new-id", "Exchange", "Team");
    let view = app.calendar_settings(vec![available(&renamed, "#123456")]);
    let row = &view.groups[0].calendars[0];
    assert!(row.on, "matched by account and title");
    assert!(!row.new);
    assert_eq!(row.calendar.id, "new-id");
    assert_eq!(
        prefs(&app).enabled,
        std::slice::from_ref(&renamed),
        "stored id updated"
    );
    assert_eq!(prefs(&app).known, [renamed]);
}

#[test]
fn settings_snapshot_keeps_a_same_title_calendar_apart() {
    let (mut app, _dir) = app();
    let first = calendar("first", "iCloud", "Work");
    enable(&mut app, &first);
    let mut stored = prefs(&app);
    stored.known.push(first.clone());
    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::SetCalendarPrefs(stored))
        .unwrap();

    let second = calendar("second", "iCloud", "Work");
    let view = app.calendar_settings(vec![
        available(&first, "#112233"),
        available(&second, "#445566"),
    ]);
    let rows = &view.groups[0].calendars;
    let row = |id: &str| rows.iter().find(|r| r.calendar.id == id).unwrap();
    assert!(row("first").on && !row("first").new);
    assert!(!row("second").on, "the other Work calendar stays off");
    assert!(row("second").new, "and is offered as new");
    assert_eq!(prefs(&app).enabled, std::slice::from_ref(&first));
    assert_eq!(prefs(&app).known, [first, second]);
}

#[test]
fn toggling_a_switch_refreshes_the_day() {
    let (mut app, _dir) = app();
    let work = calendar("work", "me@example.com", "Work");
    app.calendar_settings(vec![available(&work, "#3366CC")]);
    app.show_day_at(tuesday());
    assert!(
        app.set_day_calendar_events(tuesday(), vec![all_day_event(&work, tuesday(), "Offsite")])
    );

    let view = app.set_calendar_enabled(&work, true);
    assert!(view.groups[0].calendars[0].on);
    assert!(
        !view.groups[0].calendars[0].new,
        "known since the first read"
    );
    assert_eq!(
        app.day.timeline.all_day,
        Vec::<String>::new(),
        "all-day is off"
    );

    let view = app.set_calendar_show_all_day(true);
    assert!(view.show_all_day);
    assert_eq!(app.day.timeline.all_day, ["Offsite"]);

    let view = app.set_calendar_show_declined(true);
    assert!(view.show_declined);
    assert!(prefs(&app).show_declined);

    app.set_calendar_enabled(&work, false);
    assert_eq!(app.day.timeline.all_day, Vec::<String>::new());
}

#[test]
fn startup_seeds_stored_calendar_prefs() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tally.db");
    let keys = tally_store::StaticKeyProvider::none();
    let mut app = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    let work = calendar("work", "me@example.com", "Work");
    let stored = CalendarPrefs {
        enabled: vec![work.clone()],
        known: vec![work],
        show_all_day: true,
        show_declined: false,
    };
    app.controller
        .as_mut()
        .unwrap()
        .dispatch(Command::SetCalendarPrefs(stored.clone()))
        .unwrap();
    let lock = app.close_for_quit();
    drop(lock);

    let reopened = Shell::load_from(&path, &keys, None, Instant::now()).unwrap();
    assert_eq!(prefs(&reopened), stored);
}
