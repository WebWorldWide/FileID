use std::cell::Cell;
use std::io::{Read, Seek};

use crate::input::{Cur, Input};
use crate::{Bad, Field, Res, Tag};

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114d_9b74;
const SEEK: u32 = 0x4dbb;
const SEEK_ID: u32 = 0x53ab;
const SEEK_POSITION: u32 = 0x53ac;
const INFO: u32 = 0x1549_a966;
const SEGMENT_TITLE: u32 = 0x7ba9;
const TRACKS: u32 = 0x1654_ae6b;
const CLUSTER: u32 = 0x1f43_b675;
const TAGS: u32 = 0x1254_c367;
const TAG: u32 = 0x7373;
const TARGETS: u32 = 0x63c0;
const TARGET_TYPE_VALUE: u32 = 0x68ca;
const TAG_CHAPTER_UID: u32 = 0x63c4;
const TAG_ATTACHMENT_UID: u32 = 0x63c6;
const SIMPLE_TAG: u32 = 0x67c8;
const TAG_NAME: u32 = 0x45a3;
const TAG_STRING: u32 = 0x4487;
const DOC_TYPE: u32 = 0x4282;

/// Top-level elements walked past `Info` and `Tracks` looking for `Tags` in a file without a SeekHead.
const MAX_TOP_LEVEL: usize = 64;
/// Elements visited inside one `Tags` element.
const MAX_TAG_ELEMENTS: usize = 1 << 16;
/// A longer string is skipped rather than read.
const MAX_STRING: u64 = 64 * 1024;
const MAX_SEEK_HEAD: u64 = 64 * 1024;
const ALBUM_LEVEL: u64 = 50;
const TRACK_LEVEL: u64 = 30;

#[derive(Clone, Copy)]
struct Element {
    id: u32,
    data_pos: u64,
    data_len: u64,
}

impl Element {
    fn end(&self) -> u64 {
        self.data_pos.saturating_add(self.data_len)
    }
}

fn element<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<Element> {
    let first = c.u8()?;
    let extra = first.leading_zeros();
    if extra > 3 {
        return Err(Bad);
    }
    let mut id = u32::from(first);
    for _ in 0..extra {
        id = (id << 8) | u32::from(c.u8()?);
    }
    let size_first = c.u8()?;
    let data_len = if size_first == 0xff {
        0
    } else {
        let width = size_first.leading_zeros();
        if width > 7 {
            return Err(Bad);
        }
        let mut v = u64::from(size_first) ^ (1 << (7 - width));
        for _ in 0..width {
            v = (v << 8) | u64::from(c.u8()?);
        }
        v
    };
    Ok(Element {
        id,
        data_pos: c.pos,
        data_len,
    })
}

fn uint<R: Read + Seek>(c: &mut Cur<'_, R>, e: &Element) -> Res<u64> {
    if e.data_len > 8 {
        return Err(Bad);
    }
    let mut v = 0u64;
    for _ in 0..e.data_len {
        v = (v << 8) | u64::from(c.u8()?);
    }
    Ok(v)
}

/// EBML strings may be NUL-padded; the padding is not part of the value.
fn string<R: Read + Seek>(c: &mut Cur<'_, R>, e: &Element) -> Res<Option<String>> {
    if e.data_len > MAX_STRING {
        return Ok(None);
    }
    let raw = c.bytes(e.data_len)?;
    let text = raw.split(|b| *b == 0).next().unwrap_or(&raw);
    Ok(Some(crate::text::lossy_utf8(text)))
}

