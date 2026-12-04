//! Synthetic fixture data for the development vault.
//!
//! [`seed_vault`] replaces the dev database with `count` open tasks spread
//! over six projects (two to four sections each), a few people, P1–P4,
//! some due dates and deadlines, an inbox share and a few delegated tasks.
//! The data is deterministic for a given count and date, so runs compare.
//!
//! Projects, sections and people go through the store's ordinary inserts.
//! Tasks are written with one [`TaskStore::apply_ops`] batch of
//! [`UndoOp::RestoreTask`], which is the store's public single-transaction
//! write path: one commit and one fsync for the whole fixture, instead of one
//! per task. Seeded tasks carry no audit events; they are fixtures, not
//! history.

use std::path::Path;
use std::time::Instant;

use jiff::{SignedDuration, Timestamp, ToSpan as _};
use tally_core::{
    Clock as _, Kind, LocalDate, Person, PersonId, Priority, Project, ProjectId, Section,
    SectionId, State, SystemClock, Task, UndoOp,
};
use tally_store::TaskStore;

use crate::dev;
use crate::error::DevError;

/// The fixture size used when a caller does not choose one.
pub const DEFAULT_SEED_COUNT: u32 = 200;

/// What a seed wrote and how long it took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeedReport {
    /// Open tasks written.
    pub task_count: u32,
    /// Wall time for the whole seed, including creating the database.
    pub elapsed_ms: u32,
}

/// Projects and their sections. Six projects, two to four sections each.
const PROJECTS: [(&str, &str, &[&str]); 6] = [
    (
        "Website-relaunch",
        "#3B6EA5",
        &["Design", "Build", "Launch"],
    ),
    ("Quarterly-planning", "#8A5A44", &["Budget", "Hiring"]),
    (
        "Home",
        "#5B8C5A",
        &["Errands", "Repairs", "Garden", "Paperwork"],
    ),
    ("Mobile-app", "#7A4E9C", &["Backlog", "Review", "Release"]),
    ("Customer-research", "#B5651D", &["Interviews", "Synthesis"]),
    (
        "Conference-talk",
        "#2E7D7A",
        &["Outline", "Slides", "Rehearsal", "Travel"],
    ),
];

const PEOPLE: [&str; 5] = ["Ana", "Ben", "Chloe", "Dmitri", "Ines"];

const VERBS: [&str; 16] = [
    "Draft", "Review", "Email", "Call", "Fix", "Plan", "Update", "Book", "Write", "Check",
    "Prepare", "Send", "Sketch", "Order", "Schedule", "Tidy",
];

const OBJECTS: [&str; 24] = [
    "the landing page copy",
    "Q3 budget numbers",
    "the onboarding flow",
    "interview notes",
    "the release checklist",
    "invoice for March",
    "slides for the keynote",
    "the dentist appointment",
    "flight to Lisbon",
    "the hiring rubric",
    "analytics dashboard",
    "bike repair",
    "the API changelog",
    "survey questions",
    "team offsite agenda",
    "tax documents",
    "the pricing page",
    "crash reports",
    "garden irrigation",
    "the press kit",
    "accessibility audit",
    "contract renewal",
    "the demo script",
    "kitchen shelf",
];

/// Replaces the dev database in `dir` with `count` synthetic open tasks.
///
/// # Errors
///
/// Returns [`DevError::Vault`] when the database cannot be recreated (for
/// example because a session holds it open), and [`DevError::Seed`] when a
/// fixture row is rejected.
pub fn seed_vault(dir: &Path, count: u32) -> Result<SeedReport, DevError> {
    let started = Instant::now();
    let store = dev::recreate_store(dir)?;
    seed_store(&store, count)?;
    // Close explicitly so the checkpoint and any close error happen here, not
    // silently on drop.
    let (_lock, closed) = store.close();
    closed.map_err(DevError::seed)?;
    Ok(SeedReport {
        task_count: count,
        elapsed_ms: u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
    })
}

