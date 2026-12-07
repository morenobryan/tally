//! The Now strip: what the screen header shows about the current or next time
//! block, the blocks after it, and the started/limit counts.
//!
//! The strings are finished here so Swift only draws them. The strip is built
//! on a refresh and again at [`now_strip_boundary`], never per frame.

use jiff::Timestamp;
use tally_core::{Block, BlockId, BlockKind, Controller, Flexibility, LocalDate, TaskSink};

use crate::i18n::{self, Lang, t_in, tf_in};

/// Which of the four situations the strip describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NowStripState {
    /// A block contains now.
    Current,
    /// Before the first block, or in a gap: the next block is still to come.
    Between,
    /// Blocks were planned today and every one is over.
    DayDone,
    /// No blocks today.
    #[default]
    NoPlan,
}

/// One of today's blocks, as the day-plan rail lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RailBlock {
    /// The block's identifier.
    pub id: BlockId,
    /// First minute of the block.
    pub start_min: u16,
    /// One past the last minute of the block.
    pub end_min: u16,
    /// Kind of work the block holds.
    pub kind: BlockKind,
    /// Whether the planner may move the block.
    pub flexibility: Flexibility,
    /// "09:00–11:00 Deep".
    pub time_label: String,
    /// "Committed · now", "Flexible · next" or "Committed".
    pub detail_label: String,
    /// The kind's glyph: D, R, A in English; F, R, A in Portuguese.
    pub initial: String,
    /// Whether this block contains now.
    pub is_current: bool,
}

/// The finished Now strip.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NowStrip {
    /// Which copy the strip carries.
    pub state: NowStripState,
    /// "NOW", "NEXT", or empty when the state has no pill.
    pub pill: String,
    /// "Deep work · until 11:00 · 47 min left" and its siblings.
    pub line_one: String,
    /// "Then Reactive at 11:00 · Deep at 13:00"; empty when nothing follows.
    pub line_two: String,
    /// The rail's heading, "Day plan · 5 Dec".
    pub rail_title: String,
    /// Today's blocks in start order.
    pub blocks: Vec<RailBlock>,
}

/// Returns the block containing `now_min`, else the next block that starts after it.
///
/// `blocks` must be in start order. Focus and the strip share this choice.
pub fn current_or_next<'a>(blocks: &[&'a Block], now_min: u16) -> Option<&'a Block> {
    blocks
        .iter()
        .copied()
        .find(|block| block.contains(now_min))
        .or_else(|| {
            blocks
                .iter()
                .copied()
                .find(|block| block.start_min > now_min)
        })
}

/// Builds the strip for `today` in the process language.
///
/// The clock reading comes from the controller, so a strip and a snapshot built
/// from the same controller agree.
pub fn now_strip<S: TaskSink>(
    controller: &Controller<S>,
    now: Timestamp,
    today: LocalDate,
) -> NowStrip {
    now_strip_in(i18n::lang(), controller, now, today)
}

/// Same as [`now_strip`] for an explicit language.
pub fn now_strip_in<S: TaskSink>(
    lang: Lang,
    controller: &Controller<S>,
    _now: Timestamp,
    today: LocalDate,
) -> NowStrip {
    let blocks = controller.blocks(today);
    let now_min = controller.local_minute_of_day();
    let focus = current_or_next(&blocks, now_min);
    let current = focus.is_some_and(|block| block.contains(now_min));
    // The block the rail marks "next": the focus block when it is still to come,
    // else the one after the current block.
    let next_id = if current {
        focus
            .and_then(|focus| blocks.iter().find(|block| block.start_min >= focus.end_min))
            .map(|block| block.id)
    } else {
        focus.map(|block| block.id)
    };

    let (state, pill, line_one, line_two) = copy(lang, &blocks, focus, now_min);
    let rail = rail(lang, &blocks, focus, current, next_id);

    NowStrip {
        state,
        pill,
        line_one,
        line_two,
        rail_title: tf_in(lang, "Day plan · {}", &[&i18n::short_date(lang, today)]),
        blocks: rail,
    }
}

