use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Keystroke,
    MouseButton, Subscription, Window, div, prelude::*, px, relative, rgb,
};

use crate::config::{Config, Profile, ProfileKind, Theme, color_schemes, config_path, parse_hex};
use crate::shortcuts::{self, Overrides};
use crate::ssh_keys::{self, KeyType, SshKey};
use crate::text_field::{TextField, TextFieldEvent};
use crate::ui::*;

pub enum SettingsEvent {
    Saved(Box<Config>),
    Closed,
    OpenJson,
    Run(Box<Profile>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Appearance,
    Profiles,
    Keys,
    Shortcuts,
    General,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyView {
    New,
    Selected(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KindTag {
    Local,
    Wsl,
    Ssh,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selected {
    User(usize),
    Detected(usize),
}

#[derive(Clone, Default)]
struct ProfileDraft {
    name: String,
    kind: Option<KindTag>,
    command: String,
    args: String,
    distro: String,
    wsl_user: String,
    host: String,
    ssh_user: String,
    port: String,
    identity: String,
    extra_args: String,
    cwd: String,
    env: HashMap<String, String>,
}

impl ProfileDraft {
    fn from_profile(p: &Profile) -> Self {
        let mut d = ProfileDraft {
            name: p.name.clone(),
            cwd: p.cwd.as_ref().map(|c| c.display().to_string()).unwrap_or_default(),
            env: p.env.clone(),
            ..Default::default()
        };
        match &p.kind {
            ProfileKind::Local { command, args } => {
                d.kind = Some(KindTag::Local);
                d.command = command.clone().unwrap_or_default();
                d.args = join_args(args);
            }
            ProfileKind::Wsl { distro, user } => {
                d.kind = Some(KindTag::Wsl);
                d.distro = distro.clone().unwrap_or_default();
                d.wsl_user = user.clone().unwrap_or_default();
            }
            ProfileKind::Ssh { host, user, port, identity_file, extra_args } => {
                d.kind = Some(KindTag::Ssh);
                d.host = host.clone();
                d.ssh_user = user.clone().unwrap_or_default();
                d.port = port.map(|p| p.to_string()).unwrap_or_default();
                d.identity = identity_file.clone().unwrap_or_default();
                d.extra_args = join_args(extra_args);
            }
        }
        d
    }

    fn to_profile(&self) -> Result<Profile, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Todo perfil precisa de um nome.".into());
        }
        let opt = |s: &str| {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        };
        let kind = match self.kind.unwrap_or(KindTag::Local) {
            KindTag::Local => ProfileKind::Local {
                command: opt(&self.command),
                args: split_args(&self.args),
            },
            KindTag::Wsl => ProfileKind::Wsl {
                distro: opt(&self.distro),
                user: opt(&self.wsl_user),
            },
            KindTag::Ssh => {
                let host = opt(&self.host).ok_or_else(|| format!("O perfil \"{name}\" precisa de um host."))?;
                let port = match opt(&self.port) {
                    None => None,
                    Some(p) => Some(
                        p.parse::<u16>()
                            .ok()
                            .filter(|p| *p > 0)
                            .ok_or_else(|| format!("Porta inválida no perfil \"{name}\": {p}"))?,
                    ),
                };
                ProfileKind::Ssh {
                    host,
                    user: opt(&self.ssh_user),
                    port,
                    identity_file: opt(&self.identity),
                    extra_args: split_args(&self.extra_args),
                }
            }
        };
        Ok(Profile {
            name: name.to_string(),
            cwd: opt(&self.cwd).map(PathBuf::from),
            env: self.env.clone(),
            kind,
            detected: false,
            remote_command: None,
        })
    }
}

pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                started = true;
            }
            None if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(current);
    }
    out
}

