//! PDF text from the in-house `fileid-pdf` reader. It answers `None` instead of an error: the Mac then reads the file with PDFKit, other platforms store no text.
//! Files encrypted with an empty user password are read; files that need a password are not.

use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use fileid_pdf::Document;

/// The reader holds the whole file in memory and this path has no size gate of its own, so larger files are not read.
const MAX_FILE_BYTES: u64 = 64 << 20;

/// The text of a PDF with a usable text layer, at most about `limit` bytes. `None` when the file is damaged, needs a password, is over the size limit, has no text, or has more than one glyph in twenty without a Unicode mapping, so a caller with another reader (PDFKit on the Mac) can try it.
pub fn text(path: &Path, limit: usize) -> Option<String> {
    read_text(path, limit, Unmapped::Strict)
}

/// Like [`text`], over bytes the caller already read (sparing a second open and read).
pub fn text_from_bytes(bytes: Vec<u8>, limit: usize) -> Option<String> {
    read_text_from_bytes(bytes, limit, Unmapped::Strict)
}

/// Like [`text`], for callers with no other reader: the glyphs without a Unicode mapping are left out as long as at least half the glyphs have one. Such glyphs come from fonts that carry no mapping at all (TrueType without `cmap` or `post`, CFF CID fonts without ToUnicode), which PDFKit leaves out as well.
pub fn text_without_fallback(path: &Path, limit: usize) -> Option<String> {
    read_text(path, limit, Unmapped::UpToHalf)
}

/// Like [`text_without_fallback`], over bytes the caller already read (sparing a second open and read).
pub fn text_without_fallback_from_bytes(bytes: Vec<u8>, limit: usize) -> Option<String> {
    read_text_from_bytes(bytes, limit, Unmapped::UpToHalf)
}

#[derive(Clone, Copy)]
enum Unmapped {
    Strict,
    UpToHalf,
}

fn read_text(path: &Path, limit: usize, unmapped: Unmapped) -> Option<String> {
    let bytes = read_file(path, MAX_FILE_BYTES)?;
    read_text_from_bytes(bytes, limit, unmapped)
}

fn read_text_from_bytes(bytes: Vec<u8>, limit: usize, unmapped: Unmapped) -> Option<String> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    catch_unwind(AssertUnwindSafe(|| usable_text(bytes, limit, unmapped))).ok()?
}

/// The page-1 picture of a scanned PDF, scaled to fit `edge` and decoded to RGB. `None` unless one image covers at least half the page, so a logo on a text page is not mistaken for the page.
pub fn scan_page_image(path: &Path, edge: u32) -> Option<fileid_image::Image> {
    let bytes = read_file(path, MAX_FILE_BYTES)?;
    catch_unwind(AssertUnwindSafe(|| decode_scan(bytes, edge))).ok()?
}

fn decode_scan(bytes: Vec<u8>, edge: u32) -> Option<fileid_image::Image> {
    use fileid_pdf::image::ImagePixels;
    let page = Document::open(bytes).ok()?.page_image(0).ok()??;
    if page.page_coverage < 0.5 {
        return None;
    }
    let rgb = match page.pixels {
        ImagePixels::Jpeg(jpeg) => fileid_image::decode_as(&jpeg, fileid_image::Format::Jpeg, &fileid_image::Limits::default())
            .ok()?
            .into_layout(fileid_image::Layout::Rgb),
        ImagePixels::Rgb8(pixels) => fileid_image::Image::from_raw(
            u32::try_from(page.width).ok()?,
            u32::try_from(page.height).ok()?,
            fileid_image::Layout::Rgb,
            pixels,
        )?,
    };
    if rgb.width().max(rgb.height()) <= edge {
        return Some(rgb);
    }
    Some(rgb.resize(
        scaled(rgb.width(), rgb.height(), edge),
        scaled(rgb.height(), rgb.width(), edge),
        fileid_image::Filter::Triangle,
    ))
}

fn scaled(side: u32, other: u32, edge: u32) -> u32 {
    let long = side.max(other);
    u32::try_from(u64::from(side) * u64::from(edge) / u64::from(long)).unwrap_or(edge).max(1)
}

