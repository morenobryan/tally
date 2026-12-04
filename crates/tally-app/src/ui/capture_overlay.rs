//! The capture overlay: one text field that files a task and disappears.
//!
//! The overlay owns its input state, not the store. Filing goes through
//! the app entity whether or not a list window is open.
//!
//! Text entry uses GPUI's `EntityInputHandler`, so macOS input methods can
//! compose (marked text) before anything is filed. `CaptureState::submit`
//! refuses to return text while a composition is in progress.

use std::ops::Range;
use std::{borrow::Cow, fmt};

use async_channel::Sender;
use gpui::{
    App, Bounds, Context, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, GlobalElementId, IntoElement, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Render, SharedString, Style, TextRun,
    UTF16Selection, UnderlineStyle, Window, WindowHandle, div, fill, point, prelude::*, px,
    relative, size,
};
use tally_platform::{FrontmostApp, native_key_is_repeat};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::app::{Redo, TallyApp, Undo};
use crate::i18n::t;
use crate::ui::text_field::{self, TextFieldState};
use crate::ui::theme::Theme;
/// Messages the overlay and the hotkey listener send to the window manager
/// task in [`app`](crate::app).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CaptureEvent {
    /// The list has had a frame opportunity; prepare a hidden overlay.
    Prewarm,
    /// The global hotkey was pressed.
    Hotkey,
    /// Capture was invoked from the Tally menu.
    Local,
    /// The overlay window has closed and can be replaced.
    Closed {
        panel: WindowHandle<CaptureOverlayView>,
        return_to_list: bool,
    },
}

/// The text field's contents and whether an input method is composing.
///
/// Kept separate from the task list's search state: the overlay is its own
/// editor, and `commit` is the single gate through which text can become a
/// task.
#[derive(Default)]
struct CaptureState {
    text: String,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
    reversed: bool,
}

impl fmt::Debug for CaptureState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CaptureState { text: <redacted> }")
    }
}

impl CaptureState {
    #[cfg(test)]
    fn from_text(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            selection: text.len()..text.len(),
            marked: None,
            reversed: false,
        }
    }

    fn submit(&mut self, file: impl FnOnce(&str) -> Result<(), String>) -> Result<bool, String> {
        if self.marked.is_some() || self.text.trim().is_empty() {
            return Ok(false);
        }
        file(&self.text)?;
        *self = Self::default();
        Ok(true)
    }

    fn range_from_utf16(&self, range: Range<usize>) -> Range<usize> {
        utf8_range(&self.text, range)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf16_offset(&self.text, range.start)..utf16_offset(&self.text, range.end)
    }

    fn replacement_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.clone())
    }

    fn replace_committed(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = self.replacement_range(range);
        let text = single_line(text);
        let end = range.start + text.len();
        self.text.replace_range(range, &text);
        self.selection = end..end;
        self.marked = None;
    }

    fn replace_marked(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = self.replacement_range(range);
        let start = range.start;
        let end = start + text.len();
        self.text.replace_range(range, text);
        self.marked = (start != end).then_some(start..end);
        // AppKit gives this selection relative to the newly inserted marked
        // text, in UTF-16 units, not relative to the entire field or old range.
        self.selection = selected.map_or(end..end, |selected| {
            let selected = utf8_range(text, selected);
            start + selected.start..start + selected.end
        });
    }

    fn backspace(&mut self) {
        if self.marked.is_some() {
            return;
        }
        let mut range = self.selection.clone();
        if range.is_empty() {
            let prefix = self.text.get(..range.start).unwrap_or_default();
            let Some((start, _)) = prefix.grapheme_indices(true).next_back() else {
                return;
            };
            range.start = start;
        }
        let start = range.start;
        self.text.replace_range(range, "");
        self.selection = start..start;
    }
}

/// The root view of the capture overlay window.
pub(crate) struct CaptureOverlayView {
    app: Entity<TallyApp>,
    /// Where the window manager task listens for "the window closed".
    events: Sender<CaptureEvent>,
    focus: FocusHandle,
    state: CaptureState,
    layout: Option<(gpui::ShapedLine, Bounds<Pixels>)>,
    notice: Option<String>,
    /// Application to reactivate when this window closes.
    previous: Option<FrontmostApp>,
}

