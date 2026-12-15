//! Uma aba de terminal: o processo no PTY, o emulador (`alacritty_terminal`)
//! e a view GPUI que desenha a grade e trata teclado e mouse.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use alacritty_terminal::event::{Event as AlacEvent, EventListener, Notify, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor, Processor, Rgb};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, Font, FontFallbacks, FontFeatures, FontStyle, FontWeight,
    Hsla, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    Render, ScrollEvent, ShapedLine, SharedString, StrikethroughStyle, Task, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, actions, canvas, div, fill, point, prelude::*, px,
    rgb, size,
};

use crate::config::{Config, Profile, parse_hex};
use crate::keys;

actions!(
    terminal,
    [
        Copy,
        CopyOrInterrupt,
        Paste,
        SelectAll,
        ScrollPageUp,
        ScrollPageDown,
        ScrollLineUp,
        ScrollLineDown,
        ScrollToTop,
        ScrollToBottom,
        IncreaseFontSize,
        DecreaseFontSize,
        ResetFontSize,
        ClearScrollback,
    ]
);

pub const PADDING: f32 = 6.0;

/// Eventos que a aba envia para a janela (workspace).
pub enum TerminalEvent {
    TitleChanged,
    CloseRequested,
    Bell,
}

#[derive(Clone)]
struct Listener(mpsc::UnboundedSender<AlacEvent>);

impl EventListener for Listener {
    fn send_event(&self, event: AlacEvent) {
        let _ = self.0.unbounded_send(event);
    }
}

/// Cores do tema já convertidas.
#[derive(Clone)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    pub ansi: [Rgb; 16],
}

impl Palette {
    pub fn from_config(config: &Config) -> Palette {
        let defaults = crate::config::Theme::default();
        let get = |value: &str, fallback: &str| {
            hex_to_rgb(parse_hex(value).or_else(|| parse_hex(fallback)).unwrap_or(0))
        };
        let theme = &config.theme;
        let mut ansi = [Rgb { r: 0, g: 0, b: 0 }; 16];
        for (i, slot) in ansi.iter_mut().enumerate() {
            let value = theme.ansi.get(i).map(String::as_str).unwrap_or("");
            *slot = get(value, &defaults.ansi[i]);
        }
        Palette {
            foreground: get(&theme.foreground, &defaults.foreground),
            background: get(&theme.background, &defaults.background),
            cursor: get(&theme.cursor, &defaults.cursor),
            selection: get(&theme.selection, &defaults.selection),
            ansi,
        }
    }

    fn indexed(&self, index: usize, overrides: &alacritty_terminal::term::color::Colors) -> Rgb {
        if let Some(rgb) = overrides[index] {
            return rgb;
        }
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
                let i = index - 16;
                Rgb { r: STEPS[i / 36], g: STEPS[(i / 6) % 6], b: STEPS[i % 6] }
            }
            232..=255 => {
                let v = 8 + 10 * (index - 232) as u8;
                Rgb { r: v, g: v, b: v }
            }
            256 => self.foreground,
            257 => self.background,
            258 => self.cursor,
            // Cores "dim" (259..=266) e foreground brilhante/dim.
            259..=266 => dim(self.ansi[index - 259]),
            267 => self.foreground,
            268 => dim(self.foreground),
            _ => self.foreground,
        }
    }
}

fn hex_to_rgb(v: u32) -> Rgb {
    Rgb { r: (v >> 16) as u8, g: (v >> 8) as u8, b: v as u8 }
}

fn dim(c: Rgb) -> Rgb {
    let f = |v: u8| (v as f32 * 0.66) as u8;
    Rgb { r: f(c.r), g: f(c.g), b: f(c.b) }
}

pub fn to_hsla(c: Rgb) -> Hsla {
    rgb(((c.r as u32) << 16) | ((c.g as u32) << 8) | c.b as u32).into()
}

