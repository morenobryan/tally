//! Controller tests, grouped by area. Shared fakes and fixtures live here.

mod blocks;
mod capture;
mod defer;
mod delegation;
mod edits;
mod entities;
mod folders;
mod journal;
mod lifecycle;
mod people;
mod planning;
mod recurrence;
mod reflow;
mod undo;

use super::*;

use crate::calendar_events::{CALENDAR_PREFS_KEY, CalendarPrefs};
use std::sync::{Arc, Mutex};

use jiff::ToSpan;
use jiff::civil::Weekday;
use jiff::tz::TimeZone;

use crate::ports::{Event, SinkError, TaskSink};
use crate::test_support::*;
use crate::time::{Clock, LocalDate, Timestamp};
use crate::{
    Block, BlockId, BlockKind, Change, Command, Controller, ControllerSeed, DomainError, EventKind,
    Flexibility, HeldId, HeldItem, HeldResolution, Kind, Person, PersonId, Priority, Project,
    ProjectId, ProposedAction, Query, Section, SectionId, State, Task, TaskId, UndoEntry, UndoId,
    UndoOp, WipCap, blocks_overlap, settings_key,
};
use proptest::prelude::*;

/// A fake clock whose instant can be moved while a controller borrows it.
#[derive(Debug, Clone)]
struct SharedClock(Arc<Mutex<FixedClock>>);

impl SharedClock {
    fn at(date: LocalDate) -> Self {
        Self(Arc::new(Mutex::new(FixedClock::at(date))))
    }

    fn advance(&self, to: Timestamp, date: LocalDate) {
        *self.0.lock().unwrap() = FixedClock { now: to, date };
    }
}

impl Clock for SharedClock {
    fn now_utc(&self) -> Timestamp {
        self.0.lock().unwrap().now_utc()
    }

    fn local_calendar(&self, instant: Timestamp) -> (LocalDate, TimeZone) {
        self.0.lock().unwrap().local_calendar(instant)
    }
}

/// A sink whose task writes succeed but whose updates always fail.
#[derive(Debug, Default)]
struct UpdateFails {
    inner: MemSink,
}

impl UpdateFails {
    const fn inner(&self) -> &MemSink {
        &self.inner
    }
}

impl TaskSink for UpdateFails {
    fn commit_insert(&mut self, task: &Task, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_insert(task, event)
    }

    fn commit_update(&mut self, _task: &Task, _event: &Event) -> Result<(), SinkError> {
        Err(SinkError::Backend("injected update failure".into()))
    }

    fn commit_update_unhold(
        &mut self,
        _task: &Task,
        _held: Option<crate::day::HeldId>,
        _event: &Event,
    ) -> Result<(), SinkError> {
        Err(SinkError::Backend("injected update failure".into()))
    }

    fn commit_project(&mut self, project: &Project, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_project(project, event)
    }

    fn commit_section(&mut self, section: &Section, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_section(section, event)
    }

    fn commit_person(&mut self, person: &Person, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_person(person, event)
    }

    fn delete_person(
        &mut self,
        id: crate::entities::PersonId,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.delete_person(id, event)
    }

    fn commit_sections(&mut self, sections: &[Section], event: &Event) -> Result<(), SinkError> {
        self.inner.commit_sections(sections, event)
    }

    fn delete_section(
        &mut self,
        id: crate::entities::SectionId,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.delete_section(id, event)
    }

    fn commit_folders(
        &mut self,
        folders: &[crate::entities::Folder],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_folders(folders, event)
    }

    fn delete_folder(
        &mut self,
        id: crate::entities::FolderId,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.delete_folder(id, event)
    }

    fn set_project_folder(
        &mut self,
        project: ProjectId,
        folder: Option<crate::entities::FolderId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.set_project_folder(project, folder, event)
    }

    fn set_icon(
        &mut self,
        target: crate::entities::IconTarget,
        icon: Option<&str>,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.set_icon(target, icon, event)
    }

    fn set_setting(&mut self, key: &str, value: &str, event: &Event) -> Result<(), SinkError> {
        self.inner.set_setting(key, value, event)
    }

    fn commit_plan(
        &mut self,
        _assignments: &[(TaskId, BlockId, u16)],
        _event: &Event,
    ) -> Result<(), SinkError> {
        Err(SinkError::Backend("injected plan failure".into()))
    }

    fn commit_block(&mut self, block: &Block, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_block(block, event)
    }

    fn delete_block(&mut self, id: BlockId, event: &Event) -> Result<(), SinkError> {
        self.inner.delete_block(id, event)
    }

    fn commit_hold(&mut self, item: &crate::day::HeldItem, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_hold(item, event)
    }

