//! Time blocks and templates: create, move, edit, materialise, and re-flow.

use jiff::civil::Weekday;

use crate::day::{Block, BlockId, BlockKind, Flexibility, TemplateBlock};
use crate::error::DomainError;
use crate::ids::TaskId;
use crate::planner;
use crate::ports::{EventKind, TaskSink};
use crate::time::{LocalDate, Timestamp};
use crate::undo::UndoOp;

use super::{Change, Command, Controller, NewBlock, block_failure, entity_event, entity_snapshot};

impl<S: TaskSink> Controller<S> {
    pub(super) fn create_block(
        &mut self,
        new: NewBlock,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let NewBlock {
            date,
            start_min,
            end_min,
            kind,
            flexibility,
            project,
            section,
        } = new;
        let mut block = Block::new(date, start_min, end_min, kind, flexibility, now)?;
        if let Some(section_id) = section {
            let Some(found) = self
                .sections
                .iter()
                .find(|candidate| candidate.id == section_id)
            else {
                return Err(DomainError::SectionNotFound(section_id));
            };
            let owner = found.project_id;
            self.require_active_project(owner)?;
            if project != Some(owner) {
                return Err(DomainError::SectionProjectMismatch);
            }
        }
        if let Some(project_id) = project {
            self.require_active_project(project_id)?;
        }
        block.project_id = project;
        block.section_id = section;
        let event = entity_event(
            EventKind::BlockCreated,
            now,
            None,
            Some(entity_snapshot(&block)),
        );
        self.sink
            .commit_block(&block, &event)
            .map_err(block_failure)?;
        let id = block.id;
        self.blocks.push(block);
        Ok(Change::BlockCreated(id))
    }

    pub(super) fn move_block(
        &mut self,
        id: BlockId,
        start_min: u16,
        end_min: u16,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let mut moved = current.clone();
        moved.set_times(start_min, end_min)?;
        let committed = self.planned_minutes().get(&id).copied().unwrap_or(0);
        if moved.duration_min() < committed {
            return Err(DomainError::BlockTooSmall);
        }
        let event = entity_event(
            EventKind::BlockMoved,
            now,
            Some(before),
            Some(entity_snapshot(&moved)),
        );
        self.sink
            .commit_block(&moved, &event)
            .map_err(block_failure)?;
        if let Some(slot) = self.blocks.get_mut(id) {
            *slot = moved;
        }
        Ok(Change::BlockMoved(id))
    }

    /// [`Command::EditBlock`]: times, kind and flexibility in one write. The
    /// block must keep room for its planned minutes and still fit their kind.
    pub(super) fn edit_block(
        &mut self,
        id: BlockId,
        start_min: u16,
        end_min: u16,
        kind: BlockKind,
        flexibility: Flexibility,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let mut edited = current.clone();
        edited.set_times(start_min, end_min)?;
        edited.kind = kind;
        edited.flexibility = flexibility;
        if edited == *current {
            return Ok(Change::BlockChanged(id));
        }
        if self
            .blocks
            .iter()
            .any(|other| other.id != id && crate::day::blocks_overlap(&edited, other))
        {
            return Err(DomainError::BlocksOverlap);
        }
        let committed = self.planned_minutes().get(&id).copied().unwrap_or(0);
        if edited.duration_min() < committed {
            return Err(DomainError::BlockTooSmall);
        }
        if self
            .tasks_in_block(id)
            .into_iter()
            .any(|task| !planner::task_fits(task, &edited))
        {
            return Err(DomainError::BlockKindMismatch);
        }
        let event = entity_event(
            EventKind::BlockChanged,
            now,
            Some(before),
            Some(entity_snapshot(&edited)),
        );
        self.sink
            .commit_block(&edited, &event)
            .map_err(block_failure)?;
        if let Some(slot) = self.blocks.get_mut(id) {
            *slot = edited;
        }
        Ok(Change::BlockChanged(id))
    }