pub fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() || a.contains(char::is_whitespace) {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

struct ProfileFields {
    name: Entity<TextField>,
    command: Entity<TextField>,
    args: Entity<TextField>,
    cwd: Entity<TextField>,
    distro: Entity<TextField>,
    wsl_user: Entity<TextField>,
    host: Entity<TextField>,
    ssh_user: Entity<TextField>,
    port: Entity<TextField>,
    identity: Entity<TextField>,
    extra_args: Entity<TextField>,
}

pub struct SettingsModal {
    section: Section,
    font_family: Entity<TextField>,
    font_size: Entity<TextField>,
    line_height: Entity<TextField>,
    scrollback: Entity<TextField>,
    theme: Theme,
    detect_wsl: bool,
    detect_ssh_config: bool,
    default_profile: Option<String>,
    profiles: Vec<ProfileDraft>,
    detected: Vec<Profile>,
    selected: Selected,
    fields: ProfileFields,
    keys_dir: PathBuf,
    keys: Vec<SshKey>,
    key_view: KeyView,
    key_type: KeyType,
    key_name: Entity<TextField>,
    key_comment: Entity<TextField>,
    key_target: Entity<TextField>,
    confirm_delete: bool,
    shortcuts: Overrides,
    recording: Option<(String, Subscription)>,
    notice: Option<String>,
    error: Option<String>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SettingsEvent> for SettingsModal {}

impl Focusable for SettingsModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SettingsModal {
    pub fn new(config: &Config, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let mut field = |placeholder: &str, text: String, cx: &mut Context<Self>| {
            let entity = cx.new(|cx| TextField::new(placeholder.to_string(), cx).with_text(text));
            subscriptions.push(cx.subscribe(&entity, |this: &mut Self, _, event, cx| match event {
                TextFieldEvent::Submit(_) => this.save(cx),
                TextFieldEvent::Cancel => cx.emit(SettingsEvent::Closed),
            }));
            entity
        };

        let font_family = field("Cascadia Mono", config.font_family.clone(), cx);
        let font_size = field("14", fmt_num(config.font_size), cx);
        let line_height = field("1.25", fmt_num(config.line_height), cx);
        let scrollback = field("10000", config.scrollback.to_string(), cx);
        let fields = ProfileFields {
            name: field("Nome do perfil", String::new(), cx),
            command: field("padrão do sistema", String::new(), cx),
            args: field("ex.: -NoLogo", String::new(), cx),
            cwd: field("pasta pessoal", String::new(), cx),
            distro: field("distro padrão", String::new(), cx),
            wsl_user: field("usuário padrão", String::new(), cx),
            host: field("servidor.exemplo.com", String::new(), cx),
            ssh_user: field("do ~/.ssh/config", String::new(), cx),
            port: field("22", String::new(), cx),
            identity: field("~/.ssh/id_ed25519", String::new(), cx),
            extra_args: field("ex.: -o ServerAliveInterval=30", String::new(), cx),
        };

        let key_name = cx.new(|cx| TextField::new("id_ed25519", cx));
        let key_comment = cx.new(|cx| TextField::new("ex.: notebook de casa", cx));
        let key_target = cx.new(|cx| TextField::new("usuario@host:porta", cx));
        for (entity, submit) in [
            (&key_name, Self::generate_key as fn(&mut Self, &mut Context<Self>)),
            (&key_comment, Self::generate_key),
            (&key_target, Self::install_key),
        ] {
            subscriptions.push(cx.subscribe(entity, move |this: &mut Self, _, event, cx| match event {
                TextFieldEvent::Submit(_) => submit(this, cx),
                TextFieldEvent::Cancel => cx.emit(SettingsEvent::Closed),
            }));
        }

        let profiles: Vec<ProfileDraft> = config
            .profiles
            .iter()
            .filter(|p| !p.detected)
            .map(ProfileDraft::from_profile)
            .collect();
        let detected = config.profiles.iter().filter(|p| p.detected).cloned().collect();

        let mut this = SettingsModal {
            section: Section::Appearance,
            font_family,
            font_size,
            line_height,
            scrollback,
            theme: config.theme.clone(),
            detect_wsl: config.detect_wsl,
            detect_ssh_config: config.detect_ssh_config,
            default_profile: config.default_profile.clone(),
            profiles,
            detected,
            selected: Selected::User(0),
            fields,
            keys_dir: ssh_keys::default_dir(),
            keys: vec![],
            key_view: KeyView::New,
            key_type: KeyType::Ed25519,
            key_name,
            key_comment,
            key_target,
            confirm_delete: false,
            shortcuts: config.shortcuts.clone(),
            recording: None,
            notice: None,
            error: None,
            focus_handle: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.load_selected(cx);
        this.refresh_keys(cx);
        this
    }

    fn read(field: &Entity<TextField>, cx: &App) -> String {
        field.read(cx).text().to_string()
    }

    fn write(field: &Entity<TextField>, text: &str, cx: &mut Context<Self>) {
        let text = text.to_string();
        field.update(cx, |f, cx| f.set_text(text, cx));
    }

    fn commit_selected(&mut self, cx: &mut Context<Self>) {
        let Selected::User(i) = self.selected else { return };
        let f = &self.fields;
        let new_name = Self::read(&f.name, cx);
        let Some(draft) = self.profiles.get_mut(i) else { return };
        if self.default_profile.as_deref() == Some(draft.name.as_str()) && draft.name != new_name {
            self.default_profile = Some(new_name.trim().to_string());
        }
        draft.name = new_name;
        draft.command = Self::read(&f.command, cx);
        draft.args = Self::read(&f.args, cx);
        draft.cwd = Self::read(&f.cwd, cx);
        draft.distro = Self::read(&f.distro, cx);
        draft.wsl_user = Self::read(&f.wsl_user, cx);
        draft.host = Self::read(&f.host, cx);
        draft.ssh_user = Self::read(&f.ssh_user, cx);
        draft.port = Self::read(&f.port, cx);
        draft.identity = Self::read(&f.identity, cx);
        draft.extra_args = Self::read(&f.extra_args, cx);
    }

    fn load_selected(&mut self, cx: &mut Context<Self>) {
        let Selected::User(i) = self.selected else { return };
        let Some(d) = self.profiles.get(i).cloned() else { return };
        let f = &self.fields;
        let pairs = [
            (&f.name, &d.name),
            (&f.command, &d.command),
            (&f.args, &d.args),
            (&f.cwd, &d.cwd),
            (&f.distro, &d.distro),
            (&f.wsl_user, &d.wsl_user),
            (&f.host, &d.host),
            (&f.ssh_user, &d.ssh_user),
            (&f.port, &d.port),
            (&f.identity, &d.identity),
            (&f.extra_args, &d.extra_args),
        ];
        let pairs: Vec<_> = pairs.into_iter().map(|(e, t)| (e.clone(), t.clone())).collect();
        for (entity, text) in pairs {
            Self::write(&entity, &text, cx);
        }
    }

    fn select(&mut self, selected: Selected, cx: &mut Context<Self>) {
        self.commit_selected(cx);
        self.selected = selected;
        self.load_selected(cx);
        cx.notify();
    }

    fn current_draft(&self, cx: &App) -> Option<ProfileDraft> {
        let Selected::User(i) = self.selected else { return None };
        let mut d = self.profiles.get(i)?.clone();
        let f = &self.fields;
        d.name = Self::read(&f.name, cx);
        d.command = Self::read(&f.command, cx);
        d.args = Self::read(&f.args, cx);
        d.cwd = Self::read(&f.cwd, cx);
        d.distro = Self::read(&f.distro, cx);
        d.wsl_user = Self::read(&f.wsl_user, cx);
        d.host = Self::read(&f.host, cx);
        d.ssh_user = Self::read(&f.ssh_user, cx);
        d.port = Self::read(&f.port, cx);
        d.identity = Self::read(&f.identity, cx);
        d.extra_args = Self::read(&f.extra_args, cx);
        Some(d)
    }

    #[cfg(test)]
    pub fn use_keys_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        self.keys_dir = dir;
        self.refresh_keys(cx);
        self.generate_key(cx);
    }

    #[cfg(test)]
    pub fn status(&self) -> (Vec<String>, Option<String>) {
        (self.keys.iter().map(|k| k.name.clone()).collect(), self.notice.clone())
    }

    fn add_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_selected(cx);
        let mut n = self.profiles.len() + 1;
        let mut name = format!("Novo perfil {n}");
        while self.profiles.iter().any(|p| p.name == name) {
            n += 1;
            name = format!("Novo perfil {n}");
        }
        self.profiles.push(ProfileDraft {
            name,
            kind: Some(KindTag::Ssh),
            ..Default::default()
        });
        self.selected = Selected::User(self.profiles.len() - 1);
        self.load_selected(cx);
        window.focus(&self.fields.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let Selected::User(i) = self.selected else { return };
        if self.profiles.len() <= 1 {
            return;
        }
        let removed = self.profiles.remove(i);
        if self.default_profile.as_deref() == Some(removed.name.as_str()) {
            self.default_profile = None;
        }
        self.selected = Selected::User(i.saturating_sub(1));
        self.load_selected(cx);
        cx.notify();
    }

    fn copy_detected(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(profile) = self.detected.get(index) else { return };
        let draft = ProfileDraft::from_profile(profile);
        self.commit_selected(cx);
        self.profiles.push(draft);
        self.selected = Selected::User(self.profiles.len() - 1);
        self.load_selected(cx);
        cx.notify();
    }

    fn set_kind(&mut self, kind: KindTag, cx: &mut Context<Self>) {
        if let Selected::User(i) = self.selected
            && let Some(d) = self.profiles.get_mut(i)
        {
            d.kind = Some(kind);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn shortcuts(&self) -> &Overrides {
        &self.shortcuts
    }

    pub fn start_recording(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        let this = cx.weak_entity();
        let capture = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            let keystroke = event.keystroke.clone();
            this.update(cx, |this, cx| this.on_recorded(&keystroke, cx)).ok();
        });
        self.notice = None;
        self.recording = Some((id.to_string(), capture));
        cx.notify();
    }

    pub fn stop_recording(&mut self) {
        self.recording = None;
    }

    fn on_recorded(&mut self, ks: &Keystroke, cx: &mut Context<Self>) {
        if ks.is_modifier_key() {
            return;
        }
        let Some((id, _)) = &self.recording else { return };
        let id = id.clone();
        if ks.key == "escape" && ks.modifiers.number_of_modifiers() == 0 {
            self.stop_recording();
        } else if let Err(msg) = shortcuts::validate(ks) {
            self.notice = Some(msg);
        } else {
            let key = shortcuts::key_string(ks);
            self.notice = shortcuts::assign(&mut self.shortcuts, &id, &key)
                .map(|previous| format!("{} era de \"{previous}\" e foi movido.", shortcuts::pretty(&key)));
            self.stop_recording();
        }
        cx.notify();
    }

    fn reset_shortcut(&mut self, id: &str, cx: &mut Context<Self>) {
        self.stop_recording();
        let moved = shortcuts::reset(&mut self.shortcuts, id);
        self.notice = (!moved.is_empty()).then(|| format!("Teclas retomadas de: {}.", moved.join(", ")));
        cx.notify();
    }

    fn render_shortcuts(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().gap_1();
        let mut group = "";
        for (row, command) in shortcuts::commands().into_iter().enumerate() {
            if command.group != group {
                group = command.group;
                list = list.child(
                    div().mt_3().mb_1().text_xs().text_color(rgb(UI_TEXT_DIM)).child(group.to_uppercase()),
                );
            }
            let recording = self.recording.as_ref().is_some_and(|(id, _)| *id == command.id);
            let keys = command.keys(&self.shortcuts);
            let mut line = div()
                .flex()
                .items_center()
                .gap_2()
                .min_h(px(34.))
                .px_2()
                .rounded(px(6.))
                .hover(|s| s.bg(rgb(UI_HOVER)))
                .child(div().flex_1().min_w_0().text_sm().child(command.label.clone()));
            if command.is_customized(&self.shortcuts) {
                let id = command.id.clone();
                line = line.child(
                    div()
                        .id(("shortcut-reset", row))
                        .flex_none()
                        .px_1()
                        .text_xs()
                        .text_color(rgb(UI_ACCENT))
                        .cursor_pointer()
                        .child("Restaurar")
                        .on_click(cx.listener(move |this, _, _, cx| this.reset_shortcut(&id, cx))),
                );
            }
            if keys.is_empty() && !recording {
                line = line.child(hint("sem atalho"));
            }
            for (i, key) in keys.into_iter().enumerate() {
                let id = command.id.clone();
                line = line.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .h(px(24.))
                        .pl_2()
                        .pr_1()
                        .rounded(px(5.))
                        .bg(rgb(0x1b1b1b))
                        .border_1()
                        .border_color(rgb(UI_BORDER))
                        .text_xs()
                        .child(shortcuts::pretty(&key))
                        .child(
                            div()
                                .id(gpui::ElementId::Name(format!("shortcut-remove-{row}-{i}").into()))
                                .px_1()
                                .text_color(rgb(UI_TEXT_DIM))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(UI_DANGER)))
                                .child("✕")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.stop_recording();
                                    this.notice = None;
                                    shortcuts::unassign(&mut this.shortcuts, &id, &key);
                                    cx.notify();
                                })),
                        ),
                );
            }
            let id = command.id.clone();
            line = line.child(
                div()
                    .id(("shortcut-add", row))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .h(px(24.))
                    .px_2()
                    .rounded(px(5.))
                    .border_1()
                    .text_xs()
                    .cursor_pointer()
                    .when(recording, |d| {
                        d.border_color(rgb(UI_ACCENT)).text_color(rgb(UI_ACCENT)).child("Pressione as teclas…")
                    })
                    .when(!recording, |d| {
                        d.border_color(rgb(UI_BORDER)).text_color(rgb(UI_TEXT_DIM)).hover(|s| s.text_color(rgb(UI_TEXT))).child("+")
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if recording {
                            this.stop_recording();
                            cx.notify();
                        } else {
                            this.start_recording(&id, window, cx);
                        }
                    })),
            );
            list = list.child(line);
        }

        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(hint("Clique em + e pressione a combinação; Esc cancela. Uma tecla já usada muda para o novo comando.").flex_1())
                    .when(!self.shortcuts.is_empty(), |d| {
                        d.child(button("shortcuts-reset-all", "Restaurar todos", false).on_click(cx.listener(|this, _, _, cx| {
                            this.stop_recording();
                            this.notice = None;
                            this.shortcuts.clear();
                            cx.notify();
                        })))
                    }),
            )
            .child(list)
            .into_any_element()
    }

    fn refresh_keys(&mut self, cx: &mut Context<Self>) {
        let previous: Vec<String> = self.keys.iter().map(|k| k.name.clone()).collect();
        let selected = match self.key_view {
            KeyView::Selected(i) => previous.get(i).cloned(),
            KeyView::New => None,
        };
        self.keys = ssh_keys::list(&self.keys_dir);
        let created = self.keys.iter().position(|k| !previous.contains(&k.name));
        let kept = self.keys.iter().position(|k| Some(&k.name) == selected.as_ref());
        self.key_view = match kept.or(created) {
            Some(i) => KeyView::Selected(i),
            None => KeyView::New,
        };
        if kept.is_none() && created.is_some() {
            Self::write(&self.key_name, "", cx);
            Self::write(&self.key_comment, "", cx);
        }
        self.confirm_delete = false;
        cx.notify();
    }

    pub fn command_finished(&mut self, name: &str, success: bool, cx: &mut Context<Self>) {
        self.refresh_keys(cx);
        self.error = None;
        self.notice = success.then(|| format!("{name}: concluído."));
    }

    fn show_key(&mut self, view: KeyView, cx: &mut Context<Self>) {
        self.key_view = view;
        self.confirm_delete = false;
        self.notice = None;
        self.error = None;
        cx.notify();
    }

    fn selected_key(&self) -> Option<&SshKey> {
        match self.key_view {
            KeyView::Selected(i) => self.keys.get(i),
            KeyView::New => None,
        }
    }

    fn run(&mut self, profile: Result<Profile, String>, cx: &mut Context<Self>) {
        self.notice = None;
        match profile {
            Ok(profile) => {
                self.error = None;
                self.commit_selected(cx);
                cx.emit(SettingsEvent::Run(Box::new(profile)));
            }
            Err(msg) => self.error = Some(msg),
        }
        cx.notify();
    }

    fn generate_key(&mut self, cx: &mut Context<Self>) {
        let typed = Self::read(&self.key_name, cx);
        let name = match (typed.trim(), self.key_type) {
            ("", KeyType::Ed25519) => "id_ed25519",
            ("", KeyType::Rsa4096) => "id_rsa",
            (name, _) => name,
        };
        let comment = Self::read(&self.key_comment, cx);
        let profile = ssh_keys::generate(&self.keys_dir, name, &comment, self.key_type);
        self.run(profile, cx);
    }

    fn install_key(&mut self, cx: &mut Context<Self>) {
        let target = Self::read(&self.key_target, cx);
        if let Some(profile) = self.selected_key().map(|key| key.install_on(&target)) {
            self.run(profile, cx);
        }
    }

    fn delete_key(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.selected_key().cloned() else { return };
        if !self.confirm_delete {
            self.confirm_delete = true;
            cx.notify();
            return;
        }
        let result = key.delete();
        self.refresh_keys(cx);
        match result {
            Ok(()) => self.notice = Some(format!("Chave \"{}\" excluída.", key.name)),
            Err(err) => self.error = Some(format!("Não foi possível excluir: {err}")),
        }
    }

    fn render_key_choices(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let current = Self::read(&self.fields.identity, cx);
        let mut chips = div().flex().flex_wrap().gap_1();
        let mut any = false;
        for (i, key) in self.keys.iter().enumerate().filter(|(_, k)| k.has_private()) {
            any = true;
            let identity = key.identity();
            let selected = identity == current.trim();
            chips = chips.child(
                segment(("identity", i), key.name.clone(), selected).border_1().border_color(rgb(UI_BORDER)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let text = if selected { "" } else { identity.as_str() };
                        Self::write(&this.fields.identity, text, cx);
                        cx.notify();
                    }),
                ),
            );
        }
        any.then(|| labeled("Suas chaves", chips).into_any_element())
    }

    fn render_keys(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().flex_none().gap_1().w(px(210.)).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb_1()
                .child(div().text_xs().text_color(rgb(UI_TEXT_DIM)).child("SUAS CHAVES"))
                .child(
                    button("new-key", "+ Nova", false)
                        .on_click(cx.listener(|this, _, _, cx| this.show_key(KeyView::New, cx))),
                ),
        );
        if self.keys.is_empty() {
            list = list.child(hint("Nenhuma chave em ~/.ssh."));
        }
        for (i, key) in self.keys.iter().enumerate() {
            let selected = self.key_view == KeyView::Selected(i);
            list = list.child(
                div()
                    .id(("ssh-key", i))
                    .flex()
                    .flex_col()
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(rgb(0x3a3a3a)))
                    .when(!selected, |d| d.hover(|s| s.bg(rgb(UI_HOVER))))
                    .child(
                        div().text_sm().overflow_hidden().whitespace_nowrap().text_ellipsis().child(key.name.clone()),
                    )
                    .child(hint(key.kind.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_key(KeyView::Selected(i), cx))),
            );
        }
        let detail = match self.selected_key() {
            Some(key) => self.render_key(key, cx),
            None => self.render_new_key(cx),
        };
        div().flex().gap_5().child(list).child(div().flex_1().min_w_0().child(detail)).into_any_element()
    }

    fn render_new_key(&self, cx: &mut Context<Self>) -> AnyElement {
        let types = div()
            .flex()
            .gap_1()
            .p(px(3.))
            .rounded(px(7.))
            .bg(rgb(0x1b1b1b))
            .border_1()
            .border_color(rgb(UI_BORDER))
            .children([("Ed25519 (recomendada)", KeyType::Ed25519), ("RSA 4096", KeyType::Rsa4096)].map(
                |(label, kind)| {
                    segment(label, label, self.key_type == kind).on_click(cx.listener(move |this, _, _, cx| {
                        this.key_type = kind;
                        cx.notify();
                    }))
                },
            ));
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_base().child("Nova chave"))
            .child(labeled("Tipo", types))
            .child(labeled("Nome do arquivo em ~/.ssh", self.key_name.clone()))
            .child(labeled("Comentário (opcional)", self.key_comment.clone()))
            .child(hint("O ssh-keygen abre numa guia e pergunta a senha da chave. Depois você volta para cá."))
            .child(div().flex().child(
                button("generate-key", "Gerar chave", true).on_click(cx.listener(|this, _, _, cx| this.generate_key(cx))),
            ))
            .into_any_element()
    }

    fn render_key(&self, key: &SshKey, cx: &mut Context<Self>) -> AnyElement {
        let row = |label: &'static str, value: String| {
            div()
                .flex()
                .gap_3()
                .text_sm()
                .child(div().w(px(90.)).flex_none().text_color(rgb(UI_TEXT_DIM)).child(label))
                .child(div().flex_1().min_w_0().child(value))
        };
        let protection = match key.encrypted {
            Some(true) => "Com senha",
            Some(false) => "Sem senha",
            None => "Só a parte pública está aqui",
        };
        let public = key.public_line();
        let mut targets: Vec<String> = Vec::new();
        for profile in self.profiles.iter().filter_map(|d| d.to_profile().ok()).chain(self.detected.iter().cloned()) {
            if let ProfileKind::Ssh { host, user, port, .. } = profile.kind {
                let user = user.map(|u| format!("{u}@")).unwrap_or_default();
                let port = port.map(|p| format!(":{p}")).unwrap_or_default();
                let target = format!("{user}{host}{port}");
                if !targets.contains(&target) {
                    targets.push(target);
                }
            }
        }
        let agent = key.add_to_agent();
        let passphrase = key.change_passphrase();
        let confirm = self.confirm_delete;

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_base().child(key.name.clone()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(row("Tipo", key.kind.clone()))
                    .when(!key.comment.is_empty(), |d| d.child(row("Comentário", key.comment.clone())))
                    .child(row("Proteção", protection.into()))
                    .when(!key.fingerprint.is_empty(), |d| d.child(row("Fingerprint", key.fingerprint.clone()))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when_some(public.clone(), |d, line| {
                        d.child(button("copy-public", "Copiar chave pública", true).on_click(cx.listener(
                            move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(line.clone()));
                                this.error = None;
                                this.notice = Some("Chave pública copiada.".into());
                                cx.notify();
                            },
                        )))
                    })
                    .when_some(agent, |d, profile| {
                        d.child(
                            button("key-agent", "Adicionar ao agente", false)
                                .on_click(cx.listener(move |this, _, _, cx| this.run(Ok(profile.clone()), cx))),
                        )
                    })
                    .when_some(passphrase, |d, profile| {
                        let label = if key.encrypted == Some(true) { "Trocar senha" } else { "Definir senha" };
                        d.child(
                            button("key-passphrase", label, false)
                                .on_click(cx.listener(move |this, _, _, cx| this.run(Ok(profile.clone()), cx))),
                        )
                    }),
            )
            .when(public.is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(labeled(
                            "Autorizar em um servidor",
                            div().flex().gap_2().child(div().flex_1().child(self.key_target.clone())).child(
                                button("install-key", "Enviar", false)
                                    .on_click(cx.listener(|this, _, _, cx| this.install_key(cx))),
                            ),
                        ))
                        .child(div().flex().flex_wrap().gap_1().children(targets.into_iter().enumerate().map(
                            |(i, target)| {
                                segment(("target", i), target.clone(), false)
                                    .border_1()
                                    .border_color(rgb(UI_BORDER))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        Self::write(&this.key_target, &target, cx);
                                        cx.notify();
                                    }))
                            },
                        )))
                        .child(hint("Conecta ao servidor e acrescenta a chave pública ao authorized_keys (Linux, macOS e BSD).")),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(UI_BORDER))
                    .child(
                        button("delete-key", if confirm { "Excluir de vez" } else { "Excluir chave" }, false)
                            .text_color(rgb(UI_DANGER))
                            .on_click(cx.listener(|this, _, _, cx| this.delete_key(cx))),
                    )
                    .when(confirm, |d| {
                        d.child(button("keep-key", "Manter", false).on_click(cx.listener(|this, _, _, cx| {
                            this.confirm_delete = false;
                            cx.notify();
                        })))
                        .child(hint("Os arquivos são apagados do disco e não dá para recuperar.").flex_1())
                    }),
            )
            .into_any_element()
    }

    fn build_config(&mut self, cx: &mut Context<Self>) -> Result<Config, String> {
        self.commit_selected(cx);
        let num = |field: &Entity<TextField>| Self::read(field, cx).trim().replace(',', ".");

        let font_family = Self::read(&self.font_family, cx).trim().to_string();
        if font_family.is_empty() {
            self.section = Section::Appearance;
            return Err("Informe o nome da fonte.".into());
        }
        let font_size = num(&self.font_size)
            .parse::<f32>()
            .ok()
            .filter(|v| (6.0..=72.0).contains(v))
            .ok_or_else(|| {
                self.section = Section::Appearance;
                "O tamanho da fonte deve ser um número entre 6 e 72.".to_string()
            })?;
        let line_height = num(&self.line_height)
            .parse::<f32>()
            .ok()
            .filter(|v| (1.0..=3.0).contains(v))
            .ok_or_else(|| {
                self.section = Section::Appearance;
                "A altura da linha deve ser um número entre 1 e 3.".to_string()
            })?;
        let scrollback = num(&self.scrollback)
            .parse::<usize>()
            .ok()
            .filter(|v| *v <= 1_000_000)
            .ok_or_else(|| {
                self.section = Section::General;
                "O histórico deve ser um número inteiro entre 0 e 1.000.000.".to_string()
            })?;

        let mut profiles = Vec::new();
        for (i, draft) in self.profiles.iter().enumerate() {
            match draft.to_profile() {
                Ok(p) => {
                    if profiles.iter().any(|q: &Profile| q.name == p.name) {
                        self.section = Section::Profiles;
                        self.selected = Selected::User(i);
                        return Err(format!("Há dois perfis chamados \"{}\".", p.name));
                    }
                    profiles.push(p);
                }
                Err(msg) => {
                    self.section = Section::Profiles;
                    self.selected = Selected::User(i);
                    return Err(msg);
                }
            }
        }
        if profiles.is_empty() {
            return Err("Mantenha pelo menos um perfil.".into());
        }
        let default_profile = self.default_profile.clone().filter(|name| {
            profiles.iter().any(|p| &p.name == name) || self.detected.iter().any(|p| &p.name == name)
        });

        Ok(Config {
            font_family,
            font_size,
            line_height,
            scrollback,
            default_profile,
            detect_wsl: self.detect_wsl,
            detect_ssh_config: self.detect_ssh_config,
            theme: self.theme.clone(),
            shortcuts: self.shortcuts.clone(),
            profiles,
        })
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.stop_recording();
        self.notice = None;
        match self.build_config(cx) {
            Ok(config) => match config.save() {
                Ok(()) => {
                    self.error = None;
                    cx.emit(SettingsEvent::Saved(Box::new(config.with_detected_profiles())));
                }
                Err(err) => self.error = Some(format!("Não foi possível salvar: {err:#}")),
            },
            Err(msg) => {
                self.error = Some(msg);
                self.load_selected(cx);
            }
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if ks.key == "escape" {
            cx.emit(SettingsEvent::Closed);
            cx.stop_propagation();
        } else if ks.key == "s" && (ks.modifiers.control || ks.modifiers.platform) {
            self.save(cx);
            cx.stop_propagation();
        }
    }

    fn render_nav(&self, cx: &mut Context<Self>) -> AnyElement {
        let item = |id: &'static str, label: &'static str, section: Section, cx: &mut Context<Self>| {
            let selected = self.section == section;
            div()
                .id(id)
                .flex()
                .items_center()
                .h(px(32.))
                .px_3()
                .rounded(px(6.))
                .text_sm()
                .cursor_pointer()
                .when(selected, |d| d.bg(rgb(0x3a3a3a)).child(div().w(px(3.)).h(px(16.)).mr_2().rounded_full().bg(rgb(UI_ACCENT))))
                .when(!selected, |d| d.text_color(rgb(UI_TEXT_DIM)).hover(|s| s.bg(rgb(UI_HOVER))).pl(px(23.)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.commit_selected(cx);
                    this.stop_recording();
                    this.notice = None;
                    this.error = None;
                    this.confirm_delete = false;
                    this.section = section;
                    cx.notify();
                }))
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .w(px(170.))
            .p_2()
            .bg(rgb(UI_PANEL_BG))
            .child(item("nav-appearance", "Aparência", Section::Appearance, cx))
            .child(item("nav-profiles", "Perfis", Section::Profiles, cx))
            .child(item("nav-keys", "Chaves SSH", Section::Keys, cx))
            .child(item("nav-shortcuts", "Atalhos", Section::Shortcuts, cx))
            .child(item("nav-general", "Geral", Section::General, cx))
            .into_any_element()
    }

    fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let schemes = color_schemes();
        let custom = !schemes.iter().any(|(_, t)| *t == self.theme);
        let mut grid = div().flex().flex_wrap().gap_3();
        for (i, (name, theme)) in schemes.into_iter().enumerate() {
            let selected = theme == self.theme;
            grid = grid.child(
                scheme_card(("scheme", i), name, &theme, selected).on_click(cx.listener(move |this, _, _, cx| {
                    this.theme = theme.clone();
                    cx.notify();
                })),
            );
        }
        if custom {
            grid = grid.child(scheme_card("scheme-custom", "Personalizado", &self.theme, true));
        }
        let font = Self::read(&self.font_family, cx);

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(labeled("Fonte", self.font_family.clone()).flex_1())
                    .child(labeled("Tamanho", self.font_size.clone()).w(px(100.)))
                    .child(labeled("Altura da linha", self.line_height.clone()).w(px(120.))),
            )
            .child(hint("Use uma fonte monoespaçada instalada: Cascadia Mono, JetBrains Mono, Consolas, Fira Code…"))
            .child(div().text_sm().child("Esquema de cores"))
            .child(grid)
            .child(div().text_sm().child("Prévia"))
            .child(theme_preview(&self.theme, &font))
            .into_any_element()
    }

    fn render_profiles(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .w(px(210.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .mb_1()
                    .child(div().text_xs().text_color(rgb(UI_TEXT_DIM)).child("SEUS PERFIS"))
                    .child(
                        button("add-profile", "+ Novo", false)
                            .on_click(cx.listener(|this, _, window, cx| this.add_profile(window, cx))),
                    ),
            );
        for (i, draft) in self.profiles.iter().enumerate() {
            let selected = self.selected == Selected::User(i);
            let name = if selected { Self::read(&self.fields.name, cx) } else { draft.name.clone() };
            let is_default = self.default_profile.as_deref() == Some(draft.name.as_str());
            list = list.child(
                profile_item(("user-profile", i), kind_label(draft.kind), &name, is_default, selected)
                    .on_click(cx.listener(move |this, _, _, cx| this.select(Selected::User(i), cx))),
            );
        }
        if !self.detected.is_empty() {
            list = list.child(div().mt_3().mb_1().text_xs().text_color(rgb(UI_TEXT_DIM)).child("DETECTADOS"));
            for (i, profile) in self.detected.iter().enumerate() {
                let is_default = self.default_profile.as_deref() == Some(profile.name.as_str());
                let selected = self.selected == Selected::Detected(i);
                list = list.child(
                    profile_item(("detected-profile", i), profile.icon(), &profile.name, is_default, selected)
                        .on_click(cx.listener(move |this, _, _, cx| this.select(Selected::Detected(i), cx))),
                );
            }
        }

        let editor = match self.selected {
            Selected::User(i) => self.render_profile_editor(i, cx),
            Selected::Detected(i) => self.render_detected(i, cx),
        };

        div()
            .flex()
            .gap_5()
            .child(list)
            .child(div().flex_1().min_w_0().child(editor))
            .into_any_element()
    }

    fn render_profile_editor(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(draft) = self.profiles.get(index) else {
            return div().into_any_element();
        };
        let kind = draft.kind.unwrap_or(KindTag::Local);
        let f = &self.fields;
        let is_default = self.default_profile.as_deref() == Some(draft.name.as_str());
        let can_delete = self.profiles.len() > 1;

        let kind_segments = div()
            .flex()
            .gap_1()
            .p(px(3.))
            .rounded(px(7.))
            .bg(rgb(0x1b1b1b))
            .border_1()
            .border_color(rgb(UI_BORDER))
            .child(segment("kind-local", "Local", kind == KindTag::Local).on_click(cx.listener(|this, _, _, cx| this.set_kind(KindTag::Local, cx))))
            .child(segment("kind-wsl", "WSL", kind == KindTag::Wsl).on_click(cx.listener(|this, _, _, cx| this.set_kind(KindTag::Wsl, cx))))
            .child(segment("kind-ssh", "SSH", kind == KindTag::Ssh).on_click(cx.listener(|this, _, _, cx| this.set_kind(KindTag::Ssh, cx))));

        let row = || div().flex().gap_3();
        let specific = match kind {
            KindTag::Local => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(row().child(labeled("Comando", f.command.clone()).flex_1()).child(labeled("Argumentos", f.args.clone()).flex_1()))
                .child(labeled("Diretório inicial", f.cwd.clone())),
            KindTag::Wsl => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(row().child(labeled("Distro", f.distro.clone()).flex_1()).child(labeled("Usuário", f.wsl_user.clone()).flex_1()))
                .child(hint("Abre com wsl.exe; só funciona no Windows.")),
            KindTag::Ssh => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(row().child(labeled("Host", f.host.clone()).flex_1()).child(labeled("Porta", f.port.clone()).w(px(90.))))
                .child(row().child(labeled("Usuário", f.ssh_user.clone()).flex_1()).child(labeled("Chave privada", f.identity.clone()).flex_1()))
                .children(self.render_key_choices(cx))
                .child(labeled("Argumentos extras do ssh", f.extra_args.clone()))
                .child(hint("Usa o cliente ssh do sistema: senha, chaves, agente e ~/.ssh/config funcionam normalmente.")),
        };

        let command_preview = self
            .current_draft(cx)
            .and_then(|d| d.to_profile().ok())
            .map(|p| describe_command(&p))
            .unwrap_or_else(|| "—".into());

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(labeled("Nome", f.name.clone()))
            .child(labeled("Tipo", kind_segments))
            .child(specific)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(6.))
                    .bg(rgb(0x1b1b1b))
                    .text_xs()
                    .text_color(rgb(UI_TEXT_DIM))
                    .child(format!("Executa: {command_preview}")),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(if is_default {
                        div().text_sm().text_color(rgb(UI_ACCENT)).py_1().child("★ Perfil padrão").into_any_element()
                    } else {
                        button("make-default", "Definir como padrão", false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.commit_selected(cx);
                                if let Selected::User(i) = this.selected {
                                    this.default_profile = Some(this.profiles[i].name.trim().to_string());
                                }
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .child(div().flex_1())
                    .when(can_delete, |d| {
                        d.child(
                            button("delete-profile", "Excluir perfil", false)
                                .text_color(rgb(UI_DANGER))
                                .on_click(cx.listener(|this, _, _, cx| this.delete_selected(cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_detected(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(profile) = self.detected.get(index) else {
            return div().into_any_element();
        };
        let origin = match profile.kind {
            ProfileKind::Wsl { .. } => "Distro do WSL encontrada com wsl.exe -l.",
            ProfileKind::Ssh { .. } => "Host encontrado no ~/.ssh/config.",
            ProfileKind::Local { .. } => "Detectado automaticamente.",
        };
        let is_default = self.default_profile.as_deref() == Some(profile.name.as_str());
        let name = profile.name.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_base().child(profile.name.clone()))
            .child(hint(origin))
            .child(hint("Perfis detectados não ficam no settings.json. Para alterar este, copie-o para os seus perfis."))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(6.))
                    .bg(rgb(0x1b1b1b))
                    .text_xs()
                    .text_color(rgb(UI_TEXT_DIM))
                    .child(format!("Executa: {}", describe_command(profile))),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("copy-detected", "Copiar para meus perfis", true)
                            .on_click(cx.listener(move |this, _, _, cx| this.copy_detected(index, cx))),
                    )
                    .child(if is_default {
                        div().text_sm().text_color(rgb(UI_ACCENT)).py_1().child("★ Perfil padrão").into_any_element()
                    } else {
                        button("make-default-detected", "Definir como padrão", false)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.default_profile = Some(name.clone());
                                cx.notify();
                            }))
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut names: Vec<String> = self.profiles.iter().map(|p| p.name.trim().to_string()).collect();
        if let Selected::User(i) = self.selected
            && let Some(slot) = names.get_mut(i)
        {
            *slot = Self::read(&self.fields.name, cx).trim().to_string();
        }
        names.extend(self.detected.iter().map(|p| p.name.clone()));
        let first = names.first().cloned();
        let current_default = self
            .default_profile
            .clone()
            .filter(|d| names.contains(d))
            .or(first);

        let mut defaults = div().flex().flex_wrap().gap_1();
        for (i, name) in names.into_iter().enumerate() {
            let selected = current_default.as_deref() == Some(name.as_str());
            defaults = defaults.child(
                segment(("default", i), name.clone(), selected)
                    .border_1()
                    .border_color(rgb(UI_BORDER))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.default_profile = Some(name.clone());
                        cx.notify();
                    })),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(labeled("Perfil padrão (novas guias e ao abrir)", defaults))
            .child(labeled("Linhas de histórico por aba", self.scrollback.clone()).w(px(220.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        toggle("detect-wsl", "Detectar distros do WSL (Windows)", self.detect_wsl)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.detect_wsl = !this.detect_wsl;
                                cx.notify();
                            })),
                    )
                    .child(
                        toggle("detect-ssh", "Criar perfis a partir do ~/.ssh/config", self.detect_ssh_config)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.detect_ssh_config = !this.detect_ssh_config;
                                cx.notify();
                            })),
                    ),
            )
            .child(hint(format!("Arquivo: {}", config_path().display())))
            .into_any_element()
    }
}

