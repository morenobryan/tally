//! Read-side queries: tasks, entities, blocks, the proposal, and the clock.

use std::collections::HashMap;

use jiff::civil::Weekday;

use crate::calendar_events::CalendarPrefs;
use crate::day::{Block, BlockId, TemplateBlock};
use crate::entities::{Person, PersonId, Project, Section, SectionId};
use crate::held;
use crate::ids::TaskId;
use crate::planner::{self, DayProposal};
use crate::ports::TaskSink;
use crate::query::Query;
use crate::task::{State, Task};
use crate::time::{LocalDate, Timestamp};
use crate::wip::WipCap;

use super::Controller;

impl<S: TaskSink> Controller<S> {
    /// Returns a copy of the task with `id`, or `None` when it is unknown.
    #[must_use]
    pub fn get(&self, id: TaskId) -> Option<Task> {
        self.index.get(id).cloned()
    }

    /// Returns the tasks matching `q`, in the index's documented order.
    #[must_use]
    ///
    /// A query without [`Query::today`] is given the clock's local date, so
    /// upcoming recurring copies are hidden unless snoozed work is included.
    pub fn tasks(&self, q: &Query) -> Vec<&Task> {
        self.index.query(&self.dated(q))
    }

    /// Returns the matching tasks and the next snooze visibility change.
    ///
    /// [`Query::today`] is filled as in [`tasks`](Self::tasks).
    #[must_use]
    pub fn tasks_with_next_wake(&self, q: &Query) -> (Vec<&Task>, Option<Timestamp>) {
        self.index.query_with_next_wake(&self.dated(q))
    }

    /// `q` with [`Query::today`] defaulted to the clock's local date.
    fn dated(&self, q: &Query) -> Query {
        Query {
            today: q.today.or_else(|| Some(self.today())),
            ..q.clone()
        }
    }

    /// Returns the non-terminal tasks planned into `id`, in plan order.
    #[must_use]
    pub fn tasks_in_block(&self, id: BlockId) -> Vec<&Task> {
        self.index.tasks_in_block(id)
    }

    /// Returns the active tasks that have no block, hiding future snoozes and
    /// upcoming recurring copies.
    #[must_use]
    pub fn unscheduled_active(&self) -> Vec<&Task> {
        self.index.unscheduled_active(self.now(), self.today())
    }

    /// Returns the inbox tasks, oldest first, hiding future snoozes.
    #[must_use]
    pub fn inbox_queue(&self) -> Vec<&Task> {
        self.index.inbox_queue(self.now())
    }

    /// Returns every project, archived or not, in load order.
    #[must_use]
    pub fn projects(&self) -> Vec<&Project> {
        self.projects.iter().collect()
    }

    /// Returns every section, including sections of archived projects.
    #[must_use]
    pub fn sections(&self) -> Vec<&Section> {
        self.sections.iter().collect()
    }

    /// Returns every person, in load order.
    #[must_use]
    pub fn persons(&self) -> Vec<&Person> {
        self.persons.iter().collect()
    }

    /// Returns how many tasks are waiting on `person`.
    #[must_use]
    pub fn waiting_on(&self, person: PersonId) -> usize {
        self.index
            .iter()
            .filter(|task| task.state == State::Waiting && task.assignee_id == Some(person))
            .count()
    }

    /// Counts, in one pass over the tasks, how many sit in each section
    /// (finished ones included) and how many wait on each person. Sections and
    /// people with none are absent.
    #[must_use]
    pub fn section_and_waiting_counts(
        &self,
    ) -> (HashMap<SectionId, usize>, HashMap<PersonId, usize>) {
        let mut sections: HashMap<SectionId, usize> = HashMap::new();
        let mut waiting: HashMap<PersonId, usize> = HashMap::new();
        for task in self.index.iter() {
            if let Some(section) = task.section_id {
                *sections.entry(section).or_default() += 1;
            }
            if task.state == State::Waiting
                && let Some(person) = task.assignee_id
            {
                *waiting.entry(person).or_default() += 1;
            }
        }
        (sections, waiting)
    }

    /// Returns how many tasks, finished ones included, sit in `section`.
    #[must_use]
    pub fn tasks_in_section(&self, section: SectionId) -> usize {
        self.index
            .iter()
            .filter(|task| task.section_id == Some(section))
            .count()
    }

    /// Returns the stored default template for `weekday`, if one was seeded.
    #[must_use]
    pub fn template(&self, weekday: Weekday) -> Option<&[TemplateBlock]> {
        self.templates
            .iter()
            .find(|(day, _)| *day == weekday)
            .map(|(_, blocks)| blocks.as_slice())
    }

