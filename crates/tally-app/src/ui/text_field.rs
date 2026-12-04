//! A single-line text field with caret, selection, and macOS IME support.
//!
//! The capture overlay and the inline composer share this element. State lives
//! on the view; the element only paints it and registers the input handler so
//! `EntityInputHandler` can route IME composition to the view.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

use gpui::{
    App, Bounds, ClipboardItem, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, GlobalElementId, Hitbox, HitboxBehavior, IntoElement, KeyDownEvent,
    LayoutId, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Style, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, point, px, relative, size,
};

use crate::ui::theme::Theme;

/// Committed text, a `UTF-8` selection, and an optional marked (composing) range.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct TextFieldState {
    /// Committed text.
    pub(crate) text: String,
    /// Selection in `UTF-8` byte offsets.
    pub(crate) selection: Range<usize>,
    /// Marked (IME) range in `UTF-8` byte offsets.
    pub(crate) marked: Option<Range<usize>>,
    pub(crate) reversed: bool,
}

impl TextFieldState {
    /// Clears the text, selection, and composition.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether there is nothing to submit.
    pub(crate) fn is_idle(&self) -> bool {
        self.marked.is_some() || self.text.trim().is_empty()
    }

    /// Converts a `UTF-16` range from `AppKit` into `UTF-8` offsets.
    fn range_from_utf16(&self, range: Range<usize>) -> Range<usize> {
        let start = utf8_offset(&self.text, range.start);
        start..utf8_offset(&self.text, range.end).max(start)
    }