/// The state and the three strings that depend on it.
fn copy(
    lang: Lang,
    blocks: &[&Block],
    focus: Option<&Block>,
    now_min: u16,
) -> (NowStripState, String, String, String) {
    let current = focus.is_some_and(|block| block.contains(now_min));
    match focus {
        None if blocks.is_empty() => (
            NowStripState::NoPlan,
            String::new(),
            t_in(lang, "No blocks planned · ⌘2 to plan").to_owned(),
            String::new(),
        ),
        None => (
            NowStripState::DayDone,
            String::new(),
            t_in(lang, "Today's blocks are done").to_owned(),
            String::new(),
        ),
        Some(block) => {
            let work = kind_work(lang, block.kind);
            let after = blocks
                .iter()
                .filter(|other| other.start_min >= block.end_min)
                .map(|other| {
                    tf_in(
                        lang,
                        "{} at {}",
                        &[&kind_label(lang, other.kind), &clock_time(other.start_min)],
                    )
                })
                .collect::<Vec<_>>();
            let line_two = if after.is_empty() {
                String::new()
            } else {
                tf_in(lang, "Then {}", &[&after.join(" · ")])
            };
            if current {
                (
                    NowStripState::Current,
                    t_in(lang, "NOW").to_owned(),
                    tf_in(
                        lang,
                        "{} · until {} · {} left",
                        &[
                            &work,
                            &clock_time(block.end_min),
                            &minutes(lang, block.end_min.saturating_sub(now_min)),
                        ],
                    ),
                    line_two,
                )
            } else {
                (
                    NowStripState::Between,
                    t_in(lang, "NEXT").to_owned(),
                    tf_in(
                        lang,
                        "{} · at {} · in {}",
                        &[
                            &work,
                            &clock_time(block.start_min),
                            &minutes(lang, block.start_min.saturating_sub(now_min)),
                        ],
                    ),
                    line_two,
                )
            }
        }
    }
}

/// Today's blocks as the rail lists them.
fn rail(
    lang: Lang,
    blocks: &[&Block],
    focus: Option<&Block>,
    current: bool,
    next_id: Option<BlockId>,
) -> Vec<RailBlock> {
    blocks
        .iter()
        .map(|block| {
            let is_current = current && focus.is_some_and(|focus| focus.id == block.id);
            let flexibility = match block.flexibility {
                Flexibility::Committed => t_in(lang, "Committed"),
                Flexibility::Flexible => t_in(lang, "Flexible"),
            };
            let detail_label = if is_current {
                tf_in(lang, "{} · now", &[&flexibility])
            } else if next_id == Some(block.id) {
                tf_in(lang, "{} · next", &[&flexibility])
            } else {
                flexibility.to_owned()
            };
            RailBlock {
                id: block.id,
                start_min: block.start_min,
                end_min: block.end_min,
                kind: block.kind,
                flexibility: block.flexibility,
                time_label: format!(
                    "{}–{} {}",
                    clock_time(block.start_min),
                    clock_time(block.end_min),
                    kind_label(lang, block.kind)
                ),
                detail_label,
                initial: i18n::block_initial(lang, block.kind).to_owned(),
                is_current,
            }
        })
        .collect()
}

/// The instant the strip's text next changes: the sooner of the next minute tick
/// and the current block's end (or the next block's start).
///
/// `None` when the strip has no countdown (no plan, or the day is done), so the
/// Shell does not wake for it; a midnight rollover or a write refreshes it.
pub fn now_strip_boundary<S: TaskSink>(
    controller: &Controller<S>,
    now: Timestamp,
    today: LocalDate,
) -> Option<Timestamp> {
    let blocks = controller.blocks(today);
    let now_min = controller.local_minute_of_day();
    let block = current_or_next(&blocks, now_min)?;
    let edge_min = if block.contains(now_min) {
        block.end_min
    } else {
        block.start_min
    };
    let seconds = now.as_second();
    let tick = Timestamp::from_second(seconds + (60 - seconds.rem_euclid(60))).ok()?;
    match controller.local_instant_at(today, edge_min) {
        // A block ending at midnight clamps to 23:59, which is at or before now in
        // the day's last minute: only an edge strictly in the future counts.
        Some(edge) if now < edge && edge < tick => Some(edge),
        _ => Some(tick),
    }
}

