//! Calendar event rows on the Day timeline: where each read-only event sits
//! among a block's tasks or between blocks, and the text it shows.

use jiff::ToSpan as _;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use tally_core::{
    Block, BlockId, CalendarEvent, CalendarPrefs, DayEvents, LocalDate, Placement, Timestamp, place,
};

use crate::i18n::{Lang, t_in, weekday_short};

/// One calendar event as the timeline draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayEventRow {
    /// First minute of the event on the open day, from local midnight.
    pub start_min: u16,
    /// Real start and end such as `10:00–10:30`, naming the weekday of a side
    /// that falls on another day (`Mon 23:00–00:30`).
    pub time_label: String,
    /// Event title.
    pub title: String,
    /// Title of the calendar the event belongs to.
    pub calendar_name: String,
    /// Calendar colour as `#RRGGBB`.
    pub calendar_color: String,
    /// "continued", "continues after", both, or empty, relative to the block
    /// the row sits in; always empty between blocks.
    pub note: String,
}

/// An event drawn inside a block, among its tasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockEvent {
    /// Index of the block item the event is drawn before; the item count
    /// draws it after the last one.
    pub before_item: u16,
    /// What the row shows.
    pub row: DayEventRow,
}

/// An event that overlaps no block, drawn between blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GapEvent {
    /// Block the event follows; [`None`] puts it before the first block, or
    /// the day has no blocks.
    pub after_block: Option<BlockId>,
    /// What the row shows.
    pub row: DayEventRow,
}

/// Events the shell read for one date, in the zone they were read in.
#[derive(Debug, Clone)]
pub(crate) struct DayCalendar {
    pub(crate) events: Vec<CalendarEvent>,
    pub(crate) zone: TimeZone,
}

/// A day's visible events placed against its blocks, ready to become rows.
pub(crate) struct PlacedEvents {
    lang: Lang,
    date: LocalDate,
    zone: TimeZone,
    events: Vec<CalendarEvent>,
    placed: DayEvents,
}

impl PlacedEvents {
    /// Keeps the events `prefs` shows, then places them on `date` against
    /// `blocks`. No calendar places nothing.
    pub(crate) fn new(
        lang: Lang,
        calendar: Option<&DayCalendar>,
        prefs: &CalendarPrefs,
        blocks: &[&Block],
        date: LocalDate,
    ) -> Self {
        let Some(calendar) = calendar else {
            return Self {
                lang,
                date,
                zone: TimeZone::UTC,
                events: Vec::new(),
                placed: DayEvents::default(),
            };
        };
        let events: Vec<CalendarEvent> = calendar
            .events
            .iter()
            .filter(|event| prefs.visible(event))
            .cloned()
            .collect();
        let owned: Vec<Block> = if events.is_empty() {
            Vec::new()
        } else {
            blocks.iter().map(|block| (*block).clone()).collect()
        };
        let placed = place(&events, &owned, date, &calendar.zone);
        Self {
            lang,
            date,
            zone: calendar.zone.clone(),
            events,
            placed,
        }
    }

    /// Rows for the events overlapping `block`, positioned among its items,
    /// whose lengths are `item_minutes` in plan order.
    pub(crate) fn block_events(&self, block: &Block, item_minutes: &[u16]) -> Vec<BlockEvent> {
        let Some((_, placements)) = self.placed.by_block.iter().find(|(id, _)| *id == block.id)
        else {
            return Vec::new();
        };
        placements
            .iter()
            .filter_map(|placement| {
                let event = self.events.get(placement.event)?;
                Some(BlockEvent {
                    before_item: before_item(block.start_min, item_minutes, placement.start_min),
                    row: self.row(event, placement, note(self.lang, event, block, &self.zone)),
                })
            })
            .collect()
    }

    /// Rows for the events between blocks, each after the block it follows.
    pub(crate) fn gap_events(&self, blocks: &[&Block]) -> Vec<GapEvent> {
        let mut sorted: Vec<&Block> = blocks
            .iter()
            .copied()
            .filter(|block| block.date == self.date)
            .collect();
        sorted.sort_by_key(|block| (block.start_min, block.end_min));
        self.placed
            .gaps
            .iter()
            .filter_map(|placement| {
                let event = self.events.get(placement.event)?;
                Some(GapEvent {
                    after_block: after_block(&sorted, placement.start_min),
                    row: self.row(event, placement, String::new()),
                })
            })
            .collect()
    }

