//! Font dictionaries reduced to what text extraction needs: code to Unicode and glyph advance.

mod agl_table;
pub mod cff;
mod cff_strings;
pub mod cmap;
pub mod encoding;
pub mod glyphlist;
pub mod truetype;

use std::collections::HashMap;

use crate::doc::Document;
use crate::object::{Dict, Object};
use cmap::CMap;
use encoding::BaseEncoding;

const MAX_WIDTH_ENTRIES: usize = 100_000;

/// Totals for one shown string, in thousandths of text space (before font size).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Advance {
    pub width_milli: f64,
    pub glyphs: usize,
    pub single_byte_spaces: usize,
    pub unmapped: usize,
}

#[derive(Debug)]
pub struct Font {
    layout: Layout,
    to_unicode: Option<CMap>,
}

#[derive(Debug)]
enum Layout {
    Simple {
        text: Box<[Option<char>; 256]>,
        extra: HashMap<u8, String>,
        widths: Box<[f64; 256]>,
    },
    Composite(Box<Composite>),
}

/// Glyph text read from an embedded TrueType font, used when a Type0 font has no ToUnicode map.
#[derive(Debug)]
struct EmbeddedText {
    glyph_text: HashMap<u32, String>,
    cid_to_gid: Option<Vec<u8>>,
}

impl EmbeddedText {
    fn text(&self, cid: u32) -> Option<&str> {
        let gid = match &self.cid_to_gid {
            None => cid,
            Some(map) => {
                let at = cid as usize * 2;
                let pair = map.get(at..at + 2)?;
                u32::from(u16::from_be_bytes([pair[0], pair[1]]))
            }
        };
        self.glyph_text.get(&gid).map(String::as_str)
    }
}

#[derive(Debug)]
struct Composite {
    code_map: CMap,
    unicode_codes: bool,
    embedded_text: Option<EmbeddedText>,
    collection_text: Option<&'static [u8]>,
    default_width: f64,
    widths: HashMap<u32, f64>,
    width_ranges: Vec<(u32, u32, f64)>,
}

impl Font {
    pub fn load(doc: &Document, dict: &Dict) -> Font {
        let to_unicode = load_to_unicode(doc, dict).filter(|m| !m.is_empty());
        let layout = if dict.name("Subtype") == Some(b"Type0") {
            Layout::Composite(Box::new(load_composite(doc, dict, to_unicode.is_none())))
        } else {
            load_simple(doc, dict, to_unicode.as_ref())
        };
        Font { layout, to_unicode }
    }

    pub fn decode_into(&self, bytes: &[u8], out: &mut String) -> Advance {
        let mut adv = Advance::default();
        match &self.layout {
            Layout::Simple {
                text,
                extra,
                widths,
            } => {
                for &b in bytes {
                    adv.glyphs += 1;
                    adv.width_milli += widths[usize::from(b)];
                    if b == 32 {
                        adv.single_byte_spaces += 1;
                    }
                    if let Some(s) = extra.get(&b) {
                        out.push_str(s);
                    } else if let Some(c) = text[usize::from(b)] {
                        out.push(c);
                    } else {
                        adv.unmapped += 1;
                    }
                }
            }
            Layout::Composite(c) => {
                let mut rest = bytes;
                while !rest.is_empty() {
                    let (code, len) = c.code_map.next_code(rest);
                    rest = &rest[len.min(rest.len())..];
                    adv.glyphs += 1;
                    let cid = c.code_map.cid(code).unwrap_or(code);
                    adv.width_milli += c.width_of(cid);
                    if len == 1 && code == 32 {
                        adv.single_byte_spaces += 1;
                    }
                    let collection = c.collection_text.and_then(|t| collection_char(t, cid));
                    let embedded = collection.map(|ch| ch.to_string()).or_else(|| {
                        c.embedded_text
                            .as_ref()
                            .and_then(|e| e.text(cid))
                            .map(str::to_string)
                    });
                    match self.to_unicode.as_ref().and_then(|m| m.unicode(code)) {
                        Some(s) => out.push_str(&s),
                        None if embedded.is_some() => out.push_str(&embedded.unwrap_or_default()),
                        None if c.unicode_codes => {
                            out.push(char::from_u32(code).unwrap_or('\u{FFFD}'))
                        }
                        None => adv.unmapped += 1,
                    }
                }
            }
        }
        adv
    }
}