fn read_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = std::fs::File::open(crate::util::path_safety::to_extended_length(path)).ok()?;
    let meta_len = file.metadata().ok().map(|m| m.len());
    if meta_len.is_some_and(|len| len > limit) {
        return None;
    }
    let cap = meta_len.map_or(0, |len| len.min(limit) as usize);
    let mut bytes = Vec::with_capacity(cap.saturating_add(1));
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn usable_text(bytes: Vec<u8>, limit: usize, unmapped: Unmapped) -> Option<String> {
    let report = Document::open(bytes).ok()?.text_report(limit).ok()?;
    let mapped_enough = match unmapped {
        Unmapped::Strict => !report.mostly_unmapped(),
        Unmapped::UpToHalf => report.unmapped_glyphs * 2 <= report.glyphs,
    };
    let usable = report.pages_failed == 0 && mapped_enough && !report.text.trim().is_empty();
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
        let bytes = text_page("Quarterly invoice");
        let path = scratch("text", &bytes);
        assert_eq!(text(&path, 4096).as_deref(), Some("Quarterly invoice"));
        assert_eq!(text_from_bytes(bytes.clone(), 4096).as_deref(), Some("Quarterly invoice"));
        assert_eq!(text_without_fallback_from_bytes(bytes, 4096).as_deref(), Some("Quarterly invoice"));
    }

    #[test]
    fn a_page_with_no_text_leaves_the_file_to_the_fallback() {
        assert_eq!(text(&scratch("blank", &text_page("")), 4096), None);
    }

    const MYSTERY: &str = "<< /Type /Font /Subtype /Type0 /BaseFont /Mystery /Encoding /Identity-H /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Mystery /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>] >>";

    fn two_fonts(mapped: &str, unmapped_hex: &str) -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>".to_string(),
            {
                let content = format!("BT /F1 12 Tf 72 700 Td ({mapped}) Tj ET BT /F2 12 Tf 72 600 Td <{unmapped_hex}> Tj ET");
                format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len())
            },
            HELVETICA.to_string(),
            MYSTERY.to_string(),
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

    #[test]
    fn glyphs_without_a_unicode_mapping_leave_the_file_to_the_fallback() {
        let page = one_page("BT /F1 12 Tf 72 700 Td <0001000200030004> Tj ET", MYSTERY);
        assert_eq!(text(&scratch("unmapped", &page), 4096), None);
        assert_eq!(text_without_fallback(&scratch("unmapped-only", &page), 4096), None);
    }

    #[test]
    fn without_a_fallback_text_is_kept_while_at_least_half_the_glyphs_map() {
        let half = scratch("half", &two_fonts("Invoice", "0001000200030004000500060007"));
        assert_eq!(text(&half, 4096), None);
        assert_eq!(text_without_fallback(&half, 4096).as_deref(), Some("Invoice"));
        let most = scratch("most", &two_fonts("Invoice", "00010002000300040005000600070008"));
        assert_eq!(text_without_fallback(&most, 4096), None);
    }

    #[test]
    fn a_pdf_encrypted_without_a_user_password_gives_its_text() {
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../shared/crates/fileid-pdf/tests/encrypted");
        let path = Path::new(fixtures).join("rc4_40_r2.pdf");
        assert_eq!(text(&path, 4096).as_deref(), Some("Standard handler"));
        assert_eq!(text(&Path::new(fixtures).join("aes256_r6_user_password.pdf"), 4096), None);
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

    fn image_pdf(placement: &str, entries: &str, data: &[u8]) -> Vec<u8> {
        use fileid_pdf::testkit::PdfBuilder;
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [5 0 R] /Count 1 >>");
        let image = b.add_stream(&format!("/Type /XObject /Subtype /Image {entries}"), data);
        let content = b.add_stream("", format!("q {placement} cm /Im Do Q").as_bytes());
        b.add(format!(
            "<< /Type /Page /MediaBox [0 0 100 100] /Resources << /XObject << /Im {image} 0 R >> >> /Contents {content} 0 R >>"
        ));
        b.classic(cat)
    }

    fn jpeg_of(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = fileid_image::Image::from_pixel(width, height, fileid_image::Layout::Rgb, &rgb);
        fileid_image::encode_jpeg(&img, 95).unwrap()
    }

    #[test]
    fn a_scanned_page_gives_its_jpeg_scaled_to_the_edge() {
        let jpeg = jpeg_of(400, 200, [200, 30, 30]);
        let pdf = image_pdf("100 0 0 100 0 0", "/Width 400 /Height 200 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode", &jpeg);
        let page = scan_page_image(&scratch("scan-jpeg", &pdf), 100).expect("page image");
        assert_eq!((page.width(), page.height()), (100, 50));
        let px = page.pixel(50, 25);
        assert!(px[0] > 170 && px[1] < 70 && px[2] < 70, "colour survives: {px:?}");
    }

    #[test]
    fn a_raw_rgb_scan_is_kept_when_it_already_fits() {
        let pdf = image_pdf("100 0 0 100 0 0", "/Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8", &[10, 20, 30, 40, 50, 60]);
        let page = scan_page_image(&scratch("scan-raw", &pdf), 1024).expect("page image");
        assert_eq!((page.width(), page.height()), (2, 1));
        assert_eq!(page.pixel(1, 0), [40, 50, 60]);
    }

    #[test]
    fn a_small_picture_on_a_page_is_not_the_page() {
        let pdf = image_pdf("20 0 0 20 10 10", "/Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8", &[1, 2, 3]);
        assert!(scan_page_image(&scratch("logo", &pdf), 1024).is_none());
    }

    #[test]
    fn a_text_only_page_and_junk_have_no_scan_image() {
        assert!(scan_page_image(&scratch("textonly", &text_page("Quarterly invoice")), 1024).is_none());
        assert!(scan_page_image(&scratch("junk-scan", b"not a pdf"), 1024).is_none());
    }
}
