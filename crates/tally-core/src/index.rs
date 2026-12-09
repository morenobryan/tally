//! The in-memory working set the UI reads from.
//!
//! Tasks are held once, in a vector, with a map from id to position so an
//! [`upsert`](TaskIndex::upsert) or [`remove`](TaskIndex::remove) stays cheap.
//! Queries collect references, apply the filters, and sort them; at personal
//! scale (at most tens of thousands of tasks) that is fast enough to rebuild
//! the ordered view on every read.
//!
//! While a command runs the index can keep a journal: the value each task had
//! before the command first wrote it. The undo journal diffs only those tasks,
//! so recording a command costs what the command touched, not the whole index.

use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use crate::day::BlockId;
use crate::entities::ProjectId;
use crate::ids::TaskId;
use crate::journal::{self, RowChange};
use crate::query::Query;
use crate::search;
use crate::task::{State, Task};
use crate::time::{LocalDate, Timestamp};
use crate::wip;

/// An in-memory task set with filters, snooze visibility, and stable ordering.
#[derive(Default)]
pub struct TaskIndex {
    tasks: Vec<Task>,
    by_id: HashMap<TaskId, usize>,
    /// Pre-images of the tasks written since [`TaskIndex::begin_journal`]:
    /// `None` for a task that did not exist yet. `None` while no journal runs.
    journal: Option<HashMap<TaskId, Option<Task>>>,
}

impl core::fmt::Debug for TaskIndex {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TaskIndex")
            .field("len", &self.tasks.len())
            .finish_non_exhaustive()
    }
}

impl TaskIndex {
    /// Builds an index from `tasks`. Duplicate ids keep the last task seen.
    #[must_use]
    pub fn new(tasks: impl IntoIterator<Item = Task>) -> Self {
        let mut index = Self::default();
        for task in tasks {
            index.upsert(task);
        }
        index
    }

    /// Inserts `task`, replacing any task with the same id.
    pub fn upsert(&mut self, task: Task) {
        self.touch(task.id);
        if let Some(&position) = self.by_id.get(&task.id)
            && let Some(slot) = self.tasks.get_mut(position)
        {
            *slot = task;
            return;
        }
        self.by_id.insert(task.id, self.tasks.len());
        self.tasks.push(task);
    }

    /// Removes the task with `id`. Unknown ids are ignored.
    pub fn remove(&mut self, id: TaskId) {
        self.touch(id);
        if let Some(position) = self.by_id.remove(&id) {
            self.tasks.swap_remove(position);
            if let Some(moved) = self.tasks.get(position) {
                self.by_id.insert(moved.id, position);
            }
        }
    }

    /// Starts recording the pre-image of every task written from now on,
    /// dropping any journal already running.
    pub(crate) fn begin_journal(&mut self) {
        self.journal = Some(HashMap::new());
    }

    /// Stops recording and returns the tasks written since
    /// [`begin_journal`](Self::begin_journal) whose value changed, by id.
    pub(crate) fn take_changes(&mut self) -> Vec<RowChange<TaskId, Task>> {
        let journal = self.journal.take().unwrap_or_default();
        journal::sorted_changes(journal, |id| self.get(id))
    }

    /// Returns how many tasks the running journal has copied.
    #[cfg(test)]
    pub(crate) fn journal_len(&self) -> usize {
        self.journal.as_ref().map_or(0, HashMap::len)
    }

    /// Records `id`'s current value the first time a running journal sees it.
    fn touch(&mut self, id: TaskId) {
        let Some(journal) = self.journal.as_mut() else {
            return;
        };
        if let Entry::Vacant(slot) = journal.entry(id) {
            slot.insert(
                self.by_id
                    .get(&id)
                    .and_then(|&position| self.tasks.get(position))
                    .cloned(),
            );
        }
    }

    /// Returns the task with `id`, or `None` when it is not in the index.
    #[must_use]
    pub fn get(&self, id: TaskId) -> Option<&Task> {
        self.by_id
            .get(&id)
            .and_then(|&position| self.tasks.get(position))
    }

