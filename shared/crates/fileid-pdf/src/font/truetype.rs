//! Glyph to Unicode recovery from an embedded TrueType font: its `cmap` and `post` tables.

use std::collections::HashMap;

use super::glyphlist;

const MAX_ENTRIES: usize = 200_000;

#[derive(Debug, Default)]
pub struct TrueTypeMap {
    /// Text per glyph index, from the Unicode `cmap` or else from `post` glyph names.
    pub glyph_text: HashMap<u32, String>,
    /// Glyph index per character code, from a symbol (3,0) or Macintosh (1,0) `cmap`.
    pub code_glyph: HashMap<u32, u32>,
}

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn u8(&self, at: usize) -> Option<u32> {
        self.0.get(at).map(|&b| u32::from(b))
    }
    fn u16(&self, at: usize) -> Option<u32> {
        Some(self.u8(at)? << 8 | self.u8(at + 1)?)
    }
    fn u32(&self, at: usize) -> Option<u32> {
        Some(self.u16(at)? << 16 | self.u16(at + 2)?)
    }
    fn table(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        let count = self.u16(4)? as usize;
        (0..count).find_map(|i| {
            let rec = 12 + i * 16;
            if self.0.get(rec..rec + 4)? != tag {
                return None;
            }
            let start = self.u32(rec + 8)? as usize;
            let len = self.u32(rec + 12)? as usize;
            self.0.get(start..start.checked_add(len)?.min(self.0.len()))
        })
    }
}

pub fn parse(data: &[u8]) -> Option<TrueTypeMap> {
    let font = Bytes(data);
    if !matches!(font.u32(0)?, 0x0001_0000 | 0x7472_7565) {
        return None;
    }
    let mut out = TrueTypeMap::default();
    if let Some(cmap) = font.table(b"cmap") {
        read_cmap(cmap, &mut out);
    }
    if let Some(post) = font.table(b"post") {
        read_post(post, &mut out);
    }
    Some(out)
}

type Pairs = Vec<(u32, u32)>;

/// Encoding records may all point at one subtable, so the budget is shared across them.
fn cmap_pairs(cmap: &[u8]) -> (Pairs, Pairs) {
    let b = Bytes(cmap);
    let mut unicode_pairs = Pairs::new();
    let mut code_pairs = Pairs::new();
    let Some(count) = b.u16(2) else {
        return (unicode_pairs, code_pairs);
    };
    for i in 0..count as usize {
        if unicode_pairs.len() + code_pairs.len() > MAX_ENTRIES {
            break;
        }
        let (Some(platform), Some(encoding), Some(offset)) =
            (b.u16(4 + i * 8), b.u16(6 + i * 8), b.u32(8 + i * 8))
        else {
            continue;
        };
        let Some(sub) = cmap.get(offset as usize..) else {
            continue;
        };
        let mut pairs = Vec::new();
        read_subtable(sub, &mut pairs);
        match (platform, encoding) {
            (3, 1) | (3, 10) | (0, _) => unicode_pairs.extend(pairs),
            (3, 0) | (1, 0) => code_pairs.extend(pairs),
            _ => {}
        }
    }
    (unicode_pairs, code_pairs)
}

fn read_cmap(cmap: &[u8], out: &mut TrueTypeMap) {
    let (unicode_pairs, code_pairs) = cmap_pairs(cmap);
    for (unicode, gid) in unicode_pairs {
        if gid != 0
            && let Some(ch) = char::from_u32(unicode)
        {
            let slot = out.glyph_text.entry(gid).or_default();
            if slot.is_empty() || slot.chars().next().is_some_and(|c| c as u32 > unicode) {
                *slot = ch.to_string();
            }
        }
    }
    for (code, gid) in code_pairs {
        if gid != 0 {
            let code = if code >= 0xF000 { code - 0xF000 } else { code };
            out.code_glyph.entry(code).or_insert(gid);
        }
    }
}

fn read_subtable(sub: &[u8], out: &mut Vec<(u32, u32)>) {
    let b = Bytes(sub);
    match b.u16(0) {
        Some(0) => {
            for code in 0..256usize {
                if let Some(gid) = b.u8(6 + code) {
                    out.push((code as u32, gid));
                }
            }
        }
        Some(4) => {
            let Some(seg_x2) = b.u16(6) else { return };
            let segs = seg_x2 as usize / 2;
            let ends = 14;
            let starts = ends + segs * 2 + 2;
            let deltas = starts + segs * 2;
            let ranges = deltas + segs * 2;
            for s in 0..segs {
                let (Some(end), Some(start), Some(delta), Some(range)) = (
                    b.u16(ends + s * 2),
                    b.u16(starts + s * 2),
                    b.u16(deltas + s * 2),
                    b.u16(ranges + s * 2),
                ) else {
                    return;
                };
                if start > end || out.len() > MAX_ENTRIES {
                    continue;
                }
                for code in start..=end.min(0xFFFE) {
                    let gid = if range == 0 {
                        (code + delta) & 0xFFFF
                    } else {
                        let at = ranges + s * 2 + range as usize + (code - start) as usize * 2;
                        match b.u16(at) {
                            Some(0) | None => 0,
                            Some(g) => (g + delta) & 0xFFFF,
                        }
                    };
                    out.push((code, gid));
                }
            }
        }
        Some(6) => {
            let (Some(first), Some(n)) = (b.u16(6), b.u16(8)) else {
                return;
            };
            for k in 0..n {
                if let Some(gid) = b.u16(10 + k as usize * 2) {
                    out.push((first + k, gid));
                }
            }
        }
        Some(12) => {
            let Some(groups) = b.u32(12) else { return };
            for g in 0..groups as usize {
                let at = 16 + g * 12;
                let (Some(start), Some(end), Some(gid)) = (b.u32(at), b.u32(at + 4), b.u32(at + 8))
                else {
                    return;
                };
                if end < start
                    || end - start > 0x10FFFF
                    || gid.checked_add(end - start).is_none()
                    || out.len() > MAX_ENTRIES
                {
                    continue;
                }
                for k in 0..=(end - start) {
                    out.push((start + k, gid + k));
                }
            }
        }
        _ => {}
    }
}