    fn commit_held_resolution(
        &mut self,
        id: crate::day::HeldId,
        unplan: &[TaskId],
        assignments: &[(TaskId, BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner
            .commit_held_resolution(id, unplan, assignments, event)
    }

    fn push_undo(&mut self, entry: &UndoEntry) -> Result<UndoEntry, SinkError> {
        self.inner.push_undo(entry)
    }

    fn clear_redo(&mut self) -> Result<(), SinkError> {
        self.inner.clear_redo()
    }

    fn commit_undo(&mut self, entry: &UndoEntry, event: &Event) -> Result<UndoEntry, SinkError> {
        self.inner.commit_undo(entry, event)
    }

    fn apply_undo(
        &mut self,
        id: UndoId,
        undone: bool,
        ops: &[UndoOp],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.apply_undo(id, undone, ops, event)
    }
}

fn test_clock() -> FixedClock {
    FixedClock::at(date(2026, 11, 25))
}

fn empty_controller() -> Controller<MemSink> {
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(test_clock()),
    )
}

fn one_inbox_task() -> (Controller<MemSink>, TaskId) {
    let mut controller = empty_controller();
    let Change::Captured(id) = controller
        .dispatch(Command::Capture("triage me".into()))
        .unwrap()
    else {
        unreachable!()
    };
    (controller, id)
}

fn add_project(controller: &mut Controller<MemSink>, name: &str) -> ProjectId {
    let Change::ProjectCreated(id) = controller
        .dispatch(Command::CreateProject { name: name.into() })
        .unwrap()
    else {
        unreachable!()
    };
    id
}

fn add_section(controller: &mut Controller<MemSink>, project: ProjectId, name: &str) -> SectionId {
    let Change::SectionCreated(id) = controller
        .dispatch(Command::CreateSection {
            project,
            name: name.into(),
        })
        .unwrap()
    else {
        unreachable!()
    };
    id
}

fn started_tasks(count: usize) -> Vec<Task> {
    (0..count).map(|_| started_task()).collect()
}

fn active_candidate(title: &str, priority: Priority, kind: Kind) -> Task {
    let now = test_clock().now;
    let mut task = Task::new(title, now).unwrap();
    task.state = State::Active;
    task.activated_at = Some(now);
    task.priority = priority;
    task.kind = kind;
    task.estimate_min = Some(30);
    task
}

fn candidate_with_estimate(title: &str, kind: Kind, estimate: u16) -> Task {
    let mut task = active_candidate(title, Priority::P2, kind);
    task.estimate_min = Some(estimate);
    task
}

fn held_item(task: &Task, arrived_at: Timestamp, expires_at: Timestamp) -> HeldItem {
    HeldItem {
        id: HeldId::new(),
        task_id: task.id,
        arrived_at,
        expires_at,
        proposed_action: ProposedAction::Defer,
        created_at: arrived_at,
    }
}

fn controller_with_templates(
    tasks: Vec<Task>,
    blocks: Vec<Block>,
    held: Vec<HeldItem>,
    templates: Vec<(Weekday, Vec<crate::day::TemplateBlock>)>,
    clock: SharedClock,
) -> Controller<MemSink> {
    let sink = MemSink::seeded(tasks.clone(), blocks.clone()).with_held(held.clone());
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates,
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks,
            held,
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        sink,
        Box::new(clock),
    )
}

fn block_on(day: LocalDate, start_min: u16, end_min: u16, kind: BlockKind) -> Block {
    Block::new(
        day,
        start_min,
        end_min,
        kind,
        Flexibility::Committed,
        test_clock().now,
    )
    .unwrap()
}

fn flexible_block_on(day: LocalDate, start_min: u16, end_min: u16, kind: BlockKind) -> Block {
    Block::new(
        day,
        start_min,
        end_min,
        kind,
        Flexibility::Flexible,
        test_clock().now,
    )
    .unwrap()
}

fn controller_with_people(persons: Vec<Person>, clock: FixedClock) -> Controller<MemSink> {
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: Vec::new(),
            sections: Vec::new(),
            persons,
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(clock),
    )
}

fn controller_with_blocks(tasks: Vec<Task>, blocks: Vec<Block>) -> Controller<MemSink> {
    let sink = MemSink::seeded(tasks.clone(), blocks.clone());
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks,
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: CalendarPrefs::default(),
        },
        sink,
        Box::new(test_clock()),
    )
}

/// An unfiltered query at `now` that includes snoozed tasks: every task, in
/// the index's total order. Production code iterates the index instead.
const fn all_tasks_query(now: Timestamp) -> Query {
    Query {
        states: Vec::new(),
        text: None,
        include_snoozed: true,
        now,
        today: None,
        project: None,
        section: None,
        block: None,
    }
}

fn capture_one(c: &mut Controller<MemSink>, text: &str) -> TaskId {
    let Change::Captured(id) = c.dispatch(Command::Capture(text.into())).unwrap() else {
        panic!("expected a captured task");
    };
    id
}
