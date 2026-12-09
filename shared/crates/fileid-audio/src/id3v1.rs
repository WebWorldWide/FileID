use std::io::{Read, Seek};

use crate::input::Input;
use crate::{Field, Tag};

/// Fields of the 128-byte `TAG` trailer the reader keeps. ID3v1 has no album artist, and its year,
/// comment, v1.1 track byte and genre byte have no key here.
const FIELDS: [(Field, usize); 3] = [(Field::Title, 3), (Field::Artist, 33), (Field::Album, 63)];

fn latin1(raw: &[u8]) -> String {
    let raw = raw.split(|b| *b == 0).next().unwrap_or(raw);
    let text: String = raw.iter().map(|b| char::from(*b)).collect();
    text.trim_end().to_owned()
}

/// Adds the trailer's fields that no earlier tag provided. One 128-byte read at the end of the file.
pub(crate) fn fill_missing<R: Read + Seek>(inp: &mut Input<R>, tags: &mut Vec<Tag>) {
    let Some(at) = inp.len().checked_sub(128) else {
        return;
    };
    let mut b = [0u8; 128];
    if inp.fill(at, &mut b).is_none() || &b[..3] != b"TAG" {
        return;
    }
    for (field, offset) in FIELDS {
        if tags.iter().any(|t| t.field == field) {
            continue;
        }
        crate::keep(tags, Tag::text(field, latin1(&b[offset..offset + 30])));
    }
}
