//! A single-line text field with caret, selection, and macOS IME support.
//!
//! The capture overlay and the inline composer share this element. State lives
//! on the view; the element only paints it and registers the input handler so
//! `EntityInputHandler` can route IME composition to the view.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    GlobalElementId, IntoElement, LayoutId, Pixels, Point, SharedString, Style, TextAlign, TextRun,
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
    }

    /// Replaces the range (or the selection) with multiline text, clearing the mark.
    ///
    /// Mirrors [`Self::replace_committed`] but keeps newlines: `\r\n` and `\r`
    /// are normalised to `\n` so pasted text keeps its paragraphs.
    #[allow(dead_code, reason = "first used by the details modal in Task 4")]
    pub(crate) fn replace_committed_multiline(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = self.replacement_range(range);
        let text = normalise_newlines(text);
        let end = range.start + text.len();
        self.text.replace_range(range, &text);
        self.selection = end..end;
        self.marked = None;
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
    }

    /// Removes the selection, or one grapheme after the caret.
    #[allow(dead_code, reason = "first used by the details modal in Task 4")]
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
    }

    /// Moves the caret one grapheme left, collapsing any selection.
    pub(crate) fn move_left(&mut self, extend: bool) {
        if !extend && !self.selection.is_empty() {
            self.selection = self.selection.start..self.selection.start;
            return;
        }
        let Some(previous) = self.text[..self.selection.start]
            .grapheme_indices()
            .last()
            .map(|(index, _)| index)
        else {
            return;
        };
        if extend {
            self.selection.start = previous;
        } else {
            self.selection = previous..previous;
        }
    }

    /// Moves the caret one grapheme right, collapsing any selection.
    pub(crate) fn move_right(&mut self, extend: bool) {
        if !extend && !self.selection.is_empty() {
            self.selection = self.selection.end..self.selection.end;
            return;
        }
        let Some((offset, grapheme)) = self.text[self.selection.end..].grapheme_indices().next()
        else {
            return;
        };
        let next = self.selection.end + offset + grapheme.len();
        if extend {
            self.selection.end = next;
        } else {
            self.selection = next..next;
        }
    }

    /// Selects everything.
    pub(crate) const fn select_all(&mut self) {
        self.selection = 0..self.text.len();
    }

    /// Places the caret at the end.
    pub(crate) const fn move_to_end(&mut self) {
        self.selection = self.text.len()..self.text.len();
    }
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
        let focus = self.view.read(cx).field_focus();
        let active = self.active;
        if active {
            window.handle_input(
                &focus,
                ElementInputHandler::new(bounds, self.view.clone()),
                cx,
            );
        }
        let Some(line) = prepaint.take() else {
            return;
        };
        let (selection, composing) = {
            let state = (self.state)(self.view.read(cx));
            (state.selection.clone(), state.marked.is_some())
        };
        let caret = line.x_for_index(selection.end);
        let offset = (caret + px(2.0) - bounds.size.width).max(px(0.0));
        let origin = point(bounds.left() - offset, bounds.top());
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if active && focus.is_focused(window) && !selection.is_empty() {
                let start = line.x_for_index(selection.start);
                window.paint_quad(gpui::fill(
                    Bounds::new(
                        point(origin.x + start.min(caret), origin.y),
                        size((caret - start).abs(), bounds.size.height),
                    ),
                    self.theme.selected,
                ));
            }
            if let Err(error) = line.paint(origin, window.line_height(), window, cx) {
                eprintln!("tally: could not paint the field: {error}");
            }
            if active && focus.is_focused(window) && selection.is_empty() && !composing {
                window.paint_quad(gpui::fill(
                    Bounds::new(
                        point(origin.x + caret, origin.y),
                        size(px(2.0), bounds.size.height),
                    ),
                    self.theme.accent,
                ));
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
}

