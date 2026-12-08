//! Read-only calendar events shown on the Day screen: the user's calendar
//! preferences and the placement of events against the day's blocks.

use jiff::ToSpan as _;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::day::{Block, BlockId};
use crate::time::{LocalDate, Timestamp};

/// Settings key under which [`CalendarPrefs`] are stored.
pub const CALENDAR_PREFS_KEY: &str = "calendar_prefs";

/// Minutes in a civil day.
const DAY_MINUTES: u16 = 1440;

/// A calendar on the user's machine, identified by id or by account and title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarRef {
    /// Platform identifier; may change when the calendar is re-synced.
    pub id: String,
    /// Account the calendar belongs to.
    pub account: String,
    /// Display title.
    pub title: String,
}

impl CalendarRef {
    /// Whether `self` and `other` have the same account and title.
    fn same_name(&self, other: &Self) -> bool {
        self.account == other.account && self.title == other.title
    }
}

/// One event from a calendar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarEvent {
    /// Calendar the event belongs to.
    pub calendar: CalendarRef,
    /// Calendar colour as `#RRGGBB`.
    pub calendar_color: String,
    /// Event title.
    pub title: String,
    /// First instant of the event.
    pub start: Timestamp,
    /// One past the last instant of the event.
    pub end: Timestamp,
    /// Whether the event is an all-day event.
    pub all_day: bool,
    /// Whether the user declined the event.
    pub declined: bool,
}

/// Which calendars and kinds of events the user wants to see.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarPrefs {
    /// Calendars switched on.
    pub enabled: Vec<CalendarRef>,
    /// Calendars the user has already been offered, on or off.
    pub known: Vec<CalendarRef>,
    /// Whether all-day events are shown.
    pub show_all_day: bool,
    /// Whether declined events are shown.
    pub show_declined: bool,
}

impl CalendarPrefs {
    /// Parses stored preferences; missing, empty, or invalid input yields the
    /// default (everything off).
    #[must_use]
    pub fn parse(stored: Option<&str>) -> Self {
        stored
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default()
    }

    /// Serialises the preferences for storage.
    #[must_use]
    pub fn to_stored(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Whether any stored entry, enabled or known, has `calendar`'s own id.
    fn stores_id(&self, calendar: &CalendarRef) -> bool {
        self.enabled
            .iter()
            .chain(&self.known)
            .any(|c| c.id == calendar.id)
    }

    /// Whether `stored` names `calendar`: the same id, or else (when no
    /// stored entry has `calendar`'s id, so its id may have changed) the
    /// same account and title. Two calendars sharing a title in one account
    /// stay apart once each is stored under its own id.
    fn names(&self, stored: &CalendarRef, calendar: &CalendarRef) -> bool {
        if stored.id == calendar.id {
            return true;
        }
        !self.stores_id(calendar) && stored.same_name(calendar)
    }

    /// Whether `calendar` is switched on.
    #[must_use]
    pub fn is_enabled(&self, calendar: &CalendarRef) -> bool {
        self.enabled.iter().any(|c| self.names(c, calendar))
    }

    /// Whether `calendar` has already been offered to the user, by exact id.
    /// Callers [`reconcile`](Self::reconcile) first, which refreshes ids that
    /// changed; a same-title calendar in the same account is still new.
    #[must_use]
    pub fn is_known(&self, calendar: &CalendarRef) -> bool {
        self.known.iter().any(|c| c.id == calendar.id)
    }

    /// Switches `calendar` on or off.
    pub fn set_enabled(&mut self, calendar: &CalendarRef, on: bool) {
        if on {
            if !self.is_enabled(calendar) {
                self.enabled.push(calendar.clone());
            }
        } else {
            let by_name = !self.stores_id(calendar);
            self.enabled
                .retain(|c| c.id != calendar.id && !(by_name && c.same_name(calendar)));
        }
    }

    /// Refreshes stored ids from `available` for calendars matched only by
    /// account and title. Returns whether anything changed. Never adds
    /// calendars to `known`.
    pub fn reconcile(&mut self, available: &[CalendarRef]) -> bool {
        let mut changed = false;
        for stored in self.enabled.iter_mut().chain(self.known.iter_mut()) {
            let renamed = available.iter().find(|a| {
                a.id != stored.id && a.account == stored.account && a.title == stored.title
            });
            let exact = available.iter().any(|a| a.id == stored.id);
            if let (Some(found), false) = (renamed, exact) {
                stored.id.clone_from(&found.id);
                changed = true;
            }
        }
        changed
    }

    /// Whether `event` should be shown under these preferences.
    #[must_use]
    pub fn visible(&self, event: &CalendarEvent) -> bool {
        self.is_enabled(&event.calendar)
            && (!event.declined || self.show_declined)
            && (!event.all_day || self.show_all_day)
    }
}

/// An event clamped to one day, as minutes from local midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// Index into the `events` slice passed to [`place`].
    pub event: usize,
    /// First minute of the event on the day, `0..=1440`.
    pub start_min: u16,
    /// One past the last minute of the event on the day, `0..=1440`.
    pub end_min: u16,
}

