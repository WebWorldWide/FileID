//! Audio artist/album/title tags via symphonia (pure Rust, no ffmpeg). Returns `(label, score)` pairs for `TaggedFile.tags`; the score is `None` since these are metadata facts, not model probabilities.

use std::path::Path;

use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{MetadataOptions, StandardTagKey, Value};
use symphonia::core::probe::Hint;

/// Cap on tags per audio file so a pathological ID3 dump can't drown the Library chip row.
const MAX_TAGS: usize = 6;

/// The probe, with a panic from a malformed header (symphonia's WAV reader
/// builds a `TimeBase` that panics on a zero sample rate) read as "no tags" so
/// the file is still catalogued instead of failing as a decoder error.
fn probe(hint: &Hint, mss: MediaSourceStream) -> Option<symphonia::core::probe::ProbeResult> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        symphonia::default::get_probe().format(hint, mss, &FormatOptions::default(), &MetadataOptions::default())
    }))
    .ok()?
    .ok()
}

/// Returns an empty Vec on any decode/probe failure (best-effort). `bytes` is the decoder thread's pre-read buffer (files ≤ FULL_HASH_MAX_BYTES); when supplied symphonia probes it via a MediaSource adapter instead of opening the file again.
pub(crate) fn extract(path: &Path, bytes: Option<&[u8]>) -> Vec<(String, Option<f32>)> {
    let source = match bytes {
        Some(b) => Some(super::container_guard::Source::Bytes(b)),
        None => super::container_guard::Source::open(path),
    };
    if !source.is_some_and(super::container_guard::symphonia_safe) {
        return Vec::new();
    }
    let mss = if let Some(b) = bytes {
        MediaSourceStream::new(
            Box::new(BytesMediaSource::new(b.to_vec())),
            MediaSourceStreamOptions::default(),
        )
    } else {
        let p = crate::util::path_safety::to_extended_length(path);
        let file = match std::fs::File::open(&p) {
            Ok(f) => f,
            Err(_) => return Vec::new(),
        };
        MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default())
    };
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let Some(mut probed) = probe(&hint, mss) else {
        return Vec::new();
    };
    let mut format = probed.format;
    let mut out: Vec<(String, Option<f32>)> = Vec::new();

    // Duration is deliberately not emitted as a tag: it describes a capability, not content, and floods the chip row with 'N sec' noise.

    // Metadata lives on the FormatReader (FLAC, Vorbis, M4A) or the probe's MetadataLog (ID3v2).
    if let Some(rev) = probed.metadata.get().as_ref().and_then(|m| m.current()) {
        push_metadata(&mut out, rev);
    }
    if let Some(rev) = format.metadata().current() {
        push_metadata(&mut out, rev);
    }

    dedup_preserve_order(&mut out);
    out.truncate(MAX_TAGS);
    out
}

/// Structured title / artist / album for Deep Analyze smart-renaming, kept SEPARATE so a name can be built ("Artist - Title"). Path-based open only; fields symphonia can't expose stay None.
#[derive(Default, Debug, Clone)]
pub(crate) struct AudioTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

pub(crate) fn extract_structured(path: &Path) -> AudioTags {
    if !super::container_guard::Source::open(path).is_some_and(super::container_guard::symphonia_safe) {
        return AudioTags::default();
    }
    let p = crate::util::path_safety::to_extended_length(path);
    let file = match std::fs::File::open(&p) {
        Ok(f) => f,
        Err(_) => return AudioTags::default(),
    };
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let Some(mut probed) = probe(&hint, mss) else {
        return AudioTags::default();
    };
    let mut format = probed.format;
    let mut tags = AudioTags::default();
    if let Some(rev) = probed.metadata.get().as_ref().and_then(|m| m.current()) {
        collect_structured(&mut tags, rev);
    }
    if let Some(rev) = format.metadata().current() {
        collect_structured(&mut tags, rev);
    }
    tags
}

fn tag_text(raw: &str) -> String {
    raw.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()
}

/// First-non-empty per field; Artist prefers the track Artist over AlbumArtist.
fn collect_structured(tags: &mut AudioTags, rev: &symphonia::core::meta::MetadataRevision) {
    for tag in rev.tags() {
        let value = match &tag.value {
            Value::String(s) => tag_text(s),
            _ => continue,
        };
        if value.is_empty() {
            continue;
        }
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) if tags.title.is_none() => tags.title = Some(value),
            Some(StandardTagKey::Artist) if tags.artist.is_none() => tags.artist = Some(value),
            Some(StandardTagKey::AlbumArtist) if tags.artist.is_none() => tags.artist = Some(value),
            Some(StandardTagKey::Album) if tags.album.is_none() => tags.album = Some(value),
            _ => {}
        }
    }
}

fn push_metadata(out: &mut Vec<(String, Option<f32>)>, rev: &symphonia::core::meta::MetadataRevision) {
    for tag in rev.tags() {
        let value = match &tag.value {
            Value::String(s) => tag_text(s),
            Value::UnsignedInt(n) => n.to_string(),
            Value::SignedInt(n) => n.to_string(),
            _ => continue,
        };
        if value.is_empty() {
            continue;
        }
        let label = match tag.std_key {
            Some(StandardTagKey::Artist | StandardTagKey::AlbumArtist | StandardTagKey::Album | StandardTagKey::TrackTitle) => value,
            _ => continue,
        };
        if !label.is_empty() {
            out.push((label, None));
        }
    }
}

