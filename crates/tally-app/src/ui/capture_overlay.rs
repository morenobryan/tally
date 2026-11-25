//! The capture overlay: one text field that files a task and disappears.
//!
//! The overlay owns only its input state. Filing goes through
//! [`TaskListView::capture`](crate::ui::TaskListView), which dispatches
//! [`Command::Capture`](tally_core::Command::Capture) and refreshes the list's
//! cached rows before this window closes.
//!
//! Text entry uses GPUI's `EntityInputHandler`, so macOS input methods can
//! compose (marked text) before anything is filed. `CaptureState::commit`
//! refuses to return text while a composition is in progress.

use std::ops::Range;

use async_channel::Sender;
use gpui::{
    App, Bounds, Context, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    FocusHandle, GlobalElementId, IntoElement, KeyDownEvent, LayoutId, ParentElement, Pixels,
    Render, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, WeakEntity, Window, div,
    fill, point, prelude::*, px, relative, size,
};
use tally_platform::FrontmostApp;

use crate::ui::TaskListView;
use crate::ui::theme::Theme;

/// Messages the overlay and the hotkey listener send to the window manager
/// task in [`app`](crate::app).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureEvent {
    /// The global hotkey was pressed.
    Hotkey,
    /// The overlay window has closed and can be replaced.
    Closed,
}

/// The text field's contents and whether an input method is composing.
///
/// Kept separate from the task list's search state: the overlay is its own
/// editor, and `commit` is the single gate through which text can become a
/// task.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CaptureState {
    /// Everything typed, including any marked (uncommitted) composition.
    pub(crate) text: String,
    /// Whether an input method has marked text that is not final yet.
    pub(crate) composing: bool,
}

impl CaptureState {
    /// Returns the trimmed text ready to file, or `None` while composing,
    /// empty, or whitespace-only.
    ///
    /// On `Some`, the field is cleared for the next capture. On `None` the
    /// text is left untouched, so a blocked commit never loses input.
    pub(crate) fn commit(&mut self) -> Option<String> {
        if self.composing {
            return None;
        }
        let trimmed = self.text.trim();
        if trimmed.is_empty() {
            return None;
        }
        let committed = trimmed.to_owned();
        self.text.clear();
        Some(committed)
    }
}

/// The root view of the capture overlay window.
pub(crate) struct CaptureOverlayView {
    target: WeakEntity<TaskListView>,
    /// Where the window manager task listens for "the window closed".
    events: Sender<CaptureEvent>,
    focus: FocusHandle,
    state: CaptureState,
    /// Byte range of the input method's marked text, if any.
    marked: Option<Range<usize>>,
    notice: Option<String>,
    /// Application to reactivate when this window closes.
    previous: Option<FrontmostApp>,
}

impl CaptureOverlayView {
    /// Builds the overlay, focuses its field, and remembers where to file.
    pub(crate) fn new(
        target: WeakEntity<TaskListView>,
        events: Sender<CaptureEvent>,
        window: &mut Window,
        cx: &Context<'_, Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            target,
            events,
            focus,
            state: CaptureState::default(),
            marked: None,
            notice: None,
            previous: None,
        }
    }

    /// Clears the field and remembers the app to return focus to.
    ///
    /// The window is pre-created hidden, so this runs right before it is
    /// ordered front.
    pub(crate) fn prepare(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        previous: Option<FrontmostApp>,
    ) {
        self.state = CaptureState::default();
        self.marked = None;
        self.notice = None;
        self.previous = previous;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Closes the overlay and hands focus back to the previous application.
    ///
    /// The window manager task replaces the closed window from
    /// [`CaptureEvent::Closed`], so the next press is fast again.
    fn finish(&mut self, window: &mut Window) {
        window.remove_window();
        if let Some(previous) = self.previous.take()
            && !previous.activate()
        {
            eprintln!("tally: could not return focus to the previous application");
        }
        let _ = self.events.try_send(CaptureEvent::Closed);
    }

    fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                self.finish(window);
            }
            "enter" => {
                cx.stop_propagation();
                self.submit(window, cx);
            }
            "backspace" => {
                cx.stop_propagation();
                if !self.state.composing {
                    self.backspace(cx);
                }
            }
            _ => {}
        }
    }

    /// Files the field through the task list, then closes only on success.
    ///
    /// A failed capture puts the text back and keeps the overlay open, so the
    /// person can retry or copy their input. If the list window is closed
    /// (GPUI keeps the app alive, but the list entity is gone), the text is
    /// restored and a notice asks for the list to be reopened. Composing text
    /// is never filed.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.state.composing {
            return;
        }
        let Some(text) = self.state.commit() else {
            return;
        };
        let Some(target) = self.target.upgrade() else {
            self.state.text = text;
            self.notice = Some("the task list is closed — reopen it to save this".to_owned());
            cx.notify();
            return;
        };
        match target.update(cx, |list, cx| list.capture(&text, cx)) {
            Ok(()) => self.finish(window),
            Err(message) => {
                self.state.text = text;
                self.notice = Some(message);
                cx.notify();
            }
        }
    }

    fn backspace(&mut self, cx: &mut Context<'_, Self>) {
        let Some((index, _)) = self.state.text.char_indices().next_back() else {
            return;
        };
        self.state.text.truncate(index);
        cx.notify();
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf8_offset(&self.state.text, range.start)..utf8_offset(&self.state.text, range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf16_offset(&self.state.text, range.start)..utf16_offset(&self.state.text, range.end)
    }

    /// Replaces `range` (byte offsets) with `new_text`, keeping the caret at
    /// the end. `range` comes from `AppKit` and is already clamped by the
    /// offset helpers.
    fn replace_range(&mut self, range: Range<usize>, new_text: &str) {
        let before = self.state.text.get(..range.start).unwrap_or_default();
        let after = self.state.text.get(range.end..).unwrap_or_default();
        self.state.text = format!("{before}{new_text}{after}");
    }
}