    /// Titles of the all-day events, in start order.
    pub(crate) fn all_day(&self) -> Vec<String> {
        self.placed
            .all_day
            .iter()
            .filter_map(|&index| self.events.get(index))
            .map(|event| event.title.clone())
            .collect()
    }

    fn row(&self, event: &CalendarEvent, placement: &Placement, note: String) -> DayEventRow {
        DayEventRow {
            start_min: placement.start_min,
            time_label: time_label(self.lang, event, self.date, &self.zone),
            title: event.title.clone(),
            calendar_name: event.calendar.title.clone(),
            calendar_color: event.calendar_color.clone(),
            note,
        }
    }
}

/// The first item whose computed start (block start plus the minutes before
/// it) is at or after `start_min`, or the item count when none is.
pub(crate) fn before_item(block_start: u16, item_minutes: &[u16], start_min: u16) -> u16 {
    let mut item_start = u32::from(block_start);
    let mut index: u16 = 0;
    for &minutes in item_minutes {
        if item_start >= u32::from(start_min) {
            break;
        }
        item_start += u32::from(minutes);
        index = index.saturating_add(1);
    }
    index
}

/// The last block (in start order) that ends by `start_min`.
pub(crate) fn after_block(sorted: &[&Block], start_min: u16) -> Option<BlockId> {
    sorted
        .iter()
        .rev()
        .find(|block| block.end_min <= start_min)
        .map(|block| block.id)
}

/// Whether `event` began before `block` or runs past it, compared in `zone`.
pub(crate) fn note(lang: Lang, event: &CalendarEvent, block: &Block, zone: &TimeZone) -> String {
    let block_start = civil_minute(block.date, block.start_min);
    let block_end = civil_minute(block.date, block.end_min);
    let mut parts = Vec::new();
    if local(event.start, zone) < block_start {
        parts.push(t_in(lang, "continued"));
    }
    if local(event.end, zone) > block_end {
        parts.push(t_in(lang, "continues after"));
    }
    parts.join(" · ")
}

/// `HH:MM–HH:MM` for the event's real start and end in `zone`; a side on a
/// date other than `date` leads with its short weekday. An end at the next
/// midnight closes the open day, so it shows a bare `00:00`.
pub(crate) fn time_label(
    lang: Lang,
    event: &CalendarEvent,
    date: LocalDate,
    zone: &TimeZone,
) -> String {
    let side = |instant: Timestamp, same_day: &dyn Fn(DateTime) -> bool| {
        let at = local(instant, zone);
        let clock = format!("{:02}:{:02}", at.hour(), at.minute());
        if same_day(at) {
            clock
        } else {
            format!("{} {clock}", weekday_short(lang, at.weekday()))
        }
    };
    let next_midnight = date.saturating_add(1.day()).at(0, 0, 0, 0);
    format!(
        "{}–{}",
        side(event.start, &|at| at.date() == date),
        side(event.end, &|at| at.date() == date || at == next_midnight),
    )
}

fn local(instant: Timestamp, zone: &TimeZone) -> DateTime {
    instant.to_zoned_datetime(zone.clone()).datetime()
}