/// Visits the children of `parent`, stopping at its end, at the end of the file, or when `budget`
/// runs out.
fn children<R: Read + Seek>(
    c: &mut Cur<'_, R>,
    parent: &Element,
    budget: &Cell<usize>,
    mut f: impl FnMut(&mut Cur<'_, R>, &Element) -> Res<()>,
) -> Res<()> {
    let end = parent.end().min(c.end);
    c.pos = parent.data_pos;
    while c.pos < end {
        if budget.get() == 0 {
            return Err(Bad);
        }
        budget.set(budget.get() - 1);
        let e = element(c)?;
        if e.end() > end {
            return Err(Bad);
        }
        f(c, &e)?;
        c.pos = e.end();
    }
    Ok(())
}

fn segment_title<R: Read + Seek>(c: &mut Cur<'_, R>, info: &Element) -> Option<String> {
    let mut title = None;
    let _ = children(c, info, &Cell::new(256), |c, e| {
        if e.id == SEGMENT_TITLE && title.is_none() {
            title = string(c, e)?;
        }
        Ok(())
    });
    title
}

#[derive(Default)]
struct Seeks {
    tags: Option<u64>,
    seek_head: Option<u64>,
}

/// Positions (relative to the segment's data) that a SeekHead gives for `Tags` and a further SeekHead.
fn seek_head<R: Read + Seek>(c: &mut Cur<'_, R>, head: &Element) -> Seeks {
    let mut seeks = Seeks::default();
    if head.data_len > MAX_SEEK_HEAD {
        return seeks;
    }
    let budget = Cell::new(4096);
    let _ = children(c, head, &budget, |c, seek| {
        if seek.id != SEEK {
            return Ok(());
        }
        let (mut id, mut pos) = (None, None);
        children(c, seek, &budget, |c, e| {
            match e.id {
                SEEK_ID => id = Some(uint(c, e)?),
                SEEK_POSITION => pos = Some(uint(c, e)?),
                _ => {}
            }
            Ok(())
        })?;
        match (id, pos) {
            (Some(id), Some(pos)) if id == u64::from(TAGS) && seeks.tags.is_none() => seeks.tags = Some(pos),
            (Some(id), Some(pos)) if id == u64::from(SEEK_HEAD) && seeks.seek_head.is_none() => {
                seeks.seek_head = Some(pos)
            }
            _ => {}
        }
        Ok(())
    });
    seeks
}

struct Simple {
    name: String,
    value: Option<String>,
}

/// One `Tag`: its target level (50, album, when `Targets` or `TargetTypeValue` is missing), whether it
/// targets a chapter or attachment rather than the file, and its top-level `SimpleTag`s. Nested
/// `SimpleTag`s qualify their parent (sort order, original work) and are not read.
fn tag<R: Read + Seek>(c: &mut Cur<'_, R>, tag: &Element, budget: &Cell<usize>) -> Res<(u64, bool, Vec<Simple>)> {
    let (mut level, mut elsewhere, mut simples) = (ALBUM_LEVEL, false, Vec::new());
    children(c, tag, budget, |c, e| {
        match e.id {
            TARGETS => children(c, e, budget, |c, t| {
                match t.id {
                    TARGET_TYPE_VALUE => level = uint(c, t)?,
                    TAG_CHAPTER_UID | TAG_ATTACHMENT_UID => elsewhere |= uint(c, t)? != 0,
                    _ => {}
                }
                Ok(())
            })?,
            SIMPLE_TAG => {
                let (mut name, mut value) = (None, None);
                children(c, e, budget, |c, s| {
                    match s.id {
                        TAG_NAME if name.is_none() => name = string(c, s)?,
                        TAG_STRING if value.is_none() => value = string(c, s)?,
                        _ => {}
                    }
                    Ok(())
                })?;
                if let Some(name) = name {
                    simples.push(Simple {
                        name: name.to_ascii_uppercase(),
                        value,
                    });
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok((level, elsewhere, simples))
}

/// Matroska names the album title `TITLE` at level 50 and the track title `TITLE` at level 30. A `Tag`
/// that also uses the non-standard `ALBUM`/`ALBUM_ARTIST` names (as ffmpeg writes, with no target) is
/// flat, file-level naming: its `TITLE` and `ARTIST` are the track's.
fn map(name: &str, level: u64, flat: bool) -> Option<Field> {
    if level != TRACK_LEVEL && level != ALBUM_LEVEL {
        return None;
    }
    let track = level == TRACK_LEVEL || flat;
    match name {
        "TITLE" if track => Some(Field::Title),
        "TITLE" => Some(Field::Album),
        "ARTIST" if track => Some(Field::Artist),
        "ARTIST" => Some(Field::AlbumArtist),
        "ALBUM" => Some(Field::Album),
        "ALBUM_ARTIST" | "ALBUMARTIST" => Some(Field::AlbumArtist),
        _ => None,
    }
}

/// Tags from complete `Tag` elements, in order; a malformed one ends the walk.
fn tags<R: Read + Seek>(c: &mut Cur<'_, R>, tags: &Element) -> Vec<Tag> {
    let mut out = Vec::new();
    let budget = Cell::new(MAX_TAG_ELEMENTS);
    let _ = children(c, tags, &budget, |c, e| {
        if e.id != TAG {
            return Ok(());
        }
        let (level, elsewhere, simples) = tag(c, e, &budget)?;
        if elsewhere {
            return Ok(());
        }
        let flat = simples
            .iter()
            .any(|s| matches!(s.name.as_str(), "ALBUM" | "ALBUM_ARTIST" | "ALBUMARTIST"));
        for s in simples {
            if let (Some(field), Some(value)) = (map(&s.name, level, flat), s.value) {
                crate::keep(&mut out, Tag::text(field, value));
            }
        }
        Ok(())
    });
    out
}

/// The `Tags` element at `pos`, if that is what is there.
fn tags_at<R: Read + Seek>(c: &mut Cur<'_, R>, pos: u64) -> Option<Element> {
    c.pos = pos;
    element(c).ok().filter(|e| e.id == TAGS)
}

fn seek_head_at<R: Read + Seek>(c: &mut Cur<'_, R>, pos: u64) -> Seeks {
    c.pos = pos;
    match element(c) {
        Ok(e) if e.id == SEEK_HEAD => seek_head(c, &e),
        _ => Seeks::default(),
    }
}

/// Decides whether the file is accepted exactly as before, then reads its tags: the `Tags` element
/// met on the way to `Info` and `Tracks`, else the one the SeekHead points at, else (with no
/// SeekHead) one among the next few top-level elements. The segment title stands in for a title
/// when no tag gives one.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let total = inp.len();
    let mut c = Cur::new(inp, at);
    let ebml = element(&mut c)?;
    if ebml.id != EBML {
        return Err(Bad);
    }
    let end = ebml.data_pos.checked_add(ebml.data_len).ok_or(Bad)?;
    let mut doc_type = None;
    while c.pos < end {
        let e = element(&mut c)?;
        if e.id == DOC_TYPE {
            let raw = c.bytes(e.data_len)?;
            let text = raw.split(|b| *b == 0).next().unwrap_or(&raw);
            doc_type = Some(String::from_utf8_lossy(text).into_owned());
        } else {
            c.skip(e.data_len)?;
        }
    }
    if !matches!(doc_type.as_deref(), Some("matroska" | "webm")) {
        return Err(Bad);
    }
    c.pos = end;
    let segment = element(&mut c)?;
    if segment.id != SEGMENT {
        return Err(Bad);
    }
    let segment_end = if segment.data_len == 0 {
        total
    } else {
        segment.data_pos.saturating_add(segment.data_len)
    };
    let (mut tracks, mut info) = (false, false);
    let (mut title, mut seeks, mut found, mut seen_seek_head) = (None, Seeks::default(), None, false);
    while c.pos < segment_end && !(tracks && info) {
        let e = element(&mut c)?;
        let resume = c.pos;
        match e.id {
            TRACKS => tracks = true,
            INFO => {
                info = true;
                if title.is_none() {
                    title = segment_title(&mut c, &e);
                }
            }
            SEEK_HEAD if !seen_seek_head => {
                seen_seek_head = true;
                seeks = seek_head(&mut c, &e);
            }
            TAGS if found.is_none() => found = Some(e),
            _ => {}
        }
        c.pos = resume;
        if e.id == CLUSTER && e.data_len == 0 {
            break;
        }
        c.skip(e.data_len)?;
    }
    if !(tracks && info) {
        return Err(Bad);
    }
    if found.is_none()
        && seeks.tags.is_none()
        && let Some(pos) = seeks.seek_head
    {
        seeks = seek_head_at(&mut c, segment.data_pos.saturating_add(pos));
    }
    if found.is_none() {
        if let Some(pos) = seeks.tags {
            found = tags_at(&mut c, segment.data_pos.saturating_add(pos));
        } else if !seen_seek_head {
            for _ in 0..MAX_TOP_LEVEL {
                if c.pos >= segment_end {
                    break;
                }
                let Ok(e) = element(&mut c) else { break };
                if e.id == TAGS {
                    found = Some(e);
                    break;
                }
                if (e.id == CLUSTER && e.data_len == 0) || c.skip(e.data_len).is_err() {
                    break;
                }
            }
        }
    }
    let mut out = match found {
        Some(e) => tags(&mut c, &e),
        None => Vec::new(),
    };
    if let Some(title) = title
        && !out.iter().any(|t| t.field == Field::Title)
    {
        let mut with_title = Vec::with_capacity(out.len() + 1);
        crate::keep(&mut with_title, Tag::text(Field::Title, title));
        with_title.append(&mut out);
        out = with_title;
    }
    Ok(out)
}