    /// Converts a `UTF-8` range into the `UTF-16` offsets `AppKit` expects.
    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        utf16_offset(&self.text, range.start)..utf16_offset(&self.text, range.end)
    }

    fn replacement_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.clone())
    }

    /// Replaces the range (or the selection) with plain text and clears the mark.
    pub(crate) fn replace_committed(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = self.replacement_range(range);
        let text = single_line(text);
        let end = range.start + text.len();
        self.text.replace_range(range, &text);
        self.selection = end..end;
        self.marked = None;
        self.reversed = false;
    }

    /// Replaces the range (or the selection) with multiline text, clearing the mark.
    ///
    /// Mirrors [`Self::replace_committed`] but keeps newlines: `\r\n` and `\r`
    /// are normalised to `\n` so pasted text keeps its paragraphs.
    pub(crate) fn replace_committed_multiline(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = self.replacement_range(range);
        let text = normalise_newlines(text);
        let end = range.start + text.len();
        self.text.replace_range(range, &text);
        self.selection = end..end;
        self.marked = None;
        self.reversed = false;
    }

    /// Replaces a range with composing text and marks it.
    pub(crate) fn replace_marked(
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
        self.selection = selected.map_or(end..end, |selected| {
            let selected = utf8_range(text, selected);
            start + selected.start..start + selected.end
        });
    }

    /// Removes the selection, or one grapheme before the caret.
    pub(crate) fn backspace(&mut self) {
        if self.selection.is_empty() {
            let caret = self.selection.start;
            let Some(previous) = self.text[..caret]
                .grapheme_indices()
                .last()
                .map(|(index, _)| index)
            else {
                return;
            };
            self.text.replace_range(previous..caret, "");
            self.selection = previous..previous;
        } else {
            let range = self.selection.clone();
            self.text.replace_range(range.clone(), "");
            self.selection = range.start..range.start;
        }
        self.marked = None;
        self.reversed = false;
    }

    /// Removes the selection, or one grapheme after the caret.
    pub(crate) fn delete_forward(&mut self) {
        if self.selection.is_empty() {
            let caret = self.selection.start;
            let Some((offset, grapheme)) = self.text[caret..].grapheme_indices().next() else {
                return;
            };
            let end = caret + offset + grapheme.len();
            self.text.replace_range(caret..end, "");
            self.selection = caret..caret;
        } else {
            let range = self.selection.clone();
            self.text.replace_range(range.clone(), "");
            self.selection = range.start..range.start;
        }
        self.marked = None;
        self.reversed = false;
    }

    pub(crate) const fn caret(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn move_caret(&mut self, target: usize, extend: bool) {
        if extend {
            let anchor = if self.reversed {
                self.selection.end
            } else {
                self.selection.start
            };
            self.selection = anchor.min(target)..anchor.max(target);
            self.reversed = target < anchor;
        } else {
            self.selection = target..target;
            self.reversed = false;
        }
    }

    pub(crate) fn select_click(
        &mut self,
        index: usize,
        count: usize,
        extend: bool,
        multiline: bool,
    ) {
        use unicode_segmentation::UnicodeSegmentation as _;
        let index = index.min(self.text.len());
        if count >= 3 {
            if multiline {
                let start = self.text[..index].rfind('\n').map_or(0, |i| i + 1);
                let end = self.text[index..]
                    .find('\n')
                    .map_or(self.text.len(), |i| index + i + 1);
                self.selection = start..end;
                self.reversed = false;
            } else {
                self.select_all();
            }
        } else if count == 2 && !self.text.is_empty() {
            let probe = if index == self.text.len() {
                self.text.char_indices().next_back().map_or(0, |(i, _)| i)
            } else {
                index
            };
            if let Some((start, segment)) = self
                .text
                .split_word_bound_indices()
                .find(|(start, segment)| *start <= probe && probe < *start + segment.len())
            {
                self.selection = start..start + segment.len();
                self.reversed = false;
            }
        } else {
            self.move_caret(index, extend);
        }
    }

    pub(crate) fn move_left(&mut self, extend: bool) {
        let caret = self.caret();
        let target = if !extend && !self.selection.is_empty() {
            self.selection.start
        } else {
            self.text[..caret]
                .grapheme_indices()
                .last()
                .map_or(0, |(index, _)| index)
        };
        self.move_caret(target, extend);
    }

    pub(crate) fn move_right(&mut self, extend: bool) {
        let caret = self.caret();
        let target = if !extend && !self.selection.is_empty() {
            self.selection.end
        } else {
            self.text[caret..]
                .grapheme_indices()
                .next()
                .map_or(self.text.len(), |(offset, g)| caret + offset + g.len())
        };
        self.move_caret(target, extend);
    }

    pub(crate) fn move_boundary(&mut self, end: bool, extend: bool) {
        self.move_caret(if end { self.text.len() } else { 0 }, extend);
    }

    fn move_line_boundary(&mut self, end: bool, extend: bool) {
        let caret = self.caret();
        let target = if end {
            self.text[caret..]
                .find('\n')
                .map_or(self.text.len(), |offset| caret + offset)
        } else {
            self.text[..caret]
                .rfind('\n')
                .map_or(0, |offset| offset + 1)
        };
        self.move_caret(target, extend);
    }

    fn move_word(&mut self, right: bool, extend: bool) {
        self.move_caret(self.word_boundary(right), extend);
    }

    fn word_boundary(&self, right: bool) -> usize {
        use unicode_segmentation::UnicodeSegmentation as _;
        let caret = self.caret();
        if right {
            self.text[caret..]
                .split_word_bound_indices()
                .find(|(_, word)| word.chars().any(char::is_alphanumeric))
                .map_or(self.text.len(), |(i, word)| caret + i + word.len())
        } else {
            self.text[..caret]
                .split_word_bound_indices()
                .rev()
                .find(|(_, word)| word.chars().any(char::is_alphanumeric))
                .map_or(0, |(i, _)| i)
        }
    }

    fn delete_word(&mut self, right: bool) {
        if !self.selection.is_empty() {
            self.backspace();
            return;
        }
        let caret = self.caret();
        let boundary = self.word_boundary(right);
        let range = if right {
            caret..boundary
        } else {
            boundary..caret
        };
        self.delete_range(range);
    }

    fn delete_to_line_boundary(&mut self, end: bool, multiline: bool) {
        if !self.selection.is_empty() {
            self.backspace();
            return;
        }
        let caret = self.caret();
        let boundary = if !multiline {
            if end { self.text.len() } else { 0 }
        } else if end {
            self.text[caret..]
                .find('\n')
                .map_or(self.text.len(), |offset| caret + offset)
        } else {
            self.text[..caret]
                .rfind('\n')
                .map_or(0, |offset| offset + 1)
        };
        let range = if end {
            caret..boundary
        } else {
            boundary..caret
        };
        self.delete_range(range);
    }

    fn delete_range(&mut self, range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        self.text.replace_range(range.clone(), "");
        self.selection = range.start..range.start;
        self.marked = None;
        self.reversed = false;
    }

    pub(crate) const fn select_all(&mut self) {
        self.selection = 0..self.text.len();
        self.reversed = false;
    }

    pub(crate) const fn move_to_end(&mut self) {
        self.selection = self.text.len()..self.text.len();
        self.reversed = false;
    }
}

