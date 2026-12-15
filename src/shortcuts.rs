use std::collections::BTreeMap;

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate, Keystroke};

use crate::terminal as term;
use crate::workspace as ws;

pub type Overrides = BTreeMap<String, Vec<String>>;

pub struct Command {
    pub id: String,
    pub label: String,
    pub group: &'static str,
    defaults: Vec<String>,
    global: bool,
    action: Box<dyn Action>,
}

const EQUIVALENT: &[&[&str]] = &[
    &["alt-shift-+", "alt-+", "alt-shift-="],
    &["alt-shift--", "alt-_", "alt-shift-_"],
    &["ctrl-shift-=", "ctrl-+"],
    &["ctrl-shift-,", "ctrl-<"],
    &["ctrl-shift-1", "ctrl-!"],
    &["ctrl-shift-2", "ctrl-@"],
    &["ctrl-shift-3", "ctrl-#"],
    &["ctrl-shift-4", "ctrl-$"],
    &["ctrl-shift-5", "ctrl-%"],
    &["ctrl-shift-6", "ctrl-^"],
    &["ctrl-shift-7", "ctrl-&"],
    &["ctrl-shift-8", "ctrl-*"],
    &["ctrl-shift-9", "ctrl-("],
];

pub fn commands() -> Vec<Command> {
    let mut out = Vec::new();
    let mut add = |group, id: &str, label: &str, keys: &[&str], mac: &[&str], action: Box<dyn Action>| {
        let mac = if cfg!(target_os = "macos") { mac } else { &[] };
        out.push(Command {
            id: id.into(),
            label: label.into(),
            group,
            defaults: mac.iter().chain(keys).map(|k| k.to_string()).collect(),
            global: matches!(id, "open-settings" | "open-settings-file" | "quit"),
            action,
        });
    };

    let g = "Guias";
    add(g, "new-tab", "Nova guia", &["ctrl-shift-t"], &["cmd-t"], Box::new(ws::NewTab));
    add(g, "duplicate-tab", "Duplicar guia", &[], &[], Box::new(ws::DuplicateTab));
    add(g, "rename-tab", "Renomear guia", &[], &[], Box::new(ws::RenameTab));
    add(g, "close-tab", "Fechar guia inteira", &[], &[], Box::new(ws::CloseTab));
    add(g, "next-tab", "Próxima guia", &["ctrl-tab", "ctrl-pagedown"], &[], Box::new(ws::NextTab));
    add(g, "prev-tab", "Guia anterior", &["ctrl-shift-tab", "ctrl-pageup"], &[], Box::new(ws::PrevTab));

    let g = "Painéis";
    add(g, "split-right", "Dividir à direita", &["alt-shift-+"], &[], Box::new(ws::SplitRight));
    add(g, "split-down", "Dividir abaixo", &["alt-shift--"], &[], Box::new(ws::SplitDown));
    add(g, "split-auto", "Dividir pelo lado maior", &["alt-shift-d"], &[], Box::new(ws::SplitAuto));
    add(g, "close-pane", "Fechar painel", &["ctrl-shift-w"], &["cmd-w"], Box::new(ws::ClosePane));
    add(g, "zoom-pane", "Ampliar / restaurar painel", &["ctrl-shift-enter"], &[], Box::new(ws::TogglePaneZoom));
    add(g, "focus-left", "Ir para o painel à esquerda", &["alt-left"], &[], Box::new(ws::FocusPaneLeft));
    add(g, "focus-right", "Ir para o painel à direita", &["alt-right"], &[], Box::new(ws::FocusPaneRight));
    add(g, "focus-up", "Ir para o painel acima", &["alt-up"], &[], Box::new(ws::FocusPaneUp));
    add(g, "focus-down", "Ir para o painel abaixo", &["alt-down"], &[], Box::new(ws::FocusPaneDown));
    add(g, "resize-left", "Mover divisória para a esquerda", &["alt-shift-left"], &[], Box::new(ws::ResizePaneLeft));
    add(g, "resize-right", "Mover divisória para a direita", &["alt-shift-right"], &[], Box::new(ws::ResizePaneRight));
    add(g, "resize-up", "Mover divisória para cima", &["alt-shift-up"], &[], Box::new(ws::ResizePaneUp));
    add(g, "resize-down", "Mover divisória para baixo", &["alt-shift-down"], &[], Box::new(ws::ResizePaneDown));

    let g = "Texto";
    add(g, "copy-or-interrupt", "Copiar seleção, ou enviar Ctrl+C", &["ctrl-c"], &[], Box::new(term::CopyOrInterrupt));
    add(g, "copy", "Copiar", &["ctrl-shift-c", "ctrl-insert"], &["cmd-c"], Box::new(term::Copy));
    add(g, "paste", "Colar", &["ctrl-v", "ctrl-shift-v", "shift-insert"], &["cmd-v"], Box::new(term::Paste));
    add(g, "select-all", "Selecionar tudo", &["ctrl-shift-a"], &[], Box::new(term::SelectAll));
    add(g, "font-increase", "Aumentar fonte", &["ctrl-=", "ctrl-shift-="], &[], Box::new(term::IncreaseFontSize));
    add(g, "font-decrease", "Diminuir fonte", &["ctrl--"], &[], Box::new(term::DecreaseFontSize));
    add(g, "font-reset", "Tamanho padrão da fonte", &["ctrl-0"], &[], Box::new(term::ResetFontSize));

    let g = "Histórico";
    add(g, "scroll-page-up", "Rolar uma página acima", &["shift-pageup"], &[], Box::new(term::ScrollPageUp));
    add(g, "scroll-page-down", "Rolar uma página abaixo", &["shift-pagedown"], &[], Box::new(term::ScrollPageDown));
    add(g, "scroll-line-up", "Rolar uma linha acima", &["ctrl-shift-up"], &[], Box::new(term::ScrollLineUp));
    add(g, "scroll-line-down", "Rolar uma linha abaixo", &["ctrl-shift-down"], &[], Box::new(term::ScrollLineDown));
    add(g, "scroll-top", "Ir para o início", &["ctrl-shift-home"], &[], Box::new(term::ScrollToTop));
    add(g, "scroll-bottom", "Ir para o fim", &["ctrl-shift-end"], &[], Box::new(term::ScrollToBottom));
    add(g, "clear-scrollback", "Limpar histórico", &["ctrl-shift-k"], &[], Box::new(term::ClearScrollback));

    let g = "Aplicativo";
    add(g, "profile-menu", "Menu de perfis", &["ctrl-shift-space"], &[], Box::new(ws::ToggleProfileMenu));
    add(g, "quick-connect", "Conexão SSH rápida", &["ctrl-shift-o"], &[], Box::new(ws::QuickConnect));
    add(g, "open-settings", "Configurações", &["ctrl-,"], &["cmd-,"], Box::new(ws::OpenSettings));
    add(g, "open-settings-file", "Abrir settings.json", &["ctrl-shift-,"], &[], Box::new(ws::OpenSettingsFile));
    add(g, "quit", "Sair", &["alt-f4"], &["cmd-q"], Box::new(ws::Quit));

    for n in 1..=9usize {
        let label = if n == 9 { "Ir para a última guia".into() } else { format!("Ir para a guia {n}") };
        add("Ir para guia", &format!("tab-{n}"), &label, &[&format!("ctrl-alt-{n}")], &[], Box::new(ws::ActivateTab(n)));
    }
    for n in 1..=9usize {
        add(
            "Abrir perfil",
            &format!("profile-{n}"),
            &format!("Nova guia com o perfil {n}"),
            &[&format!("ctrl-shift-{n}")],
            &[],
            Box::new(ws::OpenProfile(n)),
        );
    }
    out
}

