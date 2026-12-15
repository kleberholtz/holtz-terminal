//! Campo de texto de uma linha, usado no diálogo de conexão SSH rápida.
//! O texto chega pelo input handler do GPUI (acentos e IME funcionam).

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, KeyDownEvent, Pixels, Point, Render, SharedString, UTF16Selection,
    Window, canvas, div, prelude::*, px, rgb,
};

pub enum TextFieldEvent {
    Submit(String),
    Cancel,
}

pub struct TextField {
    pub text: String,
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
            placeholder: placeholder.into(),
            focus_handle: cx.focus_handle(),
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = &ks.modifiers;
        match ks.key.as_str() {
            "enter" => cx.emit(TextFieldEvent::Submit(self.text.clone())),
            "escape" => cx.emit(TextFieldEvent::Cancel),
            "backspace" => {
                if m.control {
                    let trimmed = self.text.trim_end_matches(|c: char| !c.is_whitespace() && c != '@' && c != '.');
                    let len = if trimmed.len() == self.text.len() {
                        self.text.trim_end().len().saturating_sub(1)
                    } else {
                        trimmed.len()
                    };
                    self.text.truncate(len);
                } else {
                    self.text.pop();
                }
            }
            "v" if m.control || m.platform => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.text.push_str(text.lines().next().unwrap_or("").trim());
                }
            }
            "c" if m.control || m.platform => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.text.clone()));
            }
            _ => return,
        }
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
        let end = self.text.encode_utf16().count();
        Some(UTF16Selection { range: end..end, reversed: false })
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
        self.text.extend(text.chars().filter(|c| !c.is_control()));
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
        let shown: SharedString = if empty {
            self.placeholder.clone()
        } else {
            self.text.clone().into()
        };
        let entity = cx.entity();
        let focus = self.focus_handle.clone();

        div()
            .key_context("TextField")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .flex()
            .items_center()
            .h(px(34.))
            .px_3()
            .rounded(px(6.))
            .bg(rgb(0x1b1b1b))
            .border_1()
            .border_color(if focused { rgb(0x4cc2ff) } else { rgb(0x3a3a3a) })
            .text_sm()
            .child(
                div()
                    .flex()
                    .items_center()
                    .text_color(if empty { rgb(0x7a7a7a) } else { rgb(0xffffff) })
                    .when(!empty, |d| d.child(shown.clone()))
                    // Cursor de texto.
                    .when(focused, |d| d.child(div().w(px(1.5)).h(px(18.)).bg(rgb(0x4cc2ff))))
                    .when(empty, |d| d.child(shown)),
            )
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
