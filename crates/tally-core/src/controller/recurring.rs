//! Repeating tasks: rules, preferred blocks, and the next copy in a series.

use crate::day::{Flexibility, PreferredBlockFit};
use crate::error::DomainError;
use crate::held;
use crate::ids::TaskId;
use crate::planner;
use crate::ports::{EventKind, TaskSink};
use crate::recurrence::{PreferredBlock, Recurrence};
use crate::task::{Kind, State, Task};
use crate::time::{LocalDate, Timestamp};

use super::{Change, Controller, audit_event, snapshot};

impl<S: TaskSink> Controller<S> {
    /// Offers recurring copies their preferred block on `date`, returning the
    /// ids that were planned.
    ///
    /// A candidate is an active, unplanned, non-held copy with a preferred
    /// block that has not been offered one on `date` yet, due on `date`; on
    /// today an overdue copy is a candidate too, so a missed chore is offered
    /// today's block again. Every candidate gets `date` as its offered marker,
    /// whether or not it is planned, so each copy is offered at most once per
    /// date. A candidate is planned when `date` has a block with the preferred
    /// start minute and kind that admits the task's kind and still has room
    /// for its minutes. A past date plans nothing.
    ///
    /// The writes are not journalled: outside a command they are automatic,
    /// and inside one they belong to that command's entry.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::Persistence`] when the sink rejects a write.
    /// Copies handled before the failure stay as written.
    pub fn plan_recurring(&mut self, date: LocalDate) -> Result<Vec<TaskId>, DomainError> {
        let now = self.now();
        let today = self.clock.local_calendar(now).0;
        if date < today {
            return Ok(Vec::new());
        }
        let mut candidates: Vec<(LocalDate, TaskId)> = self
            .index
            .iter()
            .filter(|task| self.offers_preferred_block(task, date))
            .filter_map(|task| {
                let due = task.due_on?;
                (due == date || (due < date && date == today)).then_some((due, task.id))
            })
            .collect();
        candidates.sort_unstable();
        let mut planned = Vec::new();
        for (_, id) in candidates {
            if self.offer_preferred_block(id, date, now)? {
                planned.push(id);
            }
        }
        Ok(planned)
    }

    /// Returns whether `task` may be offered its preferred block on `date`:
    /// active, unplanned, not held, with a preferred block not yet offered on
    /// `date`.
    fn offers_preferred_block(&self, task: &Task, date: LocalDate) -> bool {
        task.state == State::Active
            && task.pref_block.is_some()
            && task.block_id.is_none()
            && task.pref_block_offered_on != Some(date)
            && !self.is_held(task.id)
    }