impl Command {
    pub fn keys(&self, overrides: &Overrides) -> Vec<String> {
        match overrides.get(&self.id) {
            Some(keys) => keys.iter().filter_map(|k| normalize(k)).collect(),
            None => self.defaults.clone(),
        }
    }

    pub fn is_customized(&self, overrides: &Overrides) -> bool {
        overrides.contains_key(&self.id)
    }
}

pub fn key_string(ks: &Keystroke) -> String {
    let m = &ks.modifiers;
    let platform = if cfg!(target_os = "macos") { "cmd-" } else { "super-" };
    let mut out = String::new();
    for (on, name) in [(m.control, "ctrl-"), (m.alt, "alt-"), (m.shift, "shift-"), (m.platform, platform), (m.function, "fn-")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(&ks.key);
    EQUIVALENT.iter().find(|g| g.contains(&out.as_str())).map_or(out, |g| g[0].to_string())
}

fn parse(key: &str) -> Option<Keystroke> {
    let os = if cfg!(target_os = "macos") {
        gpui::OperatingSystem::Mac
    } else if cfg!(windows) {
        gpui::OperatingSystem::Windows
    } else {
        gpui::OperatingSystem::Linux
    };
    Keystroke::parse_with_os(key.trim(), os).ok().filter(|ks| !ks.key.is_empty())
}

fn normalize(key: &str) -> Option<String> {
    let parsed = parse(key).map(|ks| key_string(&ks));
    if parsed.is_none() {
        log::warn!("atalho inválido no settings.json: {key:?}");
    }
    parsed
}

pub fn pretty(key: &str) -> String {
    let mut rest = key;
    let mut out = String::new();
    'outer: loop {
        for (prefix, label) in [("ctrl-", "Ctrl"), ("alt-", "Alt"), ("shift-", "Shift"), ("cmd-", "Cmd"), ("super-", "Super"), ("fn-", "Fn")] {
            if let Some(tail) = rest.strip_prefix(prefix).filter(|t| !t.is_empty()) {
                out.push_str(label);
                out.push('+');
                rest = tail;
                continue 'outer;
            }
        }
        break;
    }
    let name = match rest {
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "space" => "Espaço",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "escape" => "Esc",
        _ => {
            let mut chars = rest.chars();
            if let Some(first) = chars.next() {
                out.extend(first.to_uppercase());
                out.push_str(chars.as_str());
            }
            return out;
        }
    };
    out.push_str(name);
    out
}