pub struct TerminalView {
    term: Arc<FairMutex<Term<Listener>>>,
    notifier: Option<Notifier>,
    focus_handle: FocusHandle,
    pub profile: Profile,
    title: Option<String>,
    exit_code: Option<i32>,
    exited: bool,
    palette: Palette,
    font_family: SharedString,
    base_font_size: f32,
    font_size: f32,
    line_height_factor: f32,
    /// Medidas da última pintura, usadas para converter posição do mouse.
    last_bounds: Option<Bounds<Pixels>>,
    cell_width: Pixels,
    line_height: Pixels,
    grid_size: (usize, usize),
    selecting: bool,
    scroll_remainder: f32,
    _events: Task<()>,
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TerminalView {
    pub fn new(profile: Profile, config: &Config, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = mpsc::unbounded();
        let listener = Listener(tx);
        let term_config = TermConfig {
            scrolling_history: config.scrollback,
            ..TermConfig::default()
        };
        let (cols, rows) = (80, 24);
        let term = Term::new(term_config, &TermSize::new(cols, rows), listener.clone());
        let term = Arc::new(FairMutex::new(term));

        let notifier = match spawn_pty(&profile, term.clone(), listener, cols, rows) {
            Ok(notifier) => Some(notifier),
            Err(err) => {
                let cmd = profile
                    .command()
                    .map(|(p, a)| format!("{p} {}", a.join(" ")))
                    .unwrap_or_else(|| "shell padrão".into());
                let msg = format!(
                    "\x1b[31mNão foi possível iniciar \"{}\": {err}\x1b[0m\r\nComando: {cmd}\r\n",
                    profile.name
                );
                Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new()
                    .advance(&mut *term.lock(), msg.as_bytes());
                None
            }
        };

        // Recebe eventos da thread do PTY e os aplica no thread da UI, em lotes.
        let events = cx.spawn(async move |this, cx| {
            while let Some(first) = rx.next().await {
                let mut batch = vec![first];
                while let Ok(event) = rx.try_recv() {
                    batch.push(event);
                }
                let alive = this.update(cx, |view, cx| view.handle_events(batch, cx)).is_ok();
                if !alive {
                    break;
                }
                // Limita a ~250 atualizações/s quando há muita saída.
                cx.background_executor().timer(Duration::from_millis(4)).await;
            }
        });

        let exited = notifier.is_none();
        TerminalView {
            term,
            notifier,
            focus_handle: cx.focus_handle(),
            profile,
            title: None,
            exit_code: None,
            exited,
            palette: Palette::from_config(config),
            font_family: config.font_family.clone().into(),
            base_font_size: config.font_size,
            font_size: config.font_size,
            line_height_factor: config.line_height.max(1.0),
            last_bounds: None,
            cell_width: px(8.),
            line_height: px(16.),
            grid_size: (cols, rows),
            selecting: false,
            scroll_remainder: 0.,
            _events: events,
        }
    }

    pub fn title(&self) -> String {
        match &self.title {
            Some(t) if !t.trim().is_empty() => t.clone(),
            _ => self.profile.name.clone(),
        }
    }

    pub fn has_exited(&self) -> bool {
        self.exited
    }

    fn handle_events(&mut self, events: Vec<AlacEvent>, cx: &mut Context<Self>) {
        let mut dirty = false;
        for event in events {
            match event {
                AlacEvent::Wakeup | AlacEvent::CursorBlinkingChange => dirty = true,
                AlacEvent::Title(title) => {
                    self.title = Some(title);
                    cx.emit(TerminalEvent::TitleChanged);
                }
                AlacEvent::ResetTitle => {
                    self.title = None;
                    cx.emit(TerminalEvent::TitleChanged);
                }
                AlacEvent::ClipboardStore(_, text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                AlacEvent::ClipboardLoad(_, format) => {
                    let text = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text())
                        .unwrap_or_default();
                    self.write(format(&text).into_bytes());
                }
                AlacEvent::ColorRequest(index, format) => {
                    let colors = *self.term.lock().colors();
                    let color = self.palette.indexed(index, &colors);
                    self.write(format(color).into_bytes());
                }
                AlacEvent::PtyWrite(text) => self.write(text.into_bytes()),
                AlacEvent::TextAreaSizeRequest(format) => {
                    let size = self.window_size();
                    self.write(format(size).into_bytes());
                }
                AlacEvent::Bell => cx.emit(TerminalEvent::Bell),
                AlacEvent::ChildExit(status) => self.exit_code = status.code(),
                AlacEvent::Exit => self.on_exit(cx),
                AlacEvent::MouseCursorDirty => {}
            }
        }
        if dirty {
            cx.notify();
        }
    }

    /// Processo terminou: fecha a aba se saiu com sucesso (como o
    /// `closeOnExit: graceful` do Windows Terminal); senão mostra o código e
    /// espera Enter, para que erros de SSH continuem visíveis.
    fn on_exit(&mut self, cx: &mut Context<Self>) {
        if self.exited {
            return;
        }
        self.exited = true;
        self.notifier = None;
        if self.exit_code == Some(0) {
            cx.emit(TerminalEvent::CloseRequested);
            return;
        }
        let code = self
            .exit_code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "desconhecido".into());
        let msg = format!(
            "\r\n\x1b[0;90m[processo encerrado com código {code}] Pressione Enter para fechar esta aba.\x1b[0m"
        );
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new()
            .advance(&mut *self.term.lock(), msg.as_bytes());
        cx.notify();
    }