fn dedup_preserve_order(v: &mut Vec<(String, Option<f32>)>) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|(label, _)| seen.insert(label.to_lowercase()));
}

struct BytesMediaSource(std::io::Cursor<Vec<u8>>);

impl BytesMediaSource {
    fn new(bytes: Vec<u8>) -> Self {
        Self(std::io::Cursor::new(bytes))
    }
}

impl std::io::Read for BytesMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.0, buf)
    }
}

impl std::io::Seek for BytesMediaSource {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        std::io::Seek::seek(&mut self.0, pos)
    }
}

impl symphonia::core::io::MediaSource for BytesMediaSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.0.get_ref().len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_with_sample_rate(rate: u32) -> Vec<u8> {
        let data = [0u8, 1].repeat(2000);
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&1u16.to_le_bytes());
        fmt.extend_from_slice(&rate.to_le_bytes());
        fmt.extend_from_slice(&(rate * 2).to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&16u16.to_le_bytes());
        let mut body = b"WAVEfmt ".to_vec();
        body.extend_from_slice(&16u32.to_le_bytes());
        body.extend_from_slice(&fmt);
        body.extend_from_slice(b"data");
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(&data);
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    fn adts_with_id3_title(title: &str) -> Vec<u8> {
        let mut frame = vec![0u8; 24];
        frame[..7].copy_from_slice(&[0xFF, 0xF1, 0x50, 0x40, 0x03, 0x1F, 0xFC]);
        let mut text = vec![3u8];
        text.extend_from_slice(title.as_bytes());
        let mut tit2 = b"TIT2".to_vec();
        tit2.extend_from_slice(&(text.len() as u32).to_be_bytes());
        tit2.extend_from_slice(&[0, 0]);
        tit2.extend_from_slice(&text);
        let size = tit2.len() as u32;
        let mut out = b"ID3\x03\x00\x00".to_vec();
        out.extend_from_slice(&[(size >> 21) as u8 & 0x7F, (size >> 14) as u8 & 0x7F, (size >> 7) as u8 & 0x7F, size as u8 & 0x7F]);
        out.extend_from_slice(&tit2);
        for _ in 0..8 {
            out.extend_from_slice(&frame);
        }
        out
    }

    #[test]
    fn an_adts_aac_file_keeps_its_id3_title() {
        let bytes = adts_with_id3_title("Adts Title");
        let tags = extract(Path::new("song.aac"), Some(&bytes));
        assert!(tags.iter().any(|(label, _)| label == "Adts Title"), "{tags:?}");
    }

    #[test]
    fn a_wav_with_a_zero_sample_rate_gives_no_tags_instead_of_panicking() {
        let bytes = wav_with_sample_rate(0);
        assert!(extract(Path::new("zero-rate.wav"), Some(&bytes)).is_empty());
        let dir = std::env::temp_dir().join(format!("fileid-zero-rate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("zero-rate.wav");
        std::fs::write(&path, &bytes).unwrap();
        assert!(extract(&path, None).is_empty());
        let tags = extract_structured(&path);
        assert!(tags.title.is_none() && tags.artist.is_none() && tags.album.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tag_text_strips_nul_padding() {
        assert_eq!(tag_text("Test Tone\0"), "Test Tone");
        assert_eq!(tag_text(" FileID QA\0\0 "), "FileID QA");
    }

    #[test]
    fn extract_returns_empty_for_nonexistent_path() {
        let tags = extract(Path::new("Z:/fileid-nonexistent-audio.mp3"), None);
        assert!(tags.is_empty());
    }

    #[test]
    fn extract_returns_empty_for_non_audio_file() {
        let tmp = std::env::temp_dir().join(format!("fileid-not-audio-{}.txt", std::process::id()));
        std::fs::write(&tmp, b"this is not an audio file").unwrap();
        let tags = extract(&tmp, None);
        assert!(tags.is_empty());
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn extract_bytes_path_equivalent_for_non_audio() {
        let tmp = std::env::temp_dir().join(format!("fileid-not-audio-bytes-{}.txt", std::process::id()));
        let body = b"also not an audio file";
        std::fs::write(&tmp, body).unwrap();
        let via_path = extract(&tmp, None);
        let via_bytes = extract(&tmp, Some(body));
        assert_eq!(via_path, via_bytes);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn bytes_media_source_reports_seekable_with_length() {
        use symphonia::core::io::MediaSource;
        let src = BytesMediaSource::new(vec![1, 2, 3, 4, 5]);
        assert!(src.is_seekable());
        assert_eq!(src.byte_len(), Some(5));
    }

    #[test]
    fn dedup_keeps_first_occurrence_case_insensitive() {
        let mut v = vec![
            ("Beatles".to_string(), None),
            ("beatles".to_string(), None),
            ("Pink Floyd".to_string(), None),
        ];
        dedup_preserve_order(&mut v);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "Beatles");
        assert_eq!(v[1].0, "Pink Floyd");
    }
}
