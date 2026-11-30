//! The command controller: the one seam between input and durable state.
//!
//! Every UI action funnels through [`Controller::dispatch`]. A command is
//! applied to a copy of the task, and the task plus its audit event are
//! committed to the [`TaskSink`] in one atomic write (R24). Only after that
//! succeeds is the in-memory [`TaskIndex`] updated. A sink failure therefore
//! leaves the index exactly as it was and returns
//! [`DomainError::Persistence`].

use std::fmt;

use serde_json::Value;

use crate::capture::{NameResolver, Resolved, parse_capture};
use crate::entities::{ProjectId, SectionId};
use crate::error::DomainError;
use crate::ids::TaskId;
use crate::index::TaskIndex;
use crate::ports::{Event, EventKind, TaskSink};
use crate::query::Query;
use crate::task::Task;
use crate::time::{Clock, LocalDate, Timestamp};

/// One user intention, ready to be applied.
#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    /// Parse one line of capture text and add the task it describes.
    Capture(String),
    /// Mark the task with this id done.
    Complete(TaskId),
    /// Abandon the task with this id.
    Drop(TaskId),
    /// Hide the task with this id until `until`.
    Snooze {
        /// Task to snooze.
        id: TaskId,
        /// Instant at which the task becomes visible again.
        until: Timestamp,
    },
    /// Hide the task until tomorrow at 09:00 in the local calendar.
    SnoozeTomorrow(TaskId),
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capture(_) => f.write_str("Capture(<redacted>)"),
            Self::Complete(id) => f.debug_tuple("Complete").field(id).finish(),
            Self::Drop(id) => f.debug_tuple("Drop").field(id).finish(),
            Self::Snooze { id, until } => f
                .debug_struct("Snooze")
                .field("id", id)
                .field("until", until)
                .finish(),
            Self::SnoozeTomorrow(id) => f.debug_tuple("SnoozeTomorrow").field(id).finish(),
        }
    }
}

/// What actually changed, for the caller to repaint with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// A new task exists.
    Captured(TaskId),
    /// A task became done.
    Completed(TaskId),
    /// A task was abandoned.
    Dropped(TaskId),
    /// A task was hidden until a later instant.
    Snoozed(TaskId),
}

/// A resolver that knows no names.
///
/// The controller does not own the entity index yet, so every `@` and `#`
/// token stays in the title exactly as before. Task 6 replaces this with a
/// resolver built from the controller's projects and sections.
#[derive(Debug)]
struct NoopResolver;

impl NameResolver for NoopResolver {
    fn project(&self, _name: &str) -> Resolved<ProjectId> {
        Resolved::NotFound
    }

    fn section(&self, _name: &str, _project: Option<ProjectId>) -> Resolved<SectionId> {
        Resolved::NotFound
    }

    fn section_project(&self, _id: SectionId) -> Option<ProjectId> {
        None
    }
}

/// Applies commands to the domain and persists them before the index moves.
pub struct Controller<S: TaskSink> {
    index: TaskIndex,
    sink: S,
    clock: Box<dyn Clock>,
}

impl<S: TaskSink> fmt::Debug for Controller<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Controller").finish_non_exhaustive()
    }
}

impl<S: TaskSink> Controller<S> {
    /// Builds a controller whose index starts from `tasks`.
    #[must_use]
    pub fn new(tasks: Vec<Task>, sink: S, clock: Box<dyn Clock>) -> Self {
        Self {
            index: TaskIndex::new(tasks),
            sink,
            clock,
        }
    }

    /// Consumes the controller and returns the persistence backend for shutdown.
    pub fn into_sink(self) -> S {
        self.sink
    }

