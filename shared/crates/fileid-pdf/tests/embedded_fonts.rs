//! Text recovery for fonts without a ToUnicode map: Differences names, CFF built-in encodings and TrueType tables.

use fileid_pdf::Document;
use fileid_pdf::testkit::{
    PdfBuilder, cff_font, cmap_table, format4_subtable, post_table, truetype_font,
};

fn page_text(mut b: PdfBuilder, font: u32, content: &str) -> String {
    let stream = b.add_stream("", content.as_bytes());
    let page = b.add(format!(
        "<< /Type /Page /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {stream} 0 R >>"
    ));
    let pages = b.add(format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"));
    let catalog = b.add(format!("<< /Type /Catalog /Pages {pages} 0 R >>"));
    Document::open(b.classic(catalog))
        .unwrap()
        .page_text(0)
        .unwrap()
}

fn show(hex: &str) -> String {
    format!("BT /F1 12 Tf 72 700 Td <{hex}> Tj ET")
}

#[test]
fn differences_names_resolve_through_the_glyph_list_and_unicode_forms() {
    let mut b = PdfBuilder::default();
    let font = b.add(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Custom /Encoding << /Type /Encoding /Differences [1 /afii10017 /uni0416 /u1F600 /Euro /f_i /ae] >> >>",
    );
    assert_eq!(
        page_text(b, font, &show("010203040506")),
        "\u{410}\u{416}\u{1F600}\u{20AC}fi\u{E6}"
    );
}

#[test]
fn symbolic_type1c_font_uses_its_built_in_encoding() {
    let mut b = PdfBuilder::default();
    let file = b.add_stream("/Subtype /Type1C", &cff_font(true));
    let descriptor = b.add(format!(
        "<< /Type /FontDescriptor /FontName /AAAAAA+X /Flags 4 /FontFile3 {file} 0 R >>"
    ));
    let font = b.add(format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /AAAAAA+X /FontDescriptor {descriptor} 0 R >>"
    ));
    assert_eq!(page_text(b, font, &show("C8")), "A");
}

#[test]
fn differences_override_the_type1c_built_in_encoding() {
    let mut b = PdfBuilder::default();
    let file = b.add_stream("/Subtype /Type1C", &cff_font(true));
    let descriptor = b.add(format!(
        "<< /Type /FontDescriptor /FontName /AAAAAA+X /Flags 4 /FontFile3 {file} 0 R >>"
    ));
    let font = b.add(format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /AAAAAA+X /FontDescriptor {descriptor} 0 R /Encoding << /Differences [200 /B] >> >>"
    ));
    assert_eq!(page_text(b, font, &show("C8")), "B");
}

#[test]
fn symbolic_truetype_maps_codes_through_its_cmap_and_post_names() {
    let mut b = PdfBuilder::default();
    let ttf = truetype_font(&[
        (
            b"cmap",
            cmap_table(3, 0, &format4_subtable(0xF041, 0xF042, 1)),
        ),
        (b"post", post_table(&["Euro", "afii10017"])),
    ]);
    let file = b.add_stream("", &ttf);
    let descriptor = b.add(format!(
        "<< /Type /FontDescriptor /FontName /AAAAAA+T /Flags 4 /FontFile2 {file} 0 R >>"
    ));
    let font = b.add(format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /AAAAAA+T /FontDescriptor {descriptor} 0 R >>"
    ));
    assert_eq!(page_text(b, font, &show("4142")), "\u{20AC}\u{410}");
}

#[test]
fn identity_type0_truetype_without_tounicode_inverts_the_unicode_cmap() {
    let mut b = PdfBuilder::default();
    let ttf = truetype_font(&[(b"cmap", cmap_table(3, 1, &format4_subtable(0x41, 0x43, 5)))]);
    let file = b.add_stream("", &ttf);
    let descriptor = b.add(format!(
        "<< /Type /FontDescriptor /FontName /AAAAAA+T /Flags 4 /FontFile2 {file} 0 R >>"
    ));
    let cid = b.add(format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /AAAAAA+T /CIDToGIDMap /Identity /FontDescriptor {descriptor} 0 R >>"
    ));
    let font = b.add(format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /AAAAAA+T /Encoding /Identity-H /DescendantFonts [{cid} 0 R] >>"
    ));
    assert_eq!(page_text(b, font, &show("000500070006")), "ACB");
}

#[test]
fn identity_cjk_font_without_tounicode_uses_the_adobe_collection_table() {
    let mut b = PdfBuilder::default();
    let cid = b.add(
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Sample /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> >>",
    );
    let font = b.add(format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /Sample /Encoding /Identity-H /DescendantFonts [{cid} 0 R] >>"
    ));
    // CID 843 is hiragana A in Adobe-Japan1; CID 34 is "A".
    assert_eq!(page_text(b, font, &show("034B0022")), "\u{3042}A");
}

fn cjk_font(b: &mut PdfBuilder, registry: &str, ordering: &str, to_unicode: Option<&str>) -> u32 {
    let cid = b.add(format!(
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Sample /CIDSystemInfo << /Registry ({registry}) /Ordering ({ordering}) /Supplement 0 >> >>"
    ));
    let to_unicode = to_unicode
        .map(|cmap| format!("/ToUnicode {} 0 R", b.add_stream("", cmap.as_bytes())))
        .unwrap_or_default();
    b.add(format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /Sample /Encoding /Identity-H /DescendantFonts [{cid} 0 R] {to_unicode} >>"
    ))
}

#[test]
fn every_adobe_cjk_collection_maps_cids_without_tounicode() {
    // CIDs checked against Adobe's <Ordering>-UCS2 CMaps; CID 34 is "A" in all four.
    for (ordering, hex, expected) in [
        ("Japan1", "0CD40E8A0022", "\u{65E5}\u{672C}A"),
        ("GB1", "11CF0ED30022", "\u{4E2D}\u{6587}A"),
        ("CNS1", "029502D60022", "\u{4E2D}\u{6587}A"),
        ("Korea1", "0CE004B40022", "\u{D55C}\u{AD6D}A"),
    ] {
        let mut b = PdfBuilder::default();
        let font = cjk_font(&mut b, "Adobe", ordering, None);
        assert_eq!(page_text(b, font, &show(hex)), expected, "{ordering}");
    }
}

#[test]
fn cjk_collection_yields_to_tounicode_and_needs_the_adobe_registry() {
    let mut b = PdfBuilder::default();
    let font = cjk_font(
        &mut b,
        "Adobe",
        "Japan1",
        Some(
            "1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfchar <0CD4> <0058> endbfchar",
        ),
    );
    assert_eq!(page_text(b, font, &show("0CD4")), "X");

    let mut b = PdfBuilder::default();
    let font = cjk_font(&mut b, "Other", "Japan1", None);
    assert!(!page_text(b, font, &show("0CD40E8A")).contains('\u{65E5}'));

    let mut b = PdfBuilder::default();
    let font = cjk_font(&mut b, "Adobe", "Japan1", None);
    assert_eq!(page_text(b, font, &show("FFFF0022")), "A");
}
