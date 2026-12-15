use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, KeyDownEvent, MouseButton, Pixels, Point, Render, SharedString,
    UTF16Selection, Window, canvas, div, prelude::*, px, rgb,
};

pub enum TextFieldEvent {
    Submit(String),
    Cancel,
}

pub struct TextField {
    text: String,
    cursor: usize,
    all_selected: bool,
    compact: bool,
    placeholder: SharedString,
    focus_handle: FocusHandle,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            all_selected: false,
            compact: false,
            placeholder: placeholder.into(),
            focus_handle: cx.focus_handle().tab_stop(true),
        }
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self.cursor = self.text.len();
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.cursor = self.text.len();
        self.all_selected = !self.text.is_empty();
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.text = text.into();
        self.cursor = self.text.len();
        self.all_selected = false;
        cx.notify();
    }

    fn prev_boundary(&self, from: usize) -> usize {
        self.text[..from].char_indices().last().map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self, from: usize) -> usize {
        self.text[from..].chars().next().map_or(from, |c| from + c.len_utf8())
    }

    fn prev_word(&self, from: usize) -> usize {
        let is_sep = |c: char| c.is_whitespace() || "@.:/\\-_".contains(c);
        let before = &self.text[..from];
        let trimmed = before.trim_end_matches(is_sep);
        trimmed.rfind(is_sep).map_or(0, |i| i + 1)
    }

    fn next_word(&self, from: usize) -> usize {
        let is_sep = |c: char| c.is_whitespace() || "@.:/\\-_".contains(c);
        let after = &self.text[from..];
        let skip = after.len() - after.trim_start_matches(is_sep).len();
        let rest = &after[skip..];
        from + skip + rest.find(is_sep).unwrap_or(rest.len())
    }

    fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.all_selected = false;
    }

    fn insert(&mut self, text: &str) {
        if self.all_selected {
            self.clear();
        }
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = &ks.modifiers;
        let word = m.control || m.alt;
        let all = self.all_selected;
        match ks.key.as_str() {
            "enter" => cx.emit(TextFieldEvent::Submit(self.text.clone())),
            "escape" => cx.emit(TextFieldEvent::Cancel),
            "tab" if m.shift => window.focus_prev(cx),
            "tab" => window.focus_next(cx),
            "left" if all => self.cursor = 0,
            "right" if all => self.cursor = self.text.len(),
            "backspace" | "delete" if all => self.clear(),
            "left" => {
                self.cursor = if word { self.prev_word(self.cursor) } else { self.prev_boundary(self.cursor) }
            }
            "right" => {
                self.cursor = if word { self.next_word(self.cursor) } else { self.next_boundary(self.cursor) }
            }
            "home" => self.cursor = 0,
            "end" => self.cursor = self.text.len(),
            "backspace" => {
                let start = if word { self.prev_word(self.cursor) } else { self.prev_boundary(self.cursor) };
                self.text.replace_range(start..self.cursor, "");
                self.cursor = start;
            }
            "delete" => {
                let end = if word { self.next_word(self.cursor) } else { self.next_boundary(self.cursor) };
                self.text.replace_range(self.cursor..end, "");
            }
            "a" if m.control || m.platform => {
                self.select_all(cx);
                cx.stop_propagation();
                return;
            }
            "v" if m.control || m.platform => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.insert(text.lines().next().unwrap_or("").trim());
                }
            }
            "c" if m.control || m.platform => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.text.clone()));
                cx.stop_propagation();
                return;
            }
            _ => return,
        }
        self.all_selected = false;
        cx.stop_propagation();
        cx.notify();
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let at = self.text[..self.cursor].encode_utf16().count();
        Some(UTF16Selection { range: at..at, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let empty = self.text.is_empty();
        let entity = cx.entity();
        let focus = self.focus_handle.clone();
        let caret = || div().flex_none().w(px(1.5)).h(px(16.)).bg(rgb(0x4cc2ff));
        let (before, after) = self.text.split_at(self.cursor);

        div()
            .key_context("TextField")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                window.focus(&this.focus_handle, cx);
                this.cursor = this.text.len();
                this.all_selected = false;
                cx.notify();
            }))
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(px(if self.compact { 24. } else { 32. }))
            .px(px(if self.compact { 5. } else { 8. }))
            .overflow_hidden()
            .rounded(px(6.))
            .bg(rgb(0x1b1b1b))
            .border_1()
            .border_color(if focused { rgb(0x4cc2ff) } else { rgb(0x3a3a3a) })
            .text_sm()
            .text_color(rgb(0xffffff))
            .whitespace_nowrap()
            .when(empty, |d| {
                d.when(focused, |d| d.child(caret()))
                    .child(div().text_color(rgb(0x7a7a7a)).child(self.placeholder.clone()))
            })
            .when(!empty && self.all_selected && focused, |d| {
                d.child(div().bg(rgb(0x264f78)).child(self.text.clone()))
            })
            .when(!empty && !(self.all_selected && focused), |d| {
                d.child(before.to_string())
                    .when(focused, |d| d.child(caret()))
                    .child(after.to_string())
            })
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}
