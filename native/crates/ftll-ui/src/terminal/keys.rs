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