    /// Applies `cmd`, durably, and reports what changed.
    ///
    /// The task and its event are committed to the sink in one atomic write
    /// before the index is updated. On a sink failure the index is untouched
    /// and the error is [`DomainError::Persistence`].
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyTitle`] or [`DomainError::TitleTooLong`]
    /// when a capture does not produce a valid task,
    /// [`DomainError::InvalidTransition`] when a task cannot make the change,
    /// [`DomainError::SnoozeNotInFuture`] when a snooze is not later than now,
    /// [`DomainError::SnoozeSchedule`] when the local wake time is unavailable,
    /// [`DomainError::NotFound`] when the task is not in the index, and
    /// [`DomainError::Persistence`] when the sink fails.
    pub fn dispatch(&mut self, cmd: Command) -> Result<Change, DomainError> {
        let now = self.now();
        match cmd {
            Command::Capture(input) => self.capture(&input, now),
            Command::Complete(id) => self.transition(
                id,
                now,
                EventKind::Completed,
                Change::Completed(id),
                Task::complete,
            ),
            Command::Drop(id) => self.transition(
                id,
                now,
                EventKind::Dropped,
                Change::Dropped(id),
                Task::drop_task,
            ),
            Command::Snooze { id, until } => self.snooze(id, now, until),
            Command::SnoozeTomorrow(id) => {
                let (today, zone) = self.clock.local_calendar(now);
                let until = today
                    .tomorrow()
                    .and_then(|tomorrow| tomorrow.at(9, 0, 0, 0).to_zoned_datetime(zone))
                    .map_err(|_| DomainError::SnoozeSchedule)?
                    .timestamp();
                self.snooze(id, now, until)
            }
        }
    }

    /// Returns a copy of the task with `id`, or `None` when it is unknown.
    #[must_use]
    pub fn get(&self, id: TaskId) -> Option<Task> {
        self.index.get(id).cloned()
    }

    /// Returns the tasks matching `q`, in the index's documented order.
    #[must_use]
    pub fn tasks(&self, q: &Query) -> Vec<&Task> {
        self.index.query(q)
    }

    /// Returns the matching tasks and the next snooze visibility change.
    #[must_use]
    pub fn tasks_with_next_wake(&self, q: &Query) -> (Vec<&Task>, Option<Timestamp>) {
        self.index.query_with_next_wake(q)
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

    /// Test-only read access to the sink.
    #[cfg(test)]
    const fn sink(&self) -> &S {
        &self.sink
    }

    /// Test-only write access to the sink.
    #[cfg(test)]
    const fn sink_mut(&mut self) -> &mut S {
        &mut self.sink
    }

    fn capture(&mut self, input: &str, now: Timestamp) -> Result<Change, DomainError> {
        let draft = parse_capture(input, self.clock.local_calendar(now).0, &NoopResolver)?.draft;

        let mut task = Task::new(&draft.title, now)?;
        task.priority = draft.priority;
        task.kind = draft.kind;
        task.assign_section(draft.section_id, draft.project_id, now)?;
        task.due_on = draft.due_on;
        task.deadline_on = draft.deadline_on;

        let event = audit_event(
            Some(task.id),
            EventKind::Captured,
            now,
            None,
            Some(snapshot(&task)),
        );
        self.sink.commit_insert(&task, &event)?;
        let id = task.id;
        self.index.upsert(task);
        Ok(Change::Captured(id))
    }

    fn snooze(
        &mut self,
        id: TaskId,
        now: Timestamp,
        until: Timestamp,
    ) -> Result<Change, DomainError> {
        self.transition(
            id,
            now,
            EventKind::Snoozed,
            Change::Snoozed(id),
            |task, now| task.snooze(now, until),
        )
    }

    fn transition(
        &mut self,
        id: TaskId,
        now: Timestamp,
        kind: EventKind,
        change: Change,
        apply: impl FnOnce(&mut Task, Timestamp) -> Result<(), DomainError>,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        let before = snapshot(current);
        let mut updated = current.clone();
        apply(&mut updated, now)?;

        let event = audit_event(Some(id), kind, now, Some(before), Some(snapshot(&updated)));
        self.sink.commit_update(&updated, &event)?;
        self.index.upsert(updated);
        Ok(change)
    }
}

/// Builds one audit entry, with a fresh monotonic id.
fn audit_event(
    task_id: Option<TaskId>,
    kind: EventKind,
    at: Timestamp,
    before: Option<Value>,
    after: Option<Value>,
) -> Event {
    Event {
        id: TaskId::new().into(),
        task_id,
        kind,
        at,
        reason: None,
        before,
        after,
    }
}

/// Snapshots `task` for the audit log. A snapshot is diagnostic only, so a
/// serialization failure degrades to JSON null instead of failing the command.
fn snapshot(task: &Task) -> Value {
    serde_json::to_value(task).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use crate::ports::{Event, SinkError, TaskSink};
    use crate::test_support::*;
    use crate::{
        Change, Command, Controller, DomainError, EventKind, Priority, Query, State, Task, TaskId,
    };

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
    }

    #[test]
    fn capture_parses_persists_and_indexes() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let change = c
            .dispatch(Command::Capture("fix bug !p2 ~tomorrow".into()))
            .unwrap();
        let Change::Captured(id) = change else {
            panic!("wrong change")
        };
        let t = c.get(id).unwrap();
        assert_eq!(t.priority, Priority::P2);
        assert_eq!(t.due_on, Some(date(2026, 11, 26)));
        assert_eq!(c.sink().events().len(), 1);
    }

    #[test]
    fn routine_debug_never_prints_task_text_or_event_snapshots() {
        let private = "PRIVATE_TALLY_CANARY";
        let clock = FixedClock::at(date(2026, 11, 25));
        let command = Command::Capture(private.to_owned());
        let mut c = controller_with(vec![], clock);
        let command_debug = format!("{command:?}");
        let Change::Captured(id) = c.dispatch(command).unwrap() else {
            panic!("expected capture");
        };
        let mut task = c.get(id).unwrap();
        task.notes = Some(private.to_owned());
        let query = Query {
            text: Some(private.to_owned()),
            ..q_at(clock.now)
        };
        let parse = crate::parse_capture(
            &format!("title @{private}"),
            clock.date,
            &crate::test_support::FakeResolver::empty(),
        )
        .unwrap();
        let event = &c.sink().events()[0];
        for output in [
            command_debug,
            format!("{c:?}"),
            format!("{task:?}"),
            format!("{event:?}"),
            format!("{query:?}"),
            format!("{parse:?}"),
        ] {
            assert!(!output.contains(private), "Debug printed private text");
        }
    }

    #[test]
    fn capture_and_tomorrow_snooze_use_the_same_command_instant_and_local_calendar() {
        use crate::{Clock, LocalDate, Timestamp};
        use jiff::tz::TimeZone;
        use std::sync::atomic::{AtomicUsize, Ordering};

        // 23:30 in New York, on the eve of a DST change. Every second sample
        // crosses midnight, so a command must not use two independent reads.
        struct MidnightClock(AtomicUsize);
        impl Clock for MidnightClock {
            fn now_utc(&self) -> Timestamp {
                let sample = self.0.fetch_add(1, Ordering::Relaxed);
                ts_within(
                    date(2026, 3, 8),
                    if sample.is_multiple_of(2) { 4 } else { 5 },
                    30,
                )
            }

            fn local_calendar(&self, instant: Timestamp) -> (LocalDate, TimeZone) {
                let zone = TimeZone::get("America/New_York").unwrap();
                (instant.to_zoned_datetime(zone.clone()).date(), zone)
            }
        }
        let fresh_clock = || Box::new(MidnightClock(AtomicUsize::new(0)));
        let mut controller = Controller::new(Vec::new(), MemSink::default(), fresh_clock());
        let Change::Captured(id) = controller
            .dispatch(Command::Capture("local ~today".into()))
            .unwrap()
        else {
            panic!("expected capture");
        };
        let task = controller.get(id).unwrap();
        let instant = ts_within(date(2026, 3, 8), 4, 30);
        assert_eq!(task.created_at, instant);
        assert_eq!(task.due_on, Some(date(2026, 3, 7)));

        let mut controller = Controller::new(vec![task], MemSink::default(), fresh_clock());
        assert_eq!(
            controller.dispatch(Command::SnoozeTomorrow(id)).unwrap(),
            Change::Snoozed(id)
        );
        let task = controller.get(id).unwrap();
        assert_eq!(task.updated_at, instant);
        assert_eq!(task.snooze_until, Some(ts_within(date(2026, 3, 8), 13, 0)));
    }

    #[test]
    fn completion_persists_before_returning() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::Complete(id)).unwrap();
        assert_eq!(c.sink().stored(id).unwrap().state, State::Done);
    }

    #[test]
    fn persistence_failure_surfaces_and_does_not_mutate_the_index() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        c.sink_mut().fail_next_insert();
        let err = c.dispatch(Command::Capture("x".into()));
        assert!(matches!(err, Err(DomainError::Persistence(_))));
        assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
        assert_eq!(c.sink().events().len(), 0);
    }

    #[test]
    fn capture_records_one_event_with_a_post_change_snapshot() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("fix bug !p2".into())).unwrap()
        else {
            unreachable!()
        };

        let events = c.sink().events();
        assert_eq!(events.len(), 1);
        let event = &events[0];
        assert_eq!(event.task_id, Some(id));
        assert_eq!(event.kind, EventKind::Captured);
        assert_eq!(event.at, clock.now);
        assert_eq!(event.before, None);
        let after = event.after.as_ref().unwrap();
        assert_eq!(after["title"], "fix bug");
        assert_eq!(after["priority"], "P2");
    }

    #[test]
    fn completion_records_one_event_with_before_and_after_snapshots() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };

        let change = c.dispatch(Command::Complete(id)).unwrap();
        assert_eq!(change, Change::Completed(id));

        let events = c.sink().events();
        assert_eq!(events.len(), 2);
        let event = &events[1];
        assert_eq!(event.task_id, Some(id));
        assert_eq!(event.kind, EventKind::Completed);
        assert_eq!(event.before.as_ref().unwrap()["state"], "inbox");
        assert_eq!(event.after.as_ref().unwrap()["state"], "done");
        assert_eq!(c.get(id).unwrap().state, State::Done);
    }

    #[test]
    fn drop_persists_and_records_one_event() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };

        let change = c.dispatch(Command::Drop(id)).unwrap();
        assert_eq!(change, Change::Dropped(id));
        assert_eq!(c.sink().stored(id).unwrap().state, State::Dropped);

        let events = c.sink().events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].kind, EventKind::Dropped);
        assert!(events[1].before.is_some());
        assert!(events[1].after.is_some());
    }

    #[test]
    fn snooze_uses_the_clock_instant_and_hides_the_task_until_then() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = controller_with(vec![], clock);
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        let until = ts_within(date(2026, 11, 26), 9, 0);

        let change = c.dispatch(Command::Snooze { id, until }).unwrap();
        assert_eq!(change, Change::Snoozed(id));

        let stored = c.sink().stored(id).unwrap();
        assert_eq!(stored.snooze_until, Some(until));
        assert_eq!(stored.state, State::Inbox);
        assert_eq!(stored.updated_at, clock.now);
        assert_eq!(c.tasks(&q_at(clock.now)).len(), 0);
        assert_eq!(c.get(id).unwrap().snooze_until, Some(until));

        let events = c.sink().events();
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].kind, EventKind::Snoozed);
    }

    #[test]
    fn a_failed_update_leaves_the_index_and_the_event_log_untouched() {
        let clock = FixedClock::at(date(2026, 11, 25));
        let mut c = Controller::new(vec![], UpdateFails::default(), Box::new(clock));
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };

        let err = c.dispatch(Command::Complete(id));
        assert!(matches!(err, Err(DomainError::Persistence(_))));
        assert_eq!(c.get(id).unwrap().state, State::Inbox);
        assert_eq!(c.sink().inner().stored(id).unwrap().state, State::Inbox);
        assert_eq!(c.sink().inner().events().len(), 1);
    }

    #[test]
    fn commands_naming_an_unknown_task_are_not_found() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let ghost = TaskId::new();

        assert_eq!(
            c.dispatch(Command::Complete(ghost)),
            Err(DomainError::NotFound(ghost))
        );
        assert_eq!(
            c.dispatch(Command::Drop(ghost)),
            Err(DomainError::NotFound(ghost))
        );
        assert_eq!(
            c.dispatch(Command::Snooze {
                id: ghost,
                until: ts(100)
            }),
            Err(DomainError::NotFound(ghost))
        );
        assert_eq!(c.sink().events().len(), 0);
        assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
    }

    #[test]
    fn an_invalid_transition_changes_nothing() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        let Change::Captured(id) = c.dispatch(Command::Capture("x".into())).unwrap() else {
            unreachable!()
        };
        c.dispatch(Command::Complete(id)).unwrap();

        let err = c.dispatch(Command::Complete(id));
        assert!(matches!(err, Err(DomainError::InvalidTransition { .. })));
        assert_eq!(c.sink().stored(id).unwrap().state, State::Done);
        assert_eq!(c.sink().events().len(), 2);
    }

    #[test]
    fn a_rejected_capture_persists_nothing() {
        let mut c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));

        let err = c.dispatch(Command::Capture(" !p1 ".into()));
        assert_eq!(err, Err(DomainError::EmptyTitle));
        assert_eq!(c.sink().events().len(), 0);
        assert_eq!(c.tasks(&q_at(ts(1))).len(), 0);
    }

    #[test]
    fn new_seeds_the_index_and_tasks_delegates_to_the_index() {
        let mut done = Task::new("done", ts(1)).unwrap();
        done.complete(ts(2)).unwrap();
        let inbox = Task::new("inbox", ts(1)).unwrap();
        let c = controller_with(
            vec![done.clone(), inbox.clone()],
            FixedClock::at(date(2026, 11, 25)),
        );

        assert_eq!(c.get(inbox.id), Some(inbox));
        assert_eq!(c.get(TaskId::new()), None);

        let q = Query {
            states: vec![State::Done],
            ..q_at(ts(10))
        };
        let titles: Vec<&str> = c.tasks(&q).iter().map(|task| task.title.as_str()).collect();
        assert_eq!(titles, ["done"]);
    }

    #[test]
    fn today_delegates_to_the_injected_clock() {
        let c = controller_with(vec![], FixedClock::at(date(2026, 11, 25)));
        assert_eq!(c.today(), date(2026, 11, 25));
    }
}
