//! Decides when a file's text deserves a careful read. This engine's OCR has no handwriting tier, so the VLM transcription is its handwriting path.

use fileid_sqlite::{params, Connection, OptionalExtension};

pub(crate) const MINIMUM_READABLE_CHARACTERS: usize = 24;
const GARBLED_SHARE_THRESHOLD: f64 = 0.3;
/// Linux has no OS text reader; Windows and macOS read printed text natively and leave the vision model to handwriting.
const VLM_IS_THE_ONLY_TEXT_READER: bool = cfg!(target_os = "linux");
const MAX_TRANSCRIPTION_CHARACTERS: usize = 4_000;

const HANDWRITING_HINTS: &[&str] = &[
    "handwriting", "whiteboard", "blackboard", "chalkboard", "chalk", "sticky note", "notebook", "notepad", "note",
    "manuscript", "calligraphy", "signature", "journal", "diary", "letter", "envelope", "postcard", "greeting card",
];

const PAPER_HINTS: &[&str] = &[
    "document", "printed page", "paper", "receipt", "bill", "form", "contract", "certificate", "recipe", "list", "menu",
    "newspaper", "poster", "screenshot", "sign", "diagram", "calendar", "checkbook", "text", "presentation", "writing",
    "write",
];

pub(crate) const TRANSCRIPTION_PROMPT: &str = "Transcribe every word of handwritten or printed text visible in this image, exactly as written, one line per line of text. Do not describe the image and do not guess at illegible words. If there is no readable text, reply NONE. End with one final line: HANDWRITTEN: yes if most of the text is handwritten, otherwise HANDWRITTEN: no.";

fn normalized(tag: &str) -> String {
    tag.to_lowercase().replace('_', " ").trim().to_owned()
}

pub(crate) fn is_text_bearing<S: AsRef<str>>(tags: &[S]) -> bool {
    tags.iter().any(|t| {
        let tag = normalized(t.as_ref());
        HANDWRITING_HINTS.contains(&tag.as_str()) || PAPER_HINTS.contains(&tag.as_str())
    })
}

/// A scanner-shaped page (US Letter 11:8.5 or A4 √2, either orientation) with no
/// camera EXIF. Tight bands, because 4:3 is every camera-less phone export.
pub(crate) fn is_document_shape(width: u32, height: u32, has_camera: bool) -> bool {
    if has_camera || width == 0 || height == 0 {
        return false;
    }
    let ratio = f64::from(width.max(height)) / f64::from(width.min(height));
    (ratio - 11.0 / 8.5).abs() < 0.015 || (ratio - std::f64::consts::SQRT_2).abs() < 0.015
}

/// Latin, Latin-1, Latin Extended and Latin Extended Additional: the scripts where five consonants in a row means a mangled read. Keep in step with the Mac adapter's TextReading.isLatinLetter.
fn is_latin_letter(c: char) -> bool {
    c.is_alphabetic() && (u32::from(c) < 0x0250 || (0x1E00..=0x1EFF).contains(&u32::from(c)))
}

fn is_garbled_word(raw: &str) -> bool {
    let word = raw.trim_matches(|c: char| ".,:;!?'\"()[]{}".contains(c));
    let chars: Vec<char> = word.chars().collect();
    if chars.iter().filter(|c| c.is_alphabetic()).count() < 2 {
        return false;
    }
    let mut consonant_run = 0;
    for (index, &char) in chars.iter().enumerate() {
        if index > 0 {
            let previous = chars[index - 1];
            if previous.is_lowercase() && char.is_uppercase() {
                return true;
            }
            if char.is_lowercase()
                && index >= 2
                && previous.is_uppercase()
                && chars[index - 2].is_uppercase()
                && !(char == 's' && index == chars.len() - 1)
            {
                return true;
            }
            if !char.is_alphabetic()
                && !char.is_numeric()
                && !"'-.".contains(char)
                && previous.is_alphabetic()
                && chars.get(index + 1).is_some_and(|c| c.is_alphabetic())
            {
                return true;
            }
        }
        if is_latin_letter(char) && !"aeiouyAEIOUY".contains(char) {
            consonant_run += 1;
            if consonant_run >= 5 {
                return true;
            }
        } else {
            consonant_run = 0;
        }
    }
    false
}