impl Render for SettingsModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.section {
            Section::Appearance => self.render_appearance(cx),
            Section::Profiles => self.render_profiles(cx),
            Section::Keys => self.render_keys(cx),
            Section::Shortcuts => self.render_shortcuts(cx),
            Section::General => self.render_general(cx),
        };

        div()
            .id("settings")
            .key_context("Settings")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .w(px(860.))
            .h(px(600.))
            .max_w(relative(0.96))
            .max_h(relative(0.94))
            .rounded(px(10.))
            .overflow_hidden()
            .bg(rgb(UI_MENU_BG))
            .border_1()
            .border_color(rgb(UI_BORDER))
            .shadow_lg()
            .text_color(rgb(UI_TEXT))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(px(48.))
                    .px_4()
                    .border_b_1()
                    .border_color(rgb(UI_BORDER))
                    .child(div().flex_1().text_base().font_weight(gpui::FontWeight::SEMIBOLD).child("Configurações"))
                    .child(
                        div()
                            .id("settings-close")
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(28.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(UI_HOVER)))
                            .child("✕")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Closed))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_nav(cx))
                    .child(
                        div()
                            .id("settings-content")
                            .flex_1()
                            .min_w_0()
                            .overflow_y_scroll()
                            .p_5()
                            .child(content),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h(px(56.))
                    .px_4()
                    .border_t_1()
                    .border_color(rgb(UI_BORDER))
                    .child(
                        button("open-json", "Abrir settings.json", false)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenJson))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px_2()
                            .text_sm()
                            .text_color(rgb(if self.error.is_some() { UI_DANGER } else { UI_ACCENT }))
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .children(self.error.clone().or_else(|| self.notice.clone())),
                    )
                    .child(button("cancel", "Cancelar", false).on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Closed))))
                    .child(button("save", "Salvar", true).on_click(cx.listener(|this, _, _, cx| this.save(cx)))),
            )
    }
}