impl Composite {
    fn width_of(&self, cid: u32) -> f64 {
        if let Some(&w) = self.widths.get(&cid) {
            return w;
        }
        self.width_ranges
            .iter()
            .find(|&&(lo, hi, _)| (lo..=hi).contains(&cid))
            .map_or(self.default_width, |&(_, _, w)| w)
    }
}

fn load_to_unicode(doc: &Document, dict: &Dict) -> Option<CMap> {
    let stream = doc.resolve(dict.get("ToUnicode")?);
    let bytes = doc.stream_data(stream.as_stream()?).ok()?;
    Some(CMap::parse(&bytes))
}

fn load_composite(doc: &Document, dict: &Dict, needs_embedded_text: bool) -> Composite {
    let encoding = doc.resolve(dict.get("Encoding").unwrap_or(&Object::Null));
    let (code_map, unicode_codes) = match &encoding {
        Object::Name(name) => (
            predefined_cmap(name),
            name.windows(4).any(|w| w == b"UCS2" || w == b"UTF1"),
        ),
        Object::Stream(stream) => (
            doc.stream_data(stream)
                .map(|b| CMap::parse(&b))
                .unwrap_or_default(),
            false,
        ),
        _ => (CMap::default(), false),
    };
    let code_map = if code_map.codespaces.is_empty() {
        with_two_byte_space(code_map)
    } else {
        code_map
    };
    let mut composite = Composite {
        code_map,
        unicode_codes,
        embedded_text: None,
        collection_text: None,
        default_width: 1000.0,
        widths: HashMap::new(),
        width_ranges: Vec::new(),
    };
    let descendant = dict
        .get("DescendantFonts")
        .map(|o| doc.resolve(o))
        .and_then(|d| d.as_array().and_then(|a| a.first().cloned()))
        .and_then(|first| doc.resolve_dict(&first));
    if let Some(descendant) = descendant {
        if needs_embedded_text && !composite.unicode_codes {
            composite.embedded_text = load_embedded_text(doc, &descendant);
            composite.collection_text = collection_table(doc, &descendant);
        }
        composite.default_width = descendant
            .get("DW")
            .map(|o| doc.resolve(o))
            .and_then(|o| o.as_f64())
            .unwrap_or(1000.0);
        if let Some(w) = descendant.get("W").map(|o| doc.resolve(o)) {
            read_cid_widths(doc, w.as_array().unwrap_or_default(), &mut composite);
        }
    }
    composite
}

fn embedded_font_bytes(doc: &Document, descriptor_owner: &Dict, key: &str) -> Option<Vec<u8>> {
    let descriptor = doc.resolve_dict(descriptor_owner.get("FontDescriptor")?)?;
    let stream = doc.resolve(descriptor.get(key)?);
    doc.stream_data(stream.as_stream()?).ok()
}

fn load_embedded_text(doc: &Document, descendant: &Dict) -> Option<EmbeddedText> {
    let font = embedded_font_bytes(doc, descendant, "FontFile2")?;
    let map = truetype::parse(&font)?;
    let cid_to_gid = match doc.resolve(descendant.get("CIDToGIDMap").unwrap_or(&Object::Null)) {
        Object::Stream(s) => Some(doc.stream_data(&s).ok()?),
        _ => None,
    };
    (!map.glyph_text.is_empty()).then_some(EmbeddedText {
        glyph_text: map.glyph_text,
        cid_to_gid,
    })
}

/// CID to UCS-2 for the four Adobe character collections, so Identity-encoded CJK fonts without a
/// ToUnicode map still yield text.
fn collection_table(doc: &Document, descendant: &Dict) -> Option<&'static [u8]> {
    let info = doc.resolve_dict(descendant.get("CIDSystemInfo")?)?;
    if doc.resolve(info.get("Registry")?).as_str()? != b"Adobe" {
        return None;
    }
    match doc.resolve(info.get("Ordering")?).as_str()? {
        b"Japan1" => Some(include_bytes!("cid/Japan1.bin")),
        b"GB1" => Some(include_bytes!("cid/GB1.bin")),
        b"CNS1" => Some(include_bytes!("cid/CNS1.bin")),
        b"Korea1" => Some(include_bytes!("cid/Korea1.bin")),
        _ => None,
    }
}

