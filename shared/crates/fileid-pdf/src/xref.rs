//! Cross-reference tables and streams, including incremental updates and hybrid files.

use std::collections::{HashMap, HashSet};

use crate::error::{PdfError, Result};
use crate::filters::{self, Decoded};
use crate::lexer::{Lexer, Token};
use crate::limits::Limits;
use crate::object::{Dict, Object, Parser, parse_indirect, rfind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XrefEntry {
    Free,
    Offset { offset: usize, generation: u16 },
    InStream { stream: u32, index: u32 },
}

pub type XrefMap = HashMap<u32, XrefEntry>;

/// Reads the newest xref section and every older one it links to. Newer entries win.
pub fn read_chain(data: &[u8], limits: &Limits) -> Result<(XrefMap, Dict)> {
    let start = find_startxref(data).ok_or(PdfError::Malformed("no startxref"))?;
    let mut map = XrefMap::new();
    let mut trailer: Option<Dict> = None;
    let mut seen = HashSet::new();
    let mut next = Some(start);
    while let Some(offset) = next {
        if !seen.insert(offset) {
            return Err(PdfError::Malformed("xref chain loops"));
        }
        if seen.len() > 4096 {
            return Err(PdfError::LimitExceeded("xref chain length"));
        }
        let section = read_section(data, offset, limits)?;
        for (num, entry) in section.entries {
            map.entry(num).or_insert(entry);
        }
        if let Some(hybrid) = section
            .trailer
            .int("XRefStm")
            .and_then(|v| usize::try_from(v).ok())
            && seen.insert(hybrid)
            && let Ok(extra) = read_section(data, hybrid, limits)
        {
            for (num, entry) in extra.entries {
                map.entry(num).or_insert(entry);
            }
        }
        next = section
            .trailer
            .int("Prev")
            .and_then(|v| usize::try_from(v).ok());
        match &mut trailer {
            None => trailer = Some(section.trailer),
            Some(newest) => {
                for key in ["Root", "Encrypt", "Info", "ID"] {
                    if !newest.contains(key)
                        && let Some(v) = section.trailer.get(key)
                    {
                        newest.insert(key.as_bytes().to_vec(), v.clone());
                    }
                }
            }
        }
    }
    let trailer = trailer.ok_or(PdfError::Malformed("no trailer"))?;
    Ok((map, trailer))
}

fn find_startxref(data: &[u8]) -> Option<usize> {
    let tail_start = data.len().saturating_sub(2048);
    let at = tail_start + rfind(&data[tail_start..], b"startxref")?;
    match Lexer::at(data, at + 9).next_token() {
        Ok(Token::Int(v)) => usize::try_from(v).ok(),
        _ => None,
    }
}

struct Section {
    entries: Vec<(u32, XrefEntry)>,
    trailer: Dict,
}

fn read_section(data: &[u8], offset: usize, limits: &Limits) -> Result<Section> {
    if offset >= data.len() {
        return Err(PdfError::Malformed("xref offset beyond file"));
    }
    let mut lexer = Lexer::at(data, offset);
    if matches!(lexer.peek()?, Token::Keyword(b"xref")) {
        read_table(data, lexer, limits)
    } else {
        read_stream_section(data, offset, limits)
    }
}

fn read_table(data: &[u8], mut lexer: Lexer<'_>, limits: &Limits) -> Result<Section> {
    lexer.next_token()?;
    let mut entries = Vec::new();
    loop {
        match lexer.next_token()? {
            Token::Keyword(b"trailer") => break,
            Token::Int(first) => {
                let Token::Int(count) = lexer.next_token()? else {
                    return Err(PdfError::Malformed("xref subsection header"));
                };
                let count =
                    usize::try_from(count).map_err(|_| PdfError::Malformed("xref count"))?;
                if count > limits.max_objects || count > data.len() / 10 + 1 {
                    return Err(PdfError::Malformed("xref count exceeds file"));
                }
                let mut first =
                    u32::try_from(first).map_err(|_| PdfError::Malformed("xref first"))?;
                for i in 0..count {
                    let (Token::Int(offset), Token::Int(generation), Token::Keyword(kind)) = (
                        lexer.next_token()?,
                        lexer.next_token()?,
                        lexer.next_token()?,
                    ) else {
                        return Err(PdfError::Malformed("xref entry"));
                    };
                    if i == 0 && first == 1 && kind == b"f" && generation == 65535 {
                        first = 0;
                    }
                    let num = first
                        .checked_add(i as u32)
                        .ok_or(PdfError::Malformed("xref number"))?;
                    let entry = match (kind, usize::try_from(offset)) {
                        (b"n", Ok(offset)) if offset > 0 => XrefEntry::Offset {
                            offset,
                            generation: u16::try_from(generation).unwrap_or(0),
                        },
                        _ => XrefEntry::Free,
                    };
                    entries.push((num, entry));
                }
            }
            _ => return Err(PdfError::Malformed("xref table syntax")),
        }
    }
    let mut parser = Parser::new(data, lexer.pos(), limits.max_object_depth);
    let Object::Dict(trailer) = parser.parse_object()? else {
        return Err(PdfError::Malformed("trailer is not a dictionary"));
    };
    Ok(Section { entries, trailer })
}

fn read_stream_section(data: &[u8], offset: usize, limits: &Limits) -> Result<Section> {
    let direct_length = |d: &Dict| d.int("Length").and_then(|v| usize::try_from(v).ok());
    let indirect = parse_indirect(data, offset, limits.max_object_depth, &direct_length)?;
    let stream = indirect
        .object
        .as_stream()
        .ok_or(PdfError::Malformed("xref stream expected"))?;
    let dict = stream.dict.clone();
    if dict.name("Type") != Some(b"XRef") {
        return Err(PdfError::Malformed("not an xref stream"));
    }
    let chain = filters::chain_from_dict(&dict, &|o| o.clone());
    let Decoded::Data(rows) = filters::decode_chain(
        &data[stream.start..stream.end],
        &chain,
        limits.max_stream_out,
    )?
    else {
        return Err(PdfError::Malformed("xref stream filter"));
    };
    let widths = field_widths(&dict)?;
    let size = dict.int("Size").unwrap_or(0).max(0) as u64;
    let index = match dict.get("Index").and_then(Object::as_array) {
        Some(items) => items
            .iter()
            .map(|o| o.as_i64().unwrap_or(0).max(0) as u64)
            .collect(),
        None => vec![0, size],
    };
    let entries = decode_rows(&rows, widths, &index, limits.max_objects)?;
    Ok(Section {
        entries,
        trailer: dict,
    })
}

fn field_widths(dict: &Dict) -> Result<[usize; 3]> {
    let w = dict
        .get("W")
        .and_then(Object::as_array)
        .ok_or(PdfError::Malformed("xref stream /W"))?;
    let mut out = [0usize; 3];
    if w.len() < 3 {
        return Err(PdfError::Malformed("xref stream /W"));
    }
    for (slot, value) in out.iter_mut().zip(w) {
        *slot = usize::try_from(value.as_i64().unwrap_or(-1))
            .ok()
            .filter(|&n| n <= 8)
            .ok_or(PdfError::Malformed("xref stream /W"))?;
    }
    if out[1] + out[2] == 0 {
        return Err(PdfError::Malformed("xref stream /W"));
    }
    Ok(out)
}

fn decode_rows(
    rows: &[u8],
    w: [usize; 3],
    index: &[u64],
    max_objects: usize,
) -> Result<Vec<(u32, XrefEntry)>> {
    let row_len = w[0] + w[1] + w[2];
    let mut entries = Vec::new();
    let mut cursor = 0usize;
    for &[first, count] in index.as_chunks::<2>().0 {
        for i in 0..count {
            let Some(row) = rows.get(cursor..cursor + row_len) else {
                return Ok(entries);
            };
            cursor += row_len;
            if entries.len() >= max_objects {
                return Err(PdfError::LimitExceeded("xref entries"));
            }
            let field = |from: usize, len: usize| {
                row[from..from + len]
                    .iter()
                    .fold(0u64, |acc, &b| acc << 8 | u64::from(b))
            };
            let kind = if w[0] == 0 { 1 } else { field(0, w[0]) };
            let (second, third) = (field(w[0], w[1]), field(w[0] + w[1], w[2]));
            let Ok(num) = u32::try_from(first + i) else {
                continue;
            };
            let entry = match kind {
                0 => XrefEntry::Free,
                1 => match usize::try_from(second) {
                    Ok(offset) => XrefEntry::Offset {
                        offset,
                        generation: third as u16,
                    },
                    Err(_) => XrefEntry::Free,
                },
                2 => XrefEntry::InStream {
                    stream: second as u32,
                    index: third as u32,
                },
                _ => continue,
            };
            entries.push((num, entry));
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{PdfBuilder, text_pdf};

    #[test]
    fn classic_table_maps_every_object() {
        let pdf = text_pdf(&["a", "b"]);
        let (map, trailer) = read_chain(&pdf, &Limits::default()).unwrap();
        assert!(matches!(map[&1], XrefEntry::Offset { .. }));
        assert!(trailer.get("Root").is_some());
        assert!(map.len() >= 8);
    }

    #[test]
    fn xref_stream_is_read() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog >>");
        let pdf = b.with_xref_stream(cat);
        let (map, trailer) = read_chain(&pdf, &Limits::default()).unwrap();
        assert!(matches!(map[&cat], XrefEntry::Offset { .. }));
        assert_eq!(trailer.get("Root"), Some(&Object::Ref(cat, 0)));
    }

    #[test]
    fn incremental_update_newest_object_wins_and_free_entries_mask() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Marker /Old >>");
        let gone = b.add("<< /Gone true >>");
        let mut pdf = b.classic(cat);
        let first_xref = {
            let at = rfind(&pdf, b"startxref").unwrap();
            let mut lx = Lexer::at(&pdf, at + 9);
            let Ok(Token::Int(v)) = lx.next_token() else {
                panic!("no offset")
            };
            v as usize
        };
        let new_at = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Marker /New >>\nendobj\n");
        let xref_at = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n1 1\n{new_at:010} 00000 n \n2 1\n0000000000 00001 f \ntrailer\n<< /Size 3 /Root 1 0 R /Prev {first_xref} >>\nstartxref\n{xref_at}\n%%EOF\n"
            )
            .as_bytes(),
        );
        let (map, _) = read_chain(&pdf, &Limits::default()).unwrap();
        assert_eq!(
            map[&cat],
            XrefEntry::Offset {
                offset: new_at,
                generation: 0
            }
        );
        assert_eq!(map[&gone], XrefEntry::Free);
    }

    #[test]
    fn prev_loops_are_detected() {
        let pdf = b"%PDF-1.4\nxref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Prev 9 >>\nstartxref\n9\n%%EOF";
        assert_eq!(
            read_chain(pdf, &Limits::default()).unwrap_err(),
            PdfError::Malformed("xref chain loops")
        );
    }

    #[test]
    fn missing_or_wrong_startxref_is_an_error() {
        assert!(read_chain(b"%PDF-1.4\nnothing", &Limits::default()).is_err());
        assert!(read_chain(b"%PDF-1.4\nstartxref\n99999\n%%EOF", &Limits::default()).is_err());
    }

    #[test]
    fn subsection_starting_at_one_with_free_head_is_shifted() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< >>\nendobj\nxref\n1 2\n0000000000 65535 f \n0000000009 00000 n \ntrailer\n<< /Size 2 /Root 1 0 R >>\nstartxref\n30\n%%EOF";
        let (map, _) = read_chain(pdf, &Limits::default()).unwrap();
        assert_eq!(map[&0], XrefEntry::Free);
        assert!(matches!(map[&1], XrefEntry::Offset { offset: 9, .. }));
    }

    #[test]
    fn absurd_counts_are_refused() {
        let pdf = b"%PDF-1.4\nxref\n0 999999999\ntrailer\n<< >>\nstartxref\n9\n%%EOF";
        assert!(read_chain(pdf, &Limits::default()).is_err());
    }
}
