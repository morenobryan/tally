//! Sidebar organisation: folders, project order, and icons.

use crate::entities::{Folder, FolderId, IconTarget, ProjectId, validate_icon};
use crate::error::DomainError;
use crate::ports::{EventKind, TaskSink};
use crate::time::Timestamp;
use crate::undo::UndoOp;

use super::{Change, Controller, entity_event, entity_snapshot};

impl<S: TaskSink> Controller<S> {
    pub(super) fn create_folder(
        &mut self,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let position = self
            .folders
            .iter()
            .map(|known| known.position)
            .max()
            .map_or(0, |highest| highest.saturating_add(1));
        let folder = Folder::new(name, position, now)?;
        let name_folded = folder.name.to_lowercase();
        if self
            .folders
            .iter()
            .any(|other| other.name.to_lowercase() == name_folded)
        {
            return Err(DomainError::DuplicateName { entity: "folder" });
        }
        let event = entity_event(
            EventKind::FolderCreated,
            now,
            None,
            Some(entity_snapshot(&folder)),
        );
        self.sink
            .commit_folders(std::slice::from_ref(&folder), &event)?;
        let id = folder.id;
        self.folders.push(folder.clone());
        self.record_entity_undo(
            "create folder",
            vec![UndoOp::DeleteFolder(id)],
            vec![UndoOp::RestoreFolder(Box::new(folder))],
        );
        Ok(Change::FolderCreated(id))
    }

    pub(super) fn rename_folder(
        &mut self,
        id: FolderId,
        name: &str,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(current) = self.folders.iter().find(|folder| folder.id == id).cloned() else {
            return Err(DomainError::FolderNotFound(id));
        };
        let mut renamed = current.clone();
        renamed.rename(name)?;
        let folded = renamed.name.to_lowercase();
        if self
            .folders
            .iter()
            .any(|other| other.id != id && other.name.to_lowercase() == folded)
        {
            return Err(DomainError::DuplicateName { entity: "folder" });
        }
        if renamed.name == current.name {
            return Ok(Change::FolderChanged(id));
        }
        let event = entity_event(
            EventKind::FolderRenamed,
            now,
            Some(entity_snapshot(&current)),
            Some(entity_snapshot(&renamed)),
        );
        self.sink
            .commit_folders(std::slice::from_ref(&renamed), &event)?;
        if let Some(slot) = self.folders.iter_mut().find(|folder| folder.id == id) {
            *slot = renamed.clone();
        }
        self.record_entity_undo(
            "rename folder",
            vec![UndoOp::RestoreFolder(Box::new(current))],
            vec![UndoOp::RestoreFolder(Box::new(renamed))],
        );
        Ok(Change::FolderChanged(id))
    }

    pub(super) fn delete_folder(
        &mut self,
        id: FolderId,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(folder) = self.folders.iter().find(|folder| folder.id == id).cloned() else {
            return Err(DomainError::FolderNotFound(id));
        };
        let affected: Vec<ProjectId> = self
            .project_meta
            .iter()
            .filter(|(_, meta)| meta.folder == Some(id))
            .map(|(project, _)| *project)
            .collect();
        let event = entity_event(
            EventKind::FolderDeleted,
            now,
            Some(entity_snapshot(&folder)),
            Some(serde_json::json!({
                "unfiled": affected.iter().map(ToString::to_string).collect::<Vec<_>>(),
            })),
        );
        self.sink.delete_folder(id, &event)?;
        self.folders.retain(|folder| folder.id != id);
        for project in &affected {
            if let Some(meta) = self.project_meta.get_mut(project) {
                meta.folder = None;
            }
        }
        let mut undo = vec![UndoOp::RestoreFolder(Box::new(folder))];
        undo.extend(
            affected
                .into_iter()
                .map(|project| UndoOp::SetProjectFolder {
                    project,
                    folder: Some(id),
                }),
        );
        self.record_entity_undo("delete folder", undo, vec![UndoOp::DeleteFolder(id)]);
        Ok(Change::FolderDeleted(id))
    }

