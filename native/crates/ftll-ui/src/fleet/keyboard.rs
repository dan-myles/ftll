//! Typing on a mirror (F1): the app's keys as the USB HID usages Simlock's input socket takes
//! (`Input::Key`, a down and an up each). Characters map by the US layout, with Shift around the
//! ones it needs; Command shortcuts stay the app's.

use ftll_protocol::fleet::Input;
use rune::{Key, KeyEvent};

/// Left Shift's usage.
const SHIFT: u32 = 0xE1;

/// A character's usage on a US keyboard, and whether it needs Shift.
fn usage_of(c: char) -> Option<(u32, bool)> {
    Some(match c {
        'a'..='z' => (0x04 + (c as u32 - 'a' as u32), false),
        'A'..='Z' => (0x04 + (c as u32 - 'A' as u32), true),
        '1'..='9' => (0x1E + (c as u32 - '1' as u32), false),
        '0' => (0x27, false),
        '\n' => (0x28, false),
        '\t' => (0x2B, false),
        ' ' => (0x2C, false),
        '-' => (0x2D, false),
        '_' => (0x2D, true),
        '=' => (0x2E, false),
        '+' => (0x2E, true),
        '[' => (0x2F, false),
        '{' => (0x2F, true),
        ']' => (0x30, false),
        '}' => (0x30, true),
        '\\' => (0x31, false),
        '|' => (0x31, true),
        ';' => (0x33, false),
        ':' => (0x33, true),
        '\'' => (0x34, false),
        '"' => (0x34, true),
        '`' => (0x35, false),
        '~' => (0x35, true),
        ',' => (0x36, false),
        '<' => (0x36, true),
        '.' => (0x37, false),
        '>' => (0x37, true),
        '/' => (0x38, false),
        '?' => (0x38, true),
        '!' => (0x1E, true),
        '@' => (0x1F, true),
        '#' => (0x20, true),
        '$' => (0x21, true),
        '%' => (0x22, true),
        '^' => (0x23, true),
        '&' => (0x24, true),
        '*' => (0x25, true),
        '(' => (0x26, true),
        ')' => (0x27, true),
        _ => return None,
    })
}

/// A named key's usage.
fn named(key: &Key) -> Option<u32> {
    Some(match key {
        Key::Enter => 0x28,
        Key::Escape => 0x29,
        Key::Backspace => 0x2A,
        Key::Tab => 0x2B,
        Key::Delete => 0x4C,
        Key::Right => 0x4F,
        Key::Left => 0x50,
        Key::Down => 0x51,
        Key::Up => 0x52,
        Key::Home => 0x4A,
        Key::End => 0x4D,
        Key::PageUp => 0x4B,
        Key::PageDown => 0x4E,
        _ => return None,
    })
}

fn tap(usage: u32, shift: bool, out: &mut Vec<Input>) {
    if shift {
        out.push(Input::Key {
            down: true,
            usage: SHIFT,
        });
    }
    out.push(Input::Key { down: true, usage });
    out.push(Input::Key { down: false, usage });
    if shift {
        out.push(Input::Key {
            down: false,
            usage: SHIFT,
        });
    }
}

/// What a key press sends the device, in order; empty for a key the app keeps (Command
/// shortcuts) or one a US keyboard can't type.
pub fn inputs(event: &KeyEvent) -> Vec<Input> {
    let mut out = Vec::new();
    match &event.key {
        Key::Text(text) if !event.mods.cmd => {
            for c in text.chars() {
                if let Some((usage, shift)) = usage_of(c) {
                    tap(usage, shift, &mut out);
                }
            }
        }
        key => {
            if let Some(usage) = named(key) {
                tap(usage, event.mods.shift, &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn press(key: Key) -> Vec<Input> {
        inputs(&KeyEvent {
            key,
            mods: Mods::default(),
        })
    }

    #[test]
    fn keys_become_the_usages_a_us_keyboard_sends() {
        assert_eq!(
            press(Key::Text("a".into())),
            [
                Input::Key {
                    down: true,
                    usage: 0x04
                },
                Input::Key {
                    down: false,
                    usage: 0x04
                }
            ]
        );
        // Capitals and symbols hold Shift around the key.
        assert_eq!(
            press(Key::Text("?".into())),
            [
                Input::Key {
                    down: true,
                    usage: SHIFT
                },
                Input::Key {
                    down: true,
                    usage: 0x38
                },
                Input::Key {
                    down: false,
                    usage: 0x38
                },
                Input::Key {
                    down: false,
                    usage: SHIFT
                },
            ]
        );
        assert_eq!(
            press(Key::Enter)[0],
            Input::Key {
                down: true,
                usage: 0x28
            }
        );
        // A pasted run types each character in order.
        assert_eq!(press(Key::Text("hi".into())).len(), 4);
        // Command shortcuts stay the app's, and what a US keyboard can't type is left out.
        let cmd = KeyEvent {
            key: Key::Text("c".into()),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
        };
        assert!(inputs(&cmd).is_empty());
        assert!(press(Key::Text("é".into())).is_empty());
    }
}