fn collection_char(table: &[u8], cid: u32) -> Option<char> {
    let at = cid as usize * 2;
    let pair = table.get(at..at + 2)?;
    match u16::from_be_bytes([pair[0], pair[1]]) {
        0 => None,
        unit => char::from_u32(u32::from(unit)),
    }
}

fn predefined_cmap(name: &[u8]) -> CMap {
    let text = if name.starts_with(b"Identity")
        || name.windows(4).any(|w| w == b"UCS2" || w == b"UTF1")
    {
        "1 begincodespacerange <0000> <FFFF> endcodespacerange"
    } else {
        "1 begincodespacerange <00> <FF> endcodespacerange 1 begincodespacerange <8000> <FFFF> endcodespacerange"
    };
    CMap::parse(text.as_bytes())
}

fn with_two_byte_space(mut map: CMap) -> CMap {
    map.codespaces.push(cmap::CodeSpace {
        lo: 0,
        hi: 0xFFFF,
        len: 2,
    });
    map
}

fn read_cid_widths(doc: &Document, entries: &[Object], out: &mut Composite) {
    let mut i = 0;
    while i < entries.len() && out.widths.len() + out.width_ranges.len() < MAX_WIDTH_ENTRIES {
        let Some(first) = doc
            .resolve(&entries[i])
            .as_i64()
            .and_then(|v| u32::try_from(v).ok())
        else {
            break;
        };
        let next = entries.get(i + 1).map(|o| doc.resolve(o));
        match next {
            Some(Object::Array(list)) => {
                for (k, w) in list.iter().enumerate() {
                    if let Some(w) = doc.resolve(w).as_f64() {
                        out.widths.insert(first.saturating_add(k as u32), w);
                    }
                }
                i += 2;
            }
            Some(last) => {
                let width = entries.get(i + 2).and_then(|o| doc.resolve(o).as_f64());
                if let (Some(last), Some(width)) =
                    (last.as_i64().and_then(|v| u32::try_from(v).ok()), width)
                {
                    out.width_ranges.push((first, last, width));
                }
                i += 3;
            }
            None => break,
        }
    }
}

fn load_simple(doc: &Document, dict: &Dict, to_unicode: Option<&CMap>) -> Layout {
    let base_font = dict
        .name("BaseFont")
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .unwrap_or_default();
    let encoding = doc.resolve(dict.get("Encoding").unwrap_or(&Object::Null));
    let (base_name, differences) = match &encoding {
        Object::Name(n) => (Some(n.clone()), None),
        Object::Dict(d) => (
            d.name("BaseEncoding").map(<[u8]>::to_vec),
            d.get("Differences").map(|o| doc.resolve(o)),
        ),
        _ => (None, None),
    };
    let named_base = base_name.as_deref().and_then(BaseEncoding::from_name);
    let base = named_base.unwrap_or_else(|| default_base(dict, &base_font));
    let table = base.table();
    let mut text: Box<[Option<char>; 256]> = Box::new([None; 256]);
    for (slot, &ch) in text.iter_mut().zip(table.iter()) {
        *slot = (ch != '\0').then_some(ch);
    }
    let mut extra = HashMap::new();
    let embedded = (to_unicode.is_none() && named_base.is_none())
        .then(|| EmbeddedSimple::load(doc, dict))
        .flatten();
    if let Some(EmbeddedSimple::Cff(cff)) = &embedded
        && builtin_encoding_applies(doc, dict)
    {
        for (code, name) in cff.encoding.iter().enumerate().take(256) {
            if let Some(mapped) = name.as_deref().and_then(glyphlist::lookup) {
                set_text(code as u8, mapped, &mut text, &mut extra);
            }
        }
    }
    if let Some(Object::Array(list)) = &differences {
        apply_differences(doc, list, &mut text, &mut extra);
    }
    if let Some(EmbeddedSimple::TrueType(map)) = &embedded {
        let symbolic = descriptor_flags(doc, dict) & 4 != 0
            && encoding.as_name().is_none()
            && !matches!(encoding, Object::Dict(_));
        for code in 0..=255u8 {
            if symbolic || text[usize::from(code)].is_none() && !extra.contains_key(&code) {
                let mapped = map
                    .code_glyph
                    .get(&u32::from(code))
                    .and_then(|gid| map.glyph_text.get(gid));
                if let Some(mapped) = mapped {
                    set_text(code, mapped.clone(), &mut text, &mut extra);
                }
            }
        }
    }
    if let Some(map) = to_unicode {
        for code in 0..=255u8 {
            if let Some(s) = map.unicode(u32::from(code)) {
                let mut chars = s.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => {
                        text[usize::from(code)] = Some(c);
                        extra.remove(&code);
                    }
                    (Some(_), Some(_)) => {
                        extra.insert(code, s);
                    }
                    _ => {}
                }
            }
        }
    }
    Layout::Simple {
        text,
        extra,
        widths: Box::new(simple_widths(doc, dict, &base_font)),
    }
}

