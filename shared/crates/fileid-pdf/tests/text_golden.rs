//! Extraction checked against the output of poppler (`pdftotext`, `pdfinfo`, `pdfimages`) on the same bytes.

use fileid_pdf::Document;
use fileid_pdf::content;
use fileid_pdf::image::ImagePixels;
use fileid_pdf::pages;
use fileid_pdf::testkit::{PdfBuilder, text_pdf};

const SCANNED: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../test-corpus/conformance-media/scanned.pdf"
);

/// One Helvetica page whose WinAnsi string is given as PDF source (octal escapes for high bytes).
fn winansi_page(string_source: &[u8]) -> Vec<u8> {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let tree = b.reserve();
    let font =
        b.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let mut stream = b"BT /F1 12 Tf 72 700 Td (".to_vec();
    stream.extend_from_slice(string_source);
    stream.extend_from_slice(b") Tj ET");
    let content = b.add_stream("", &stream);
    let page = b.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {content} 0 R >>"
    ));
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    b.classic(catalog)
}

#[test]
fn winansi_high_codes_read_like_pdftotext() {
    let doc = Document::open(winansi_page(
        b"caf\\351 \\200100 \\223quoted\\224 \\226 \\337",
    ))
    .unwrap();
    assert_eq!(doc.text(100).unwrap(), "café €100 “quoted” – ß");
}

#[test]
fn pages_are_joined_one_per_line_in_document_order() {
    let doc = Document::open(text_pdf(&["one", "two", "three", "four", "five"])).unwrap();
    assert_eq!(doc.page_count(), Ok(5));
    assert_eq!(doc.text(100).unwrap(), "one\ntwo\nthree\nfour\nfive");
}

/// Two-byte codes through Identity-H with a ToUnicode CMap. pdftotext prints the ligature `ﬁ`
/// as is; this reader expands ligatures, so the expected text is `Ωfi`.
#[test]
fn to_unicode_cmap_decodes_two_byte_codes() {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let tree = b.reserve();
    let cmap = b.add_stream(
        "",
        b"1 begincodespacerange <0000> <FFFF> endcodespacerange 2 beginbfchar <0001> <03A9> <0002> <FB01> endbfchar",
    );
    let cid = b.add("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Mock /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /DW 1000 >>");
    let font = b.add(format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /Mock /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {cmap} 0 R >>"
    ));
    let content = b.add_stream("", b"BT /F1 12 Tf 72 700 Td <00010002> Tj ET");
    let page = b.add(format!(
        "<< /Type /Page /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {content} 0 R >>"
    ));
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let doc = Document::open(b.classic(catalog)).unwrap();
    assert_eq!(doc.text(100).unwrap(), "Ωfi");
}

#[test]
fn image_only_fixture_has_one_page_of_no_text_like_pdftotext() {
    let doc = Document::open(std::fs::read(SCANNED).unwrap()).unwrap();
    assert_eq!(doc.page_count(), Ok(1));
    assert_eq!(doc.text(100).unwrap(), "");
}

#[test]
fn image_only_fixture_has_the_page_size_pdfinfo_reports() {
    let doc = Document::open(std::fs::read(SCANNED).unwrap()).unwrap();
    let pages = pages::collect(&doc).unwrap();
    assert_eq!(pages[0].media_box, [0.0, 0.0, 1200.0, 360.0]);
}

#[test]
fn image_only_fixture_page_image_matches_pdfimages() {
    let doc = Document::open(std::fs::read(SCANNED).unwrap()).unwrap();
    let image = doc.page_image(0).unwrap().expect("page 1 has an image");
    assert_eq!((image.width, image.height), (1200, 360));
    assert!(matches!(image.pixels, ImagePixels::Jpeg(_)));
}

#[test]
fn text_only_pages_report_no_image_draws() {
    let doc = Document::open(text_pdf(&["plain"])).unwrap();
    let pages = pages::collect(&doc).unwrap();
    let mut fonts = content::FontCache::default();
    let extracted = content::extract(&doc, &pages[0], &mut fonts).unwrap();
    assert!(extracted.images.is_empty());
}
