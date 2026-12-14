//! Pure-Rust text extraction for plain-text and Office documents (txt, md, docx, pptx, xlsx) and, with the `own-pdf` feature, text-layer PDFs via `fileid-pdf`. Image-only PDFs go through `shell::ocr`.
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use crate::util::error::{format_err, Context, Result};
use fileid_zip::{Archive, Limits};

/// Soft cap on text extracted per file: enough for keyword/NER extraction and a useful FTS5 snippet without bloating the DB.
pub(crate) const MAX_TEXT_BYTES: usize = 256 * 1024;

/// Hard cap on the RAW bytes decompressed from any single zip member
/// (Office files are zips). Generous enough for legitimate XML markup overhead
/// (a 256 KB-text slide carries far less than this), but bounds a zip bomb —
/// a member that decompresses to gigabytes must never be fully materialized.
/// Enforced both via the member's declared uncompressed size AND a hard
/// `take()` on the reader (defends against a lying header).
const MAX_MEMBER_BYTES: u64 = 16 * 1024 * 1024;
/// Bound total ZIP data expanded while extracting one document. Per-member
/// limits alone let many individually small slides form a ZIP bomb.
const MAX_ARCHIVE_DECOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;

/// Cap on glob-matched members iterated (e.g. `ppt/slides/`). A crafted .pptx can list millions of `slideN.xml` entries and sorting + parsing them burns unbounded CPU even with the per-member byte cap; `out` saturates at MAX_TEXT_BYTES long before any real deck reaches this, so it is a pure DoS guard.
const MAX_GLOB_MEMBERS: usize = 5_000;
const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_CENTRAL_DIRECTORY_BYTES: u64 = 32 * 1024 * 1024;

/// Extracts text from `path` based on extension. `Ok(None)` for both unsupported document types (e.g. legacy `.doc`) and non-documents; callers don't distinguish.
///
/// `bytes` is an optional pre-read buffer (the decoder thread reads small files once for hashing and extraction), sparing the zip/text/PDF paths a second open.
pub(crate) fn extract(path: &Path, bytes: Option<&[u8]>) -> Result<Option<String>> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = match ext.as_str() {
        // Plain text: notes + source code + prose markup.
        "txt" | "md" | "swift" | "py" | "rb" | "js" | "jsx" | "ts" | "tsx" | "java" | "kt"
        | "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" | "cs" | "go" | "rs" | "php"
        | "sh" | "bash" | "zsh" | "sql" | "scala" | "m" | "mm" | "r" | "jl" | "lua" | "dart"
        | "vue" | "pl" | "pm" | "ps1" | "tex" | "bib" | "rst" | "org" | "adoc" | "csv" | "tsv" | "log" | "markdown"
        | "text" | "json" | "yaml" | "yml" | "toml" | "xml" => {
            Some(read_plain(path, bytes)?)
        }
        "html" | "htm" => Some(html_to_text(&read_plain(path, bytes)?)),
        "docx" => Some(extract_zip_xml(path, bytes, &["word/document.xml"], &["w:t"])?),
        "odt" => Some(extract_zip_xml(path, bytes, &["content.xml"], &["p", "h", "span"])?),
        "pptx" => Some(extract_zip_xml_glob(path, bytes, "ppt/slides/slide", ".xml", &["a:t"])?),
        "xlsx" => Some(extract_zip_xml(path, bytes, &["xl/sharedStrings.xml"], &["t"])?),
        "epub" => Some(extract_epub(path, bytes)?),
        #[cfg(feature = "own-pdf")]
        "pdf" => match bytes {
            Some(bytes) => crate::pipeline::own_pdf::text_without_fallback_from_bytes(bytes.to_vec(), MAX_TEXT_BYTES),
            None => crate::pipeline::own_pdf::text_without_fallback(path, MAX_TEXT_BYTES),
        },
        _ => None,
    };
    Ok(text.map(truncate_to_max))
}

