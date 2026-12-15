use gpui::{Div, ElementId, Hsla, MouseButton, SharedString, Stateful, div, prelude::*, px, rgb};

pub const UI_BG: u32 = 0x202020;
pub const UI_HOVER: u32 = 0x2d2d2d;
pub const UI_TEXT: u32 = 0xffffff;
pub const UI_TEXT_DIM: u32 = 0xa8a8a8;
pub const UI_MENU_BG: u32 = 0x2b2b2b;
pub const UI_PANEL_BG: u32 = 0x252525;
pub const UI_BORDER: u32 = 0x3a3a3a;
pub const UI_ACCENT: u32 = 0x4cc2ff;
pub const UI_ACCENT_TEXT: u32 = 0x000000;
pub const UI_DANGER: u32 = 0xff6b6b;
pub const UI_CLOSE_HOVER: u32 = 0xc42b1c;

pub fn hsla(color: u32) -> Hsla {
    rgb(color).into()
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(30.))
        .px_3()
        .rounded(px(6.))
        .text_sm()
        .cursor_pointer()
        .when(primary, |d| {
            d.bg(rgb(UI_ACCENT))
                .text_color(rgb(UI_ACCENT_TEXT))
                .hover(|s| s.bg(rgb(0x7dd3ff)))
        })
        .when(!primary, |d| {
            d.bg(rgb(0x333333))
                .text_color(rgb(UI_TEXT))
                .border_1()
                .border_color(rgb(UI_BORDER))
                .hover(|s| s.bg(rgb(0x3d3d3d)))
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(label.into())
}

pub fn segment(id: impl Into<ElementId>, label: impl Into<SharedString>, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px_3()
        .rounded(px(5.))
        .text_sm()
        .cursor_pointer()
        .when(selected, |d| d.bg(rgb(UI_ACCENT)).text_color(rgb(UI_ACCENT_TEXT)))
        .when(!selected, |d| d.text_color(rgb(UI_TEXT)).hover(|s| s.bg(rgb(UI_HOVER))))
        .child(label.into())
}

pub fn toggle(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    let knob = div().size(px(12.)).rounded_full().bg(if on { rgb(UI_ACCENT_TEXT) } else { rgb(0xcccccc) });
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .text_sm()
        .child(
            div()
                .flex()
                .items_center()
                .flex_none()
                .w(px(36.))
                .h(px(20.))
                .px(px(4.))
                .rounded_full()
                .when(on, |d| d.bg(rgb(UI_ACCENT)).justify_end())
                .when(!on, |d| d.border_1().border_color(rgb(0x8a8a8a)))
                .child(knob),
        )
        .child(label.into())
}

pub fn labeled(label: impl Into<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().text_xs().text_color(rgb(UI_TEXT_DIM)).child(label.into()))
        .child(control)
}

pub fn hint(text: impl Into<SharedString>) -> Div {
    div().text_xs().text_color(rgb(UI_TEXT_DIM)).child(text.into())
}