    /// Marks `id` as offered on `date` and plans it into its preferred block
    /// there when that block exists and can take it. Returns whether it was
    /// planned. The caller has checked [`Self::offers_preferred_block`].
    fn offer_preferred_block(
        &mut self,
        id: TaskId,
        date: LocalDate,
        now: Timestamp,
    ) -> Result<bool, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Ok(false);
        };
        let target = match self.preferred_block_fit(&task, date) {
            Some(PreferredBlockFit::Takes(block)) => Some(block),
            Some(_) => None,
            None => return Ok(false),
        };
        let before = snapshot(&task);
        let mut updated = task;
        updated.pref_block_offered_on = Some(date);
        let kind = if let Some(block) = target {
            let order = self.next_order(block, &[id]);
            updated.plan(Some(block), Some(order), now);
            EventKind::TaskPlanned
        } else {
            updated.updated_at = now;
            EventKind::TaskEdited
        };
        let event = audit_event(Some(id), kind, now, Some(before), Some(snapshot(&updated)));
        self.sink.commit_update(&updated, &event)?;
        self.index.upsert(updated);
        Ok(target.is_some())
    }

    /// Returns whether `task`'s preferred block on `date` can take it, or
    /// `None` when the task has no preferred block.
    ///
    /// The block is the one starting at the preferred minute, preferring one
    /// of the preferred kind when several start there. A block of the
    /// preferred kind that [`planner::task_fits`] refuses says so first, since
    /// that holds on every day; then, on today, a block that ends at or before
    /// the current local minute has ended. Otherwise it takes the task when
    /// its planned minutes plus the task's estimate fit its length.
    #[must_use]
    pub fn preferred_block_fit(&self, task: &Task, date: LocalDate) -> Option<PreferredBlockFit> {
        let pref = task.pref_block?;
        let blocks = self.blocks(date);
        let at_start = || {
            blocks
                .iter()
                .filter(|block| block.start_min == pref.start_min)
        };
        let Some(block) = at_start()
            .find(|block| block.kind == pref.kind)
            .or_else(|| at_start().next())
        else {
            return Some(PreferredBlockFit::Missing);
        };
        if block.kind != pref.kind {
            return Some(PreferredBlockFit::OtherKind(block.kind));
        }
        if !planner::task_fits(task, block) {
            return Some(PreferredBlockFit::Refuses);
        }
        let now = self.now();
        let (today, zone) = self.clock.local_calendar(now);
        if date == today && block.end_min <= held::minute_of_day(now, &zone) {
            return Some(PreferredBlockFit::Ended);
        }
        let minutes = task
            .estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min());
        if self.block_used_min(block.id).saturating_add(minutes) > block.duration_min() {
            return Some(PreferredBlockFit::Full);
        }
        Some(PreferredBlockFit::Takes(block.id))
    }

    /// Applies the auto-hold rule once to each recurring copy that has fallen
    /// due, returning the ids it held.
    ///
    /// An upcoming copy is never held, and nothing re-checks it when its due
    /// date arrives, so startup and every date change call this after
    /// [`Self::plan_recurring`]. A candidate is a recurring task due on or
    /// before today that is unplanned, not snoozed, not already held, and not
    /// yet checked. Each candidate is marked checked today
    /// ([`Task::due_hold_checked_on`]) and then held when [`should_hold`](crate::held::should_hold) says
    /// so, exactly as after a command; a full lane or a rejected held write
    /// leaves it out. A checked copy is never checked again, so a dismissed
    /// copy stays dismissed across launches and midnights. A day without
    /// blocks holds nothing, so it checks nothing either.
    ///
    /// The writes are not journalled: they are automatic, like the offer.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::Persistence`] when the sink rejects a marker
    /// write. Copies handled before the failure stay as written.
    pub fn hold_due_recurring(&mut self) -> Result<Vec<TaskId>, DomainError> {
        let now = self.now();
        let today = self.clock.local_calendar(now).0;
        if self.blocks(today).is_empty() {
            return Ok(Vec::new());
        }
        let mut due: Vec<(LocalDate, TaskId)> = self
            .index
            .iter()
            .filter(|task| {
                task.recurrence.is_some()
                    && task.block_id.is_none()
                    && task.due_hold_checked_on.is_none()
                    && task.snooze_until.is_none_or(|until| until <= now)
                    && !self.is_held(task.id)
            })
            .filter_map(|task| {
                let due = task.due_on.filter(|due| *due <= today)?;
                Some((due, task.id))
            })
            .collect();
        due.sort_unstable();
        let mut held = Vec::new();
        for (_, id) in due {
            let Some(task) = self.index.get(id).cloned() else {
                continue;
            };
            let before = snapshot(&task);
            let mut updated = task;
            updated.due_hold_checked_on = Some(today);
            updated.updated_at = now;
            let event = audit_event(
                Some(id),
                EventKind::TaskEdited,
                now,
                Some(before),
                Some(snapshot(&updated)),
            );
            self.sink.commit_update(&updated, &event)?;
            self.index.upsert(updated);
            self.maybe_auto_hold(id, now);
            if self.is_held(id) {
                held.push(id);
            }
        }
        Ok(held)
    }

    /// [`Command::SetRecurrence`](super::Command::SetRecurrence): a new rule snaps the due date onto its grid
    /// and anchors there; the same rule changes only the preferred block.
    pub(super) fn set_recurrence(
        &mut self,
        id: TaskId,
        rule: Option<Recurrence>,
        block: Option<PreferredBlock>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        // A block only means something within a series.
        let block = rule.and(block);
        if let Some(block) = block {
            self.check_preferred_block(current.kind, block)?;
        }
        let today = self.clock.local_calendar(now).0;
        let mut candidate = current.clone();
        apply_rule(&mut candidate, rule, block, today);
        if let (Some(due), Some(deadline)) = (candidate.due_on, candidate.deadline_on)
            && due > deadline
        {
            return Err(DomainError::DueAfterDeadline {
                due_on: due,
                deadline_on: deadline,
            });
        }
        if candidate == current {
            return Ok(Change::Updated(id));
        }
        self.transition(
            id,
            now,
            EventKind::TaskEdited,
            Change::Updated(id),
            move |task, now| {
                apply_rule(task, rule, block, today);
                task.updated_at = now;
                Ok(())
            },
        )
    }

    /// Refuses a preferred block that a stored template commits to a kind of
    /// work other than `kind`. A pair absent from every template is accepted:
    /// templates can change later, and it then simply does not match.
    fn check_preferred_block(&self, kind: Kind, block: PreferredBlock) -> Result<(), DomainError> {
        let committed_to_other_kind =
            self.templates
                .iter()
                .flat_map(|(_, entries)| entries)
                .any(|entry| {
                    entry.start_min == block.start_min
                        && entry.kind == block.kind
                        && entry.flexibility == Flexibility::Committed
                        && entry.kind.as_u8() != kind.as_u8()
                });
        if committed_to_other_kind {
            return Err(DomainError::PreferredBlockWrongKind);
        }
        Ok(())
    }

    /// Creates the next copy of the series `id` belongs to, if it repeats.
    ///
    /// Runs after `id`'s completion or drop is committed; see
    /// [`Self::spawn_next_copy`].
    pub(super) fn continue_series(
        &mut self,
        id: TaskId,
        now: Timestamp,
    ) -> Result<Option<(TaskId, LocalDate, bool)>, DomainError> {
        let Some(finished) = self.index.get(id).cloned() else {
            return Ok(None);
        };
        self.spawn_next_copy(&finished, now)
    }

    /// Inserts the open copy that follows `finished`, returning its id, due
    /// date, and whether grid dates were skipped because `finished` was late.
    ///
    /// The next due date is the first grid date strictly after the later of
    /// `finished`'s due date and today. The copy keeps the series' content,
    /// rule, anchor and preferred block, and the deadline's day offset from the
    /// due date; it starts active and unstarted with no plan, snooze or
    /// delegation. It is inserted only after `finished` is committed, so a
    /// failed insert leaves the completion standing rather than two open
    /// copies. Returns `Ok(None)` when `finished` does not repeat.
    fn spawn_next_copy(
        &mut self,
        finished: &Task,
        now: Timestamp,
    ) -> Result<Option<(TaskId, LocalDate, bool)>, DomainError> {
        let (Some(rule), Some(anchor), Some(due)) =
            (finished.recurrence, finished.recur_anchor, finished.due_on)
        else {
            return Ok(None);
        };
        let today = self.clock.local_calendar(now).0;
        let next_due = rule.next_after(anchor, due.max(today));
        let skipped = next_due != rule.next_after(anchor, due);

        let mut next = Task::new(&finished.title, now)?;
        next.notes.clone_from(&finished.notes);
        next.priority = finished.priority;
        next.kind = finished.kind;
        next.project_id = finished.project_id;
        next.section_id = finished.section_id;
        next.estimate_min = finished.estimate_min;
        next.recurrence = finished.recurrence;
        next.recur_anchor = finished.recur_anchor;
        next.series_id = finished.series_id;
        next.pref_block = finished.pref_block;
        next.state = State::Active;
        next.activated_at = Some(now);
        next.due_on = Some(next_due);
        next.deadline_on = finished
            .deadline_on
            .map(|deadline| next_due.saturating_add(deadline - due));

        let event = audit_event(
            Some(next.id),
            EventKind::Captured,
            now,
            None,
            Some(snapshot(&next)),
        );
        self.sink.commit_insert(&next, &event)?;
        let id = next.id;
        self.index.upsert(next);
        // `should_hold` keeps an upcoming copy out of the held lane.
        self.maybe_auto_hold(id, now);
        // A due date whose blocks already exist will not be materialised
        // again, so the copy is offered its preferred block now. The plan is a
        // convenience after the copy is durable: a failed write leaves it
        // unplanned rather than failing the completion.
        if !self.blocks(next_due).is_empty()
            && self
                .index
                .get(id)
                .is_some_and(|copy| self.offers_preferred_block(copy, next_due))
        {
            let _ = self.offer_preferred_block(id, next_due, now);
        }
        Ok(Some((id, next_due, skipped)))
    }
}

/// Sets, changes or clears `task`'s repeat rule and preferred block.
///
/// A rule that differs from the stored one snaps the due date (or `today` when
/// there is none) onto the rule's grid and anchors the series there; the same
/// rule leaves the due date and anchor alone, so only the block changes.
/// Clearing the rule clears the anchor and block but keeps the series id for
/// history. A different block (including none) clears the auto-plan marker so
/// the new block is offered afresh. The state is never touched. `block` must
/// already be validated.
pub(super) fn apply_rule(
    task: &mut Task,
    rule: Option<Recurrence>,
    block: Option<PreferredBlock>,
    today: LocalDate,
) {
    let block = rule.and(block);
    if task.pref_block != block {
        task.pref_block_offered_on = None;
    }
    let Some(rule) = rule else {
        task.recurrence = None;
        task.recur_anchor = None;
        task.pref_block = None;
        return;
    };
    if task.recurrence != Some(rule) {
        let anchor = rule.snap(task.due_on.unwrap_or(today));
        task.recurrence = Some(rule);
        task.recur_anchor = Some(anchor);
        task.due_on = Some(anchor);
        task.series_id.get_or_insert(task.id);
    }
    task.pref_block = block;
}