/// Shared keyboard editing for single and multiline fields. Returns whether the key was handled.
pub(crate) fn handle_edit_key(
    state: &mut TextFieldState,
    event: &KeyDownEvent,
    cx: &App,
    multiline: bool,
) -> bool {
    let key = event.keystroke.key.as_str();
    let modifiers = event.keystroke.modifiers;
    if state.marked.is_some() {
        return false;
    }
    if modifiers.platform {
        match key {
            "backspace" => state.delete_to_line_boundary(false, multiline),
            "delete" => state.delete_to_line_boundary(true, multiline),
            "a" => state.select_all(),
            "c" | "x" => {
                let selected = state.text.get(state.selection.clone()).unwrap_or_default();
                if !selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
                    if key == "x" {
                        state.backspace();
                    }
                }
            }
            "v" => {
                if !event.is_held
                    && let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                {
                    if multiline {
                        state.replace_committed_multiline(None, &text);
                    } else {
                        state.replace_committed(None, &text);
                    }
                }
            }
            "left" | "right" | "up" | "down" => {
                let end = matches!(key, "right" | "down");
                if multiline && matches!(key, "left" | "right") {
                    state.move_line_boundary(end, modifiers.shift);
                } else {
                    state.move_boundary(end, modifiers.shift);
                }
            }
            _ => return false,
        }
        return true;
    }
    if modifiers.alt && matches!(key, "backspace" | "delete") {
        state.delete_word(key == "delete");
        return true;
    }
    if modifiers.alt && matches!(key, "left" | "right") {
        state.move_word(key == "right", modifiers.shift);
        return true;
    }
    if modifiers.alt || modifiers.control {
        return false;
    }
    match key {
        "left" => state.move_left(modifiers.shift),
        "right" => state.move_right(modifiers.shift),
        "backspace" => state.backspace(),
        "delete" => state.delete_forward(),
        "home" => state.move_boundary(false, modifiers.shift),
        "end" => state.move_boundary(true, modifiers.shift),
        _ => return false,
    }
    true
}

/// A grapheme iterator shim so the field does not depend on a range type.
trait GraphemeIndices {
    fn grapheme_indices(&self) -> Box<dyn Iterator<Item = (usize, &str)> + '_>;
}

impl GraphemeIndices for str {
    fn grapheme_indices(&self) -> Box<dyn Iterator<Item = (usize, &str)> + '_> {
        use unicode_segmentation::UnicodeSegmentation;
        Box::new(UnicodeSegmentation::grapheme_indices(self, true))
    }
}

/// Paints one field for `view`.
pub(crate) struct TextField<E: EntityInputHandler> {
    /// The view that owns the state and receives input.
    pub(crate) view: Entity<E>,
    /// Placeholder shown while empty.
    pub(crate) placeholder: SharedString,
    /// Theme used for placeholder, selection, and caret.
    pub(crate) theme: Theme,
    /// Reads the state out of the view.
    pub(crate) state: fn(&E) -> &TextFieldState,
    /// Whether this field is the one the person is editing.
    pub(crate) active: bool,
}

