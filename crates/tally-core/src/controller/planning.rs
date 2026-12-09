//! Day planning: rollover, proposals, accepting a plan, placing and unplanning tasks.

use std::collections::HashMap;

use serde_json::Value;

use crate::day::BlockId;
use crate::entities::ProjectId;
use crate::error::DomainError;
use crate::held;
use crate::ids::TaskId;
use crate::planner;
use crate::ports::{EventKind, TaskSink};
use crate::query::Query;
use crate::task::{State, Task};
use crate::time::{LocalDate, Timestamp};

use super::{Change, Controller, audit_event, block_failure, entity_event, snapshot};

impl<S: TaskSink> Controller<S> {
    /// Clears every plan whose block is missing or dated before `today`.
    ///
    /// A task is stale when its `block_id` names a block that no longer exists
    /// or a block on an earlier date. A plan made for a later date, such as a
    /// next-day defer, survives until that date arrives; when the rollover runs
    /// on the block's own date the plan is kept. Each stale task is unplanned
    /// with one [`EventKind::TaskPlanned`] event carrying its before and after
    /// snapshot, and the index is updated after every write.
    ///
    /// Startup and every local-date change call this before materialising the
    /// new day, so an earlier day's plan never leaks into today's proposal or
    /// WIP calculations. It is safe to call when nothing is stale: no writes
    /// and no events happen then. The caller may repeat the call; a task
    /// already unplanned is not touched.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::Persistence`] when the sink rejects a write. Tasks
    /// cleared before the failure stay cleared in the store and in memory.
    pub fn rollover(&mut self, today: LocalDate) -> Result<Vec<TaskId>, DomainError> {
        let now = self.now();
        let mut block_dates: HashMap<BlockId, LocalDate> =
            HashMap::with_capacity(self.blocks.len());
        for block in self.blocks.iter() {
            block_dates.entry(block.id).or_insert(block.date);
        }
        let stale: Vec<Task> = self
            .index
            .filter_sorted(|task| {
                task.block_id
                    .is_some_and(|block| block_dates.get(&block).is_none_or(|&date| date < today))
            })
            .into_iter()
            .cloned()
            .collect();
        let mut unplanned = Vec::with_capacity(stale.len());
        for task in stale {
            let before = snapshot(&task);
            let mut updated = task.clone();
            updated.plan(None, None, now);
            let event = audit_event(
                Some(task.id),
                EventKind::TaskPlanned,
                now,
                Some(before),
                Some(snapshot(&updated)),
            );
            self.sink.commit_update(&updated, &event)?;
            self.index.upsert(updated);
            unplanned.push(task.id);
        }
        Ok(unplanned)
    }

    /// Returns the tasks the planner may place: active, unplanned, visible, and
    /// not waiting in the held lane.
    pub(super) fn planning_candidates(&self, now: Timestamp) -> Vec<&Task> {
        let query = Query {
            states: vec![State::Active],
            today: Some(self.today()),
            ..Query::new(now)
        };
        self.index
            .query(&query)
            .into_iter()
            .filter(|task| task.block_id.is_none() && !self.is_held(task.id))
            .collect()
    }

    /// Returns the minutes already committed to each block by planned tasks.
    pub(super) fn planned_minutes(&self) -> HashMap<BlockId, u16> {
        let mut used: HashMap<BlockId, u16> = HashMap::new();
        for task in self.index.iter() {
            if task.is_terminal() {
                continue;
            }
            let Some(block_id) = task.block_id else {
                continue;
            };
            let minutes = task
                .estimate_min
                .unwrap_or_else(|| task.kind.default_estimate_min());
            let entry = used.entry(block_id).or_insert(0);
            *entry = entry.saturating_add(minutes);
        }
        used
    }

    /// Returns whole days since each project last had a block on or before
    /// `date`, for every project that has at least one such block.
    ///
    /// A project that has never had a block is absent from the map and receives
    /// no starvation bonus.
    pub(super) fn project_idle_days(&self, date: LocalDate) -> HashMap<ProjectId, u32> {
        let mut latest: HashMap<ProjectId, LocalDate> = HashMap::new();
        for block in self.blocks.iter() {
            let Some(project) = block.project_id else {
                continue;
            };
            if block.date > date {
                continue;
            }
            latest
                .entry(project)
                .and_modify(|current| *current = (*current).max(block.date))
                .or_insert(block.date);
        }
        latest
            .into_iter()
            .map(|(project, last)| {
                let days = (date - last).get_days().max(0);
                (project, u32::try_from(days).unwrap_or(0))
            })
            .collect()
    }

