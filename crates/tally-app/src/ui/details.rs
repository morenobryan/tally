//! The task-details modal: the editable title and notes fields, their focus,
//! and the save/cancel surface the list view drives.
//!
//! Editing decisions live on [`DetailsEditor`]; the view model behind the
//! modal is [`DetailsDraft`](crate::details::DetailsDraft), which owns the
//! [`Command::EditTask`](tally_core::Command::EditTask) that commits the change.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Entity, IntoElement, ParentElement, Pixels, Styled, div, point, prelude::*, px, rgba};
use tally_core::Task;

use crate::details::DetailsDraft;
use crate::ui::controls::{primary_button, quiet_button};
use crate::ui::task_list::TaskListView;
use crate::ui::text_field::{
    TextArea, TextAreaLayout, TextField, TextFieldState, text_area_index_at, text_area_position_for,
};
use crate::ui::theme::{Theme, label, section_title};

/// Which field of the editor currently owns the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailsField {
    /// The single-line title.
    Title,
    /// The multiline notes.
    Notes,
}

/// The editor state behind the details modal.
#[derive(Debug)]
pub(crate) struct DetailsEditor {
    /// The task being edited; the save draft is rebuilt from it.
    task: Task,
    title: TextFieldState,
    notes: TextFieldState,
    /// The field currently receiving keys.
    pub(crate) focus: DetailsField,
    /// The inline save error, shown until the next edit.
    pub(crate) error: Option<String>,
    /// Vertical scroll of the notes area, in pixels.
    notes_scroll: Pixels,
    /// The laid-out notes geometry, refreshed by the [`TextArea`] every frame.
    notes_layout: Rc<RefCell<Option<TextAreaLayout>>>,
}

impl DetailsEditor {
    /// Builds an editor from a task, selecting the whole title so typing
    /// replaces it and leaving the notes caret at the end.
    pub(crate) fn from_task(task: &Task) -> Self {
        let mut title = TextFieldState::default();
        title.text.clone_from(&task.title);
        title.select_all();
        let mut notes = TextFieldState::default();
        notes.text = task.notes.clone().unwrap_or_default();
        notes.move_to_end();
        Self {
            task: task.clone(),
            title,
            notes,
            focus: DetailsField::Title,
            error: None,
            notes_scroll: px(0.0),
            notes_layout: Rc::new(RefCell::new(None)),
        }
    }

    /// Builds the draft to save, copying the editor's text over the unchanged
    /// project, section, priority, and dates from the task.
    pub(crate) fn draft(&self) -> DetailsDraft {
        let mut draft = DetailsDraft::from_task(&self.task);
        draft.title.clone_from(&self.title.text);
        draft.notes.clone_from(&self.notes.text);
        draft
    }

    /// Whether the draft would change nothing about the task.
    pub(crate) fn is_unchanged(&self) -> bool {
        self.draft().is_unchanged(&self.task)
    }

    /// Borrows the field currently focused.
    pub(crate) const fn active_state(&self) -> &TextFieldState {
        match self.focus {
            DetailsField::Title => &self.title,
            DetailsField::Notes => &self.notes,
        }
    }

    /// Mutably borrows the field currently focused.
    pub(crate) const fn active_state_mut(&mut self) -> &mut TextFieldState {
        match self.focus {
            DetailsField::Title => &mut self.title,
            DetailsField::Notes => &mut self.notes,
        }
    }

    /// Borrows the title field's state, for the shared element.
    pub(crate) const fn title_state(&self) -> &TextFieldState {
        &self.title
    }

    /// Borrows the notes field's state, for the shared element.
    pub(crate) const fn notes_state(&self) -> &TextFieldState {
        &self.notes
    }

    /// Clones the notes layout handle shared with the [`TextArea`].
    pub(crate) fn notes_layout(&self) -> Rc<RefCell<Option<TextAreaLayout>>> {
        Rc::clone(&self.notes_layout)
    }

    /// Returns the notes area's vertical scroll.
    pub(crate) const fn notes_scroll(&self) -> Pixels {
        self.notes_scroll
    }

    /// Whether the active field is safe to save: no composing (marked) text.
    pub(crate) const fn can_save(&self) -> bool {
        self.active_state().marked.is_none()
    }

    /// Applies Enter: it leaves the title for the notes, or inserts a newline.
    pub(crate) fn enter(&mut self) {
        match self.focus {
            DetailsField::Title => self.focus = DetailsField::Notes,
            DetailsField::Notes => self.notes.replace_committed_multiline(None, "\n"),
        }
    }

