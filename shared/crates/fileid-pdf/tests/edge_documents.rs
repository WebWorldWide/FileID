//! Boundary and malformed document structures: headers, page trees, missing objects and limits.

use fileid_pdf::pages;
use fileid_pdf::testkit::{PdfBuilder, text_pdf, zlib_stored};
use fileid_pdf::{Document, Limits, PdfError};

fn open(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("document opens")
}

/// A catalog plus a page tree whose `/Kids` is `kids` (raw PDF syntax), returned with the catalog number.
fn tree_with_kids(b: &mut PdfBuilder, kids: &str, count: usize) -> u32 {
    let catalog = b.reserve();
    let tree = b.reserve();
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>"),
    );
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    catalog
}

#[test]
fn empty_input_is_refused_as_malformed() {
    assert!(matches!(
        Document::open(Vec::new()),
        Err(PdfError::Malformed(_))
    ));
}

#[test]
fn file_without_a_pdf_header_is_refused() {
    assert_eq!(
        Document::open(b"plain text, no header".to_vec()).err(),
        Some(PdfError::Malformed("missing %PDF- header"))
    );
}

#[test]
fn header_with_no_objects_has_no_pages() {
    let result = Document::open(b"%PDF-1.4\n%%EOF\n".to_vec()).and_then(|d| d.page_count());
    assert!(result.is_err());
}

#[test]
fn trailing_bytes_after_the_last_eof_do_not_change_the_text() {
    let mut bytes = text_pdf(&["kept"]);
    bytes.extend_from_slice(b"\x00\xFF junk after the end marker\n");
    assert_eq!(open(bytes).text(100).unwrap(), "kept");
}

#[test]
fn crlf_line_endings_still_read_the_same_text() {
    let bytes: Vec<u8> = text_pdf(&["line"])
        .into_iter()
        .flat_map(|b| {
            if b == b'\n' {
                vec![b'\r', b'\n']
            } else {
                vec![b]
            }
        })
        .collect();
    assert_eq!(open(bytes).text(100).unwrap(), "line");
}

#[test]
fn zero_page_tree_has_no_pages() {
    let mut b = PdfBuilder::default();
    let catalog = tree_with_kids(&mut b, "", 0);
    let doc = open(b.classic(catalog));
    assert_eq!(doc.page_count(), Ok(0));
    assert_eq!(doc.text(100).unwrap(), "");
}

#[test]
fn kids_naming_missing_objects_are_skipped() {
    let mut b = PdfBuilder::default();
    let page = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
    let catalog = tree_with_kids(&mut b, &format!("99 0 R {page} 0 R"), 2);
    assert_eq!(open(b.classic(catalog)).page_count(), Ok(1));
}

#[test]
fn count_entry_is_ignored_when_it_disagrees_with_the_kids() {
    let mut b = PdfBuilder::default();
    let first = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
    let second = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
    let catalog = tree_with_kids(&mut b, &format!("{first} 0 R {second} 0 R"), 7);
    assert_eq!(open(b.classic(catalog)).page_count(), Ok(2));
}

#[test]
fn page_index_past_the_end_is_malformed() {
    assert_eq!(
        open(text_pdf(&["only"])).page_text(1).err(),
        Some(PdfError::Malformed("page index out of range"))
    );
}

#[test]
fn page_without_contents_has_empty_text() {
    let mut b = PdfBuilder::default();
    let page = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
    let catalog = tree_with_kids(&mut b, &format!("{page} 0 R"), 1);
    assert_eq!(open(b.classic(catalog)).page_text(0).unwrap(), "");
}

#[test]
fn missing_contents_object_reads_as_empty_text() {
    let mut b = PdfBuilder::default();
    let page = b.add("<< /Type /Page /MediaBox [0 0 10 10] /Contents 99 0 R >>");
    let catalog = tree_with_kids(&mut b, &format!("{page} 0 R"), 1);
    assert_eq!(open(b.classic(catalog)).page_text(0).unwrap(), "");
}

#[test]
fn content_array_with_a_missing_member_still_reads_the_rest() {
    let mut b = PdfBuilder::default();
    let content = b.add_stream("", b"BT /F1 12 Tf 72 700 Td (hello) Tj ET");
    let font =
        b.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let page = b.add(format!(
        "<< /Type /Page /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font} 0 R >> >> /Contents [99 0 R {content} 0 R] >>"
    ));
    let catalog = tree_with_kids(&mut b, &format!("{page} 0 R"), 1);
    assert_eq!(open(b.classic(catalog)).page_text(0).unwrap(), "hello");
}

#[test]
fn zero_text_limit_reads_no_pages() {
    let report = open(text_pdf(&["a", "b"])).text_report(0).unwrap();
    assert_eq!(
        (report.pages_read, report.truncated, report.text.as_str()),
        (0, true, "")
    );
}

#[test]
fn corrupt_flate_content_yields_an_empty_page_not_an_error() {
    let mut b = PdfBuilder::default();
    let content = b.add_stream("/Filter /FlateDecode", b"not zlib at all");
    let page = b.add(format!(
        "<< /Type /Page /MediaBox [0 0 10 10] /Contents {content} 0 R >>"
    ));
    let catalog = tree_with_kids(&mut b, &format!("{page} 0 R"), 1);
    let report = open(b.classic(catalog)).text_report(100).unwrap();
    assert_eq!((report.pages_read, report.text.as_str()), (1, ""));
}