/// The laid-out geometry a [`TextArea`] shares with its owning view.
///
/// `prepaint` refreshes this every frame so the view can map clicks to byte
/// offsets and offsets back to points without re-shaping the text itself.
#[allow(dead_code, reason = "first used by the details modal in Task 4")]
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
/// and registers the input handler. The task-details modal will host this
/// element in Task 4, which is why nothing wires it into a screen yet.
#[allow(dead_code, reason = "first used by the details modal in Task 4")]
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
    type PrepaintState = ();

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
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.view.read(cx).field_focus();
        let active = self.active;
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
        let layout_guard = self.layout.borrow();
        let Some(layout) = layout_guard.as_ref() else {
            return;
        };
        let line_height = layout.line_height;
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            let mut y = -scroll;
            for line in &layout.lines {
                let origin = point(bounds.left(), bounds.top() + y);
                if let Err(error) =
                    line.paint(origin, line_height, TextAlign::Left, Some(bounds), window, cx)
                {
                    eprintln!("tally: could not paint the text area: {error}");
                }
                y += line.size(line_height).height;
            }
            if active && focus.is_focused(window) && !selection.is_empty() {
                let start = text_area_position_for(layout, selection.start);
                let end = text_area_position_for(layout, selection.end);
                let start_y = start.y - scroll;
                let end_y = end.y - scroll;
                if start_y == end_y {
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(start.x, start_y),
                            size(end.x - start.x, line_height),
                        ),
                        theme.selected,
                    ));
                } else {
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(start.x, start_y),
                            size(bounds.right() - start.x, line_height),
                        ),
                        theme.selected,
                    ));
                    let mut middle_y = start_y + line_height;
                    while middle_y < end_y {
                        window.paint_quad(gpui::fill(
                            Bounds::new(
                                point(bounds.left(), middle_y),
                                size(bounds.size.width, line_height),
                            ),
                            theme.selected,
                        ));
                        middle_y += line_height;
                    }
                    window.paint_quad(gpui::fill(
                        Bounds::new(
                            point(bounds.left(), end_y),
                            size(end.x - bounds.left(), line_height),
                        ),
                        theme.selected,
                    ));
                }
            }
            if active && focus.is_focused(window) && selection.is_empty() && !composing {
                let caret = text_area_position_for(layout, selection.end);
                window.paint_quad(gpui::fill(
                    Bounds::new(
                        point(caret.x, caret.y - scroll),
                        size(px(2.0), line_height),
                    ),
                    theme.accent,
                ));
            }
        });
    }
}

/// Maps a byte `index` to its window-space point in `layout`, unscrolled.
///
/// Out-of-range indices clamp to the nearest edge of the text rather than
/// panicking: values at or past the end resolve to the end of the last line.
#[allow(dead_code, reason = "first used by the details modal in Task 4")]
fn text_area_position_for(layout: &TextAreaLayout, index: usize) -> Point<Pixels> {
    let mut offset = 0;
    let mut y = px(0.0);
    for line in &layout.lines {
        let line_len = line.len();
        if index <= offset + line_len {
            let relative = index.saturating_sub(offset);
            let local = line
                .position_for_index(relative, layout.line_height)
                .unwrap_or_else(|| point(px(0.0), px(0.0)));
            return point(layout.bounds.left() + local.x, layout.bounds.top() + y + local.y);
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
#[allow(dead_code, reason = "first used by the details modal in Task 4")]
fn text_area_index_at(layout: &TextAreaLayout, position: Point<Pixels>, scroll: Pixels) -> usize {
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
#[allow(dead_code, reason = "first used by the details modal in Task 4")]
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
        reversed: false,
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

/// Converts a UTF-16 range to UTF-8 for `replace_committed`.
pub(crate) fn negotiated_range(
    state: &TextFieldState,
    range: Option<Range<usize>>,
) -> Option<Range<usize>> {
    range.map(|range| state.range_from_utf16(range))
}

#[cfg(test)]
mod tests {
    use super::*;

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