impl CaptureOverlayView {
    /// Builds the overlay, focuses its field, and remembers where to file.
    pub(crate) fn new(
        app: Entity<TallyApp>,
        events: Sender<CaptureEvent>,
        window: &mut Window,
        cx: &Context<'_, Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            app,
            events,
            focus,
            state: CaptureState::default(),
            layout: None,
            notice: None,
            previous: None,
        }
    }

    /// Remembers the app to return focus to without changing the draft.
    ///
    /// The window is pre-created hidden, so this runs right before it is
    /// ordered front.
    pub(crate) fn prepare(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
        previous: Option<FrontmostApp>,
        replace_invoker: bool,
    ) {
        if previous.is_some() || replace_invoker {
            self.previous = previous;
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// Closes the overlay and hands focus back to the previous application.
    ///
    /// The window manager task replaces the closed window from
    /// [`CaptureEvent::Closed`], so the next press is fast again.
    fn finish(&mut self, window: &mut Window) {
        window.remove_window();
        let return_to_list = self.previous.is_none();
        if let Some(previous) = self.previous.take()
            && !previous.activate()
        {
            eprintln!("tally: could not return focus to the previous application");
        }
        if let Some(panel) = window.window_handle().downcast() {
            let _ = self.events.try_send(CaptureEvent::Closed {
                panel,
                return_to_list,
            });
        }
    }

    fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let keystroke = &event.keystroke;
        let mut state = TextFieldState {
            text: std::mem::take(&mut self.state.text),
            selection: self.state.selection.clone(),
            marked: self.state.marked.clone(),
            reversed: self.state.reversed,
        };
        let handled = text_field::handle_edit_key(&mut state, event, cx, false);
        self.state.text = state.text;
        self.state.selection = state.selection;
        self.state.marked = state.marked;
        self.state.reversed = state.reversed;
        if handled {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if keystroke.modifiers.platform || keystroke.modifiers.alt || keystroke.modifiers.control {
            return;
        }
        match keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                self.finish(window);
            }
            "enter" => {
                cx.stop_propagation();
                if !event.is_held && !native_key_is_repeat() {
                    self.submit(window, cx);
                }
            }
            "backspace" => {
                cx.stop_propagation();
                if self.state.marked.is_none() {
                    self.state.backspace();
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    /// Whether the overlay's text field owns the document-level undo keys.
    ///
    /// A non-empty draft or an active IME composition means `⌘Z` belongs to
    /// the editor, not to Tally's journal.
    const fn undo_keys_available(&self) -> bool {
        self.state.text.is_empty() && self.state.marked.is_none()
    }

    /// Undoes through the shared app, then repaints the overlay.
    ///
    /// The menu validates actions per active window, so the overlay registers
    /// the same listeners as the list while the draft is empty and the journal
    /// has an undo side. The handler re-checks because the menu frame can lag
    /// a keystroke.
    fn undo_action(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.undo_keys_available() {
            return;
        }
        let repeat = native_key_is_repeat();
        self.app.update(cx, |app, _| app.undo_shortcut(repeat));
        cx.notify();
    }

    /// Redoes through the shared app, then repaints the overlay.
    fn redo_action(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<'_, Self>) {
        if !self.undo_keys_available() {
            return;
        }
        let repeat = native_key_is_repeat();
        self.app.update(cx, |app, _| app.redo_shortcut(repeat));
        cx.notify();
    }

    /// Files through the app controller, then closes only on durable success.
    fn submit(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        match self.state.submit(|text| {
            self.app.update(cx, |app, cx| {
                let result = app.capture(text, None);
                if result.is_ok() {
                    cx.notify();
                }
                result
            })
        }) {
            Ok(true) => self.finish(window),
            Ok(false) => {}
            Err(message) => {
                self.notice = Some(message);
                cx.notify();
            }
        }
    }

    fn current_layout(&self) -> Option<&(gpui::ShapedLine, Bounds<Pixels>)> {
        self.layout
            .as_ref()
            .filter(|(line, _)| line.text.as_ref() == self.state.text)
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
        let range = self.state.range_from_utf16(range_utf16);
        *adjusted_range = Some(self.state.range_to_utf16(&range));
        Some(self.state.text.get(range).unwrap_or_default().to_owned())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.state.range_to_utf16(&self.state.selection),
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Range<usize>> {
        self.state
            .marked
            .as_ref()
            .map(|range| self.state.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) {
        self.state.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.state.replace_committed(range_utf16, new_text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.state
            .replace_marked(range_utf16, new_text, new_selected_range_utf16);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.state.range_from_utf16(range_utf16);
        let (left, right) = self
            .current_layout()
            .map_or((px(0.0), px(0.0)), |(line, bounds)| {
                let offset = bounds.left() - element_bounds.left();
                (
                    offset + line.x_for_index(range.start),
                    offset + line.x_for_index(range.end),
                )
            });
        Some(Bounds::new(
            point(
                element_bounds.left() + left.min(right),
                element_bounds.top(),
            ),
            size(
                (right - left).abs().max(px(2.0)),
                element_bounds.size.height,
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<'_, Self>,
    ) -> Option<usize> {
        let (line, bounds) = self.current_layout()?;
        let index = line.closest_index_for_x(point.x - bounds.left());
        Some(utf16_offset(&self.state.text, index))
    }
}

impl Render for CaptureOverlayView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let theme =
            crate::ui::ResolveTheme::resolve(self.app.read(cx).theme_mode, window.appearance());
        let (can_undo, can_redo) = {
            let app = self.app.read(cx);
            if self.undo_keys_available() {
                (app.can_undo(), app.can_redo())
            } else {
                (false, false)
            }
        };
        let mut root = div()
            .id("capture-overlay")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .size_full()
            .gap(px(10.0))
            .px(px(18.0))
            .py(px(14.0))
            .bg(theme.surface)
            .font_family(crate::ui::theme::SANS)
            .text_color(theme.text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(theme.muted)
                            .child(t("CAPTURE")),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(theme.faint)
                            .child(t("↵ add · esc cancel")),
                    ),
            )
            .child(CaptureField {
                view: cx.entity(),
                placeholder: t("What needs doing?").into(),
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
        if can_undo {
            root = root.on_action(cx.listener(Self::undo_action));
        }
        if can_redo {
            root = root.on_action(cx.listener(Self::redo_action));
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
            (view.state.text.clone(), view.state.marked.clone())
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
        let selection = view.state.selection.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );

        let Some(line) = prepaint.take() else {
            return;
        };
        let caret = line.x_for_index(selection.end);
        let offset = (caret + px(2.0) - bounds.size.width).max(px(0.0));
        let origin = point(bounds.left() - offset, bounds.top());
        let click_line = line.clone();
        let click_view = self.view.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
            if phase != DispatchPhase::Bubble
                || event.button != MouseButton::Left
                || !bounds.contains(&event.position)
            {
                return;
            }
            click_view.update(cx, |view, cx| {
                if view.state.marked.is_some() {
                    return;
                }
                let mut state = TextFieldState {
                    text: view.state.text.clone(),
                    selection: view.state.selection.clone(),
                    marked: None,
                    reversed: view.state.reversed,
                };
                let index = click_line
                    .closest_index_for_x(event.position.x - origin.x)
                    .min(state.text.len());
                state.select_click(index, event.click_count, event.modifiers.shift, false);
                view.state.selection = state.selection;
                view.state.reversed = state.reversed;
                cx.notify();
            });
        });
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if focus.is_focused(window) && !selection.is_empty() {
                let start = line.x_for_index(selection.start);
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + start.min(caret), origin.y),
                        size((caret - start).abs(), bounds.size.height),
                    ),
                    self.theme.selected,
                ));
            }
            if let Err(error) = line.paint(origin, window.line_height(), window, cx) {
                eprintln!("tally: could not paint the capture field: {error}");
            }
            if focus.is_focused(window) && selection.is_empty() {
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + caret, origin.y),
                        size(px(2.0), bounds.size.height),
                    ),
                    self.theme.accent,
                ));
            }
        });
        self.view.update(cx, |view, _| {
            view.layout = Some((line, Bounds::new(origin, bounds.size)));
        });
    }
}

