#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod keys;
mod panes;
mod settings;
mod shortcuts;
mod ssh_keys;
mod terminal;
mod text_field;
mod ui;
mod workspace;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions,
    point, prelude::*, px, size,
};

use crate::config::Config;
use crate::workspace::{self as ws, Workspace};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let config = Config::load();

    gpui_platform::application().run(move |cx: &mut App| {
        shortcuts::apply(&config.shortcuts, cx);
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
