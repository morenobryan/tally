//! The held lane: holding urgent work, previews, expiry, and resolution.

use jiff::ToSpan;
use serde_json::Value;

use crate::day::{Block, BlockId, HeldId, HeldItem, ProposedAction};
use crate::error::DomainError;
use crate::held::{self, ExpireHeldError, HeldResolution, SwapPreview, should_hold};
use crate::ids::TaskId;
use crate::planner;
use crate::ports::{Event, EventKind, TaskSink};
use crate::task::{State, Task};
use crate::time::{LocalDate, Timestamp};

use super::{Change, Controller, REFLOW_NOTICE, audit_event, snapshot};

impl<S: TaskSink> Controller<S> {
    /// Returns the held lane, oldest arrival first.
    ///
    /// Rows for tasks that are finished, dropped, or gone are not shown; they
    /// do not occupy a slot and wait only for cleanup.
    #[must_use]
    pub fn held(&self) -> Vec<&HeldItem> {
        self.live_held().collect()
    }

    /// Returns the cost of swapping `id` into today's plan.
    ///
    /// Returns [`None`] when the item is unknown, its task is terminal or
    /// already planned, or no block today can take the task. In that last case
    /// the only viable resolution is [`HeldResolution::Defer`].
    #[must_use]
    pub fn hold_preview(&self, id: HeldId) -> Option<SwapPreview> {
        let item = self.held.iter().find(|item| item.id == id)?;
        let task = self.index.get(item.task_id)?;
        let now = self.now();
        let (today, zone) = self.clock.local_calendar(now);
        self.swap_preview(task, today, now, &zone)
    }

    /// Resolves every held item whose expiry is at or before `now` as
    /// [`HeldResolution::Defer`].
    ///
    /// Expired items are never deleted outright: deferring plans the task when
    /// a block has room and otherwise leaves it active and unplanned. A row
    /// whose task no longer exists is dismissed and skipped.
    ///
    /// # Errors
    ///
    /// Returns [`ExpireHeldError::error`] when the sink rejects a resolution,
    /// together with the ids resolved before the failure.
    pub fn expire_held(&mut self, now: Timestamp) -> Result<Vec<HeldId>, ExpireHeldError> {
        let mut expired: Vec<HeldItem> = self
            .held
            .iter()
            .filter(|item| item.expires_at <= now)
            .cloned()
            .collect();
        expired.sort_by_key(|item| (item.arrived_at, item.id));
        let mut resolved = Vec::with_capacity(expired.len());
        for item in expired {
            let action = if self.index.get(item.task_id).is_some() {
                HeldResolution::Defer
            } else {
                HeldResolution::Dismiss
            };
            match self.resolve_held(item.id, action, now) {
                Ok(_) => resolved.push(item.id),
                Err(error) => return Err(ExpireHeldError { resolved, error }),
            }
        }
        Ok(resolved)
    }

    /// Builds a swap preview for `task` from the current index.
    fn swap_preview(
        &self,
        task: &Task,
        today: LocalDate,
        now: Timestamp,
        zone: &jiff::tz::TimeZone,
    ) -> Option<SwapPreview> {
        let blocks: Vec<Block> = self.blocks(today).into_iter().cloned().collect();
        let planned: Vec<Task> = self
            .index
            .filter_sorted(|candidate| !candidate.is_terminal() && candidate.block_id.is_some())
            .into_iter()
            .cloned()
            .collect();
        let idle_days = self.project_idle_days(today);
        let minute = held::minute_of_day(now, zone);
        held::swap_preview(task, &blocks, &planned, minute, today, now, &idle_days)
    }