impl EntityInputHandler for CaptureOverlayView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        *adjusted_range = Some(self.range_to_utf16(&range));
        Some(self.state.text.get(range).unwrap_or_default().to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        let end = self.state.text.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        self.marked = None;
        self.state.composing = false;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let end = self.state.text.len();
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked.clone())
            .unwrap_or(end..end);
        self.replace_range(range, new_text);
        self.marked = None;
        self.state.composing = false;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let end = self.state.text.len();
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked.clone())
            .unwrap_or(end..end);
        let marked = if new_text.is_empty() {
            None
        } else {
            Some(range.start..range.start.saturating_add(new_text.len()))
        };
        self.replace_range(range, new_text);
        self.marked = marked;
        self.state.composing = self.marked.is_some();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Bounds<Pixels>> {
        // The candidate window only needs a stable point near the field.
        Some(Bounds::new(
            element_bounds.origin,
            size(px(2.0), element_bounds.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        Some(self.state.text.encode_utf16().count())
    }
}

impl Render for CaptureOverlayView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let mut root = div()
            .id("capture-overlay")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_4()
            .bg(theme.panel)
            .text_color(theme.text)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted)
                    .child("Capture · ↵ add · esc cancel"),
            )
            .child(CaptureField {
                view: cx.entity(),
                placeholder: "What needs doing?".into(),
                theme,
            });

        if let Some(message) = self.notice.as_deref() {
            root = root.child(
                div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(message.to_owned()),
            );
        }
        root
    }
}

/// A single-line painted text field. Painting is where GPUI expects a view to
/// register its input handler, which is what makes macOS input methods work.
struct CaptureField {
    view: Entity<CaptureOverlayView>,
    placeholder: SharedString,
    theme: Theme,
}

impl IntoElement for CaptureField {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CaptureField {
    type RequestLayoutState = ();
    type PrepaintState = Option<gpui::ShapedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let (text, marked) = {
            let view = self.view.read(cx);
            (view.state.text.clone(), view.marked.clone())
        };
        let text_style = window.text_style();
        let (text, color) = if text.is_empty() {
            (self.placeholder.clone(), self.theme.muted.into())
        } else {
            (SharedString::from(text), text_style.color)
        };

        let run = TextRun {
            len: text.len(),
            font: text_style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(range) = marked {
            vec![
                TextRun {
                    len: range.start,
                    ..run.clone()
                },
                TextRun {
                    len: range.end.saturating_sub(range.start),
                    underline: Some(UnderlineStyle {
                        color: Some(color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: text.len().saturating_sub(range.end),
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect()
        } else {
            vec![run]
        };
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        Some(
            window
                .text_system()
                .shape_line(text, font_size, &runs, None),
        )
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = self.view.read(cx);
        let focus = view.focus.clone();
        let text_len = view.state.text.len();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        let Some(line) = prepaint.take() else {
            return;
        };
        if let Err(error) = line.paint(bounds.origin, window.line_height(), window, cx) {
            eprintln!("tally: could not paint the capture field: {error}");
        }
        if focus.is_focused(window) {
            let caret = if text_len == 0 { 0 } else { text_len };
            let x = line.x_for_index(caret);
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.left() + x, bounds.top()),
                    size(px(2.0), bounds.size.height),
                ),
                self.theme.accent,
            ));
        }
    }
}

fn utf8_offset(text: &str, utf16_offset: usize) -> usize {
    let mut utf8 = 0;
    let mut utf16 = 0;
    for ch in text.chars() {
        if utf16 >= utf16_offset {
            break;
        }
        utf16 += ch.len_utf16();
        utf8 += ch.len_utf8();
    }
    utf8
}

fn utf16_offset(text: &str, utf8_offset: usize) -> usize {
    let mut utf16 = 0;
    let mut utf8 = 0;
    for ch in text.chars() {
        if utf8 >= utf8_offset {
            break;
        }
        utf8 += ch.len_utf8();
        utf16 += ch.len_utf16();
    }
    utf16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_composition_blocks_commit() {
        let mut s = CaptureState {
            text: "にほ".into(),
            composing: true,
        };
        assert_eq!(s.commit(), None);
        s.composing = false;
        assert_eq!(s.commit(), Some("にほ".into()));
    }

    #[test]
    fn capture_commit_clears_the_field_only_when_it_returns_text() {
        let mut s = CaptureState {
            text: "buy milk".into(),
            composing: false,
        };
        assert_eq!(s.commit(), Some("buy milk".into()));
        assert_eq!(s.text, "");
        assert_eq!(s.commit(), None);
    }

    #[test]
    fn capture_commit_rejects_blank_text_and_keeps_it() {
        let mut s = CaptureState {
            text: "   \n".into(),
            composing: false,
        };
        assert_eq!(s.commit(), None);
        assert_eq!(s.text, "   \n");
    }

    #[test]
    fn capture_commit_trims_outer_whitespace_but_keeps_inner_spacing() {
        let mut s = CaptureState {
            text: "  write the  plan  ".into(),
            composing: false,
        };
        assert_eq!(s.commit(), Some("write the  plan".into()));
    }

    #[test]
    fn capture_offsets_round_trip_through_utf16() {
        let text = "にほa";
        assert_eq!(utf16_offset(text, 0), 0);
        assert_eq!(utf8_offset(text, 0), 0);
        assert_eq!(utf16_offset(text, 3), 1);
        assert_eq!(utf8_offset(text, 1), 3);
        assert_eq!(utf16_offset(text, text.len()), 3);
        assert_eq!(utf8_offset(text, 3), text.len());
    }
}