    /// Builds the assignments and orders for one day's proposal.
    ///
    /// Tasks already planned into a block keep their slots and minutes. If a
    /// proposal item no longer fits after recomputation, the plan is stale and
    /// nothing is written.
    fn plan_assignments(
        &self,
        date: LocalDate,
    ) -> Result<Vec<(TaskId, BlockId, u16)>, DomainError> {
        let proposal = self.proposal(date);
        let mut assignments = Vec::new();
        for block in &proposal.blocks {
            assignments.extend(self.assignments_for(block)?);
        }
        Ok(assignments)
    }

    /// Returns the proposal items in `block` ordered after any tasks already
    /// planned into it.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::PlanStale`] when the proposal items no longer fit
    /// the block's remaining capacity.
    pub(super) fn assignments_for(
        &self,
        block: &crate::planner::BlockProposal,
    ) -> Result<Vec<(TaskId, BlockId, u16)>, DomainError> {
        let mut used_min: u16 = 0;
        let mut next_order: u16 = 0;
        for task in self.index.iter() {
            if task.is_terminal() || task.block_id != Some(block.block_id) {
                continue;
            }
            let minutes = task
                .estimate_min
                .unwrap_or_else(|| task.kind.default_estimate_min());
            used_min = used_min.saturating_add(minutes);
            if let Some(order) = task.planned_order {
                next_order = next_order.max(order.saturating_add(1));
            }
        }
        let proposed_min = block
            .items
            .iter()
            .try_fold(0_u16, |total, item| total.checked_add(item.minutes))
            .ok_or(DomainError::PlanStale)?;
        let total = used_min
            .checked_add(proposed_min)
            .ok_or(DomainError::PlanStale)?;
        if total > block.capacity_min {
            return Err(DomainError::PlanStale);
        }
        let mut assignments = Vec::with_capacity(block.items.len());
        for item in &block.items {
            assignments.push((item.task_id, block.block_id, next_order));
            next_order = next_order.saturating_add(1);
        }
        Ok(assignments)
    }

    /// Writes every assignment and the plan event in one sink call, then
    /// updates the index.
    fn commit_plan(
        &mut self,
        date: LocalDate,
        assignments: &[(TaskId, BlockId, u16)],
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        // A held task is never planned. The candidate set already excludes the
        // lane; this filter is the last line of defence for direct callers.
        let assignments: Vec<(TaskId, BlockId, u16)> = assignments
            .iter()
            .copied()
            .filter(|(task_id, _, _)| !self.is_held(*task_id))
            .collect();
        if assignments.is_empty() {
            return Ok(Change::PlanAccepted(date));
        }
        let items: Vec<Value> = assignments
            .iter()
            .map(|(task, block, order)| {
                serde_json::json!({
                    "task_id": task.to_string(),
                    "block_id": block.to_string(),
                    "planned_order": order,
                })
            })
            .collect();
        let event = entity_event(
            EventKind::PlanAccepted,
            now,
            None,
            Some(serde_json::json!({
                "date": date.to_string(),
                "assignments": items,
            })),
        );
        self.sink
            .commit_plan(&assignments, &event)
            .map_err(block_failure)?;
        for (task_id, block_id, order) in &assignments {
            if let Some(mut task) = self.index.get(*task_id).cloned() {
                task.plan(Some(*block_id), Some(*order), now);
                self.index.upsert(task);
            }
        }
        Ok(Change::PlanAccepted(date))
    }

    pub(super) fn accept_plan(
        &mut self,
        date: LocalDate,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let assignments = self.plan_assignments(date)?;
        self.commit_plan(date, &assignments, now)
    }

    pub(super) fn accept_block(
        &mut self,
        block_id: BlockId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(block) = self.blocks.iter().find(|block| block.id == block_id) else {
            return Err(DomainError::BlockNotFound(block_id));
        };
        let date = block.date;
        let proposal = self.proposal(date);
        let assignments = match proposal
            .blocks
            .iter()
            .find(|candidate| candidate.block_id == block_id)
        {
            Some(candidate) => self.assignments_for(candidate)?,
            None => Vec::new(),
        };
        self.commit_plan(date, &assignments, now)
    }