    /// Returns held rows whose task still exists and is not terminal.
    fn live_held(&self) -> impl Iterator<Item = &HeldItem> + '_ {
        self.held.iter().filter(|item| {
            self.index
                .get(item.task_id)
                .is_some_and(|task| !task.is_terminal())
        })
    }

    /// Returns the held row for `id`, if any.
    pub(super) fn held_for_task(&self, id: TaskId) -> Option<HeldId> {
        self.held
            .iter()
            .find(|item| item.task_id == id)
            .map(|item| item.id)
    }

    /// Returns whether `id` currently has a held row.
    pub(super) fn is_held(&self, id: TaskId) -> bool {
        self.held.iter().any(|item| item.task_id == id)
    }

    pub(super) fn hold(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        if task.is_terminal() {
            return Err(DomainError::NotUrgent);
        }
        // Waiting work belongs to the chase lane. This is also the defensive
        // guard for a stale held row: no new item is created for it.
        if task.state == State::Waiting {
            return Err(DomainError::NotUrgent);
        }
        // R5: one item per task. A repeated hold keeps the original entry.
        if let Some(existing) = self.held_for_task(id) {
            return Ok(Change::Held(existing));
        }
        if task.block_id.is_some() {
            return Err(DomainError::NotUrgent);
        }
        if self.live_held().count() >= held::HELD_MAX {
            return Err(DomainError::HeldFull);
        }

        let (today, zone) = self.clock.local_calendar(now);
        let blocks: Vec<Block> = self.blocks(today).into_iter().cloned().collect();
        let expires_at = held::expires_at(&blocks, today, now, &zone);
        let proposed_action = if self.swap_preview(&task, today, now, &zone).is_some() {
            ProposedAction::Swap
        } else {
            ProposedAction::Defer
        };
        let item = HeldItem {
            id: HeldId::new(),
            task_id: id,
            arrived_at: now,
            expires_at,
            proposed_action,
            created_at: now,
        };
        let event = audit_event(
            Some(id),
            EventKind::HeldArrived,
            now,
            None,
            Some(snapshot(&task)),
        );
        self.sink.commit_hold(&item, &event)?;
        self.held.push(item.clone());
        self.held.sort_by_key(|entry| (entry.arrived_at, entry.id));
        Ok(Change::Held(item.id))
    }

    /// Adds a newly urgent task to the lane without failing its command.
    ///
    /// Capture, triage, and a priority change have already committed when this
    /// runs. A full lane or a rejected held write leaves the task out of the
    /// lane; the primary command still succeeds.
    pub(super) fn maybe_auto_hold(&mut self, id: TaskId, now: Timestamp) {
        let today = self.clock.local_calendar(now).0;
        let qualifies = self
            .index
            .get(id)
            .is_some_and(|task| should_hold(task, today))
            && !self.blocks(today).is_empty();
        if qualifies && self.hold(id, now).is_ok() {
            self.mark_due_hold_checked(id, today, now);
        }
    }

    /// Records that a recurring copy due by `today` met the held lane, so the
    /// launch and midnight check ([`Self::hold_due_recurring`]) does not hold
    /// it again after a dismissal. Inside a command the write belongs to that
    /// command's journal entry. A rejected write leaves the copy unmarked.
    fn mark_due_hold_checked(&mut self, id: TaskId, today: LocalDate, now: Timestamp) {
        let Some(task) = self.index.get(id).cloned() else {
            return;
        };
        if task.recurrence.is_none()
            || task.due_on.is_none_or(|due| due > today)
            || task.due_hold_checked_on == Some(today)
        {
            return;
        }
        let before = snapshot(&task);
        let mut updated = task;
        updated.due_hold_checked_on = Some(today);
        let event = audit_event(
            Some(id),
            EventKind::TaskEdited,
            now,
            Some(before),
            Some(snapshot(&updated)),
        );
        if self.sink.commit_update(&updated, &event).is_ok() {
            self.index.upsert(updated);
        }
    }

    /// Resolves one held row by swapping, deferring, or dismissing it.
    ///
    /// Defer tries today first, respecting the current local minute. When no
    /// block today fits, it repairs tomorrow's stored weekday template
    /// (creating only missing intervals) and retries against tomorrow from the
    /// start of the day. The materialised blocks are written without their own
    /// journal entries so the whole resolution remains one undo unit.
    ///
    /// Defer and Swap also re-flow today's flexible blocks here, after the
    /// resolution commits, rather than as a second command from the UI. The
    /// re-flow writes its own block events but no journal entry, so the one
    /// entry recorded by `dispatch` covers the held row, the tasks, and every
    /// moved block; one undo restores the pre-resolution day.
    ///
    /// A no-fit result still leaves tomorrow's repaired template in place: the
    /// held row is removed and the task stays unplanned with a notice. The
    /// blocks are not rolled back because they are useful on their own and a
    /// retry would otherwise repeat the same work.
    pub(super) fn resolve_held(
        &mut self,
        id: HeldId,
        action: HeldResolution,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(item) = self.held.iter().find(|item| item.id == id).cloned() else {
            return Err(DomainError::HeldNotFound(id));
        };
        let task = self.index.get(item.task_id).cloned();
        if task.is_none() && action != HeldResolution::Dismiss {
            return Err(DomainError::NotFound(item.task_id));
        }
        let (today, zone) = self.clock.local_calendar(now);

        let mut unplan: Vec<TaskId> = Vec::new();
        let mut assignments: Vec<(TaskId, BlockId, u16)> = Vec::new();
        let mut notice = None;
        let mut skip_reflow = false;

        if let Some(task) = task.as_ref() {
            if task.is_terminal() {
                if action != HeldResolution::Dismiss {
                    notice = Some("the task is already finished; nothing was planned");
                }
            } else if task.state == State::Waiting {
                // A waiting task belongs to the chase lane, so a stale held
                // row must never plan it or re-flow the day. Dismiss still
                // removes the row.
                if action != HeldResolution::Dismiss {
                    notice = Some("the task is waiting on its assignee; nothing was planned");
                }
                skip_reflow = true;
            } else {
                match action {
                    HeldResolution::Swap => {
                        let Some(preview) = self.swap_preview(task, today, now, &zone) else {
                            return Err(DomainError::PlanStale);
                        };
                        unplan = preview
                            .displaced
                            .iter()
                            .map(|(task_id, _)| *task_id)
                            .collect();
                        let order = self.next_order(preview.block_id, &unplan);
                        assignments.push((task.id, preview.block_id, order));
                    }
                    HeldResolution::Defer => {
                        let tomorrow = today.saturating_add(1.day());
                        let minute = held::minute_of_day(now, &zone);
                        let mut used_min = self.planned_minutes();
                        let fit =
                            planner::next_fit(&self.blocks, task, today, &used_min, Some(minute));
                        let fit = if let Some(fit) = fit {
                            Some(fit)
                        } else {
                            // No fit today leaves only tomorrow. Repair its
                            // template first: missing intervals only, so a
                            // partial or customised day is completed. The
                            // blocks are written through dispatch_inner, not
                            // dispatch, so this user action records one journal
                            // entry whose diff includes them; the held
                            // resolution transaction stays the only commit.
                            self.materialise_day_with(tomorrow, true, false)?;
                            used_min = self.planned_minutes();
                            planner::next_fit(&self.blocks, task, tomorrow, &used_min, None)
                        };
                        if let Some((block, _)) = fit {
                            let order = self.next_order(block, &[]);
                            assignments.push((task.id, block, order));
                        } else {
                            notice = Some("no compatible block today or tomorrow; left unplanned");
                        }
                    }
                    HeldResolution::Dismiss => {}
                }
            }
        } else {
            notice = Some("the task no longer exists; removed from the held lane");
        }

        let event =
            self.held_resolved_event(&item, task.as_ref(), action, &unplan, &assignments, now);
        self.sink
            .commit_held_resolution(id, &unplan, &assignments, &event)?;

        self.held.retain(|entry| entry.id != id);
        for task_id in &unplan {
            if let Some(mut displaced) = self.index.get(*task_id).cloned() {
                displaced.plan(None, None, now);
                self.index.upsert(displaced);
            }
        }
        for (task_id, block, order) in &assignments {
            if let Some(mut planned) = self.index.get(*task_id).cloned() {
                planned.plan(Some(*block), Some(*order), now);
                self.index.upsert(planned);
            }
        }
        // A defer or swap changes the plan enough that flexible blocks should
        // return to their earliest free slots. This runs inside the command's
        // before/after snapshot, so one journal entry covers it. A re-flow
        // failure does not undo the resolution that already committed.
        if !skip_reflow && matches!(action, HeldResolution::Defer | HeldResolution::Swap) {
            match self.reflow_day_report(today) {
                Ok((_, true)) if notice.is_none() => notice = Some(REFLOW_NOTICE),
                Ok(_) => {}
                Err(error) => {
                    eprintln!("tally: could not re-flow the day: {error}");
                    notice.get_or_insert(REFLOW_FAILED_NOTICE);
                }
            }
        }
        Ok(Change::HeldResolved { id, notice })
    }

    /// Builds the held-resolution event with enough detail to reconstruct the
    /// decision.
    fn held_resolved_event(
        &self,
        item: &HeldItem,
        task: Option<&Task>,
        action: HeldResolution,
        unplan: &[TaskId],
        assignments: &[(TaskId, BlockId, u16)],
        now: Timestamp,
    ) -> Event {
        let after_task = task.cloned().map(|mut planned| {
            if let Some((_, block, order)) = assignments.first() {
                planned.plan(Some(*block), Some(*order), now);
            }
            planned
        });
        let action = match action {
            HeldResolution::Swap => "swap",
            HeldResolution::Defer => "defer",
            HeldResolution::Dismiss => "dismiss",
        };
        let displaced: Vec<Value> = unplan
            .iter()
            .filter_map(|task_id| {
                self.index.get(*task_id).map(|displaced| {
                    serde_json::json!({
                        "task_id": task_id.to_string(),
                        "block_id": displaced.block_id.map(|block| block.to_string()),
                        "planned_order": displaced.planned_order,
                    })
                })
            })
            .collect();
        let assigned: Vec<Value> = assignments
            .iter()
            .map(|(task_id, block, order)| {
                serde_json::json!({
                    "task_id": task_id.to_string(),
                    "block_id": block.to_string(),
                    "planned_order": order,
                })
            })
            .collect();
        let before = serde_json::json!({
            "held_id": item.id.to_string(),
            "action": action,
            "task": task.map_or(Value::Null, snapshot),
            "displaced": displaced,
            "assignments": Vec::<Value>::new(),
        });
        let after = serde_json::json!({
            "held_id": item.id.to_string(),
            "action": action,
            "task": after_task.as_ref().map_or(Value::Null, snapshot),
            "displaced": displaced,
            "assignments": assigned,
        });
        audit_event(
            Some(item.task_id),
            EventKind::HeldResolved,
            now,
            Some(before),
            Some(after),
        )
    }
}

/// Notice returned when a re-flow after a held resolution failed outright.
const REFLOW_FAILED_NOTICE: &str = "the day could not be re-flowed";