/// Writes the fixture graph into an open, empty store.
///
/// # Errors
///
/// Returns [`DevError::Seed`] when any row is rejected.
pub fn seed_store(store: &TaskStore, count: u32) -> Result<(), DevError> {
    let clock = SystemClock;
    let now = clock.now_utc();
    let today = clock.local_calendar(now).0;

    let mut projects: Vec<(ProjectId, Vec<SectionId>)> = Vec::with_capacity(PROJECTS.len());
    for (name, color, sections) in PROJECTS {
        let mut project = Project::new(name, now).map_err(DevError::seed)?;
        project.set_color(Some(color)).map_err(DevError::seed)?;
        store.insert_project(&project).map_err(DevError::seed)?;
        let mut section_ids = Vec::with_capacity(sections.len());
        for (position, section_name) in (0_u32..).zip(sections) {
            let section =
                Section::new(project.id, section_name, position).map_err(DevError::seed)?;
            store.insert_section(&section).map_err(DevError::seed)?;
            section_ids.push(section.id);
        }
        projects.push((project.id, section_ids));
    }

    let mut people = Vec::with_capacity(PEOPLE.len());
    for name in PEOPLE {
        let person = Person::new(name, None, now).map_err(DevError::seed)?;
        store.insert_person(&person).map_err(DevError::seed)?;
        people.push(person.id);
    }

    let graph = Graph {
        projects: &projects,
        people: &people,
        now,
        today,
    };
    let mut ops = (0..count)
        .map(|index| {
            graph
                .task(index)
                .map(|task| UndoOp::RestoreTask(Box::new(task)))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(seconds) = wake_seconds_from_env() {
        ops.push(UndoOp::RestoreTask(Box::new(wake_task(now, seconds)?)));
    }
    store.apply_ops(&ops).map_err(DevError::seed)
}

/// The environment variable adding one inbox task, "wake check", snoozed
/// until N seconds after seeding: a manual check that a snooze wakes on its
/// own (the app's wake tick shows it without input).
pub const DEV_SEED_WAKE_ENV: &str = "TALLY_DEV_SEED_WAKE_SECS";

fn wake_seconds_from_env() -> Option<i64> {
    std::env::var(DEV_SEED_WAKE_ENV)
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|&seconds| seconds > 0)
}

/// An inbox task titled "wake check", hidden until `seconds` after `now`.
fn wake_task(now: Timestamp, seconds: i64) -> Result<Task, DevError> {
    let mut task = Task::new("wake check", now).map_err(DevError::seed)?;
    let until = now
        .checked_add(SignedDuration::from_secs(seconds))
        .map_err(DevError::seed)?;
    task.snooze(now, until).map_err(DevError::seed)?;
    Ok(task)
}

/// The entities tasks are spread over.
struct Graph<'a> {
    projects: &'a [(ProjectId, Vec<SectionId>)],
    people: &'a [PersonId],
    now: Timestamp,
    today: LocalDate,
}

impl Graph<'_> {
    /// Builds the `index`th fixture task. Every choice comes from a hash of
    /// the index, so the same count always yields the same shape.
    fn task(&self, index: u32) -> Result<Task, DevError> {
        let mut roll = Roll::new(index);
        let verb = pick(&VERBS, roll.next());
        let object = pick(&OBJECTS, roll.next());
        // Older tasks first: creation times step back one minute per task.
        let created_at = self
            .now
            .checked_sub(SignedDuration::from_mins(i64::from(count_back(index))))
            .map_err(DevError::seed)?;
        let mut task =
            Task::new(&format!("{verb} {object}"), created_at).map_err(DevError::seed)?;

        task.priority = match roll.below(100) {
            0..5 => Priority::P1,
            5..20 => Priority::P2,
            20..50 => Priority::P3,
            _ => Priority::P4,
        };
        task.kind = match roll.below(3) {
            0 => Kind::Deep,
            1 => Kind::Reactive,
            _ => Kind::Admin,
        };
        if roll.below(100) < 20 {
            task.due_on = Some(self.offset(roll.below(25), 3)?);
        }
        if roll.below(100) < 7 {
            task.deadline_on = Some(self.offset(roll.below(40), 5)?);
        }

        // About 8% stay in the inbox: no project, not yet accepted.
        let inbox = roll.below(100) < 8;
        if !inbox {
            if let Some((project, sections)) =
                self.projects.get(roll.pick_index(self.projects.len()))
            {
                task.project_id = Some(*project);
                // Most filed tasks sit in a section; some are loose in the project.
                if roll.below(100) < 75 {
                    task.section_id = sections.get(roll.pick_index(sections.len())).copied();
                }
            }
            task.state = State::Active;
            task.activated_at = Some(created_at);
        }

        // About 3% of filed tasks are delegated and waiting on someone.
        if !inbox
            && roll.below(100) < 3
            && let Some(person) = self.people.get(roll.pick_index(self.people.len()))
        {
            let chase_on = self.offset(roll.below(10), 0)?.max(self.today);
            task.delegate(*person, chase_on, self.today, created_at)
                .map_err(DevError::seed)?;
        }
        task.updated_at = created_at;
        Ok(task)
    }

    /// `today + (value - back)` days.
    fn offset(&self, value: u32, back: u32) -> Result<LocalDate, DevError> {
        let days = i64::from(value) - i64::from(back);
        self.today.checked_add(days.days()).map_err(DevError::seed)
    }
}

