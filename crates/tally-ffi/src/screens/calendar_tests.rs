//! Tests for the Calendar settings exports, driven through [`TallySession`]
//! over a seeded temporary dev vault.

use super::*;
use crate::session::tests::open_seeded;

fn info(id: &str, account: &str, title: &str, color: &str) -> CalendarInfo {
    CalendarInfo {
        id: id.to_owned(),
        account: account.to_owned(),
        title: title.to_owned(),
        color: color.to_owned(),
    }
}

#[test]
fn calendar_settings_lists_groups_and_flags_new_calendars() {
    let (_temp, session) = open_seeded(10);
    let work = info("work", "me@example.com", "Work", "#3366CC");
    let home = info("home", "iCloud", "Home", "#FF0000");

    let first = session.calendar_settings(vec![work.clone(), home.clone()]);
    assert_eq!(
        first.groups,
        [
            CalendarGroup {
                account: "iCloud".to_owned(),
                calendars: vec![CalendarRow {
                    id: "home".to_owned(),
                    title: "Home".to_owned(),
                    color: "#FF0000".to_owned(),
                    on: false,
                    new: true,
                }],
            },
            CalendarGroup {
                account: "me@example.com".to_owned(),
                calendars: vec![CalendarRow {
                    id: "work".to_owned(),
                    title: "Work".to_owned(),
                    color: "#3366CC".to_owned(),
                    on: false,
                    new: true,
                }],
            },
        ]
    );
    assert_eq!(first.labels.title, "Calendar");
    assert_eq!(first.labels.request_button, "Allow calendar access…");
    assert_eq!(first.labels.denied_button, "Open System Settings");

    let toggled = session.calendar_set_enabled(work, true);
    let work_row = &toggled.groups[1].calendars[0];
    assert!(work_row.on);
    assert!(!work_row.new, "known since the first read");
    assert_eq!(toggled.groups[0].calendars[0].color, "#FF0000", "list kept");

    assert!(session.calendar_set_show_all_day(true).show_all_day);
    let last = session.calendar_set_show_declined(true);
    assert!(last.show_all_day);
    assert!(last.show_declined);

    let again = session.calendar_settings(vec![home]);
    assert_eq!(again.groups.len(), 1);
    assert!(!again.groups[0].calendars[0].new);
}