pub(crate) fn garbled(text: &str) -> (usize, f64) {
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .collect();
    if words.is_empty() {
        return (0, 0.0);
    }
    let count = words.iter().filter(|w| is_garbled_word(w)).count();
    (count, count as f64 / words.len() as f64)
}

/// A file name or format that says "screenshot or scan": the part of the OCR gate that needs no pixels. Camera photos never qualify.
pub(crate) fn path_suggests_text(path: &std::path::Path, has_camera: bool) -> bool {
    if has_camera {
        return false;
    }
    let lower = path.file_name().and_then(|f| f.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    ["screenshot", "screen shot", "scan", "receipt", "invoice", "document"].iter().any(|word| lower.contains(word))
        || path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("png"))
}

/// Deep Analyze: should the VLM transcribe this file's text? Text-bearing images
/// whose stored reading is missing, short or mangled, and PDFs with no text layer
/// and no OCR. Never repeats a VLM transcription. `looks_like_text` widens the
/// image test to screenshots and scans where the vision model is the only reader (Linux).
pub(crate) fn needs_transcription<S: AsRef<str>>(
    kind: &str,
    tags: &[S],
    ocr_text: Option<&str>,
    ocr_source: Option<&str>,
    has_doc_text: bool,
    looks_like_text: bool,
) -> bool {
    if ocr_source == Some("vlm") {
        return false;
    }
    let compact = ocr_text.unwrap_or("").trim();
    let length = compact.chars().count();
    match kind {
        "pdf" => !has_doc_text && length < MINIMUM_READABLE_CHARACTERS,
        "image" => {
            (looks_like_text || is_text_bearing(tags))
                && (length < MINIMUM_READABLE_CHARACTERS || garbled(compact).1 >= GARBLED_SHARE_THRESHOLD)
        }
        _ => false,
    }
}

pub(crate) fn parse_transcription(raw: &str) -> Option<(String, bool)> {
    let mut handwritten = false;
    let mut lines = Vec::new();
    for line in raw.replace('\r', "").split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("```") {
            continue;
        }
        let upper = trimmed.to_uppercase();
        if let Some(rest) = upper.strip_prefix("HANDWRITTEN:") {
            handwritten = rest.trim().starts_with("YES");
            continue;
        }
        lines.push(trimmed.to_owned());
    }
    let text: String = lines.join("\n").chars().take(MAX_TRANSCRIPTION_CHARACTERS).collect();
    let text = text.trim().to_owned();
    let folded = text.to_uppercase();
    let folded = folded.trim_matches(|c| c == '.' || c == ' ');
    if text.is_empty() || folded == "NONE" || folded.starts_with("NO READABLE TEXT") || folded.starts_with("THE IMAGE") {
        return None;
    }
    Some((text, handwritten))
}

/// Output bound for one read: roughly the 4,000 characters kept after parsing.
#[cfg(any(test, target_os = "linux"))]
pub(crate) const READ_MAX_TOKENS: u32 = 320;