/// Where a day's events land relative to its blocks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DayEvents {
    /// Placements per block, only for blocks with at least one, in block start order.
    pub by_block: Vec<(BlockId, Vec<Placement>)>,
    /// Timed events that overlap no block.
    pub gaps: Vec<Placement>,
    /// Indices of all-day events overlapping the day.
    pub all_day: Vec<usize>,
}

/// Wall-clock minutes of `ts` in `zone`, clamped to `date`: 0 before the day,
/// 1440 after it.
fn minute_on(ts: Timestamp, date: LocalDate, zone: &TimeZone) -> u16 {
    let zoned = ts.to_zoned_datetime(zone.clone());
    let day = zoned.date();
    match day.cmp(&date) {
        std::cmp::Ordering::Less => 0,
        std::cmp::Ordering::Greater => DAY_MINUTES,
        std::cmp::Ordering::Equal => {
            let minutes = i32::from(zoned.hour()) * 60 + i32::from(zoned.minute());
            u16::try_from(minutes).unwrap_or(DAY_MINUTES)
        }
    }
}

/// Places `events` on `date` in `zone` against that date's `blocks`.
///
/// Events are considered in start order (ties: end, then title). A timed
/// event goes to every block it overlaps (half-open), or to `gaps` if none.
/// All-day events are listed separately.
#[must_use]
pub fn place(
    events: &[CalendarEvent],
    blocks: &[Block],
    date: LocalDate,
    zone: &TimeZone,
) -> DayEvents {
    let mut order: Vec<(usize, &CalendarEvent)> = events.iter().enumerate().collect();
    order.sort_by(|(_, a), (_, b)| (a.start, a.end, &a.title).cmp(&(b.start, b.end, &b.title)));

    let mut day_blocks: Vec<&Block> = blocks.iter().filter(|b| b.date == date).collect();
    day_blocks.sort_by_key(|b| (b.start_min, b.end_min));

    let bounds = date
        .at(0, 0, 0, 0)
        .to_zoned_datetime(zone.clone())
        .ok()
        .zip(
            date.saturating_add(1.day())
                .at(0, 0, 0, 0)
                .to_zoned_datetime(zone.clone())
                .ok(),
        )
        .map(|(s, e)| (s.timestamp(), e.timestamp()));

    let mut result = DayEvents::default();
    let mut per_block: Vec<Vec<Placement>> = vec![Vec::new(); day_blocks.len()];

    for (index, event) in order {
        if event.all_day {
            if bounds
                .is_some_and(|(day_start, day_end)| event.start < day_end && day_start < event.end)
            {
                result.all_day.push(index);
            }
            continue;
        }
        let start_min = minute_on(event.start, date, zone);
        let mut end_min = minute_on(event.end, date, zone);
        // On a fall-back day the repeated hour can map a real interval to an
        // empty or reversed wall-clock range; keep it at least a minute long.
        let on_day = bounds
            .is_some_and(|(day_start, day_end)| event.start < day_end && day_start < event.end);
        if on_day && event.start < event.end && start_min < DAY_MINUTES {
            end_min = end_min.max(start_min + 1);
        }
        if start_min >= end_min {
            continue;
        }
        let placement = Placement {
            event: index,
            start_min,
            end_min,
        };
        let mut placed = false;
        for (slot, block) in per_block.iter_mut().zip(&day_blocks) {
            if block.start_min < end_min && start_min < block.end_min {
                slot.push(placement);
                placed = true;
            }
        }
        if !placed {
            result.gaps.push(placement);
        }
    }

    result.by_block = day_blocks
        .iter()
        .zip(per_block)
        .filter(|(_, placements)| !placements.is_empty())
        .map(|(block, placements)| (block.id, placements))
        .collect();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day::{BlockKind, Flexibility};

    const DAY: &str = "2026-12-08";

    fn date() -> LocalDate {
        DAY.parse().unwrap()
    }

    fn ts(day: &str, hm: &str) -> Timestamp {
        format!("{day}T{hm}:00Z").parse().unwrap()
    }

    fn cal(id: &str, account: &str, title: &str) -> CalendarRef {
        CalendarRef {
            id: id.into(),
            account: account.into(),
            title: title.into(),
        }
    }

    fn event(start: Timestamp, end: Timestamp) -> CalendarEvent {
        CalendarEvent {
            calendar: cal("a", "G", "Work"),
            calendar_color: "#112233".into(),
            title: "Event".into(),
            start,
            end,
            all_day: false,
            declined: false,
        }
    }

    fn ev(start: &str, end: &str) -> CalendarEvent {
        event(ts(DAY, start), ts(DAY, end))
    }

    fn blk_on(day: LocalDate, start: &str, end: &str) -> Block {
        let mins = |hm: &str| {
            let (h, m) = hm.split_once(':').unwrap();
            h.parse::<u16>().unwrap() * 60 + m.parse::<u16>().unwrap()
        };
        Block::new(
            day,
            mins(start),
            mins(end),
            BlockKind::Admin,
            Flexibility::Committed,
            Timestamp::UNIX_EPOCH,
        )
        .unwrap()
    }

    fn blk(start: &str, end: &str) -> Block {
        blk_on(date(), start, end)
    }

    fn p(event: usize, start_min: u16, end_min: u16) -> Placement {
        Placement {
            event,
            start_min,
            end_min,
        }
    }

    #[test]
    fn place_puts_an_event_inside_the_block_it_overlaps() {
        let b1 = blk("09:00", "11:30");
        let out = place(
            &[ev("10:00", "10:30")],
            std::slice::from_ref(&b1),
            date(),
            &TimeZone::UTC,
        );
        assert_eq!(out.by_block, vec![(b1.id, vec![p(0, 600, 630)])]);
        assert_eq!(out.gaps.len(), 0);
    }

    #[test]
    fn place_puts_a_spanning_event_in_both_blocks() {
        let b1 = blk("11:30", "12:30");
        let b2 = blk("12:45", "14:00");
        let out = place(
            &[ev("12:00", "13:00")],
            &[b2.clone(), b1.clone()],
            date(),
            &TimeZone::UTC,
        );
        assert_eq!(
            out.by_block,
            vec![(b1.id, vec![p(0, 720, 780)]), (b2.id, vec![p(0, 720, 780)])]
        );
        assert_eq!(out.gaps.len(), 0);
    }

    #[test]
    fn place_sends_an_event_outside_every_block_to_gaps() {
        let out = place(
            &[ev("13:00", "13:30")],
            &[blk("09:00", "11:30")],
            date(),
            &TimeZone::UTC,
        );
        assert_eq!(out.gaps, vec![p(0, 780, 810)]);
        assert_eq!(out.by_block.len(), 0);
    }

    #[test]
    fn place_treats_touching_edges_as_not_overlapping() {
        let out = place(
            &[ev("08:00", "09:00")],
            &[blk("09:00", "10:00")],
            date(),
            &TimeZone::UTC,
        );
        assert_eq!(out.gaps, vec![p(0, 480, 540)]);
        assert_eq!(out.by_block.len(), 0);
    }

    #[test]
    fn place_clamps_an_event_from_the_previous_day() {
        let e = event(ts("2026-12-07", "23:00"), ts(DAY, "00:30"));
        let out = place(&[e], &[], date(), &TimeZone::UTC);
        assert_eq!(out.gaps, vec![p(0, 0, 30)]);
    }

    #[test]
    fn place_clamps_an_event_into_the_next_day() {
        let e = event(ts(DAY, "23:30"), ts("2026-12-09", "01:00"));
        let out = place(&[e], &[], date(), &TimeZone::UTC);
        assert_eq!(out.gaps, vec![p(0, 1410, 1440)]);
    }

    #[test]
    fn place_drops_zero_length_and_other_day_events() {
        let zero = ev("10:00", "10:00");
        let before = event(ts("2026-12-07", "10:00"), ts("2026-12-07", "11:00"));
        let ends_at_midnight = event(ts("2026-12-07", "23:00"), ts(DAY, "00:00"));
        let after = event(ts("2026-12-09", "10:00"), ts("2026-12-09", "11:00"));
        let out = place(
            &[zero, before, ends_at_midnight, after],
            &[],
            date(),
            &TimeZone::UTC,
        );
        assert_eq!(out, DayEvents::default());
    }

    #[test]
    fn place_uses_wall_clock_minutes_on_a_dst_day() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let day: LocalDate = "2026-11-01".parse().unwrap();
        // Clocks fall back at 02:00 local; 09:00 EST is 14:00Z.
        let e = event(ts("2026-11-01", "14:00"), ts("2026-11-01", "15:00"));
        let out = place(&[e], &[], day, &zone);
        assert_eq!(out.gaps, vec![p(0, 540, 600)]);
    }

    #[test]
    fn place_keeps_an_event_inside_the_repeated_dst_hour() {
        let zone = TimeZone::get("America/New_York").unwrap();
        let day: LocalDate = "2026-11-01".parse().unwrap();
        // 01:30 EDT (05:30Z) to 01:30 EST (06:30Z): an hour long, the same wall clock.
        let e = event(ts("2026-11-01", "05:30"), ts("2026-11-01", "06:30"));
        let out = place(&[e], &[], day, &zone);
        assert_eq!(out.gaps, vec![p(0, 90, 91)]);
    }

    #[test]
    fn place_lists_all_day_events_separately() {
        let mut all_day = event(ts(DAY, "00:00"), ts("2026-12-09", "00:00"));
        all_day.all_day = true;
        let mut elsewhere = event(ts("2026-12-09", "00:00"), ts("2026-12-10", "00:00"));
        elsewhere.all_day = true;
        let out = place(
            &[all_day, elsewhere],
            &[blk("00:00", "23:00")],
            date(),
            &TimeZone::UTC,
        );
        assert_eq!(out.all_day, vec![0]);
        assert_eq!(out.by_block.len(), 0);
        assert_eq!(out.gaps.len(), 0);
    }

    #[test]
    fn place_ignores_blocks_on_other_dates() {
        let other = blk_on("2026-12-09".parse().unwrap(), "09:00", "11:00");
        let out = place(&[ev("10:00", "10:30")], &[other], date(), &TimeZone::UTC);
        assert_eq!(out.gaps, vec![p(0, 600, 630)]);
        assert_eq!(out.by_block.len(), 0);
    }

    #[test]
    fn prefs_parse_missing_or_garbage_as_all_off() {
        assert_eq!(CalendarPrefs::parse(None), CalendarPrefs::default());
        assert_eq!(CalendarPrefs::parse(Some("")), CalendarPrefs::default());
        assert_eq!(CalendarPrefs::parse(Some("{")), CalendarPrefs::default());
    }

    #[test]
    fn prefs_parse_keeps_fields_when_one_is_missing() {
        let prefs = CalendarPrefs::parse(Some(r#"{"show_all_day": true}"#));
        assert!(prefs.show_all_day);
        assert_eq!(
            prefs,
            CalendarPrefs {
                show_all_day: true,
                ..CalendarPrefs::default()
            }
        );
    }

    #[test]
    fn prefs_round_trip() {
        let prefs = CalendarPrefs {
            enabled: vec![cal("a", "G", "Work")],
            known: vec![cal("a", "G", "Work"), cal("b", "I", "Home")],
            show_all_day: true,
            show_declined: false,
        };
        assert_eq!(CalendarPrefs::parse(Some(&prefs.to_stored())), prefs);
    }

    #[test]
    fn prefs_match_a_renamed_id_by_account_and_title() {
        let mut prefs = CalendarPrefs::default();
        prefs.set_enabled(&cal("a", "G", "Work"), true);
        assert!(prefs.is_enabled(&cal("b", "G", "Work")));
        assert!(!prefs.is_enabled(&cal("b", "G", "Home")));
        assert!(!prefs.is_known(&cal("a", "G", "Work")));
        prefs.set_enabled(&cal("b", "G", "Work"), false);
        assert_eq!(prefs.enabled.len(), 0);
    }

    #[test]
    fn prefs_keep_same_title_calendars_in_one_account_apart() {
        let first = cal("a", "G", "Work");
        let second = cal("b", "G", "Work");
        let mut prefs = CalendarPrefs {
            known: vec![first.clone(), second.clone()],
            ..CalendarPrefs::default()
        };
        prefs.set_enabled(&first, true);
        assert!(prefs.is_enabled(&first));
        assert!(
            !prefs.is_enabled(&second),
            "enabling one leaves the other off"
        );

        prefs.set_enabled(&second, true);
        prefs.set_enabled(&first, false);
        assert!(!prefs.is_enabled(&first));
        assert!(
            prefs.is_enabled(&second),
            "unchecking one leaves the other on"
        );
        assert_eq!(prefs.enabled, [second]);
    }

    #[test]
    fn prefs_a_same_title_calendar_is_new_when_only_the_other_is_known() {
        let prefs = CalendarPrefs {
            known: vec![cal("a", "G", "Work")],
            ..CalendarPrefs::default()
        };
        assert!(prefs.is_known(&cal("a", "G", "Work")));
        assert!(!prefs.is_known(&cal("b", "G", "Work")));
    }

    #[test]
    fn prefs_reconcile_updates_the_stored_id() {
        let mut prefs = CalendarPrefs::default();
        prefs.set_enabled(&cal("a", "G", "Work"), true);
        let available = [cal("b", "G", "Work")];
        assert!(prefs.reconcile(&available));
        assert_eq!(prefs.enabled[0].id, "b");
        assert!(!prefs.reconcile(&available));
        assert_eq!(prefs.known.len(), 0);
    }

    #[test]
    fn prefs_visible_filters_declined_and_all_day_by_switches() {
        let mut prefs = CalendarPrefs::default();
        let timed = ev("10:00", "11:00");
        assert!(!prefs.visible(&timed), "disabled calendar");
        prefs.set_enabled(&timed.calendar, true);
        assert!(prefs.visible(&timed));

        let mut declined = timed.clone();
        declined.declined = true;
        assert!(!prefs.visible(&declined));
        prefs.show_declined = true;
        assert!(prefs.visible(&declined));

        let mut all_day = timed;
        all_day.all_day = true;
        assert!(!prefs.visible(&all_day));
        prefs.show_all_day = true;
        assert!(prefs.visible(&all_day));
    }
}