    fn write(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        if let Some(notifier) = &self.notifier {
            notifier.notify(bytes);
        }
    }

    /// Entrada do usuário: volta para o fim do histórico e limpa a seleção.
    fn input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.write(bytes);
        cx.notify();
    }

    fn window_size(&self) -> WindowSize {
        WindowSize {
            num_lines: self.grid_size.1 as u16,
            num_cols: self.grid_size.0 as u16,
            cell_width: self.cell_width.as_f32() as u16,
            cell_height: self.line_height.as_f32() as u16,
        }
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        if (cols, rows) == self.grid_size {
            return;
        }
        self.grid_size = (cols, rows);
        self.term.lock().resize(TermSize::new(cols, rows));
        if let Some(notifier) = &self.notifier {
            let _ = notifier.0.send(Msg::Resize(self.window_size()));
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(notifier) = self.notifier.take() {
            let _ = notifier.0.send(Msg::Shutdown);
        }
    }

    fn font(&self, bold: bool, italic: bool) -> Font {
        Font {
            family: self.font_family.clone(),
            features: FontFeatures::default(),
            fallbacks: Some(FontFallbacks::from_fonts(vec![
                "Cascadia Mono".into(),
                "Consolas".into(),
                "DejaVu Sans Mono".into(),
                "Noto Sans Mono".into(),
                "Noto Color Emoji".into(),
                "Segoe UI Emoji".into(),
                "Segoe UI Symbol".into(),
            ])),
            weight: if bold { FontWeight::BOLD } else { FontWeight::NORMAL },
            style: if italic { FontStyle::Italic } else { FontStyle::Normal },
        }
    }

    // ----- Ações -----

    fn selection_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty())
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.term.lock().selection = None;
            cx.notify();
        }
    }

    /// Ctrl+C: copia se houver seleção, senão envia ^C (como no Windows Terminal).
    fn copy_or_interrupt(&mut self, _: &CopyOrInterrupt, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.term.lock().selection = None;
            cx.notify();
        } else if !self.exited {
            self.input(vec![0x03], cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        self.paste_clipboard(cx);
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.exited {
            return;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let bytes = if bracketed {
            let clean = text.replace('\x1b', "");
            format!("\x1b[200~{clean}\x1b[201~")
        } else {
            text.replace("\r\n", "\r").replace('\n', "\r")
        };
        self.input(bytes.into_bytes(), cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        let start = GridPoint::new(Line(-(term.history_size() as i32)), Column(0));
        let end = GridPoint::new(Line(term.screen_lines() as i32 - 1), term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        term.selection = Some(selection);
        drop(term);
        cx.notify();
    }

    fn scroll(&mut self, scroll: Scroll, cx: &mut Context<Self>) {
        self.term.lock().scroll_display(scroll);
        cx.notify();
    }

    fn change_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.font_size = size.clamp(6.0, 72.0);
        cx.notify();
    }

    fn clear_scrollback(&mut self, _: &ClearScrollback, _: &mut Window, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        term.grid_mut().clear_history();
        term.selection = None;
        drop(term);
        cx.notify();
    }

    // ----- Teclado -----

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.exited {
            if event.keystroke.key == "enter" {
                cx.emit(TerminalEvent::CloseRequested);
            }
            cx.stop_propagation();
            return;
        }
        let mode = *self.term.lock().mode();
        if let Some(bytes) = keys::to_esc(&event.keystroke, mode) {
            self.input(bytes, cx);
            cx.stop_propagation();
        }
    }

    // ----- Mouse -----

    fn grid_point(&self, position: Point<Pixels>) -> Option<(GridPoint, Side)> {
        let bounds = self.last_bounds?;
        let (cols, rows) = self.grid_size;
        let x = (position.x - bounds.origin.x).max(px(0.)) / self.cell_width;
        let y = (position.y - bounds.origin.y).max(px(0.)) / self.line_height;
        let col = (x as usize).min(cols.saturating_sub(1));
        let row = (y as usize).min(rows.saturating_sub(1));
        let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
        let offset = self.term.lock().grid().display_offset() as i32;
        Some((GridPoint::new(Line(row as i32 - offset), Column(col)), side))
    }

    /// O programa pediu eventos de mouse (vim, htop, tmux…)? Shift força a
    /// seleção local, como em outros terminais.
    fn mouse_reporting(&self, shift: bool) -> bool {
        !shift && self.term.lock().mode().intersects(TermMode::MOUSE_MODE)
    }

    fn report_mouse(&mut self, button: u8, position: Point<Pixels>, pressed: bool, mods: gpui::Modifiers) {
        let Some((point, _)) = self.grid_point(position) else {
            return;
        };
        let offset = self.term.lock().grid().display_offset() as i32;
        let col = point.column.0 + 1;
        let line = (point.line.0 + offset) as usize + 1;
        let mut code = button;
        if mods.shift {
            code += 4;
        }
        if mods.alt {
            code += 8;
        }
        if mods.control {
            code += 16;
        }
        let sgr = self.term.lock().mode().contains(TermMode::SGR_MOUSE);
        let bytes = if sgr {
            let suffix = if pressed { 'M' } else { 'm' };
            format!("\x1b[<{code};{col};{line}{suffix}").into_bytes()
        } else {
            if col > 222 || line > 222 {
                return;
            }
            let code = if pressed { code } else { 3 + (code & !3) };
            vec![0x1b, b'[', b'M', 32 + code, 32 + col as u8, 32 + line as u8]
        };
        self.write(bytes);
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle, cx);
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        if self.mouse_reporting(event.modifiers.shift) {
            self.report_mouse(button, event.position, true, event.modifiers);
            return;
        }
        match event.button {
            MouseButton::Left => {
                let Some((point, side)) = self.grid_point(event.position) else {
                    return;
                };
                let ty = match event.click_count {
                    2 => SelectionType::Semantic,
                    3.. => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                let mut term = self.term.lock();
                if event.click_count == 1 && event.modifiers.shift {
                    if let Some(selection) = term.selection.as_mut() {
                        selection.update(point, side);
                    }
                } else {
                    let mut selection = Selection::new(ty, point, side);
                    if ty != SelectionType::Simple {
                        selection.include_all();
                    }
                    term.selection = Some(selection);
                }
                drop(term);
                self.selecting = true;
                cx.notify();
            }
            // Botão direito: copia a seleção ou cola (padrão do Windows Terminal).
            MouseButton::Right => {
                if let Some(text) = self.selection_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.term.lock().selection = None;
                    cx.notify();
                } else {
                    self.paste_clipboard(cx);
                }
            }
            _ => {}
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting && event.dragging() {
            if let Some((point, side)) = self.grid_point(event.position) {
                if let Some(selection) = self.term.lock().selection.as_mut() {
                    selection.update(point, side);
                }
                self.autoscroll_selection(event.position);
                cx.notify();
            }
            return;
        }
        let mode = *self.term.lock().mode();
        if !self.mouse_reporting(event.modifiers.shift) {
            return;
        }
        let button = match event.pressed_button {
            Some(MouseButton::Left) => 0,
            Some(MouseButton::Middle) => 1,
            Some(MouseButton::Right) => 2,
            _ if mode.contains(TermMode::MOUSE_MOTION) => 3,
            _ => return,
        };
        if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
            self.report_mouse(32 + button, event.position, true, event.modifiers);
        }
    }

    /// Arrastar a seleção para fora da área rola o histórico.
    fn autoscroll_selection(&mut self, position: Point<Pixels>) {
        let Some(bounds) = self.last_bounds else { return };
        if position.y < bounds.top() {
            self.term.lock().scroll_display(Scroll::Delta(1));
        } else if position.y > bounds.bottom() {
            self.term.lock().scroll_display(Scroll::Delta(-1));
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.selecting = false;
            let empty = self.term.lock().selection.as_ref().is_some_and(|s| s.is_empty());
            if empty {
                self.term.lock().selection = None;
            }
            cx.notify();
            return;
        }
        if self.mouse_reporting(event.modifiers.shift) {
            let button = match event.button {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                _ => return,
            };
            self.report_mouse(button, event.position, false, event.modifiers);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(self.line_height).y;
        self.scroll_remainder += delta / self.line_height;
        let lines = self.scroll_remainder.trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_remainder -= lines as f32;
        let mode = *self.term.lock().mode();

        if self.mouse_reporting(event.modifiers.shift) {
            let button = if lines > 0 { 64 } else { 65 };
            for _ in 0..lines.unsigned_abs().min(10) {
                self.report_mouse(button, event.position, true, event.modifiers);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
            && !event.modifiers.shift
        {
            // Programas em tela alternativa (less, man) recebem setas.
            let arrow: &[u8] = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => b"\x1bOA",
                (true, false) => b"\x1b[A",
                (false, true) => b"\x1bOB",
                (false, false) => b"\x1b[B",
            };
            let bytes = arrow.repeat(lines.unsigned_abs() as usize);
            self.write(bytes);
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }
}

fn spawn_pty(
    profile: &Profile,
    term: Arc<FairMutex<Term<Listener>>>,
    listener: Listener,
    cols: usize,
    rows: usize,
) -> std::io::Result<Notifier> {
    let mut env = profile.env.clone();
    env.entry("TERM".into()).or_insert_with(|| "xterm-256color".into());
    env.entry("COLORTERM".into()).or_insert_with(|| "truecolor".into());
    env.insert("TERM_PROGRAM".into(), "holtz-terminal".into());

    let options = tty::Options {
        shell: profile.command().map(|(program, args)| tty::Shell::new(program, args)),
        working_directory: profile.cwd.clone().or_else(dirs::home_dir),
        drain_on_exit: true,
        env,
        #[cfg(windows)]
        escape_args: true,
    };
    let size = WindowSize {
        num_lines: rows as u16,
        num_cols: cols as u16,
        cell_width: 8,
        cell_height: 16,
    };
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pty = tty::new(&options, size, id)?;
    let event_loop = EventLoop::new(term, listener, pty, options.drain_on_exit, false)?;
    let channel = event_loop.channel();
    event_loop.spawn();
    Ok(Notifier(channel))
}

// ----- Input handler (texto digitado, acentos, IME) -----

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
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
        if self.exited || text.is_empty() {
            return;
        }
        // Algumas plataformas entregam Enter como texto.
        let text = text.replace('\n', "\r");
        self.input(text.into_bytes(), cx);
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
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        // Posição do cursor, para o popup do IME aparecer no lugar certo.
        let bounds = self.last_bounds?;
        let term = self.term.lock();
        let cursor = term.grid().cursor.point;
        let offset = term.grid().display_offset() as i32;
        let x = bounds.origin.x + self.cell_width * cursor.column.0 as f32;
        let y = bounds.origin.y + self.line_height * (cursor.line.0 + offset) as f32;
        Some(Bounds::new(point(x, y), size(self.cell_width, self.line_height)))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

// ----- Renderização -----

struct TextBatch {
    row: usize,
    col: usize,
    cells: usize,
    text: String,
    fg: Rgb,
    flags: Flags,
}

struct GridLayout {
    rects: Vec<(Bounds<Pixels>, Hsla)>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    cursor_rects: Vec<(Bounds<Pixels>, Hsla)>,
    cursor_text: Option<(Point<Pixels>, ShapedLine)>,
    line_height: Pixels,
}

const STYLE_FLAGS: Flags = Flags::BOLD
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::STRIKEOUT);

fn layout_grid(
    view: &Entity<TerminalView>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> GridLayout {
    // Métricas da fonte e tamanho da grade.
    let (font, font_size, factor) = {
        let v = view.read(cx);
        (v.font(false, false), px(v.font_size), v.line_height_factor)
    };
    let text_system = window.text_system().clone();
    let font_id = text_system.resolve_font(&font);
    let cell_width = text_system
        .advance(font_id, font_size, 'm')
        .map(|s| s.width)
        .unwrap_or(font_size * 0.6);
    let line_height = (font_size * factor).round();
    let cols = ((bounds.size.width / cell_width) as usize).max(2);
    let rows = ((bounds.size.height / line_height) as usize).max(1);

    let focused = view.read(cx).focus_handle.is_focused(window);
    view.update(cx, |v, _| {
        v.last_bounds = Some(bounds);
        v.cell_width = cell_width;
        v.line_height = line_height;
        v.resize(cols, rows);
    });

    let v = view.read(cx);
    let palette = v.palette.clone();
    let exited = v.exited;
    let term = v.term.lock();
    let content = term.renderable_content();
    let colors = *content.colors;
    let offset = content.display_offset as i32;
    let selection = content.selection;
    let default_bg = palette.indexed(NamedColor::Background as usize, &colors);

    let cell_origin = |row: usize, col: usize| {
        point(
            bounds.origin.x + cell_width * col as f32,
            bounds.origin.y + line_height * row as f32,
        )
    };

    let mut rects: Vec<(Bounds<Pixels>, Hsla)> = Vec::new();
    let mut last_rect: Option<(usize, usize, usize, Rgb)> = None; // row, col, cells, cor
    let mut batches: Vec<TextBatch> = Vec::new();

    let push_rect = |rects: &mut Vec<(Bounds<Pixels>, Hsla)>, r: (usize, usize, usize, Rgb)| {
        let (row, col, cells, color) = r;
        rects.push((
            Bounds::new(cell_origin(row, col), size(cell_width * cells as f32, line_height)),
            to_hsla(color),
        ));
    };

    for indexed in content.display_iter {
        let cell = indexed.cell;
        let grid_point = indexed.point;
        let row = grid_point.line.0 + offset;
        if row < 0 || row as usize >= rows {
            continue;
        }
        let row = row as usize;
        let col = grid_point.column.0;
        let flags = cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let cells = if flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };

        let mut fg = resolve_color(cell.fg, flags, true, &palette, &colors);
        let mut bg = resolve_color(cell.bg, flags, false, &palette, &colors);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if selection.is_some_and(|s| s.contains(grid_point)) {
            bg = palette.selection;
        }
        if flags.contains(Flags::HIDDEN) {
            fg = bg;
        }

        // Fundo: junta células vizinhas com a mesma cor.
        if bg != default_bg {
            match &mut last_rect {
                Some((r, c, n, color)) if *r == row && *c + *n == col && *color == bg => *n += cells,
                _ => {
                    if let Some(prev) = last_rect.take() {
                        push_rect(&mut rects, prev);
                    }
                    last_rect = Some((row, col, cells, bg));
                }
            }
        }

        // Texto: junta células vizinhas com o mesmo estilo; caracteres largos
        // ficam em lotes próprios para não desalinhar a grade.
        let style = flags & STYLE_FLAGS;
        let blank = cell.c == ' ' || cell.c == '\0';
        let has_zw = cell.zerowidth().is_some_and(|z| !z.is_empty());
        if blank && !has_zw && !style.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) {
            continue;
        }
        let push_char = |batch: &mut TextBatch| {
            batch.text.push(if cell.c == '\0' { ' ' } else { cell.c });
            if let Some(zw) = cell.zerowidth() {
                batch.text.extend(zw.iter());
            }
            batch.cells += cells;
        };
        match batches.last_mut() {
            Some(b)
                if cells == 1
                    && b.row == row
                    && b.col + b.cells == col
                    && b.fg == fg
                    && b.flags == style
                    && !b.flags.contains(Flags::WIDE_CHAR) =>
            {
                push_char(b)
            }
            _ => {
                let mut batch = TextBatch {
                    row,
                    col,
                    cells: 0,
                    text: String::new(),
                    fg,
                    flags: if cells == 2 { style | Flags::WIDE_CHAR } else { style },
                };
                push_char(&mut batch);
                batches.push(batch);
            }
        }
    }
    if let Some(prev) = last_rect.take() {
        push_rect(&mut rects, prev);
    }

    let shape = |text: String, fg: Rgb, flags: Flags, v: &TerminalView| -> ShapedLine {
        let color = to_hsla(fg);
        let underline = flags.intersects(Flags::ALL_UNDERLINES).then(|| UnderlineStyle {
            color: Some(color),
            thickness: px(1.),
            wavy: flags.contains(Flags::UNDERCURL),
        });
        let strikethrough = flags.contains(Flags::STRIKEOUT).then(|| StrikethroughStyle {
            color: Some(color),
            thickness: px(1.),
        });
        let run = TextRun {
            len: text.len(),
            font: v.font(flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC)),
            color,
            background_color: None,
            underline,
            strikethrough,
        };
        text_system.shape_line(text.into(), font_size, &[run], Some(cell_width))
    };

    let lines: Vec<_> = batches
        .into_iter()
        .map(|b| {
            let origin = cell_origin(b.row, b.col);
            (origin, shape(b.text, b.fg, b.flags, v))
        })
        .collect();

    // Cursor.
    let mut cursor_rects = Vec::new();
    let mut cursor_text = None;
    let cursor = content.cursor;
    let cursor_row = cursor.point.line.0 + offset;
    if !exited && cursor.shape != CursorShape::Hidden && cursor_row >= 0 && (cursor_row as usize) < rows {
        let row = cursor_row as usize;
        let col = cursor.point.column.0.min(cols - 1);
        let cell = &term.grid()[cursor.point];
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        let width = cell_width * if wide { 2. } else { 1. };
        let origin = cell_origin(row, col);
        let color = to_hsla(palette.indexed(NamedColor::Cursor as usize, &colors));
        let thin = px(2.);
        let cursor_shape = if focused { cursor.shape } else { CursorShape::HollowBlock };
        match cursor_shape {
            CursorShape::Block => {
                cursor_rects.push((Bounds::new(origin, size(width, line_height)), color));
                if cell.c != ' ' && cell.c != '\0' {
                    let flags = cell.flags & (Flags::BOLD | Flags::ITALIC);
                    let bg = palette.indexed(NamedColor::Background as usize, &colors);
                    cursor_text = Some((origin, shape(cell.c.to_string(), bg, flags, v)));
                }
            }
            CursorShape::Beam => {
                cursor_rects.push((Bounds::new(origin, size(thin, line_height)), color));
            }
            CursorShape::Underline => {
                let y = origin.y + line_height - thin;
                cursor_rects.push((Bounds::new(point(origin.x, y), size(width, thin)), color));
            }
            CursorShape::HollowBlock | CursorShape::Hidden => {
                let one = px(1.);
                cursor_rects.push((Bounds::new(origin, size(width, one)), color));
                cursor_rects.push((
                    Bounds::new(point(origin.x, origin.y + line_height - one), size(width, one)),
                    color,
                ));
                cursor_rects.push((Bounds::new(origin, size(one, line_height)), color));
                cursor_rects.push((
                    Bounds::new(point(origin.x + width - one, origin.y), size(one, line_height)),
                    color,
                ));
            }
        }
    }

    GridLayout { rects, lines, cursor_rects, cursor_text, line_height }
}