/// Reads the text in one image through the resident vision model, in the shape
/// the OS readers return: trimmed plain text, empty when the model sees none.
#[cfg(any(test, target_os = "linux"))]
pub(crate) async fn read_text_with_model(
    model: &str,
    image: &std::path::Path,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> crate::util::error::Result<String> {
    #[cfg(feature = "http")]
    {
        let lease = crate::models::resident_service::ResidentService::shared().acquire(model, cancel.clone()).await?;
        let reply = lease.complete_with_cancel(image, TRANSCRIPTION_PROMPT, READ_MAX_TOKENS, cancel).await;
        if let Err(error) = lease.finish(reply.is_ok()).await {
            fileid_log::warn!(?error, "releasing the text-reading model failed");
        }
        Ok(parse_transcription(&reply?).map(|(text, _)| text).unwrap_or_default())
    }
    #[cfg(not(feature = "http"))]
    {
        let _ = (model, image, cancel);
        Ok(String::new())
    }
}

pub(crate) fn transcription_candidate(conn: &Connection, file_id: i64) -> fileid_sqlite::Result<bool> {
    let row: Option<(String, Option<String>, Option<String>, bool, String, bool)> = conn
        .query_row(
            "SELECT f.kind,o.text,o.source,EXISTS(SELECT 1 FROM doc_text d WHERE d.file_id=f.id AND length(trim(d.text))>0),f.path_text,f.camera_model IS NOT NULL \
             FROM files f LEFT JOIN ocr_text o ON o.file_id=f.id WHERE f.id=?1 AND f.failed=0",
            params![file_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let Some((kind, text, source, has_doc, path, has_camera)) = row else {
        return Ok(false);
    };
    let tags: Vec<String> = conn
        .prepare_cached("SELECT tag FROM tags WHERE file_id=?1 AND source IN ('auto','user','vlm')")?
        .query_map(params![file_id], |r| r.get(0))?
        .collect::<fileid_sqlite::Result<_>>()?;
    let looks_like_text = VLM_IS_THE_ONLY_TEXT_READER && path_suggests_text(std::path::Path::new(&path), has_camera);
    Ok(needs_transcription(&kind, &tags, text.as_deref(), source.as_deref(), has_doc, looks_like_text))
}

pub(crate) fn store_transcription(conn: &Connection, file_id: i64, text: &str, handwritten: bool) -> fileid_sqlite::Result<()> {
    conn.execute("DELETE FROM ocr_text WHERE file_id=?1", params![file_id])?;
    conn.execute(
        "INSERT INTO ocr_text (file_id, text, source, handwritten) VALUES (?1, ?2, 'vlm', ?3)",
        params![file_id, text, i64::from(handwritten)],
    )?;
    conn.execute("UPDATE files SET has_text=1 WHERE id=?1", params![file_id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbled_reads_flag_handwriting_but_not_print() {
        let handwriting = "4roGeries for Swvbda\nZLIGGhbvbb avbd basbL\ntwo Levwovbs, oat\nGaLL AKvbt RosaLivbd";
        assert!(garbled(handwriting).1 >= GARBLED_SHARE_THRESHOLD);
        let whiteboard = "Quarterly roadMap\nship pelican beta\nfix syMc bugs\nowner.' PMitri";
        assert!(garbled(whiteboard).1 >= GARBLED_SHARE_THRESHOLD);
        let receipt = "CORNER MARKET\nBananas 1 . 2 9\nCof fee beans 11.99\nTOTAL 13.28\nThank you";
        assert_eq!(garbled(receipt).0, 0);
        assert!(!is_garbled_word("PDFs"));
        assert!(is_garbled_word("denti&t"));
    }

    #[test]
    fn printed_non_latin_words_are_not_garbled_for_having_no_vowels() {
        for word in ["Привет", "Здравствуйте", "Καλημέρα", "東京都渋谷区", "한국어문장"] {
            assert!(!is_garbled_word(word), "{word}");
        }
        assert_eq!(garbled("Квартальный отчёт по продажам\nИтого к оплате").0, 0);
        assert!(is_garbled_word("Swvbda"));
    }

    #[test]
    fn transcription_targets_unread_text_bearing_images_and_scanned_pdfs() {
        assert!(needs_transcription("image", &["whiteboard"], None, None, false, false));
        assert!(needs_transcription("image", &["Sticky_Note"], Some("wifi paoword denti&t"), Some("ocr"), false, false));
        assert!(!needs_transcription("image", &["dog"], None, None, false, false));
        assert!(!needs_transcription(
            "image",
            &["document"],
            Some("Quarterly revenue grew in every region this year"),
            Some("ocr"),
            false,
            false
        ));
        assert!(!needs_transcription("image", &["whiteboard"], Some("x"), Some("vlm"), false, false));
        assert!(needs_transcription::<&str>("pdf", &[], None, None, false, false));
        assert!(!needs_transcription::<&str>("pdf", &[], None, None, true, false));
        assert!(!needs_transcription("video", &["whiteboard"], None, None, false, false));
    }

    #[test]
    fn screenshots_and_scans_are_read_by_the_model_only_where_it_is_the_sole_reader() {
        assert!(needs_transcription("image", &["dog"], None, None, false, true));
        assert!(!needs_transcription("image", &["dog"], None, None, false, false));
        assert!(path_suggests_text(std::path::Path::new("/a/Screenshot 2026-01-01.jpg"), false));
        assert!(path_suggests_text(std::path::Path::new("/a/b.PNG"), false));
        assert!(!path_suggests_text(std::path::Path::new("/a/IMG_1.png"), true));
        assert!(!path_suggests_text(std::path::Path::new("/a/IMG_1.jpg"), false));
    }

    #[test]
    fn document_shape_matches_letter_and_a4_but_not_photos() {
        assert!(is_document_shape(1700, 2200, false));
        assert!(is_document_shape(2480, 3508, false));
        assert!(!is_document_shape(4032, 3024, false));
        assert!(!is_document_shape(1700, 2200, true));
    }

    #[test]
    fn parse_transcription_strips_marker_and_rejects_none() {
        assert_eq!(
            parse_transcription("Groceries for Sunday\nzucchini and basil\nHANDWRITTEN: yes"),
            Some(("Groceries for Sunday\nzucchini and basil".to_owned(), true))
        );
        assert_eq!(parse_transcription("NONE\nHANDWRITTEN: no"), None);
        assert_eq!(parse_transcription("  none. "), None);
        assert_eq!(parse_transcription("EXIT\nHANDWRITTEN: no"), Some(("EXIT".to_owned(), false)));
    }

    #[test]
    fn stored_transcription_survives_rescan_until_the_file_changes() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::apply(&conn).unwrap();
        conn.execute(
            "INSERT INTO files (id, path_text, path_hash, size_bytes, scanned_at, kind, extension, modified_at) \
             VALUES (1, '/n.jpg', 1, 10, 0, 'image', 'jpg', 5)",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO tags (file_id, tag, source) VALUES (1, 'whiteboard', 'auto')", []).unwrap();
        assert!(transcription_candidate(&conn, 1).unwrap());
        store_transcription(&conn, 1, "ship pelican beta", true).unwrap();
        assert!(!transcription_candidate(&conn, 1).unwrap());
        let hits: i64 = conn
            .query_row("SELECT COUNT(*) FROM ocr_fts WHERE ocr_fts MATCH 'pelican'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(hits, 1);
        conn.execute("UPDATE files SET modified_at=6 WHERE id=1", []).unwrap();
        let left: i64 = conn.query_row("SELECT COUNT(*) FROM ocr_text", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);
    }
    /// 5x7 glyphs for "HELLO FILE", scaled up and drawn black on white.
    fn generated_text_image(path: &std::path::Path) {
        const GLYPHS: [(char, [u8; 7]); 6] = [
            ('H', [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001]),
            ('E', [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111]),
            ('L', [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111]),
            ('O', [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110]),
            ('F', [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000]),
            ('I', [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110]),
        ];
        let scale = 24u32;
        let text: Vec<char> = "HELLO FILE".chars().collect();
        let mut img = fileid_image::Image::from_pixel(
            text.len() as u32 * 6 * scale + 2 * scale,
            11 * scale,
            fileid_image::Layout::Rgb,
            &[255, 255, 255],
        );
        for (index, ch) in text.iter().enumerate() {
            let Some((_, rows)) = GLYPHS.iter().find(|(g, _)| g == ch) else { continue };
            for (y, row) in rows.iter().enumerate() {
                for x in 0..5u32 {
                    if row >> (4 - x) & 1 == 1 {
                        for dy in 0..scale {
                            for dx in 0..scale {
                                img.set_pixel(
                                    scale + (index as u32 * 6 + x) * scale + dx,
                                    2 * scale + y as u32 * scale + dy,
                                    &[0, 0, 0],
                                );
                            }
                        }
                    }
                }
            }
        }
        img.save(path).unwrap();
    }

    #[test]
    fn a_generated_text_image_is_a_readable_png_the_gate_picks_up() {
        let dir = std::env::temp_dir().join(format!("fileid-read-gen-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hello.png");
        generated_text_image(&path);
        let (width, height) = fileid_image::dimensions(&path).unwrap();
        assert!(width > height && height > 0);
        assert!(path_suggests_text(&path, false));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[fileid_rt::test]
    #[ignore = "loads a real vision model: set FILEID_OCR_VLM_MODEL to an installed kind, with llama-server available"]
    async fn the_installed_vision_model_reads_generated_text() {
        let Ok(model) = std::env::var("FILEID_OCR_VLM_MODEL") else { return };
        let dir = std::env::temp_dir().join(format!("fileid-read-model-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hello.png");
        generated_text_image(&path);
        let text = read_text_with_model(&model, &path, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))).await.unwrap();
        let _ = std::fs::remove_dir_all(dir);
        assert!(text.to_uppercase().contains("HELLO"), "read {text:?}");
        assert!(text.chars().count() <= MAX_TRANSCRIPTION_CHARACTERS);
    }
}
