//! Glyph names and the built-in encoding of an embedded CFF font (Adobe Technical Note 5176).

use super::cff_strings::STANDARD_STRINGS;

const MAX_GLYPHS: usize = 65_535;

/// Glyph names by glyph index and the font's own code to glyph-name table.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CffNames {
    pub glyph_names: Vec<String>,
    pub encoding: Vec<Option<String>>,
    pub cid_keyed: bool,
}

struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    fn u8(&self, at: usize) -> Option<usize> {
        self.data.get(at).map(|&b| usize::from(b))
    }

    fn u16(&self, at: usize) -> Option<usize> {
        Some(self.u8(at)? << 8 | self.u8(at + 1)?)
    }

    fn uint(&self, at: usize, size: usize) -> Option<usize> {
        (0..size).try_fold(0usize, |acc, i| Some(acc << 8 | self.u8(at + i)?))
    }

    /// Returns the object byte ranges of the INDEX at `at` and the offset just past it.
    fn index(&self, at: usize) -> Option<(Vec<(usize, usize)>, usize)> {
        let count = self.u16(at)?;
        if count == 0 {
            return Some((Vec::new(), at + 2));
        }
        let size = self.u8(at + 2)?;
        if !(1..=4).contains(&size) {
            return None;
        }
        let offsets_at = at + 3;
        let base = offsets_at + (count + 1) * size - 1;
        let mut items = Vec::with_capacity(count.min(MAX_GLYPHS));
        let mut prev = self.uint(offsets_at, size)?;
        for i in 1..=count {
            let next = self.uint(offsets_at + i * size, size)?;
            if next < prev || base + next > self.data.len() {
                return None;
            }
            items.push((base + prev, base + next));
            prev = next;
        }
        Some((items, base + prev))
    }
}

fn parse_dict(bytes: &[u8]) -> Vec<(u16, Vec<f64>)> {
    let mut out = Vec::new();
    let mut operands: Vec<f64> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        i += 1;
        match b0 {
            0..=21 => {
                let op = if b0 == 12 {
                    let b1 = bytes.get(i).copied().unwrap_or(0);
                    i += 1;
                    0x0C00 | u16::from(b1)
                } else {
                    u16::from(b0)
                };
                out.push((op, std::mem::take(&mut operands)));
            }
            28 => {
                if i + 2 > bytes.len() {
                    break;
                }
                operands.push(f64::from(i16::from_be_bytes([bytes[i], bytes[i + 1]])));
                i += 2;
            }
            29 => {
                if i + 4 > bytes.len() {
                    break;
                }
                let v = i32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
                operands.push(f64::from(v));
                i += 4;
            }
            30 => {
                let mut text = String::new();
                'nibbles: while i < bytes.len() {
                    let b = bytes[i];
                    i += 1;
                    for nibble in [b >> 4, b & 15] {
                        match nibble {
                            0..=9 => text.push(char::from(b'0' + nibble)),
                            10 => text.push('.'),
                            11 => text.push('E'),
                            12 => text.push_str("E-"),
                            14 => text.push('-'),
                            15 => break 'nibbles,
                            _ => {}
                        }
                    }
                }
                operands.push(text.parse().unwrap_or(0.0));
            }
            32..=246 => operands.push(f64::from(b0) - 139.0),
            247..=250 => {
                let b1 = f64::from(bytes.get(i).copied().unwrap_or(0));
                i += 1;
                operands.push((f64::from(b0) - 247.0) * 256.0 + b1 + 108.0);
            }
            251..=254 => {
                let b1 = f64::from(bytes.get(i).copied().unwrap_or(0));
                i += 1;
                operands.push(-(f64::from(b0) - 251.0) * 256.0 - b1 - 108.0);
            }
            _ => {}
        }
        if operands.len() > 64 {
            operands.clear();
        }
    }
    out
}

fn dict_int(dict: &[(u16, Vec<f64>)], op: u16) -> Option<usize> {
    let v = *dict.iter().find(|(o, _)| *o == op)?.1.first()?;
    (v >= 0.0 && v < f64::from(u32::MAX)).then_some(v as usize)
}

fn standard_encoding_sid(code: usize) -> Option<usize> {
    const RUNS: [(usize, usize, usize); 14] = [
        (32, 126, 1),
        (161, 175, 96),
        (177, 180, 111),
        (182, 189, 115),
        (191, 191, 123),
        (193, 200, 124),
        (202, 203, 132),
        (205, 208, 134),
        (225, 225, 138),
        (227, 227, 139),
        (232, 235, 140),
        (241, 241, 144),
        (245, 245, 145),
        (248, 251, 146),
    ];
    RUNS.iter()
        .find(|&&(lo, hi, _)| (lo..=hi).contains(&code))
        .map(|&(lo, _, sid)| sid + code - lo)
}