    /// Returns the tasks matching `q`, in the documented total order.
    ///
    /// An empty [`Query::states`] means every state. Future snoozes, and
    /// upcoming recurring copies when [`Query::today`] is set, are hidden
    /// unless [`Query::include_snoozed`] is set. [`Query::project`],
    /// [`Query::section`], and [`Query::block`] each constrain the result, and
    /// every set filter must match.
    #[must_use]
    pub fn query(&self, q: &Query) -> Vec<&Task> {
        self.query_with_next_wake(q).0
    }

    /// Also returns the earliest hidden task's wake time for these states.
    /// The deadline is a conservative bound: it ignores the text and entity
    /// filters, avoiding matching against tasks that are not yet visible.
    pub(crate) fn query_with_next_wake(&self, q: &Query) -> (Vec<&Task>, Option<Timestamp>) {
        let text = q.text.as_ref().map(|text| text.to_lowercase());
        let mut next_wake: Option<Timestamp> = None;
        let mut matches: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|task| state_matches(&q.states, task.state))
            .filter(|task| {
                if !q.include_snoozed
                    && let Some(until) = task.snooze_until.filter(|&until| until > q.now)
                {
                    next_wake = Some(next_wake.map_or(until, |next| next.min(until)));
                    return false;
                }
                // An upcoming copy wakes at local midnight, which the caller
                // already refreshes on, so it adds no wake time.
                q.include_snoozed || !upcoming(task, q.today)
            })
            .filter(|task| {
                q.project
                    .is_none_or(|project| task.project_id == Some(project))
            })
            .filter(|task| {
                q.section
                    .is_none_or(|section| task.section_id == Some(section))
            })
            .filter(|task| q.block.is_none_or(|block| task.block_id == Some(block)))
            .filter(|task| {
                text.as_ref()
                    .is_none_or(|text| search::matches_text(task, text))
            })
            .collect();
        matches.sort_by(|a, b| compare(a, b));
        (matches, next_wake)
    }

    /// Returns the non-terminal tasks planned into `id`.
    ///
    /// Order is [`Task::planned_order`] with unordered tasks last, then id.
    /// That matches the store's `tasks_in_block`, so a rebuild and a reload
    /// agree on the row order.
    #[must_use]
    pub fn tasks_in_block(&self, id: BlockId) -> Vec<&Task> {
        let mut matches: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|task| task.block_id == Some(id) && !task.is_terminal())
            .collect();
        matches.sort_by_key(|task| (task.planned_order.is_none(), task.planned_order, task.id));
        matches
    }

    /// Returns the active tasks with no block, hiding future snoozes at `now`
    /// and copies upcoming after `today`.
    ///
    /// Order is the same total order as [`query`](Self::query).
    #[must_use]
    pub fn unscheduled_active(&self, now: Timestamp, today: LocalDate) -> Vec<&Task> {
        let query = Query {
            states: vec![State::Active],
            today: Some(today),
            ..Query::new(now)
        };
        self.query(&query)
            .into_iter()
            .filter(|task| task.block_id.is_none())
            .collect()
    }

    /// Returns the tasks whose title or notes contain `term`, ignoring case.
    ///
    /// Search covers every state and hides future snoozes and copies upcoming
    /// after `today` exactly as [`query`](Self::query) does.
    #[must_use]
    pub fn search(&self, term: &str, now: Timestamp, today: LocalDate) -> Vec<&Task> {
        let term = term.to_lowercase();
        let mut matches: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|task| snooze_visible(task, now) && !upcoming(task, Some(today)))
            .filter(|task| search::matches_text(task, &term))
            .collect();
        matches.sort_by(|a, b| compare(a, b));
        matches
    }

    /// Returns the inbox tasks, oldest first, hiding future snoozes.
    ///
    /// Order is [`Task::created_at`] then id, so the queue is total and stable.
    /// Text and entity filters do not apply: this is the raw triage queue.
    #[must_use]
    pub fn inbox_queue(&self, now: Timestamp) -> Vec<&Task> {
        let mut matches: Vec<&Task> = self
            .tasks
            .iter()
            .filter(|task| task.state == State::Inbox)
            .filter(|task| snooze_visible(task, now))
            .collect();
        matches.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        matches
    }

    /// Returns how many tasks are started and active.
    #[must_use]
    pub fn wip_count(&self) -> u32 {
        wip::started_count(&self.tasks)
    }

    /// Iterates every task in storage order, without filtering or sorting.
    pub fn iter(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter()
    }

    /// Returns every task `keep` accepts, snoozed or not, in the total order
    /// [`query`](Self::query) uses.
    ///
    /// Equal to an unfiltered, snooze-including query followed by `keep`, but
    /// sorts only the tasks kept.
    #[must_use]
    pub fn filter_sorted(&self, keep: impl FnMut(&&Task) -> bool) -> Vec<&Task> {
        let mut matches: Vec<&Task> = self.tasks.iter().filter(keep).collect();
        matches.sort_by(|a, b| compare(a, b));
        matches
    }

    /// Returns the non-terminal task count for every project that has one.
    ///
    /// Results are sorted by project id; unassigned tasks are excluded.
    #[must_use]
    pub fn project_counts(&self) -> Vec<(ProjectId, u32)> {
        let mut counts: BTreeMap<ProjectId, u32> = BTreeMap::new();
        for task in &self.tasks {
            if task.state.is_terminal() {
                continue;
            }
            if let Some(project) = task.project_id {
                let count = counts.entry(project).or_insert(0);
                *count = count.saturating_add(1);
            }
        }
        counts.into_iter().collect()
    }
}