/// Minutes to step back from now for task `index`, capped so 50k tasks stay
/// within a few months.
const fn count_back(index: u32) -> u32 {
    index % 200_000
}

fn pick<'a>(items: &[&'a str], roll: u64) -> &'a str {
    let len = u64::try_from(items.len()).unwrap_or(u64::MAX).max(1);
    usize::try_from(roll % len)
        .ok()
        .and_then(|at| items.get(at))
        .copied()
        .unwrap_or("Do")
}

/// A tiny deterministic generator (`SplitMix64`) seeded from the task index.
/// Not random in any security sense; it only spreads fixtures evenly.
struct Roll(u64);

impl Roll {
    const fn new(index: u32) -> Self {
        Self(0x9E37_79B9_7F4A_7C15 ^ (index as u64))
    }

    const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A value in `0..bound` (`bound` must be non-zero to be useful).
    fn below(&mut self, bound: u32) -> u32 {
        u32::try_from(self.next() % u64::from(bound.max(1))).unwrap_or(0)
    }

    fn pick_index(&mut self, len: usize) -> usize {
        let len = u64::try_from(len).unwrap_or(u64::MAX).max(1);
        usize::try_from(self.next() % len).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeding_writes_the_requested_open_tasks_across_projects() {
        let temp = tempfile::tempdir().unwrap();
        let report = seed_vault(temp.path(), 500).unwrap();
        assert_eq!(report.task_count, 500);

        let store = dev::open_store(temp.path()).unwrap();
        let tasks = store.all().unwrap();
        assert_eq!(tasks.len(), 500);
        assert!(tasks.iter().all(|task| !task.is_terminal()));
        assert_eq!(store.all_projects().unwrap().len(), PROJECTS.len());
        assert_eq!(store.all_persons().unwrap().len(), PEOPLE.len());
        let sections = store.all_sections().unwrap();
        assert!((12..=24).contains(&sections.len()));

        let count = |state| tasks.iter().filter(|task| task.state == state).count();
        assert!(count(State::Inbox) > 0, "some inbox tasks");
        assert!(count(State::Waiting) > 0, "some delegated tasks");
        for priority in [Priority::P1, Priority::P2, Priority::P3, Priority::P4] {
            assert!(tasks.iter().any(|task| task.priority == priority));
        }
        assert!(tasks.iter().any(|task| task.due_on.is_some()));
        assert!(tasks.iter().any(|task| task.deadline_on.is_some()));
    }

    #[test]
    fn the_wake_fixture_is_snoozed_until_the_given_seconds() {
        let now = SystemClock.now_utc();
        let task = wake_task(now, 60).unwrap();
        assert_eq!(task.title, "wake check");
        assert_eq!(task.state, State::Inbox);
        assert_eq!(
            task.snooze_until,
            Some(now.checked_add(SignedDuration::from_secs(60)).unwrap())
        );
    }

    #[test]
    fn seeding_again_replaces_the_vault() {
        let temp = tempfile::tempdir().unwrap();
        seed_vault(temp.path(), 50).unwrap();
        seed_vault(temp.path(), 20).unwrap();
        let store = dev::open_store(temp.path()).unwrap();
        assert_eq!(store.all().unwrap().len(), 20);
        assert_eq!(store.all_projects().unwrap().len(), PROJECTS.len());
    }

    #[test]
    fn seeding_refuses_a_vault_that_is_open() {
        let temp = tempfile::tempdir().unwrap();
        seed_vault(temp.path(), 5).unwrap();
        let _open = dev::open_store(temp.path()).unwrap();
        assert!(matches!(
            seed_vault(temp.path(), 5),
            Err(DevError::Vault(_))
        ));
    }
}
