//! Janela principal: barra de título com abas no estilo do Windows Terminal,
//! menu de perfis e diálogo de conexão SSH rápida.

use gpui::{
    AnyElement, App, Context, Decorations, Entity, FocusHandle, Focusable, Hsla, KeyDownEvent,
    MouseButton, ResizeEdge, Subscription, Window, WindowControlArea, actions, anchored, deferred,
    div, prelude::*, px, rgb,
};

use crate::config::{Config, Profile, ProfileKind, config_path};
use crate::terminal::{Palette, TerminalEvent, TerminalView, to_hsla};
use crate::text_field::{TextField, TextFieldEvent};

actions!(
    workspace,
    [
        NewTab,
        CloseTab,
        NextTab,
        PrevTab,
        ToggleProfileMenu,
        QuickConnect,
        OpenSettings,
        Quit,
    ]
);

const TITLEBAR_HEIGHT: f32 = 40.0;
const TAB_HEIGHT: f32 = 32.0;
const RESIZE_BORDER: f32 = 5.0;

// Cores da interface (tema escuro do Windows Terminal).
const UI_BG: u32 = 0x202020;
const UI_HOVER: u32 = 0x2d2d2d;
const UI_TEXT: u32 = 0xffffff;
const UI_TEXT_DIM: u32 = 0xa8a8a8;
const UI_MENU_BG: u32 = 0x2b2b2b;
const UI_BORDER: u32 = 0x3a3a3a;
const UI_ACCENT: u32 = 0x4cc2ff;
const UI_CLOSE_HOVER: u32 = 0xc42b1c;

struct Tab {
    view: Entity<TerminalView>,
    _subscription: Subscription,
}

pub struct Workspace {
    config: Config,
    tabs: Vec<Tab>,
    active: usize,
    menu_open: bool,
    /// Quando o menu foi fechado por um clique fora dele (ver `toggle_menu`).
    menu_closed_at: Option<std::time::Instant>,
    quick_connect: Option<(Entity<TextField>, Subscription)>,
    focus_handle: FocusHandle,
    terminal_bg: Hsla,
}

impl Focusable for Workspace {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Workspace {
    pub fn new(config: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let terminal_bg = to_hsla(Palette::from_config(&config).background);
        let mut this = Workspace {
            config,
            tabs: Vec::new(),
            active: 0,
            menu_open: false,
            menu_closed_at: None,
            quick_connect: None,
            focus_handle: cx.focus_handle(),
            terminal_bg,
        };
        let profile = this.config.default_profile().clone();
        this.open_profile(profile, window, cx);
        this
    }