/// Like [`extract`], taking ownership of pre-read bytes so PDFs pass their buffer directly to `fileid-pdf` without copying or re-reading from disk.
pub(crate) fn extract_owned(path: &Path, bytes: Option<Vec<u8>>) -> Result<Option<String>> {
    if path.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        #[cfg(feature = "own-pdf")]
        {
            let text = match bytes {
                Some(bytes) => crate::pipeline::own_pdf::text_without_fallback_from_bytes(bytes, MAX_TEXT_BYTES),
                None => crate::pipeline::own_pdf::text_without_fallback(path, MAX_TEXT_BYTES),
            };
            return Ok(text.map(truncate_to_max));
        }
        #[cfg(not(feature = "own-pdf"))]
        {
            let _ = bytes;
            return Ok(None);
        }
    }
    extract(path, bytes.as_deref())
}

fn truncate_to_max(mut t: String) -> String {
    if t.len() > MAX_TEXT_BYTES {
        // String::truncate panics off a char boundary, so clamp the cut point
        // down to one BEFORE truncating (floor_char_boundary isn't stable yet).
        let mut n = MAX_TEXT_BYTES;
        while !t.is_char_boundary(n) {
            n -= 1;
        }
        t.truncate(n);
    }
    t
}

fn html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() / 2);
    let mut i = 0;
    while i < html.len() {
        let rest = &html[i..];
        if rest.starts_with('<') {
            if rest.starts_with("<!--") {
                i += rest.find("-->").map_or(rest.len(), |end| end + 3);
                continue;
            }
            let skip = ["script", "style", "head"].iter().find(|tag| {
                let open = format!("<{tag}");
                lower[i..].starts_with(&open)
                    && lower.as_bytes().get(i + open.len()).is_none_or(|b| matches!(b, b'>' | b'/') || b.is_ascii_whitespace())
            });
            if let Some(tag) = skip {
                let close = format!("</{tag}");
                i += lower[i..].find(&close).map_or(rest.len(), |end| end + rest[end..].find('>').map_or(rest.len() - end, |gt| gt + 1));
                continue;
            }
            i += rest.find('>').map_or(rest.len(), |end| end + 1);
            out.push(' ');
            continue;
        }
        let next = rest.find('<').unwrap_or(rest.len());
        out.push_str(&rest[..next]);
        i += next;
    }
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text-file bytes as a string. A byte-order mark selects UTF-16 LE/BE (Notepad's "Unicode", Windows PowerShell's
/// `>` redirect) and is not kept; everything else is lossy UTF-8, so a stray bad byte becomes U+FFFD instead of
/// failing the file. An odd trailing UTF-16 byte (a read cut at the size cap) is dropped.
pub fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        char::decode_utf16(rest.as_chunks::<2>().0.iter().map(|&pair| unit(pair)))
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn read_plain(path: &Path, bytes: Option<&[u8]>) -> Result<String> {
    if let Some(b) = bytes {
        return Ok(decode_text(b));
    }
    // Read at most MAX_TEXT_BYTES (+ a small margin) rather than slurping a multi-GB .txt/.md; lossy decode matches the bytes=Some path.
    let p = crate::util::path_safety::to_extended_length(path);
    let file = std::fs::File::open(&p).with_context(|| format!("open text {}", p.display()))?;
    let mut buf = Vec::with_capacity(MAX_TEXT_BYTES.min(64 * 1024));
    file.take(MAX_TEXT_BYTES as u64 + 4)
        .read_to_end(&mut buf)
        .with_context(|| format!("read text {}", p.display()))?;
    Ok(decode_text(&buf))
}

fn extract_zip_xml(
    path: &Path,
    bytes: Option<&[u8]>,
    members: &[&str],
    target_elems: &[&str],
) -> Result<String> {
    if let Some(b) = bytes {
        extract_zip_xml_inner(Cursor::new(b), path, members, target_elems)
    } else {
        let p = crate::util::path_safety::to_extended_length(path);
        let file = std::fs::File::open(&p)?;
        extract_zip_xml_inner(file, path, members, target_elems)
    }
}

fn extract_zip_xml_inner<R: Read + Seek>(
    reader: R,
    path: &Path,
    members: &[&str],
    target_elems: &[&str],
) -> Result<String> {
    let mut zip = open_bounded_zip(reader, path)?;
    let mut out = String::new();
    let mut remaining_decompressed = MAX_ARCHIVE_DECOMPRESSED_BYTES;
    for member in members {
        let Some(index) = zip.index_of(member) else { continue };
        let Some(xml) = read_member_bounded(&mut zip, index, &mut remaining_decompressed) else { continue };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&xml_text_runs(&xml, target_elems));
        if out.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    Ok(out)
}

/// Reads one zip member into a String, bounded by `MAX_MEMBER_BYTES` and the archive's remaining budget; the reader never decompresses past the size the member declares, so a zip bomb is never fully materialized. Lossy UTF-8.
fn read_member_bounded<R: Read + Seek>(archive: &mut Archive<R>, index: usize, remaining_decompressed: &mut u64) -> Option<String> {
    let allowed = MAX_MEMBER_BYTES.min(*remaining_decompressed);
    if allowed == 0 {
        return None;
    }
    let bytes = archive.read_entry(index, allowed).ok()?;
    *remaining_decompressed = (*remaining_decompressed).saturating_sub(bytes.len() as u64);
    Some(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

fn extract_zip_xml_glob(
    path: &Path,
    bytes: Option<&[u8]>,
    prefix: &str,
    suffix: &str,
    target_elems: &[&str],
) -> Result<String> {
    if let Some(b) = bytes {
        extract_zip_xml_glob_inner(Cursor::new(b), path, prefix, suffix, target_elems)
    } else {
        let p = crate::util::path_safety::to_extended_length(path);
        let file = std::fs::File::open(&p)?;
        extract_zip_xml_glob_inner(file, path, prefix, suffix, target_elems)
    }
}

fn open_bounded_zip<R: Read + Seek>(reader: R, path: &Path) -> Result<Archive<R>> {
    let limits = Limits {
        max_entries: MAX_ARCHIVE_ENTRIES,
        max_central_directory_bytes: MAX_CENTRAL_DIRECTORY_BYTES,
        allow_zip64: false,
    };
    Archive::new(reader, &limits).map_err(|error| format_err!("zip open {}: {error}", path.display()))
}

fn extract_zip_xml_glob_inner<R: Read + Seek>(
    reader: R,
    path: &Path,
    prefix: &str,
    suffix: &str,
    target_elems: &[&str],
) -> Result<String> {
    let mut zip = open_bounded_zip(reader, path)?;
    let mut members: Vec<(String, usize)> = zip
        .entries()
        .enumerate()
        .take(MAX_ARCHIVE_ENTRIES)
        .filter(|(_, entry)| entry.name().starts_with(prefix) && entry.name().ends_with(suffix))
        .take(MAX_GLOB_MEMBERS)
        .map(|(index, entry)| (entry.name().to_owned(), index))
        .collect();
    crate::util::sort::sort(&mut members);
    let mut out = String::new();
    let mut remaining_decompressed = MAX_ARCHIVE_DECOMPRESSED_BYTES;
    for (_, index) in &members {
        let Some(xml) = read_member_bounded(&mut zip, *index, &mut remaining_decompressed) else { continue };
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&xml_text_runs(&xml, target_elems));
        if out.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    Ok(out)
}

/// EPUB → text: the tag-stripped text of its (x)html members in sorted reading order, bounded like the OOXML globs.
fn extract_epub(path: &Path, bytes: Option<&[u8]>) -> Result<String> {
    if let Some(b) = bytes {
        extract_epub_inner(Cursor::new(b), path)
    } else {
        let p = crate::util::path_safety::to_extended_length(path);
        let file = std::fs::File::open(&p)?;
        extract_epub_inner(file, path)
    }
}

fn extract_epub_inner<R: Read + Seek>(reader: R, path: &Path) -> Result<String> {
    let mut zip = open_bounded_zip(reader, path)?;
    let mut members: Vec<(String, usize)> = zip
        .entries()
        .enumerate()
        .take(MAX_ARCHIVE_ENTRIES)
        .filter(|(_, entry)| {
            std::path::Path::new(entry.name())
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    e.eq_ignore_ascii_case("xhtml")
                        || e.eq_ignore_ascii_case("html")
                        || e.eq_ignore_ascii_case("htm")
                })
        })
        .take(MAX_GLOB_MEMBERS)
        .map(|(index, entry)| (entry.name().to_owned(), index))
        .collect();
    crate::util::sort::sort(&mut members);
    let mut out = String::new();
    let mut remaining_decompressed = MAX_ARCHIVE_DECOMPRESSED_BYTES;
    for (_, index) in &members {
        let Some(html) = read_member_bounded(&mut zip, *index, &mut remaining_decompressed) else { continue };
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&strip_tags(&html));
        if out.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    Ok(out)
}

/// Strips XML/HTML tags (each becomes a space) and collapses whitespace. Leaves entities (`&amp;`) as-is.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    let mut last_ws = true; // suppress leading + run whitespace
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !last_ws {
                    out.push(' ');
                    last_ws = true;
                }
            }
            _ if in_tag => {}
            c if c.is_whitespace() => {
                if !last_ws {
                    out.push(' ');
                    last_ws = true;
                }
            }
            c => {
                out.push(c);
                last_ws = false;
            }
        }
    }
    out.trim().to_string()
}