fn resolve_color(
    color: AnsiColor,
    flags: Flags,
    is_fg: bool,
    palette: &Palette,
    colors: &alacritty_terminal::term::color::Colors,
) -> Rgb {
    match color {
        AnsiColor::Spec(rgb) => {
            if is_fg && flags.contains(Flags::DIM) { dim(rgb) } else { rgb }
        }
        AnsiColor::Indexed(i) => {
            let mut idx = i as usize;
            // Negrito com cor básica usa a variante brilhante.
            if is_fg && flags.contains(Flags::BOLD) && idx < 8 {
                idx += 8;
            }
            let c = palette.indexed(idx, colors);
            if is_fg && flags.contains(Flags::DIM) { dim(c) } else { c }
        }
        AnsiColor::Named(named) => {
            let mut idx = named as usize;
            if is_fg {
                if flags.contains(Flags::BOLD) && idx < 8 {
                    idx += 8;
                }
                if flags.contains(Flags::DIM) {
                    return dim(palette.indexed(idx, colors));
                }
            }
            palette.indexed(idx, colors)
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let paint_view = view.clone();
        let bg = to_hsla(self.palette.background);

        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(bg)
            .p(px(PADDING))
            .cursor(gpui::CursorStyle::IBeam)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::copy_or_interrupt))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::clear_scrollback))
            .on_action(cx.listener(|v, _: &ScrollPageUp, _, cx| v.scroll(Scroll::PageUp, cx)))
            .on_action(cx.listener(|v, _: &ScrollPageDown, _, cx| v.scroll(Scroll::PageDown, cx)))
            .on_action(cx.listener(|v, _: &ScrollLineUp, _, cx| v.scroll(Scroll::Delta(1), cx)))
            .on_action(cx.listener(|v, _: &ScrollLineDown, _, cx| v.scroll(Scroll::Delta(-1), cx)))
            .on_action(cx.listener(|v, _: &ScrollToTop, _, cx| v.scroll(Scroll::Top, cx)))
            .on_action(cx.listener(|v, _: &ScrollToBottom, _, cx| v.scroll(Scroll::Bottom, cx)))
            .on_action(cx.listener(|v, _: &IncreaseFontSize, _, cx| {
                v.change_font_size(v.font_size + 1.0, cx)
            }))
            .on_action(cx.listener(|v, _: &DecreaseFontSize, _, cx| {
                v.change_font_size(v.font_size - 1.0, cx)
            }))
            .on_action(cx.listener(|v, _: &ResetFontSize, _, cx| {
                v.change_font_size(v.base_font_size, cx)
            }))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(
                canvas(
                    move |bounds, window, cx| layout_grid(&view, bounds, window, cx),
                    move |bounds, layout, window, cx| {
                        let focus = paint_view.read(cx).focus_handle.clone();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, paint_view.clone()),
                            cx,
                        );
                        for (rect, color) in layout.rects {
                            window.paint_quad(fill(rect, color));
                        }
                        for (origin, line) in &layout.lines {
                            line.paint(*origin, layout.line_height, TextAlign::Left, None, window, cx)
                                .ok();
                        }
                        for (rect, color) in layout.cursor_rects {
                            window.paint_quad(fill(rect, color));
                        }
                        if let Some((origin, line)) = &layout.cursor_text {
                            line.paint(*origin, layout.line_height, TextAlign::Left, None, window, cx)
                                .ok();
                        }
                    },
                )
                .size_full(),
            )
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        self.shutdown();
    }
}
