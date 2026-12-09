//! Keys, pastes and the mouse as the bytes a program reads: xterm's encodings.
//!
//! Rune reports the platform's shortcut modifier as `cmd` (⌘ on macOS, Ctrl elsewhere) and the
//! Control key itself as `ctrl`; a key typed with ⌘ arrives as `Key::Command`. Control
//! characters come from `ctrl`, so ⌘ keeps the app's shortcuts on macOS. Elsewhere Ctrl is both,
//! and goes to the program unless it is one of the terminal's own chords (with Shift, by
//! convention, for copy and paste).

use rune::{Key, KeyEvent, Mods};

use super::emulator::Modes;

/// The bytes `key` sends, or `None` when it isn't the program's.
pub fn encode(key: &KeyEvent, modes: &Modes) -> Option<Vec<u8>> {
    let m = key.mods;
    // ⌘ chords on macOS are the app's.
    if m.cmd && !m.ctrl {
        return None;
    }
    let alt = |bytes: Vec<u8>| {
        if m.alt {
            [b"\x1b".as_slice(), &bytes].concat()
        } else {
            bytes
        }
    };
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    let cursor = |letter: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[1;{modifier}{}", letter as char).into_bytes()
        } else if modes.app_cursor {
            vec![0x1b, b'O', letter]
        } else {
            vec![0x1b, b'[', letter]
        }
    };
    let tilde = |code: u8| -> Vec<u8> {
        if modifier > 1 {
            format!("\x1b[{code};{modifier}~").into_bytes()
        } else {
            format!("\x1b[{code}~").into_bytes()
        }
    };
    let bytes = match &key.key {
        Key::Text(text) => {
            if m.ctrl {
                let c = single(text)?;
                alt(vec![control(c)?])
            } else {
                alt(text.as_bytes().to_vec())
            }
        }
        Key::Command(c) if m.ctrl => alt(vec![control(*c)?]),
        Key::Command(_) => return None,
        Key::Enter => alt(b"\r".to_vec()),
        Key::Backspace if m.ctrl => alt(vec![0x08]),
        Key::Backspace => alt(vec![0x7f]),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => alt(b"\t".to_vec()),
        Key::Escape => alt(vec![0x1b]),
        Key::Up => cursor(b'A'),
        Key::Down => cursor(b'B'),
        Key::Right => cursor(b'C'),
        Key::Left => cursor(b'D'),
        Key::Home => cursor(b'H'),
        Key::End => cursor(b'F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::Function(n @ 1..=4) => {
            let letter = b"PQRS"[(*n - 1) as usize];
            if modifier > 1 {
                format!("\x1b[1;{modifier}{}", letter as char).into_bytes()
            } else {
                vec![0x1b, b'O', letter]
            }
        }
        Key::Function(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][(*n - 5) as usize]),
        _ => return None,
    };
    Some(bytes)
}