/// The civil date-time `minute` minutes after midnight on `date`.
fn civil_minute(date: LocalDate, minute: u16) -> DateTime {
    date.at(0, 0, 0, 0)
        .saturating_add(i64::from(minute).minutes())
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZone;
    use tally_core::test_support::{date, ts, ts_within};
    use tally_core::{Block, BlockKind, CalendarEvent, CalendarRef, Flexibility};

    use super::*;
    use crate::i18n::Lang;

    fn event(start: tally_core::Timestamp, end: tally_core::Timestamp) -> CalendarEvent {
        CalendarEvent {
            calendar: CalendarRef {
                id: "work".into(),
                account: "me@example.com".into(),
                title: "Work".into(),
            },
            calendar_color: "#3366CC".into(),
            title: "Event".into(),
            start,
            end,
            all_day: false,
            declined: false,
        }
    }

    fn block(start: u16, end: u16) -> Block {
        Block::new(
            date(2026, 11, 24),
            start,
            end,
            BlockKind::Deep,
            Flexibility::Committed,
            ts(1),
        )
        .unwrap()
    }

    #[test]
    fn time_label_names_the_other_day() {
        // Tuesday 2026-11-24 is open; the event began Monday night.
        let tuesday = date(2026, 11, 24);
        let late = event(
            ts_within(date(2026, 11, 23), 23, 0),
            ts_within(tuesday, 0, 30),
        );
        assert_eq!(
            time_label(Lang::En, &late, tuesday, &TimeZone::UTC),
            "Mon 23:00–00:30"
        );
        assert_eq!(
            time_label(Lang::PtBr, &late, tuesday, &TimeZone::UTC),
            "seg 23:00–00:30"
        );
        let overnight = event(
            ts_within(tuesday, 23, 0),
            ts_within(date(2026, 11, 25), 1, 0),
        );
        assert_eq!(
            time_label(Lang::En, &overnight, tuesday, &TimeZone::UTC),
            "23:00–Wed 01:00"
        );
    }

    #[test]
    fn time_label_ending_at_midnight_has_no_weekday() {
        let tuesday = date(2026, 11, 24);
        let wednesday = date(2026, 11, 25);
        let late = event(ts_within(tuesday, 23, 0), ts_within(wednesday, 0, 0));
        assert_eq!(
            time_label(Lang::En, &late, tuesday, &TimeZone::UTC),
            "23:00–00:00"
        );
        let past_midnight = event(ts_within(tuesday, 23, 0), ts_within(wednesday, 0, 1));
        assert_eq!(
            time_label(Lang::En, &past_midnight, tuesday, &TimeZone::UTC),
            "23:00–Wed 00:01"
        );
        let next_midnight = event(
            ts_within(tuesday, 23, 0),
            ts_within(date(2026, 11, 26), 0, 0),
        );
        assert_eq!(
            time_label(Lang::En, &next_midnight, tuesday, &TimeZone::UTC),
            "23:00–Thu 00:00",
            "only the open day's own end drops the weekday"
        );
    }

    #[test]
    fn time_label_uses_the_zone() {
        let tuesday = date(2026, 11, 24);
        let sao_paulo = TimeZone::get("America/Sao_Paulo").unwrap();
        let standup = event(ts_within(tuesday, 12, 0), ts_within(tuesday, 12, 15));
        assert_eq!(
            time_label(Lang::En, &standup, tuesday, &sao_paulo),
            "09:00–09:15"
        );
    }

    #[test]
    fn before_item_counts_proposed_and_planned_minutes_alike() {
        assert_eq!(before_item(540, &[60, 30], 540), 0);
        assert_eq!(before_item(540, &[60, 30], 599), 1);
        assert_eq!(before_item(540, &[60, 30], 600), 1);
        assert_eq!(before_item(540, &[60, 30], 601), 2);
        assert_eq!(before_item(540, &[], 600), 0);
        assert_eq!(
            before_item(540, &[60], 0),
            0,
            "a continued event leads the block"
        );
    }

    #[test]
    fn note_compares_the_real_event_with_the_block() {
        let tuesday = date(2026, 11, 24);
        let utc = TimeZone::UTC;
        let nine_to_ten = block(540, 600);
        let inside = event(ts_within(tuesday, 9, 0), ts_within(tuesday, 10, 0));
        assert_eq!(note(Lang::En, &inside, &nine_to_ten, &utc), "");
        let across = event(ts_within(tuesday, 8, 0), ts_within(tuesday, 11, 0));
        assert_eq!(
            note(Lang::En, &across, &nine_to_ten, &utc),
            "continued · continues after"
        );
        assert_eq!(
            note(Lang::PtBr, &across, &nine_to_ten, &utc),
            "continuação · continua depois"
        );
        let from_yesterday = event(
            ts_within(date(2026, 11, 23), 22, 0),
            ts_within(tuesday, 0, 30),
        );
        assert_eq!(
            note(Lang::En, &from_yesterday, &block(0, 60), &utc),
            "continued"
        );
        let into_tomorrow = event(
            ts_within(tuesday, 23, 30),
            ts_within(date(2026, 11, 25), 0, 30),
        );
        assert_eq!(
            note(Lang::En, &into_tomorrow, &block(1380, 1440), &utc),
            "continues after"
        );
    }

    #[test]
    fn after_block_is_the_last_block_ending_before_the_event() {
        let blocks = [block(540, 600), block(600, 660), block(780, 840)];
        let sorted: Vec<&Block> = blocks.iter().collect();
        assert_eq!(after_block(&sorted, 480), None);
        assert_eq!(after_block(&sorted, 660), Some(blocks[1].id));
        assert_eq!(after_block(&sorted, 720), Some(blocks[1].id));
        assert_eq!(after_block(&sorted, 900), Some(blocks[2].id));
        assert_eq!(after_block(&[], 900), None);
    }
}
