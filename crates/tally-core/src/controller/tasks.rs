//! The task lifecycle: capture, triage, start, delegate, edit, finish.

use crate::capture::{CaptureDraft, NameResolver, Resolved, parse_capture_in};
use crate::entities::{Person, PersonId, Project, ProjectId, Section, SectionId};
use crate::error::DomainError;
use crate::ids::TaskId;
use crate::ports::{EventKind, TaskSink};
use crate::task::{Priority, State, Task, default_chase_date};
use crate::time::{LocalDate, Timestamp};
use crate::wip;

use super::recurring::apply_rule;
use super::{Change, Controller, audit_event, snapshot};

impl<S: TaskSink> Controller<S> {
    pub(super) fn started_count(&self) -> u32 {
        self.index.wip_count()
    }

    /// Parses capture text against the live names without filing anything:
    /// the draft a capture would file, for a preview while the line is typed.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::EmptyTitle`] when nothing is left after
    /// recognized tokens are removed.
    pub fn capture_preview(
        &self,
        input: &str,
        default_project: Option<ProjectId>,
    ) -> Result<CaptureDraft, DomainError> {
        let resolver = IndexResolver {
            projects: &self.projects,
            sections: &self.sections,
            persons: &self.persons,
        };
        Ok(parse_capture_in(input, self.today(), &resolver, default_project)?.draft)
    }

    /// `due_today_by_default`: a task whose text names no due date is due
    /// today ([`Command::CaptureToday`](super::Command::CaptureToday)), unless its hard due date is earlier.
    pub(super) fn capture(
        &mut self,
        input: &str,
        default_project: Option<ProjectId>,
        due_today_by_default: bool,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let today = self.clock.local_calendar(now).0;
        let draft = {
            let resolver = IndexResolver {
                projects: &self.projects,
                sections: &self.sections,
                persons: &self.persons,
            };
            parse_capture_in(input, today, &resolver, default_project)?.draft
        };

        let mut task = Task::new(&draft.title, now)?;
        task.priority = draft.priority;
        task.kind = draft.kind;
        task.assign_section(draft.section_id, draft.project_id, now)?;
        task.due_on = draft.due_on.or_else(|| {
            // R17: an earlier hard due date wins over the default.
            (due_today_by_default && draft.deadline_on.is_none_or(|deadline| deadline >= today))
                .then_some(today)
        });
        task.deadline_on = draft.deadline_on;
        if let Some(person) = draft.assignee_id {
            task.delegate(person, default_chase_date(today), today, now)?;
        }
        apply_rule(&mut task, draft.recurrence, None, today);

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
        self.maybe_auto_hold(id, now);
        Ok(Change::Captured(id))
    }

    pub(super) fn snooze(
        &mut self,
        id: TaskId,
        now: Timestamp,
        until: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        // R18: hiding a waiting task would remove it from the derived chase
        // lane, so it keeps its chase date instead.
        if current.state == State::Waiting {
            return Err(DomainError::SnoozeWaiting);
        }
        // R17: hiding started work would strand it outside the list with no
        // reminder, so the person must complete or drop it first.
        if current.started_at.is_some() {
            return Err(DomainError::SnoozeStarted);
        }
        self.transition(
            id,
            now,
            EventKind::Snoozed,
            Change::Snoozed(id),
            |task, now| task.snooze(now, until),
        )
    }

    pub(super) fn accept(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let change = self.transition(
            id,
            now,
            EventKind::Triaged,
            Change::Accepted(id),
            |task, now| {
                if task.state != State::Inbox {
                    return Err(DomainError::InvalidTransition {
                        action: "accept",
                        state: task.state,
                    });
                }
                task.state = State::Active;
                task.activated_at.get_or_insert(now);
                task.updated_at = now;
                Ok(())
            },
        )?;
        self.maybe_auto_hold(id, now);
        Ok(change)
    }

