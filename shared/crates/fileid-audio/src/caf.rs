use std::io::{Read, Seek};

use crate::input::{Cur, Input};
use crate::{Bad, Field, Res, Tag};

/// Chunks walked looking for `info` before giving up.
const MAX_CHUNKS: usize = 64;
/// A larger `info` chunk is skipped rather than read.
const MAX_INFO: u64 = 1024 * 1024;

fn field_of(key: &[u8]) -> Option<Field> {
    [
        (&b"title"[..], Field::Title),
        (b"artist", Field::Artist),
        (b"album", Field::Album),
        (b"album_artist", Field::AlbumArtist),
        (b"album artist", Field::AlbumArtist),
    ]
    .into_iter()
    .find_map(|(name, field)| key.eq_ignore_ascii_case(name).then_some(field))
}

/// The `info` chunk: a big-endian entry count, then NUL-terminated UTF-8 key/value pairs. An
/// unterminated pair ends it.
fn info(data: &[u8], tags: &mut Vec<Tag>) {
    let Some((count, mut rest)) = data.split_first_chunk::<4>() else {
        return;
    };
    for _ in 0..u32::from_be_bytes(*count) {
        let Some(k) = rest.iter().position(|b| *b == 0) else {
            return;
        };
        let (key, after) = (&rest[..k], &rest[k + 1..]);
        let Some(v) = after.iter().position(|b| *b == 0) else {
            return;
        };
        if let Some(field) = field_of(key) {
            crate::keep(tags, Tag::text(field, crate::text::lossy_utf8(&after[..v])));
        }
        rest = &after[v + 1..];
    }
}

fn tags<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<Vec<Tag>> {
    let mut out = Vec::new();
    for _ in 0..MAX_CHUNKS {
        if c.avail() < 12 {
            break;
        }
        let kind = c.arr::<4>()?;
        let size = c.be64()?;
        if size > i64::MAX as u64 {
            break;
        }
        if &kind == b"info" && size <= MAX_INFO {
            let data = c.bytes(size.min(c.avail()))?;
            info(&data, &mut out);
            break;
        }
        c.skip(size)?;
    }
    Ok(out)
}

/// `at` is the offset of `caff`. Tags come from the first `info` chunk within the first chunks; a
/// malformed chunk ends the walk without refusing the file.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let mut c = Cur::new(inp, at);
    if &c.arr::<4>()? != b"caff" || c.be16()? != 1 {
        return Err(Bad);
    }
    if c.be16().is_err() {
        return Ok(Vec::new());
    }
    Ok(tags(&mut c).unwrap_or_default())
}
