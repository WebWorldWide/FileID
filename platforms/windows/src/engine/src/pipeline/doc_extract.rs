//! Pure-Rust text extraction for plain-text and Office documents (txt, md, docx, pptx, xlsx) and, with the `pdf-analyze` feature, text-layer PDFs via pdfium. Image-only PDFs go through `shell::ocr`.
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};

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
/// `bytes` is an optional pre-read buffer (the decoder thread reads small files once for hashing and extraction), sparing the zip/text paths a second open. PDF always uses the path because pdfium owns the file handle.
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
        #[cfg(any(feature = "pdf-analyze", feature = "own-pdf"))]
        "pdf" => pdf_text(path),
        _ => None,
    };
    Ok(text.map(truncate_to_max))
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

fn read_plain(path: &Path, bytes: Option<&[u8]>) -> Result<String> {
    if let Some(b) = bytes {
        // Lossy decode: a single bad byte in a large text file shouldn't sink the whole extraction, and keyword extraction and FTS5 snippets handle U+FFFD fine.
        return Ok(String::from_utf8_lossy(b).into_owned());
    }
    // Read at most MAX_TEXT_BYTES (+ a small margin) rather than slurping a multi-GB .txt/.md; lossy decode matches the bytes=Some path.
    let p = crate::util::path_safety::to_extended_length(path);
    let file = std::fs::File::open(&p).with_context(|| format!("open text {}", p.display()))?;
    let mut buf = Vec::with_capacity(MAX_TEXT_BYTES.min(64 * 1024));
    file.take(MAX_TEXT_BYTES as u64 + 4)
        .read_to_end(&mut buf)
        .with_context(|| format!("read text {}", p.display()))?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(any(feature = "pdf-analyze", feature = "own-pdf"))]
fn pdf_text(path: &Path) -> Option<String> {
    #[cfg(feature = "own-pdf")]
    if let Some(text) = crate::pipeline::own_pdf::text(path, MAX_TEXT_BYTES) {
        return Some(text);
    }
    #[cfg(feature = "pdf-analyze")]
    return extract_pdf_text(path).ok();
    #[cfg(not(feature = "pdf-analyze"))]
    None
}