fn read_post(post: &[u8], out: &mut TrueTypeMap) {
    let b = Bytes(post);
    if b.u32(0) != Some(0x0002_0000) {
        return;
    }
    let Some(n) = b.u16(32) else { return };
    let mut names: Vec<String> = Vec::new();
    let mut pos = 34 + n as usize * 2;
    while pos < post.len() && names.len() < MAX_ENTRIES {
        let len = post[pos] as usize;
        let Some(raw) = post.get(pos + 1..pos + 1 + len) else {
            break;
        };
        names.push(String::from_utf8_lossy(raw).into_owned());
        pos += 1 + len;
    }
    for gid in 0..n {
        let Some(index) = b.u16(34 + gid as usize * 2) else {
            return;
        };
        if index < 258 {
            continue;
        }
        let Some(name) = names.get(index as usize - 258) else {
            continue;
        };
        if let Some(text) = glyphlist::lookup(name) {
            out.glyph_text.entry(gid).or_insert(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::testkit::{
        be16, cmap_table as cmap, format4_subtable as format4, truetype_font as font,
    };

    #[test]
    fn unicode_cmap_is_inverted_to_glyph_text() {
        let data = font(&[(b"cmap", cmap(3, 1, &format4(0x41, 0x43, 5)))]);
        let map = parse(&data).unwrap();
        assert_eq!(map.glyph_text.get(&5).map(String::as_str), Some("A"));
        assert_eq!(map.glyph_text.get(&7).map(String::as_str), Some("C"));
        assert_eq!(map.glyph_text.get(&8), None);
    }

    #[test]
    fn symbol_cmap_maps_codes_to_glyphs_after_removing_the_f000_offset() {
        let data = font(&[(b"cmap", cmap(3, 0, &format4(0xF020, 0xF022, 3)))]);
        let map = parse(&data).unwrap();
        assert_eq!(map.code_glyph.get(&0x20), Some(&3));
        assert_eq!(map.code_glyph.get(&0x22), Some(&5));
    }

    #[test]
    fn post_names_go_through_the_glyph_list() {
        let mut post = vec![0, 2, 0, 0];
        post.extend([0u8; 28]);
        post.extend(be16(2));
        post.extend(be16(0));
        post.extend(be16(258));
        post.push(4);
        post.extend(b"Euro");
        let data = font(&[(b"post", post)]);
        let map = parse(&data).unwrap();
        assert_eq!(map.glyph_text.get(&1).map(String::as_str), Some("\u{20AC}"));
    }

    #[test]
    fn many_encoding_records_sharing_one_subtable_stay_within_the_entry_budget() {
        let sub = format4(0, 0xFFFE, 1);
        let records = 3000u32;
        let mut cmap = Vec::new();
        for v in [0, records] {
            cmap.extend(be16(v));
        }
        for _ in 0..records {
            for v in [3, 1] {
                cmap.extend(be16(v));
            }
            cmap.extend((4 + records * 8).to_be_bytes());
        }
        cmap.extend_from_slice(&sub);
        let (unicode, code) = cmap_pairs(&cmap);
        assert!(unicode.len() + code.len() <= MAX_ENTRIES + 0xFFFF);
    }

    #[test]
    fn format12_group_ending_at_the_top_of_the_range_does_not_overflow() {
        let mut sub = Vec::new();
        sub.extend(be16(12));
        sub.extend([0u8; 10]);
        sub.extend(1u32.to_be_bytes());
        for v in [0xFFFF_FFF0u32, 0xFFFF_FFFF, 5] {
            sub.extend(v.to_be_bytes());
        }
        let data = font(&[(b"cmap", cmap(3, 10, &sub))]);
        assert!(parse(&data).is_some());
        let at = sub.len() - 4;
        sub[at..].copy_from_slice(&0xFFFF_FFF8u32.to_be_bytes());
        let data = font(&[(b"cmap", cmap(3, 10, &sub))]);
        assert!(parse(&data).is_some());
    }

    #[test]
    fn damaged_fonts_do_not_panic() {
        let data = font(&[(b"cmap", cmap(3, 1, &format4(0x41, 0x43, 5)))]);
        for cut in 0..data.len() {
            let _ = parse(&data[..cut]);
        }
        assert!(parse(b"OTTO").is_none());
    }
}