    /// [`Command::SetTemplate`]: validates the blocks once, replaces each
    /// weekday's template in one write, and journals the old templates.
    pub(super) fn set_template(
        &mut self,
        weekdays: &[Weekday],
        mut blocks: Vec<TemplateBlock>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if blocks.is_empty() {
            return Err(DomainError::EmptyTemplate);
        }
        blocks.sort_by_key(|block| (block.start_min, block.end_min));
        for block in &blocks {
            if block.start_min >= block.end_min || block.end_min > crate::day::END_OF_DAY {
                return Err(DomainError::InvalidBlockTime);
            }
        }
        if blocks
            .windows(2)
            .any(|pair| matches!(pair, [earlier, later] if later.start_min < earlier.end_min))
        {
            return Err(DomainError::BlocksOverlap);
        }
        for (position, block) in blocks.iter_mut().enumerate() {
            block.position = u16::try_from(position).unwrap_or(u16::MAX);
        }
        let mut weekdays = weekdays.to_vec();
        weekdays.sort_by_key(|day| day.to_monday_one_offset());
        weekdays.dedup();
        let previous: Vec<(Weekday, Vec<TemplateBlock>)> = weekdays
            .iter()
            .map(|day| {
                (
                    *day,
                    self.template(*day).map_or_else(Vec::new, <[_]>::to_vec),
                )
            })
            .collect();
        let next: Vec<(Weekday, Vec<TemplateBlock>)> =
            weekdays.iter().map(|day| (*day, blocks.clone())).collect();
        if previous == next {
            return Ok(Change::TemplateChanged);
        }
        let event = entity_event(
            EventKind::TemplateChanged,
            now,
            Some(template_snapshot(&previous)),
            Some(template_snapshot(&next)),
        );
        self.sink.replace_templates(&next, &event)?;
        self.store_templates(&next);
        self.record_entity_undo(
            "save day template",
            previous.into_iter().map(template_op).collect(),
            next.into_iter().map(template_op).collect(),
        );
        Ok(Change::TemplateChanged)
    }

    /// Replaces the in-memory templates of the given weekdays.
    pub(super) fn store_templates(&mut self, templates: &[(Weekday, Vec<TemplateBlock>)]) {
        for (weekday, blocks) in templates {
            if let Some(slot) = self.templates.iter_mut().find(|(day, _)| day == weekday) {
                slot.1.clone_from(blocks);
            } else {
                self.templates.push((*weekday, blocks.clone()));
            }
        }
    }

    /// Changes the selected block's kind, writing one [`EventKind::BlockChanged`].
    ///
    /// A block that already holds planned work cannot change to a kind that
    /// would exclude it. Flexible blocks accept every kind, so they always
    /// change; this mirrors the capacity rule for resizing.
    pub(super) fn set_block_kind(
        &mut self,
        id: BlockId,
        kind: BlockKind,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let mut changed = current.clone();
        changed.kind = kind;
        if self
            .tasks_in_block(id)
            .into_iter()
            .any(|task| !planner::task_fits(task, &changed))
        {
            return Err(DomainError::BlockKindMismatch);
        }
        self.update_block(id, now, |block| block.kind = kind)
    }

    /// Changes whether the planner may move `id`, writing one
    /// [`EventKind::BlockChanged`].
    pub(super) fn set_block_flexibility(
        &mut self,
        id: BlockId,
        flexibility: Flexibility,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        self.update_block(id, now, |block| block.flexibility = flexibility)
    }

    /// Applies `update` to block `id` and commits it with its audit event.
    ///
    /// An update that leaves the block unchanged writes nothing and returns
    /// [`Change::BlockChanged`] without an event.
    fn update_block(
        &mut self,
        id: BlockId,
        now: Timestamp,
        update: impl FnOnce(&mut Block),
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let mut updated = current.clone();
        update(&mut updated);
        if updated == *current {
            return Ok(Change::BlockChanged(id));
        }
        let event = entity_event(
            EventKind::BlockChanged,
            now,
            Some(before),
            Some(entity_snapshot(&updated)),
        );
        self.sink
            .commit_block(&updated, &event)
            .map_err(block_failure)?;
        if let Some(slot) = self.blocks.get_mut(id) {
            *slot = updated;
        }
        Ok(Change::BlockChanged(id))
    }

    /// Materialises `date`'s stored weekday template when the date has no
    /// blocks yet.
    ///
    /// This is the controller-owned form of
    /// [`Controller::materialise_template`]: the weekday is taken from `date`
    /// and the rows come from the templates seeded in
    /// [`ControllerSeed::templates`](super::ControllerSeed::templates), so next-day defer works without the app
    /// supplying a template. A missing or empty template, such as a weekend's,
    /// returns an empty list. Every block is created through
    /// [`Command::CreateBlock`], so it writes one [`EventKind::BlockCreated`],
    /// but the block is not journalled: materialisation is automatic, so it
    /// must not enable undo, evict history, or clear a persisted redo side.
    ///
    /// This is the empty-day path: a date with any block is left alone. Defer
    /// uses [`Controller::materialise_day_repair`] instead so a partially
    /// materialised day is completed.
    ///
    /// # Errors
    ///
    /// Returns the first error from creating a block. Blocks created before the
    /// failure stay in the store and in memory.
    pub fn materialise_day(&mut self, date: LocalDate) -> Result<Vec<BlockId>, DomainError> {
        self.materialise_day_with(date, false, false)
    }