    pub(super) fn start(&mut self, id: TaskId, now: Timestamp) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if current.state == State::Waiting {
            return Err(DomainError::InvalidTransition {
                action: "start",
                state: State::Waiting,
            });
        }
        if current.is_terminal() {
            return Err(DomainError::InvalidTransition {
                action: "start",
                state: current.state,
            });
        }
        wip::can_start(self.index.iter(), self.cap)?;
        self.transition(
            id,
            now,
            EventKind::Started,
            Change::Started(id),
            |task, now| {
                if task.is_terminal() {
                    return Err(DomainError::InvalidTransition {
                        action: "start",
                        state: task.state,
                    });
                }
                task.state = State::Active;
                task.started_at.get_or_insert(now);
                task.activated_at.get_or_insert(now);
                // Starting is working on it now: a pending snooze no longer applies.
                task.snooze_until = None;
                task.updated_at = now;
                Ok(())
            },
        )
    }

    pub(super) fn assign_project(
        &mut self,
        id: TaskId,
        project: Option<ProjectId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if self.index.get(id).is_none() {
            return Err(DomainError::NotFound(id));
        }
        if let Some(project_id) = project {
            self.require_active_project(project_id)?;
        }
        self.transition(
            id,
            now,
            EventKind::Assigned,
            Change::Updated(id),
            move |task, now| task.assign_project(project, now),
        )
    }

    pub(super) fn assign_section(
        &mut self,
        id: TaskId,
        section: Option<SectionId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        let project = current.project_id;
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
        self.transition(
            id,
            now,
            EventKind::Assigned,
            Change::Updated(id),
            move |task, now| task.assign_section(section, project, now),
        )
    }

    pub(super) fn delegate(
        &mut self,
        id: TaskId,
        person: PersonId,
        chase_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if !self.persons.iter().any(|candidate| candidate.id == person) {
            return Err(DomainError::PersonNotFound(person));
        }
        let today = self.clock.local_calendar(now).0;
        let chase_on = chase_on.unwrap_or_else(|| default_chase_date(today));
        self.transition(
            id,
            now,
            EventKind::Delegated,
            Change::Updated(id),
            move |task, now| task.delegate(person, chase_on, today, now),
        )
    }

    pub(super) fn resume_waiting(
        &mut self,
        id: TaskId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        // R14: returning started work to the active list consumes a WIP slot.
        // Waiting work is excluded from the count, so this check sees the other
        // started tasks at their real cap usage. An unstarted waiting task does
        // not consume a slot and resumes without the check.
        let needs_slot = self
            .index
            .get(id)
            .is_some_and(|task| task.state == State::Waiting && task.started_at.is_some());
        if needs_slot {
            wip::can_start(self.index.iter(), self.cap)?;
        }
        self.transition(
            id,
            now,
            EventKind::Resumed,
            Change::Updated(id),
            Task::resume,
        )
    }

    pub(super) fn push_chase(
        &mut self,
        id: TaskId,
        chase_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let today = self.clock.local_calendar(now).0;
        let chase_on = chase_on.unwrap_or_else(|| default_chase_date(today));
        self.transition(
            id,
            now,
            EventKind::ChasePushed,
            Change::Updated(id),
            move |task, now| task.push_chase(chase_on, today, now),
        )
    }

    pub(super) fn set_priority(
        &mut self,
        id: TaskId,
        priority: Priority,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let change = self.transition(
            id,
            now,
            EventKind::PriorityChanged,
            Change::Updated(id),
            move |task, now| {
                task.priority = priority;
                task.updated_at = now;
                Ok(())
            },
        )?;
        self.maybe_auto_hold(id, now);
        Ok(change)
    }

    pub(super) fn set_due_today(
        &mut self,
        id: TaskId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let today = self.clock.local_calendar(now).0;
        self.transition(
            id,
            now,
            EventKind::DueChanged,
            Change::Updated(id),
            move |task, now| {
                // R17: an earlier deadline wins, so a contradictory due date is
                // cleared rather than written behind the deadline. A recurring
                // copy must keep its due date, so it refuses instead.
                task.due_on = if task.deadline_on.is_some_and(|deadline| deadline < today) {
                    if task.recurrence.is_some() {
                        return Err(DomainError::RecurringNeedsDue);
                    }
                    None
                } else {
                    Some(today)
                };
                task.updated_at = now;
                Ok(())
            },
        )
    }

    /// [`Command::SetDueOn`](super::Command::SetDueOn): one date, refused after the deadline.
    pub(super) fn set_due_on(
        &mut self,
        id: TaskId,
        due_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if due_on.is_none() && current.recurrence.is_some() {
            return Err(DomainError::RecurringNeedsDue);
        }
        if let (Some(due), Some(deadline)) = (due_on, current.deadline_on)
            && due > deadline
        {
            return Err(DomainError::DueAfterDeadline {
                due_on: due,
                deadline_on: deadline,
            });
        }
        if current.due_on == due_on {
            return Ok(Change::Updated(id));
        }
        self.transition(
            id,
            now,
            EventKind::DueChanged,
            Change::Updated(id),
            move |task, now| {
                task.due_on = due_on;
                task.updated_at = now;
                Ok(())
            },
        )
    }

    /// [`Command::SetDeadlineOn`](super::Command::SetDeadlineOn): one date; an earlier deadline wins over the
    /// due date (R17), as capture and "due today" already do.
    pub(super) fn set_deadline_on(
        &mut self,
        id: TaskId,
        deadline_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if current.deadline_on == deadline_on {
            return Ok(Change::Updated(id));
        }
        self.transition(
            id,
            now,
            EventKind::TaskEdited,
            Change::Updated(id),
            move |task, now| {
                task.deadline_on = deadline_on;
                if let (Some(due), Some(deadline)) = (task.due_on, deadline_on)
                    && deadline < due
                {
                    // A recurring copy must keep its due date (R17 would clear it).
                    if task.recurrence.is_some() {
                        return Err(DomainError::RecurringNeedsDue);
                    }
                    task.due_on = None;
                }
                task.updated_at = now;
                Ok(())
            },
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one field per editable task column is the clearest command shape"
    )]
    pub(super) fn edit_task(
        &mut self,
        id: TaskId,
        title: String,
        notes: Option<String>,
        project: Option<ProjectId>,
        section: Option<SectionId>,
        priority: Priority,
        due_on: Option<LocalDate>,
        deadline_on: Option<LocalDate>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.index.get(id) else {
            return Err(DomainError::NotFound(id));
        };
        if due_on.is_none() && current.recurrence.is_some() {
            return Err(DomainError::RecurringNeedsDue);
        }
        if let Some(project_id) = project {
            self.require_active_project(project_id)?;
        }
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
        if let (Some(due), Some(deadline)) = (due_on, deadline_on)
            && due > deadline
        {
            return Err(DomainError::DueAfterDeadline {
                due_on: due,
                deadline_on: deadline,
            });
        }

        // Build the candidate first so a no-op edit writes nothing and the
        // stored `updated_at` is left alone. The candidate has already been
        // stamped with `now`, so compare only the editable fields, never the
        // audit timestamps.
        let mut candidate = current.clone();
        candidate.edit(&title, notes.as_deref(), priority, due_on, deadline_on, now)?;
        candidate.assign_section(section, project, now)?;
        if candidate.title == current.title
            && candidate.notes == current.notes
            && candidate.priority == current.priority
            && candidate.due_on == current.due_on
            && candidate.deadline_on == current.deadline_on
            && candidate.project_id == current.project_id
            && candidate.section_id == current.section_id
        {
            return Ok(Change::Updated(id));
        }

        let change = self.transition(
            id,
            now,
            EventKind::TaskEdited,
            Change::Updated(id),
            move |task, now| {
                task.edit(&title, notes.as_deref(), priority, due_on, deadline_on, now)?;
                task.assign_section(section, project, now)
            },
        )?;
        self.maybe_auto_hold(id, now);
        Ok(change)
    }

    pub(super) fn transition(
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
        // A copy moved to another day falls due afresh, so it is checked
        // against the held lane again on that day.
        if updated.due_on != current.due_on {
            updated.due_hold_checked_on = None;
        }

        let event = audit_event(Some(id), kind, now, Some(before), Some(snapshot(&updated)));
        // Terminal work and delegated work leave the held lane: neither may
        // keep a row that offers swaps or deferrals for work that is no longer
        // in the plan. The unhold is committed with the task in one batch.
        let held = if updated.is_terminal() || updated.state == State::Waiting {
            self.held_for_task(id)
        } else {
            None
        };
        if let Some(held) = held {
            self.sink
                .commit_update_unhold(&updated, Some(held), &event)?;
            self.held.retain(|item| item.id != held);
        } else {
            self.sink.commit_update(&updated, &event)?;
        }
        self.index.upsert(updated);
        Ok(change)
    }
}