    pub fn open_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let config = &self.config;
        let view = cx.new(|cx| TerminalView::new(profile, config, cx));
        let subscription = cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
            TerminalEvent::TitleChanged => cx.notify(),
            TerminalEvent::CloseRequested => {
                if let Some(index) = this.tabs.iter().position(|t| &t.view == view) {
                    this.close_tab(index, window, cx);
                }
            }
            TerminalEvent::Bell => {}
        });
        self.tabs.push(Tab { view, _subscription: subscription });
        self.activate(self.tabs.len() - 1, window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        self.active = index;
        self.menu_open = false;
        let handle = self.tabs[index].view.focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(index);
        tab.view.update(cx, |view, _| view.shutdown());
        if self.tabs.is_empty() {
            // Como no Windows Terminal: fechar a última aba fecha a janela.
            cx.quit();
            return;
        }
        if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.activate(self.active, window, cx);
    }

    /// Clicar no botão com o menu aberto dispara primeiro o "clique fora"
    /// (que fecha o menu) e depois o clique do botão: sem esta checagem o
    /// menu reabriria na hora.
    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        let just_closed = self
            .menu_closed_at
            .take()
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
        self.menu_open = !self.menu_open && !just_closed;
        cx.notify();
    }

    fn profile_by_index(&self, index: usize) -> Option<Profile> {
        self.config.profiles.get(index).cloned()
    }

    fn open_quick_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let field = cx.new(|cx| TextField::new("usuario@host:porta", cx));
        let subscription = cx.subscribe_in(&field, window, |this, _, event, window, cx| {
            match event {
                TextFieldEvent::Submit(target) => {
                    if let Some(profile) = Profile::ssh_quick(target) {
                        this.quick_connect = None;
                        this.open_profile(profile, window, cx);
                    }
                }
                TextFieldEvent::Cancel => {
                    this.quick_connect = None;
                    this.activate(this.active, window, cx);
                }
            }
            cx.notify();
        });
        window.focus(&field.focus_handle(cx), cx);
        self.quick_connect = Some((field, subscription));
        cx.notify();
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.menu_open = false;
        let path = config_path();
        let result = if cfg!(windows) {
            std::process::Command::new("notepad.exe").arg(&path).spawn()
        } else if cfg!(target_os = "macos") {
            std::process::Command::new("open").arg(&path).spawn()
        } else {
            std::process::Command::new("xdg-open").arg(&path).spawn()
        };
        if let Err(err) = result {
            log::error!("não foi possível abrir {}: {err}", path.display());
        }
        cx.notify();
    }

    /// Atalhos com números: Ctrl+Alt+N troca de aba, Ctrl+Shift+N abre o
    /// perfil N (mesmos atalhos do Windows Terminal).
    fn on_key_down_capture(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let m = &ks.modifiers;
        if !m.control || m.platform {
            return;
        }
        let digit = digit_from_key(&ks.key);
        let Some(n) = digit else { return };
        if m.alt && !m.shift {
            let index = if n == 9 { self.tabs.len().saturating_sub(1) } else { n - 1 };
            self.activate(index, window, cx);
            cx.stop_propagation();
        } else if m.shift && !m.alt {
            if let Some(profile) = self.profile_by_index(n - 1) {
                self.open_profile(profile, window, cx);
            }
            cx.stop_propagation();
        }
    }

    // ----- Renderização -----

    fn render_tab(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let view = self.tabs[index].view.read(cx);
        let title = view.title();
        let badge = view.profile.icon();
        let exited = view.has_exited();
        let active = index == self.active;
        let terminal_bg = self.terminal_bg;

        div()
            .id(("tab", index))
            .group("tab")
            .flex()
            .flex_1()
            .min_w(px(72.))
            .max_w(px(240.))
            .h(px(TAB_HEIGHT))
            .items_center()
            .gap_2()
            .pl_3()
            .pr_1()
            .rounded_t(px(8.))
            .text_sm()
            .when(active, |d| d.bg(terminal_bg).text_color(rgb(UI_TEXT)))
            .when(!active, |d| d.text_color(rgb(UI_TEXT_DIM)).hover(|s| s.bg(rgb(UI_HOVER))))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                this.activate(index, window, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, window, cx| {
                this.close_tab(index, window, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex_none()
                    .px_1()
                    .rounded(px(3.))
                    .text_xs()
                    .text_color(badge_color(&view.profile.kind))
                    .child(badge),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when(exited, |d| d.italic())
                    .child(title),
            )
            .child(
                div()
                    .id(("tab-close", index))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(4.))
                    .text_xs()
                    .text_color(rgb(UI_TEXT_DIM))
                    .hover(|s| s.bg(rgb(0x3d3d3d)).text_color(rgb(UI_TEXT)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_tab(index, window, cx);
                    }))
                    .child("✕"),
            )
            .into_any_element()
    }

    fn render_profile_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut menu = div()
            .id("profile-menu")
            .occlude()
            .mt_1()
            .min_w(px(280.))
            .max_h(px(480.))
            .overflow_y_scroll()
            .p_1()
            .rounded(px(8.))
            .bg(rgb(UI_MENU_BG))
            .border_1()
            .border_color(rgb(UI_BORDER))
            .shadow_lg()
            .text_sm()
            .text_color(rgb(UI_TEXT))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.menu_open = false;
                this.menu_closed_at = Some(std::time::Instant::now());
                cx.notify();
            }));

        for (i, profile) in self.config.profiles.iter().enumerate() {
            let shortcut = (i < 9).then(|| format!("Ctrl+Shift+{}", i + 1));
            menu = menu.child(
                menu_item(("profile", i), profile.icon(), badge_color(&profile.kind), &profile.name, shortcut)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(profile) = this.profile_by_index(i) {
                            this.open_profile(profile, window, cx);
                        }
                    })),
            );
        }
        menu = menu
            .child(div().my_1().h(px(1.)).bg(rgb(UI_BORDER)))
            .child(
                menu_item("quick-ssh", "SSH", rgb(UI_ACCENT).into(), "Conexão SSH rápida…", Some("Ctrl+Shift+O".into()))
                    .on_click(cx.listener(|this, _, window, cx| this.open_quick_connect(window, cx))),
            )
            .child(
                menu_item("settings", "⚙", rgb(UI_TEXT_DIM).into(), "Configurações", Some("Ctrl+,".into()))
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            );
        menu.into_any_element()
    }

    fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let client_decorations = cfg!(windows) || matches!(window.window_decorations(), Decorations::Client { .. });
        let tabs: Vec<AnyElement> = (0..self.tabs.len()).map(|i| self.render_tab(i, cx)).collect();

        let new_tab_buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(TAB_HEIGHT))
            .ml_1()
            .child(
                icon_button("new-tab", "+")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let profile = this.config.default_profile().clone();
                        this.open_profile(profile, window, cx);
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        icon_button("profiles", "⌄")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(cx))),
                    )
                    .when(self.menu_open, |d| {
                        d.child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(self.render_profile_menu(cx))).priority(1))
                    }),
            );

        let drag_area = div()
            .id("drag-area")
            .flex_1()
            .h_full()
            .min_w(px(40.))
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if !cfg!(windows) && event.click_count == 1 {
                    window.start_window_move();
                }
            })
            .on_click(|event, window, _| {
                if !cfg!(windows) && event.click_count() == 2 {
                    window.zoom_window();
                }
            });

        div()
            .flex()
            .flex_none()
            .items_end()
            .w_full()
            .h(px(TITLEBAR_HEIGHT))
            .bg(rgb(UI_BG))
            .pl_2()
            .child(
                div()
                    .flex()
                    .items_end()
                    .flex_shrink(1.)
                    .min_w_0()
                    .overflow_hidden()
                    .gap_px()
                    .children(tabs),
            )
            .child(new_tab_buttons)
            .child(drag_area)
            .when(client_decorations, |d| d.child(window_controls(window, cx)))
            .into_any_element()
    }

    fn render_quick_connect(&self, field: &Entity<TextField>, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("quick-connect-backdrop")
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .pt(px(90.))
            .bg(gpui::hsla(0., 0., 0., 0.45))
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.quick_connect = None;
                this.activate(this.active, window, cx);
            }))
            .child(
                div()
                    .id("quick-connect")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w(px(420.))
                    .h_auto()
                    .p_4()
                    .rounded(px(10.))
                    .bg(rgb(UI_MENU_BG))
                    .border_1()
                    .border_color(rgb(UI_BORDER))
                    .shadow_lg()
                    .text_color(rgb(UI_TEXT))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().text_base().font_weight(gpui::FontWeight::SEMIBOLD).child("Conexão SSH rápida"))
                    .child(field.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(UI_TEXT_DIM))
                            .child("Enter conecta usando o ssh do sistema (chaves, agente e ~/.ssh/config). Esc cancela."),
                    ),
            )
            .into_any_element()
    }
}