fn default_base(dict: &Dict, base_font: &str) -> BaseEncoding {
    let embedded_type1 = dict.name("Subtype") == Some(b"Type1") && !base_font.contains('+');
    if dict.name("Subtype") == Some(b"TrueType") || !embedded_type1 {
        BaseEncoding::WinAnsi
    } else {
        BaseEncoding::Standard
    }
}

fn apply_differences(
    doc: &Document,
    list: &[Object],
    text: &mut [Option<char>; 256],
    extra: &mut HashMap<u8, String>,
) {
    let mut code = 0usize;
    for item in list {
        match doc.resolve(item) {
            Object::Int(n) => code = usize::try_from(n).unwrap_or(0),
            Object::Name(name) => {
                if code < 256 {
                    let mapped = std::str::from_utf8(&name).ok().and_then(glyphlist::lookup);
                    extra.remove(&(code as u8));
                    text[code] = None;
                    if let Some(s) = mapped {
                        set_text(code as u8, s, text, extra);
                    }
                }
                code += 1;
            }
            _ => {}
        }
    }
}

fn simple_widths(doc: &Document, dict: &Dict, base_font: &str) -> [f64; 256] {
    let missing = dict
        .get("FontDescriptor")
        .and_then(|d| doc.resolve_dict(d))
        .and_then(|d| d.get("MissingWidth").and_then(|o| doc.resolve(o).as_f64()));
    let fallback = standard_fallback_widths(base_font);
    let mut widths = fallback;
    let first = dict
        .get("FirstChar")
        .and_then(|o| doc.resolve(o).as_i64())
        .unwrap_or(0)
        .max(0) as usize;
    if let Some(list) = dict.get("Widths").map(|o| doc.resolve(o)) {
        if let Some(missing) = missing {
            widths = [missing; 256];
        }
        for (i, w) in list.as_array().unwrap_or_default().iter().enumerate() {
            if let (Some(slot), Some(w)) = (widths.get_mut(first + i), doc.resolve(w).as_f64()) {
                *slot = w;
            }
        }
    }
    widths
}

const HELVETICA_ASCII: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn standard_fallback_widths(base_font: &str) -> [f64; 256] {
    let lower = base_font.to_ascii_lowercase();
    if lower.contains("courier") || lower.contains("mono") {
        return [600.0; 256];
    }
    let mut widths = [if lower.contains("times") || lower.contains("serif") {
        480.0
    } else {
        556.0
    }; 256];
    if !lower.contains("times") {
        for (i, &w) in HELVETICA_ASCII.iter().enumerate() {
            widths[0x20 + i] = f64::from(w);
        }
    }
    widths[0x20] = if lower.contains("times") {
        250.0
    } else {
        278.0
    };
    widths
}

fn set_text(
    code: u8,
    mapped: String,
    text: &mut [Option<char>; 256],
    extra: &mut HashMap<u8, String>,
) {
    let mut chars = mapped.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            text[usize::from(code)] = Some(c);
            extra.remove(&code);
        }
        (Some(_), Some(_)) => {
            text[usize::from(code)] = None;
            extra.insert(code, mapped);
        }
        _ => {}
    }
}

enum EmbeddedSimple {
    Cff(cff::CffNames),
    TrueType(truetype::TrueTypeMap),
}

impl EmbeddedSimple {
    fn load(doc: &Document, dict: &Dict) -> Option<Self> {
        if let Some(bytes) = embedded_font_bytes(doc, dict, "FontFile3") {
            return cff::parse(&bytes).map(Self::Cff);
        }
        let bytes = embedded_font_bytes(doc, dict, "FontFile2")?;
        truetype::parse(&bytes).map(Self::TrueType)
    }
}