/// Resolves `@`, `#`, and `/to:` names from the controller's own entity lists.
///
/// Names are folded with [`str::to_lowercase`], matching the store. Archived
/// projects, and sections owned by them, resolve as absent.
struct IndexResolver<'a> {
    projects: &'a [Project],
    sections: &'a [Section],
    persons: &'a [Person],
}

impl IndexResolver<'_> {
    fn active_project(&self, id: ProjectId) -> Option<&Project> {
        self.projects
            .iter()
            .find(|project| project.id == id && !project.is_archived())
    }
}

impl NameResolver for IndexResolver<'_> {
    fn project(&self, name: &str) -> Resolved<ProjectId> {
        let folded = name.to_lowercase();
        unique(
            self.projects
                .iter()
                .filter(|project| !project.is_archived() && project.name.to_lowercase() == folded)
                .map(|project| project.id),
        )
    }

    fn section(&self, name: &str, project: Option<ProjectId>) -> Resolved<SectionId> {
        let folded = name.to_lowercase();
        unique(
            self.sections
                .iter()
                .filter(|section| {
                    section.name.to_lowercase() == folded
                        && project.is_none_or(|wanted| section.project_id == wanted)
                        && self.active_project(section.project_id).is_some()
                })
                .map(|section| section.id),
        )
    }

    fn section_project(&self, id: SectionId) -> Option<ProjectId> {
        self.sections
            .iter()
            .find(|section| section.id == id)
            .map(|section| section.project_id)
            .filter(|project| self.active_project(*project).is_some())
    }

    fn person(&self, name: &str) -> Resolved<PersonId> {
        let folded = name.to_lowercase();
        unique(
            self.persons
                .iter()
                .filter(|person| person.name.to_lowercase() == folded)
                .map(|person| person.id),
        )
    }
}

/// Turns an iterator of matches into a [`Resolved`], flagging duplicates.
fn unique<T: Copy>(mut matches: impl Iterator<Item = T>) -> Resolved<T> {
    let Some(first) = matches.next() else {
        return Resolved::NotFound;
    };
    if matches.next().is_some() {
        Resolved::Ambiguous
    } else {
        Resolved::Unique(first)
    }
}