fn single(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

/// The control character Ctrl+`c` types.
fn control(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    Some(match c {
        'a'..='z' => c as u8 - b'a' + 1,
        '@' | ' ' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '-' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// A paste, bracketed when the program asked for it. Bracket markers inside the text are taken
/// out, so pasted text can't end the paste early and run as typed keys.
pub fn paste(text: &str, modes: &Modes) -> Vec<u8> {
    // Line endings as Return sends them.
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if modes.bracketed_paste {
        let clean = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        [b"\x1b[200~".as_slice(), clean.as_bytes(), b"\x1b[201~"].concat()
    } else {
        text.into_bytes()
    }
}

/// A mouse button for reporting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    /// Motion with no button down.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Press,
    Release,
    Motion,
}

/// A mouse report for cell (`col`, `row`), zero-based, in SGR form when the program asked for
/// it and the X10 form otherwise (which can't reach past column or row 223).
pub fn mouse(
    button: Button,
    action: Action,
    col: u16,
    row: u16,
    mods: Mods,
    modes: &Modes,
) -> Option<Vec<u8>> {
    let mut code: u16 = match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => 3,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    if action == Action::Motion {
        code += 32;
    }
    code += 4 * u16::from(mods.shift) + 8 * u16::from(mods.alt) + 16 * u16::from(mods.ctrl);
    if modes.sgr_mouse {
        let end = if action == Action::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    if action == Action::Release {
        code = (code & !3) | 3;
    }
    let (x, y) = (col + 33, row + 33);
    if x > 255 || y > 255 {
        return None;
    }
    Some(vec![0x1b, b'[', b'M', (code + 32) as u8, x as u8, y as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key: k, mods }
    }

    fn text(s: &str) -> Key {
        Key::Text(s.into())
    }

    const NONE: Mods = Mods {
        shift: false,
        cmd: false,
        alt: false,
        ctrl: false,
        logo: false,
    };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    /// Ctrl off macOS: Rune sets both.
    const CTRL_OTHER: Mods = Mods {
        ctrl: true,
        cmd: true,
        ..NONE
    };
    const CMD: Mods = Mods { cmd: true, ..NONE };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const SHIFT: Mods = Mods { shift: true, ..NONE };

    fn enc(k: Key, mods: Mods) -> Option<Vec<u8>> {
        encode(&key(k, mods), &Modes::default())
    }

    #[test]
    fn text_and_controls() {
        assert_eq!(enc(text("é"), NONE).unwrap(), "é".as_bytes());
        assert_eq!(enc(text("c"), CTRL).unwrap(), [3]);
        assert_eq!(enc(Key::Command('c'), CTRL_OTHER).unwrap(), [3]);
        assert_eq!(enc(Key::Command('c'), CMD), None, "⌘C is the app's");
        assert_eq!(enc(text("["), CTRL).unwrap(), [0x1b]);
        assert_eq!(enc(text(" "), CTRL).unwrap(), [0]);
        assert_eq!(enc(text("b"), ALT).unwrap(), b"\x1bb");
        assert_eq!(enc(Key::Enter, NONE).unwrap(), b"\r");
        assert_eq!(enc(Key::Backspace, NONE).unwrap(), [0x7f]);
        assert_eq!(enc(Key::Tab, SHIFT).unwrap(), b"\x1b[Z");
        assert_eq!(enc(Key::Escape, NONE).unwrap(), [0x1b]);
    }

    #[test]
    fn cursor_keys_follow_the_mode_and_modifiers() {
        assert_eq!(enc(Key::Up, NONE).unwrap(), b"\x1b[A");
        let app = Modes {
            app_cursor: true,
            ..Modes::default()
        };
        assert_eq!(encode(&key(Key::Up, NONE), &app).unwrap(), b"\x1bOA");
        assert_eq!(enc(Key::Right, CTRL).unwrap(), b"\x1b[1;5C");
        assert_eq!(enc(Key::Left, ALT).unwrap(), b"\x1b[1;3D");
        assert_eq!(enc(Key::Delete, NONE).unwrap(), b"\x1b[3~");
        assert_eq!(enc(Key::PageUp, SHIFT).unwrap(), b"\x1b[5;2~");
        assert_eq!(enc(Key::Function(1), NONE).unwrap(), b"\x1bOP");
        assert_eq!(enc(Key::Function(12), NONE).unwrap(), b"\x1b[24~");
    }

    #[test]
    fn pastes_are_bracketed_and_cannot_break_out() {
        let plain = Modes::default();
        assert_eq!(paste("a\nb", &plain), b"a\rb");
        let bracketed = Modes {
            bracketed_paste: true,
            ..Modes::default()
        };
        assert_eq!(
            paste("x\x1b[201~rm -rf /\n", &bracketed),
            b"\x1b[200~xrm -rf /\r\x1b[201~"
        );
    }

    #[test]
    fn mouse_reports_in_both_forms() {
        let sgr = Modes {
            sgr_mouse: true,
            ..Modes::default()
        };
        assert_eq!(
            mouse(Button::Left, Action::Press, 4, 2, NONE, &sgr).unwrap(),
            b"\x1b[<0;5;3M"
        );
        assert_eq!(
            mouse(Button::Left, Action::Release, 4, 2, NONE, &sgr).unwrap(),
            b"\x1b[<0;5;3m"
        );
        assert_eq!(
            mouse(Button::WheelUp, Action::Press, 0, 0, NONE, &sgr).unwrap(),
            b"\x1b[<64;1;1M"
        );
        assert_eq!(
            mouse(Button::Left, Action::Motion, 0, 0, NONE, &sgr).unwrap(),
            b"\x1b[<32;1;1M"
        );
        let x10 = Modes::default();
        assert_eq!(
            mouse(Button::Left, Action::Press, 0, 0, NONE, &x10).unwrap(),
            b"\x1b[M !!"
        );
        assert_eq!(
            mouse(Button::Left, Action::Release, 0, 0, NONE, &x10).unwrap(),
            b"\x1b[M#!!"
        );
        assert_eq!(mouse(Button::Left, Action::Press, 300, 0, NONE, &x10), None);
    }
}