fn fmt_num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn kind_label(kind: Option<KindTag>) -> &'static str {
    match kind.unwrap_or(KindTag::Local) {
        KindTag::Local => ">_",
        KindTag::Wsl => "WSL",
        KindTag::Ssh => "SSH",
    }
}

fn describe_command(profile: &Profile) -> String {
    match profile.command() {
        Some((program, args)) if args.is_empty() => program,
        Some((program, args)) => format!("{program} {}", join_args(&args)),
        None => "shell padrão do sistema ($SHELL)".into(),
    }
}

fn profile_item(
    id: impl Into<gpui::ElementId>,
    badge: &str,
    name: &str,
    is_default: bool,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .h(px(30.))
        .px_2()
        .rounded(px(6.))
        .text_sm()
        .cursor_pointer()
        .when(selected, |d| d.bg(rgb(0x3a3a3a)))
        .when(!selected, |d| d.hover(|s| s.bg(rgb(UI_HOVER))))
        .child(div().w(px(28.)).flex_none().text_xs().text_color(rgb(UI_TEXT_DIM)).child(badge.to_string()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(if name.trim().is_empty() { "(sem nome)".to_string() } else { name.to_string() }),
        )
        .when(is_default, |d| d.child(div().text_xs().text_color(rgb(UI_ACCENT)).child("★")))
}

fn color(hex: &str) -> gpui::Hsla {
    hsla(parse_hex(hex).unwrap_or(0))
}

fn scheme_card(id: impl Into<gpui::ElementId>, name: &str, theme: &Theme, selected: bool) -> gpui::Stateful<gpui::Div> {
    let swatches = theme.ansi.iter().take(8).fold(div().flex().gap(px(3.)), |d, c| {
        d.child(div().size(px(12.)).rounded(px(2.)).bg(color(c)))
    });
    div()
        .id(id)
        .flex()
        .flex_col()
        .w(px(178.))
        .rounded(px(8.))
        .overflow_hidden()
        .cursor_pointer()
        .border_2()
        .border_color(if selected { rgb(UI_ACCENT) } else { rgb(UI_BORDER) })
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_2()
                .rounded_t(px(6.))
                .bg(color(&theme.background))
                .child(div().text_sm().text_color(color(&theme.foreground)).child("user@host:~$ ls"))
                .child(swatches),
        )
        .child(
            div()
                .px_2()
                .py_1()
                .text_xs()
                .rounded_b(px(6.))
                .bg(rgb(0x1f1f1f))
                .when(selected, |d| d.text_color(rgb(UI_ACCENT)))
                .child(name.to_string()),
        )
}

