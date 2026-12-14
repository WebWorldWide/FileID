//! Public text extraction on top of the content interpreter and layout.

use std::borrow::Cow;

use crate::content::{self, FontCache};
use crate::doc::Document;
use crate::error::{PdfError, Result};
use crate::meta::{self, Metadata};
use crate::normalize;
use crate::text;

/// Result of reading a whole document's text, with the quality counters a caller may report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextReport {
    pub text: String,
    pub pages_read: usize,
    pub pages_failed: usize,
    pub limit_hits: usize,
    pub glyphs: usize,
    pub unmapped_glyphs: usize,
    pub truncated: bool,
}

impl TextReport {
    /// More than one glyph in twenty had no Unicode mapping, so the text cannot be trusted and a caller should read the file another way.
    pub fn mostly_unmapped(&self) -> bool {
        self.unmapped_glyphs * 20 > self.glyphs
    }
}

impl Document {
    pub fn metadata(&self) -> Metadata {
        meta::read(self)
    }

    pub fn page_text(&self, index: usize) -> Result<String> {
        let pages = self.page_list().as_ref().map_err(Clone::clone)?;
        let page = pages
            .get(index)
            .ok_or(PdfError::Malformed("page index out of range"))?;
        let content = content::extract(self, page, &mut FontCache::default())?;
        Ok(finish(text::layout_all(content.chunks)))
    }

    /// Text of all pages joined by newlines, stopping once `limit` bytes are reached.
    pub fn text(&self, limit: usize) -> Result<String> {
        self.text_report(limit).map(|r| r.text)
    }

    pub fn text_report(&self, limit: usize) -> Result<TextReport> {
        let pages = self.page_list().as_ref().map_err(Clone::clone)?;
        let mut report = TextReport::default();
        let mut fonts = FontCache::default();
        for page in pages {
            if report.text.len() >= limit {
                report.truncated = true;
                break;
            }
            match content::extract(self, page, &mut fonts) {
                Ok(content) => {
                    report.pages_read += 1;
                    report.glyphs += content.glyphs;
                    report.unmapped_glyphs += content.unmapped;
                    if !report.text.is_empty() {
                        report.text.push('\n');
                    }
                    report
                        .text
                        .push_str(&finish(text::layout_all(content.chunks)));
                }
                Err(PdfError::LimitExceeded("time budget")) => {
                    return Err(PdfError::LimitExceeded("time budget"));
                }
                Err(e) => {
                    report.pages_failed += 1;
                    if matches!(e, PdfError::LimitExceeded(_)) {
                        report.limit_hits += 1;
                    }
                }
            }
        }
        Ok(report)
    }
}

fn finish(text: String) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{A0}' => out.push(' '),
            '\u{FFFD}' => {}
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    match normalize::nfc(&out) {
        Cow::Borrowed(_) => out,
        Cow::Owned(s) => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::text_pdf;

    #[test]
    fn extracts_text_page_by_page() {
        let doc = Document::open(text_pdf(&["Hello world", "Second (page)"])).unwrap();
        assert_eq!(doc.page_text(0).unwrap(), "Hello world");
        assert_eq!(doc.page_text(1).unwrap(), "Second (page)");
        assert_eq!(doc.text(1 << 20).unwrap(), "Hello world\nSecond (page)");
        assert!(doc.page_text(2).is_err());
    }

    #[test]
    fn limit_stops_after_the_page_that_crosses_it() {
        let doc = Document::open(text_pdf(&["aaaaaaaaaa", "bbbbbbbbbb", "cccccccccc"])).unwrap();
        let report = doc.text_report(5).unwrap();
        assert_eq!(report.text, "aaaaaaaaaa");
        assert!(report.truncated);
        assert_eq!(report.pages_read, 1);
    }

    #[test]
    fn ligatures_and_nbsp_are_normalised() {
        assert_eq!(
            finish("\u{FB01}nd\u{A0}x\u{FB03}\u{FFFD}".into()),
            "find xffi"
        );
    }

    #[test]
    fn accents_are_composed_into_single_characters() {
        assert_eq!(finish("cafe\u{301} A\u{30a}".into()), "caf\u{e9} \u{c5}");
    }

    #[test]
    fn mostly_unmapped_triggers_above_five_percent() {
        let mut report = TextReport {
            glyphs: 100,
            unmapped_glyphs: 5,
            ..TextReport::default()
        };
        assert!(!report.mostly_unmapped());
        report.unmapped_glyphs = 6;
        assert!(report.mostly_unmapped());
        assert!(!TextReport::default().mostly_unmapped());
    }

    #[test]
    fn report_counts_glyphs() {
        let doc = Document::open(text_pdf(&["abc"])).unwrap();
        let report = doc.text_report(100).unwrap();
        assert_eq!(
            (report.glyphs, report.unmapped_glyphs, report.pages_failed),
            (3, 0, 0)
        );
    }
}
