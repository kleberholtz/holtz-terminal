//! Tradução de teclas do GPUI para as sequências que o programa no PTY espera
//! (convenções do xterm).
//!
//! Texto comum (letras, acentos, IME) não passa por aqui: ele chega pelo
//! input handler do GPUI. Esta função só trata teclas especiais e
//! combinações com Ctrl/Alt; quando devolve `None`, o evento segue para o
//! input handler.

use alacritty_terminal::term::TermMode;
use gpui::Keystroke;

pub fn to_esc(ks: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let m = &ks.modifiers;
    if m.platform || m.function {
        return None;
    }
    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    // Parâmetro de modificadores do xterm: 1 + shift + 2*alt + 4*ctrl.
    let modifier = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.control as u8;

    let csi_letter = |letter: char| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        }
    };
    let csi_tilde = |n: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[{n};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let ss3_fn = |letter: char| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{letter}").into_bytes()
        } else {
            format!("\x1bO{letter}").into_bytes()
        }
    };
    let alt_prefix = |bytes: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + 1);
        if m.alt {
            out.push(0x1b);
        }
        out.extend_from_slice(bytes);
        out
    };

    let seq = match ks.key.as_str() {
        "enter" => alt_prefix(b"\r"),
        "tab" if m.shift => b"\x1b[Z".to_vec(),
        "tab" => alt_prefix(b"\t"),
        "backspace" if m.control => alt_prefix(b"\x08"),
        "backspace" => alt_prefix(b"\x7f"),
        "escape" => alt_prefix(b"\x1b"),
        "space" if m.control => alt_prefix(b"\x00"),
        "space" if m.alt => b"\x1b ".to_vec(),
        "up" => csi_letter('A'),
        "down" => csi_letter('B'),
        "right" => csi_letter('C'),
        "left" => csi_letter('D'),
        "home" => csi_letter('H'),
        "end" => csi_letter('F'),
        "insert" => csi_tilde(2),
        "delete" => csi_tilde(3),
        "pageup" => csi_tilde(5),
        "pagedown" => csi_tilde(6),
        "f1" => ss3_fn('P'),
        "f2" => ss3_fn('Q'),
        "f3" => ss3_fn('R'),
        "f4" => ss3_fn('S'),
        "f5" => csi_tilde(15),
        "f6" => csi_tilde(17),
        "f7" => csi_tilde(18),
        "f8" => csi_tilde(19),
        "f9" => csi_tilde(20),
        "f10" => csi_tilde(21),
        "f11" => csi_tilde(23),
        "f12" => csi_tilde(24),
        key => {
            let mut chars = key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            if m.control {
                // AltGr no Windows chega como Ctrl+Alt: se gerou um caractere
                // diferente da tecla (ex.: AltGr+Q = "/"), é texto.
                if m.alt
                    && let Some(typed) = &ks.key_char
                    && typed.as_str() != key
                    && !typed.chars().all(|ch| ch.is_control())
                {
                    return None;
                }
                let byte = ctrl_byte(c)?;
                alt_prefix(&[byte])
            } else if m.alt {
                let typed = ks.key_char.clone().unwrap_or_else(|| {
                    if m.shift { c.to_uppercase().collect() } else { key.to_string() }
                });
                // No macOS Option produz caracteres (ex.: ã); deixa como texto.
                if cfg!(target_os = "macos") && typed.as_str() != key {
                    return None;
                }
                let mut out = vec![0x1b];
                out.extend_from_slice(typed.as_bytes());
                out
            } else {
                return None;
            }
        }
    };
    Some(seq)
}

fn ctrl_byte(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        '@' | '2' => 0x00,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' | '~' | '`' => 0x1e,
        '_' | '-' | '7' | '/' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ks(s: &'static str) -> Keystroke {
        Keystroke::parse(s).ok().expect("keystroke válido")
    }

    #[test]
    fn control_letters() {
        assert_eq!(to_esc(&ks("ctrl-c"), TermMode::empty()), Some(vec![3]));
        assert_eq!(to_esc(&ks("ctrl-alt-d"), TermMode::empty()), Some(vec![0x1b, 4]));
    }

    #[test]
    fn arrows_respect_app_cursor() {
        assert_eq!(to_esc(&ks("up"), TermMode::empty()), Some(b"\x1b[A".to_vec()));
        assert_eq!(to_esc(&ks("up"), TermMode::APP_CURSOR), Some(b"\x1bOA".to_vec()));
        assert_eq!(to_esc(&ks("ctrl-right"), TermMode::empty()), Some(b"\x1b[1;5C".to_vec()));
    }

    #[test]
    fn plain_text_goes_to_input_handler() {
        assert_eq!(to_esc(&ks("a"), TermMode::empty()), None);
        assert_eq!(to_esc(&ks("shift-a"), TermMode::empty()), None);
    }

    #[test]
    fn special_keys() {
        assert_eq!(to_esc(&ks("enter"), TermMode::empty()), Some(b"\r".to_vec()));
        assert_eq!(to_esc(&ks("shift-tab"), TermMode::empty()), Some(b"\x1b[Z".to_vec()));
        assert_eq!(to_esc(&ks("delete"), TermMode::empty()), Some(b"\x1b[3~".to_vec()));
        assert_eq!(to_esc(&ks("f5"), TermMode::empty()), Some(b"\x1b[15~".to_vec()));
        assert_eq!(to_esc(&ks("alt-b"), TermMode::empty()), Some(b"\x1bb".to_vec()));
    }
}
