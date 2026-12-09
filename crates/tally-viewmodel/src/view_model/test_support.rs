//! Fixtures the view-model screen tests share.

use jiff::ToSpan as _;
use tally_core::test_support::{FixedClock, MemSink, controller_with, date, ts, ts_within};
use tally_core::{
    Block, BlockKind, Clock, Controller, ControllerSeed, Event, Flexibility, HeldItem, Kind,
    LocalDate, Person, Project, ProjectId, SinkError, State, Task, TaskId, TaskSink, Timestamp,
    WipCap,
};

/// A stable ULID for the first fixture task.
pub(super) const FIRST: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
/// A stable ULID for the second fixture task.
pub(super) const SECOND: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAW";
/// A stable ULID for the third fixture task.
pub(super) const THIRD: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAX";

/// A clock a test can move while the controller holds a shared handle.
#[derive(Debug, Clone)]
pub(super) struct MovableClock(std::sync::Arc<std::sync::Mutex<FixedClock>>);

impl MovableClock {
    pub(super) fn at(day: LocalDate) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(FixedClock::at(
            day,
        ))))
    }

    pub(super) fn advance(&self, to: Timestamp, day: LocalDate) {
        *self.0.lock().unwrap() = FixedClock { now: to, date: day };
    }
}

impl Clock for MovableClock {
    fn now_utc(&self) -> Timestamp {
        self.0.lock().unwrap().now
    }

    fn local_calendar(&self, _instant: Timestamp) -> (LocalDate, jiff::tz::TimeZone) {
        (self.0.lock().unwrap().date, jiff::tz::TimeZone::UTC)
    }
}

pub(super) fn now() -> tally_core::Timestamp {
    ts_within(date(2026, 11, 25), 9, 0)
}

pub(super) fn fixture_task(id: &str, title: &str) -> Task {
    let mut task = Task::new(title, ts(10)).unwrap();
    task.id = id.parse().unwrap();
    task
}

pub(super) fn controller() -> Controller<MemSink> {
    controller_with(
        vec![fixture_task(FIRST, "first"), fixture_task(SECOND, "second")],
        FixedClock::at(date(2026, 11, 25)),
    )
}

/// A sink whose updates fail, to exercise the command error path.
#[derive(Debug, Default)]
pub(super) struct UpdateFails {
    inner: MemSink,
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
        _held: Option<tally_core::HeldId>,
        _event: &Event,
    ) -> Result<(), SinkError> {
        Err(SinkError::Backend("injected update failure".into()))
    }

    fn commit_project(
        &mut self,
        project: &tally_core::Project,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_project(project, event)
    }

    fn commit_section(
        &mut self,
        section: &tally_core::Section,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_section(section, event)
    }

    fn commit_person(
        &mut self,
        person: &tally_core::Person,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_person(person, event)
    }

    fn delete_person(&mut self, id: tally_core::PersonId, event: &Event) -> Result<(), SinkError> {
        self.inner.delete_person(id, event)
    }

    fn commit_sections(
        &mut self,
        sections: &[tally_core::Section],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_sections(sections, event)
    }

    fn delete_section(
        &mut self,
        id: tally_core::SectionId,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.delete_section(id, event)
    }

    fn commit_folders(
        &mut self,
        folders: &[tally_core::Folder],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_folders(folders, event)
    }

    fn delete_folder(&mut self, id: tally_core::FolderId, event: &Event) -> Result<(), SinkError> {
        self.inner.delete_folder(id, event)
    }

    fn set_project_folder(
        &mut self,
        project: tally_core::ProjectId,
        folder: Option<tally_core::FolderId>,
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.set_project_folder(project, folder, event)
    }

    fn set_icon(
        &mut self,
        target: tally_core::IconTarget,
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
        assignments: &[(TaskId, tally_core::BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.commit_plan(assignments, event)
    }

    fn commit_block(&mut self, block: &tally_core::Block, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_block(block, event)
    }

    fn delete_block(&mut self, id: tally_core::BlockId, event: &Event) -> Result<(), SinkError> {
        self.inner.delete_block(id, event)
    }

    fn commit_hold(&mut self, item: &tally_core::HeldItem, event: &Event) -> Result<(), SinkError> {
        self.inner.commit_hold(item, event)
    }

    fn commit_held_resolution(
        &mut self,
        id: tally_core::HeldId,
        unplan: &[TaskId],
        assignments: &[(TaskId, tally_core::BlockId, u16)],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner
            .commit_held_resolution(id, unplan, assignments, event)
    }

    fn push_undo(
        &mut self,
        entry: &tally_core::UndoEntry,
    ) -> Result<tally_core::UndoEntry, SinkError> {
        self.inner.push_undo(entry)
    }

    fn clear_redo(&mut self) -> Result<(), SinkError> {
        self.inner.clear_redo()
    }

    fn commit_undo(
        &mut self,
        entry: &tally_core::UndoEntry,
        event: &Event,
    ) -> Result<tally_core::UndoEntry, SinkError> {
        self.inner.commit_undo(entry, event)
    }

    fn apply_undo(
        &mut self,
        id: tally_core::UndoId,
        undone: bool,
        ops: &[tally_core::UndoOp],
        event: &Event,
    ) -> Result<(), SinkError> {
        self.inner.apply_undo(id, undone, ops, event)
    }
}

pub(super) fn controller_with_project(name: &str) -> (Controller<MemSink>, ProjectId) {
    let project = Project::new(name, ts(1)).unwrap();
    let id = project.id;
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: Vec::new(),
            projects: vec![project],
            sections: Vec::new(),
            persons: Vec::new(),
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(date(2026, 11, 25))),
    );
    (controller, id)
}