fn theme_preview(theme: &Theme, font: &str) -> AnyElement {
    let c = |i: usize| color(theme.ansi.get(i).map(String::as_str).unwrap_or("#ffffff"));
    let fg = color(&theme.foreground);
    let span = |text: &str, col: gpui::Hsla| div().text_color(col).child(text.to_string());
    let line = |parts: Vec<gpui::Div>| parts.into_iter().fold(div().flex().whitespace_nowrap(), |d, p| d.child(p));

    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(8.))
        .bg(color(&theme.background))
        .border_1()
        .border_color(rgb(UI_BORDER))
        .font_family(font.to_string())
        .text_sm()
        .child(line(vec![
            span("deploy@prod", c(10)),
            span(":", fg),
            span("~/app", c(12)),
            span("$ git status", fg),
        ]))
        .child(line(vec![span("On branch ", fg), span("main", c(14))]))
        .child(line(vec![span("  modified:   ", c(1)), span("src/main.rs", c(1))]))
        .child(line(vec![span("  new file:   ", c(2)), span("src/panes.rs", c(2))]))
        .child(line(vec![
            span("deploy@prod", c(10)),
            span(":", fg),
            span("~/app", c(12)),
            span("$ ", fg),
            div().w(px(8.)).h(px(16.)).bg(color(&theme.cursor)),
        ]))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn form_edits_and_validation(cx: &mut gpui::TestAppContext) {
        let mut config = Config { default_profile: Some("prod".into()), ..Config::default() };
        config.profiles.push(Profile::ssh_quick("root@prod").map(|mut p| { p.name = "prod".into(); p }).unwrap());
        let mut found = Profile::ssh_quick("web").unwrap();
        found.detected = true;
        config.profiles.push(found);

        let (modal, cx) = cx.add_window_view(|_, cx| SettingsModal::new(&config, cx));
        for section in [Section::General, Section::Keys, Section::Shortcuts, Section::Appearance, Section::Profiles] {
            modal.update(cx, |m, cx| { m.section = section; cx.notify(); });
            cx.run_until_parked();
        }

        modal.update_in(cx, |m, window, cx| {
            m.select(Selected::User(1), cx);
            window.focus(&m.fields.name.focus_handle(cx), cx);
        });
        cx.run_until_parked();
        cx.simulate_input("ução");
        cx.simulate_keystrokes("home delete");
        cx.simulate_input("P");

        let built = modal.update(cx, |m, cx| m.build_config(cx)).unwrap();
        assert_eq!(built.profiles.len(), 2, "o detectado não é salvo");
        assert_eq!(built.profiles[1].name, "Produção");
        assert_eq!(built.default_profile.as_deref(), Some("Produção"));
        assert_eq!(built.profiles[1].kind, config.profiles[1].kind);

        modal.update(cx, |m, cx| {
            SettingsModal::write(&m.font_size, "15,5", cx);
            assert_eq!(m.build_config(cx).unwrap().font_size, 15.5);
            SettingsModal::write(&m.font_size, "200", cx);
            assert!(m.build_config(cx).is_err());
            SettingsModal::write(&m.font_size, "14", cx);

            m.copy_detected(0, cx);
            assert_eq!(m.build_config(cx).unwrap().profiles.len(), 3);
            m.copy_detected(0, cx);
            assert!(m.build_config(cx).unwrap_err().contains("dois perfis"));
            m.delete_selected(cx);
            assert_eq!(m.build_config(cx).unwrap().profiles.len(), 3);
        });
        modal.update_in(cx, |m, window, cx| m.add_profile(window, cx));
        cx.run_until_parked();
        let err = modal.update(cx, |m, cx| m.build_config(cx)).unwrap_err();
        assert!(err.contains("host"), "{err}");
    }

    #[gpui::test]
    fn keys_section(cx: &mut gpui::TestAppContext) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        let make = |name: &str| {
            let args = ["-q", "-t", "ed25519", "-N", "", "-f"];
            assert!(std::process::Command::new("ssh-keygen").args(args).arg(dir.join(name)).status().unwrap().success());
        };
        make("casa");
        let (modal, cx) = cx.add_window_view(|_, cx| SettingsModal::new(&Config::default(), cx));
        let ran = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = ran.clone();
        let _events = cx.update(|_, cx| {
            cx.subscribe(&modal, move |_, event: &SettingsEvent, _| {
                if let SettingsEvent::Run(profile) = event {
                    sink.borrow_mut().push(profile.name.clone());
                }
            })
        });
        modal.update(cx, |m, cx| {
            m.keys_dir = dir.clone();
            m.section = Section::Keys;
            m.refresh_keys(cx);
            assert_eq!(m.selected_key().unwrap().name, "casa");
            m.show_key(KeyView::New, cx);
            SettingsModal::write(&m.key_name, "a/b", cx);
            m.generate_key(cx);
            assert!(m.error.is_some());
            SettingsModal::write(&m.key_name, "trabalho", cx);
            m.generate_key(cx);
            assert!(m.error.is_none());
        });
        cx.run_until_parked();
        assert_eq!(*ran.borrow(), ["Gerar chave: trabalho"]);

        make("trabalho");
        modal.update(cx, |m, cx| {
            m.refresh_keys(cx);
            assert_eq!(m.selected_key().unwrap().name, "trabalho");
            m.delete_key(cx);
            assert!(dir.join("trabalho").exists());
            m.delete_key(cx);
            assert!(!dir.join("trabalho").exists());
            assert!(dir.join("casa").exists());
            m.section = Section::Profiles;
            m.set_kind(KindTag::Ssh, cx);
        });
        cx.run_until_parked();
    }

    #[test]
    fn args_roundtrip() {
        let args = split_args(r#"-o "ProxyJump bastion" -v 'a b' c"#);
        assert_eq!(args, vec!["-o", "ProxyJump bastion", "-v", "a b", "c"]);
        assert_eq!(split_args(&join_args(&args)), args);
        assert!(split_args("   ").is_empty());
        assert_eq!(split_args(r#""""#), vec![""]);
    }

    #[test]
    fn draft_roundtrip() {
        let profile = Profile {
            name: "prod".into(),
            cwd: None,
            env: HashMap::new(),
            kind: ProfileKind::Ssh {
                host: "prod.example".into(),
                user: Some("deploy".into()),
                port: Some(2222),
                identity_file: Some("~/.ssh/k".into()),
                extra_args: vec!["-o".into(), "ServerAliveInterval=30".into()],
            },
            detected: false,
            remote_command: None,
        };
        let back = ProfileDraft::from_profile(&profile).to_profile().unwrap();
        assert_eq!(back.kind, profile.kind);
    }

    #[test]
    fn draft_validation() {
        let mut d = ProfileDraft { name: "x".into(), kind: Some(KindTag::Ssh), ..Default::default() };
        assert!(d.to_profile().is_err(), "SSH sem host");
        d.host = "h".into();
        d.port = "abc".into();
        assert!(d.to_profile().is_err(), "porta inválida");
        d.port = " 2200 ".into();
        assert!(matches!(d.to_profile().unwrap().kind, ProfileKind::Ssh { port: Some(2200), .. }));
        d.name = "  ".into();
        assert!(d.to_profile().is_err(), "nome vazio");
    }
}
