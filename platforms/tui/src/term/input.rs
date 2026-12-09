//! Keyboard input: turns the bytes a terminal sends in raw mode into key events, decoding
//! the escape sequences xterm-style terminals (and Windows' virtual-terminal input) use for
//! arrows, Home/End, PgUp/PgDn, Insert/Delete, F1-F12 and their modifier variants.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Backspace,
    Enter,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Tab,
    BackTab,
    Delete,
    Insert,
    F(u8),
    Char(char),
    Esc,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeyModifiers(u8);

impl KeyModifiers {
    pub const NONE: KeyModifiers = KeyModifiers(0);
    pub const SHIFT: KeyModifiers = KeyModifiers(1);
    pub const CONTROL: KeyModifiers = KeyModifiers(1 << 1);
    pub const ALT: KeyModifiers = KeyModifiers(1 << 2);

    pub const fn contains(self, other: KeyModifiers) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: KeyModifiers) -> KeyModifiers {
        KeyModifiers(self.0 | other.0)
    }

    /// From the xterm modifier parameter (`1 + shift + 2·alt + 4·ctrl`).
    fn from_param(param: u32) -> KeyModifiers {
        let bits = param.saturating_sub(1);
        let mut m = KeyModifiers::NONE;
        if bits & 1 != 0 {
            m = m.union(KeyModifiers::SHIFT);
        }
        if bits & 2 != 0 {
            m = m.union(KeyModifiers::ALT);
        }
        if bits & 4 != 0 {
            m = m.union(KeyModifiers::CONTROL);
        }
        m
    }
}

impl std::ops::BitOr for KeyModifiers {
    type Output = KeyModifiers;