    /// Materialises only the stored weekday template intervals missing from
    /// `date`.
    ///
    /// Unlike [`Controller::materialise_day`], an existing block only suppresses
    /// the template entry with the same start and end minutes; every other
    /// entry is still created. This repairs a day whose template was
    /// interrupted partway through, and it is the path next-day defer uses even
    /// when a custom block already occupies part of tomorrow.
    ///
    /// Every created block is a normal [`Command::CreateBlock`] with its own
    /// event but no journal entry: the repair belongs to the enclosing held
    /// resolution or automatic day open.
    ///
    /// # Errors
    ///
    /// Returns the first error from creating a block. Blocks created before the
    /// failure stay in the store and in memory.
    pub fn materialise_day_repair(&mut self, date: LocalDate) -> Result<Vec<BlockId>, DomainError> {
        self.materialise_day_with(date, true, false)
    }

    pub(super) fn materialise_day_with(
        &mut self,
        date: LocalDate,
        repair: bool,
        journal: bool,
    ) -> Result<Vec<BlockId>, DomainError> {
        let template: Vec<TemplateBlock> = self
            .template(date.weekday())
            .map_or_else(Vec::new, <[TemplateBlock]>::to_vec);
        self.materialise_template_with(date, &template, repair, journal)
    }

    /// Materialises `template` into `date` when the date has no blocks yet.
    ///
    /// Every entry becomes one block through the normal command path, so each
    /// writes one [`EventKind::BlockCreated`], but nothing is journalled. This
    /// is the automatic path used at startup, when the Day view opens, and
    /// after a midnight rollover: undo does not restore a materialised
    /// template, existing history is not evicted, and a persisted redo side
    /// survives. A date that already has any block is left untouched, which
    /// makes this safe to call whenever the Day view opens. An empty template,
    /// such as a weekend's, creates nothing. When blocks are created,
    /// recurring copies due that date are offered their preferred block; see
    /// [`Controller::plan_recurring`].
    ///
    /// # Errors
    ///
    /// Returns the first error from creating a block. Blocks created before the
    /// failure stay in the store and in memory: blocks are independent, so a
    /// partial template is still a usable day.
    pub fn materialise_template(
        &mut self,
        date: LocalDate,
        template: &[TemplateBlock],
    ) -> Result<Vec<BlockId>, DomainError> {
        self.materialise_template_with(date, template, false, false)
    }

    /// Materialises `template` with explicit repair and journaling policy.
    ///
    /// `journal == false` runs each [`Command::CreateBlock`] through
    /// `dispatch_inner`, so the enclosing command records the block changes in
    /// its own entry instead of pushing one entry per block. Held defer uses
    /// that so one user action has one undo unit; the resolution's before/after
    /// diff already includes the new blocks.
    fn materialise_template_with(
        &mut self,
        date: LocalDate,
        template: &[TemplateBlock],
        repair: bool,
        journal: bool,
    ) -> Result<Vec<BlockId>, DomainError> {
        if template.is_empty() {
            return Ok(Vec::new());
        }
        let mut present: Vec<(u16, u16)> = self
            .blocks(date)
            .iter()
            .map(|block| (block.start_min, block.end_min))
            .collect();
        if !repair && !present.is_empty() {
            return Ok(Vec::new());
        }
        let mut created = Vec::with_capacity(template.len());
        for entry in template {
            let interval = (entry.start_min, entry.end_min);
            if present.contains(&interval) {
                continue;
            }
            let command = Command::CreateBlock {
                date,
                start_min: entry.start_min,
                end_min: entry.end_min,
                kind: entry.kind,
                flexibility: entry.flexibility,
                project: None,
                section: None,
            };
            let change = if journal {
                self.dispatch(command)?
            } else {
                let now = self.now();
                self.dispatch_inner(command, now)?
            };
            if let Change::BlockCreated(id) = change {
                created.push(id);
                present.push(interval);
            }
        }
        if !created.is_empty() {
            self.plan_recurring(date)?;
        }
        Ok(created)
    }

    /// Re-flows the flexible blocks on `date` into their earliest free slots.
    ///
    /// Flexible blocks are visited in start, end, and id order. Each one moves
    /// to the first 07:00–21:00 gap of its own length that overlaps neither a
    /// committed block, nor a flexible block already moved by this pass, nor a
    /// flexible block still waiting to move. A block already in that slot stays
    /// put. When no slot exists the block stays where it is and the command's
    /// [`Change::DayReflowed`] carries a notice.
    ///
    /// Moving a block never touches the tasks planned into it: `block_id` and
    /// `planned_order` are unchanged, and proposals are recomputed on read.
    /// Every move is one atomic block write plus one [`EventKind::BlockMoved`].
    /// A day with no moves writes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::BlocksOverlap`] when the precomputed target layout
    /// would overlap, before any write happens, and [`DomainError::Persistence`]
    /// when the sink rejects a move. A failure partway through leaves the moves
    /// already written applied, both in the store and in memory.
    pub fn reflow_day(&mut self, date: LocalDate) -> Result<Vec<BlockId>, DomainError> {
        let (moved, _) = self.reflow_day_report(date)?;
        Ok(moved)
    }