fn digit_from_key(key: &str) -> Option<usize> {
    // Com Shift, alguns layouts reportam o símbolo (US: !@#$%^&*().
    const SHIFTED: [&str; 9] = ["!", "@", "#", "$", "%", "^", "&", "*", "("];
    if let Ok(n) = key.parse::<usize>() {
        return (1..=9).contains(&n).then_some(n);
    }
    SHIFTED.iter().position(|s| *s == key).map(|i| i + 1)
}

fn badge_color(kind: &ProfileKind) -> Hsla {
    match kind {
        ProfileKind::Local { .. } => rgb(0x9ad0ff).into(),
        ProfileKind::Wsl { .. } => rgb(0xf5a623).into(),
        ProfileKind::Ssh { .. } => rgb(0x6fdc8c).into(),
    }
}

fn menu_item(
    id: impl Into<gpui::ElementId>,
    badge: &str,
    badge_color: Hsla,
    label: &str,
    shortcut: Option<String>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_3()
        .h(px(32.))
        .px_2()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(UI_HOVER)))
        .child(
            div()
                .w(px(30.))
                .flex_none()
                .text_xs()
                .text_color(badge_color)
                .child(badge.to_string()),
        )
        .child(div().flex_1().whitespace_nowrap().child(label.to_string()))
        .when_some(shortcut, |d, s| {
            d.child(div().pl_4().text_xs().text_color(rgb(UI_TEXT_DIM)).child(s))
        })
}

