//! Movie fragments: `moof` boxes add samples after the initial `moov`.

use super::boxes::{Walker, find};
use super::moov::TrackDefaults;
use crate::bytes::Cursor;
use crate::limits::MAX_TABLE_ENTRIES;
use crate::{Error, Result};

const BASE_DATA_OFFSET: u32 = 0x1;
const DEFAULT_DURATION: u32 = 0x8;
const DEFAULT_SIZE: u32 = 0x10;
const DEFAULT_FLAGS: u32 = 0x20;
const TRUN_DATA_OFFSET: u32 = 0x1;
const TRUN_FIRST_FLAGS: u32 = 0x4;
const TRUN_DURATION: u32 = 0x100;
const TRUN_SIZE: u32 = 0x200;
const TRUN_FLAGS: u32 = 0x400;
const TRUN_CTS: u32 = 0x800;
const NON_SYNC: u32 = 0x1_0000;
const DEPENDS_ON_OTHERS: u32 = 0x0100_0000;

pub struct FragmentSample {
    pub offset: u64,
    pub size: u32,
    pub dts: i64,
    pub cts_offset: i64,
    pub is_sync: bool,
}

pub struct FragmentClock {
    pub next_dts: i64,
}

pub fn parse_moof(
    moof: &[u8],
    moof_offset: u64,
    track_id: u32,
    defaults: &TrackDefaults,
    clock: &mut FragmentClock,
    walker: &mut Walker,
) -> Result<Vec<FragmentSample>> {
    let mut out = Vec::new();
    for traf in walker
        .children(moof, 1)?
        .iter()
        .filter(|b| &b.kind == b"traf")
    {
        let children = walker.children(traf.payload, 2)?;
        let tfhd = find(&children, b"tfhd").ok_or(Error::Malformed("fragment without tfhd"))?;
        let mut c = Cursor::new(tfhd);
        let flags = c.u32()? & 0x00FF_FFFF;
        if c.u32()? != track_id {
            continue;
        }
        let mut base = moof_offset;
        if flags & BASE_DATA_OFFSET != 0 {
            base = c.u64()?;
        }
        if flags & 0x2 != 0 {
            c.skip(4)?;
        }
        let duration = if flags & DEFAULT_DURATION != 0 {
            c.u32()?
        } else {
            defaults.duration
        };
        let size = if flags & DEFAULT_SIZE != 0 {
            c.u32()?
        } else {
            defaults.size
        };
        let sample_flags = if flags & DEFAULT_FLAGS != 0 {
            c.u32()?
        } else {
            defaults.flags
        };
        if let Some(tfdt) = find(&children, b"tfdt") {
            let mut t = Cursor::new(tfdt);
            let version = t.u8()?;
            t.skip(3)?;
            clock.next_dts = if version == 1 {
                t.u64()? as i64
            } else {
                i64::from(t.u32()?)
            };
        }
        let mut data_end = base;
        for trun in children.iter().filter(|b| &b.kind == b"trun") {
            data_end = parse_trun(
                trun.payload,
                base,
                data_end,
                (duration, size, sample_flags),
                clock,
                &mut out,
            )?;
        }
    }
    Ok(out)
}

fn parse_trun(
    payload: &[u8],
    base: u64,
    previous_end: u64,
    defaults: (u32, u32, u32),
    clock: &mut FragmentClock,
    out: &mut Vec<FragmentSample>,
) -> Result<u64> {
    let mut c = Cursor::new(payload);
    let word = c.u32()?;
    let version = (word >> 24) as u8;
    let flags = word & 0x00FF_FFFF;
    let count = u64::from(c.u32()?);
    if count > MAX_TABLE_ENTRIES || out.len() as u64 + count > MAX_TABLE_ENTRIES {
        return Err(Error::LimitExceeded("fragment sample count"));
    }
    let mut pos = if flags & TRUN_DATA_OFFSET != 0 {
        let rel = i64::from(c.i32()?);
        base.checked_add_signed(rel)
            .ok_or(Error::Malformed("fragment data offset"))?
    } else {
        previous_end
    };
    let first_flags = if flags & TRUN_FIRST_FLAGS != 0 {
        Some(c.u32()?)
    } else {
        None
    };
    for i in 0..count {
        let duration = if flags & TRUN_DURATION != 0 {
            c.u32()?
        } else {
            defaults.0
        };
        let size = if flags & TRUN_SIZE != 0 {
            c.u32()?
        } else {
            defaults.1
        };
        let mut sample_flags = if flags & TRUN_FLAGS != 0 {
            c.u32()?
        } else {
            defaults.2
        };
        if i == 0 {
            sample_flags = first_flags.unwrap_or(sample_flags);
        }
        let cts_offset = if flags & TRUN_CTS != 0 {
            let raw = c.u32()?;
            if version == 0 {
                i64::from(raw)
            } else {
                i64::from(raw as i32)
            }
        } else {
            0
        };
        out.push(FragmentSample {
            offset: pos,
            size,
            dts: clock.next_dts,
            cts_offset,
            is_sync: sample_flags & (NON_SYNC | DEPENDS_ON_OTHERS) == 0,
        });
        clock.next_dts = clock.next_dts.saturating_add(i64::from(duration));
        pos = pos
            .checked_add(u64::from(size))
            .ok_or(Error::Malformed("fragment offset overflow"))?;
    }
    Ok(pos)
}