pub(super) fn day_block(day: LocalDate, start: u16, end: u16, kind: BlockKind) -> Block {
    Block::new(day, start, end, kind, Flexibility::Committed, ts(1)).unwrap()
}

pub(super) fn flexible_day_block(day: LocalDate, start: u16, end: u16, kind: BlockKind) -> Block {
    Block::new(day, start, end, kind, Flexibility::Flexible, ts(1)).unwrap()
}

pub(super) fn day_controller(tasks: Vec<Task>, blocks: Vec<Block>) -> Controller<MemSink> {
    day_controller_with_held(tasks, blocks, Vec::new())
}

pub(super) fn day_controller_with_held(
    tasks: Vec<Task>,
    blocks: Vec<Block>,
    held: Vec<HeldItem>,
) -> Controller<MemSink> {
    let sink = MemSink::seeded(tasks.clone(), blocks.clone()).with_held(held.clone());
    Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks,
            projects: Vec::new(),
            sections: Vec::new(),
            persons: Vec::new(),
            blocks,
            held,
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        sink,
        Box::new(FixedClock::at(date(2026, 11, 25))),
    )
}

pub(super) fn active_day_task(id: &str, title: &str, kind: Kind, minutes: u16) -> Task {
    let mut task = fixture_task(id, title);
    task.state = State::Active;
    task.kind = kind;
    task.estimate_min = Some(minutes);
    task
}

/// Builds an instant at local noon on `date`.
pub(super) fn local_noon(date: LocalDate) -> Timestamp {
    date.at(12, 0, 0, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .unwrap()
        .timestamp()
}

/// Four waiting tasks across two people plus one active task.
///
/// Sam's oldest chase (day − 2) makes Sam's group first, then Priya's
/// (day − 1). The ids are returned in group order: Sam overdue, Sam today,
/// Priya overdue, Priya later.
pub(super) fn waiting_controller(day: LocalDate) -> (Controller<MemSink>, [TaskId; 4]) {
    let priya = Person::new("Priya", None, ts(1)).unwrap();
    let sam = Person::new("Sam", None, ts(2)).unwrap();
    let waiting = |id: &str, title: &str, person: &Person, delegated_days: i64, chase_on| {
        let mut task = fixture_task(id, title);
        task.state = State::Waiting;
        task.assignee_id = Some(person.id);
        task.delegated_at = Some(local_noon(
            day.saturating_add(jiff::ToSpan::days(-delegated_days)),
        ));
        task.chase_on = Some(chase_on);
        task
    };
    let sam_overdue = waiting(
        "01ARZ3NDEKTSV4RRFFQ69G5FB0",
        "sam overdue",
        &sam,
        10,
        day.saturating_add((-2).days()),
    );
    let sam_today = waiting("01ARZ3NDEKTSV4RRFFQ69G5FB2", "sam today", &sam, 1, day);
    let priya_overdue = waiting(
        "01ARZ3NDEKTSV4RRFFQ69G5FB1",
        "priya overdue",
        &priya,
        5,
        day.saturating_add((-1).days()),
    );
    let priya_later = waiting(
        "01ARZ3NDEKTSV4RRFFQ69G5FB3",
        "priya later",
        &priya,
        2,
        day.saturating_add(2.days()),
    );
    let active = fixture_task("01ARZ3NDEKTSV4RRFFQ69G5FB4", "active task");
    let ids = [
        sam_overdue.id,
        sam_today.id,
        priya_overdue.id,
        priya_later.id,
    ];
    let controller = Controller::new(
        ControllerSeed {
            undo_entries: Vec::new(),
            templates: Vec::new(),
            tasks: vec![sam_overdue, priya_overdue, sam_today, priya_later, active],
            projects: Vec::new(),
            sections: Vec::new(),
            persons: vec![priya, sam],
            blocks: Vec::new(),
            held: Vec::new(),
            cap: WipCap::default(),
            cap_persisted: false,
            calendar_prefs: tally_core::CalendarPrefs::default(),
        },
        MemSink::default(),
        Box::new(FixedClock::at(day)),
    );
    (controller, ids)
}
