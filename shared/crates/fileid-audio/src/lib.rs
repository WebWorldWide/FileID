//! Bounded reader for the tags the engine uses (title, artist, album artist, album) in audio files.
//!
//! It accepts and refuses the same files as the symphonia 0.5.5 probe the engine used before, and yields
//! the same tags in the same order, so catalogued data does not change. It also reads the tags symphonia
//! did not: AIFF `NAME`/`AUTH`/`ID3 ` chunks, the CAF `info` chunk, Matroska/WebM `Tags`, and the ID3v1
//! trailer of MP3 and ADTS files (only for fields no other tag gave). Values that are empty after
//! trimming NUL padding and whitespace are left out, as the engine drops them anyway.

mod adts;
mod caf;
mod flac;
mod id3v1;
mod id3v2;
mod input;
mod mkv;
mod mp4;
mod mpa;
mod ogg;
mod probe;
mod riff;
mod text;

#[doc(hidden)]
pub mod __text {
    pub fn decode_utf16(data: &[u8]) -> String {
        crate::text::decode(data, crate::text::Fallback::Utf16Be)
    }
}

use std::io::{Read, Seek};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Title,
    Artist,
    AlbumArtist,
    Album,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub field: Field,
    pub value: String,
    /// The container stored the value as an integer rather than text.
    pub numeric: bool,
}

impl Tag {
    pub(crate) fn text(field: Field, value: String) -> Self {
        Self {
            field,
            value,
            numeric: false,
        }
    }
}

/// Tags in container order: the first leading ID3v2 tag, then the container's own metadata, then any
/// ID3v1 fields still missing.
/// Returns nothing when the file is not a recognised, well-formed audio container.
pub fn read_tags<R: Read + Seek>(mut source: R) -> Vec<Tag> {
    read_source(&mut source)
}

trait Source: Read + Seek {}

impl<R: Read + Seek> Source for R {}

/// One copy of every format reader for all sources: `Input` reads in blocks, so the indirect call per block costs
/// nothing measurable, and the engine's file and in-memory callers no longer get ~50 KB of readers each.
fn read_source(source: &mut dyn Source) -> Vec<Tag> {
    match input::Input::new(source) {
        Some(mut input) => probe::probe(&mut input).unwrap_or_default(),
        None => Vec::new(),
    }
}

pub fn read_tags_from_slice(bytes: &[u8]) -> Vec<Tag> {
    read_tags(std::io::Cursor::new(bytes))
}

/// More tags than this in one file are parsed (so the file is judged as before) but not kept.
const MAX_TAGS: usize = 4096;

/// Values that are empty once NUL padding and whitespace are trimmed are dropped: nothing reads them.
pub(crate) fn keep(tags: &mut Vec<Tag>, tag: Tag) {
    if tags.len() >= MAX_TAGS {
        return;
    }
    if !tag.numeric
        && tag
            .value
            .trim_matches(|c: char| c == '\0' || c.is_whitespace())
            .is_empty()
    {
        return;
    }
    tags.push(tag);
}

pub(crate) struct Bad;
pub(crate) type Res<T> = Result<T, Bad>;