fn single_line(text: &str) -> Cow<'_, str> {
    let separators = [
        '\r', '\n', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}', '\t',
    ];
    if text.contains(separators) {
        Cow::Owned(text.replace("\r\n", " ").replace(separators, " "))
    } else {
        Cow::Borrowed(text)
    }
}

fn utf8_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = utf8_offset(text, range.start);
    start..utf8_offset(text, range.end).max(start)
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
    fn ime_composition_blocks_commit_and_honors_relative_utf16_selection() {
        let mut s = CaptureState::from_text("a終");
        s.replace_marked(Some(1..1), "😀にほん", Some(2..4));
        assert_eq!(s.text, "a😀にほん終");
        assert_eq!(s.selection, 5..11);
        assert_eq!(s.marked, Some(1..14));
        assert_eq!(
            s.submit(|_| panic!("composing text reached persistence")),
            Ok(false)
        );
        s.replace_committed(None, "日本");
        assert_eq!(s.text, "a日本終");
        assert_eq!(s.selection, 7..7);
        assert!(s.marked.is_none());
    }

    #[test]
    fn failed_submission_preserves_exact_draft_and_selection_until_success() {
        let mut s = CaptureState::from_text("  buy  milk  ");
        let selection = s.selection.clone();
        assert_eq!(
            s.submit(|text| {
                assert_eq!(text, "  buy  milk  ");
                Err("disk full".to_owned())
            }),
            Err("disk full".to_owned())
        );
        assert_eq!(s.text, "  buy  milk  ");
        assert_eq!(s.selection, selection);
        assert_eq!(s.submit(|_| Ok(())), Ok(true));
        assert_eq!(s.text, "");
    }

    #[test]
    fn capture_commit_rejects_blank_text_and_keeps_it() {
        let mut s = CaptureState::from_text("   ");
        assert_eq!(
            s.submit(|_| panic!("blank text reached persistence")),
            Ok(false)
        );
        assert_eq!(s.text, "   ");
    }

    #[test]
    fn single_line_paste_preserves_words_and_backspace_removes_graphemes() {
        let mut s = CaptureState::default();
        s.replace_committed(None, "a\r\nb\nc\u{2028}e\u{301}👨‍👩‍👧‍👦");
        assert_eq!(s.text, "a b c e\u{301}👨‍👩‍👧‍👦");
        s.backspace();
        assert_eq!(s.text, "a b c e\u{301}");
        s.backspace();
        assert_eq!(s.text, "a b c ");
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