    /// Re-flows `date` and also reports whether any block was stranded.
    pub(super) fn reflow_day_report(
        &mut self,
        date: LocalDate,
    ) -> Result<(Vec<BlockId>, bool), DomainError> {
        let now = self.now();
        let mut flexible: Vec<Block> = self
            .blocks
            .iter()
            .filter(|block| block.date == date && block.flexibility == Flexibility::Flexible)
            .cloned()
            .collect();
        if flexible.is_empty() {
            return Ok((Vec::new(), false));
        }
        flexible.sort_by_key(|block| (block.start_min, block.end_min, block.id));

        // The working layout starts at every block's current interval. As each
        // flexible block is placed, its entry moves to the target slot, so later
        // blocks see the earlier moves and cannot land on top of them.
        let mut layout: Vec<Block> = self
            .blocks
            .iter()
            .filter(|block| block.date == date)
            .cloned()
            .collect();
        let mut plans: Vec<(BlockId, u16, u16)> = Vec::new();
        let mut stranded = false;
        for block in &flexible {
            let others: Vec<Block> = layout
                .iter()
                .filter(|other| other.id != block.id)
                .cloned()
                .collect();
            let Some((start, end)) = planner::find_slot(&others, block.duration_min(), date) else {
                stranded = true;
                continue;
            };
            if (start, end) == (block.start_min, block.end_min) {
                continue;
            }
            let Some(slot) = layout.iter_mut().find(|other| other.id == block.id) else {
                continue;
            };
            slot.set_times(start, end)?;
            plans.push((block.id, start, end));
        }

        // Precomputed targets must not collide anywhere in the day. Block writes
        // are sequential, so this is the only point where a partial re-flow can
        // be avoided on a layout error.
        for (index, block) in layout.iter().enumerate() {
            if layout
                .iter()
                .skip(index + 1)
                .any(|other| crate::day::blocks_overlap(block, other))
            {
                return Err(DomainError::BlocksOverlap);
            }
        }

        let mut moved = Vec::with_capacity(plans.len());
        for (id, start, end) in plans {
            let current = self
                .blocks
                .iter()
                .find(|block| block.id == id)
                .cloned()
                .ok_or(DomainError::BlockNotFound(id))?;
            let before = entity_snapshot(&current);
            let mut updated = current;
            updated.set_times(start, end)?;
            let event = entity_event(
                EventKind::BlockMoved,
                now,
                Some(before),
                Some(entity_snapshot(&updated)),
            );
            self.sink
                .commit_block(&updated, &event)
                .map_err(block_failure)?;
            if let Some(slot) = self.blocks.get_mut(id) {
                *slot = updated;
            }
            moved.push(id);
        }
        Ok((moved, stranded))
    }

    /// Returns the date of the block `task_id` is planned into, if any.
    pub(super) fn block_date(&self, task_id: TaskId) -> Option<LocalDate> {
        let block_id = self.index.get(task_id)?.block_id?;
        self.block_date_of(block_id)
    }

    /// Returns the date of block `block_id`, or [`None`] when it is missing.
    fn block_date_of(&self, block_id: BlockId) -> Option<LocalDate> {
        self.blocks
            .iter()
            .find(|block| block.id == block_id)
            .map(|block| block.date)
    }

    pub(super) fn delete_block(
        &mut self,
        id: BlockId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.blocks.iter().find(|block| block.id == id) else {
            return Err(DomainError::BlockNotFound(id));
        };
        let before = entity_snapshot(current);
        let event = entity_event(EventKind::BlockDeleted, now, Some(before), None);
        self.sink.delete_block(id, &event).map_err(block_failure)?;
        self.blocks.retain(|block| block.id != id);
        Ok(Change::BlockDeleted(id))
    }
}

/// A templates snapshot for an audit event: weekday number (Monday = 1) and
/// its blocks.
fn template_snapshot(templates: &[(Weekday, Vec<TemplateBlock>)]) -> serde_json::Value {
    serde_json::json!(templates
        .iter()
        .map(|(day, blocks)| serde_json::json!({ "weekday": day.to_monday_one_offset(), "blocks": blocks }))
        .collect::<Vec<_>>())
}

/// The undo op that writes `blocks` back as `weekday`'s template.
fn template_op((weekday, blocks): (Weekday, Vec<TemplateBlock>)) -> UndoOp {
    UndoOp::RestoreTemplate {
        weekday: u8::try_from(weekday.to_monday_one_offset()).unwrap_or(1),
        blocks,
    }
}
