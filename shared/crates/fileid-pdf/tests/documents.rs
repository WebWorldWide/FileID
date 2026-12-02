//! Whole-document behaviour: containers, damage recovery and refusal of encrypted files.

use fileid_pdf::testkit::{PdfBuilder, text_pdf};
use fileid_pdf::{Document, PdfError};

const SAMPLE: [&str; 3] = ["First page text", "Second page text", "Third page text"];

fn expected() -> String {
    SAMPLE.join("\n")
}

fn open_text(bytes: Vec<u8>) -> (usize, String, bool) {
    let doc = Document::open(bytes).expect("document opens");
    (
        doc.page_count().unwrap(),
        doc.text(1 << 20).unwrap(),
        doc.was_recovered(),
    )
}

fn sample_builder() -> (PdfBuilder, u32) {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let tree = b.reserve();
    let font =
        b.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let mut kids = String::new();
    for text in SAMPLE {
        let content = b.add_stream(
            "",
            format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET").as_bytes(),
        );
        let page = b.add(format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {content} 0 R >>"
        ));
        kids.push_str(&format!("{page} 0 R "));
    }
    b.set(tree, format!("<< /Type /Pages /Kids [{kids}] /Count 3 >>"));
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    (b, catalog)
}

#[test]
fn classic_and_object_stream_layouts_read_the_same_text() {
    let (b, root) = sample_builder();
    let all: Vec<u32> = (1..=b.object_count() as u32).collect();
    let (pages, text, recovered) = open_text(b.classic(root));
    assert_eq!(
        (pages, text.as_str(), recovered),
        (3, expected().as_str(), false)
    );
    let (pages, text, recovered) = open_text(b.with_object_stream(root, &all));
    assert_eq!(
        (pages, text.as_str(), recovered),
        (3, expected().as_str(), false)
    );
    let (_, text, _) = open_text(b.with_xref_stream(root));
    assert_eq!(text, expected());
}

#[test]
fn damaged_files_recover_to_the_same_text() {
    let (b, root) = sample_builder();
    let intact = b.classic(root);
    let xref_at = intact.windows(6).rposition(|w| w == b"\nxref\n").unwrap() + 1;
    let startxref_at = intact.windows(9).rposition(|w| w == b"startxref").unwrap();
    let variants: Vec<(&str, Vec<u8>)> = vec![
        ("no xref or trailer", intact[..xref_at].to_vec()),
        ("cut inside the xref table", intact[..xref_at + 60].to_vec()),
        (
            "startxref points nowhere",
            [
                &intact[..startxref_at],
                b"startxref\n999999\n%%EOF\n".as_slice(),
            ]
            .concat(),
        ),
        (
            "junk before the header",
            [b"JUNK JUNK JUNK\n".as_slice(), &intact].concat(),
        ),
        ("startxref removed", intact[..startxref_at].to_vec()),
    ];
    for (name, bytes) in variants {
        let (pages, text, _) = open_text(bytes);
        assert_eq!((pages, text.as_str()), (3, expected().as_str()), "{name}");
    }
}

#[test]
fn wrong_offsets_in_the_xref_table_fall_back_to_scanning() {
    let (b, root) = sample_builder();
    let mut bytes = b.classic(root);
    let table = bytes.windows(6).rposition(|w| w == b"\nxref\n").unwrap() + 1;
    for entry in bytes[table..]
        .windows(18)
        .enumerate()
        .filter(|(_, w)| w.ends_with(b" n \n") || w.ends_with(b"00000 n"))
        .map(|(i, _)| i)
        .collect::<Vec<_>>()
    {
        let at = table + entry;
        if bytes[at..at + 10].iter().all(u8::is_ascii_digit) {
            let shifted = format!(
                "{:010}",
                bytes[at..at + 10]
                    .iter()
                    .fold(0usize, |a, d| a * 10 + usize::from(d - b'0'))
                    + 5
            );
            bytes[at..at + 10].copy_from_slice(shifted.as_bytes());
        }
    }
    let (pages, text, _) = open_text(bytes);
    assert_eq!((pages, text.as_str()), (3, expected().as_str()));
}

#[test]
fn encrypted_documents_are_refused_not_misread() {
    let (mut b, root) = sample_builder();
    let encrypt = b.add("<< /Filter /Standard /V 2 /R 3 /Length 128 /O (0123456789012345678901234567890123) /U (0123456789012345678901234567890123) /P -4 >>");
    let pdf = b.classic_with_trailer(root, &format!("/Encrypt {encrypt} 0 R"));
    assert_eq!(Document::open(pdf).err(), Some(PdfError::Encrypted));
}

#[test]
fn page_failures_do_not_fail_the_document() {
    let (mut b, root) = sample_builder();
    let bad = b.add_stream("/Filter /FlateDecode", b"not zlib at all");
    let page = b.add(format!(
        "<< /Type /Page /MediaBox [0 0 10 10] /Contents {bad} 0 R >>"
    ));
    let tree = 2;
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    let doc = Document::open(b.classic(root)).unwrap();
    assert_eq!(doc.page_count(), Ok(1));
    assert_eq!(doc.text(100).unwrap(), "");
}

#[test]
fn text_pdf_helper_round_trips_special_characters() {
    let doc = Document::open(text_pdf(&["a (b) \\ c"])).unwrap();
    assert_eq!(doc.text(100).unwrap(), "a (b) \\ c");
}