#[test]
fn page_tree_deeper_than_the_limit_is_refused() {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let nodes: Vec<u32> = (0..40).map(|_| b.reserve()).collect();
    let page = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
    for (i, &node) in nodes.iter().enumerate() {
        let child = nodes.get(i + 1).copied().unwrap_or(page);
        b.set(
            node,
            format!("<< /Type /Pages /Kids [{child} 0 R] /Count 1 >>"),
        );
    }
    b.set(
        catalog,
        format!("<< /Type /Catalog /Pages {} 0 R >>", nodes[0]),
    );
    assert_eq!(
        open(b.classic(catalog)).page_count(),
        Err(PdfError::LimitExceeded("page tree depth"))
    );
}

#[test]
fn page_count_limit_refuses_pages_beyond_the_cap() {
    let limits = Limits {
        max_pages: 2,
        ..Limits::default()
    };
    let doc = Document::open_with(text_pdf(&["a", "b", "c"]), limits).unwrap();
    assert_eq!(doc.page_count(), Err(PdfError::LimitExceeded("page count")));
}

/// An oversized content stream is reported as a failed page and a limit hit, while the other page still reads.
#[test]
fn stream_output_cap_reports_the_oversized_page_as_failed() {
    let mut b = PdfBuilder::default();
    let small = b.add_stream("", b"BT /F1 12 Tf 72 700 Td (small) Tj ET");
    let big_text = format!("BT /F1 12 Tf 72 700 Td ({}) Tj ET", "x".repeat(10_000));
    let big = b.add_stream("/Filter /FlateDecode", &zlib_stored(big_text.as_bytes()));
    let font =
        b.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let resources = format!("/Resources << /Font << /F1 {font} 0 R >> >>");
    let first = b.add(format!(
        "<< /Type /Page /MediaBox [0 0 612 792] {resources} /Contents {small} 0 R >>"
    ));
    let second = b.add(format!(
        "<< /Type /Page /MediaBox [0 0 612 792] {resources} /Contents {big} 0 R >>"
    ));
    let catalog = tree_with_kids(&mut b, &format!("{first} 0 R {second} 0 R"), 2);
    let limits = Limits {
        max_stream_out: 1000,
        ..Limits::default()
    };
    let report = Document::open_with(b.classic(catalog), limits)
        .unwrap()
        .text_report(1 << 20)
        .unwrap();
    assert_eq!(
        (report.pages_read, report.pages_failed, report.limit_hits),
        (1, 1, 1)
    );
    assert_eq!(report.text.trim_end(), "small");
    let doc = Document::open_with(
        {
            let mut b = PdfBuilder::default();
            let big = b.add_stream(
                "/Filter /FlateDecode",
                &zlib_stored(format!("BT ({}) Tj ET", "x".repeat(10_000)).as_bytes()),
            );
            let page = b.add(format!(
                "<< /Type /Page /MediaBox [0 0 612 792] /Contents {big} 0 R >>"
            ));
            let catalog = tree_with_kids(&mut b, &format!("{page} 0 R"), 1);
            b.classic(catalog)
        },
        Limits {
            max_stream_out: 1000,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(
        doc.page_text(0),
        Err(PdfError::LimitExceeded("inflate output"))
    );
}

#[test]
fn references_with_out_of_range_numbers_are_ignored() {
    let mut b = PdfBuilder::default();
    let page = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
    let catalog = tree_with_kids(&mut b, &format!("4294967296 0 R {page} 0 R"), 2);
    assert_eq!(open(b.classic(catalog)).page_count(), Ok(1));
}

#[test]
fn rotate_is_inherited_and_reduced_to_a_quarter_turn() {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let tree = b.reserve();
    let inherited = b.add("<< /Type /Page /MediaBox [0 0 10 10] >>");
    let negative = b.add("<< /Type /Page /MediaBox [0 0 10 10] /Rotate -90 >>");
    let skewed = b.add("<< /Type /Page /MediaBox [0 0 10 10] /Rotate 45 >>");
    b.set(
        tree,
        format!(
            "<< /Type /Pages /Kids [{inherited} 0 R {negative} 0 R {skewed} 0 R] /Count 3 /Rotate 450 >>"
        ),
    );
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let doc = open(b.classic(catalog));
    let rotations: Vec<i32> = pages::collect(&doc)
        .unwrap()
        .iter()
        .map(|p| p.rotate)
        .collect();
    assert_eq!(rotations, vec![90, 270, 0]);
}

#[test]
fn leaf_pages_use_the_pages_node_media_box_when_they_have_none() {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let tree = b.reserve();
    let page = b.add("<< /Type /Page >>");
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 /MediaBox [0 0 300 200] >>"),
    );
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let doc = open(b.classic(catalog));
    assert_eq!(
        pages::collect(&doc).unwrap()[0].media_box,
        [0.0, 0.0, 300.0, 200.0]
    );
}