fn local_name(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// A paragraph, heading or shared-string entry ends a word; a run (`w:r`, `a:r`, `text:span`) does not, because Office splits one word across several runs.
fn is_block_boundary(name: &str) -> bool {
    matches!(local_name(name), "p" | "h" | "si")
}

fn is_inline_break(name: &str) -> bool {
    matches!(local_name(name), "tab" | "br" | "line-break")
}

fn push_separator(out: &mut String) {
    if !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
}

/// Walks `xml` with the in-house tokenizer, accumulating text from every element whose local name is in `target_elems` (namespace prefix ignored): `["w:t", "t"]` matches `<w:t>`, `<a:t>` and bare `<t>`.
fn xml_text_runs(xml: &str, target_elems: &[&str]) -> String {
    use fileid_meta::xml::{Event, Reader, resolve_reference};

    let matches = |name: &str| -> bool {
        let local = name.rsplit_once(':').map_or(name, |(_, l)| l);
        target_elems.iter().any(|t| {
            let t_local = t.rsplit_once(':').map_or(*t, |(_, l)| l);
            local == t_local
        })
    };

    let mut reader = Reader::new(xml);
    let mut out = String::new();
    let mut depth: u32 = 0;
    loop {
        match reader.next_event() {
            Ok(Event::Start(name)) => {
                if matches(name) {
                    depth += 1;
                }
                if is_inline_break(name) {
                    push_separator(&mut out);
                }
            }
            Ok(Event::Empty(name)) => {
                if is_inline_break(name) {
                    push_separator(&mut out);
                }
            }
            Ok(Event::End(name)) => {
                if matches(name) && depth > 0 {
                    depth -= 1;
                }
                if is_block_boundary(name) {
                    push_separator(&mut out);
                }
            }
            Ok(Event::Text(text)) if depth > 0 => out.push_str(text),
            // Numeric character references and the five predefined entities; declared entities are dropped.
            Ok(Event::Reference(name)) if depth > 0 => out.extend(resolve_reference(name)),
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        if out.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fileid_zip::writer::{Builder, Method};
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

    fn utf16_bytes(text: &str, big_endian: bool) -> Vec<u8> {
        let mut out = if big_endian { vec![0xFE, 0xFF] } else { vec![0xFF, 0xFE] };
        for unit in text.encode_utf16() {
            out.extend(if big_endian { unit.to_be_bytes() } else { unit.to_le_bytes() });
        }
        out
    }

    #[test]
    fn text_with_a_byte_order_mark_decodes_without_it() {
        let text = "Quarterly invoice — naïve 東京 📷";
        let mut utf8 = vec![0xEF, 0xBB, 0xBF];
        utf8.extend(text.as_bytes());
        assert_eq!(decode_text(&utf8), text);
        assert_eq!(decode_text(&utf16_bytes(text, false)), text);
        assert_eq!(decode_text(&utf16_bytes(text, true)), text);
        let mut cut = utf16_bytes(text, false);
        cut.push(0x41);
        assert_eq!(decode_text(&cut), text, "an odd trailing byte from the size cap is dropped");
    }

    #[test]
    fn text_without_a_byte_order_mark_is_unchanged() {
        assert_eq!(decode_text(b"plain ascii"), "plain ascii");
        assert_eq!(decode_text("naïve".as_bytes()), "naïve");
        assert_eq!(decode_text(b"bad \xFF byte"), "bad \u{FFFD} byte");
        assert_eq!(decode_text(b""), "");
        assert_eq!(decode_text(&[0xFF]), "\u{FFFD}");
    }

    #[test]
    fn utf16_text_files_extract_through_both_read_paths() {
        let text = "meeting notes 東京";
        for big_endian in [false, true] {
            let bytes = utf16_bytes(text, big_endian);
            let path = tmp_with(".txt", &bytes);
            assert_eq!(extract(&path, None).unwrap().as_deref(), Some(text));
            assert_eq!(extract(&path, Some(&bytes)).unwrap().as_deref(), Some(text));
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn strip_tags_keeps_text_drops_markup() {
        let html = "<html><body><h1>Moby Dick</h1>\n<p>Call me  Ishmael.</p></body></html>";
        assert_eq!(strip_tags(html), "Moby Dick Call me Ishmael.");
        assert_eq!(strip_tags("<p>a</p><p>b</p>"), "a b");
        assert_eq!(strip_tags("   <i></i>   "), "");
    }

    fn tmp_with(suffix: &str, body: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "fileid-doc-{}-{}{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            suffix
        ));
        std::fs::write(&p, body).unwrap();
        p
    }

    #[test]
    fn extract_text_file_passes_through() {
        let p = tmp_with(".txt", b"hello world");
        let t = extract(&p, None).unwrap().unwrap();
        assert_eq!(t, "hello world");
        let _ = std::fs::remove_file(&p);
    }

    #[cfg(feature = "own-pdf")]
    #[test]
    fn extract_pdf_reads_the_text_layer() {
        let pdf = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n4 0 obj<</Length 44>>stream\nBT /F1 12 Tf 72 700 Td (Quarterly invoice) Tj ET\nendstream endobj\n5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\ntrailer<</Root 1 0 R>>\n";
        let p = tmp_with(".pdf", pdf);
        assert_eq!(extract(&p, None).unwrap().as_deref(), Some("Quarterly invoice"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn extract_markdown_keeps_words() {
        let p = tmp_with(".md", b"# Heading\n\nBody text with **bold** parts.");
        let t = extract(&p, None).unwrap().unwrap();
        assert!(t.contains("Body"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn html_keeps_visible_text_only() {
        let page = "<html><head><title>Hidden</title><style>p{color:red}</style></head><body><!-- note --><h1>Trip &amp; Tour</h1><script>var secret=1;</script><p>Day&nbsp;one <b>sunny</b></p></body></html>";
        assert_eq!(html_to_text(page), "Trip & Tour Day one sunny");
        assert_eq!(html_to_text("plain <b>text"), "plain text");
        assert_eq!(html_to_text("<p>unclosed <script>x"), "unclosed");
    }

    #[test]
    fn extract_unsupported_extension_yields_none() {
        let p = tmp_with(".jpg", b"fake");
        let t = extract(&p, None).unwrap();
        assert!(t.is_none());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn extract_text_bytes_equivalent_to_path() {
        let body = b"hello bytes path equivalence";
        let p = tmp_with(".txt", body);
        let via_path = extract(&p, None).unwrap().unwrap();
        let via_bytes = extract(&p, Some(body)).unwrap().unwrap();
        assert_eq!(via_path, via_bytes);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn extract_zip_bytes_equivalent_to_path() {
        let mut builder = Builder::new();
        builder.file("word/document.xml", b"<root><w:t>hello docx</w:t></root>", Method::Deflate);
        let buf = builder.finish();
        let p = tmp_with(".docx", &buf);
        let via_path = extract(&p, None).unwrap().unwrap();
        let via_bytes = extract(&p, Some(&buf)).unwrap().unwrap();
        assert_eq!(via_path, via_bytes);
        assert!(via_bytes.contains("hello docx"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn xml_text_runs_collects_only_target_elements() {
        let xml = r"<root><w:t>hello </w:t><meta>skip</meta><w:t>world</w:t></root>";
        let out = xml_text_runs(xml, &["w:t"]);
        assert!(out.contains("hello"));
        assert!(out.contains("world"));
        assert!(!out.contains("skip"));
    }

    #[test]
    fn xml_text_runs_matches_local_name_across_namespaces() {
        let xml = r#"<a:p xmlns:a="x"><a:t>aa</a:t><b:t xmlns:b="y">bb</b:t></a:p>"#;
        let out = xml_text_runs(xml, &["t"]);
        assert!(out.contains("aa"));
        assert!(out.contains("bb"));
    }


    #[test]
    fn a_word_split_across_office_runs_stays_one_word() {
        let docx = r#"<w:body><w:p><w:r><w:t>Docu</w:t></w:r><w:r><w:t>ment</w:t></w:r></w:p><w:p><w:r><w:t>next</w:t></w:r></w:p></w:body>"#;
        assert_eq!(xml_text_runs(docx, &["w:t"]).trim(), "Document next");
        let odt = r#"<text:p>Docu<text:span>ment</text:span></text:p><text:p>two</text:p>"#;
        assert_eq!(xml_text_runs(odt, &["p", "h", "span"]).trim(), "Document two");
        let xlsx = r#"<sst><si><r><t>Docu</t></r><r><t>ment</t></r></si><si><t>cell</t></si></sst>"#;
        assert_eq!(xml_text_runs(xlsx, &["t"]).trim(), "Document cell");
        let tabbed = r#"<w:p><w:r><w:t>a</w:t><w:tab/><w:t>b</w:t></w:r></w:p>"#;
        assert_eq!(xml_text_runs(tabbed, &["w:t"]).trim(), "a b");
    }

    #[test]
    fn html_header_and_styles_like_tags_are_not_skipped_as_head_or_style() {
        let page = "<html><header>Site name</header><body><p>Body text stays</p></body></html>";
        assert_eq!(html_to_text(page), "Site name Body text stays");
        assert_eq!(html_to_text("<heading>Open <p>kept</p>"), "Open kept");
        assert_eq!(html_to_text("<html><head><title>t</title></head><body>shown</body></html>"), "shown");
        assert_eq!(html_to_text("<style>p{}</style><scripture>verse</scripture>"), "verse");
    }
    #[test]
    fn xml_text_runs_resolves_entities() {
        // Text runs must be entity-decoded (predefined + numeric).
        let xml = r"<root><w:t>Tom &amp; Jerry &#8217;s day &lt;3</w:t></root>";
        let out = xml_text_runs(xml, &["w:t"]);
        assert_eq!(out.trim(), "Tom & Jerry \u{2019}s day <3");
    }

    #[test]
    fn pptx_glob_member_iteration_is_capped() {
        // A zip-bomb-shaped pptx with 2× MAX_GLOB_MEMBERS slide members, each emitting one space plus a '\n' separator. The matched set stays under MAX_TEXT_BYTES so the byte cap can't mask the count cap; we count emitted member segments (order-independent).
        const OVER_CAP: usize = MAX_GLOB_MEMBERS * 2;
        let mut builder = Builder::new();
        for i in 0..OVER_CAP {
            builder.file(&format!("ppt/slides/slide{i:07}.xml"), b"<p><a:t> </a:t></p>", Method::Stored);
        }
        let buf = builder.finish();
        let path = std::path::Path::new("bomb.pptx");
        let out = extract_zip_xml_glob_inner(
            Cursor::new(&buf),
            path,
            "ppt/slides/slide",
            ".xml",
            &["a:t"],
        )
        .unwrap();
        let processed = out.matches('\n').count() + 1;
        assert!(
            processed <= MAX_GLOB_MEMBERS,
            "member iteration must stop at MAX_GLOB_MEMBERS, processed {processed}"
        );
        assert!(out.len() < MAX_TEXT_BYTES, "byte cap must not have masked the count cap");
    }

    #[test]
    fn archive_entry_preflight_rejects_central_directory_amplification() {
        let mut builder = Builder::new();
        for i in 0..=MAX_ARCHIVE_ENTRIES {
            builder.file(&format!("noise/{i:07}.bin"), b"", Method::Stored);
        }
        let buf = builder.finish();
        let err = match open_bounded_zip(Cursor::new(&buf), Path::new("too-many.docx")) {
            Ok(_) => panic!("entry count over the cap must fail before the central directory is parsed"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("entries"));
    }

    #[test]
    fn archive_preflight_rejects_fake_eocd_inside_the_real_comment() {
        let mut builder = Builder::new();
        builder.file("word/document.xml", b"<w:t>safe</w:t>", Method::Deflate);
        let mut buf = builder.finish();
        let real_eocd = buf
            .windows(4)
            .rposition(|window| window == b"PK\x05\x06")
            .unwrap();
        buf[real_eocd + 20..real_eocd + 22].copy_from_slice(&22u16.to_le_bytes());
        let mut fake_eocd = [0u8; 22];
        fake_eocd[..4].copy_from_slice(b"PK\x05\x06");
        buf.extend_from_slice(&fake_eocd);

        let err = match open_bounded_zip(Cursor::new(&buf), Path::new("fake-comment.docx")) {
            Ok(_) => panic!("a fake EOCD in the real comment must not bypass preflight"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("layout"));
    }

    #[test]
    fn zip64_document_archives_are_refused() {
        let mut builder = Builder::new().zip64();
        builder.file("word/document.xml", b"<w:t>text</w:t>", Method::Stored);
        let buf = builder.finish();
        let err = open_bounded_zip(Cursor::new(&buf), Path::new("big.docx")).err().expect("ZIP64 must be refused");
        assert!(err.to_string().contains("ZIP64"));
    }

    #[test]
    fn an_encrypted_member_is_skipped_and_the_rest_of_the_document_is_read() {
        let mut builder = Builder::new();
        builder.encrypted("word/header.xml", b"secret");
        builder.file("word/document.xml", b"<w:t>readable</w:t>", Method::Deflate);
        let buf = builder.finish();
        let out = extract_zip_xml_inner(Cursor::new(&buf), Path::new("a.docx"), &["word/header.xml", "word/document.xml"], &["w:t"]).unwrap();
        assert_eq!(out.trim(), "readable");
    }

    #[test]
    fn a_member_that_inflates_past_its_declared_size_yields_no_text() {
        let big = vec![b'a'; 200_000];
        let mut builder = Builder::new();
        builder.raw_deflate("word/document.xml", &fileid_zip::writer::deflate(&big), 100, 0);
        let buf = builder.finish();
        let out = extract_zip_xml_inner(Cursor::new(&buf), Path::new("lie.docx"), &["word/document.xml"], &["w:t"]).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn truncate_respects_char_boundary() {
        let s = "é".repeat(200_000);
        let truncated = truncate_to_max(s);
        assert!(truncated.len() <= MAX_TEXT_BYTES);
        assert!(truncated.chars().all(|c| c == 'é'));
    }

    #[test]
    fn truncate_handles_cut_inside_multibyte_char() {
        // 3-byte chars: MAX_TEXT_BYTES (262144) % 3 == 1, so the byte cut
        // always lands mid-char, which would panic in String::truncate without
        // the boundary clamp.
        let s = "夏".repeat(100_000);
        let truncated = truncate_to_max(s);
        assert!(truncated.len() <= MAX_TEXT_BYTES);
        assert!(truncated.len() > MAX_TEXT_BYTES - 4);
        assert!(truncated.chars().all(|c| c == '夏'));
    }

    #[test]
    fn read_member_bounded_handles_valid_and_invalid_utf8() {
        let mut builder = Builder::new();
        builder.file("word/valid.xml", "<w:t>café</w:t>".as_bytes(), Method::Deflate);
        builder.file("word/lossy.xml", b"<w:t>ok\xFFbad</w:t>", Method::Stored);
        let buf = builder.finish();
        let mut zip = open_bounded_zip(Cursor::new(&buf), Path::new("utf8.docx")).unwrap();
        let mut rem = MAX_ARCHIVE_DECOMPRESSED_BYTES;
        let valid_idx = zip.index_of("word/valid.xml").unwrap();
        let valid = read_member_bounded(&mut zip, valid_idx, &mut rem).unwrap();
        assert_eq!(valid, "<w:t>café</w:t>");
        let lossy_idx = zip.index_of("word/lossy.xml").unwrap();
        let lossy = read_member_bounded(&mut zip, lossy_idx, &mut rem).unwrap();
        assert_eq!(lossy, "<w:t>ok\u{FFFD}bad</w:t>");
    }

    #[cfg(feature = "own-pdf")]
    #[test]
    fn extract_owned_reuses_preread_pdf_bytes_without_opening_path() {
        let pdf = fileid_pdf::testkit::text_pdf(&["Reused PDF buffer"]);
        let text = extract_owned(Path::new("/nonexistent/does-not-exist.pdf"), Some(pdf))
            .unwrap()
            .expect("pdf text from pre-read bytes");
        assert_eq!(text, "Reused PDF buffer");
    }
}