fn state_matches(states: &[State], state: State) -> bool {
    states.is_empty() || states.contains(&state)
}

fn snooze_visible(task: &Task, now: Timestamp) -> bool {
    task.snooze_until.is_none_or(|until| until <= now)
}

fn upcoming(task: &Task, today: Option<LocalDate>) -> bool {
    today.is_some_and(|today| task.is_upcoming(today))
}

fn compare(a: &Task, b: &Task) -> Ordering {
    a.state
        .cmp(&b.state)
        .then_with(|| a.priority.cmp(&b.priority))
        .then_with(|| due_key(a.due_on).cmp(&due_key(b.due_on)))
        .then_with(|| a.created_at.cmp(&b.created_at))
        .then_with(|| a.id.cmp(&b.id))
}

fn due_key(due: Option<LocalDate>) -> (bool, LocalDate) {
    due.map_or((true, LocalDate::MAX), |date| (false, date))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day::BlockId;
    use crate::entities::{ProjectId, SectionId};
    use crate::query::Query;
    use crate::task::{Priority, State, Task};
    use crate::test_support::{date, q_at, sort_key, started_task, task_with_priority, ts};
    use proptest::prelude::*;

    fn titled(title: &str, at: i64) -> Task {
        Task::new(title, ts(at)).unwrap()
    }

    #[test]
    fn snoozed_tasks_are_hidden_until_their_time() {
        let mut t = Task::new("later", ts(10)).unwrap();
        t.snooze(ts(10), ts(100)).unwrap();
        let idx = TaskIndex::new([t.clone()]);
        assert_eq!(idx.query(&q_at(ts(99))).len(), 0);
        assert_eq!(idx.query(&q_at(ts(100))).len(), 1);
    }

    #[test]
    fn include_snoozed_shows_future_snoozes() {
        let mut t = Task::new("later", ts(10)).unwrap();
        t.snooze(ts(10), ts(100)).unwrap();
        let idx = TaskIndex::new([t]);
        let q = Query {
            include_snoozed: true,
            ..q_at(ts(20))
        };
        assert_eq!(idx.query(&q).len(), 1);
    }

    #[test]
    fn an_empty_state_filter_means_all_states() {
        let mut done = titled("done", 10);
        done.complete(ts(11)).unwrap();
        let idx = TaskIndex::new([titled("inbox", 10), done]);

        assert_eq!(idx.query(&q_at(ts(20))).len(), 2);

        let q = Query {
            states: vec![State::Done],
            ..q_at(ts(20))
        };
        let out = idx.query(&q);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "done");
    }

    #[test]
    fn text_filter_matches_title_and_notes_case_insensitively() {
        let mut t = Task::new("Reply to Priya", ts(10)).unwrap();
        t.notes = Some("about the MIGRATION plan".into());
        let idx = TaskIndex::new([t]);

        let by_title = Query {
            text: Some("priya".into()),
            ..q_at(ts(20))
        };
        assert_eq!(idx.query(&by_title).len(), 1);

        let by_notes = Query {
            text: Some("migration".into()),
            ..q_at(ts(20))
        };
        assert_eq!(idx.query(&by_notes).len(), 1);

        let no_match = Query {
            text: Some("unrelated".into()),
            ..q_at(ts(20))
        };
        assert_eq!(idx.query(&no_match).len(), 0);
    }

    #[test]
    fn ordering_follows_state_priority_due_created_and_id() {
        let mut done_p1 = titled("done p1", 0);
        done_p1.priority = Priority::P1;
        done_p1.state = State::Done;

        let inbox_p4 = titled("inbox p4", 0);

        let mut inbox_p1_no_due = titled("inbox p1 no due", 5);
        inbox_p1_no_due.priority = Priority::P1;

        let mut inbox_p1_late = titled("inbox p1 late", 5);
        inbox_p1_late.priority = Priority::P1;
        inbox_p1_late.due_on = Some(date(2026, 12, 10));

        let mut inbox_p1_early = titled("inbox p1 early", 5);
        inbox_p1_early.priority = Priority::P1;
        inbox_p1_early.due_on = Some(date(2026, 12, 1));

        let mut inbox_p1_early_older = titled("inbox p1 early older", 1);
        inbox_p1_early_older.priority = Priority::P1;
        inbox_p1_early_older.due_on = Some(date(2026, 12, 1));

        let idx = TaskIndex::new([
            done_p1,
            inbox_p4,
            inbox_p1_no_due,
            inbox_p1_late,
            inbox_p1_early,
            inbox_p1_early_older,
        ]);

        let titles: Vec<&str> = idx
            .query(&q_at(ts(10)))
            .into_iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(
            titles,
            [
                "inbox p1 early older",
                "inbox p1 early",
                "inbox p1 late",
                "inbox p1 no due",
                "inbox p4",
                "done p1",
            ]
        );
    }

    #[test]
    fn equal_keys_are_ordered_by_id() {
        let first = titled("first", 7);
        let second = titled("second", 7);
        assert!(first.id < second.id, "task ids grow monotonically");

        let idx = TaskIndex::new([second.clone(), first.clone()]);
        let ids: Vec<_> = idx
            .query(&q_at(ts(10)))
            .into_iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [first.id, second.id]);
    }

    #[test]
    fn upsert_replaces_by_id_and_remove_ignores_unknown_ids() {
        let mut task = titled("first", 1);
        let id = task.id;
        let mut idx = TaskIndex::new([task.clone()]);

        task.title = "second".into();
        idx.upsert(task);

        let out = idx.query(&q_at(ts(10)));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "second");

        idx.remove(id);
        assert_eq!(idx.query(&q_at(ts(10))).len(), 0);

        idx.remove(crate::ids::TaskId::new());
        assert_eq!(idx.query(&q_at(ts(10))).len(), 0);
    }

    #[test]
    fn filter_sorted_matches_an_unfiltered_snooze_including_query() {
        let mut snoozed = task_with_priority(0);
        snoozed.snooze(ts(3), ts(1_000)).unwrap();
        let mut done = task_with_priority(1);
        done.complete(ts(2)).unwrap();
        let idx = TaskIndex::new([task_with_priority(2), snoozed, done, task_with_priority(0)]);
        let all = Query {
            include_snoozed: true,
            ..q_at(ts(10))
        };
        let keep = |task: &&Task| task.priority != Priority::P3;
        let expected: Vec<&Task> = idx.query(&all).into_iter().filter(keep).collect();
        assert_eq!(idx.filter_sorted(keep), expected);
        assert_eq!(expected.len(), 3);
    }

    #[test]
    fn a_journal_records_the_first_pre_image_of_each_written_task() {
        let kept = titled("kept", 1);
        let mut edited = titled("edited", 2);
        let removed = titled("removed", 3);
        let mut idx = TaskIndex::new([kept.clone(), edited.clone(), removed.clone()]);
        idx.upsert(titled("before the journal", 4));
        idx.begin_journal();

        let original = edited.clone();
        edited.title = "once".into();
        idx.upsert(edited.clone());
        edited.title = "twice".into();
        idx.upsert(edited.clone());
        idx.remove(removed.id);
        idx.upsert(kept.clone());
        let added = titled("added", 5);
        idx.upsert(added.clone());
        assert_eq!(idx.journal_len(), 4, "kept is copied but unchanged");

        let mut expected = vec![
            RowChange {
                id: edited.id,
                before: Some(original),
                after: Some(edited),
            },
            RowChange {
                id: removed.id,
                before: Some(removed),
                after: None,
            },
            RowChange {
                id: added.id,
                before: None,
                after: Some(added),
            },
        ];
        expected.sort_by_key(|change| change.id);
        assert_eq!(idx.take_changes(), expected);
        assert_eq!(idx.journal_len(), 0);
        idx.remove(kept.id);
        assert_eq!(idx.take_changes().len(), 0, "no journal runs after taking");
    }

    #[test]
    fn get_returns_a_task_by_id_and_none_for_unknown_ids() {
        let task = titled("first", 1);
        let idx = TaskIndex::new([task.clone()]);

        assert_eq!(idx.get(task.id), Some(&task));
        assert_eq!(idx.get(crate::ids::TaskId::new()), None);
    }

    #[test]
    fn inbox_queue_is_oldest_first() {
        let older = Task::new("old", ts(10)).unwrap();
        let newer = Task::new("new", ts(20)).unwrap();
        let idx = TaskIndex::new([newer.clone(), older.clone()]);

        let q = idx.inbox_queue(ts(30));
        assert_eq!(q[0].id, older.id);
        assert_eq!(q[1].id, newer.id);
    }

    #[test]
    fn inbox_queue_breaks_created_at_ties_by_id() {
        let first = titled("first", 7);
        let second = titled("second", 7);
        assert!(first.id < second.id, "task ids grow monotonically");

        let idx = TaskIndex::new([second.clone(), first.clone()]);
        let ids: Vec<_> = idx
            .inbox_queue(ts(10))
            .into_iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [first.id, second.id]);
    }

    #[test]
    fn inbox_queue_keeps_only_inbox_tasks() {
        let inbox = titled("inbox", 10);

        let mut active = titled("active", 5);
        active.state = State::Active;

        let mut done = titled("done", 1);
        done.complete(ts(2)).unwrap();

        let idx = TaskIndex::new([active, done, inbox.clone()]);
        let ids: Vec<_> = idx
            .inbox_queue(ts(30))
            .into_iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [inbox.id]);
    }

    #[test]
    fn inbox_queue_hides_tasks_snoozed_into_the_future() {
        let mut snoozed = titled("snoozed", 10);
        snoozed.snooze(ts(10), ts(100)).unwrap();
        let visible = titled("visible", 20);
        let idx = TaskIndex::new([snoozed.clone(), visible.clone()]);

        let ids: Vec<_> = idx
            .inbox_queue(ts(50))
            .into_iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [visible.id]);

        let ids: Vec<_> = idx
            .inbox_queue(ts(100))
            .into_iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [snoozed.id, visible.id]);
    }

    #[test]
    fn project_filter_excludes_other_projects() {
        let alpha = ProjectId::new();
        let beta = ProjectId::new();

        let mut in_alpha = titled("alpha", 10);
        in_alpha.project_id = Some(alpha);

        let mut in_beta = titled("beta", 20);
        in_beta.project_id = Some(beta);

        let unassigned = titled("unassigned", 30);

        let idx = TaskIndex::new([in_beta, unassigned, in_alpha]);

        let q = Query {
            project: Some(alpha),
            ..q_at(ts(50))
        };
        let titles: Vec<&str> = idx
            .query(&q)
            .iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, ["alpha"]);
    }

    #[test]
    fn section_filter_matches_only_that_section() {
        let project = ProjectId::new();
        let now_section = SectionId::new();
        let next_section = SectionId::new();

        let mut in_now = titled("now", 10);
        in_now.project_id = Some(project);
        in_now.section_id = Some(now_section);

        let mut in_next = titled("next", 20);
        in_next.project_id = Some(project);
        in_next.section_id = Some(next_section);

        let without_section = titled("without section", 30);

        let idx = TaskIndex::new([in_next, without_section, in_now]);

        let q = Query {
            section: Some(now_section),
            ..q_at(ts(50))
        };
        let titles: Vec<&str> = idx
            .query(&q)
            .iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, ["now"]);
    }

    #[test]
    fn block_filter_matches_only_that_block() {
        let wanted = BlockId::new();
        let other = BlockId::new();

        let mut in_wanted = titled("wanted", 10);
        in_wanted.plan(Some(wanted), Some(0), ts(2));

        let mut in_other = titled("other", 20);
        in_other.plan(Some(other), Some(0), ts(2));

        let unplanned = titled("unplanned", 30);

        let idx = TaskIndex::new([in_other, unplanned, in_wanted]);

        let q = Query {
            block: Some(wanted),
            ..q_at(ts(50))
        };
        let titles: Vec<&str> = idx
            .query(&q)
            .iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, ["wanted"]);

        let q = Query {
            block: Some(BlockId::new()),
            ..q_at(ts(50))
        };
        assert_eq!(idx.query(&q).len(), 0);
    }

    #[test]
    fn tasks_in_block_follow_planned_order_and_skip_terminal() {
        let block = BlockId::new();
        let other = BlockId::new();

        let mut third = titled("third", 1);
        third.plan(Some(block), None, ts(2));

        let mut second = titled("second", 1);
        second.plan(Some(block), Some(2), ts(2));

        let mut first = titled("first", 1);
        first.plan(Some(block), Some(0), ts(2));

        // A stale terminal row can still carry a block; the day read drops it.
        let mut terminal = titled("terminal", 1);
        terminal.plan(Some(block), Some(1), ts(2));
        terminal.state = State::Done;

        let mut elsewhere = titled("elsewhere", 1);
        elsewhere.plan(Some(other), Some(0), ts(2));

        let idx = TaskIndex::new([
            third.clone(),
            terminal,
            elsewhere,
            second.clone(),
            first.clone(),
        ]);

        let ids: Vec<_> = idx
            .tasks_in_block(block)
            .iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [first.id, second.id, third.id]);
        assert_eq!(idx.tasks_in_block(BlockId::new()).len(), 0);
    }

    #[test]
    fn unscheduled_active_keeps_only_visible_active_unplanned_tasks() {
        let mut planned = titled("planned", 1);
        planned.state = State::Active;
        planned.plan(Some(BlockId::new()), Some(0), ts(2));

        let mut done = titled("done", 1);
        done.state = State::Done;

        let inbox = titled("inbox", 1);

        let mut urgent = titled("urgent", 5);
        urgent.state = State::Active;
        urgent.priority = Priority::P1;

        let mut snoozed = titled("snoozed", 5);
        snoozed.state = State::Active;
        snoozed.snooze(ts(5), ts(100)).unwrap();

        let idx = TaskIndex::new([planned, done, inbox, snoozed.clone(), urgent.clone()]);

        let ids: Vec<_> = idx
            .unscheduled_active(ts(50), date(1970, 1, 1))
            .iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [urgent.id]);

        let ids: Vec<_> = idx
            .unscheduled_active(ts(100), date(1970, 1, 1))
            .iter()
            .map(|task| task.id)
            .collect();
        assert_eq!(ids, [urgent.id, snoozed.id]);
    }

    #[test]
    fn project_and_section_filters_must_both_match() {
        let alpha = ProjectId::new();
        let beta = ProjectId::new();
        let shared_section = SectionId::new();

        let mut right_project = titled("right project", 10);
        right_project.project_id = Some(alpha);
        right_project.section_id = Some(shared_section);

        let mut wrong_project = titled("wrong project", 10);
        wrong_project.project_id = Some(beta);
        wrong_project.section_id = Some(shared_section);

        let mut right_project_without_section = titled("no section", 10);
        right_project_without_section.project_id = Some(alpha);

        let idx = TaskIndex::new([wrong_project, right_project_without_section, right_project]);

        let q = Query {
            project: Some(alpha),
            section: Some(shared_section),
            ..q_at(ts(50))
        };
        let titles: Vec<&str> = idx
            .query(&q)
            .iter()
            .map(|task| task.title.as_str())
            .collect();
        assert_eq!(titles, ["right project"]);
    }

    #[test]
    fn wip_count_counts_started_active_tasks_only() {
        let mut unstarted_active = titled("unstarted active", 1);
        unstarted_active.state = State::Active;

        let mut started_waiting = titled("started waiting", 2);
        started_waiting.state = State::Waiting;
        started_waiting.started_at = Some(ts(3));

        let mut started_inbox = titled("started inbox", 4);
        started_inbox.started_at = Some(ts(5));

        let idx = TaskIndex::new([
            started_task(),
            started_task(),
            unstarted_active,
            started_waiting,
            started_inbox,
        ]);

        assert_eq!(idx.wip_count(), 2);
    }

    #[test]
    fn project_counts_count_non_terminal_tasks_per_project() {
        let alpha = ProjectId::new();
        let beta = ProjectId::new();
        let finished_only = ProjectId::new();

        let mut alpha_inbox = titled("alpha inbox", 10);
        alpha_inbox.project_id = Some(alpha);

        let mut alpha_active = titled("alpha active", 11);
        alpha_active.project_id = Some(alpha);
        alpha_active.state = State::Active;

        let mut alpha_waiting = titled("alpha waiting", 12);
        alpha_waiting.project_id = Some(alpha);
        alpha_waiting.state = State::Waiting;

        let mut alpha_done = titled("alpha done", 13);
        alpha_done.project_id = Some(alpha);
        alpha_done.complete(ts(14)).unwrap();

        let mut beta_dropped = titled("beta dropped", 15);
        beta_dropped.project_id = Some(beta);
        beta_dropped.drop_task(ts(16)).unwrap();

        let mut beta_inbox = titled("beta inbox", 17);
        beta_inbox.project_id = Some(beta);

        let mut only_finished = titled("only finished", 18);
        only_finished.project_id = Some(finished_only);
        only_finished.complete(ts(19)).unwrap();

        let unassigned = titled("unassigned", 20);

        let idx = TaskIndex::new([
            alpha_done,
            beta_dropped,
            unassigned,
            alpha_waiting,
            beta_inbox,
            alpha_active,
            only_finished,
            alpha_inbox,
        ]);

        assert_eq!(idx.project_counts(), [(alpha, 3), (beta, 1)]);
    }

    /// An active copy of a series repeating every three days, due on `due`.
    fn recurring_copy(title: &str, due: LocalDate) -> Task {
        let mut task = titled(title, 1);
        task.state = State::Active;
        task.due_on = Some(due);
        task.recurrence = Some(crate::recurrence::Recurrence::EveryDays(3));
        task.recur_anchor = Some(due);
        task.series_id = Some(task.id);
        task
    }

    fn dated(today: LocalDate) -> Query {
        Query {
            today: Some(today),
            ..q_at(ts(50))
        }
    }

    #[test]
    fn upcoming_copies_are_hidden_until_due() {
        let today = date(2026, 12, 8);
        let copy = recurring_copy("water the plants", date(2026, 12, 11));
        let idx = TaskIndex::new([copy.clone()]);

        assert_eq!(idx.query(&dated(today)).len(), 0);
        assert_eq!(idx.unscheduled_active(ts(50), today).len(), 0);
        assert_eq!(idx.search("plants", ts(50), today).len(), 0);

        let shown = Query {
            include_snoozed: true,
            ..dated(today)
        };
        assert_eq!(idx.query(&shown)[0].id, copy.id);

        // The day it falls due it is an ordinary task again.
        let due = date(2026, 12, 11);
        assert_eq!(idx.query(&dated(due)).len(), 1);
        assert_eq!(idx.unscheduled_active(ts(50), due).len(), 1);
        assert_eq!(idx.search("plants", ts(50), due).len(), 1);
        // A query with no date never hides it.
        assert_eq!(idx.query(&q_at(ts(50))).len(), 1);
    }

    #[test]
    fn inbox_recurring_task_is_not_upcoming() {
        let today = date(2026, 12, 8);
        let mut inbox = recurring_copy("water the plants", date(2026, 12, 11));
        inbox.state = State::Inbox;
        let idx = TaskIndex::new([inbox.clone()]);

        assert_eq!(idx.inbox_queue(ts(50))[0].id, inbox.id);
        assert_eq!(idx.query(&dated(today))[0].id, inbox.id);
        assert_eq!(idx.search("plants", ts(50), today).len(), 1);
    }

    #[test]
    fn a_non_recurring_task_due_later_stays_visible() {
        let today = date(2026, 12, 8);
        let mut later = titled("file the taxes", 1);
        later.state = State::Active;
        later.due_on = Some(date(2026, 12, 11));
        let idx = TaskIndex::new([later.clone()]);

        assert_eq!(idx.query(&dated(today))[0].id, later.id);
        assert_eq!(idx.unscheduled_active(ts(50), today)[0].id, later.id);
        assert_eq!(idx.search("taxes", ts(50), today)[0].id, later.id);
    }

    fn arb_state() -> impl Strategy<Value = State> {
        prop_oneof![
            Just(State::Inbox),
            Just(State::Active),
            Just(State::Waiting),
            Just(State::Done),
            Just(State::Dropped),
        ]
    }

    proptest! {
        #[test]
        fn hidden_iff_upcoming_copy_or_future_snooze(
            state in arb_state(),
            due in proptest::option::of(-5i32..5),
            repeats in any::<bool>(),
            snooze in proptest::option::of(0i64..200),
        ) {
            let today = date(2026, 12, 8);
            let mut task = titled("chore", 1);
            task.state = state;
            task.due_on = due.map(|n| today.saturating_add(jiff::ToSpan::days(n)));
            if repeats {
                task.recurrence = Some(crate::recurrence::Recurrence::EveryDays(1));
                task.recur_anchor = task.due_on;
            }
            task.snooze_until = snooze.map(ts);
            let now = ts(100);
            let idx = TaskIndex::new([task.clone()]);
            let q = Query { today: Some(today), ..q_at(now) };

            let upcoming = state == State::Active
                && repeats
                && task.due_on.is_some_and(|due| due > today);
            let snoozed = task.snooze_until.is_some_and(|until| until > now);
            let hidden = upcoming || snoozed;

            prop_assert_eq!(idx.query(&q).is_empty(), hidden);
            prop_assert_eq!(idx.search("chore", now, today).is_empty(), hidden);
            prop_assert_eq!(
                idx.query(&Query { include_snoozed: true, ..q }).len(),
                1
            );
        }
    }

    proptest! {
        #[test]
        fn ordering_is_total(priorities in prop::collection::vec(0u8..4, 1..50)) {
            let tasks = priorities.iter().map(|p| task_with_priority(*p));
            let idx = TaskIndex::new(tasks);
            let out = idx.query(&q_at(ts(10)));
            for w in out.windows(2) {
                let (a, b) = (w[0], w[1]);
                prop_assert!(sort_key(a) <= sort_key(b));
            }
        }
    }
}