impl<E: TextFieldHost> IntoElement for TextField<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl<E: TextFieldHost> Element for TextField<E> {
    type RequestLayoutState = ();
    type PrepaintState = (gpui::ShapedLine, Hitbox);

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
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = (self.state)(self.view.read(cx));
        let text_style = window.text_style();
        let (text, color) = if state.text.is_empty() {
            (self.placeholder.clone(), self.theme.muted.into())
        } else {
            (SharedString::from(state.text.clone()), text_style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: text_style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(range) = state.marked.clone() {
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
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);
        (line, window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "paint is one sequential pass: background, selection, text, caret"
    )]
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
        let host = self.view.read(cx);
        let focus = host.field_focus();
        let active = self.active && host.text_field_active();
        if active {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
        }
        let (line, hitbox) = prepaint;
        if self.active {
            let hitbox = hitbox.clone();
            let blur_hitbox = hitbox.clone();
            let line = line.clone();
            let view = self.view.clone();
            let focus = focus.clone();
            let blur_focus = focus.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                window.focus(&focus);
                view.update(cx, |host, cx| {
                    host.set_text_field_active(true);
                    let state = host.text_field_state_mut();
                    if state.marked.is_some() {
                        return;
                    }
                    let caret = line.x_for_index(state.caret());
                    let offset = (caret + px(2.0) - bounds.size.width).max(px(0.0));
                    let index = if state.text.is_empty() {
                        0
                    } else {
                        line.closest_index_for_x(event.position.x - bounds.left() + offset)
                            .min(state.text.len())
                    };
                    state.select_click(index, event.click_count, event.modifiers.shift, false);
                    cx.notify();
                });
            });
            let hitbox = blur_hitbox;
            let view = self.view.clone();
            let focus = blur_focus;
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || hitbox.bounds.contains(&event.position)
                {
                    return;
                }
                view.update(cx, |host, _cx| host.set_text_field_active(false));
                window.focus(&focus);
            });
        }
        let (selection, caret_index, composing) = {
            let state = (self.state)(self.view.read(cx));
            (
                state.selection.clone(),
                state.caret(),
                state.marked.is_some(),
            )
        };
        let caret = line.x_for_index(caret_index);
        let offset = (caret + px(2.0) - bounds.size.width).max(px(0.0));
        let origin = point(bounds.left() - offset, bounds.top());
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if active && focus.is_focused(window) && !selection.is_empty() {
                let start = line.x_for_index(selection.start);
                let end = line.x_for_index(selection.end);
                window.paint_quad(gpui::fill(
                    Bounds::new(
                        point(origin.x + start.min(end), origin.y),
                        size((end - start).abs(), bounds.size.height),
                    ),
                    gpui::Rgba {
                        a: 0.4,
                        ..self.theme.accent
                    },
                ));
            }
            if let Err(error) = line.paint(origin, window.line_height(), window, cx) {
                eprintln!("tally: could not paint the field: {error}");
            }
            if active && focus.is_focused(window) && selection.is_empty() && !composing {
                static BLINK_EPOCH: OnceLock<Instant> = OnceLock::new();
                let elapsed = BLINK_EPOCH.get_or_init(Instant::now).elapsed();
                if elapsed.as_millis() % 1000 < 560 {
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(origin.x + caret, origin.y),
                            size(px(2.0), bounds.size.height),
                        ),
                        self.theme.accent,
                    ));
                }
                window.request_animation_frame();
            }
        });
    }
}

/// The subset of `EntityInputHandler` a field needs, implemented by each view.
pub(crate) trait TextFieldHost: EntityInputHandler {
    /// Borrows the state this view paints.
    fn text_field_state(&self) -> &TextFieldState;
    /// Mutably borrows the state this view paints.
    fn text_field_state_mut(&mut self) -> &mut TextFieldState;
    /// The handle that receives keyboard focus for this field.
    fn field_focus(&self) -> gpui::FocusHandle;
    /// Whether this field owns text input rather than merely the view focus.
    fn text_field_active(&self) -> bool;
    /// Updates whether a text field owns text input.
    fn set_text_field_active(&mut self, active: bool);
}

/// The laid-out geometry a [`TextArea`] shares with its owning view.
///
/// `prepaint` refreshes this every frame so the view can map clicks to byte
/// offsets and offsets back to points without re-shaping the text itself.
#[derive(Debug)]
pub(crate) struct TextAreaLayout {
    /// One shaped, wrapped line per newline-delimited paragraph.
    pub(crate) lines: Vec<gpui::WrappedLine>,
    /// The line height every line was shaped with.
    pub(crate) line_height: Pixels,
    /// The bounds the text was shaped into.
    pub(crate) bounds: Bounds<Pixels>,
}

