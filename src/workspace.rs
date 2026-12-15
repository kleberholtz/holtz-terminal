use std::collections::HashMap;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Context, Decorations, DragMoveEvent, Entity, EntityId, FocusHandle,
    Focusable, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, PathBuilder, Pixels, Point, ResizeEdge, SharedString, SpringAnimation, SpringConfig,
    Subscription, Window, WindowControlArea, actions, anchored, canvas, deferred, div, fill, point,
    prelude::*, px, relative, rgb, size,
};

use crate::config::{Config, Profile, ProfileKind, config_path};
use crate::panes::{Axis, Direction, PaneNode};
use crate::settings::{SettingsEvent, SettingsModal};
use crate::shortcuts;
use crate::terminal::{Palette, TerminalEvent, TerminalView, to_hsla};
use crate::text_field::{TextField, TextFieldEvent};
use crate::ui::*;

actions!(
    workspace,
    [
        NewTab,
        CloseTab,
        DuplicateTab,
        RenameTab,
        ClosePane,
        NextTab,
        PrevTab,
        ToggleProfileMenu,
        QuickConnect,
        OpenSettings,
        OpenSettingsFile,
        Quit,
        SplitRight,
        SplitDown,
        SplitAuto,
        FocusPaneLeft,
        FocusPaneRight,
        FocusPaneUp,
        FocusPaneDown,
        ResizePaneLeft,
        ResizePaneRight,
        ResizePaneUp,
        ResizePaneDown,
        TogglePaneZoom,
    ]
);

#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub struct ActivateTab(pub usize);

#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = workspace, no_json)]
pub struct OpenProfile(pub usize);

const TITLEBAR_HEIGHT: f32 = 40.0;
const TAB_HEIGHT: f32 = 32.0;
const RESIZE_BORDER: f32 = 5.0;
const DIVIDER: f32 = 4.0;
const RESIZE_STEP: f32 = 0.05;

const TAB_SWITCH: Duration = Duration::from_millis(180);
const TAB_SLIDE: f32 = 28.0;
const MODAL_SPRING: SpringConfig = SpringConfig::new(1600.0, 80.0, 1.0);
const MODAL_EXIT: Duration = Duration::from_millis(200);
const POPUP_SPRING: SpringConfig = SpringConfig::new(2500.0, 100.0, 1.0);
const POPUP_EXIT: Duration = Duration::from_millis(150);
const POPUP_SLIDE: f32 = 8.0;

type Pane = Entity<TerminalView>;

struct Tab {
    id: usize,
    root: PaneNode<Pane>,
    active: Pane,
    zoomed: bool,
    custom_title: Option<String>,
}

impl Tab {
    fn title(&self, cx: &App) -> String {
        self.custom_title.clone().unwrap_or_else(|| self.active.read(cx).title())
    }
}

struct Renaming {
    tab_id: usize,
    field: Entity<TextField>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone)]
struct DraggedTab {
    tab_id: usize,
    title: SharedString,
    badge: &'static str,
    badge_color: Hsla,
}

#[derive(Clone, Copy)]
struct DraggedDivider {
    split_id: usize,
}

struct TabGhost(DraggedTab);

impl Render for TabGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(TAB_HEIGHT))
            .w(px(200.))
            .px_3()
            .rounded(px(8.))
            .bg(rgb(0x2f2f2f))
            .border_1()
            .border_color(rgb(UI_ACCENT))
            .shadow_lg()
            .opacity(0.92)
            .text_sm()
            .text_color(rgb(UI_TEXT))
            .child(div().text_xs().text_color(self.0.badge_color).child(self.0.badge))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis().child(self.0.title.clone()))
    }
}

struct EmptyDrag;

impl Render for EmptyDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

enum ExitingModal {
    QuickConnect(Entity<TextField>),
    Settings(Entity<SettingsModal>),
}

#[derive(Clone, Copy, PartialEq)]
enum Popup {
    Profiles,
    Tab(usize, Point<Pixels>),
}

#[derive(Clone, Copy, Default)]
struct TabSwitch {
    seq: usize,
    tab_id: usize,
    from: f32,
}

struct ParkedSettings {
    modal: Entity<SettingsModal>,
    subscription: Subscription,
    pane: Pane,
}