fn clock_time(minute: u16) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// "47 min", or "1 h 05 min" from 60 minutes up.
fn minutes(lang: Lang, total: u16) -> String {
    if total < 60 {
        tf_in(lang, "{} min", &[&total])
    } else {
        tf_in(
            lang,
            "{} h {} min",
            &[&(total / 60), &format!("{:02}", total % 60)],
        )
    }
}

fn kind_label(lang: Lang, kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => t_in(lang, "Deep"),
        BlockKind::Reactive => t_in(lang, "Reactive"),
        BlockKind::Admin => t_in(lang, "Admin"),
    }
}

/// "Deep work": the longer phrase for line one.
fn kind_work(lang: Lang, kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Deep => t_in(lang, "Deep work"),
        BlockKind::Reactive => t_in(lang, "Reactive work"),
        BlockKind::Admin => t_in(lang, "Admin work"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts_within};
    use tally_core::{Command, Controller};

    const DAY: LocalDate = date(2026, 12, 5);

    /// A controller at `hour:minute` on `DAY` holding `blocks` (start, end, kind).
    fn at(hour: i8, minute: i8, blocks: &[(u16, u16, BlockKind)]) -> Controller<MemSink> {
        let mut controller = controller_with(
            Vec::new(),
            FixedClock {
                now: ts_within(DAY, hour, minute),
                date: DAY,
            },
        );
        for &(start_min, end_min, kind) in blocks {
            controller
                .dispatch(Command::CreateBlock {
                    date: DAY,
                    start_min,
                    end_min,
                    kind,
                    flexibility: if kind == BlockKind::Deep {
                        Flexibility::Committed
                    } else {
                        Flexibility::Flexible
                    },
                    project: None,
                    section: None,
                })
                .unwrap();
        }
        controller
    }

    const DAYTIME: [(u16, u16, BlockKind); 4] = [
        (540, 660, BlockKind::Deep),
        (660, 780, BlockKind::Reactive),
        (780, 900, BlockKind::Deep),
        (900, 960, BlockKind::Admin),
    ];

    fn strip(controller: &Controller<MemSink>) -> NowStrip {
        now_strip_in(Lang::En, controller, controller.now(), DAY)
    }

    #[test]
    fn current_names_the_block_minutes_left_and_what_follows() {
        let controller = at(10, 13, &DAYTIME);
        let strip = strip(&controller);
        assert_eq!(strip.state, NowStripState::Current);
        assert_eq!(strip.pill, "NOW");
        assert_eq!(strip.line_one, "Deep work · until 11:00 · 47 min left");
        assert_eq!(
            strip.line_two,
            "Then Reactive at 11:00 · Deep at 13:00 · Admin at 15:00"
        );
        assert_eq!(strip.rail_title, "Day plan · 5 Dec");
    }

    #[test]
    fn between_lists_the_next_block_and_the_blocks_after_it() {
        let controller = at(
            12,
            35,
            &[
                (540, 660, BlockKind::Deep),
                (780, 900, BlockKind::Deep),
                (900, 960, BlockKind::Admin),
            ],
        );
        let strip = strip(&controller);
        assert_eq!(strip.state, NowStripState::Between);
        assert_eq!(strip.pill, "NEXT");
        assert_eq!(strip.line_one, "Deep work · at 13:00 · in 25 min");
        assert_eq!(strip.line_two, "Then Admin at 15:00");
    }

    #[test]
    fn before_the_first_block_is_between() {
        let controller = at(7, 0, &DAYTIME);
        let strip = strip(&controller);
        assert_eq!(strip.state, NowStripState::Between);
        assert_eq!(strip.line_one, "Deep work · at 09:00 · in 2 h 00 min");
    }

    #[test]
    fn day_done_and_no_plan_have_no_pill_and_no_second_line() {
        let done = strip(&at(17, 0, &DAYTIME));
        assert_eq!(done.state, NowStripState::DayDone);
        assert_eq!(done.line_one, "Today's blocks are done");
        assert!(done.pill.is_empty() && done.line_two.is_empty());
        assert_eq!(done.blocks.len(), 4, "the rail still lists the day");

        let none = strip(&at(10, 0, &[]));
        assert_eq!(none.state, NowStripState::NoPlan);
        assert_eq!(none.line_one, "No blocks planned · ⌘2 to plan");
        assert!(none.pill.is_empty() && none.line_two.is_empty());
        assert_eq!(none.blocks.len(), 0);
        assert_eq!(none.rail_title, "Day plan · 5 Dec");
    }

    #[test]
    fn minutes_switch_to_hours_at_sixty() {
        assert_eq!(minutes(Lang::En, 59), "59 min");
        assert_eq!(minutes(Lang::En, 60), "1 h 00 min");
        assert_eq!(minutes(Lang::En, 65), "1 h 05 min");
        assert_eq!(minutes(Lang::PtBr, 125), "2 h 05 min");
        let strip = strip(&at(9, 5, &DAYTIME));
        assert_eq!(strip.line_one, "Deep work · until 11:00 · 1 h 55 min left");
    }

    #[test]
    fn the_strip_flips_to_the_next_block_at_the_edge() {
        let before = strip(&at(10, 59, &DAYTIME));
        assert_eq!(before.line_one, "Deep work · until 11:00 · 1 min left");
        let after = strip(&at(11, 0, &DAYTIME));
        assert_eq!(after.state, NowStripState::Current);
        assert_eq!(
            after.line_one,
            "Reactive work · until 13:00 · 2 h 00 min left"
        );
        assert_eq!(after.line_two, "Then Deep at 13:00 · Admin at 15:00");
        // Back-to-back blocks never leave a Between gap; a real gap does.
        let gap = strip(&at(
            11,
            0,
            &[(540, 660, BlockKind::Deep), (720, 780, BlockKind::Admin)],
        ));
        assert_eq!(gap.state, NowStripState::Between);
    }

    #[test]
    fn the_rail_marks_now_and_next_with_initials() {
        let rail = strip(&at(10, 13, &DAYTIME)).blocks;
        assert_eq!(rail.len(), 4);
        assert_eq!(rail[0].time_label, "09:00–11:00 Deep");
        assert_eq!(rail[0].detail_label, "Committed · now");
        assert!(rail[0].is_current);
        assert_eq!(rail[1].detail_label, "Flexible · next");
        assert!(!rail[1].is_current);
        assert_eq!(rail[2].detail_label, "Committed");
        assert_eq!(
            rail.iter()
                .map(|block| block.initial.as_str())
                .collect::<Vec<_>>(),
            ["D", "R", "D", "A"]
        );
        // In a gap nothing is current and the upcoming block is "next".
        let gap = strip(&at(
            12,
            35,
            &[(540, 660, BlockKind::Deep), (780, 900, BlockKind::Reactive)],
        ))
        .blocks;
        assert!(gap.iter().all(|block| !block.is_current));
        assert_eq!(gap[0].detail_label, "Committed");
        assert_eq!(gap[1].detail_label, "Flexible · next");
    }

    /// A controller `seconds` past `hour:minute` on `DAY`.
    fn at_secs(
        hour: i8,
        minute: i8,
        seconds: u64,
        blocks: &[(u16, u16, BlockKind)],
    ) -> (Controller<MemSink>, Timestamp) {
        let now = ts_within(DAY, hour, minute) + std::time::Duration::from_secs(seconds);
        let mut controller = controller_with(Vec::new(), FixedClock { now, date: DAY });
        for &(start_min, end_min, kind) in blocks {
            controller
                .dispatch(Command::CreateBlock {
                    date: DAY,
                    start_min,
                    end_min,
                    kind,
                    flexibility: Flexibility::Committed,
                    project: None,
                    section: None,
                })
                .unwrap();
        }
        (controller, now)
    }

    #[test]
    fn the_boundary_is_the_next_minute_or_the_block_edge() {
        // Mid-block, the next minute tick is sooner than the block end.
        let (controller, now) = at_secs(10, 13, 20, &DAYTIME);
        assert_eq!(
            now_strip_boundary(&controller, now, DAY),
            Some(ts_within(DAY, 10, 14))
        );
        // Exactly on a minute, the next tick is a full minute away.
        let (controller, now) = at_secs(10, 13, 0, &DAYTIME);
        assert_eq!(
            now_strip_boundary(&controller, now, DAY),
            Some(ts_within(DAY, 10, 14))
        );
        // Blocks start and end on whole minutes, so an edge is never before the tick;
        // it coincides with it when the next minute is the edge.
        let (controller, now) = at_secs(8, 59, 30, &DAYTIME);
        assert_eq!(
            now_strip_boundary(&controller, now, DAY),
            Some(ts_within(DAY, 9, 0))
        );
        // A block ending at midnight: the edge clamps to 23:59, so the last minute's
        // boundary is the next tick (00:00 the next day), never a past instant.
        let (controller, now) = at_secs(23, 59, 30, &[(0, 1440, BlockKind::Reactive)]);
        let boundary = now_strip_boundary(&controller, now, DAY).unwrap();
        assert!(boundary > now);
        assert_eq!(boundary, ts_within(DAY.tomorrow().unwrap(), 0, 0));
        // No plan and a finished day have no countdown, so no wake.
        let (controller, now) = at_secs(10, 0, 0, &[]);
        assert_eq!(now_strip_boundary(&controller, now, DAY), None);
        let (controller, now) = at_secs(17, 0, 0, &DAYTIME);
        assert_eq!(now_strip_boundary(&controller, now, DAY), None);
    }

    #[test]
    fn portuguese_strings_cover_every_state() {
        let pt = |controller: &Controller<MemSink>| {
            now_strip_in(Lang::PtBr, controller, controller.now(), DAY)
        };
        let current = pt(&at(10, 13, &DAYTIME));
        assert_eq!(current.pill, "AGORA");
        assert_eq!(
            current.line_one,
            "Trabalho profundo · até 11:00 · faltam 47 min"
        );
        assert_eq!(
            current.line_two,
            "Depois Reativo às 11:00 · Foco profundo às 13:00 · Administrativo às 15:00"
        );
        assert_eq!(current.rail_title, "Plano do dia · 5 dez");
        assert_eq!(current.blocks[0].detail_label, "Comprometido · agora");
        assert_eq!(current.blocks[1].detail_label, "Flexível · a seguir");
        assert_eq!(
            current
                .blocks
                .iter()
                .map(|block| block.initial.as_str())
                .collect::<Vec<_>>(),
            ["F", "R", "F", "A"]
        );

        let between = pt(&at(7, 0, &DAYTIME));
        assert_eq!(between.pill, "A SEGUIR");
        assert_eq!(
            between.line_one,
            "Trabalho profundo · às 09:00 · em 2 h 00 min"
        );

        assert_eq!(
            pt(&at(17, 0, &DAYTIME)).line_one,
            "Os blocos de hoje terminaram"
        );
        assert_eq!(
            pt(&at(10, 0, &[])).line_one,
            "Nenhum bloco planejado · ⌘2 para planejar"
        );
    }
}