    pub(super) fn move_folder(
        &mut self,
        id: FolderId,
        position: u32,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let Some(index) = self.folders.iter().position(|folder| folder.id == id) else {
            return Err(DomainError::FolderNotFound(id));
        };
        let mut reordered = self.folders.clone();
        let folder = reordered.remove(index);
        let target = usize::try_from(position)
            .unwrap_or(usize::MAX)
            .min(reordered.len());
        reordered.insert(target, folder);
        if reordered
            .iter()
            .enumerate()
            .all(|(index, folder)| u32::try_from(index).unwrap_or(u32::MAX) == folder.position)
        {
            return Ok(Change::FolderChanged(id));
        }
        let mut changed = Vec::new();
        let mut undo_ops = Vec::new();
        let mut redo_ops = Vec::new();
        for (index, folder) in reordered.iter_mut().enumerate() {
            let next = u32::try_from(index).unwrap_or(u32::MAX);
            if folder.position == next {
                continue;
            }
            let Some(previous) = self.folders.iter().find(|other| other.id == folder.id) else {
                continue;
            };
            folder.position = next;
            undo_ops.push(UndoOp::RestoreFolder(Box::new(previous.clone())));
            redo_ops.push(UndoOp::RestoreFolder(Box::new(folder.clone())));
            changed.push(folder.clone());
        }
        if changed.is_empty() {
            return Ok(Change::FolderChanged(id));
        }
        let event = entity_event(
            EventKind::FolderMoved,
            now,
            Some(entity_snapshot(&self.folders)),
            Some(entity_snapshot(&reordered)),
        );
        self.sink.commit_folders(&changed, &event)?;
        self.folders = reordered;
        self.record_entity_undo("move folder", undo_ops, redo_ops);
        Ok(Change::FolderChanged(id))
    }

    pub(super) fn set_project_folder(
        &mut self,
        project: ProjectId,
        folder: Option<FolderId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if !self.projects.iter().any(|known| known.id == project) {
            return Err(DomainError::ProjectNotFound(project));
        }
        if let Some(folder) = folder
            && !self.folders.iter().any(|known| known.id == folder)
        {
            return Err(DomainError::FolderNotFound(folder));
        }
        let previous = self.project_folder(project);
        if previous == folder {
            return Ok(Change::ProjectFiled(project));
        }
        let event = entity_event(
            EventKind::ProjectFiled,
            now,
            Some(serde_json::json!({ "project": project, "folder": previous })),
            Some(serde_json::json!({ "project": project, "folder": folder })),
        );
        self.sink.set_project_folder(project, folder, &event)?;
        self.project_meta.entry(project).or_default().folder = folder;
        self.record_entity_undo(
            "file project",
            vec![UndoOp::SetProjectFolder {
                project,
                folder: previous,
            }],
            vec![UndoOp::SetProjectFolder { project, folder }],
        );
        Ok(Change::ProjectFiled(project))
    }

    /// One past the highest sidebar position, or 0 with no projects.
    pub(super) fn next_project_position(&self) -> u32 {
        self.projects
            .iter()
            .map(|project| self.project_position(project.id))
            .max()
            .map_or(0, |highest| highest.saturating_add(1))
    }

    fn project_position(&self, project: ProjectId) -> u32 {
        self.project_meta
            .get(&project)
            .map_or(0, |meta| meta.position)
    }