    /// Plans `id` into a block on `date` (the planner's next-fit, so kind,
    /// flexibility and room all count). Free room comes first: a block whose
    /// accepted work and proposal still leave space. Only when no block has
    /// such room does it take the first block with room for accepted work,
    /// which re-flows the proposal there. On today the clock applies: a block
    /// that is already over is skipped.
    pub(super) fn place_task(
        &mut self,
        id: TaskId,
        date: LocalDate,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        if task.is_terminal() || task.state == State::Waiting || self.is_held(id) {
            return Err(DomainError::NotPlaceable);
        }
        let (today, zone) = self.clock.local_calendar(now);
        if date < today {
            return Err(DomainError::PlacePastDay);
        }
        let after_min = (date == today).then(|| held::minute_of_day(now, &zone));
        let minutes = task
            .estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min());
        // The task's own minutes leave its current block before the fit.
        let mut accepted = self.planned_minutes();
        if let Some(current) = task.block_id
            && let Some(used) = accepted.get_mut(&current)
        {
            *used = used.saturating_sub(minutes);
        }
        let mut with_proposal = accepted.clone();
        for block in self.proposal(date).blocks {
            let proposed: u16 = block
                .items
                .iter()
                .filter(|item| item.task_id != id)
                .map(|item| item.minutes)
                .fold(0, u16::saturating_add);
            let entry = with_proposal.entry(block.block_id).or_insert(0);
            *entry = entry.saturating_add(proposed);
        }
        let fit = planner::next_fit(&self.blocks, &task, date, &with_proposal, after_min)
            .or_else(|| planner::next_fit(&self.blocks, &task, date, &accepted, after_min));
        let Some((block, _)) = fit else {
            return Err(DomainError::NoRoom);
        };
        let order = self.next_order(block, &[id]);
        self.commit_plan(date, &[(id, block, order)], now)?;
        Ok(Change::TaskPlanned(id))
    }

    /// Plans `id` into the chosen `block`. The same rules as the planner's
    /// fit, minus the choice: the kind must suit a committed block and the
    /// accepted work must leave room. An inbox task is accepted on the way
    /// (one write, one undo), and a task moves out of any block it was in.
    pub(super) fn plan_into(
        &mut self,
        id: TaskId,
        block_id: BlockId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(task) = self.index.get(id).cloned() else {
            return Err(DomainError::NotFound(id));
        };
        if task.is_terminal() || task.state == State::Waiting || self.is_held(id) {
            return Err(DomainError::NotPlaceable);
        }
        let Some(block) = self.block(block_id).cloned() else {
            return Err(DomainError::BlockNotFound(block_id));
        };
        if block.date < self.clock.local_calendar(now).0 {
            return Err(DomainError::PlacePastDay);
        }
        if task.block_id == Some(block_id) && task.state != State::Inbox {
            return Ok(Change::TaskPlanned(id));
        }
        if !planner::task_fits(&task, &block) {
            return Err(DomainError::BlockWrongKind);
        }
        let minutes = task
            .estimate_min
            .unwrap_or_else(|| task.kind.default_estimate_min());
        let mut used = self.block_used_min(block_id);
        if task.block_id == Some(block_id) {
            used = used.saturating_sub(minutes);
        }
        if used.saturating_add(minutes) > block.duration_min() {
            return Err(DomainError::BlockFull);
        }
        let order = self.next_order(block_id, &[id]);
        let before = snapshot(&task);
        let mut updated = task;
        if updated.state == State::Inbox {
            updated.state = State::Active;
            updated.activated_at.get_or_insert(now);
        }
        updated.plan(Some(block_id), Some(order), now);
        let event = audit_event(
            Some(id),
            EventKind::TaskPlanned,
            now,
            Some(before),
            Some(snapshot(&updated)),
        );
        self.sink.commit_update(&updated, &event)?;
        self.index.upsert(updated);
        Ok(Change::TaskPlanned(id))
    }

    pub(super) fn unplan_task(
        &mut self,
        id: TaskId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if current.block_id.is_none() && current.planned_order.is_none() {
            return Ok(Change::TaskPlanned(id));
        }
        let before = snapshot(current);
        let mut updated = current.clone();
        updated.plan(None, None, now);
        let event = audit_event(
            Some(id),
            EventKind::TaskPlanned,
            now,
            Some(before),
            Some(snapshot(&updated)),
        );
        self.sink.commit_update(&updated, &event)?;
        self.index.upsert(updated);
        Ok(Change::TaskPlanned(id))
    }

    /// Returns the next free order in `block`, ignoring `excluded` tasks.
    pub(super) fn next_order(&self, block: BlockId, excluded: &[TaskId]) -> u16 {
        let mut next = 0_u16;
        for task in self.index.iter() {
            if task.is_terminal() || task.block_id != Some(block) || excluded.contains(&task.id) {
                continue;
            }
            if let Some(order) = task.planned_order {
                next = next.max(order.saturating_add(1));
            }
        }
        next
    }
}
