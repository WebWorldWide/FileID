//! Bounded reader for the tags the engine uses (title, artist, album artist, album) in audio files.
//!
//! It accepts and refuses the same files, and yields the same tags in the same order, as the
//! symphonia 0.5.5 probe the engine used before, so catalogued data does not change. Values that are
//! empty after trimming NUL padding and whitespace are left out, as the engine drops them anyway.

mod adts;
mod caf;
mod flac;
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
    pub fn decode_shift_jis(data: &[u8]) -> String {
        crate::text::decode(data, crate::text::Fallback::ShiftJis)
    }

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

/// Tags in container order: the first leading ID3v2 tag, then the container's own metadata.
/// Returns nothing when the file is not a recognised, well-formed audio container.
pub fn read_tags<R: Read + Seek>(source: R) -> Vec<Tag> {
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