    /// Returns the blocks on `date`, ordered by start, end, then id.
    #[must_use]
    pub fn blocks(&self, date: LocalDate) -> Vec<&Block> {
        let mut blocks: Vec<&Block> = self
            .blocks
            .iter()
            .filter(|block| block.date == date)
            .collect();
        blocks.sort_by_key(|block| (block.start_min, block.end_min, block.id));
        blocks
    }

    /// Returns the block with this id, on any date.
    #[must_use]
    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|block| block.id == id)
    }

    /// Returns the minutes accepted work already takes in `block`.
    #[must_use]
    pub fn block_used_min(&self, block: BlockId) -> u16 {
        self.planned_minutes().get(&block).copied().unwrap_or(0)
    }

    /// Returns the blocks on `first` through `last` inclusive, ordered by
    /// date, start, end, then id: one pass over the stored blocks, for a
    /// screen that shows several days at once.
    #[must_use]
    pub fn blocks_between(&self, first: LocalDate, last: LocalDate) -> Vec<&Block> {
        let mut blocks: Vec<&Block> = self
            .blocks
            .iter()
            .filter(|block| block.date >= first && block.date <= last)
            .collect();
        blocks.sort_by_key(|block| (block.date, block.start_min, block.end_min, block.id));
        blocks
    }

    /// Builds the planner's proposal for `date` from the current state.
    ///
    /// Only active tasks that have no block and are not snoozed into the
    /// future are candidates. Inbox and waiting tasks are never proposed.
    /// Blocks start with the minutes already committed by planned tasks, so the
    /// proposal never overfills a partially planned block.
    ///
    /// Project starvation is measured from the most recent block for the
    /// task's project on or before `date`. A project that has never had a block
    /// receives no starvation bonus.
    #[must_use]
    pub fn proposal(&self, date: LocalDate) -> DayProposal {
        let now = self.now();
        let candidates = self.planning_candidates(now);
        let idle_days = self.project_idle_days(date);
        let used_min = self.planned_minutes();
        planner::propose(&candidates, &self.blocks, date, now, &idle_days, &used_min)
    }

    /// Returns the calendar preferences.
    #[must_use]
    pub const fn calendar_prefs(&self) -> &CalendarPrefs {
        &self.calendar_prefs
    }

    /// Returns the number of started active tasks and the configured cap.
    #[must_use]
    pub fn wip(&self) -> (u32, WipCap) {
        (self.started_count(), self.cap)
    }

    /// Replaces the project and section lists the capture resolver reads from.
    ///
    /// The controller is normally seeded through [`Controller::new`]; this
    /// exists so a reloaded vault can refresh the resolver without replaying
    /// commands. Persons are tracked by [`Command::CreatePerson`](super::Command::CreatePerson) here, but a
    /// whole-vault reload still needs a new controller.
    pub fn set_resolver_source(&mut self, projects: Vec<Project>, sections: Vec<Section>) {
        self.projects = projects;
        self.sections = sections;
    }

    /// Returns the current instant from the injected clock.
    #[must_use]
    pub fn now(&self) -> Timestamp {
        self.clock.now_utc()
    }

    /// Returns the current local civil date from the injected clock.
    #[must_use]
    pub fn today(&self) -> LocalDate {
        self.clock.today()
    }

    /// Returns the current local minute, counted from local midnight.
    ///
    /// The date and timezone come from the same clock sample, so a view can
    /// find the block containing "now" without reading the system timezone.
    #[must_use]
    pub fn local_minute_of_day(&self) -> u16 {
        let now = self.now();
        let (_, zone) = self.clock.local_calendar(now);
        held::minute_of_day(now, &zone)
    }

    /// Returns the instant at `minute` local time on `date`, if representable.
    ///
    /// Used by a cached view to schedule one wake at the next block boundary
    /// without re-reading the clock's timezone every tick.
    #[must_use]
    pub fn local_instant_at(&self, date: LocalDate, minute: u16) -> Option<Timestamp> {
        let now = self.now();
        let (_, zone) = self.clock.local_calendar(now);
        let minute = minute.min(1439);
        let hour = i8::try_from(minute / 60).ok()?;
        let minute = i8::try_from(minute % 60).ok()?;
        date.at(hour, minute, 0, 0)
            .to_zoned_datetime(zone)
            .ok()
            .map(|zoned| zoned.timestamp())
    }

    /// Returns `at` as a civil date and time in the clock's local zone.
    #[must_use]
    pub fn local_datetime(&self, at: Timestamp) -> jiff::civil::DateTime {
        let (_, zone) = self.clock.local_calendar(at);
        at.to_zoned_datetime(zone).datetime()
    }
}