pub fn label_for(overrides: &Overrides, id: &str) -> Option<String> {
    let command = commands().into_iter().find(|c| c.id == id)?;
    command.keys(overrides).first().map(|k| pretty(k))
}

pub fn apply(overrides: &Overrides, cx: &mut App) {
    let terminal = KeyBindingContextPredicate::parse("Terminal").ok().map(std::rc::Rc::new);
    let mut bindings = Vec::new();
    for command in commands() {
        let context = if command.global { None } else { terminal.clone() };
        for key in command.keys(overrides) {
            let forms = EQUIVALENT.iter().find(|g| g[0] == key).map_or(vec![key.as_str()], |g| g.to_vec());
            for form in forms {
                match KeyBinding::load(form, command.action.boxed_clone(), context.clone(), false, None, cx) {
                    Ok(binding) => bindings.push(binding),
                    Err(err) => log::warn!("atalho {form:?} ignorado: {err}"),
                }
            }
        }
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
}

pub fn validate(ks: &Keystroke) -> Result<(), String> {
    let m = &ks.modifiers;
    let function_key = ks.key.strip_prefix('f').is_some_and(|n| n.parse::<u8>().is_ok());
    if m.control || m.alt || m.platform || function_key {
        return Ok(());
    }
    let typing = ks.key.chars().count() == 1 || matches!(ks.key.as_str(), "space" | "enter" | "tab" | "backspace");
    if m.shift && !typing {
        return Ok(());
    }
    Err(format!("{} sozinha é usada para digitar. Combine com Ctrl ou Alt.", pretty(&key_string(ks))))
}

fn set_keys(overrides: &mut Overrides, command: &Command, keys: Vec<String>) {
    if keys == command.defaults {
        overrides.remove(&command.id);
    } else {
        overrides.insert(command.id.clone(), keys);
    }
}

fn steal(overrides: &mut Overrides, owner: &str, key: &str) -> Option<String> {
    let mut previous = None;
    for command in commands().iter().filter(|c| c.id != owner) {
        let mut keys = command.keys(overrides);
        if keys.iter().any(|k| k == key) {
            keys.retain(|k| k != key);
            set_keys(overrides, command, keys);
            previous = Some(command.label.clone());
        }
    }
    previous
}

pub fn assign(overrides: &mut Overrides, id: &str, key: &str) -> Option<String> {
    let commands = commands();
    let command = commands.iter().find(|c| c.id == id)?;
    let previous = steal(overrides, id, key);
    let mut keys = command.keys(overrides);
    if !keys.iter().any(|k| k == key) {
        keys.push(key.to_string());
        set_keys(overrides, command, keys);
    }
    previous
}

pub fn unassign(overrides: &mut Overrides, id: &str, key: &str) {
    if let Some(command) = commands().iter().find(|c| c.id == id) {
        let mut keys = command.keys(overrides);
        keys.retain(|k| k != key);
        set_keys(overrides, command, keys);
    }
}

pub fn reset(overrides: &mut Overrides, id: &str) -> Vec<String> {
    overrides.remove(id);
    let Some(command) = commands().into_iter().find(|c| c.id == id) else { return vec![] };
    command.defaults.iter().filter_map(|key| steal(overrides, id, key)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn keys(overrides: &Overrides, id: &str) -> Vec<String> {
        commands().iter().find(|c| c.id == id).unwrap().keys(overrides)
    }

    #[test]
    fn defaults_are_valid_and_unique() {
        let mut ids = HashSet::new();
        let mut used = HashMap::new();
        for c in commands() {
            assert!(ids.insert(c.id.clone()), "id repetido: {}", c.id);
            for key in &c.defaults {
                assert_eq!(normalize(key).as_ref(), Some(key), "fora da forma padrão");
                validate(&parse(key).unwrap()).unwrap();
                if let Some(other) = used.insert(key.clone(), c.id.clone()) {
                    panic!("{key} está em {other} e {}", c.id);
                }
            }
        }
    }

    #[test]
    fn assign_moves_key_between_commands() {
        let mut o = Overrides::new();
        assert_eq!(assign(&mut o, "new-tab", "ctrl-n"), None);
        assert_eq!(keys(&o, "new-tab").last().unwrap(), "ctrl-n");
        assert_eq!(assign(&mut o, "new-tab", "ctrl-shift-o").as_deref(), Some("Conexão SSH rápida"));
        assert!(keys(&o, "quick-connect").is_empty());
        assert_eq!(reset(&mut o, "quick-connect"), ["Nova guia"]);
        assert!(!keys(&o, "new-tab").contains(&"ctrl-shift-o".to_string()));
        unassign(&mut o, "new-tab", "ctrl-n");
        assert!(o.is_empty(), "{o:?}");
    }

    #[test]
    fn symbols_are_the_same_combination() {
        assert_eq!(key_string(&parse("alt-+").unwrap()), "alt-shift-+");
        assert_eq!(key_string(&parse("ctrl-!").unwrap()), "ctrl-shift-1");
        let mut o = Overrides::new();
        assert_eq!(assign(&mut o, "new-tab", "alt-shift-+").as_deref(), Some("Dividir à direita"));
        assert!(keys(&o, "split-right").is_empty());
    }

    #[test]
    fn labels() {
        assert_eq!(pretty("ctrl-shift-t"), "Ctrl+Shift+T");
        assert_eq!(pretty("alt-shift--"), "Alt+Shift+-");
        assert_eq!(pretty("ctrl--"), "Ctrl+-");
        assert_eq!(pretty("ctrl-shift-space"), "Ctrl+Shift+Espaço");
        assert_eq!(pretty("shift-pageup"), "Shift+PageUp");
        assert_eq!(pretty("f5"), "F5");
    }

    #[test]
    fn typing_keys_are_rejected() {
        for bad in ["a", "shift-a", "space", "enter", "left", "shift-tab"] {
            assert!(validate(&parse(bad).unwrap()).is_err(), "{bad}");
        }
        for good in ["f5", "ctrl-a", "alt-left", "shift-insert", "ctrl-alt-shift-f12"] {
            assert!(validate(&parse(good).unwrap()).is_ok(), "{good}");
        }
    }
}