/// Reads glyph names and the built-in encoding. Returns `None` for data that is not a CFF font.
pub fn parse(data: &[u8]) -> Option<CffNames> {
    let r = Reader { data };
    if r.u8(0)? != 1 {
        return None;
    }
    let header = r.u8(2)?;
    let (_names, after_names) = r.index(header)?;
    let (top_dicts, after_top) = r.index(after_names)?;
    let (strings, _) = r.index(after_top)?;
    let &(top_start, top_end) = top_dicts.first()?;
    let top = parse_dict(data.get(top_start..top_end)?);
    let cid_keyed = top.iter().any(|(op, _)| *op == 0x0C1E);
    let (glyphs, _) = r.index(dict_int(&top, 17)?)?;
    let count = glyphs.len().min(MAX_GLYPHS);
    if cid_keyed {
        return Some(CffNames {
            glyph_names: Vec::new(),
            encoding: Vec::new(),
            cid_keyed,
        });
    }
    let sid_name = |sid: usize| -> String {
        if sid < STANDARD_STRINGS.len() {
            return STANDARD_STRINGS[sid].to_string();
        }
        strings
            .get(sid - STANDARD_STRINGS.len())
            .and_then(|&(s, e)| data.get(s..e))
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default()
    };
    let sids = charset_sids(&r, dict_int(&top, 15).unwrap_or(0), count)?;
    let glyph_names: Vec<String> = sids.iter().map(|&s| sid_name(s)).collect();
    let encoding = match dict_int(&top, 16).unwrap_or(0) {
        0 => (0..256)
            .map(|code| standard_encoding_sid(code).map(sid_name))
            .collect(),
        1 => vec![None; 256],
        at => custom_encoding(&r, at, &glyph_names, &sid_name)?,
    };
    Some(CffNames {
        glyph_names,
        encoding,
        cid_keyed,
    })
}

fn charset_sids(r: &Reader, at: usize, count: usize) -> Option<Vec<usize>> {
    if at <= 2 {
        return Some(match at {
            0 => (0..count).collect(),
            _ => vec![0; count],
        });
    }
    let mut sids = vec![0usize];
    let format = r.u8(at)?;
    let mut pos = at + 1;
    match format {
        0 => {
            while sids.len() < count {
                sids.push(r.u16(pos)?);
                pos += 2;
            }
        }
        1 | 2 => {
            while sids.len() < count {
                let first = r.u16(pos)?;
                let left = if format == 1 {
                    pos += 3;
                    r.u8(pos - 1)?
                } else {
                    pos += 4;
                    r.u16(pos - 2)?
                };
                for k in 0..=left {
                    if sids.len() >= count {
                        break;
                    }
                    sids.push(first + k);
                }
            }
        }
        _ => return None,
    }
    Some(sids)
}

fn custom_encoding(
    r: &Reader,
    at: usize,
    glyph_names: &[String],
    sid_name: &dyn Fn(usize) -> String,
) -> Option<Vec<Option<String>>> {
    let format = r.u8(at)?;
    let mut table: Vec<Option<String>> = vec![None; 256];
    let mut pos = at + 1;
    let mut gid = 1usize;
    match format & 0x7F {
        0 => {
            let n = r.u8(pos)?;
            pos += 1;
            for _ in 0..n {
                let code = r.u8(pos)?;
                pos += 1;
                table[code] = glyph_names.get(gid).cloned();
                gid += 1;
            }
        }
        1 => {
            let n = r.u8(pos)?;
            pos += 1;
            for _ in 0..n {
                let first = r.u8(pos)?;
                let left = r.u8(pos + 1)?;
                pos += 2;
                for k in 0..=left {
                    if first + k < 256 {
                        table[first + k] = glyph_names.get(gid).cloned();
                    }
                    gid += 1;
                }
            }
        }
        _ => return None,
    }
    if format & 0x80 != 0 {
        let n = r.u8(pos)?;
        pos += 1;
        for _ in 0..n {
            let code = r.u8(pos)?;
            let sid = r.u16(pos + 1)?;
            pos += 3;
            table[code] = Some(sid_name(sid));
        }
    }
    Some(table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::cff_font as font;

    #[test]
    fn reads_names_and_a_custom_encoding() {
        let data = font(true);
        let cff = parse(&data).unwrap();
        assert_eq!(cff.glyph_names, [".notdef", "A", "x1"]);
        assert_eq!(cff.encoding[200].as_deref(), Some("A"));
        assert_eq!(cff.encoding[7].as_deref(), Some("x1"));
        assert_eq!(cff.encoding[65], None);
    }

    #[test]
    fn the_standard_encoding_maps_codes_to_standard_names() {
        let data = font(false);
        let cff = parse(&data).unwrap();
        assert_eq!(cff.encoding[65].as_deref(), Some("A"));
        assert_eq!(cff.encoding[0xAE].as_deref(), Some("fi"));
        assert_eq!(cff.encoding[0xFB].as_deref(), Some("germandbls"));
        assert_eq!(cff.encoding[1], None);
    }

    #[test]
    fn truncated_and_random_data_is_none_not_a_panic() {
        let data = font(true);
        for cut in 0..data.len() {
            let _ = parse(&data[..cut]);
        }
        assert_eq!(parse(b"not a font"), None);
    }
}
