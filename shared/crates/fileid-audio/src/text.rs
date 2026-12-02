#[derive(Clone, Copy)]
pub(crate) enum Fallback {
    Utf16Be,
    ShiftJis,
}

const SJIS: &[u8] = include_bytes!("shift_jis.bin");

fn utf16(data: &[u8], little: bool) -> String {
    let (pairs, rest) = data.as_chunks::<2>();
    let mut units = pairs.iter().map(|c| {
        if little {
            u16::from_le_bytes(*c)
        } else {
            u16::from_be_bytes(*c)
        }
    });
    let mut out: String = char::decode_utf16(units.clone())
        .map(|r| r.unwrap_or('\u{fffd}'))
        .collect();
    // A dangling lead surrogate and a dangling byte are one error, not two.
    if !rest.is_empty() && !units.next_back().is_some_and(|u| (0xd800..0xdc00).contains(&u)) {
        out.push('\u{fffd}');
    }
    out
}

fn sjis_pair(lead: u8, trail: u8) -> u16 {
    let li = match lead {
        0x81..=0x9f => usize::from(lead - 0x81),
        0xe0..=0xfc => usize::from(lead - 0xe0) + 31,
        _ => return 0,
    };
    if !(0x40..=0xfc).contains(&trail) {
        return 0;
    }
    let at = (li * 189 + usize::from(trail - 0x40)) * 2;
    u16::from_le_bytes([SJIS[at], SJIS[at + 1]])
}

fn shift_jis(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        i += 1;
        match b {
            0x00..=0x80 => out.push(char::from(b)),
            0xa1..=0xdf => out.push(char::from_u32(0xff61 + u32::from(b - 0xa1)).unwrap_or('\u{fffd}')),
            0x81..=0x9f | 0xe0..=0xfc => {
                let Some(&t) = data.get(i) else {
                    out.push('\u{fffd}');
                    break;
                };
                match char::from_u32(u32::from(sjis_pair(b, t))).filter(|_| sjis_pair(b, t) != 0) {
                    Some(c) => {
                        out.push(c);
                        i += 1;
                    }
                    None => {
                        out.push('\u{fffd}');
                        if t >= 0x80 {
                            i += 1;
                        }
                    }
                }
            }
            _ => out.push('\u{fffd}'),
        }
    }
    out
}

/// Decodes like a WHATWG decoder asked to decode with a byte-order mark taking precedence.
pub(crate) fn decode(data: &[u8], fallback: Fallback) -> String {
    match data {
        [0xef, 0xbb, 0xbf, rest @ ..] => lossy_utf8(rest),
        [0xff, 0xfe, rest @ ..] => utf16(rest, true),
        [0xfe, 0xff, rest @ ..] => utf16(rest, false),
        _ => match fallback {
            Fallback::Utf16Be => utf16(data, false),
            Fallback::ShiftJis => shift_jis(data),
        },
    }
}

pub(crate) fn utf16_with_bom(data: &[u8]) -> String {
    decode(data, Fallback::Utf16Be)
}

pub(crate) fn lossy_utf8(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}