    /// Moves the notes caret one line up (`delta` negative) or down.
    pub(crate) fn move_notes_vertical(&mut self, delta: f32) {
        let layout = self.notes_layout.borrow();
        let Some(layout) = layout.as_ref() else {
            return;
        };
        let caret = text_area_position_for(layout, self.notes.selection.end);
        let target = point(
            caret.x,
            caret.y - self.notes_scroll + layout.line_height * delta,
        );
        let index = text_area_index_at(layout, target, self.notes_scroll);
        self.notes.selection = index..index;
    }

    /// Adjusts the notes scroll so the caret stays inside the viewport.
    pub(crate) fn scroll_notes_to_caret(&mut self) {
        let layout = self.notes_layout.borrow();
        let Some(layout) = layout.as_ref() else {
            return;
        };
        let caret = text_area_position_for(layout, self.notes.selection.end);
        let top = caret.y - self.notes_scroll;
        let bottom = top + layout.line_height;
        if top < layout.bounds.top() {
            self.notes_scroll -= layout.bounds.top() - top;
        } else if bottom > layout.bounds.bottom() {
            self.notes_scroll += bottom - layout.bounds.bottom();
        }
        if self.notes_scroll < px(0.0) {
            self.notes_scroll = px(0.0);
        }
    }
}

/// Renders the dimmed overlay, the panel, and the Cancel/Save buttons.
pub(crate) fn details_modal(
    theme: Theme,
    editor: &DetailsEditor,
    line_height: Pixels,
    entity: &Entity<TaskListView>,
) -> impl IntoElement {
    let title_active = editor.focus == DetailsField::Title;
    let notes_active = editor.focus == DetailsField::Notes;
    let error = editor.error.clone();
    let save = entity.clone();
    let cancel = entity.clone();

    overlay().child(
        div()
            .id("details-modal")
            .w(px(560.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .p(px(22.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .text_color(theme.text)
            .child(section_title(theme, "Task details"))
            .child(label(theme, "Title"))
            .child(
                div()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if title_active {
                        theme.accent
                    } else {
                        theme.border
                    })
                    .bg(theme.background)
                    .px(px(10.0))
                    .py(px(7.0))
                    .child(TextField {
                        view: entity.clone(),
                        placeholder: "Task title".into(),
                        theme,
                        state: TaskListView::details_title_state,
                        active: title_active,
                    }),
            )
            .child(label(theme, "Notes"))
            .child(
                div()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if notes_active {
                        theme.accent
                    } else {
                        theme.border
                    })
                    .bg(theme.background)
                    .px(px(10.0))
                    .py(px(7.0))
                    .child(TextArea {
                        view: entity.clone(),
                        placeholder: "Notes".into(),
                        theme,
                        state: TaskListView::details_notes_state,
                        active: notes_active,
                        height: line_height * 5.0,
                        scroll: editor.notes_scroll(),
                        layout: editor.notes_layout(),
                    }),
            )
            .when_some(error.as_deref(), |this, message| {
                this.child(error_banner(theme, message))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(quiet_button(theme, "details-cancel", "Cancel", move |cx| {
                        cancel.update(cx, TaskListView::close_details);
                    }))
                    .child(primary_button(theme, "details-save", "Save", move |cx| {
                        save.update(cx, TaskListView::save_details);
                    })),
            ),
    )
}

fn overlay() -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00_00_00_aa))
}

fn error_banner(theme: Theme, message: &str) -> impl IntoElement {
    div()
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(4.0))
        .text_size(px(11.5))
        .bg(theme.danger_background)
        .text_color(theme.danger)
        .child(message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tally_core::test_support::ts;

    #[test]
    fn editor_starts_on_the_title_with_all_text_selected() {
        let task = Task::new("draft", ts(1)).unwrap();
        let editor = DetailsEditor::from_task(&task);
        assert_eq!(editor.focus, DetailsField::Title);
        assert_eq!(editor.title.text, "draft");
        assert_eq!(editor.title.selection, 0..5);
    }

    #[test]
    fn editor_refuses_save_while_composing() {
        let task = Task::new("draft", ts(1)).unwrap();
        let mut editor = DetailsEditor::from_task(&task);
        editor.title.replace_marked(None, "に", None);
        assert!(!editor.can_save());
        editor.title.replace_committed(None, "日本");
        assert!(editor.can_save());
    }
}