/// A multiline text area with caret, selection, and macOS IME support.
///
/// Like [`TextField`], state lives on the view; the element shapes, paints,
/// and registers the input handler. The task-details modal hosts this element.
pub(crate) struct TextArea<E: EntityInputHandler> {
    /// The view that owns the state and receives input.
    pub(crate) view: Entity<E>,
    /// Placeholder shown while empty.
    pub(crate) placeholder: SharedString,
    /// Theme used for placeholder, selection, and caret.
    pub(crate) theme: Theme,
    /// Reads the state out of the view.
    pub(crate) state: fn(&E) -> &TextFieldState,
    /// Whether this area is the one the person is editing.
    pub(crate) active: bool,
    /// The fixed height of the area.
    pub(crate) height: Pixels,
    /// Vertical scroll offset, in pixels.
    pub(crate) scroll: Pixels,
    /// The layout shared with the owning view, refreshed by `prepaint`.
    pub(crate) layout: Rc<RefCell<Option<TextAreaLayout>>>,
}

impl<E: TextFieldHost> IntoElement for TextArea<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl<E: TextFieldHost> Element for TextArea<E> {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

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
        style.size.height = self.height.into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = (self.state)(self.view.read(cx));
        let text_style = window.text_style();
        let (text, color) = if state.text.is_empty() {
            (self.placeholder.clone(), self.theme.muted.into())
        } else {
            (SharedString::from(state.text.clone()), text_style.color)
        };
        let run = TextRun {
            len: text.len(),
            font: text_style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = if let Some(range) = state.marked.clone() {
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
        let lines = window
            .text_system()
            .shape_text(text, font_size, &runs, Some(bounds.size.width), None)
            .unwrap_or_default();
        let line_height = window.line_height();
        *self.layout.borrow_mut() = Some(TextAreaLayout {
            lines: lines.into_iter().collect(),
            line_height,
            bounds,
        });
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the area paints selection, text, and caret together"
    )]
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
        let host = self.view.read(cx);
        let focus = host.field_focus();
        let active = self.active && host.text_field_active();
        let scroll = self.scroll;
        let theme = self.theme;
        let (selection, composing) = {
            let state = (self.state)(self.view.read(cx));
            (state.selection.clone(), state.marked.is_some())
        };
        if active {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
        }
        if self.active {
            let hitbox = prepaint.clone();
            let blur_hitbox = hitbox.clone();
            let layout = Rc::clone(&self.layout);
            let view = self.view.clone();
            let focus = focus.clone();
            let blur_focus = focus.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                let Some(index) = layout
                    .borrow()
                    .as_ref()
                    .map(|layout| text_area_index_at(layout, event.position, scroll))
                else {
                    return;
                };
                window.focus(&focus);
                view.update(cx, |host, cx| {
                    host.set_text_field_active(true);
                    let state = host.text_field_state_mut();
                    if state.marked.is_none() {
                        state.select_click(index, event.click_count, event.modifiers.shift, true);
                        cx.notify();
                    }
                });
            });
            let hitbox = blur_hitbox;
            let view = self.view.clone();
            let focus = blur_focus;
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || hitbox.bounds.contains(&event.position)
                {
                    return;
                }
                view.update(cx, |host, _cx| host.set_text_field_active(false));
                window.focus(&focus);
            });
        }
        let layout_guard = self.layout.borrow();
        let Some(layout) = layout_guard.as_ref() else {
            return;
        };
        let line_height = layout.line_height;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if active && focus.is_focused(window) && !selection.is_empty() {
                let start = text_area_position_for(layout, selection.start);
                let end = text_area_position_for(layout, selection.end);
                let start_y = start.y - scroll;
                let end_y = end.y - scroll;
                if start_y == end_y {
                    window.paint_quad(gpui::fill(
                        Bounds::new(point(start.x, start_y), size(end.x - start.x, line_height)),
                        gpui::Rgba {
                            a: 0.4,
                            ..theme.accent
                        },
                    ));
                } else {
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(start.x, start_y),
                            size(bounds.right() - start.x, line_height),
                        ),
                        gpui::Rgba {
                            a: 0.4,
                            ..theme.accent
                        },
                    ));
                    let mut middle_y = start_y + line_height;
                    while middle_y < end_y {
                        window.paint_quad(gpui::fill(
                            Bounds::new(
                                point(bounds.left(), middle_y),
                                size(bounds.size.width, line_height),
                            ),
                            gpui::Rgba {
                                a: 0.4,
                                ..theme.accent
                            },
                        ));
                        middle_y += line_height;
                    }
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(bounds.left(), end_y),
                            size(end.x - bounds.left(), line_height),
                        ),
                        gpui::Rgba {
                            a: 0.4,
                            ..theme.accent
                        },
                    ));
                }
            }
            let mut y = -scroll;
            for line in &layout.lines {
                let origin = point(bounds.left(), bounds.top() + y);
                if let Err(error) = line.paint(
                    origin,
                    line_height,
                    TextAlign::Left,
                    Some(bounds),
                    window,
                    cx,
                ) {
                    eprintln!("tally: could not paint the text area: {error}");
                }
                y += line.size(line_height).height;
            }
            if active && focus.is_focused(window) && selection.is_empty() && !composing {
                static BLINK_EPOCH: OnceLock<Instant> = OnceLock::new();
                let elapsed = BLINK_EPOCH.get_or_init(Instant::now).elapsed();
                if elapsed.as_millis() % 1000 < 560 {
                    let caret = text_area_position_for(layout, selection.end);
                    window.paint_quad(gpui::fill(
                        Bounds::new(point(caret.x, caret.y - scroll), size(px(2.0), line_height)),
                        theme.accent,
                    ));
                }
                window.request_animation_frame();
            }
        });
    }
}