pub struct Workspace {
    config: Config,
    tabs: Vec<Tab>,
    active: usize,
    tab_switch: TabSwitch,
    modal_seq: usize,
    exiting: Option<(usize, ExitingModal)>,
    popup_seq: usize,
    popup: Option<Popup>,
    popup_exiting: Option<(usize, Popup)>,
    next_id: usize,
    menu_open: bool,
    menu_closed_at: Option<std::time::Instant>,
    tab_menu: Option<(usize, Point<Pixels>)>,
    renaming: Option<Renaming>,
    quick_connect: Option<(Entity<TextField>, Subscription)>,
    settings: Option<(Entity<SettingsModal>, Subscription)>,
    parked_settings: Option<ParkedSettings>,
    pane_subscriptions: HashMap<EntityId, Vec<Subscription>>,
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
            tab_switch: TabSwitch::default(),
            modal_seq: 0,
            exiting: None,
            popup_seq: 0,
            popup: None,
            popup_exiting: None,
            next_id: 1,
            menu_open: false,
            menu_closed_at: None,
            tab_menu: None,
            renaming: None,
            quick_connect: None,
            settings: None,
            parked_settings: None,
            pane_subscriptions: HashMap::new(),
            focus_handle: cx.focus_handle(),
            terminal_bg,
        };
        let profile = this.config.default_profile().clone();
        this.open_profile(profile, window, cx);
        this
    }

    fn next_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    fn new_pane(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) -> Pane {
        let config = &self.config;
        let pane = cx.new(|cx| TerminalView::new(profile, config, cx));
        let events = cx.subscribe_in(&pane, window, |this, pane, event, window, cx| match event {
            TerminalEvent::TitleChanged => cx.notify(),
            TerminalEvent::CloseRequested => this.close_pane(pane.clone(), window, cx),
            TerminalEvent::Bell => {}
        });
        let weak = pane.downgrade();
        let focus = cx.on_focus_in(&pane.focus_handle(cx), window, move |this, _, cx| {
            if let Some(pane) = weak.upgrade() {
                this.pane_focused(&pane, cx);
            }
        });
        self.pane_subscriptions.insert(pane.entity_id(), vec![events, focus]);
        pane
    }

    fn release_pane(&mut self, pane: &Pane, cx: &mut Context<Self>) {
        self.pane_subscriptions.remove(&pane.entity_id());
        pane.update(cx, |view, _| view.shutdown());
    }

    fn pane_focused(&mut self, pane: &Pane, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.root.contains(pane))
            && tab.active != *pane
        {
            tab.active = pane.clone();
            cx.notify();
        }
    }

    fn focus_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get(self.active) {
            let handle = tab.active.focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn split(&mut self, profile: Option<Profile>, axis: Option<Axis>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else { return };
        let target = tab.active.clone();
        let (profile, axis) = {
            let view = target.read(cx);
            let axis = axis.unwrap_or_else(|| match view.pixel_size() {
                Some(s) if s.height > s.width => Axis::Vertical,
                _ => Axis::Horizontal,
            });
            (profile.unwrap_or_else(|| view.profile.clone()), axis)
        };
        self.menu_open = false;
        let pane = self.new_pane(profile, window, cx);
        let id = self.next_id();
        let tab = &mut self.tabs[self.active];
        tab.root.split(&target, pane.clone(), axis, id);
        tab.active = pane;
        tab.zoomed = false;
        self.focus_active_pane(window, cx);
    }

    fn close_pane(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|t| t.root.contains(&pane)) else {
            return;
        };
        let tab = &mut self.tabs[index];
        if tab.root.len() == 1 {
            self.close_tab(index, window, cx);
            return;
        }
        let next = [Direction::Left, Direction::Up, Direction::Right, Direction::Down]
            .into_iter()
            .find_map(|d| tab.root.neighbor(&pane, d));
        let root = std::mem::replace(&mut tab.root, PaneNode::Leaf(pane.clone()));
        let Some(root) = root.without(&pane) else { return };
        tab.root = root;
        if tab.active == pane {
            tab.active = next.unwrap_or_else(|| tab.root.leaves()[0].clone());
            tab.zoomed = false;
        }
        self.release_pane(&pane, cx);
        if index == self.active {
            self.focus_active_pane(window, cx);
        }
        self.resume_settings(window, cx);
        cx.notify();
    }

    fn close_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get(self.active) {
            let pane = tab.active.clone();
            self.close_pane(pane, window, cx);
        }
    }

    fn focus_direction(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        if tab.zoomed {
            return;
        }
        if let Some(next) = tab.root.neighbor(&tab.active, direction) {
            tab.active = next;
            self.focus_active_pane(window, cx);
        }
    }

    fn resize_pane(&mut self, direction: Direction, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let active = tab.active.clone();
            if tab.root.resize(&active, direction, RESIZE_STEP) {
                cx.notify();
            }
        }
    }

    fn toggle_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(self.active)
            && tab.root.len() > 1
        {
            tab.zoomed = !tab.zoomed;
            self.focus_active_pane(window, cx);
        }
    }

    pub fn open_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.new_pane(profile, window, cx);
        let id = self.next_id();
        self.tabs.push(Tab {
            id,
            root: PaneNode::Leaf(pane.clone()),
            active: pane,
            zoomed: false,
            custom_title: None,
        });
        self.activate(self.tabs.len() - 1, window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let tab_id = self.tabs[index].id;
        if self.tab_switch.tab_id != tab_id {
            let from = match self.tab_index(self.tab_switch.tab_id) {
                Some(previous) if previous < index => 1.,
                Some(_) => -1.,
                None => 0.,
            };
            self.tab_switch = TabSwitch { seq: self.tab_switch.seq + 1, tab_id, from };
        }
        self.active = index;
        self.menu_open = false;
        self.focus_active_pane(window, cx);
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(index);
        if self.renaming.as_ref().is_some_and(|r| r.tab_id == tab.id) {
            self.renaming = None;
        }
        for pane in tab.root.leaves() {
            self.release_pane(&pane, cx);
        }
        if self.tabs.is_empty() {
            cx.quit();
            return;
        }
        if self.active > index || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.activate(self.active, window, cx);
        self.resume_settings(window, cx);
    }

    fn tab_index(&self, tab_id: usize) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == tab_id)
    }

    fn start_rename(&mut self, tab_id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tab_index(tab_id) else { return };
        let title = self.tabs[index].title(cx);
        let field = cx.new(|cx| TextField::new("título automático", cx).with_text(title).compact());
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| {
            match event {
                TextFieldEvent::Submit(_) => this.finish_rename(cx),
                TextFieldEvent::Cancel => this.renaming = None,
            }
            this.focus_active_pane(window, cx);
        });
        let handle = field.focus_handle(cx);
        let blur = cx.on_blur(&handle, window, |this, _, cx| this.finish_rename(cx));
        field.update(cx, |field, cx| field.select_all(cx));
        window.focus(&handle, cx);
        self.renaming = Some(Renaming { tab_id, field, _subscriptions: vec![events, blur] });
        cx.notify();
    }

    fn finish_rename(&mut self, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        let name = renaming.field.read(cx).text().trim().to_string();
        if let Some(index) = self.tab_index(renaming.tab_id)
            && name != self.tabs[index].title(cx).trim()
        {
            self.tabs[index].custom_title = (!name.is_empty()).then_some(name);
        }
        cx.notify();
    }

    fn duplicate_tab(&mut self, tab_id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tab_index(tab_id) else { return };
        let source = self.tabs[index].root.clone();
        let source_active = self.tabs[index].active.clone();
        let custom_title = self.tabs[index].custom_title.clone();
        let mut active = None;
        let root = self.duplicate_panes(&source, &source_active, &mut active, window, cx);
        let active = active.unwrap_or_else(|| root.leaves()[0].clone());
        let id = self.next_id();
        self.tabs.insert(index + 1, Tab { id, root, active, zoomed: false, custom_title });
        self.activate(index + 1, window, cx);
    }

    fn duplicate_panes(
        &mut self,
        node: &PaneNode<Pane>,
        source_active: &Pane,
        active: &mut Option<Pane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneNode<Pane> {
        match node {
            PaneNode::Leaf(source) => {
                let profile = source.read(cx).profile.clone();
                let pane = self.new_pane(profile, window, cx);
                if source == source_active {
                    *active = Some(pane.clone());
                }
                PaneNode::Leaf(pane)
            }
            PaneNode::Split { axis, ratio, first, second, .. } => PaneNode::Split {
                id: self.next_id(),
                axis: *axis,
                ratio: *ratio,
                first: Box::new(self.duplicate_panes(first, source_active, active, window, cx)),
                second: Box::new(self.duplicate_panes(second, source_active, active, window, cx)),
            },
        }
    }

    fn split_tab(&mut self, tab_id: usize, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tab_index(tab_id) {
            self.activate(index, window, cx);
            self.split(None, Some(axis), window, cx);
        }
    }

    fn render_tab_menu(
        &self,
        tab_id: usize,
        position: Point<Pixels>,
        seq: usize,
        closing: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        type Action = fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>);
        let keys = |id: &str| shortcuts::label_for(&self.config.shortcuts, id).unwrap_or_default();
        let item = |id: &'static str, label: &'static str, shortcut: String, action: Action, cx: &mut Context<Self>| {
            div()
                .id(id)
                .debug_selector(|| id.into())
                .flex()
                .items_center()
                .h(px(30.))
                .px_3()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x3a3a3a)))
                .child(div().flex_1().whitespace_nowrap().child(label))
                .child(div().pl_4().text_xs().text_color(rgb(UI_TEXT_DIM)).child(shortcut))
                .when(!closing, |d| d.on_click(cx.listener(move |this, _, window, cx| {
                    this.tab_menu = None;
                    action(this, tab_id, window, cx);
                    cx.notify();
                })))
        };
        let separator = || div().my_1().h(px(1.)).bg(rgb(UI_BORDER));

        let menu = div()
            .id("tab-menu")
            .when(!closing, |d| d.occlude())
            .min_w(px(230.))
            .p_1()
            .rounded(px(8.))
            .bg(rgb(UI_MENU_BG))
            .border_1()
            .border_color(rgb(UI_BORDER))
            .shadow_lg()
            .text_sm()
            .text_color(rgb(UI_TEXT))
            .when(!closing, |d| {
                d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tab_menu = None;
                    cx.notify();
                }))
            })
            .child(item("tab-menu-rename", "Renomear guia", keys("rename-tab"), |this, id, window, cx| this.start_rename(id, window, cx), cx))
            .child(item("tab-menu-duplicate", "Duplicar guia", keys("duplicate-tab"), |this, id, window, cx| this.duplicate_tab(id, window, cx), cx))
            .child(separator())
            .child(item("tab-menu-right", "Dividir à direita", keys("split-right"), |this, id, window, cx| this.split_tab(id, Axis::Horizontal, window, cx), cx))
            .child(item("tab-menu-down", "Dividir abaixo", keys("split-down"), |this, id, window, cx| this.split_tab(id, Axis::Vertical, window, cx), cx))
            .child(separator())
            .child(item("tab-menu-close", "Fechar guia", keys("close-tab"), |this, id, window, cx| {
                if let Some(index) = this.tab_index(id) {
                    this.close_tab(index, window, cx);
                }
            }, cx));
        deferred(anchored().position(position).snap_to_window_with_margin(px(8.)).child(popup_layer(seq, closing, menu)))
            .priority(1)
            .into_any_element()
    }

    fn move_tab(&mut self, tab_id: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.tabs.iter().position(|t| t.id == tab_id) else { return };
        let to = to.min(self.tabs.len() - 1);
        if from != to {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to, tab);
        }
        self.activate(to, window, cx);
    }

    fn toggle_menu(&mut self, cx: &mut Context<Self>) {
        let just_closed = self
            .menu_closed_at
            .take()
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(300));
        self.menu_open = !self.menu_open && !just_closed;
        self.tab_menu = None;
        cx.notify();
    }

    fn track_popup(&mut self, cx: &mut Context<Self>) {
        let current = if self.menu_open {
            Some(Popup::Profiles)
        } else {
            self.tab_menu.map(|(id, position)| Popup::Tab(id, position))
        };
        if current == self.popup {
            return;
        }
        if let Some(closed) = self.popup.take() {
            let seq = self.popup_seq;
            self.popup_exiting = Some((seq, closed));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(POPUP_EXIT).await;
                this.update(cx, |this, cx| {
                    if this.popup_exiting.is_some_and(|(s, _)| s == seq) {
                        this.popup_exiting = None;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
        if current.is_some() {
            self.popup_seq += 1;
            self.popup_exiting = None;
        }
        self.popup = current;
    }

    fn visible_popup(&self) -> Option<(usize, Popup, bool)> {
        self.popup
            .map(|popup| (self.popup_seq, popup, false))
            .or(self.popup_exiting.map(|(seq, popup)| (seq, popup, true)))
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
                        this.close_quick_connect(window, cx);
                        this.open_profile(profile, window, cx);
                    }
                }
                TextFieldEvent::Cancel => this.close_quick_connect(window, cx),
            }
            cx.notify();
        });
        window.focus(&field.focus_handle(cx), cx);
        self.begin_modal();
        self.quick_connect = Some((field, subscription));
        cx.notify();
    }

    fn close_quick_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((field, _)) = self.quick_connect.take() {
            self.exit_modal(ExitingModal::QuickConnect(field), window, cx);
        }
    }

    fn begin_modal(&mut self) {
        self.modal_seq += 1;
        self.exiting = None;
    }

    fn exit_modal(&mut self, modal: ExitingModal, window: &mut Window, cx: &mut Context<Self>) {
        let seq = self.modal_seq;
        self.exiting = Some((seq, modal));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MODAL_EXIT).await;
            this.update(cx, |this, cx| {
                if this.exiting.as_ref().is_some_and(|(s, _)| *s == seq) {
                    this.exiting = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        self.focus_active_pane(window, cx);
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((modal, _)) = self.settings.take() {
            modal.update(cx, |modal, _| modal.stop_recording());
            self.exit_modal(ExitingModal::Settings(modal), window, cx);
        }
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        if let Some((modal, _)) = &self.settings {
            window.focus(&modal.focus_handle(cx), cx);
            return;
        }
        if self.restore_settings(window, cx) {
            return;
        }
        let config = self.config.clone();
        let modal = cx.new(|cx| SettingsModal::new(&config, cx));
        let subscription = cx.subscribe_in(&modal, window, |this, _, event, window, cx| match event {
            SettingsEvent::Saved(config) => {
                this.apply_config((**config).clone(), cx);
                this.close_settings(window, cx);
            }
            SettingsEvent::Closed => this.close_settings(window, cx),
            SettingsEvent::OpenJson => this.open_settings_file(),
            SettingsEvent::Run(profile) => this.run_from_settings((**profile).clone(), window, cx),
        });
        self.show_settings(modal, subscription, window, cx);
    }

    fn show_settings(
        &mut self,
        modal: Entity<SettingsModal>,
        subscription: Subscription,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&modal.focus_handle(cx), cx);
        self.begin_modal();
        self.settings = Some((modal, subscription));
        cx.notify();
    }

    fn run_from_settings(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let Some((modal, subscription)) = self.settings.take() else { return };
        self.exit_modal(ExitingModal::Settings(modal.clone()), window, cx);
        self.open_profile(profile, window, cx);
        let pane = self.tabs[self.active].active.clone();
        self.parked_settings = Some(ParkedSettings { modal, subscription, pane });
    }

    fn resume_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parked) = &self.parked_settings else { return };
        if self.tabs.iter().any(|t| t.root.contains(&parked.pane)) {
            return;
        }
        self.restore_settings(window, cx);
    }

    fn restore_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ParkedSettings { modal, subscription, pane }) = self.parked_settings.take() else {
            return false;
        };
        let (name, success) = {
            let view = pane.read(cx);
            (view.profile.name.clone(), view.succeeded())
        };
        modal.update(cx, |modal, cx| modal.command_finished(&name, success, cx));
        self.show_settings(modal, subscription, window, cx);
        true
    }

    fn apply_config(&mut self, config: Config, cx: &mut Context<Self>) {
        self.terminal_bg = to_hsla(Palette::from_config(&config).background);
        for tab in &self.tabs {
            for pane in tab.root.leaves() {
                pane.update(cx, |view, cx| view.apply_config(&config, cx));
            }
        }
        shortcuts::apply(&config.shortcuts, cx);
        self.config = config;
        cx.notify();
    }

    fn open_settings_file(&mut self) {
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
    }

    fn on_key_down_capture(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" && (self.tab_menu.is_some() || self.menu_open) {
            self.tab_menu = None;
            self.menu_open = false;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn render_tab(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.tabs[index];
        let view = tab.active.read(cx);
        let title: SharedString = tab.title(cx).into();
        let tab_id = tab.id;
        let rename = self.renaming.as_ref().filter(|r| r.tab_id == tab_id).map(|r| r.field.clone());
        let badge = view.profile.icon();
        let color = badge_color(&view.profile.kind);
        let exited = view.has_exited();
        let panes = tab.root.len();
        let active = index == self.active;
        let terminal_bg = self.terminal_bg;
        let dragged = DraggedTab { tab_id: tab.id, title: title.clone(), badge, badge_color: color };

        div()
            .id(("tab", tab.id))
            .debug_selector(|| format!("tab-{index}"))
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
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| TabGhost(dragged.clone())))
            .drag_over::<DraggedTab>(|style, _, _, _| style.bg(gpui::hsla(0.55, 0.9, 0.6, 0.22)))
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                this.move_tab(dragged.tab_id, index, window, cx);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                this.activate(index, window, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Middle, cx.listener(move |this, _, window, cx| {
                this.close_tab(index, window, cx);
                cx.stop_propagation();
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.activate(index, window, cx);
                this.tab_menu = Some((tab_id, event.position));
                cx.stop_propagation();
            }))
            .child(div().flex_none().px_1().text_xs().text_color(color).child(badge))
            .child(match rename {
                Some(field) => div()
                    .flex_1()
                    .min_w_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(field),
                None => div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .when(exited, |d| d.italic())
                    .child(title),
            })
            .when(panes > 1, |d| {
                d.child(
                    div()
                        .flex_none()
                        .px_1()
                        .rounded(px(3.))
                        .text_xs()
                        .text_color(rgb(UI_TEXT_DIM))
                        .bg(rgb(0x333333))
                        .child(panes.to_string()),
                )
            })
            .child(
                div()
                    .id(("tab-close", tab.id))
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
                    .on_click(cx.listener(move |this, _, window, cx| this.close_tab(index, window, cx)))
                    .child("✕"),
            )
            .into_any_element()
    }

    fn render_profile_menu(&self, seq: usize, closing: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut menu = div()
            .id("profile-menu")
            .debug_selector(|| "profile-menu".into())
            .when(!closing, |d| d.occlude())
            .mt_1()
            .min_w(px(300.))
            .max_h(px(520.))
            .overflow_y_scroll()
            .p_1()
            .rounded(px(8.))
            .bg(rgb(UI_MENU_BG))
            .border_1()
            .border_color(rgb(UI_BORDER))
            .shadow_lg()
            .text_sm()
            .text_color(rgb(UI_TEXT))
            .when(!closing, |d| {
                d.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.menu_open = false;
                    this.menu_closed_at = Some(std::time::Instant::now());
                    cx.notify();
                }))
            });

        let keys = |id: &str| shortcuts::label_for(&self.config.shortcuts, id);
        for (i, profile) in self.config.profiles.iter().enumerate() {
            let shortcut = keys(&format!("profile-{}", i + 1));
            menu = menu.child(
                menu_item(("profile", i), profile.icon(), badge_color(&profile.kind), &profile.name, shortcut)
                    .when(!closing, |d| d.on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        let Some(profile) = this.profile_by_index(i) else { return };
                        if event.modifiers().alt {
                            this.split(Some(profile), None, window, cx);
                        } else {
                            this.open_profile(profile, window, cx);
                        }
                    }))),
            );
        }
        menu = menu
            .child(div().px_2().pt_1().text_xs().text_color(rgb(UI_TEXT_DIM)).child("Alt+clique abre em painel dividido"))
            .child(div().my_1().h(px(1.)).bg(rgb(UI_BORDER)))
            .child(
                menu_item("split-right", "◫", rgb(UI_TEXT_DIM).into(), "Dividir à direita", keys("split-right"))
                    .when(!closing, |d| d.on_click(cx.listener(|this, _, window, cx| this.split(None, Some(Axis::Horizontal), window, cx)))),
            )
            .child(
                menu_item("split-down", "⊟", rgb(UI_TEXT_DIM).into(), "Dividir abaixo", keys("split-down"))
                    .when(!closing, |d| d.on_click(cx.listener(|this, _, window, cx| this.split(None, Some(Axis::Vertical), window, cx)))),
            )
            .child(div().my_1().h(px(1.)).bg(rgb(UI_BORDER)))
            .child(
                menu_item("quick-ssh", "SSH", hsla(UI_ACCENT), "Conexão SSH rápida…", keys("quick-connect"))
                    .when(!closing, |d| d.on_click(cx.listener(|this, _, window, cx| this.open_quick_connect(window, cx)))),
            )
            .child(
                menu_item("settings", "⚙", hsla(UI_TEXT_DIM), "Configurações", keys("open-settings"))
                    .when(!closing, |d| d.on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))),
            );
        popup_layer(seq, closing, menu)
    }

    fn render_new_tab_group(&self, cx: &mut Context<Self>) -> AnyElement {
        let menu = match self.visible_popup() {
            Some((seq, Popup::Profiles, closing)) => Some(self.render_profile_menu(seq, closing, cx)),
            _ => None,
        };
        let part = |id: &'static str, width: f32| {
            div()
                .id(id)
                .debug_selector(|| id.into())
                .flex()
                .items_center()
                .justify_center()
                .w(px(width))
                .h_full()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(0x3a3a3a)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };

        div()
            .flex()
            .flex_none()
            .flex_col()
            .ml_1()
            .mb(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .rounded(px(6.))
                    .bg(rgb(0x2b2b2b))
                    .child(
                        part("new-tab", 34.)
                            .rounded_l(px(6.))
                            .child(plus_icon())
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                                let profile = this.config.default_profile().clone();
                                if event.modifiers().alt {
                                    this.split(Some(profile), None, window, cx);
                                } else {
                                    this.open_profile(profile, window, cx);
                                }
                            })),
                    )
                    .child(div().w(px(1.)).h(px(16.)).bg(rgb(0x4a4a4a)))
                    .child(
                        part("profiles", 28.)
                            .rounded_r(px(6.))
                            .when(self.menu_open, |d| d.bg(rgb(0x3a3a3a)))
                            .child(chevron_icon())
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_menu(cx))),
                    ),
            )
            .relative()
            .children(menu.map(|menu| {
                div()
                    .absolute()
                    .left_0()
                    .top(px(28.))
                    .child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(menu)).priority(1))
            }))
            .into_any_element()
    }

    fn render_titlebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let client_decorations = cfg!(windows) || matches!(window.window_decorations(), Decorations::Client { .. });
        let tabs: Vec<AnyElement> = (0..self.tabs.len()).map(|i| self.render_tab(i, cx)).collect();
        let last = self.tabs.len().saturating_sub(1);

        let drag_area = div()
            .id("drag-area")
            .flex_1()
            .h_full()
            .min_w(px(40.))
            .window_control_area(WindowControlArea::Drag)
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                this.move_tab(dragged.tab_id, last, window, cx);
            }))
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
            .child(self.render_new_tab_group(cx))
            .child(drag_area)
            .when(client_decorations, |d| d.child(window_controls(window, cx)))
            .into_any_element()
    }

    fn render_pane(&self, node: &PaneNode<Pane>, tab: &Tab, cx: &mut Context<Self>) -> AnyElement {
        match node {
            PaneNode::Leaf(pane) => {
                let multiple = tab.root.len() > 1 && !tab.zoomed;
                let active = *pane == tab.active;
                div()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .when(multiple, |d| {
                        d.border_1().border_color(if active { hsla(UI_ACCENT) } else { self.terminal_bg })
                    })
                    .child(pane.clone())
                    .into_any_element()
            }
            PaneNode::Split { id, axis, ratio, first, second } => {
                let (id, axis) = (*id, *axis);
                let horizontal = axis == Axis::Horizontal;
                let divider = div()
                    .id(("divider", id))
                    .debug_selector(|| "divider".into())
                    .flex_none()
                    .bg(rgb(UI_BG))
                    .hover(|s| s.bg(rgb(UI_ACCENT)))
                    .when(horizontal, |d| d.w(px(DIVIDER)).h_full().cursor(gpui::CursorStyle::ResizeLeftRight))
                    .when(!horizontal, |d| d.h(px(DIVIDER)).w_full().cursor(gpui::CursorStyle::ResizeUpDown))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_drag(DraggedDivider { split_id: id }, |_, _, _, cx| cx.new(|_| EmptyDrag));

                div()
                    .id(("split", id))
                    .flex()
                    .when(!horizontal, |d| d.flex_col())
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .on_drag_move(cx.listener(move |this, event: &DragMoveEvent<DraggedDivider>, _, cx| {
                        if event.drag(cx).split_id != id {
                            return;
                        }
                        let bounds = event.bounds;
                        let pos = event.event.position;
                        let ratio = if horizontal {
                            (pos.x - bounds.left()) / bounds.size.width
                        } else {
                            (pos.y - bounds.top()) / bounds.size.height
                        };
                        if let Some(tab) = this.tabs.get_mut(this.active)
                            && tab.root.set_ratio(id, ratio)
                        {
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .flex_basis(relative(*ratio))
                            .flex_shrink(1.)
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.render_pane(first, tab, cx)),
                    )
                    .child(divider)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .child(self.render_pane(second, tab, cx)),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_quick_connect(&self, field: &Entity<TextField>, seq: usize, closing: bool, cx: &mut Context<Self>) -> AnyElement {
        let backdrop = div().id("quick-connect-backdrop").when(!closing, |d| {
            d.on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.close_quick_connect(window, cx)))
        });
        let dialog = div().flex().size_full().items_start().justify_center().pt(px(90.)).child(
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
                .child(hint("Enter conecta usando o ssh do sistema (chaves, agente e ~/.ssh/config). Esc cancela.")),
        );
        modal_layer("quick-connect-layer", seq, closing, backdrop, dialog)
    }

    fn render_settings(&self, modal: &Entity<SettingsModal>, seq: usize, closing: bool) -> AnyElement {
        let dialog = div().flex().size_full().items_center().justify_center().child(modal.clone());
        modal_layer("settings-layer", seq, closing, div().id("settings-backdrop"), dialog)
    }
}

fn popup_layer(seq: usize, closing: bool, menu: gpui::Stateful<gpui::Div>) -> AnyElement {
    let spring = SpringAnimation::new(POPUP_SPRING)
        .to(if closing { 0.0 } else { 1.0 })
        .from(0.0)
        .with_epsilon(0.01);
    menu.relative()
        .with_spring(("popup", seq), spring, |menu, v: f32| {
            let v = v.clamp(0., 1.);
            menu.opacity(v).top(px(-POPUP_SLIDE * (1. - v)))
        })
        .into_any_element()
}

fn modal_layer(
    name: &'static str,
    seq: usize,
    closing: bool,
    backdrop: gpui::Stateful<gpui::Div>,
    dialog: gpui::Div,
) -> AnyElement {
    let spring = SpringAnimation::new(MODAL_SPRING)
        .to(if closing { 0.0 } else { 1.0 })
        .from(0.0)
        .with_epsilon(0.01);
    backdrop
        .absolute()
        .inset_0()
        .bg(gpui::hsla(0., 0., 0., 0.5))
        .when(!closing, |d| d.occlude())
        .with_spring((name, seq), spring, move |layer, v: f32| {
            let v = v.clamp(0., 1.);
            layer.opacity(v).child(dialog.relative().top(px(-12. * (1. - v))))
        })
        .into_any_element()
}

fn badge_color(kind: &ProfileKind) -> Hsla {
    match kind {
        ProfileKind::Local { .. } => hsla(0x9ad0ff),
        ProfileKind::Wsl { .. } => hsla(0xf5a623),
        ProfileKind::Ssh { .. } => hsla(0x6fdc8c),
    }
}

fn plus_icon() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds: Bounds<gpui::Pixels>, _, window, _| {
            let c = bounds.center();
            let (len, t) = (px(11.), px(1.));
            let (cx, cy) = ((c.x - t / 2.).round(), (c.y - t / 2.).round());
            let color = hsla(UI_TEXT);
            window.paint_quad(fill(Bounds::new(point(c.x - len / 2., cy), size(len, t)), color));
            window.paint_quad(fill(Bounds::new(point(cx, c.y - len / 2.), size(t, len)), color));
        },
    )
    .size(px(14.))
}

