//! Files encrypted by other software that open without a password. The `macos_*` files were written by
//! Quartz (`CGPDFContext`) and PDFKit, `rc4_40_r2.pdf` by Ghostscript, and the `aes256_*` files by
//! `tools/make_aes256_pdfs.py`, which uses OpenSSL for AES; poppler reads all of them.

use fileid_pdf::object::Object;
use fileid_pdf::{Document, PdfError};

fn open(name: &str) -> Result<Document, PdfError> {
    let path = format!("{}/tests/encrypted/{name}", env!("CARGO_MANIFEST_DIR"));
    Document::open(std::fs::read(path).unwrap())
}

fn first_page_content(doc: &Document) -> Vec<u8> {
    let catalog = doc.catalog().unwrap();
    let pages = doc.resolve_dict(catalog.get("Pages").unwrap()).unwrap();
    let kids = doc.resolve(pages.get("Kids").unwrap());
    let page = doc.resolve_dict(&kids.as_array().unwrap()[0]).unwrap();
    let content = match doc.resolve(page.get("Contents").unwrap()) {
        Object::Array(list) => doc.resolve(&list[0]),
        other => other,
    };
    doc.stream_data(content.as_stream().unwrap()).unwrap()
}

#[test]
fn rc4_and_aes_files_from_other_writers_give_their_text() {
    for name in ["rc4_40_r2.pdf", "macos_rc4_128.pdf"] {
        let doc = open(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(doc.is_encrypted());
        assert_eq!(doc.text(1 << 20).unwrap(), "Standard handler", "{name}");
        assert_eq!(
            doc.metadata().title.as_deref(),
            Some("Plain title"),
            "{name}"
        );
    }
    for (name, revision) in [("aes256_r5.pdf", 5), ("aes256_r6.pdf", 6)] {
        let doc = open(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            doc.text(1 << 20).unwrap(),
            format!("AES-256 revision {revision} text")
        );
        assert_eq!(
            doc.metadata().title,
            Some(format!("Revision {revision} title"))
        );
    }
}

#[test]
fn quartz_rc4_40_and_aes_128_strings_and_streams_decrypt() {
    for name in ["macos_rc4_40.pdf", "macos_aes128.pdf"] {
        let doc = open(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            doc.metadata().title.as_deref(),
            Some("Encrypted by macOS"),
            "{name}"
        );
        let content = String::from_utf8_lossy(&first_page_content(&doc)).into_owned();
        assert!(content.contains("10 20 30 40 re"), "{name}: {content}");
    }
}

#[test]
fn an_empty_owner_password_unlocks_a_file_with_a_user_password() {
    let doc = open("aes256_r6_empty_owner.pdf").unwrap();
    assert_eq!(doc.text(1 << 20).unwrap(), "AES-256 revision 6 text");
}

#[test]
fn files_that_need_a_password_stay_refused() {
    for name in [
        "macos_aes128_user_password.pdf",
        "aes256_r6_user_password.pdf",
    ] {
        assert_eq!(open(name).err(), Some(PdfError::Encrypted), "{name}");
    }
}
