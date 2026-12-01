//! Rebuilds an object map by scanning the whole file when the xref data is missing or wrong.

use crate::error::{PdfError, Result};
use crate::lexer::{Lexer, Token, is_whitespace};
use crate::limits::Limits;
use crate::object::{Dict, Object, Parser, find, parse_indirect};
use crate::xref::{XrefEntry, XrefMap};

pub struct Recovered {
    pub entries: XrefMap,
    pub trailer: Dict,
    pub object_streams: Vec<u32>,
}

pub fn scan(data: &[u8], limits: &Limits) -> Result<Recovered> {
    let mut entries = XrefMap::new();
    let mut trailer = Dict::default();
    let mut catalog: Option<(u32, u16)> = None;
    let mut object_streams = Vec::new();
    let mut pos = 0usize;
    let direct_length = |d: &Dict| d.int("Length").and_then(|v| usize::try_from(v).ok());
    while let Some(rel) = find(&data[pos..], b"obj") {
        let at = pos + rel;
        pos = at + 3;
        let Some((start, num, generation)) = header_before(data, at) else {
            continue;
        };
        if entries.len() >= limits.max_objects {
            return Err(PdfError::LimitExceeded("recovered objects"));
        }
        let Ok(indirect) = parse_indirect(data, start, limits.max_object_depth, &direct_length)
        else {
            continue;
        };
        entries.insert(
            num,
            XrefEntry::Offset {
                offset: start,
                generation,
            },
        );
        if let Some(dict) = indirect.object.as_dict() {
            match dict.name("Type") {
                Some(b"Catalog") => catalog = Some((num, generation)),
                Some(b"ObjStm") => object_streams.push(num),
                Some(b"XRef") if dict.contains("Root") => merge_trailer(&mut trailer, dict),
                _ => {}
            }
        }
        if let Some(stream) = indirect.object.as_stream() {
            pos = pos.max(stream.end);
        }
    }
    collect_trailers(data, limits, &mut trailer);
    if !trailer.contains("Root")
        && let Some((num, generation)) = catalog
    {
        trailer.insert(b"Root".to_vec(), Object::Ref(num, generation));
    }
    if !trailer.contains("Root") {
        return Err(PdfError::Malformed("no document catalog found"));
    }
    Ok(Recovered {
        entries,
        trailer,
        object_streams,
    })
}

fn merge_trailer(into: &mut Dict, from: &Dict) {
    for (key, value) in from.iter() {
        into.insert(key.to_vec(), value.clone());
    }
}

fn collect_trailers(data: &[u8], limits: &Limits, trailer: &mut Dict) {
    let mut pos = 0;
    while let Some(rel) = find(&data[pos..], b"trailer") {
        pos += rel + 7;
        if let Ok(Object::Dict(dict)) =
            Parser::new(data, pos, limits.max_object_depth).parse_object()
            && dict.contains("Root")
        {
            merge_trailer(trailer, &dict);
        }
    }
}

/// Reads `num gen` immediately before the `obj` keyword at `obj_at`.
fn header_before(data: &[u8], obj_at: usize) -> Option<(usize, u32, u16)> {
    if obj_at == 0 || !is_whitespace(data[obj_at - 1]) && !data[obj_at - 1].is_ascii_digit() {
        return None;
    }
    let mut i = obj_at;
    while i > 0 && is_whitespace(data[i - 1]) {
        i -= 1;
    }
    let gen_end = i;
    while i > 0 && data[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == gen_end {
        return None;
    }
    let gen_start = i;
    let mut j = i;
    while j > 0 && is_whitespace(data[j - 1]) {
        j -= 1;
    }
    if j == i {
        return None;
    }
    let num_end = j;
    while j > 0 && data[j - 1].is_ascii_digit() {
        j -= 1;
    }
    if j == num_end {
        return None;
    }
    let num = std::str::from_utf8(&data[j..num_end])
        .ok()?
        .parse::<u32>()
        .ok()?;
    let generation = std::str::from_utf8(&data[gen_start..gen_end])
        .ok()?
        .parse::<u32>()
        .ok()?;
    let mut probe = Lexer::at(data, j);
    matches!(probe.next_token(), Ok(Token::Int(_))).then_some((
        j,
        num,
        u16::try_from(generation).unwrap_or(0),
    ))
}

/// Maps object numbers packed inside object streams that the direct scan did not already define.
pub fn add_stream_members(
    entries: &mut XrefMap,
    stream_num: u32,
    members: impl Iterator<Item = (u32, usize)>,
) {
    for (num, index) in members {
        entries.entry(num).or_insert(XrefEntry::InStream {
            stream: stream_num,
            index: index as u32,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::text_pdf;

    #[test]
    fn finds_objects_without_any_xref() {
        let pdf = text_pdf(&["hello"]);
        let cut = find(&pdf, b"xref").unwrap();
        let got = scan(&pdf[..cut], &Limits::default()).unwrap();
        assert!(got.trailer.get("Root").is_some());
        assert!(got.entries.len() >= 5);
    }

    #[test]
    fn catalog_is_found_when_the_trailer_is_gone() {
        let pdf = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] >>\nendobj\n";
        let got = scan(pdf, &Limits::default()).unwrap();
        assert_eq!(got.trailer.get("Root"), Some(&Object::Ref(1, 0)));
    }

    #[test]
    fn later_definitions_replace_earlier_ones() {
        let pdf = b"1 0 obj\n(old)\nendobj\n1 0 obj\n(new)\nendobj\n2 0 obj\n<< /Type /Catalog >>\nendobj\n";
        let got = scan(pdf, &Limits::default()).unwrap();
        let XrefEntry::Offset { offset, .. } = got.entries[&1] else {
            panic!("expected offset")
        };
        assert_eq!(offset, 21);
    }

    #[test]
    fn no_catalog_is_an_error() {
        assert!(scan(b"1 0 obj\n(x)\nendobj", &Limits::default()).is_err());
        assert!(scan(b"", &Limits::default()).is_err());
    }

    #[test]
    fn obj_words_inside_streams_are_not_objects() {
        let pdf = b"1 0 obj\n<< /Length 16 >>\nstream\n9 0 obj (fake) \nendstream\nendobj\n2 0 obj\n<< /Type /Catalog >>\nendobj\n";
        let got = scan(pdf, &Limits::default()).unwrap();
        assert!(!got.entries.contains_key(&9));
    }
}