fn descriptor_flags(doc: &Document, dict: &Dict) -> i64 {
    dict.get("FontDescriptor")
        .and_then(|d| doc.resolve_dict(d))
        .and_then(|d| d.int("Flags"))
        .unwrap_or(0)
}

fn builtin_encoding_applies(doc: &Document, dict: &Dict) -> bool {
    let flags = descriptor_flags(doc, dict);
    flags & 4 != 0 || flags & 32 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::PdfBuilder;

    fn load(extra_objects: impl FnOnce(&mut PdfBuilder) -> String) -> Font {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [] /Count 0 >>");
        let font_dict = extra_objects(&mut b);
        let font = b.add(font_dict);
        let doc = Document::open(b.classic(cat)).unwrap();
        let object = doc.load(font).unwrap();
        Font::load(&doc, object.as_dict().unwrap())
    }

    #[test]
    fn simple_font_win_ansi_with_widths() {
        let font = load(|_| {
            "<< /Type /Font /Subtype /TrueType /BaseFont /Arial /Encoding /WinAnsiEncoding /FirstChar 65 /LastChar 66 /Widths [700 800] >>".into()
        });
        let mut out = String::new();
        let adv = font.decode_into(b"AB \xE9", &mut out);
        assert_eq!(out, "AB \u{e9}");
        assert_eq!(adv.glyphs, 4);
        assert_eq!(adv.single_byte_spaces, 1);
        assert_eq!(adv.width_milli, 700.0 + 800.0 + 278.0 + 556.0);
    }

    #[test]
    fn differences_override_the_base_encoding() {
        let font = load(|_| {
            "<< /Subtype /Type1 /BaseFont /Helvetica /Encoding << /BaseEncoding /WinAnsiEncoding /Differences [65 /fi /uni20AC /g99] >> >>".into()
        });
        let mut out = String::new();
        let adv = font.decode_into(b"ABCD", &mut out);
        assert_eq!(out, "\u{FB01}\u{20AC}D");
        assert_eq!(adv.unmapped, 1);
    }

    #[test]
    fn to_unicode_wins_and_multi_char_values_survive() {
        let font = load(|b| {
            let cmap = b.add_stream("", b"1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <41> <0058> <42> <00660069> endbfchar");
            format!("<< /Subtype /Type1 /BaseFont /ABCDEF+Custom /ToUnicode {cmap} 0 R >>")
        });
        let mut out = String::new();
        font.decode_into(b"AB", &mut out);
        assert_eq!(out, "Xfi");
    }

    #[test]
    fn type0_identity_with_to_unicode_and_cid_widths() {
        let font = load(|b| {
            let cmap = b.add_stream("", b"1 begincodespacerange <0000> <FFFF> endcodespacerange 2 beginbfchar <0001> <0048> <0002> <4E2D> endbfchar");
            let cid =
                b.add("<< /Type /Font /Subtype /CIDFontType2 /DW 900 /W [1 [500] 2 3 600] >>");
            format!(
                "<< /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {cmap} 0 R >>"
            )
        });
        let mut out = String::new();
        let adv = font.decode_into(&[0, 1, 0, 2, 0, 9], &mut out);
        assert_eq!(out, "H\u{4E2D}");
        assert_eq!(adv.unmapped, 1);
        assert_eq!(adv.width_milli, 500.0 + 600.0 + 900.0);
    }

    #[test]
    fn type0_without_to_unicode_is_counted_unmapped_but_ucs2_cmaps_decode() {
        let font =
            load(|_| "<< /Subtype /Type0 /Encoding /Identity-H /DescendantFonts [] >>".into());
        let mut out = String::new();
        assert_eq!(font.decode_into(&[0, 65], &mut out).unmapped, 1);
        let font =
            load(|_| "<< /Subtype /Type0 /Encoding /UniJIS-UCS2-H /DescendantFonts [] >>".into());
        let mut out = String::new();
        font.decode_into(&[0x30, 0x42], &mut out);
        assert_eq!(out, "\u{3042}");
    }

    #[test]
    fn standard_font_widths_are_plausible_without_a_widths_array() {
        let font = load(|_| "<< /Subtype /Type1 /BaseFont /Courier >>".into());
        let mut out = String::new();
        assert_eq!(font.decode_into(b"ab", &mut out).width_milli, 1200.0);
    }
}
