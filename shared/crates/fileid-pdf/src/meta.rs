//! Document information: the `/Info` dictionary and the XMP packet.

use crate::doc::Document;
use crate::object::Dict;
use crate::textstring;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub subject: Option<String>,
    pub keywords: Option<String>,
    pub creator: Option<String>,
    pub producer: Option<String>,
    pub created: Option<String>,
    pub modified: Option<String>,
}

pub fn read(doc: &Document) -> Metadata {
    let mut meta = Metadata::default();
    if let Some(info) = doc.trailer().get("Info").and_then(|o| doc.resolve_dict(o)) {
        let text = |key: &str| string_entry(doc, &info, key);
        meta.title = text("Title");
        meta.author = text("Author");
        meta.subject = text("Subject");
        meta.keywords = text("Keywords");
        meta.creator = text("Creator");
        meta.producer = text("Producer");
        meta.created = text("CreationDate").map(|d| normalize_date(&d));
        meta.modified = text("ModDate").map(|d| normalize_date(&d));
    }
    fill_from_xmp(doc, &mut meta);
    meta
}

fn string_entry(doc: &Document, dict: &Dict, key: &str) -> Option<String> {
    let value = doc.resolve(dict.get(key)?);
    let text = textstring::decode(value.as_str()?);
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn fill_from_xmp(doc: &Document, meta: &mut Metadata) {
    let Some(catalog) = doc.catalog() else { return };
    let Some(stream) = catalog.get("Metadata").map(|o| doc.resolve(o)) else {
        return;
    };
    let Some(stream) = stream.as_stream() else {
        return;
    };
    let Ok(bytes) = doc.stream_data(stream) else {
        return;
    };
    let xml = String::from_utf8_lossy(&bytes);
    let fill = |slot: &mut Option<String>, value: Option<String>| {
        if slot.is_none() {
            *slot = value;
        }
    };
    fill(&mut meta.title, xmp_text(&xml, "dc:title"));
    fill(&mut meta.author, xmp_text(&xml, "dc:creator"));
    fill(&mut meta.subject, xmp_text(&xml, "dc:description"));
    fill(&mut meta.created, xmp_text(&xml, "xmp:CreateDate"));
    fill(&mut meta.modified, xmp_text(&xml, "xmp:ModifyDate"));
    fill(&mut meta.creator, xmp_text(&xml, "xmp:CreatorTool"));
    fill(&mut meta.producer, xmp_text(&xml, "pdf:Producer"));
}

/// Text of the first `<rdf:li>` inside `<tag>`, or the tag's own text when it has none.
pub fn xmp_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let after_open = start + xml[start..].find('>')? + 1;
    let close = format!("</{tag}>");
    let end = after_open + xml[after_open..].find(&close)?;
    let inner = &xml[after_open..end];
    let text = match inner.find("<rdf:li") {
        Some(li) => {
            let body = li + inner[li..].find('>')? + 1;
            let stop = inner[body..].find("</rdf:li>")?;
            &inner[body..body + stop]
        }
        None => inner,
    };
    let decoded = unescape(text.trim());
    (!decoded.is_empty()).then_some(decoded)
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest.find(';').filter(|&s| s <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=semi]),
        }
        rest = &rest[semi + 1..];
    }
    out.push_str(rest);
    out
}

/// Turns `D:YYYYMMDDHHmmSS...` into `YYYY-MM-DDTHH:mm:SS`, keeping what is present. Other text is returned as is.
pub fn normalize_date(raw: &str) -> String {
    let digits: String = raw
        .trim_start_matches("D:")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.len() < 4 || !raw.starts_with("D:") {
        return raw.to_string();
    }
    let part = |from: usize, len: usize| digits.get(from..from + len);
    let mut out = digits[..4].to_string();
    for (sep, from) in [('-', 4), ('-', 6), ('T', 8), (':', 10), (':', 12)] {
        match part(from, 2) {
            Some(p) => {
                out.push(sep);
                out.push_str(p);
            }
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::PdfBuilder;

    #[test]
    fn dates_are_normalised() {
        assert_eq!(
            normalize_date("D:20240131123045+01'00'"),
            "2024-01-31T12:30:45"
        );
        assert_eq!(normalize_date("D:202401"), "2024-01");
        assert_eq!(normalize_date("yesterday"), "yesterday");
    }

    #[test]
    fn xmp_alt_and_seq_lists_yield_their_first_item() {
        let xml = "<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Q&amp;A &#233;</rdf:li></rdf:Alt></dc:title>";
        assert_eq!(xmp_text(xml, "dc:title").as_deref(), Some("Q&A \u{e9}"));
        assert_eq!(
            xmp_text(
                "<xmp:CreateDate>2024-05-01</xmp:CreateDate>",
                "xmp:CreateDate"
            )
            .as_deref(),
            Some("2024-05-01")
        );
        assert_eq!(xmp_text("<a/>", "dc:title"), None);
    }

    #[test]
    fn info_dictionary_with_utf16_title() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [] /Count 0 >>");
        let info = b
            .add("<< /Title <FEFF004800694E2D> /Author (Ann) /CreationDate (D:20200102030405Z) >>");
        let pdf = b.classic_with_trailer(cat, &format!("/Info {info} 0 R"));
        let meta = read(&Document::open(pdf).unwrap());
        assert_eq!(meta.title.as_deref(), Some("Hi\u{4E2D}"));
        assert_eq!(meta.author.as_deref(), Some("Ann"));
        assert_eq!(meta.created.as_deref(), Some("2020-01-02T03:04:05"));
        assert_eq!(meta.producer, None);
    }

    #[test]
    fn xmp_fills_what_info_lacks() {
        let mut b = PdfBuilder::default();
        let xmp = b.add_stream(
            "/Type /Metadata /Subtype /XML",
            b"<x><dc:title><rdf:Alt><rdf:li>From XMP</rdf:li></rdf:Alt></dc:title></x>",
        );
        let cat = b.add(format!(
            "<< /Type /Catalog /Pages 3 0 R /Metadata {xmp} 0 R >>"
        ));
        b.add("<< /Type /Pages /Kids [] /Count 0 >>");
        let meta = read(&Document::open(b.classic(cat)).unwrap());
        assert_eq!(meta.title.as_deref(), Some("From XMP"));
    }

    #[test]
    fn missing_info_is_all_none() {
        let doc = Document::open(crate::testkit::text_pdf(&["x"])).unwrap();
        assert_eq!(read(&doc), Metadata::default());
    }
}
