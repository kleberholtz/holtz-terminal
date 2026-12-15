// Sem janela de console extra no Windows em builds de release.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod keys;
mod terminal;
mod text_field;
mod workspace;

use gpui::{
    App, Bounds, KeyBinding, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions,
    point, prelude::*, px, size,
};

use crate::config::Config;
use crate::terminal as term;
use crate::workspace::{self as ws, Workspace};

fn key_bindings() -> Vec<KeyBinding> {
    let t = Some("Terminal");
    vec![
        // Abas (mesmos atalhos do Windows Terminal).
        KeyBinding::new("ctrl-shift-t", ws::NewTab, None),
        KeyBinding::new("ctrl-shift-w", ws::CloseTab, None),
        KeyBinding::new("ctrl-tab", ws::NextTab, None),
        KeyBinding::new("ctrl-shift-tab", ws::PrevTab, None),
        KeyBinding::new("ctrl-pagedown", ws::NextTab, None),
        KeyBinding::new("ctrl-pageup", ws::PrevTab, None),
        KeyBinding::new("ctrl-shift-space", ws::ToggleProfileMenu, None),
        KeyBinding::new("ctrl-shift-o", ws::QuickConnect, None),
        KeyBinding::new("ctrl-,", ws::OpenSettings, None),
        KeyBinding::new("alt-f4", ws::Quit, None),
        // Área de transferência.
        KeyBinding::new("ctrl-c", term::CopyOrInterrupt, t),
        KeyBinding::new("ctrl-shift-c", term::Copy, t),
        KeyBinding::new("ctrl-insert", term::Copy, t),
        KeyBinding::new("ctrl-v", term::Paste, t),
        KeyBinding::new("ctrl-shift-v", term::Paste, t),
        KeyBinding::new("shift-insert", term::Paste, t),
        KeyBinding::new("ctrl-shift-a", term::SelectAll, t),
        // Rolagem.
        KeyBinding::new("shift-pageup", term::ScrollPageUp, t),
        KeyBinding::new("shift-pagedown", term::ScrollPageDown, t),
        KeyBinding::new("ctrl-shift-up", term::ScrollLineUp, t),
        KeyBinding::new("ctrl-shift-down", term::ScrollLineDown, t),
        KeyBinding::new("ctrl-shift-home", term::ScrollToTop, t),
        KeyBinding::new("ctrl-shift-end", term::ScrollToBottom, t),
        KeyBinding::new("ctrl-shift-k", term::ClearScrollback, t),
        // Tamanho da fonte.
        KeyBinding::new("ctrl-=", term::IncreaseFontSize, t),
        KeyBinding::new("ctrl-+", term::IncreaseFontSize, t),
        KeyBinding::new("ctrl-shift-=", term::IncreaseFontSize, t),
        KeyBinding::new("ctrl--", term::DecreaseFontSize, t),
        KeyBinding::new("ctrl-0", term::ResetFontSize, t),
        // macOS
        KeyBinding::new("cmd-t", ws::NewTab, None),
        KeyBinding::new("cmd-w", ws::CloseTab, None),
        KeyBinding::new("cmd-q", ws::Quit, None),
        KeyBinding::new("cmd-c", term::Copy, t),
        KeyBinding::new("cmd-v", term::Paste, t),
    ]
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let config = Config::load();

    gpui_platform::application().run(move |cx: &mut App| {
        cx.bind_keys(key_bindings());
        cx.on_action(|_: &ws::Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1024.), px(640.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Holtz Terminal".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(10.), px(12.))),
                }),
                window_decorations: Some(WindowDecorations::Client),
                window_min_size: Some(size(px(420.), px(240.))),
                app_id: Some("holtz-terminal".into()),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| Workspace::new(config, window, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
