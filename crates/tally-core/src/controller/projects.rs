//! Projects, sections, and people: create, rename, archive, move, delete.

use crate::entities::{Person, PersonId, Project, ProjectId, Section, SectionId};
use crate::error::DomainError;
use crate::ports::{EventKind, TaskSink};
use crate::time::Timestamp;
use crate::undo::UndoOp;

use super::{Change, Controller, entity_event, entity_snapshot};

impl<S: TaskSink> Controller<S> {
    pub(super) fn create_project(
        &mut self,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let project = Project::new(name, now)?;
        let folded = project.name.to_lowercase();
        if self
            .projects
            .iter()
            .any(|other| !other.is_archived() && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "project" });
        }
        let event = entity_event(
            EventKind::ProjectCreated,
            now,
            None,
            Some(entity_snapshot(&project)),
        );
        self.sink.commit_project(&project, &event)?;
        let id = project.id;
        // The store appends a new project to the sidebar order the same way.
        let position = self.next_project_position();
        self.projects.push(project);
        self.project_meta.entry(id).or_default().position = position;
        Ok(Change::ProjectCreated(id))
    }

    pub(super) fn rename_project(
        &mut self,
        id: ProjectId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
        else {
            return Err(DomainError::ProjectNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name)?;
        let folded = renamed.name.to_lowercase();
        if self.projects.iter().any(|other| {
            other.id != id && !other.is_archived() && other.name.to_lowercase() == folded
        }) {
            return Err(DomainError::DuplicateName { entity: "project" });
        }
        if renamed.name == current.name {
            return Ok(Change::ProjectRenamed(id));
        }
        let event = entity_event(
            EventKind::ProjectRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink.commit_project(&renamed, &event)?;
        if let Some(slot) = self.projects.iter_mut().find(|project| project.id == id) {
            *slot = renamed;
        }
        Ok(Change::ProjectRenamed(id))
    }

    pub(super) fn set_project_color(
        &mut self,
        id: ProjectId,
        color: Option<&str>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self
            .projects
            .iter()
            .find(|project| project.id == id)
            .cloned()
        else {
            return Err(DomainError::ProjectNotFound(id));
        };
        let mut updated = current.clone();
        updated.set_color(color)?;
        if updated.color == current.color {
            return Ok(Change::ProjectColorChanged(id));
        }
        let event = entity_event(
            EventKind::ProjectColorChanged,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&updated)),
        );
        self.sink.commit_project(&updated, &event)?;
        if let Some(slot) = self.projects.iter_mut().find(|project| project.id == id) {
            *slot = updated;
        }
        Ok(Change::ProjectColorChanged(id))
    }

    pub(super) fn archive_project(
        &mut self,
        id: ProjectId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.projects.iter().find(|project| project.id == id) else {
            return Err(DomainError::ProjectNotFound(id));
        };
        if current.is_archived() {
            return Ok(Change::ProjectArchived(id));
        }
        let before = entity_snapshot(current);
        let current_clone = current.clone();
        let mut archived = current.clone();
        archived.archive(now);
        let event = entity_event(
            EventKind::ProjectArchived,
            now,
            Some(before),
            Some(entity_snapshot(&archived)),
        );
        self.sink.commit_project(&archived, &event)?;
        if let Some(slot) = self.projects.iter_mut().find(|project| project.id == id) {
            *slot = archived.clone();
        }
        let before_project = current_clone;
        self.record_entity_undo(
            "archive project",
            vec![UndoOp::RestoreProject(Box::new(before_project))],
            vec![UndoOp::RestoreProject(Box::new(archived))],
        );
        Ok(Change::ProjectArchived(id))
    }

    pub(super) fn create_section(
        &mut self,
        project: ProjectId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        self.require_active_project(project)?;
        let position = self
            .sections
            .iter()
            .filter(|section| section.project_id == project)
            .map(|section| section.position)
            .max()
            .map_or(0, |highest| highest.saturating_add(1));
        let section = Section::new(project, name, position)?;
        let folded = section.name.to_lowercase();
        if self
            .sections
            .iter()
            .any(|other| other.project_id == project && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "section" });
        }
        let event = entity_event(
            EventKind::SectionCreated,
            now,
            None,
            Some(entity_snapshot(&section)),
        );
        self.sink.commit_section(&section, &event)?;
        let id = section.id;
        self.sections.push(section);
        Ok(Change::SectionCreated(id))
    }

    /// [`Command::InsertSection`](super::Command::InsertSection): the new section takes the place after
    /// `after` (or the top) and every sibling is renumbered densely, so the
    /// order holds whatever gaps or ties the positions had before.
    pub(super) fn insert_section(
        &mut self,
        project: ProjectId,
        name: &str,
        after: Option<SectionId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        self.require_active_project(project)?;
        let mut siblings: Vec<Section> = self
            .sections
            .iter()
            .filter(|section| section.project_id == project)
            .cloned()
            .collect();
        siblings.sort_by_key(|section| (section.position, section.id));
        let index = match after {
            None => 0,
            Some(after) => siblings
                .iter()
                .position(|section| section.id == after)
                .map(|found| found.saturating_add(1))
                .ok_or(DomainError::SectionNotFound(after))?,
        };
        let section = Section::new(project, name, u32::try_from(index).unwrap_or(u32::MAX))?;
        let folded = section.name.to_lowercase();
        if siblings
            .iter()
            .any(|other| other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "section" });
        }
        let mut shifted = Vec::new();
        for (offset, sibling) in siblings.iter_mut().enumerate() {
            let place = if offset < index {
                offset
            } else {
                offset.saturating_add(1)
            };
            let next = u32::try_from(place).unwrap_or(u32::MAX);
            if sibling.position != next {
                sibling.position = next;
                shifted.push(sibling.clone());
            }
        }
        let event = entity_event(
            EventKind::SectionCreated,
            now,
            None,
            Some(entity_snapshot(&section)),
        );
        self.sink.insert_section(&section, &shifted, &event)?;
        for moved in shifted {
            if let Some(slot) = self.sections.iter_mut().find(|other| other.id == moved.id) {
                *slot = moved;
            }
        }
        let id = section.id;
        self.sections.push(section);
        Ok(Change::SectionCreated(id))
    }

    pub(super) fn create_person(
        &mut self,
        name: &str,
        handle: Option<String>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let person = Person::new(name, handle, now)?;
        let folded = person.name.to_lowercase();
        if self
            .persons
            .iter()
            .any(|other| other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "person" });
        }
        let event = entity_event(
            EventKind::PersonCreated,
            now,
            None,
            Some(entity_snapshot(&person)),
        );
        self.sink.commit_person(&person, &event)?;
        let id = person.id;
        self.persons.push(person);
        Ok(Change::PersonCreated(id))
    }

    pub(super) fn rename_person(
        &mut self,
        id: PersonId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.persons.iter().find(|person| person.id == id).cloned() else {
            return Err(DomainError::PersonNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name, now)?;
        let folded = renamed.name.to_lowercase();
        if self
            .persons
            .iter()
            .any(|other| other.id != id && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "person" });
        }
        if renamed.name == current.name {
            return Ok(Change::PersonChanged(id));
        }
        let event = entity_event(
            EventKind::PersonRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink.commit_person(&renamed, &event)?;
        if let Some(slot) = self.persons.iter_mut().find(|person| person.id == id) {
            *slot = renamed.clone();
        }
        self.record_entity_undo(
            "rename person",
            vec![UndoOp::RestorePerson(Box::new(current))],
            vec![UndoOp::RestorePerson(Box::new(renamed))],
        );
        Ok(Change::PersonChanged(id))
    }

    pub(super) fn delete_person(
        &mut self,
        id: PersonId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(person) = self.persons.iter().find(|person| person.id == id).cloned() else {
            return Err(DomainError::PersonNotFound(id));
        };
        let waiting = self.waiting_on(id);
        if waiting > 0 {
            return Err(DomainError::PersonHasWaiting {
                name: person.name,
                count: waiting,
            });
        }
        let event = entity_event(
            EventKind::PersonDeleted,
            now,
            Some(entity_snapshot(&person)),
            None,
        );
        self.sink.delete_person(id, &event)?;
        self.persons.retain(|known| known.id != id);
        self.record_entity_undo(
            "delete person",
            vec![UndoOp::RestorePerson(Box::new(person))],
            vec![UndoOp::DeletePerson(id)],
        );
        Ok(Change::PersonDeleted(id))
    }

    pub(super) fn rename_section(
        &mut self,
        id: SectionId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self
            .sections
            .iter()
            .find(|section| section.id == id)
            .cloned()
        else {
            return Err(DomainError::SectionNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name)?;
        let folded = renamed.name.to_lowercase();
        if self.sections.iter().any(|other| {
            other.id != id
                && other.project_id == current.project_id
                && other.name.to_lowercase() == folded
        }) {
            return Err(DomainError::DuplicateName { entity: "section" });
        }
        if renamed.name == current.name {
            return Ok(Change::SectionChanged(id));
        }
        let event = entity_event(
            EventKind::SectionRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink
            .commit_sections(std::slice::from_ref(&renamed), &event)?;
        if let Some(slot) = self.sections.iter_mut().find(|section| section.id == id) {
            *slot = renamed.clone();
        }
        let icon = self.section_icons.get(&id).cloned();
        self.record_entity_undo(
            "rename section",
            vec![UndoOp::RestoreSection {
                section: Box::new(current),
                icon: icon.clone(),
            }],
            vec![UndoOp::RestoreSection {
                section: Box::new(renamed),
                icon,
            }],
        );
        Ok(Change::SectionChanged(id))
    }

    /// Moves a section within its project: `target(index, len)` names the
    /// place it should take, or [`None`] to stay. Positions are renumbered
    /// densely and the move is one undo entry.
    pub(super) fn move_section(
        &mut self,
        id: SectionId,
        target: impl FnOnce(usize, usize) -> Option<usize>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(project) = self
            .sections
            .iter()
            .find(|section| section.id == id)
            .map(|section| section.project_id)
        else {
            return Err(DomainError::SectionNotFound(id));
        };
        let mut siblings: Vec<Section> = self
            .sections
            .iter()
            .filter(|section| section.project_id == project)
            .cloned()
            .collect();
        siblings.sort_by_key(|section| (section.position, section.id));
        let Some(index) = siblings.iter().position(|section| section.id == id) else {
            return Ok(Change::SectionChanged(id));
        };
        let Some(target) = target(index, siblings.len()) else {
            return Ok(Change::SectionChanged(id));
        };
        let mut reordered = siblings.clone();
        let moved = reordered.remove(index);
        reordered.insert(target.min(reordered.len()), moved);
        let mut changed = Vec::new();
        let mut undo_ops = Vec::new();
        let mut redo_ops = Vec::new();
        for (position, section) in reordered.iter_mut().enumerate() {
            let next = u32::try_from(position).unwrap_or(u32::MAX);
            let Some(previous) = siblings.iter().find(|other| other.id == section.id) else {
                continue;
            };
            if previous.position == next {
                continue;
            }
            section.position = next;
            let icon = self.section_icons.get(&section.id).cloned();
            undo_ops.push(UndoOp::RestoreSection {
                section: Box::new(previous.clone()),
                icon: icon.clone(),
            });
            redo_ops.push(UndoOp::RestoreSection {
                section: Box::new(section.clone()),
                icon,
            });
            changed.push(section.clone());
        }
        if changed.is_empty() {
            return Ok(Change::SectionChanged(id));
        }
        let event = entity_event(
            EventKind::SectionMoved,
            now,
            Some(entity_snapshot(&siblings)),
            Some(entity_snapshot(&reordered)),
        );
        self.sink.commit_sections(&changed, &event)?;
        for section in changed {
            if let Some(slot) = self
                .sections
                .iter_mut()
                .find(|other| other.id == section.id)
            {
                *slot = section;
            }
        }
        self.record_entity_undo("move section", undo_ops, redo_ops);
        Ok(Change::SectionChanged(id))
    }

    pub(super) fn delete_section(
        &mut self,
        id: SectionId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(section) = self
            .sections
            .iter()
            .find(|section| section.id == id)
            .cloned()
        else {
            return Err(DomainError::SectionNotFound(id));
        };
        let icon = self.section_icons.get(&id).cloned();
        let affected = self
            .index
            .filter_sorted(|task| task.section_id == Some(id))
            .into_iter()
            .map(|task| task.id.to_string())
            .collect::<Vec<_>>();
        let event = entity_event(
            EventKind::SectionDeleted,
            now,
            Some(entity_snapshot(&section)),
            Some(serde_json::json!({ "unsectioned": affected })),
        );
        self.sink.delete_section(id, &event)?;
        self.forget_section(id);
        // The tasks and blocks the section held are journalled by the task
        // and block diff `record_undo` takes around this command, so one entry
        // restores the section and their placement together.
        self.pending_journal.0.push(UndoOp::RestoreSection {
            section: Box::new(section),
            icon,
        });
        self.pending_journal.1.push(UndoOp::DeleteSection(id));
        Ok(Change::SectionDeleted(id))
    }

    pub(super) fn require_active_project(&self, id: ProjectId) -> Result<&Project, DomainError> {
        let Some(project) = self.projects.iter().find(|project| project.id == id) else {
            return Err(DomainError::ProjectNotFound(id));
        };
        if project.is_archived() {
            return Err(DomainError::ArchivedProject);
        }
        Ok(project)
    }
}
