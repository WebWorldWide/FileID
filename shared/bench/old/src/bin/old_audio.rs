//! symphonia 0.5.5 (format readers only, the engine's feature set), called as the engine's audio_meta/symphonia_tags.rs
//! called it before 7923b925: the container_guard pre-flight, then the probe with the file extension as hint and
//! default options inside catch_unwind, then the standard keys from the probe's metadata log and the format reader's.
//! OLD_AUDIO_GUARD=0 leaves the pre-flight out, to time symphonia alone.
use std::path::Path;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey, Value};
use symphonia::core::probe::{Hint, ProbeResult};

#[global_allocator]
static ALLOC: bench_util::CountingAlloc = bench_util::CountingAlloc;

#[path = "../../../audio_cases.rs"]
mod cases;

#[path = "../frozen/container_guard.rs"]
#[allow(dead_code)]
mod container_guard;

fn guard() -> bool {
    std::env::var("OLD_AUDIO_GUARD").map_or(true, |v| v != "0")
}

struct BytesMediaSource(std::io::Cursor<Vec<u8>>);

impl std::io::Read for BytesMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl std::io::Seek for BytesMediaSource {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.0.seek(pos)
    }
}

impl MediaSource for BytesMediaSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.0.get_ref().len() as u64)
    }
}

fn probe(path: &str, mss: MediaSourceStream) -> Option<ProbeResult> {
    let mut hint = Hint::new();
    if let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        symphonia::default::get_probe().format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
    }))
    .ok()?
    .ok()
}

fn push(out: &mut cases::Tags, rev: &MetadataRevision) {
    for tag in rev.tags() {
        let value = match &tag.value {
            Value::String(s) => s.clone(),
            Value::UnsignedInt(n) => n.to_string(),
            Value::SignedInt(n) => n.to_string(),
            _ => continue,
        };
        let field = match tag.std_key {
            Some(StandardTagKey::TrackTitle) => "title",
            Some(StandardTagKey::Artist) => "artist",
            Some(StandardTagKey::AlbumArtist) => "album_artist",
            Some(StandardTagKey::Album) => "album",
            _ => continue,
        };
        out.push((field, value));
    }
}

fn tags(path: &str, mss: MediaSourceStream) -> cases::Tags {
    let Some(mut probed) = probe(path, mss) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(rev) = probed.metadata.get().as_ref().and_then(|m| m.current()) {
        push(&mut out, rev);
    }
    if let Some(rev) = probed.format.metadata().current() {
        push(&mut out, rev);
    }
    out
}

pub fn read_file(path: &str) -> cases::Tags {
    if guard() && !container_guard::Source::open(Path::new(path)).is_some_and(container_guard::symphonia_safe) {
        return Vec::new();
    }
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    tags(
        path,
        MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default()),
    )
}

pub fn read_slice(path: &str, bytes: &[u8]) -> cases::Tags {
    if guard() && !container_guard::symphonia_safe(container_guard::Source::Bytes(bytes)) {
        return Vec::new();
    }
    let source = BytesMediaSource(std::io::Cursor::new(bytes.to_vec()));
    tags(
        path,
        MediaSourceStream::new(Box::new(source), MediaSourceStreamOptions::default()),
    )
}

fn main() {
    // A malformed Matroska header panics inside symphonia; the probe catches it, and a silent hook keeps the default
    // hook's stderr write out of the timing (the engine logged panics through its own hook instead).
    std::panic::set_hook(Box::new(|_| {}));
    cases::main(if guard() { "symphonia+guard" } else { "symphonia" });
}