/// Maps a byte `index` to its window-space point in `layout`, unscrolled.
///
/// Out-of-range indices clamp to the nearest edge of the text rather than
/// panicking: values at or past the end resolve to the end of the last line.
pub(crate) fn text_area_position_for(layout: &TextAreaLayout, index: usize) -> Point<Pixels> {
    let mut offset = 0;
    let mut y = px(0.0);
    for line in &layout.lines {
        let line_len = line.len();
        if index <= offset + line_len {
            let relative = index.saturating_sub(offset);
            let local = line
                .position_for_index(relative, layout.line_height)
                .unwrap_or_else(|| point(px(0.0), px(0.0)));
            return point(
                layout.bounds.left() + local.x,
                layout.bounds.top() + y + local.y,
            );
        }
        offset += line_len + 1;
        y += line.size(layout.line_height).height;
    }
    point(layout.bounds.left(), layout.bounds.top() + y)
}

/// Maps a window-space `point` plus the current `scroll` to the byte index
/// nearest that position in `layout`.
///
/// Points above or below the text clamp to the start or end rather than
/// panicking.
pub(crate) fn text_area_index_at(
    layout: &TextAreaLayout,
    position: Point<Pixels>,
    scroll: Pixels,
) -> usize {
    let y = position.y - layout.bounds.top() + scroll;
    let x = position.x - layout.bounds.left();
    let mut offset = 0;
    let mut line_top = px(0.0);
    for line in &layout.lines {
        let height = line.size(layout.line_height).height;
        if y < line_top + height {
            let local = point(x, y - line_top);
            let relative = match line.closest_index_for_position(local, layout.line_height) {
                Ok(index) | Err(index) => index,
            };
            return offset + relative;
        }
        offset += line.len() + 1;
        line_top += height;
    }
    offset.saturating_sub(1)
}

fn single_line(text: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    const SEPARATORS: [char; 3] = ['\n', '\r', '\u{2028}'];
    if text.contains(SEPARATORS) {
        Cow::Owned(text.replace("\r\n", " ").replace(SEPARATORS, " "))
    } else {
        Cow::Borrowed(text)
    }
}