    fn bitor(self, rhs: KeyModifiers) -> KeyModifiers {
        self.union(rhs)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
}

impl KeyEvent {
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent { code, modifiers }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Key(KeyEvent),
    Resize,
}

/// Outcome of decoding the front of the input.
#[derive(Debug, PartialEq, Eq)]
pub enum Parsed {
    /// An event and how many bytes it used.
    Event(KeyEvent, usize),
    /// Bytes that form no key (an unknown sequence, a mouse report, invalid UTF-8).
    Skip(usize),
    /// A sequence that has started but not finished.
    Incomplete,
}

fn key(code: KeyCode, modifiers: KeyModifiers, len: usize) -> Parsed {
    Parsed::Event(KeyEvent::new(code, modifiers), len)
}

/// Decodes one event from the front of `bytes`. `more` says whether further input is
/// already waiting, which is how a lone Escape is told apart from the start of a sequence.
pub fn parse(bytes: &[u8], more: bool) -> Parsed {
    let Some(&first) = bytes.first() else {
        return Parsed::Incomplete;
    };
    match first {
        0x1B => parse_escape(bytes, more),
        b'\r' => key(KeyCode::Enter, KeyModifiers::NONE, 1),
        b'\n' => key(KeyCode::Char('j'), KeyModifiers::CONTROL, 1),
        b'\t' => key(KeyCode::Tab, KeyModifiers::NONE, 1),
        0x7F => key(KeyCode::Backspace, KeyModifiers::NONE, 1),
        0 => key(KeyCode::Char(' '), KeyModifiers::CONTROL, 1),
        0x01..=0x1A => key(
            KeyCode::Char(char::from(first - 1 + b'a')),
            KeyModifiers::CONTROL,
            1,
        ),
        0x1C..=0x1F => key(
            KeyCode::Char(char::from(first - 0x1C + b'4')),
            KeyModifiers::CONTROL,
            1,
        ),
        _ => parse_char(bytes),
    }
}

fn parse_char(bytes: &[u8]) -> Parsed {
    let len = match bytes[0] {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => return Parsed::Skip(1),
    };
    if bytes.len() < len {
        return Parsed::Incomplete;
    }
    match std::str::from_utf8(&bytes[..len])
        .ok()
        .and_then(|s| s.chars().next())
    {
        Some(c) if c.is_uppercase() => key(KeyCode::Char(c), KeyModifiers::SHIFT, len),
        Some(c) => key(KeyCode::Char(c), KeyModifiers::NONE, len),
        None => Parsed::Skip(1),
    }
}

fn parse_escape(bytes: &[u8], more: bool) -> Parsed {
    let Some(&second) = bytes.get(1) else {
        return if more {
            Parsed::Incomplete
        } else {
            key(KeyCode::Esc, KeyModifiers::NONE, 1)
        };
    };
    match second {
        b'[' => parse_csi(bytes),
        b'O' => match bytes.get(2) {
            None => Parsed::Incomplete,
            Some(&b) => match ss3_key(b) {
                Some(code) => key(code, KeyModifiers::NONE, 3),
                None => Parsed::Skip(3),
            },
        },
        0x1B => key(KeyCode::Esc, KeyModifiers::NONE, 2),
        _ => match parse(&bytes[1..], more) {
            Parsed::Event(mut event, len) => {
                event.modifiers = event.modifiers.union(KeyModifiers::ALT);
                Parsed::Event(event, len + 1)
            }
            Parsed::Skip(len) => Parsed::Skip(len + 1),
            Parsed::Incomplete => Parsed::Incomplete,
        },
    }
}

fn ss3_key(b: u8) -> Option<KeyCode> {
    Some(match b {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P'..=b'S' => KeyCode::F(1 + b - b'P'),
        _ => return None,
    })
}

fn parse_csi(bytes: &[u8]) -> Parsed {
    // ESC [ parameters (0x30-0x3F) intermediates (0x20-0x2F) final (0x40-0x7E)
    let mut end = 2;
    loop {
        match bytes.get(end) {
            None => return Parsed::Incomplete,
            Some(0x20..=0x3F) => end += 1,
            Some(0x40..=0x7E) => break,
            Some(_) => return Parsed::Skip(end),
        }
    }
    let len = end + 1;
    let params = &bytes[2..end];
    let final_byte = bytes[end];
    if params
        .first()
        .is_some_and(|b| matches!(b, b'<' | b'?' | b'>'))
    {
        return Parsed::Skip(len);
    }
    let mut numbers = [0u32; 4];
    let mut count = 0;
    for part in params.split(|&b| b == b';') {
        if count == numbers.len() {
            break;
        }
        let digits = part.split(|&b| b == b':').next().unwrap_or(&[]);
        numbers[count] = digits.iter().fold(0u32, |n, &d| {
            if d.is_ascii_digit() {
                n.saturating_mul(10).saturating_add(u32::from(d - b'0'))
            } else {
                n
            }
        });
        count += 1;
    }
    let modifiers = if count >= 2 {
        KeyModifiers::from_param(numbers[1])
    } else {
        KeyModifiers::NONE
    };
    let code = match final_byte {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'P'..=b'S' => KeyCode::F(1 + final_byte - b'P'),
        b'Z' => {
            return key(KeyCode::BackTab, modifiers.union(KeyModifiers::SHIFT), len);
        }
        b'~' => match numbers[0] {
            1 | 7 => KeyCode::Home,
            2 => KeyCode::Insert,
            3 => KeyCode::Delete,
            4 | 8 => KeyCode::End,
            5 => KeyCode::PageUp,
            6 => KeyCode::PageDown,
            n @ 11..=15 => KeyCode::F((n - 10) as u8),
            n @ 17..=21 => KeyCode::F((n - 11) as u8),
            n @ 23..=24 => KeyCode::F((n - 12) as u8),
            _ => return Parsed::Skip(len),
        },
        _ => return Parsed::Skip(len),
    };
    key(code, modifiers, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(bytes: &[u8]) -> (KeyCode, KeyModifiers) {
        match parse(bytes, false) {
            Parsed::Event(e, len) => {
                assert_eq!(len, bytes.len(), "{bytes:?}");
                (e.code, e.modifiers)
            }
            other => panic!("{bytes:?} -> {other:?}"),
        }
    }

    #[test]
    fn decodes_plain_and_control_keys() {
        use KeyCode::*;
        let none = KeyModifiers::NONE;
        let ctrl = KeyModifiers::CONTROL;
        assert_eq!(one(b"q"), (Char('q'), none));
        assert_eq!(one(b"Q"), (Char('Q'), KeyModifiers::SHIFT));
        assert_eq!(one("é".as_bytes()), (Char('é'), none));
        assert_eq!(one(b"\r"), (Enter, none));
        assert_eq!(one(b"\t"), (Tab, none));
        assert_eq!(one(b"\x7f"), (Backspace, none));
        assert_eq!(one(b"\x03"), (Char('c'), ctrl));
        assert_eq!(one(b"\x1b"), (Esc, none));
        assert_eq!(one(b"\x1bq"), (Char('q'), KeyModifiers::ALT));
    }

    #[test]
    fn decodes_escape_sequences() {
        use KeyCode::*;
        let none = KeyModifiers::NONE;
        assert_eq!(one(b"\x1b[A"), (Up, none));
        assert_eq!(one(b"\x1bOB"), (Down, none));
        assert_eq!(one(b"\x1b[H"), (Home, none));
        assert_eq!(one(b"\x1b[4~"), (End, none));
        assert_eq!(one(b"\x1b[5~"), (PageUp, none));
        assert_eq!(one(b"\x1b[6~"), (PageDown, none));
        assert_eq!(one(b"\x1bOP"), (F(1), none));
        assert_eq!(one(b"\x1b[24~"), (F(12), none));
        assert_eq!(one(b"\x1b[Z"), (BackTab, KeyModifiers::SHIFT));
        assert_eq!(one(b"\x1b[1;5C"), (Right, KeyModifiers::CONTROL));
        assert_eq!(
            one(b"\x1b[1;4D"),
            (Left, KeyModifiers::SHIFT | KeyModifiers::ALT)
        );
        assert_eq!(parse(b"\x1b[<0;3;4M", false), Parsed::Skip(9));
    }

    #[test]
    fn waits_for_the_rest_of_a_sequence() {
        assert_eq!(parse(b"\x1b", true), Parsed::Incomplete);
        assert_eq!(parse(b"\x1b[", false), Parsed::Incomplete);
        assert_eq!(parse(b"\x1b[1;5", false), Parsed::Incomplete);
        assert_eq!(parse(&"é".as_bytes()[..1], false), Parsed::Incomplete);
    }
}