fn chevron_icon() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds: Bounds<gpui::Pixels>, _, window, _| {
            let c = bounds.center();
            let mut path = PathBuilder::stroke(px(1.25));
            path.move_to(point(c.x - px(4.), c.y - px(2.)));
            path.line_to(point(c.x, c.y + px(2.)));
            path.line_to(point(c.x + px(4.), c.y - px(2.)));
            if let Ok(path) = path.build() {
                window.paint_path(path, hsla(UI_TEXT));
            }
        },
    )
    .size(px(12.))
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
        .child(div().w(px(30.)).flex_none().text_xs().text_color(badge_color).child(badge.to_string()))
        .child(div().flex_1().whitespace_nowrap().child(label.to_string()))
        .when_some(shortcut, |d, s| d.child(div().pl_4().text_xs().text_color(rgb(UI_TEXT_DIM)).child(s)))
}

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
        self.track_popup(cx);
        if let Some(tab) = self.tabs.get(self.active) {
            let title = tab.title(cx);
            window.set_window_title(&format!("{title} — Holtz Terminal"));
        }
        let content = self.tabs.get(self.active).map(|tab| {
            if tab.zoomed {
                let leaf = PaneNode::Leaf(tab.active.clone());
                self.render_pane(&leaf, tab, cx)
            } else {
                self.render_pane(&tab.root, tab, cx)
            }
        });
        let switch = self.tab_switch;
        let content = div().relative().flex().size_full().children(content).with_animation(
            ("tab-switch", switch.seq),
            Animation::new(TAB_SWITCH).with_easing(gpui::ease_out_quint()),
            move |content, t| content.opacity(t).left(px(switch.from * TAB_SLIDE * (1. - t))),
        );
        let seq = self.modal_seq;
        let quick = match (&self.quick_connect, &self.exiting) {
            (Some((field, _)), _) => Some(self.render_quick_connect(field, seq, false, cx)),
            (None, Some((seq, ExitingModal::QuickConnect(field)))) => Some(self.render_quick_connect(field, *seq, true, cx)),
            _ => None,
        };
        let settings = match (&self.settings, &self.exiting) {
            (Some((modal, _)), _) => Some(self.render_settings(modal, seq, false)),
            (None, Some((seq, ExitingModal::Settings(modal)))) => Some(self.render_settings(modal, *seq, true)),
            _ => None,
        };
        let tab_menu = match self.visible_popup() {
            Some((seq, Popup::Tab(id, position), closing)) => Some(self.render_tab_menu(id, position, seq, closing, cx)),
            _ => None,
        };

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
            .on_action(cx.listener(|this, _: &DuplicateTab, window, cx| this.duplicate_tab(this.tabs[this.active].id, window, cx)))
            .on_action(cx.listener(|this, _: &RenameTab, window, cx| this.start_rename(this.tabs[this.active].id, window, cx)))
            .on_action(cx.listener(|this, action: &ActivateTab, window, cx| {
                let index = if action.0 == 9 { this.tabs.len().saturating_sub(1) } else { action.0 - 1 };
                this.activate(index, window, cx);
            }))
            .on_action(cx.listener(|this, action: &OpenProfile, window, cx| {
                if let Some(profile) = this.profile_by_index(action.0 - 1) {
                    this.open_profile(profile, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ClosePane, window, cx| this.close_active_pane(window, cx)))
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
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettingsFile, _, _| this.open_settings_file()))
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| this.split(None, Some(Axis::Horizontal), window, cx)))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| this.split(None, Some(Axis::Vertical), window, cx)))
            .on_action(cx.listener(|this, _: &SplitAuto, window, cx| this.split(None, None, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPaneLeft, window, cx| this.focus_direction(Direction::Left, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPaneRight, window, cx| this.focus_direction(Direction::Right, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPaneUp, window, cx| this.focus_direction(Direction::Up, window, cx)))
            .on_action(cx.listener(|this, _: &FocusPaneDown, window, cx| this.focus_direction(Direction::Down, window, cx)))
            .on_action(cx.listener(|this, _: &ResizePaneLeft, _, cx| this.resize_pane(Direction::Left, cx)))
            .on_action(cx.listener(|this, _: &ResizePaneRight, _, cx| this.resize_pane(Direction::Right, cx)))
            .on_action(cx.listener(|this, _: &ResizePaneUp, _, cx| this.resize_pane(Direction::Up, cx)))
            .on_action(cx.listener(|this, _: &ResizePaneDown, _, cx| this.resize_pane(Direction::Down, cx)))
            .on_action(cx.listener(|this, _: &TogglePaneZoom, window, cx| this.toggle_zoom(window, cx)))
            .child(self.render_titlebar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(self.terminal_bg)
                    .child(content),
            )
            .children(tab_menu)
            .children(quick)
            .children(settings)
            .children(resize_handles(window))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(|cx| shortcuts::apply(&Default::default(), cx));
        let profiles = ["a", "b", "c"]
            .map(|name| Profile {
                name: name.into(),
                cwd: None,
                env: HashMap::new(),
                kind: ProfileKind::Local { command: Some("cat".into()), args: vec![] },
                detected: false,
                remote_command: None,
            })
            .to_vec();
        let config = Config { profiles, ..Config::default() };
        let (ws, cx) = cx.add_window_view(|window, cx| Workspace::new(config, window, cx));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (ws, cx)
    }

    fn names(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        ws.read_with(cx, |ws, cx| ws.tabs.iter().map(|t| t.active.read(cx).profile.name.clone()).collect())
    }

    fn panes(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> usize {
        ws.read_with(cx, |ws, _| ws.tabs[ws.active].root.len())
    }

    fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
        let none = Modifiers::default();
        cx.simulate_mouse_down(from, MouseButton::Left, none);
        cx.simulate_mouse_move(from + point(px(6.), px(0.)), MouseButton::Left, none);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        cx.simulate_mouse_up(to, MouseButton::Left, none);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn split_focus_and_close(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("alt-+");
        assert_eq!(panes(&ws, cx), 2);
        let right = ws.read_with(cx, |ws, _| ws.tabs[0].active.clone());
        cx.simulate_keystrokes("alt-left");
        let left = ws.read_with(cx, |ws, _| ws.tabs[0].active.clone());
        assert!(left != right);
        let (l, r) = cx.read(|cx| (left.read(cx).pixel_size().unwrap(), right.read(cx).pixel_size().unwrap()));
        assert!((l.width - r.width).abs() < px(12.), "{l:?} {r:?}");

        cx.simulate_click(point(px(1000.), px(300.)), Modifiers::default());
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, _| ws.tabs[0].active == right));

        cx.simulate_keystrokes("alt-_");
        assert_eq!(panes(&ws, cx), 3);
        cx.simulate_keystrokes("ctrl-shift-w");
        assert_eq!(panes(&ws, cx), 2);
        cx.simulate_keystrokes("ctrl-shift-w");
        assert_eq!(panes(&ws, cx), 1);
    }

    #[gpui::test]
    fn zoom_and_split_again(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("alt-shift-d ctrl-shift-enter");
        assert!(ws.read_with(cx, |ws, _| ws.tabs[0].zoomed));
        cx.simulate_keystrokes("alt-shift-d");
        assert!(!ws.read_with(cx, |ws, _| ws.tabs[0].zoomed));
        assert_eq!(panes(&ws, cx), 3);
    }

    #[gpui::test]
    fn drag_divider(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("alt-+");
        let from = cx.debug_bounds("divider").unwrap().center();
        drag(cx, from, from - point(px(200.), px(0.)));
        let ratio = ws.read_with(cx, |ws, _| match &ws.tabs[0].root {
            PaneNode::Split { ratio, .. } => *ratio,
            _ => panic!(),
        });
        assert!(ratio < 0.45, "a divisória não se moveu: {ratio}");
    }

    #[gpui::test]
    fn drag_tabs_to_reorder(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-! ctrl-@ ctrl-#");
        ws.update_in(cx, |ws, window, cx| ws.close_tab(0, window, cx));
        cx.run_until_parked();
        assert_eq!(names(&ws, cx), ["a", "b", "c"]);
        let first = cx.debug_bounds("tab-0").unwrap().center();
        let last = cx.debug_bounds("tab-2").unwrap().center();
        drag(cx, first, last);
        assert_eq!(names(&ws, cx), ["b", "c", "a"]);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 2, "a aba arrastada fica ativa");
        drag(cx, last, first);
        assert_eq!(names(&ws, cx), ["a", "b", "c"]);
    }

    fn tab_menu(cx: &mut VisualTestContext, tab: &'static str, item: &'static str) {
        let at = cx.debug_bounds(tab).unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        let item = cx.debug_bounds(item).unwrap().center();
        cx.simulate_click(item, Modifiers::default());
        cx.run_until_parked();
    }

    fn titles(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
        ws.read_with(cx, |ws, cx| ws.tabs.iter().map(|t| t.title(cx)).collect())
    }

    #[gpui::test]
    fn rename_tab(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-@");
        tab_menu(cx, "tab-0", "tab-menu-rename");
        cx.simulate_input("Produção");
        cx.simulate_keystrokes("enter");
        assert_eq!(titles(&ws, cx), ["Produção", "b"]);
        tab_menu(cx, "tab-0", "tab-menu-rename");
        cx.simulate_input("x");
        cx.simulate_keystrokes("escape");
        assert_eq!(titles(&ws, cx), ["Produção", "b"]);
        tab_menu(cx, "tab-0", "tab-menu-rename");
        cx.simulate_input("api");
        let other = cx.debug_bounds("tab-1").unwrap().center();
        cx.simulate_click(other, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(titles(&ws, cx), ["api", "b"]);
        assert!(ws.read_with(cx, |ws, _| ws.renaming.is_none()));
        tab_menu(cx, "tab-1", "tab-menu-rename");
        cx.simulate_input("db");
        cx.simulate_click(point(px(300.), px(300.)), Modifiers::default());
        cx.run_until_parked();
        assert_eq!(titles(&ws, cx), ["api", "db"]);
        tab_menu(cx, "tab-0", "tab-menu-rename");
        cx.simulate_keystrokes("backspace enter");
        assert_eq!(titles(&ws, cx), ["a", "db"]);
        tab_menu(cx, "tab-0", "tab-menu-rename");
        cx.simulate_keystrokes("enter");
        assert!(ws.read_with(cx, |ws, _| ws.tabs[0].custom_title.is_none()));
        cx.simulate_keystrokes("alt-shift-d");
        assert_eq!(panes(&ws, cx), 2);
    }

    #[gpui::test]
    fn tab_menu_duplicate_split_close(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-@");
        tab_menu(cx, "tab-0", "tab-menu-right");
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 0);
        assert_eq!(panes(&ws, cx), 2);
        tab_menu(cx, "tab-0", "tab-menu-down");
        assert_eq!(panes(&ws, cx), 3);
        tab_menu(cx, "tab-0", "tab-menu-duplicate");
        assert_eq!(names(&ws, cx), ["a", "a", "b"]);
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 1);
        assert_eq!(panes(&ws, cx), 3);
        ws.read_with(cx, |ws, _| {
            let copy = ws.tabs[1].root.leaves();
            assert!(ws.tabs[0].root.leaves().iter().all(|p| !copy.contains(p)));
        });
        tab_menu(cx, "tab-0", "tab-menu-close");
        assert_eq!(names(&ws, cx), ["a", "b"]);
    }

    fn settle(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(Duration::from_millis(400));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn popup_exit_animation(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-shift-space");
        settle(cx);
        let item = cx.debug_bounds("profile-menu").unwrap().origin + point(px(60.), px(20.));
        cx.simulate_click(item, Modifiers::default());
        assert_eq!(names(&ws, cx).len(), 2);
        assert!(ws.read_with(cx, |ws, _| ws.popup.is_none() && ws.popup_exiting.is_some()));
        cx.simulate_click(item, Modifiers::default());
        assert_eq!(names(&ws, cx).len(), 2);
        settle(cx);
        assert!(ws.read_with(cx, |ws, _| ws.popup_exiting.is_none()));
        assert!(cx.debug_bounds("profile-menu").is_none());

        cx.simulate_keystrokes("ctrl-shift-space escape ctrl-shift-space");
        settle(cx);
        assert!(ws.read_with(cx, |ws, _| ws.popup == Some(Popup::Profiles)));

        let tab = cx.debug_bounds("tab-0").unwrap().center();
        cx.simulate_mouse_down(tab, MouseButton::Right, Modifiers::default());
        assert!(ws.read_with(cx, |ws, _| matches!(ws.popup, Some(Popup::Tab(..)))));
        assert!(ws.read_with(cx, |ws, _| ws.popup_exiting.is_none()));
    }

    #[gpui::test]
    fn escape_closes_tab_menu(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        let at = cx.debug_bounds("tab-0").unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        assert!(ws.read_with(cx, |ws, _| ws.tab_menu.is_some()));
        cx.simulate_keystrokes("escape");
        assert!(ws.read_with(cx, |ws, _| ws.tab_menu.is_none()));
    }

    #[gpui::test]
    fn new_tab_group_buttons(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        let plus = cx.debug_bounds("new-tab").unwrap();
        let chevron = cx.debug_bounds("profiles").unwrap();
        assert_eq!(plus.top(), chevron.top());
        assert_eq!(plus.size.height, chevron.size.height);

        cx.simulate_click(plus.center(), Modifiers::default());
        assert_eq!(names(&ws, cx).len(), 2);
        let chevron = cx.debug_bounds("profiles").unwrap().center();
        cx.simulate_click(chevron, Modifiers::default());
        assert!(ws.read_with(cx, |ws, _| ws.menu_open));
        let start = cx.debug_bounds("profile-menu").unwrap();
        settle(cx);
        let menu = cx.debug_bounds("profile-menu").unwrap();
        assert!(menu.top() > start.top());
        assert_eq!(menu.size, start.size);
        let group = cx.debug_bounds("new-tab").unwrap();
        assert!(menu.top() >= group.bottom(), "o menu cobre os botões: {menu:?} {group:?}");
        assert!(menu.top() < group.bottom() + px(12.));
        assert_eq!(menu.left(), group.left());
        cx.simulate_click(chevron, Modifiers::default());
        assert!(!ws.read_with(cx, |ws, _| ws.menu_open));
    }

    #[gpui::test]
    fn settings_modal_opens_and_isolates_shortcuts(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-,");
        assert!(ws.read_with(cx, |ws, _| ws.settings.is_some()));
        cx.simulate_keystrokes("ctrl-shift-t alt-shift-d ctrl-shift-w ctrl-!");
        assert_eq!(names(&ws, cx).len(), 1);
        assert_eq!(panes(&ws, cx), 1);
        cx.simulate_keystrokes("escape");
        assert!(ws.read_with(cx, |ws, _| ws.settings.is_none()));
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(names(&ws, cx).len(), 2);
    }

    #[gpui::test]
    fn custom_shortcuts(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-,");
        let modal = ws.read_with(cx, |ws, _| ws.settings.as_ref().unwrap().0.clone());
        modal.update_in(cx, |m, window, cx| m.start_recording("new-tab", window, cx));
        cx.simulate_keystrokes("a ctrl-n");
        let shortcuts = modal.read_with(cx, |m, _| m.shortcuts().clone());
        assert_eq!(shortcuts["new-tab"].last().unwrap(), "ctrl-n");
        cx.simulate_keystrokes("escape");
        assert!(ws.read_with(cx, |ws, _| ws.settings.is_none()));

        let mut config = ws.read_with(cx, |ws, _| ws.config.clone());
        config.shortcuts = shortcuts;
        shortcuts::unassign(&mut config.shortcuts, "new-tab", "ctrl-shift-t");
        ws.update(cx, |ws, cx| ws.apply_config(config, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-n");
        assert_eq!(names(&ws, cx).len(), 2);
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(names(&ws, cx).len(), 2, "o atalho removido não age mais");
        cx.simulate_keystrokes("ctrl-alt-1");
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 0);
        cx.simulate_keystrokes("ctrl-alt-9");
        assert_eq!(ws.read_with(cx, |ws, _| ws.active), 1);
    }

    #[gpui::test]
    fn closing_settings_stops_recording(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-,");
        let modal = ws.read_with(cx, |ws, _| ws.settings.as_ref().unwrap().0.clone());
        modal.update_in(cx, |m, window, cx| m.start_recording("new-tab", window, cx));
        cx.simulate_keystrokes("escape");
        assert!(ws.read_with(cx, |ws, _| ws.settings.is_some()));
        modal.update_in(cx, |m, window, cx| m.start_recording("new-tab", window, cx));
        ws.update_in(cx, |ws, window, cx| ws.close_settings(window, cx));
        cx.simulate_keystrokes("ctrl-shift-t");
        assert_eq!(names(&ws, cx).len(), 2);
    }

    #[gpui::test]
    fn settings_come_back_after_key_command(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        let command = ws.read_with(cx, |ws, _| ws.config.profiles[1].clone());
        let modal = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
            ws.read_with(cx, |ws, _| ws.settings.as_ref().map(|(m, _)| m.clone()))
        };
        cx.simulate_keystrokes("ctrl-,");
        let first = modal(&ws, cx).unwrap();
        first.update(cx, |_, cx| cx.emit(SettingsEvent::Run(Box::new(command.clone()))));
        cx.run_until_parked();
        assert!(modal(&ws, cx).is_none());
        assert_eq!(names(&ws, cx), ["a", "b"]);
        cx.simulate_keystrokes("ctrl-shift-w");
        assert_eq!(names(&ws, cx), ["a"]);
        assert_eq!(modal(&ws, cx).as_ref(), Some(&first));

        first.update(cx, |_, cx| cx.emit(SettingsEvent::Run(Box::new(command))));
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-,");
        assert_eq!(modal(&ws, cx).as_ref(), Some(&first));
        cx.simulate_keystrokes("escape ctrl-shift-w");
        assert!(modal(&ws, cx).is_none());
    }

    #[gpui::test]
    fn generate_key_end_to_end(cx: &mut TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(".ssh");
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-,");
        let modal = ws.read_with(cx, |ws, _| ws.settings.as_ref().unwrap().0.clone());
        modal.update(cx, |m, cx| m.use_keys_dir(dir.clone(), cx));
        cx.run_until_parked();
        assert_eq!(names(&ws, cx).len(), 2);
        for step in 1..=500 {
            std::thread::sleep(Duration::from_millis(20));
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
            if ws.read_with(cx, |ws, _| ws.settings.is_some()) {
                break;
            }
            if step % 10 == 0 {
                cx.simulate_keystrokes("enter");
            }
        }
        assert_eq!(names(&ws, cx).len(), 1);
        let (keys, notice) = modal.read_with(cx, |m, _| m.status());
        assert_eq!(keys, ["id_ed25519"]);
        assert_eq!(notice.as_deref(), Some("Gerar chave: id_ed25519: concluído."));
        assert!(dir.join("id_ed25519").exists());
    }

    #[gpui::test]
    fn modal_exit_animation(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        for shortcut in ["ctrl-,", "ctrl-shift-o"] {
            cx.simulate_keystrokes(shortcut);
            cx.simulate_keystrokes("escape");
            assert!(ws.read_with(cx, |ws, _| ws.exiting.is_some()));
            assert!(ws.update_in(cx, |ws, window, cx| ws.tabs[0].active.focus_handle(cx).is_focused(window)));
            cx.executor().advance_clock(MODAL_EXIT);
            cx.run_until_parked();
            assert!(ws.read_with(cx, |ws, _| ws.exiting.is_none()));
        }
        cx.simulate_keystrokes("ctrl-, escape ctrl-,");
        cx.executor().advance_clock(MODAL_EXIT);
        cx.run_until_parked();
        assert!(ws.read_with(cx, |ws, _| ws.settings.is_some()));
    }

    #[gpui::test]
    fn tab_switch_animation(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("ctrl-@");
        let size = |cx: &mut VisualTestContext| ws.read_with(cx, |ws, cx| ws.tabs[0].active.read(cx).pixel_size());
        let before = size(cx);
        cx.simulate_keystrokes("ctrl-tab");
        let first = ws.read_with(cx, |ws, _| ws.tab_switch);
        assert_eq!(first.from, -1., "da 2ª para a 1ª entra pela esquerda");
        assert_eq!(size(cx), before, "a animação não redimensiona o terminal");
        cx.simulate_keystrokes("ctrl-tab");
        let second = ws.read_with(cx, |ws, _| ws.tab_switch);
        assert_eq!(second.from, 1.);
        assert!(second.seq > first.seq);
        let at = cx.debug_bounds("tab-1").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        assert_eq!(ws.read_with(cx, |ws, _| ws.tab_switch.seq), second.seq);
    }

    #[gpui::test]
    fn apply_config_keeps_tabs(cx: &mut TestAppContext) {
        let (ws, cx) = open(cx);
        cx.simulate_keystrokes("alt-shift-d");
        ws.update(cx, |ws, cx| {
            let mut config = ws.config.clone();
            config.font_size = 20.;
            config.theme = crate::config::color_schemes()[1].1.clone();
            ws.apply_config(config, cx);
        });
        cx.run_until_parked();
        assert_eq!(panes(&ws, cx), 2);
        let expected = ws.read_with(cx, |ws, _| to_hsla(Palette::from_config(&ws.config).background));
        assert_eq!(ws.read_with(cx, |ws, _| ws.terminal_bg), expected);
    }
}