fn icon_button(id: &'static str, icon: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(32.))
        .h(px(28.))
        .rounded(px(6.))
        .text_color(rgb(UI_TEXT))
        .hover(|s| s.bg(rgb(UI_HOVER)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon)
}

/// Botões minimizar / maximizar / fechar desenhados pela própria aplicação.
fn window_controls(window: &Window, cx: &mut Context<Workspace>) -> AnyElement {
    let maximized = window.is_maximized();
    let button = |id: &'static str, area: WindowControlArea| {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .w(px(46.))
            .h_full()
            .text_color(rgb(UI_TEXT))
            .window_control_area(area)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    };
    let line = |w: f32, h: f32| div().w(px(w)).h(px(h)).bg(rgb(UI_TEXT));

    div()
        .flex()
        .flex_none()
        .self_start()
        .h(px(TITLEBAR_HEIGHT - 8.))
        .child(
            button("minimize", WindowControlArea::Min)
                .hover(|s| s.bg(rgb(UI_HOVER)))
                .on_click(|_, window, _| window.minimize_window())
                .child(line(10., 1.)),
        )
        .child(
            button("maximize", WindowControlArea::Max)
                .hover(|s| s.bg(rgb(UI_HOVER)))
                .on_click(|_, window, _| window.zoom_window())
                .child(if maximized {
                    div().size(px(9.)).border_1().border_color(rgb(UI_TEXT)).mt(px(2.)).ml(px(-2.)).child(
                        div().absolute().size(px(9.)).border_t_1().border_r_1().border_color(rgb(UI_TEXT)).mt(px(-3.)).ml(px(2.)),
                    )
                } else {
                    div().size(px(10.)).border_1().border_color(rgb(UI_TEXT))
                }),
        )
        .child(
            button("close-window", WindowControlArea::Close)
                .hover(|s| s.bg(rgb(UI_CLOSE_HOVER)))
                .on_click(cx.listener(|_, _, _, cx| cx.quit()))
                .child("✕"),
        )
        .into_any_element()
}

/// Bordas invisíveis para redimensionar a janela quando a aplicação desenha
/// a própria decoração (Linux/Wayland).
fn resize_handles(window: &Window) -> Vec<AnyElement> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return vec![];
    };
    if cfg!(windows) || window.is_maximized() {
        return vec![];
    }
    let b = px(RESIZE_BORDER);
    let handle = |id: &'static str, edge: ResizeEdge, cursor: gpui::CursorStyle| {
        div()
            .id(id)
            .absolute()
            .occlude()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.start_window_resize(edge);
                cx.stop_propagation();
            })
    };
    use gpui::CursorStyle::*;
    let mut out = Vec::new();
    if !tiling.top {
        out.push(handle("rz-t", ResizeEdge::Top, ResizeUpDown).top_0().left(b).right(b).h(b).into_any_element());
    }
    if !tiling.bottom {
        out.push(handle("rz-b", ResizeEdge::Bottom, ResizeUpDown).bottom_0().left(b).right(b).h(b).into_any_element());
    }
    if !tiling.left {
        out.push(handle("rz-l", ResizeEdge::Left, ResizeLeftRight).left_0().top(b).bottom(b).w(b).into_any_element());
    }
    if !tiling.right {
        out.push(handle("rz-r", ResizeEdge::Right, ResizeLeftRight).right_0().top(b).bottom(b).w(b).into_any_element());
    }
    if !tiling.top && !tiling.left {
        out.push(handle("rz-tl", ResizeEdge::TopLeft, ResizeUpLeftDownRight).top_0().left_0().size(b).into_any_element());
    }
    if !tiling.top && !tiling.right {
        out.push(handle("rz-tr", ResizeEdge::TopRight, ResizeUpRightDownLeft).top_0().right_0().size(b).into_any_element());
    }
    if !tiling.bottom && !tiling.left {
        out.push(handle("rz-bl", ResizeEdge::BottomLeft, ResizeUpRightDownLeft).bottom_0().left_0().size(b).into_any_element());
    }
    if !tiling.bottom && !tiling.right {
        out.push(handle("rz-br", ResizeEdge::BottomRight, ResizeUpLeftDownRight).bottom_0().right_0().size(b).into_any_element());
    }
    out
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(tab) = self.tabs.get(self.active) {
            let title = tab.view.read(cx).title();
            window.set_window_title(&format!("{title} — Holtz Terminal"));
        }
        let active_view = self.tabs.get(self.active).map(|t| t.view.clone());
        let quick = self.quick_connect.as_ref().map(|(f, _)| f.clone());

        div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus_handle)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(UI_BG))
            .text_color(rgb(UI_TEXT))
            .capture_key_down(cx.listener(Self::on_key_down_capture))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                let profile = this.config.default_profile().clone();
                this.open_profile(profile, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| this.close_tab(this.active, window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                let next = (this.active + 1) % this.tabs.len().max(1);
                this.activate(next, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                let len = this.tabs.len().max(1);
                this.activate((this.active + len - 1) % len, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleProfileMenu, _, cx| this.toggle_menu(cx)))
            .on_action(cx.listener(|this, _: &QuickConnect, window, cx| this.open_quick_connect(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| this.open_settings(cx)))
            .child(self.render_titlebar(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(self.terminal_bg)
                    .when_some(active_view, |d, view| d.child(view)),
            )
            .when_some(quick, |d, field| d.child(self.render_quick_connect(&field, cx)))
            .children(resize_handles(window))
    }
}
