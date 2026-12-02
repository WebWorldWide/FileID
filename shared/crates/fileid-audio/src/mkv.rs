use std::io::{Read, Seek};

use crate::input::{Cur, Input};
use crate::{Bad, Res, Tag};

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_a966;
const TRACKS: u32 = 0x1654_ae6b;
const CLUSTER: u32 = 0x1f43_b675;
const DOC_TYPE: u32 = 0x4282;

struct Element {
    id: u32,
    data_pos: u64,
    data_len: u64,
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

/// Matroska and WebM carry no tags the reader looks at (symphonia gave their tags no standard keys),
/// so this only decides whether the file is accepted at all.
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
    while c.pos < segment_end && !(tracks && info) {
        let e = element(&mut c)?;
        match e.id {
            TRACKS => tracks = true,
            INFO => info = true,
            _ => {}
        }
        if e.id == CLUSTER && e.data_len == 0 {
            break;
        }
        c.skip(e.data_len)?;
    }
    if tracks && info { Ok(Vec::new()) } else { Err(Bad) }
}