/// Normalises `\r\n` and `\r` to `\n`, leaving every other character alone.
fn normalise_newlines(text: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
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

/// Running a field's `EntityInputHandler` needs these helpers on every host.
pub(crate) fn selected_range(state: &TextFieldState) -> UTF16Selection {
    UTF16Selection {
        range: state.range_to_utf16(&state.selection),
        reversed: state.reversed,
    }
}

/// Returns the text in `range` for `AppKit`.
pub(crate) fn text_in_range(state: &TextFieldState, range: Range<usize>) -> String {
    let range = state.range_from_utf16(range);
    state.text.get(range).unwrap_or_default().to_owned()
}

/// The marked range in `UTF-16`, for `AppKit`.
pub(crate) fn marked_range(state: &TextFieldState) -> Option<Range<usize>> {
    state
        .marked
        .as_ref()
        .map(|range| state.range_to_utf16(range))
}

#[cfg(test)]
mod tests {
    #[test]
    fn multi_click_selects_unicode_words_and_paragraphs() {
        use super::TextFieldState;
        let mut state = TextFieldState {
            text: "café time\nnext line".into(),
            ..Default::default()
        };
        state.select_click(2, 2, false, true);
        assert_eq!(&state.text[state.selection.clone()], "café");
        state.select_click(2, 3, false, true);
        assert_eq!(&state.text[state.selection.clone()], "café time\n");
        state.select_click(12, 3, false, false);
        assert_eq!(state.selection, 0..state.text.len());
    }
    use super::*;

    #[test]
    fn command_arrows_use_visual_line_boundaries_in_multiline_text() {
        let mut state = TextFieldState {
            text: "first line\nsecond line".into(),
            ..Default::default()
        };
        state.move_to_end();
        state.move_line_boundary(false, true);
        assert_eq!(&state.text[state.selection.clone()], "second line");
        state.move_boundary(false, true);
        assert_eq!(state.selection, 0..state.text.len());
    }

    #[test]
    fn word_selection_can_reverse_and_contract() {
        let mut state = TextFieldState {
            text: "one two 🌍 three".into(),
            ..Default::default()
        };
        state.move_to_end();
        state.move_word(false, true);
        assert_eq!(&state.text[state.selection.clone()], "three");
        state.move_word(false, true);
        assert_eq!(&state.text[state.selection.clone()], "two 🌍 three");
        state.move_word(true, true);
        assert_eq!(&state.text[state.selection.clone()], " 🌍 three");
        state.move_boundary(false, false);
        state.move_word(true, true);
        assert_eq!(&state.text[state.selection.clone()], "one");
    }

    #[test]
    fn command_shift_selects_to_the_requested_boundary() {
        let mut state = TextFieldState {
            text: "hello 🌍".into(),
            selection: 6..6,
            ..Default::default()
        };
        state.move_boundary(false, true);
        assert_eq!(&state.text[state.selection.clone()], "hello ");
        state.selection = 6..6;
        state.move_boundary(true, true);
        assert_eq!(&state.text[state.selection.clone()], "🌍");
    }

    #[test]
    fn composition_blocks_submit_and_respects_relative_utf16_selection() {
        let mut state = TextFieldState::default();
        state.replace_committed(None, "a終");
        state.replace_marked(Some(1..1), "😀にほん", Some(2..4));
        assert_eq!(state.text, "a😀にほん終");
        assert_eq!(state.selection, 5..11);
        assert!(state.is_idle(), "composing text is not submittable");
        state.replace_committed(None, "日本");
        assert_eq!(state.text, "a日本終");
        assert_eq!(state.selection, 7..7);
        assert!(!state.is_idle());
    }

    #[test]
    fn backspace_removes_a_grapheme_and_selection() {
        let mut state = TextFieldState::default();
        state.replace_committed(None, "héllo");
        state.backspace();
        assert_eq!(state.text, "héll");
        state.selection = 0..3;
        state.backspace();
        assert_eq!(state.text, "ll");
        assert_eq!(state.selection, 0..0);
    }

    #[test]
    fn arrows_move_by_grapheme_and_select_all_covers_the_text() {
        let mut state = TextFieldState::default();
        state.replace_committed(None, "ab😀");
        state.move_left(false);
        assert_eq!(state.selection.start, 2);
        state.select_all();
        assert_eq!(state.selection, 0..6);
        state.move_left(false);
        assert_eq!(state.selection, 0..0);
    }

    #[test]
    fn multiline_commit_preserves_newlines_and_normalises_crlf() {
        let mut state = TextFieldState::default();
        state.replace_committed_multiline(None, "one\r\ntwo\rthree\nfour");
        assert_eq!(state.text, "one\ntwo\nthree\nfour");
        assert_eq!(state.selection, 18..18);
        assert_eq!(state.marked, None);
    }

    #[test]
    fn multiline_commit_replaces_the_selection_and_forward_delete_crosses_lines() {
        let mut state = TextFieldState::default();
        state.replace_committed_multiline(None, "ab\ncd");
        state.selection = 2..5;
        state.replace_committed_multiline(None, "X");
        assert_eq!(state.text, "abX");
        state.selection = 1..1;
        state.delete_forward();
        assert_eq!(state.text, "aX");
    }

    #[test]
    fn single_line_commit_flattens_pasted_newlines() {
        let mut state = TextFieldState::default();
        state.replace_committed(None, "one\r\ntwo\nthree");
        assert_eq!(state.text, "one two three");
    }
}