#[cfg(feature = "pdf-analyze")]
fn extract_pdf_text(path: &Path) -> Result<String> {
    use pdfium_render::prelude::Pdfium;

    let p = crate::util::path_safety::to_extended_length(path);
    // Pdfium::default() panics on a missing pdfium.dll. Bind explicitly so a
    // missing or broken DLL becomes a per-file Err, which extract() treats as "no PDF text".
    let bindings = Pdfium::bind_to_system_library()
        .map_err(|e| anyhow::anyhow!("pdfium bind: {e}"))?;
    let pdfium = Pdfium::new(bindings);
    let doc = pdfium
        .load_pdf_from_file(&p, None)
        .with_context(|| format!("pdfium load {}", path.display()))?;
    let mut out = String::new();
    for page in doc.pages().iter() {
        let Ok(text) = page.text() else { continue };
        let s = text.all();
        if !out.is_empty() && !s.is_empty() {
            out.push('\n');
        }
        out.push_str(&s);
        if out.len() > MAX_TEXT_BYTES {
            break;
        }
    }
    Ok(out)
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
        let mut entry = match zip.by_name(member) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let xml = match read_member_bounded(&mut entry, &mut remaining_decompressed) {
            Some(x) => x,
            None => continue,
        };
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

/// Reads one zip member into a String, hard-bounded by `MAX_MEMBER_BYTES` via `take()` on the DECOMPRESSED output so a zip bomb is never fully materialized. Lossy UTF-8.
fn read_member_bounded(entry: impl Read, remaining_decompressed: &mut u64) -> Option<String> {
    let allowed = MAX_MEMBER_BYTES.min(*remaining_decompressed);
    if allowed == 0 {
        return None;
    }
    let mut buf = Vec::new();
    if entry
        .take(allowed.saturating_add(1))
        .read_to_end(&mut buf)
        .is_err()
    {
        return None;
    }
    *remaining_decompressed = (*remaining_decompressed).saturating_sub(buf.len() as u64);
    if buf.len() as u64 > allowed {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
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

fn open_bounded_zip<R: Read + Seek>(mut reader: R, path: &Path) -> Result<zip::ZipArchive<R>> {
    let end = reader.seek(SeekFrom::End(0))?;
    let tail_len = end.min(65_557) as usize;
    reader.seek(SeekFrom::End(-(tail_len as i64)))?;
    let mut tail = vec![0u8; tail_len];
    reader.read_exact(&mut tail)?;
    let eocd = tail
        .windows(4)
        .enumerate()
        .rev()
        .find_map(|(offset, window)| {
            if window != b"PK\x05\x06" || offset + 22 > tail.len() {
                return None;
            }
            let comment_len =
                u16::from_le_bytes([tail[offset + 20], tail[offset + 21]]) as usize;
            (offset + 22 + comment_len == tail.len()).then_some(offset)
        })
        .with_context(|| format!("zip end-of-central-directory record missing: {}", path.display()))?;
    let disk = u16::from_le_bytes([tail[eocd + 4], tail[eocd + 5]]);
    let central_disk = u16::from_le_bytes([tail[eocd + 6], tail[eocd + 7]]);
    let disk_entries = u16::from_le_bytes([tail[eocd + 8], tail[eocd + 9]]) as usize;
    let entries = u16::from_le_bytes([tail[eocd + 10], tail[eocd + 11]]) as usize;
    let central_bytes_u32 = u32::from_le_bytes([
        tail[eocd + 12],
        tail[eocd + 13],
        tail[eocd + 14],
        tail[eocd + 15],
    ]);
    let central_offset_u32 = u32::from_le_bytes([
        tail[eocd + 16],
        tail[eocd + 17],
        tail[eocd + 18],
        tail[eocd + 19],
    ]);
    anyhow::ensure!(
        disk == 0 && central_disk == 0 && disk_entries == entries,
        "multi-disk document archives are not accepted for text extraction"
    );
    anyhow::ensure!(
        entries != u16::MAX as usize
            && central_bytes_u32 != u32::MAX
            && central_offset_u32 != u32::MAX,
        "ZIP64 document archives are not accepted for text extraction"
    );
    anyhow::ensure!(
        entries <= MAX_ARCHIVE_ENTRIES,
        "document archive has {entries} entries; limit is {MAX_ARCHIVE_ENTRIES}"
    );
    let central_bytes = u64::from(central_bytes_u32);
    let central_offset = u64::from(central_offset_u32);
    anyhow::ensure!(
        central_bytes <= MAX_CENTRAL_DIRECTORY_BYTES,
        "document archive central directory exceeds {} bytes",
        MAX_CENTRAL_DIRECTORY_BYTES
    );
    let eocd_absolute = end - tail_len as u64 + eocd as u64;
    anyhow::ensure!(
        central_offset.checked_add(central_bytes) == Some(eocd_absolute),
        "document archive central directory layout is inconsistent"
    );
    if entries > 0 {
        reader.seek(SeekFrom::Start(central_offset))?;
        let mut signature = [0u8; 4];
        reader.read_exact(&mut signature)?;
        anyhow::ensure!(
            &signature == b"PK\x01\x02",
            "document archive central directory signature is invalid"
        );
    }
    reader.seek(SeekFrom::Start(0))?;
    zip::ZipArchive::new(reader).with_context(|| format!("zip open {}", path.display()))
}

fn extract_zip_xml_glob_inner<R: Read + Seek>(
    reader: R,
    path: &Path,
    prefix: &str,
    suffix: &str,
    target_elems: &[&str],
) -> Result<String> {
    let mut zip = open_bounded_zip(reader, path)?;
    let mut names: Vec<String> = zip
        .file_names()
        .take(MAX_ARCHIVE_ENTRIES)
        .filter_map(|n| n.ok())
        .filter(|n| n.starts_with(prefix) && n.ends_with(suffix))
        .take(MAX_GLOB_MEMBERS)
        .map(|n| n.into_owned())
        .collect();
    names.sort();
    let mut out = String::new();
    let mut remaining_decompressed = MAX_ARCHIVE_DECOMPRESSED_BYTES;
    for name in &names {
        let mut entry = match zip.by_name(name) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let xml = match read_member_bounded(&mut entry, &mut remaining_decompressed) {
            Some(x) => x,
            None => continue,
        };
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
    let mut names: Vec<String> = zip
        .file_names()
        .take(MAX_ARCHIVE_ENTRIES)
        .filter_map(|n| n.ok())
        .filter(|n| {
            std::path::Path::new(n.as_ref())
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| {
                    e.eq_ignore_ascii_case("xhtml")
                        || e.eq_ignore_ascii_case("html")
                        || e.eq_ignore_ascii_case("htm")
                })
        })
        .take(MAX_GLOB_MEMBERS)
        .map(String::from)
        .collect();
    names.sort();
    let mut out = String::new();
    let mut remaining_decompressed = MAX_ARCHIVE_DECOMPRESSED_BYTES;
    for name in &names {
        let mut entry = match zip.by_name(name) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let html = match read_member_bounded(&mut entry, &mut remaining_decompressed) {
            Some(h) => h,
            None => continue,
        };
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

/// Walks `xml` with quick-xml's pull parser, accumulating text from every element whose local name is in `target_elems` (namespace prefix ignored): `["w:t", "t"]` matches `<w:t>`, `<a:t>` and bare `<t>`.
fn xml_text_runs(xml: &str, target_elems: &[&str]) -> String {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;

    let matches = |name: &str| -> bool {
        let local = name.rsplit_once(':').map_or(name, |(_, l)| l);
        target_elems.iter().any(|t| {
            let t_local = t.rsplit_once(':').map_or(*t, |(_, l)| l);
            local == t_local
        })
    };

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut depth: u32 = 0;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if matches(&name) {
                    depth += 1;
                }
                if is_inline_break(&name) {
                    push_separator(&mut out);
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if is_inline_break(&name) {
                    push_separator(&mut out);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if matches(&name) && depth > 0 {
                    depth -= 1;
                }
                if is_block_boundary(&name) {
                    push_separator(&mut out);
                }
            }
            Ok(Event::Text(t)) if depth > 0 => {
                // quick-xml 0.41 emits entity refs as separate `GeneralRef`
                // events, so `Text` payloads are already entity-free — a plain
                // charset decode restores the run faithfully.
                if let Ok(s) = t.decode() {
                    out.push_str(&s);
                }
            }
            Ok(Event::GeneralRef(r)) if depth > 0 => {
                // Resolve numeric char refs and the five predefined named entities; drop unknown custom entities.
                if let Ok(Some(ch)) = r.resolve_char_ref() {
                    out.push(ch);
                } else if let Ok(name) = r.decode()
                    && let Some(rep) = quick_xml::escape::resolve_predefined_entity(&name) {
                        out.push_str(rep);
                    }
            }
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
    use std::sync::atomic::{AtomicU64, Ordering};

    static N: AtomicU64 = AtomicU64::new(0);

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
    fn extract_pdf_reads_the_text_layer_without_the_system_pdf_library() {
        let pdf = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n4 0 obj<</Length 44>>stream\nBT /F1 12 Tf 72 700 Td (Quarterly invoice) Tj ET\nendstream endobj\n5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\ntrailer<</Root 1 0 R>>\n";
        let p = tmp_with(".pdf", pdf);
        assert_eq!(extract(&p, None).unwrap().as_deref(), Some("Quarterly invoice"));
        let _ = std::fs::remove_file(&p);
    }

    #[cfg(all(feature = "own-pdf", feature = "pdf-analyze"))]
    #[test]
    fn extract_pdf_falls_back_to_the_previous_reader_when_the_own_reader_declines() {
        let pdf = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n4 0 obj<</Length 52>>stream\nBT /F1 12 Tf 72 700 Td <0001000200030004> Tj ET\nendstream endobj\n5 0 obj<</Type/Font/Subtype/Type0/BaseFont/Mystery/Encoding/Identity-H/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/Mystery/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>endobj\ntrailer<</Root 1 0 R>>\n";
        let p = tmp_with(".pdf", pdf);
        assert_eq!(crate::pipeline::own_pdf::text(&p, MAX_TEXT_BYTES), None);
        let previous = extract_pdf_text(&p).ok().map(truncate_to_max);
        assert_eq!(extract(&p, None).unwrap(), previous);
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
        let mut buf = Vec::new();
        {
            use std::io::Write;
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut buf));
            zw.start_file::<_, ()>(
                "word/document.xml",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zw.write_all(b"<root><w:t>hello docx</w:t></root>").unwrap();
            zw.finish().unwrap();
        }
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
        let mut buf = Vec::new();
        {
            use std::io::Write;
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for i in 0..OVER_CAP {
                zw.start_file::<_, ()>(format!("ppt/slides/slide{i:07}.xml"), opts)
                    .unwrap();
                zw.write_all(b"<p><a:t> </a:t></p>").unwrap();
            }
            zw.finish().unwrap();
        }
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
        let mut buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for i in 0..=MAX_ARCHIVE_ENTRIES {
                zw.start_file::<_, ()>(format!("noise/{i:07}.bin"), opts).unwrap();
            }
            zw.finish().unwrap();
        }
        let err = match open_bounded_zip(Cursor::new(&buf), Path::new("too-many.docx")) {
            Ok(_) => panic!("entry count over the cap must fail before ZipArchive parses it"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("entries"));
    }

    #[test]
    fn archive_preflight_rejects_fake_eocd_inside_the_real_comment() {
        let mut buf = Vec::new();
        {
            use std::io::Write;
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut buf));
            zw.start_file::<_, ()>(
                "word/document.xml",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
            zw.write_all(b"<w:t>safe</w:t>").unwrap();
            zw.finish().unwrap();
        }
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
}