    /// [`Command::MoveProject`](super::Command::MoveProject): refiles the project when its folder changes
    /// and renumbers the whole sidebar order densely, as one undo entry.
    pub(super) fn move_project(
        &mut self,
        id: ProjectId,
        folder: Option<FolderId>,
        before: Option<ProjectId>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        if !self.projects.iter().any(|known| known.id == id) {
            return Err(DomainError::ProjectNotFound(id));
        }
        if let Some(folder) = folder
            && !self.folders.iter().any(|known| known.id == folder)
        {
            return Err(DomainError::FolderNotFound(folder));
        }
        if let Some(before) = before {
            if !self.projects.iter().any(|known| known.id == before) {
                return Err(DomainError::ProjectNotFound(before));
            }
            if before == id || self.project_folder(before) != folder {
                return Ok(Change::ProjectFiled(id));
            }
        }
        let mut order: Vec<ProjectId> = self.projects.iter().map(|project| project.id).collect();
        order.sort_by_key(|project| (self.project_position(*project), *project));
        order.retain(|project| *project != id);
        let index = before.map_or_else(
            || {
                order
                    .iter()
                    .rposition(|project| self.project_folder(*project) == folder)
                    .map_or(order.len(), |last| last.saturating_add(1))
            },
            |before| {
                order
                    .iter()
                    .position(|project| *project == before)
                    .unwrap_or(order.len())
            },
        );
        order.insert(index, id);
        let mut previous = Vec::new();
        let mut next = Vec::new();
        for (place, project) in order.iter().enumerate() {
            let place = u32::try_from(place).unwrap_or(u32::MAX);
            let was = self.project_position(*project);
            if was != place {
                previous.push((*project, was));
                next.push((*project, place));
            }
        }
        let was_in = self.project_folder(id);
        let refile = (was_in != folder).then_some((id, folder));
        if refile.is_none() && next.is_empty() {
            return Ok(Change::ProjectFiled(id));
        }
        let event = entity_event(
            EventKind::ProjectMoved,
            now,
            Some(serde_json::json!({ "project": id, "folder": was_in, "positions": previous })),
            Some(serde_json::json!({ "project": id, "folder": folder, "positions": next })),
        );
        self.sink.place_project(refile, &next, &event)?;
        let mut undo_ops = Vec::new();
        let mut redo_ops = Vec::new();
        if refile.is_some() {
            self.project_meta.entry(id).or_default().folder = folder;
            undo_ops.push(UndoOp::SetProjectFolder {
                project: id,
                folder: was_in,
            });
            redo_ops.push(UndoOp::SetProjectFolder {
                project: id,
                folder,
            });
        }
        for (project, place) in &next {
            self.project_meta.entry(*project).or_default().position = *place;
        }
        if !next.is_empty() {
            undo_ops.push(UndoOp::SetProjectPositions(previous));
            redo_ops.push(UndoOp::SetProjectPositions(next));
        }
        self.record_entity_undo("move project", undo_ops, redo_ops);
        Ok(Change::ProjectFiled(id))
    }

    pub(super) fn set_icon(
        &mut self,
        target: IconTarget,
        icon: Option<&str>,
        now: Timestamp,
    ) -> Result<Change, DomainError> {
        let icon = validate_icon(icon)?;
        let previous = match target {
            IconTarget::Folder(id) => self
                .folders
                .iter()
                .find(|folder| folder.id == id)
                .ok_or(DomainError::FolderNotFound(id))?
                .icon
                .clone(),
            IconTarget::Project(id) => {
                if !self.projects.iter().any(|project| project.id == id) {
                    return Err(DomainError::ProjectNotFound(id));
                }
                self.project_meta
                    .get(&id)
                    .and_then(|meta| meta.icon.clone())
            }
            IconTarget::Section(id) => self.section_icons.get(&id).cloned(),
        };
        if previous == icon {
            return Ok(Change::IconChanged(target));
        }
        let event = entity_event(
            EventKind::IconChanged,
            now,
            Some(serde_json::json!({ "target": target, "icon": previous })),
            Some(serde_json::json!({ "target": target, "icon": icon })),
        );
        self.sink.set_icon(target, icon.as_deref(), &event)?;
        match target {
            IconTarget::Folder(id) => {
                if let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) {
                    folder.icon.clone_from(&icon);
                }
            }
            IconTarget::Project(id) => {
                self.project_meta
                    .entry(id)
                    .or_default()
                    .icon
                    .clone_from(&icon);
            }
            IconTarget::Section(id) => {
                if let Some(icon) = &icon {
                    self.section_icons.insert(id, icon.clone());
                } else {
                    self.section_icons.remove(&id);
                }
            }
        }
        self.record_entity_undo(
            "change icon",
            vec![UndoOp::SetIcon {
                target,
                icon: previous,
            }],
            vec![UndoOp::SetIcon { target, icon }],
        );
        Ok(Change::IconChanged(target))
    }
}
