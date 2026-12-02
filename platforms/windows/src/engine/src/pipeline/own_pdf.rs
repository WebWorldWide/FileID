//! PDF text from the in-house `fileid-pdf` reader. It answers `None` instead of an error, so the caller reads the file with the reader it had before: PDFKit on the Mac, pdfium elsewhere.

use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use fileid_pdf::Document;

/// The reader holds the whole file in memory and this path has no size gate of its own, so larger files stay with the previous reader.
const MAX_FILE_BYTES: u64 = 64 << 20;

/// The text of a PDF with a usable text layer, at most about `limit` bytes. `None` when the file is damaged, encrypted, over the size limit, has no text, or has fonts without a Unicode mapping.
pub fn text(path: &Path, limit: usize) -> Option<String> {
    let bytes = read_file(path, MAX_FILE_BYTES)?;
    catch_unwind(AssertUnwindSafe(|| usable_text(bytes, limit))).ok()?
}

fn read_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = std::fs::File::open(crate::util::path_safety::to_extended_length(path)).ok()?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn usable_text(bytes: Vec<u8>, limit: usize) -> Option<String> {
    let report = Document::open(bytes).ok()?.text_report(limit).ok()?;
    let usable = report.pages_failed == 0 && !report.mostly_unmapped() && !report.text.trim().is_empty();
    usable.then_some(report.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("own_pdf_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("f.pdf");
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn one_page(content: &str, font: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            font.to_string(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        out
    }

    const HELVETICA: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";

    fn text_page(text: &str) -> Vec<u8> {
        one_page(&format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET"), HELVETICA)
    }

    #[test]
    fn a_text_pdf_gives_its_text() {
        let path = scratch("text", &text_page("Quarterly invoice"));
        assert_eq!(text(&path, 4096).as_deref(), Some("Quarterly invoice"));
    }

    #[test]
    fn a_page_with_no_text_leaves_the_file_to_the_fallback() {
        assert_eq!(text(&scratch("blank", &text_page("")), 4096), None);
    }

    #[test]
    fn glyphs_without_a_unicode_mapping_leave_the_file_to_the_fallback() {
        let font = "<< /Type /Font /Subtype /Type0 /BaseFont /Mystery /Encoding /Identity-H /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Mystery /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>] >>";
        let page = one_page("BT /F1 12 Tf 72 700 Td <0001000200030004> Tj ET", font);
        assert_eq!(text(&scratch("unmapped", &page), 4096), None);
    }

    #[test]
    fn files_above_the_size_limit_are_left_to_the_fallback() {
        let path = scratch("big", &text_page("Quarterly invoice"));
        let size = std::fs::metadata(&path).unwrap().len();
        assert!(read_file(&path, size).is_some());
        assert!(read_file(&path, size - 1).is_none());
    }

    #[test]
    fn files_that_are_not_readable_pdfs_answer_none() {
        assert_eq!(text(&scratch("junk", b"not a pdf"), 4096), None);
        assert_eq!(text(Path::new("/nonexistent/f.pdf"), 4096), None);
    }
}
